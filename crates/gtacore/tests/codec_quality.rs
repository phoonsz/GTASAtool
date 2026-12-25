//! PVRTC decoding (hand-made blocks, golden hashes from an independent decoder) and the quality of the PVRTC and DXT
//! encoders on generated images (DECISIONS 111, 112, 113).
use gtacore::texture::codec::*;
use gtacore::texture::text::Endian;
use gtacore::texture::{encode_pvrtc_chain, encode_pvrtc_level, ImageRGBA};

fn fnv(d: &[u8]) -> u64 {
    d.iter().fold(0xcbf29ce484222325u64, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100000001b3))
}

fn blocks(modulation: u32, colour: u32, n: usize) -> Vec<u8> {
    [modulation.to_le_bytes(), colour.to_le_bytes()].concat().repeat(n)
}

fn psnr(a: &ImageRGBA, b: &ImageRGBA, ch: std::ops::Range<usize>) -> f64 {
    let (mut se, mut n) = (0f64, 0f64);
    for (p, q) in a.pixels.chunks_exact(4).zip(b.pixels.chunks_exact(4)) {
        for c in ch.clone() {
            let d = f64::from(p[c]) - f64::from(q[c]);
            se += d * d;
            n += 1.0;
        }
    }
    if se == 0.0 {
        99.0
    } else {
        10.0 * (255.0 * 255.0 / (se / n)).log10()
    }
}

fn synth(kind: &str, n: u32) -> ImageRGBA {
    let mut im = ImageRGBA::new(n, n);
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = (x as f32 / n as f32, y as f32 / n as f32);
            let p: [u8; 4] = match kind {
                "gradient" => [(fx * 255.0) as u8, (fy * 255.0) as u8, ((fx + fy) * 127.0) as u8, 255],
                "text" => {
                    let on = ((x / 3 + y / 5) % 7 < 2) || (x % 16 < 2 && y % 8 < 6);
                    if on { [20, 20, 20, 255] } else { [240, 235, 220, 255] }
                }
                "cutout" => {
                    let d = ((fx - 0.5).powi(2) + (fy - 0.5).powi(2)).sqrt();
                    [200, 60, 30, if d < 0.3 { 255 } else { 0 }]
                }
                _ => [0, 0, 0, 255],
            };
            im.pixels[((y * n + x) * 4) as usize..][..4].copy_from_slice(&p);
        }
    }
    im
}

fn flat(n: u32, c: [u8; 4]) -> ImageRGBA {
    ImageRGBA { width: n, height: n, pixels: c.repeat((n * n) as usize) }
}

// ---- decoder: hand-made blocks (colour word: A in the low half, B in the high half) ----

#[test]
fn pvrtc4_opaque_555_endpoints_and_the_modulation_weights() {
    // A = RGB554 red (bit 15 set, r=31), B = RGB555 blue; the reference scaling turns 31 into 255.
    let col = 0x801F_FC00u32;
    let at = |m: u32| decode_pvrtc(&blocks(m, col, 4), 8, 8, true).unwrap().pixels[..4].to_vec();
    assert_eq!(at(0x0000_0000), [255, 0, 0, 255]); // code 0: A
    assert_eq!(at(0xFFFF_FFFF), [0, 0, 255, 255]); // code 3: B
    assert_eq!(at(0x5555_5555), [159, 0, 95, 255]); // code 1: 3/8 of B
    assert_eq!(at(0xAAAA_AAAA), [95, 0, 159, 255]); // code 2: 5/8 of B
}

#[test]
fn pvrtc4_translucent_4443_endpoints_keep_the_reference_alpha_scale() {
    // Both endpoints ARGB (bit 15 clear): alpha 7 of 3 bits is used as 14 of 15, so it reads 238, not 255.
    let col = 0x7F00_7F00u32;
    let img = decode_pvrtc(&blocks(0, col, 4), 8, 8, true).unwrap();
    assert!(img.pixels.chunks_exact(4).all(|p| p == [255, 0, 0, 238]));
    // Alpha 0 stays 0.
    let img = decode_pvrtc(&blocks(0, 0x0F00_0F00, 4), 8, 8, true).unwrap();
    assert!(img.pixels.chunks_exact(4).all(|p| p == [255, 0, 0, 0]));
}

#[test]
fn pvrtc4_punch_through_mode_makes_code_2_clear_and_half_mixed() {
    // Mode bit (bit 0 of colour A) set: weights 0, 4, 4, 8 and code 2 has alpha 0.
    let col = 0x801F_FC01u32;
    let img = decode_pvrtc(&blocks(0xAAAA_AAAA, col, 4), 8, 8, true).unwrap();
    assert!(img.pixels.chunks_exact(4).all(|p| p == [127, 0, 127, 0]));
    let img = decode_pvrtc(&blocks(0x5555_5555, col, 4), 8, 8, true).unwrap();
    assert!(img.pixels.chunks_exact(4).all(|p| p == [127, 0, 127, 255]));
}

#[test]
fn pvrtc2_direct_bits_and_the_mode_bit_cells() {
    // Direct mode: one bit per pixel, 0 = A, 1 = B.
    let col = 0x801F_FC00u32;
    let img = decode_pvrtc(&blocks(0x0000_0001, col, 4), 16, 8, false).unwrap();
    assert_eq!(&img.pixels[..4], &[0, 0, 255, 255]); // pixel 0 is B
    assert_eq!(&img.pixels[4..8], &[255, 0, 0, 255]); // pixel 1 is A
    // Interpolated mode (colour A bit 0): code 0 cells everywhere give A, all cells 3 (bits 1x) give B.
    let img = decode_pvrtc(&blocks(0, col | 1, 4), 16, 8, false).unwrap();
    assert!(img.pixels.chunks_exact(4).all(|p| p == [255, 0, 0, 255]));
    let img = decode_pvrtc(&blocks(0xFFFF_FFFE, col | 1, 4), 16, 8, false).unwrap();
    assert!(img.pixels.chunks_exact(4).all(|p| p == [0, 0, 255, 255]));
}

#[test]
fn pvrtc_decoding_wraps_around_the_edges() {
    // A 16 x 8 4bpp texture has 4 x 2 blocks; the blocks at the left edge blend with the ones at the right edge.
    // Left half red, right half blue (A = B per block): the seam is at x = 8 and the wrap seam at x = 0 / 15.
    let red = blocks(0, 0x83E0_83E0 & 0xFFFF_FFFF, 1);
    let blue = blocks(0, 0x801F_801F, 1);
    let mut data = Vec::new();
    // Morton order of 4 x 2 blocks: (0,0),(0,1),(1,0),(1,1),(2,0),(2,1),(3,0),(3,1) with x in the odd bits.
    for bx in 0..4 {
        for _ in 0..2 {
            data.extend(if bx < 2 { &red } else { &blue });
        }
    }
    let img = decode_pvrtc(&data, 16, 8, true).unwrap();
    let px = |x: usize| img.pixels[(3 * 16 + x) * 4..][..4].to_vec();
    // Pixel 0 sits between the last (blue) and first (red) block centres: a mix, not pure red.
    assert!(px(0)[2] > 0 && px(0)[1] > 0, "wrap blends the right edge into the left: {:?}", px(0));
    assert!(px(15)[2] > 0, "and the left edge into the right: {:?}", px(15));
    assert_eq!(px(4)[2], 0); // inside the red area nothing leaks
}

#[test]
fn pvrtc_decoders_match_an_independent_decoder_on_fixed_noise() {
    // Hashes of the RGBA output of texture2ddecoder 0.1.2 on the same bytes (made once, outside the project).
    let noise = |n: usize| -> Vec<u8> { (0..n).map(|i| ((i as u32).wrapping_mul(2654435761) >> 13) as u8).collect() };
    let img = decode_pvrtc(&noise(16 * 16 / 2), 16, 16, true).unwrap();
    assert_eq!(fnv(&img.pixels), 0x627b5dc46bea9976);
    let img = decode_pvrtc(&noise(32 * 16 / 4), 32, 16, false).unwrap();
    assert_eq!(fnv(&img.pixels), 0x111f3887140380a8);
}

// ---- encoder quality ----

#[test]
fn pvrtc4_round_trip_quality_on_generated_images() {
    for (kind, floor) in [("gradient", 33.0), ("text", 35.0)] {
        let src = synth(kind, 64);
        let enc = encode_pvrtc_level(&src, true).unwrap();
        assert_eq!(enc.len(), encoded_mip_size(ENC_PVRTC4_RGBA, 64, 64));
        let dec = decode_pvrtc(&enc, 64, 64, true).unwrap();
        let p = psnr(&dec, &src, 0..3);
        assert!(p > floor, "{kind}: {p:.1} dB");
        assert!(dec.pixels.chunks_exact(4).all(|q| q[3] == 255), "{kind}: an opaque image stays opaque");
    }
}

#[test]
fn pvrtc2_round_trip_quality_on_generated_images() {
    for (kind, floor) in [("gradient", 30.0), ("text", 34.0)] {
        let src = synth(kind, 64);
        let enc = encode_pvrtc_level(&src, false).unwrap();
        assert_eq!(enc.len(), encoded_mip_size(ENC_PVRTC2_RGB, 64, 64));
        let p = psnr(&decode_pvrtc(&enc, 64, 64, false).unwrap(), &src, 0..3);
        assert!(p > floor, "{kind}: {p:.1} dB");
    }
}

#[test]
fn pvrtc4_cutout_alpha_is_exact_zero_or_full() {
    // Hard 0 / 255 alpha uses opaque endpoints with the punch-through table: no grey halo, and 255 really is 255.
    let src = synth("cutout", 64);
    let dec = decode_pvrtc(&encode_pvrtc_level(&src, true).unwrap(), 64, 64, true).unwrap();
    let wrong = dec.pixels.chunks_exact(4).zip(src.pixels.chunks_exact(4)).filter(|(d, s)| d[3] != s[3]).count();
    assert!(wrong * 50 < 64 * 64, "{wrong} alpha texels differ of 4096");
}

#[test]
fn pvrtc_flat_images_and_tiny_sizes_round_trip() {
    for (w, h, four) in [(4u32, 4u32, true), (8, 8, true), (2, 2, true), (8, 4, false), (16, 8, false), (1, 1, true)] {
        let src = ImageRGBA { width: w, height: h, pixels: [100u8, 150, 200, 255].repeat((w * h) as usize) };
        let enc = encode_pvrtc_level(&src, four).unwrap();
        assert_eq!(enc.len(), encoded_mip_size(if four { ENC_PVRTC4_RGBA } else { ENC_PVRTC2_RGB }, w, h));
        let dec = decode_pvrtc(&enc, w, h, four).unwrap();
        assert!(psnr(&dec, &src, 0..3) > 38.0, "{w}x{h} {four}");
    }
}

#[test]
fn pvrtc_refuses_sizes_that_are_not_powers_of_two_and_chains_every_level() {
    assert!(encode_pvrtc_level(&flat(24, [1, 2, 3, 255]), true).is_err());
    let chain = encode_pvrtc_chain(&flat(16, [10, 20, 30, 255]), true).unwrap();
    let expect: usize = [16u32, 8, 4, 2, 1].iter().map(|&n| encoded_mip_size(ENC_PVRTC4_RGBA, n, n)).sum();
    assert_eq!(chain.len(), expect);
}

#[test]
fn dxt_pictures_that_end_inside_a_block_are_cut_off_there() {
    let whole = synth("text", 8);
    let decode = |data: &[u8], dxt5, w, h| if dxt5 { decode_dxt5(data, w, h, Endian::Little) } else { decode_dxt1(data, w, h, Endian::Little) }.unwrap();
    for dxt5 in [false, true] {
        let data = encode_dxt_level(&whole, dxt5);
        let (full, part) = (decode(&data, dxt5, 8, 8), decode(&data, dxt5, 5, 6));
        for y in 0..6 {
            assert_eq!(part.pixels[y * 20..][..20], full.pixels[y * 32..][..20]);
        }
    }
}

#[test]
fn one_colour_uses_the_shades_between_the_endpoints() {
    // 565 alone is up to 4 off; a mix of two endpoints comes closer
    let far = |c: [u8; 4]| {
        let out = decode_dxt1(&encode_dxt_level(&flat(4, c), false), 4, 4, Endian::Little).unwrap();
        (0..3).map(|k| out.pixels[k].abs_diff(c[k])).max().unwrap()
    };
    for v in 0..=255 {
        assert!(far([v, 255 - v, v / 2, 255]) <= 2, "{v}: {}", far([v, 255 - v, v / 2, 255]));
    }
}

#[test]
fn dxt1_holes_are_exact_and_opaque_dxt1_has_none() {
    let mut img = synth("text", 16);
    img.pixels.chunks_exact_mut(4).enumerate().for_each(|(n, p)| p[3] = if n % 5 == 0 || n / 16 < 4 { 0 } else { 255 });
    let out = decode_dxt1(&encode_dxt1_with_holes(&img), 16, 16, Endian::Little).unwrap();
    assert!(out.pixels.chunks_exact(4).zip(img.pixels.chunks_exact(4)).all(|(a, b)| a[3] == b[3]));
    // black and two colours tempt the encoder to use the clear index as black
    let mut dark = synth("text", 16);
    dark.pixels.chunks_exact_mut(4).step_by(3).for_each(|p| p.copy_from_slice(&[0, 0, 0, 255]));
    let out = decode_dxt1(&encode_dxt_level(&dark, false), 16, 16, Endian::Little).unwrap();
    assert!(out.pixels.chunks_exact(4).all(|p| p[3] == 255));
}

#[test]
fn eight_or_fewer_alpha_values_on_a_line_are_exact() {
    let mut img = flat(4, [9, 9, 9, 255]);
    for (n, p) in img.pixels.chunks_exact_mut(4).enumerate() {
        p[3] = [0, 255, 40, 80, 120, 200][n % 6]; // the four steps from 40 to 200 are 40, 72, 104, 136, 168, 200
    }
    let out = decode_dxt5(&encode_dxt_level(&img, true), 4, 4, Endian::Little).unwrap();
    let worst = out.pixels.chunks_exact(4).zip(img.pixels.chunks_exact(4)).map(|(a, b)| a[3].abs_diff(b[3])).max().unwrap();
    assert!(worst <= 16, "{worst}");
    for (n, p) in img.pixels.chunks_exact_mut(4).enumerate() {
        p[3] = 30 + 28 * (n % 8) as u8;
    }
    assert_eq!(decode_dxt5(&encode_dxt_level(&img, true), 4, 4, Endian::Little).unwrap().pixels[3..].iter().step_by(4).collect::<Vec<_>>(), img.pixels[3..].iter().step_by(4).collect::<Vec<_>>());
}

/// Every pair of endpoints of a small set, tried one by one: the encoder is never worse than those.
#[test]
fn dxt_blocks_are_as_good_as_a_search_of_endpoints() {
    let mut x = 7u32;
    let mut next = |n: u32| {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (x >> 16) % n
    };
    for _ in 0..40 {
        let few: Vec<[u8; 4]> = (0..4).map(|_| [next(256) as u8, next(256) as u8, next(256) as u8, 255]).collect();
        let img = ImageRGBA { width: 4, height: 4, pixels: (0..16).flat_map(|_| few[next(4) as usize]).collect() };
        let error = |data: &[u8]| {
            let d = decode_dxt1(data, 4, 4, Endian::Little).unwrap();
            d.pixels.iter().zip(&img.pixels).map(|(a, b)| u64::from(a.abs_diff(*b)).pow(2)).sum::<u64>()
        };
        let own = error(&encode_dxt_level(&img, false));
        // the block's own colours as endpoints, each pixel with its best index
        for a in &few {
            for b in &few {
                let word = |c: &[u8; 4]| (u16::from(c[0] >> 3) << 11) | (u16::from(c[1] >> 2) << 5) | u16::from(c[2] >> 3);
                let (c0, c1) = (word(a).max(word(b)), word(a).min(word(b)));
                if c0 == c1 {
                    continue;
                }
                let block = |bits: u32| [&c0.to_le_bytes()[..], &c1.to_le_bytes(), &bits.to_le_bytes()].concat();
                let shown = [0u32, 0x5555_5555, 0xAAAA_AAAA, 0xFFFF_FFFF].map(|bits| decode_dxt1(&block(bits), 4, 4, Endian::Little).unwrap());
                let best: u64 = (0..16)
                    .map(|n| shown.iter().map(|s| (0..3).map(|c| u64::from(s.pixels[n * 4 + c].abs_diff(img.pixels[n * 4 + c])).pow(2)).sum::<u64>()).min().unwrap())
                    .sum();
                assert!(own <= best, "{own} against {best}");
            }
        }
    }
}

#[test]
fn dxt_encoder_quality_on_generated_images() {
    for (kind, floor) in [("gradient", 37.0), ("text", 40.0)] {
        let src = synth(kind, 64);
        let dec = decode_dxt1(&encode_dxt_level(&src, false), 64, 64, Endian::Little).unwrap();
        let p = psnr(&dec, &src, 0..3);
        assert!(p > floor, "{kind}: {p:.1} dB");
    }
    // DXT5 alpha with exact 0 and 255 plus a soft ramp.
    let mut src = synth("gradient", 32);
    for (i, p) in src.pixels.chunks_exact_mut(4).enumerate() {
        p[3] = match i % 32 {
            0..=7 => 0,
            8..=15 => 255,
            x => (x * 8) as u8,
        };
    }
    let dec = decode_dxt5(&encode_dxt_level(&src, true), 32, 32, Endian::Little).unwrap();
    assert!(psnr(&dec, &src, 3..4) > 40.0);
}

#[test]
fn pvrtc_flat_and_smooth_images_come_out_without_dither() {
    // A flat or smoothly changing area must get one modulation, not an alternation: no texel may differ from the mean of
    // its four neighbours by more than the colour quantisation allows (8 levels); the border is skipped, the picture does not tile (the 2bpp interpolated cells used to make a checkerboard).
    let mut ramp = ImageRGBA::new(64, 64);
    for y in 0..64usize {
        for x in 0..64usize {
            let v = (40 + x * 2 + y) as u8;
            ramp.pixels[(y * 64 + x) * 4..][..4].copy_from_slice(&[v, v / 2 + 30, 255 - v, 255]);
        }
    }
    for src in [flat(64, [90, 140, 200, 255]), ramp] {
        for four in [true, false] {
            let dec = decode_pvrtc(&encode_pvrtc_level(&src, four).unwrap(), 64, 64, four).unwrap();
            let mut worst = 0i32;
            for y in 10..54usize {
                for x in 10..54usize {
                    for c in 0..3 {
                        let v = |xx: usize, yy: usize| i32::from(dec.pixels[(yy * 64 + xx) * 4 + c]);
                        let mean4 = (v(x - 1, y) + v(x + 1, y) + v(x, y - 1) + v(x, y + 1)) / 4;
                        worst = worst.max((v(x, y) - mean4).abs());
                    }
                }
            }
            assert!(worst <= 8, "four={four} flat={}: a texel is {worst} off its neighbours", src.pixels[0] == src.pixels[4]);
        }
    }
}
