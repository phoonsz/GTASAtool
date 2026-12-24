//! Building and updating the .txt rows of new and replaced textures.
// Derived from MobileTexDBEditor by rod1onov98, https://github.com/rod1onov98/MobileTexDBEditor
// Copyright (c) 2026 rod1onov98, MIT License: see LICENSE-MobileTexDBEditor in the texture folder.
use super::*;

pub(super) fn make_image_line(name: &str, image: &ImageRGBA, alpha_mode: i32, source_hash: Option<u32>, chain: bool) -> String {
    let mut s = format!("\"{name}\" width={} height={}", image.width, image.height);
    if let Some(h) = source_hash {
        s.push_str(&format!(" png={h:08x}"));
    }
    // A row without mipmode has a mip chain; mipmode=0 says it has none.
    let mip = if chain { "" } else { " mipmode=0" };
    s.push_str(&format!(" img={:08x}{mip} alphamode={alpha_mode}", image_hash(image)));
    s
}

pub(super) fn update_image_line(line: &str, image: &ImageRGBA, source_hash: Option<u32>, chain: bool) -> String {
    let mut line = text::remove_property(line, "affiliate");
    line = text::set_property(&line, "width", &image.width.to_string());
    line = text::set_property(&line, "height", &image.height.to_string());
    // png= / img= fingerprint the source image. A stale png= is dropped when the new file's hash is not known.
    line = match source_hash {
        Some(h) => text::set_property_after(&line, "png", &format!("{h:08x}"), "height"),
        None => text::remove_property(&line, "png"),
    };
    let img_after = if text::get_property(&line, "png").is_some() { "png" } else { "height" };
    line = text::set_property_after(&line, "img", &format!("{:08x}", image_hash(image)), img_after);
    // Where mip chains are written the row keeps saying what it said.
    if !chain {
        line = text::set_property(&line, "mipmode", "0");
    }
    if image.has_alpha() && text::get_property(&line, "alphamode").is_none() {
        line = text::set_property(&line, "alphamode", "2");
    }
    line
}

/// The levels below `img` down to 1x1, each `shrink_image` of the whole picture. For power-of-two sizes the boxes of a
/// level are four boxes of the level above it, so their sums are added up instead of read again.
pub(super) fn mip_chain(img: &ImageRGBA) -> Vec<ImageRGBA> {
    let (mut w, mut h) = (img.width, img.height);
    let mut out = Vec::new();
    let nested = w.is_power_of_two() && h.is_power_of_two() && w <= 4096 && h <= 4096; // sums fit u32
    let mut sums: Vec<[u32; 4]> = if nested { img.pixels.chunks_exact(4).map(|p| [0, 1, 2, 3].map(|c| u32::from(p[c]))).collect() } else { Vec::new() };
    while w > 1 || h > 1 {
        let (above, dx, dy) = (w as usize, if w > 1 { 2 } else { 1 }, if h > 1 { 2 } else { 1 });
        (w, h) = ((w / 2).max(1), (h / 2).max(1));
        if !nested {
            out.push(shrink_image(img, w, h));
            continue;
        }
        let mut next = Vec::with_capacity(w as usize * h as usize);
        for y in 0..h as usize {
            for x in 0..w as usize {
                let mut sum = [0u32; 4];
                for yy in 0..dy {
                    for xx in 0..dx {
                        let s = &sums[(y * dy + yy) * above + x * dx + xx];
                        for c in 0..4 {
                            sum[c] += s[c];
                        }
                    }
                }
                next.push(sum);
            }
        }
        sums = next;
        let n = img.width / w * (img.height / h);
        let mut level = ImageRGBA::new(w, h);
        for (p, s) in level.pixels.chunks_exact_mut(4).zip(&sums) {
            for c in 0..4 {
                p[c] = ((u64::from(s[c]) + u64::from(n / 2)) / u64::from(n)) as u8;
            }
        }
        out.push(level);
    }
    out
}

// Box-filters `src` down to w x h (both >= 1). Used for the small mip stored in a .tmb record.
pub(super) fn shrink_image(src: &ImageRGBA, w: u32, h: u32) -> ImageRGBA {
    let mut out = ImageRGBA::new(w, h);
    let span = |i: u32, n: u32, src_n: u32| {
        let from = (u64::from(i) * u64::from(src_n) / u64::from(n)) as u32;
        (from, (from + 1).max((u64::from(i + 1) * u64::from(src_n) / u64::from(n)) as u32))
    };
    for y in 0..h {
        let (y0, y1) = span(y, h, src.height);
        for x in 0..w {
            let (x0, x1) = span(x, w, src.width);
            let mut sum = [0u64; 4];
            for yy in y0..y1 {
                for xx in x0..x1 {
                    let s = (yy as usize * src.width as usize + xx as usize) * 4;
                    for c in 0..4 {
                        sum[c] += u64::from(src.pixels[s + c]);
                    }
                }
            }
            let n = u64::from(y1 - y0) * u64::from(x1 - x0);
            let d = (y as usize * w as usize + x as usize) * 4;
            for c in 0..4 {
                out.pixels[d + c] = ((sum[c] + n / 2) / n) as u8;
            }
        }
    }
    out
}
