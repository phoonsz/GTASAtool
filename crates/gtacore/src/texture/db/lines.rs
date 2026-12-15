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
