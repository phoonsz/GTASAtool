//! Development tool: runs the GTASAtool GUI without a window or GPU and writes screenshots as PPM. Dialogs are answered
//! from a script, textures live in memory, ImGui's draw lists are rasterised in software.
//!
//!   gtatool_gui_shot FONT.ttf SCRIPT...
//!   script words:  rename N NAME | quit | samples DIR | open FILE | drop FILE... | frames N | shot OUT.ppm | lang en|ru | select N
//!                  selectall | click X Y | validate | topc | tomobile | remove | import | adddialog | replace
//!                  save | saveas | extractall | answer-open FILE... | answer-save FILE | answer-folder DIR | yes
//!                  cancel | apply | allow-structure | force | settext TEXT | sort N asc|desc | datset LINE COL VALUE
//!                  datundo | datsection NAME | props | propsall | propssel | propsbatch N | state | batch | modaltext
mod samples;

use gtacore::texture::ImageRGBA;
use gtatool_gui::app::{App, ModalKind};
use gtatool_gui::platform::{FileFilter, Platform};
use gtatool_gui::text::Language;
use gtatool_gui::{clear_color, fonts, Theme};
use imgui::sys;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;

const WIDTH: usize = 1480;
const HEIGHT: usize = 900;
const FONT_TEXTURE: usize = 0x10000;

#[derive(Default)]
struct Script {
    open: VecDeque<PathBuf>,
    save: VecDeque<PathBuf>,
    folder: VecDeque<PathBuf>,
    textures: HashMap<usize, ImageRGBA>,
    next_id: usize,
}

struct Scripted(Rc<RefCell<Script>>);

/// The harness only reads uncompressed 24/32-bit BMP (what the samples hold); anything else is "not an image".
fn load_bmp(file: &Path) -> Result<ImageRGBA, String> {
    let b = std::fs::read(file).map_err(|e| e.to_string())?;
    if b.len() < 54 || &b[..2] != b"BM" {
        return Err(format!("not a BMP image: {}", file.display()));
    }
    let u32_at = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap_or_default());
    let (offset, w, h) = (u32_at(10) as usize, u32_at(18), u32_at(22));
    let bytes = usize::from(b[28]) / 8;
    if !(b[28] == 24 || b[28] == 32) || w == 0 || h == 0 || w > 8192 || h > 8192 {
        return Err("unsupported BMP".into());
    }
    let stride = (w as usize * bytes + 3) & !3;
    if offset + stride * h as usize > b.len() {
        return Err("BMP is cut short".into());
    }
    let mut image = ImageRGBA::new(w, h);
    for y in 0..h as usize {
        for x in 0..w as usize {
            let s = offset + stride * (h as usize - 1 - y) + x * bytes;
            let d = (y * w as usize + x) * 4;
            let alpha = if bytes == 4 { b[s + 3] } else { 255 };
            image.pixels[d..d + 4].copy_from_slice(&[b[s + 2], b[s + 1], b[s], alpha]);
        }
    }
    Ok(image)
}

impl Platform for Scripted {
    fn pick_open(&mut self, _: &str, _: &[FileFilter]) -> Option<PathBuf> {
        self.0.borrow_mut().open.pop_front()
    }
    fn pick_open_many(&mut self, _: &str, _: &[FileFilter]) -> Vec<PathBuf> {
        self.0.borrow_mut().open.drain(..).collect()
    }
    fn pick_save(&mut self, _: &str, _: &str, _: &[FileFilter], _: &str) -> Option<PathBuf> {
        self.0.borrow_mut().save.pop_front()
    }
    fn pick_folder(&mut self, _: &str) -> Option<PathBuf> {
        self.0.borrow_mut().folder.pop_front()
    }
    fn create_texture(&mut self, image: &ImageRGBA) -> usize {
        let mut s = self.0.borrow_mut();
        s.next_id += 1;
        let id = s.next_id;
        s.textures.insert(id, image.clone());
        id
    }
    fn destroy_texture(&mut self, id: usize) {
        self.0.borrow_mut().textures.remove(&id);
    }
    fn load_image(&mut self, file: &Path) -> Result<ImageRGBA, String> {
        load_bmp(file)
    }
    fn image_size(&mut self, file: &Path) -> Option<(u32, u32)> {
        load_bmp(file).ok().map(|i| (i.width, i.height))
    }
    fn save_png(&mut self, file: &Path, image: &ImageRGBA) -> Result<(), String> {
        std::fs::write(file, format!("PNGSTUB {}x{}", image.width, image.height)).map_err(|e| e.to_string())
    }
}

// ------------------------------------------------------------------ software rasteriser

struct Texture<'a> {
    width: i32,
    height: i32,
    rgba: &'a [u8],
}

fn sample(t: Option<&Texture>, u: f32, v: f32) -> [f32; 4] {
    let Some(t) = t else { return [1.0; 4] };
    let fx = u * t.width as f32 - 0.5;
    let fy = v * t.height as f32 - 0.5;
    let (x0, y0) = (fx.floor() as i32, fy.floor() as i32);
    let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
    let mut acc = [0.0; 4];
    for dy in 0..2 {
        for dx in 0..2 {
            let x = (x0 + dx).clamp(0, t.width - 1);
            let y = (y0 + dy).clamp(0, t.height - 1);
            let weight = (if dx == 1 { tx } else { 1.0 - tx }) * (if dy == 1 { ty } else { 1.0 - ty });
            let p = &t.rgba[((y * t.width + x) * 4) as usize..];
            for c in 0..4 {
                acc[c] += weight * f32::from(p[c]) / 255.0;
            }
        }
    }
    acc
}

/// Safety: the vector's pointer and size come from ImGui and stay valid until the next frame.
unsafe fn slice<'a, T>(data: *const T, size: i32) -> &'a [T] {
    if data.is_null() || size <= 0 {
        &[]
    } else {
        std::slice::from_raw_parts(data, size as usize)
    }
}

fn rasterise(script: &Script, frame: &mut [u8]) {
    let (font_pixels, fw, fh) = fonts::atlas_pixels();
    // Safety: called right after igRender, so the draw data describes this frame.
    let (lists, count) = unsafe {
        let dd = &*sys::igGetDrawData();
        (dd.CmdLists, dd.CmdListsCount)
    };
    for &list in unsafe { slice(lists.cast_const(), count) } {
        let (commands, indices, vertices) = unsafe {
            let l = &*list;
            (
                slice(l.CmdBuffer.Data, l.CmdBuffer.Size),
                slice(l.IdxBuffer.Data, l.IdxBuffer.Size),
                slice(l.VtxBuffer.Data, l.VtxBuffer.Size),
            )
        };
        for cmd in commands {
            if cmd.UserCallback.is_some() {
                continue;
            }
            let id = cmd.TextureId as usize;
            let texture = if id == FONT_TEXTURE {
                Some(Texture { width: fw as i32, height: fh as i32, rgba: font_pixels })
            } else {
                script.textures.get(&id).map(|i| Texture { width: i.width as i32, height: i.height as i32, rgba: &i.pixels })
            };
            let clip_x0 = (cmd.ClipRect.x as i32).max(0);
            let clip_y0 = (cmd.ClipRect.y as i32).max(0);
            let clip_x1 = (cmd.ClipRect.z.ceil() as i32).min(WIDTH as i32);
            let clip_y1 = (cmd.ClipRect.w.ceil() as i32).min(HEIGHT as i32);
            for triangle in 0..cmd.ElemCount as usize / 3 {
                let first = cmd.IdxOffset as usize + triangle * 3;
                let v: [&sys::ImDrawVert; 3] =
                    std::array::from_fn(|k| &vertices[usize::from(indices[first + k]) + cmd.VtxOffset as usize]);
                let xs = v.map(|v| v.pos.x);
                let ys = v.map(|v| v.pos.y);
                let x0 = clip_x0.max(xs.into_iter().fold(f32::MAX, f32::min).floor() as i32);
                let x1 = clip_x1.min(xs.into_iter().fold(f32::MIN, f32::max).ceil() as i32);
                let y0 = clip_y0.max(ys.into_iter().fold(f32::MAX, f32::min).floor() as i32);
                let y1 = clip_y1.min(ys.into_iter().fold(f32::MIN, f32::max).ceil() as i32);
                let area = (xs[1] - xs[0]) * (ys[2] - ys[0]) - (xs[2] - xs[0]) * (ys[1] - ys[0]);
                if area.abs() < 1e-6 {
                    continue;
                }
                for y in y0..y1 {
                    for x in x0..x1 {
                        let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                        // barycentric via edge functions (sign-normalised by the area)
                        let l: [f32; 3] = std::array::from_fn(|k| {
                            let (a, b) = (v[(k + 1) % 3].pos, v[(k + 2) % 3].pos);
                            ((a.x - px) * (b.y - py) - (a.y - py) * (b.x - px)) / area
                        });
                        if l.iter().any(|&w| w < -1e-4) {
                            continue;
                        }
                        let (mut u, mut tv, mut colour) = (0.0, 0.0, [0.0f32; 4]);
                        for k in 0..3 {
                            u += l[k] * v[k].uv.x;
                            tv += l[k] * v[k].uv.y;
                            let c = v[k].col.to_le_bytes();
                            for i in 0..4 {
                                colour[i] += l[k] * f32::from(c[i]) / 255.0;
                            }
                        }
                        let t = sample(texture.as_ref(), u, tv);
                        let alpha = colour[3] * t[3];
                        let d = &mut frame[(y as usize * WIDTH + x as usize) * 3..][..3];
                        for c in 0..3 {
                            d[c] = (colour[c] * t[c] * alpha * 255.0 + f32::from(d[c]) * (1.0 - alpha)).clamp(0.0, 255.0) as u8;
                        }
                    }
                }
            }
        }
    }
}

// ------------------------------------------------------------------ script

struct Harness {
    app: App,
    script: Rc<RefCell<Script>>,
}

impl Harness {
    fn run_frames(&mut self, n: usize, mut shot: Option<&mut Vec<u8>>) {
        for i in 0..n {
            // Safety: the context exists and no frame is open.
            unsafe {
                (*sys::igGetIO()).DeltaTime = 1.0 / 60.0;
                sys::igNewFrame();
            }
            self.app.frame();
            unsafe { sys::igRender() };
            if i + 1 == n {
                if let Some(frame) = shot.as_deref_mut() {
                    for p in frame.chunks_exact_mut(3) {
                        for c in 0..3 {
                            p[c] = (clear_color()[c] * 255.0) as u8;
                        }
                    }
                    rasterise(&self.script.borrow(), frame);
                }
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: gtatool_gui_shot FONT.ttf SCRIPT...");
        std::process::exit(2);
    }
    if let Err(e) = run(&args) {
        eprintln!("{e}");
        std::process::exit(2);
    }
}

fn run(args: &[String]) -> Result<(), String> {
    fonts::create_context(Path::new(&args[0]));
    // Safety: the context was just created.
    unsafe { (*sys::igGetIO()).DisplaySize = sys::ImVec2 { x: WIDTH as f32, y: HEIGHT as f32 } };
    fonts::atlas_pixels();
    fonts::set_atlas_texture(FONT_TEXTURE);

    let script = Rc::new(RefCell::new(Script::default()));
    let app = App::new(Box::new(Scripted(script.clone())));
    let mut h = Harness { app, script };

    let mut words = args[1..].iter().peekable();
    while let Some(word) = words.next() {
        let mut next = || words.next().cloned().ok_or_else(|| format!("{word} needs a value"));
        let number = |s: String| s.parse::<usize>().map_err(|_| format!("not a number: {s}"));
        match word.as_str() {
            "rename" => {
                let i: usize = number(next()?)?;
                let name = next()?;
                let slot = h.app.renames.names.1.get_mut(i).ok_or("no such texture")?;
                slot.1 = name.to_string();
                h.app.defer(App::apply_texture_renames);
                h.run_frames(3, None);
            }
            "samples" => samples::make(Path::new(&next()?))?,
            "open" => {
                h.app.open(PathBuf::from(next()?));
                h.run_frames(3, None);
            }
            "drop" | "answer-open" => {
                let mut files = Vec::new();
                while let Some(f) = words.next_if(|f| Path::new(f).exists()) {
                    files.push(PathBuf::from(f));
                }
                if word == "drop" {
                    h.app.drop_files(files);
                    h.run_frames(3, None);
                } else {
                    h.script.borrow_mut().open.extend(files);
                }
            }
            "frames" => h.run_frames(number(next()?)?, None),
            "lang" => {
                h.app.language = if next()? == "ru" { Language::Russian } else { Language::English };
                h.run_frames(2, None);
            }
            "select" => {
                let i = number(next()?)?;
                h.app.select_only(i);
                h.run_frames(2, None);
            }
            "click" => {
                let x: f32 = next()?.parse().map_err(|_| "bad x")?;
                let y: f32 = next()?.parse().map_err(|_| "bad y")?;
                // Safety: the context exists and no frame is open.
                unsafe { sys::ImGuiIO_AddMousePosEvent(sys::igGetIO(), x, y) };
                h.run_frames(2, None);
                unsafe { sys::ImGuiIO_AddMouseButtonEvent(sys::igGetIO(), 0, true) };
                h.run_frames(2, None);
                unsafe { sys::ImGuiIO_AddMouseButtonEvent(sys::igGetIO(), 0, false) };
                h.run_frames(3, None);
            }
            "answer-save" => {
                let p = next()?;
                h.script.borrow_mut().save.push_back(p.into());
            }
            "answer-folder" => {
                let p = next()?;
                h.script.borrow_mut().folder.push_back(p.into());
            }
            "yes" => {
                let f = h.app.on_yes.take();
                h.app.modal = ModalKind::None;
                h.run_frames(2, None);
                if let Some(f) = f {
                    f(&mut h.app);
                }
                h.run_frames(3, None);
            }
            "cancel" => {
                h.app.cancel_batch();
                h.app.modal = ModalKind::None;
                h.run_frames(2, None);
            }
            "apply" => {
                h.app.apply_batch_requested = true;
                h.app.modal = ModalKind::None;
                h.run_frames(3, None);
            }
            "allow-structure" | "force" => {
                if word == "force" {
                    h.app.batch_force = true;
                } else {
                    h.app.batch_allow_structure = true;
                }
                h.app.refresh_batch();
                h.run_frames(2, None);
            }
            "origin" => {
                h.app.origin_filter = next()?;
                h.app.rebuild_visible();
                h.run_frames(2, None);
            }
            "type" => {
                h.app.type_filter = next()?;
                h.app.rebuild_visible();
                h.run_frames(2, None);
            }
            "settext" => {
                h.app.search = next()?;
                h.app.rebuild_visible();
                h.run_frames(2, None);
            }
            "sort" => {
                h.app.sort_column = Some(number(next()?)?);
                h.app.sort_ascending = next()? != "desc";
                h.app.rebuild_visible();
                h.run_frames(2, None);
            }
            "datset" => {
                let line = number(next()?)?.saturating_sub(1);
                let column = number(next()?)?;
                let value = next()?;
                h.app.dat_line = Some(line);
                h.app.dat_scroll_to_line = true;
                h.app.dat_edit(|f| gtacore::data::dat::set_value(f, line, column, &gtatool_gui::app::utf8_to_latin1(&value)?));
                h.run_frames(3, None);
            }
            "datsection" => {
                h.app.dat_section = next()?;
                h.run_frames(3, None);
            }
            "state" => print_state(&h.app),
            "batch" => {
                for b in &h.app.batch {
                    println!(
                        "  batch {} state={} include={} selectable={} size={}",
                        b.name, b.state as i32, u8::from(b.include), u8::from(b.selectable), b.size_text
                    );
                }
            }
            "propsbatch" => {
                let i = number(next()?)?;
                h.app.open_batch_properties(i);
                h.run_frames(3, None);
            }
            "modaltext" => println!("modal={} title={} text={}", h.app.modal as i32, h.app.modal_title, h.app.modal_text),
            "shot" => {
                let out = next()?;
                let mut frame = vec![0; WIDTH * HEIGHT * 3];
                h.run_frames(2, Some(&mut frame));
                let mut ppm = format!("P6\n{WIDTH} {HEIGHT}\n255\n").into_bytes();
                ppm.extend_from_slice(&frame);
                std::fs::write(&out, ppm).map_err(|e| format!("cannot write {out}: {e}"))?;
            }
            other => {
                let run: fn(&mut App) = match other {
                    "selectall" => App::select_all_visible,
                    "validate" => App::cmd_validate,
                    "quit" => App::request_close,
                    "topc" => |a| a.cmd_convert(false),
                    "tomobile" => |a| a.cmd_convert(true),
                    "remove" => App::cmd_remove,
                    "import" => App::cmd_import_txd,
                    "importps3" => App::cmd_import_ps3,
                    "convertdffs" => App::cmd_convert_dffs,
                    "themedark" => |a| {
                        a.settings.theme = Theme::Dark;
                        gtatool_gui::apply_theme(Theme::Dark)
                    },
                    "themegrey" => |a| {
                        a.settings.theme = Theme::Grey;
                        gtatool_gui::apply_theme(Theme::Grey)
                    },
                    "themelight" => |a| {
                        a.settings.theme = Theme::Light;
                        gtatool_gui::apply_theme(Theme::Light)
                    },
                    "adddialog" => App::cmd_add_dialog,
                    "replace" => App::cmd_replace,
                    "saveas" => App::cmd_save_as,
                    "save" => App::cmd_save,
                    "extractall" => |a| a.cmd_extract(true),
                    "extract" => |a| a.cmd_extract(false),
                    "datundo" => App::dat_undo_last,
                    "props" => |a| {
                        if let Some(i) = a.selected {
                            a.open_properties_for(i)
                        }
                    },
                    "propsall" => App::open_batch_properties_all,
                    "propssel" => App::open_properties_for_selection,
                    _ => return Err(format!("unknown script word: {other}")),
                };
                run(&mut h.app);
                h.run_frames(3, None);
            }
        }
    }
    h.app.shutdown();
    Ok(())
}

fn print_state(a: &App) {
    println!(
        "kind={} rows={} visible={} selected={} dirty={} modal={} batch={} status={}",
        a.kind as i32,
        a.rows.len(),
        a.visible.len(),
        a.selected.unwrap_or(9999),
        u8::from(a.dirty),
        a.modal as i32,
        a.batch.len(),
        a.status
    );
    for (i, r) in a.rows.iter().enumerate().take(40) {
        println!(
            "  [{i}] {} type={} bytes={} check={} state={}",
            r.name, r.kind, r.bytes, r.check as i32, r.state as i32
        );
    }
}
