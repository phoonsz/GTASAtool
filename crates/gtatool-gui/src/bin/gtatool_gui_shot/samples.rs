//! Generated sample files (no game data) for the harness's `samples DIR` word.
use gtacore::archive::img::Archive;
use gtacore::texture::db::hash16;
use std::path::Path;

fn put32(o: &mut Vec<u8>, v: u32) {
    o.extend_from_slice(&v.to_le_bytes());
}
fn put16(o: &mut Vec<u8>, v: u16) {
    o.extend_from_slice(&v.to_le_bytes());
}
fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}
fn chunk(kind: u32, body: &[u8]) -> Vec<u8> {
    let mut o = words(&[kind, body.len() as u32, 0x1803FFFF]);
    o.extend_from_slice(body);
    o
}

fn plain_clump(payload: usize) -> Vec<u8> {
    let mut child = words(&[1, payload as u32, 0x1803FFFF]);
    child.resize(child.len() + payload, 0xAA);
    chunk(0x10, &child)
}

/// Mobile clump with one native geometry (a quad), as in the tests.
fn wdgl_clump() -> Vec<u8> {
    let mut st = words(&[0x0103008B, 2, 4, 1]);
    st.resize(40, 0);
    let mut native = words(&[3]);
    for (id, kind, normalized, components, offset) in [(0, 0, 0, 3, 0), (1, 3, 0, 2, 12), (3, 2, 1, 4, 16)] {
        native.extend(words(&[id, kind, normalized, components, 20, offset]));
    }
    let positions: [[f32; 3]; 4] = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0], [2.0, 2.0, 0.0]];
    let uvs: [[u16; 2]; 4] = [[0, 0], [512, 0], [0, 512], [512, 512]];
    for (position, uv) in positions.iter().zip(uvs) {
        for f in position {
            put32(&mut native, f.to_bits());
        }
        put16(&mut native, uv[0]);
        put16(&mut native, uv[1]);
        put32(&mut native, 0xFF0080FF);
    }
    let mut bin_mesh = words(&[1, 1, 4, 4, 1]);
    for i in 0..4 {
        put16(&mut bin_mesh, i);
    }
    let mut tex = chunk(1, &words(&[0x1106]));
    tex.extend(chunk(2, b"tex1\0\0\0\0"));
    tex.extend(chunk(2, &[0; 4]));
    tex.extend(chunk(3, &[]));
    let mut material = chunk(1, &[0; 28]);
    material.extend(chunk(6, &tex));
    material.extend(chunk(3, &[]));
    let mut materials = chunk(1, &words(&[1, 0xFFFFFFFF]));
    materials.extend(chunk(7, &material));
    let mut extension = chunk(0x50E, &bin_mesh);
    extension.extend(chunk(0x510, &native));
    let mut geometry = chunk(1, &st);
    geometry.extend(chunk(8, &materials));
    geometry.extend(chunk(3, &extension));
    let mut list = chunk(1, &words(&[1]));
    list.extend(chunk(0x0F, &geometry));
    let mut body = chunk(1, &words(&[1, 0, 0]));
    let mut frames = words(&[1]);
    frames.resize(60, 0);
    body.extend(chunk(0x0E, &chunk(1, &frames)));
    body.extend(chunk(0x1A, &list));
    let mut atomic = chunk(1, &words(&[0, 0, 5, 0]));
    atomic.extend(chunk(3, &[]));
    body.extend(chunk(0x14, &atomic));
    body.extend(chunk(3, &[]));
    chunk(0x10, &body)
}

fn native_texture(name: &str, w: u16, h: u16, variant: u8) -> Vec<u8> {
    let mut pixels = Vec::new();
    for y in 0..i32::from(h) {
        for x in 0..i32::from(w) {
            let odd = ((x / 8) + (y / 8)) & 1 != 0;
            let r = if variant == 0 { x * 255 / (i32::from(w) - 1) } else if odd { 230 } else { 40 };
            let g = if variant == 0 { y * 255 / (i32::from(h) - 1) } else { 120 };
            let b = if variant == 0 { 140 } else if odd { 60 } else { 200 };
            pixels.extend_from_slice(&[b as u8, g as u8, r as u8, 255]);
        }
    }
    let mut st = words(&[9]);
    st.extend_from_slice(&[0x32, 0x11, 0, 0]);
    let mut padded = name.as_bytes().to_vec();
    padded.resize(32, 0);
    st.extend(padded);
    st.resize(72, 0);
    put32(&mut st, 0x0500);
    put32(&mut st, 21);
    put16(&mut st, w);
    put16(&mut st, h);
    st.extend_from_slice(&[32, 1, 4, 1]);
    put32(&mut st, pixels.len() as u32);
    st.extend(pixels);
    let mut body = chunk(1, &st);
    body.extend(chunk(3, &[]));
    chunk(0x15, &body)
}

fn txd_of(textures: &[Vec<u8>]) -> Vec<u8> {
    let mut st = Vec::new();
    put16(&mut st, textures.len() as u16);
    put16(&mut st, 2);
    let mut body = chunk(1, &st);
    for t in textures {
        body.extend_from_slice(t);
    }
    body.extend(chunk(3, &[]));
    chunk(0x16, &body)
}

fn write(path: &Path, data: &[u8]) -> Result<(), String> {
    std::fs::write(path, data).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

fn folder(path: &Path) -> Result<(), String> {
    std::fs::create_dir_all(path).map_err(|e| format!("cannot create {}: {e}", path.display()))
}

/// A tiny texture database (name.txt + name.dxt.dat/.toc, RGBA8888 records).
fn texdb(dir: &Path, with_affiliate: bool) -> Result<(), String> {
    folder(dir)?;
    let specs: [(&str, u16, u16); 5] =
        [("cj_cj_skin", 64, 32), ("cj_cj_check", 32, 32), ("cj_cj_logo", 32, 32), ("vegas_wall", 64, 64), ("vegas_roof", 16, 16)];
    let (mut txt, mut dat, mut offsets) = (String::new(), Vec::new(), Vec::new());
    for (name, w, h) in specs {
        txt += &format!("\"{name}\" width={w} height={h}\r\n");
        offsets.push(dat.len() as u32);
        put16(&mut dat, hash16(name.as_bytes()));
        put16(&mut dat, 0x1401);
        put16(&mut dat, w);
        put16(&mut dat, h);
        put32(&mut dat, u32::from(w) * u32::from(h) * 4 + 4);
        put32(&mut dat, 0);
        for y in 0..h {
            for x in 0..w {
                dat.extend_from_slice(&[(x * 4) as u8, (y * 4) as u8, 90, 255]);
            }
        }
    }
    if with_affiliate {
        txt += "\"cj_cj_alias\" \"affiliate=cj_cj_logo\"\r\n";
    }
    let mut toc = words(&[dat.len() as u32]);
    toc.extend(words(&offsets));
    if with_affiliate {
        put32(&mut toc, u32::MAX);
    }
    write(&dir.join("gta_sample.txt"), txt.as_bytes())?;
    write(&dir.join("gta_sample.dxt.dat"), &dat)?;
    write(&dir.join("gta_sample.dxt.toc"), &toc)
}

fn bmp(file: &Path, w: u32, h: u32, r: u8, g: u8, b: u8) -> Result<(), String> {
    let stride = (w * 3 + 3) & !3;
    let mut o = b"BM".to_vec();
    o.extend(words(&[54 + stride * h, 0, 54, 40, w, h]));
    put16(&mut o, 1);
    put16(&mut o, 24);
    o.extend(words(&[0, stride * h, 2835, 2835, 0, 0]));
    for _ in 0..h {
        for x in 0..w {
            o.extend_from_slice(&[b, g, (u32::from(r) + x) as u8]);
        }
        o.resize(o.len() + (stride - w * 3) as usize, 0);
    }
    write(file, &o)
}

pub fn make(dir: &Path) -> Result<(), String> {
    texdb(&dir.join("db"), false)?;
    // a second database with an affiliate row, plus the images the editing scenarios drop into it
    texdb(&dir.join("dbaff"), true)?;
    let images = dir.join("images");
    folder(&images)?;
    bmp(&images.join("cj_cj_check.bmp"), 48, 48, 200, 30, 30)?; // replaces a 32x32 texture with a different size
    bmp(&images.join("brand_new.bmp"), 16, 16, 20, 200, 20)?; // not in the database: added
    bmp(&images.join("cj_cj_alias.bmp"), 32, 32, 30, 30, 200)?; // an affiliate of cj_cj_logo
    bmp(&images.join("cj_cj_logo.bmp"), 32, 32, 90, 90, 90)?; // ... and so does this one; the exact name wins
    bmp(&images.join("vegas_roof.bmp"), 16, 16, 10, 10, 250)?;
    write(&images.join("notes.doc"), b"hi")?; // not an image: ignored
    folder(&dir.join("folder"))?;
    bmp(&dir.join("folder/vegas_wall.bmp"), 64, 64, 255, 128, 0)?; // for 'replace many from a folder'
    bmp(&dir.join("folder/vegas_roof.bmp"), 16, 16, 255, 0, 128)?;

    let mut a = Archive::parse(b"VER2\0\0\0\0")?;
    a.add("cj.dff", wdgl_clump())?;
    a.add(
        "cj.txd",
        txd_of(&[native_texture("cj_skin", 128, 64, 0), native_texture("cj_check", 64, 64, 1), native_texture("cj_logo", 32, 32, 0)]),
    )?;
    a.add("elegant.dff", plain_clump(5000))?;
    a.add("elegant.txd", txd_of(&[native_texture("elegant92body128", 128, 128, 1)]))?;
    a.add("hydra.dff", plain_clump(20000))?;
    let mut broken = plain_clump(3000);
    broken.truncate(broken.len() - 1500);
    a.add("broken.dff", broken)?;
    a.add("ammu.col", vec![0x11; 4096])?;
    a.add("countn2.ipl", vec![0x22; 1800])?;
    for i in 1..=12 {
        a.add(&format!("lod_{i}.dff"), plain_clump(800 * i))?;
    }
    write(&dir.join("sample.img"), &a.build()?)?;
    write(&dir.join("cj.dff"), &wdgl_clump())?;
    write(&dir.join("extra.txd"), &txd_of(&[native_texture("extra_a", 64, 64, 0)]))?;
    write(&dir.join("newmodel.dff"), &plain_clump(2500))?;
    write(&dir.join("elegant.dff"), &plain_clump(5200))?;
    write(&dir.join("cj.txd"), &txd_of(&[native_texture("cj_skin", 128, 64, 1)]))
}
