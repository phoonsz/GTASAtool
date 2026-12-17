//! PVRTC 2bpp decoder, written for this project.
//!
//! The block rules follow the reference decoder PVRTDecompress.cpp in the PowerVR Native SDK
//! (https://github.com/powervr-graphics/Native_SDK, framework/PVRCore/texture/PVRTDecompress.cpp). This file is the
//! only part of the project that comes from it. Verification is against DXT (DECISIONS.md 36).
//!
//! Format rules used:
//!  - A block covers 8 x 4 pixels and is stored in 8 bytes: 32 bits of modulation, then a colour word whose low 16
//!    bits are colour A and whose high 16 bits are colour B. Blocks are stored in Morton order.
//!  - Colour A is opaque RGB554 when bit 15 is set, translucent ARGB3443 otherwise. Colour B is opaque RGB555 when
//!    bit 31 is set, translucent ARGB3444 otherwise.
//!  - Bit 0 of colour A is the block's mode. Clear: one bit per pixel picks colour A or colour B. Set: the pixels of
//!    the even-parity cells store two bits each, the others are averaged from their neighbours.
//!  - Colours are spread bilinearly across the block from its four neighbour blocks.
//! The arithmetic is integer and matches the reference rounding.
//!
//! The reference decoder's licence, which covers the parts that follow it (here and the 4bpp colour layout in
//! codec.rs):

// The MIT License (MIT)
// Copyright (c) Imagination Technologies Ltd.
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in
// all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.  IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
// THE SOFTWARE.

use super::ImageRGBA;
use crate::Result;

const BLOCK_W: usize = 8;
const BLOCK_H: usize = 4;

pub(super) type Channels = [i32; 4];

pub(super) fn colour_a(w: u32) -> Channels {
    let f = |shift: u32, mask: u32| ((w >> shift) & mask) as i32;
    if w & 0x8000 != 0 {
        let b4 = f(1, 0xF);
        [f(10, 0x1F), f(5, 0x1F), (b4 << 1) | (b4 >> 3), 0xF]
    } else {
        let (r4, g4, b3, a3) = (f(8, 0xF), f(4, 0xF), f(1, 0x7), f(12, 0x7));
        [(r4 << 1) | (r4 >> 3), (g4 << 1) | (g4 >> 3), (b3 << 2) | (b3 >> 1), a3 << 1]
    }
}

pub(super) fn colour_b(w: u32) -> Channels {
    let f = |shift: u32, mask: u32| ((w >> shift) & mask) as i32;
    if w & 0x8000_0000 != 0 {
        [f(26, 0x1F), f(21, 0x1F), f(16, 0x1F), 0xF]
    } else {
        let (r4, g4, b4, a3) = (f(24, 0xF), f(20, 0xF), f(16, 0xF), f(28, 0x7));
        [(r4 << 1) | (r4 >> 3), (g4 << 1) | (g4 >> 3), (b4 << 1) | (b4 >> 3), a3 << 1]
    }
}

// Bilinear colour of the 8 x 4 pixels of one block from its top-left, top-right, bottom-left and bottom-right
// neighbour colours. The result is 8 bits per channel.
fn spread_colour(p: Channels, q: Channels, r: Channels, s: Channels) -> [Channels; BLOCK_W * BLOCK_H] {
    let mut out = [[0; 4]; BLOCK_W * BLOCK_H];
    for col in 0..BLOCK_W {
        for row in 0..BLOCK_H {
            for i in 0..4 {
                let top = p[i] * BLOCK_W as i32 + col as i32 * (q[i] - p[i]);
                let bottom = r[i] * BLOCK_W as i32 + col as i32 * (s[i] - r[i]);
                let mixed = 4 * top + row as i32 * (bottom - top);
                out[row * BLOCK_W + col][i] =
                    if i < 3 { (mixed >> 7) + (mixed >> 2) } else { (mixed >> 5) + (mixed >> 1) };
            }
        }
    }
    out
}

// The 16 x 8 grid of modulation cells made of the four blocks around a tile.
// Layout codes: 0 = direct bits, 1 = both neighbours, 2 = horizontal only, 3 = vertical only.
#[derive(Default)]
struct Grid {
    layout: [[u8; 8]; 16],
    value: [[u8; 8]; 16],
}

fn add_block_modulation(g: &mut Grid, colour_word: u32, mut bits: u32, ox: usize, oy: usize) {
    if colour_word & 1 == 0 {
        // Direct: one bit per pixel, row by row.
        for y in 0..BLOCK_H {
            for x in 0..BLOCK_W {
                g.layout[x + ox][y + oy] = 0;
                g.value[x + ox][y + oy] = if bits & 1 != 0 { 3 } else { 0 };
                bits >>= 1;
            }
        }
        return;
    }
    let mut layout = 1;
    if bits & 1 != 0 {
        layout = if bits & (1 << 20) != 0 { 3 } else { 2 };
        if bits & (1 << 21) != 0 {
            bits |= 1 << 20;
        } else {
            bits &= !(1 << 20);
        }
    }
    if bits & 2 != 0 {
        bits |= 1;
    } else {
        bits &= !1;
    }
    for y in 0..BLOCK_H {
        for x in 0..BLOCK_W {
            g.layout[x + ox][y + oy] = layout;
            if (x ^ y) & 1 == 0 {
                g.value[x + ox][y + oy] = (bits & 3) as u8;
                bits >>= 2;
            }
        }
    }
}

fn cell_weight(g: &Grid, x: usize, y: usize) -> i32 {
    const LEVELS: [i32; 4] = [0, 3, 5, 8];
    let level = |x: usize, y: usize| LEVELS[g.value[x][y] as usize];
    let layout = g.layout[x][y];
    if layout == 0 || (x ^ y) & 1 == 0 {
        return level(x, y);
    }
    match layout {
        1 => (level(x, y - 1) + level(x, y + 1) + level(x - 1, y) + level(x + 1, y) + 2) / 4,
        2 => (level(x - 1, y) + level(x + 1, y) + 1) / 2,
        _ => (level(x, y - 1) + level(x, y + 1) + 1) / 2,
    }
}

// Morton index of a block at (bx, by) in a grid of nbx x nby blocks.
fn morton_index(nbx: usize, nby: usize, bx: usize, by: usize) -> usize {
    let (min_dim, mut high) = if nby < nbx { (nby, bx) } else { (nbx, by) };
    let (mut out, mut src, mut dst, mut shift) = (0usize, 1usize, 1usize, 0u32);
    while src < min_dim {
        if by & src != 0 {
            out |= dst;
        }
        if bx & src != 0 {
            out |= dst << 1;
        }
        src <<= 1;
        dst <<= 2;
        shift += 1;
    }
    high >>= shift;
    out | (high << (2 * shift))
}

pub fn decode(data: &[u8], w: u32, h: u32) -> Result<ImageRGBA> {
    const TRUNCATED: &str = "PVRTC 2bpp payload is truncated";
    // Images smaller than 16 x 8 are decoded at that size and cropped.
    let (canvas_w, canvas_h) = (w.max(16) as usize, h.max(8) as usize);
    let (nbx, nby) = (canvas_w / BLOCK_W, canvas_h / BLOCK_H);
    if data.len() < nbx * nby * 8 {
        return Err(TRUNCATED.into());
    }
    let read_block = |bx: usize, by: usize| -> Result<(u32, u32)> {
        let at = morton_index(nbx, nby, bx, by) * 8;
        let b = data.get(at..at + 8).ok_or(TRUNCATED)?;
        Ok((crate::rd32(b, 0), crate::rd32(b, 4))) // modulation bits, colour word
    };

    let mut canvas = vec![255u8; canvas_w * canvas_h * 4];

    // Each 2 x 2 group of blocks (P top-left, Q top-right, R bottom-left, S bottom-right) gives a 16 x 8 grid of
    // modulation cells, and an 8 x 4 colour tile for P. Each of the four blocks keeps one quadrant of its tile.
    for gy in 0..nby {
        for gx in 0..nbx {
            let (px, py) = ((gx + nbx - 1) % nbx, (gy + nby - 1) % nby);
            let (qx, ry) = (gx % nbx, gy % nby);
            let (qy, rx, sx, sy) = (py, px, qx, ry);
            let (p, q, r, s) = (read_block(px, py)?, read_block(qx, qy)?, read_block(rx, ry)?, read_block(sx, sy)?);

            let mut grid = Grid::default();
            add_block_modulation(&mut grid, p.1, p.0, 0, 0);
            add_block_modulation(&mut grid, q.1, q.0, 8, 0);
            add_block_modulation(&mut grid, r.1, r.0, 0, 4);
            add_block_modulation(&mut grid, s.1, s.0, 8, 4);

            let low_a = spread_colour(colour_a(p.1), colour_a(q.1), colour_a(r.1), colour_a(s.1));
            let low_b = spread_colour(colour_b(p.1), colour_b(q.1), colour_b(r.1), colour_b(s.1));

            let mut tile = [[0i32; 3]; BLOCK_W * BLOCK_H];
            for y in 0..BLOCK_H {
                for x in 0..BLOCK_W {
                    let weight = cell_weight(&grid, x + 4, y + 2);
                    let i = y * BLOCK_W + x;
                    for c in 0..3 {
                        tile[i][c] = (low_a[i][c] * (8 - weight) + low_b[i][c] * weight) / 8;
                    }
                }
            }

            let mut place = |bx: usize, by: usize, ox: usize, oy: usize, c: [i32; 3]| {
                let at = ((by * BLOCK_H + oy) * canvas_w + bx * BLOCK_W + ox) * 4;
                for i in 0..3 {
                    canvas[at + i] = c[i].clamp(0, 255) as u8;
                }
                canvas[at + 3] = 255;
            };
            // Quadrant of the tile that belongs to each block of the group.
            for y in 0..2 {
                for x in 0..4 {
                    place(px, py, x + 4, y + 2, tile[y * BLOCK_W + x]);
                    place(qx, qy, x, y + 2, tile[y * BLOCK_W + x + 4]);
                    place(rx, ry, x + 4, y, tile[(y + 2) * BLOCK_W + x]);
                    place(sx, sy, x, y, tile[(y + 2) * BLOCK_W + x + 4]);
                }
            }
        }
    }

    let mut out = ImageRGBA::new(w, h);
    let row = w as usize * 4;
    for y in 0..h as usize {
        out.pixels[y * row..][..row].copy_from_slice(&canvas[y * canvas_w * 4..][..row]);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    // Port of tests/test_pvrtc2.cpp. Block layout (8 bytes): modulation word, then colour word (colour A low 16 bits,
    // colour B high 16 bits).
    use super::decode;

    fn blocks(modulation: u32, colour: u32) -> Vec<u8> {
        [modulation.to_le_bytes(), colour.to_le_bytes()].concat().repeat(4)
    }

    fn check_uniform(modulation: u32, colour: u32, expected: [u8; 4]) {
        let img = decode(&blocks(modulation, colour), 16, 8).unwrap();
        assert_eq!((img.width, img.height), (16, 8));
        assert!(img.pixels.chunks_exact(4).all(|p| p == expected));
    }

    #[test]
    fn modulation_zero_gives_colour_a() {
        check_uniform(0, 0xFC00FC00, [255, 0, 0, 255]);
    }

    #[test]
    fn modulation_one_gives_colour_b() {
        check_uniform(0xFFFFFFFF, 0x801FFC00, [0, 0, 255, 255]);
    }

    #[test]
    fn truncated_payload_is_refused() {
        assert!(decode(&[0; 16], 16, 8).unwrap_err().contains("truncated"));
    }
}
