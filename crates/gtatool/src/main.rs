//! GTASAtool: command line for GTA SA mobile / SA-MP / PC files, built on the same core as GTASAtoolGui. Image files
//! (PNG/JPG/BMP in texdb export/replace/add) need Windows: they use the Windows Imaging Component.
//!
//! ```text
//! GTASAtool detect  FILE                      what kind of file it is, and whether it passes checks
//! GTASAtool img list     ARCHIVE.img
//! GTASAtool img validate ARCHIVE.img
//! GTASAtool img rebuild  ARCHIVE.img OUT.img [--force]   rewrites the archive; refuses if unlisted data would be lost
//! GTASAtool img extract  ARCHIVE.img OUTDIR [NAME...]
//! GTASAtool img replace  ARCHIVE.img OUT.img FILE... [--allow-structure-change] [--force] [--target pc|mobile] [--skinned keep|native]
//! GTASAtool img add      ARCHIVE.img OUT.img FILE... [--target pc|mobile] [--skinned keep|native]
//! GTASAtool img remove   ARCHIVE.img OUT.img NAME...
//! GTASAtool img create   OUT.img FILE|FOLDER... --target pc|mobile [--skinned keep|native] [--force]
//!                                            new archive; DFFs are converted to the target platform when needed
//! GTASAtool img info     ARCHIVE.img          which game version the archive is made for
//! GTASAtool img mods-img FOLDER OUT.img --game USRDIR [--new] [--force]
//!                                            PS3 mods/MODS.IMG (patch modsimg): its files replace same-named entries
//! GTASAtool img prelit   PS3.img OUT.img PS2.img... [--brightened LIST]   the PS2 vertex light (day, night) back in the PS3 map models
//! GTASAtool img pipes    PS3.img OUT.img PS2.img... [--animated]          PS3 models the PS2 draws as buildings marked as buildings
//! GTASAtool rw check     FILE.dff|FILE.txd     RenderWare chunk-tree check
//! GTASAtool rw info      FILE.dff              mobile native geometry: attributes, vertex buffer, position range
//! GTASAtool dff convert  IN.dff OUT.dff pc|mobile   mobile (WDGL) DFF -> PC DFF, or PC DFF -> mobile
//! GTASAtool txd export   SOURCE.img|SOURCE.txd OUTDIR [TXD...] [--rows LIST]   PNG per texture (OUTDIR/<txd>/<texture>.png)
//! GTASAtool dff rename   IN.dff OUT.dff OLD=NEW...   changes the texture names the model asks for
//! GTASAtool dff rename-list LIST              the same for many: lines of IN.dff, OUT.dff, OLD=NEW... (tabs)
//! GTASAtool dff batch    SOURCE OUTDIR --target pc|mobile [--skinned keep|native] [NAME...]
//!                                            every DFF in an IMG (or a folder of .dff) converted into OUTDIR
//! GTASAtool dff textures FILE.dff [--ide FILE...] [--txd-img IMG...]   the TXD the IDE gives the model and its textures
//! GTASAtool texdb compare  DATABASE.txt SOURCE.img|SOURCE.txd REPORT.csv   how each TXD texture relates to the db
//! GTASAtool texdb list     DATABASE.txt [--sort name|size|alpha|state] [--desc] [--find TEXT]
//! GTASAtool texdb validate DATABASE.txt         dat/toc/txt consistency check
//! GTASAtool texdb export   DATABASE.txt OUTDIR [NAME...] [--platform dxt|etc|pvr|360|ps3]
//! GTASAtool texdb replace  DATABASE.txt OUTDIR FILE|FOLDER... [--same-size] [--recursive] [--strip-suffix]
//! GTASAtool texdb add      DATABASE.txt OUTDIR FILE|FOLDER...  new texture named after the image file
//! GTASAtool texdb delete   DATABASE.txt OUTDIR NAME...          refused while an affiliate uses one
//! GTASAtool texdb import-txd DATABASE.txt SOURCE.img|SOURCE.txd OUTDIR [--dry-run] [--allow-resize]
//! GTASAtool game import  GAMEDIR SOURCE... [--dry-run] [--allow-resize] [--with-ipl] [--uv2-in-weights]
//!                                            PC/PS2 files and TXDs into a PS3 USRDIR (.bak kept)
//! GTASAtool game minfo   USRDIR [--dry-run] [--always]
//! GTASAtool game cinfo   USRDIR OUT.BIN [--compare ORIG.BIN] [--no-mods]
//! GTASAtool game limits  USRDIR [--mapcache]
//! GTASAtool game build   USRDIR LIST OUT [--mapcache]
//!                                      mods/models/MINFO.BIN for the game files plus the mods folder
//! GTASAtool col check|convert, ipl check|convert (see the usage text)
//! GTASAtool dat info    FILE.dat               data lines, columns and sections of a text .dat
//! GTASAtool dat export  FILE.dat OUT.csv       one CSV row per data line
//! GTASAtool dat import  FILE.dat IN.csv OUT.dat  applies the edited CSV
//! ```
//! GTASAtool img import-check TARGET.img SOURCE.img|FOLDER   what the GUI bulk replace would block (tab separated)
//!
//! Writes never change the input; outputs go to a new file (texdb: a new database in OUTDIR).
//! --dry-run on a texdb command prints what would change and writes nothing.
//! Exit code 0 = ok, 1 = validation problems, 2 = error.
mod cmd_dat;
mod cmd_game;
mod cmd_img;
mod cmd_map;
mod cmd_rw;
mod cmd_texdb;
mod common;

use gtacore::model::convert;
use gtacore::Result;
use std::path::Path;
use std::process::ExitCode;

#[derive(Default)]
pub struct TargetOptions {
    /// None without --target.
    pub target: Option<convert::Target>,
    pub prepare: convert::PrepareOptions,
}

/// Every option the commands understand. Flags not used by a command are ignored.
#[derive(Default)]
pub struct Options {
    pub force: bool,
    pub allow_structure: bool,
    pub dry_run: bool,
    pub always: bool,
    pub mapcache: bool,
    pub no_mods: bool,
    pub compare: String,
    /// texdb compare: a list of TXD, texture and row to compare, at any size.
    pub rows: String,
    /// img prelit: file with the models known to be brightened that the PS2 cannot tell about.
    pub brightened: String,
    /// texdb replace, add: the pictures are drawn from one level at every distance, as the PS2 does (DECISIONS 142).
    pub one_level: bool,
    /// img pipes: also the models with UV animations.
    pub animated: bool,
    pub allow_resize: bool,
    /// game import: translate and import the IPL files too.
    pub with_ipl: bool,
    pub whole_map: bool,
    /// game import: pictures DXT changes by more than this are stored without it.
    pub exact: Option<f64>,
    /// texdb replace: only images of the row's size.
    pub same_size: bool,
    /// texdb replace: folders searched below their top level.
    pub recursive: bool,
    /// texdb replace: rows named texture_variant take the image of texture.
    pub strip_suffix: bool,
    /// texdb export: which platform's record to export.
    pub platform: String,
    pub descending: bool,
    pub sort: String,
    pub find: String,
    pub ide_files: Vec<String>,
    /// ipl convert: IDE folders of the source and of the target game.
    pub from_ide: String,
    pub to_ide: String,
    pub txd_imgs: Vec<String>,
    pub target: TargetOptions,
    /// img mods-img: the PS3 USRDIR whose archives the names are checked against.
    pub game: String,
    /// img mods-img: keep names no game archive has.
    pub new: bool,
}

const USAGE: &str = "\
usage: GTASAtool <command> ...   (details in README.md)
  detect FILE                                   what kind of file it is, and whether it passes checks
  --version                                     GTASAtool 1.4.1 and later
  img info     ARCHIVE.img                      which game version the archive is made for
  img list     ARCHIVE.img
  img validate ARCHIVE.img
  img rebuild  ARCHIVE.img OUT.img [--force]
  img extract  ARCHIVE.img OUTDIR [NAME...]
  img replace  ARCHIVE.img OUT.img FILE|FOLDER... [--allow-structure-change] [--force] [--target pc|mobile]
  img add      ARCHIVE.img OUT.img FILE... [--target pc|mobile]
  img remove   ARCHIVE.img OUT.img NAME...
  img create   OUT.img FILE|FOLDER... --target pc|mobile [--force]
  img mods-img FOLDER OUT.img --game USRDIR [--new] [--force]   PS3 mods/MODS.IMG: replaces same-named entries of every game .img
  img uv       PS3.img OUT.img PC.img           the PC's texture positions, rounded and not cut off, in the PS3 models
  img prelit   PS3.img OUT.img PS2.img... [--brightened LIST]   the PS2 vertex light (day, night) back in the PS3 map models
  img pipes    PS3.img OUT.img PS2.img... [--animated]   PS3 models the PS2 draws as buildings marked as buildings
  rw check     FILE.dff|FILE.txd
  rw info      FILE.dff
  dff convert  IN.dff OUT.dff pc|mobile
  dff batch    SOURCE.img|FOLDER OUTDIR --target pc|mobile [NAME...]
  dff rename   IN.dff OUT.dff OLD=NEW...        texture names the model asks for
  dff rename-list LIST                          the same for many: lines of IN.dff, OUT.dff, OLD=NEW... (tabs)
  dff textures FILE.dff [--ide FILE...] [--txd-img IMG...]
  txd export   SOURCE.img|SOURCE.txd OUTDIR [TXD...] [--rows LIST]
  texdb list       DATABASE.txt [--sort name|size|alpha|state] [--desc] [--find TEXT]
  texdb validate   DATABASE.txt
  texdb export     DATABASE.txt OUTDIR [NAME...] [--platform dxt|etc|pvr|360|ps3]
  texdb replace    DATABASE.txt OUTDIR FILE|FOLDER... [--same-size] [--recursive] [--strip-suffix] [--one-level]
  texdb add        DATABASE.txt OUTDIR FILE|FOLDER... [--one-level]
  texdb delete     DATABASE.txt OUTDIR NAME...
  texdb take   DATABASE.txt PC.img OUTDIR [--rows EXCEPTIONS]   the PC's own data for every texture that is the same picture
  texdb import-txd DATABASE.txt SOURCE.img|SOURCE.txd OUTDIR [--dry-run] [--allow-resize]
  texdb compare    DATABASE.txt SOURCE.img|SOURCE.txd REPORT.csv [--rows LIST]
  game import  USRDIR SOURCE... [--dry-run] [--allow-resize] [--with-ipl] [--whole-map] [--uv2-in-weights] [--exact LIMIT]
  game minfo   USRDIR [--dry-run] [--always]    mods/models/MINFO.BIN for the game plus its mods folder
  game cinfo   USRDIR OUT.BIN [--compare ORIG.BIN] [--no-mods]  models/CINFO.BIN computed from the game's IDE/IPL/COL
  game limits  USRDIR [--mapcache]              the map counts of the game plus its mods folder against the PS3 limits
  game build   USRDIR LIST OUT [--mapcache]     OUT/mods made from scratch: the game's own files + the mods of LIST
  col check    FILE.col                         every block's offsets and counts inside the block
  col convert  IN.col OUT.col pc|mobile|ps2     COL3 -> COL2 for the PS2 (shadow mesh dropped, said); COL4 refused
  ipl check    FILE.ipl                         binary or text IPL read check
  ipl convert  IN.ipl OUT.ipl [--from-ide DIR --to-ide DIR]   model ids by name (needed PS2 <-> PC/PS3)
  dat info     FILE.dat
  dat export   FILE.dat OUT.csv
  dat import   FILE.dat IN.csv OUT.dat
options: --skinned keep|native (with --target); --uv2-in-weights: second UV set of unskinned models -> bone weight
  attribute (PS3 car env2 patch); --exact LIMIT (list: exact=LIMIT): pictures DXT changes by more than LIMIT (0-255,
  mean) are stored as RGB565 or RGBA8888
Writes never change the input. Exit code 0 = ok, 1 = problems found, 2 = error.
";

fn detect(file: &Path) -> Result<u8> {
    let data = common::read_file(file)?;
    let l = common::lower(&common::file_name(file));
    if data.starts_with(b"VER2") {
        println!("VER2 .img archive");
        return cmd_img::validate(file);
    }
    if l.ends_with(".dff") || l.ends_with(".txd") {
        println!("RenderWare {}", if l.ends_with(".dff") { "model (DFF)" } else { "texture dictionary (TXD)" });
        return cmd_rw::check(file);
    }
    if l.ends_with(".txt") {
        println!("texture database TXT");
        return cmd_texdb::validate(file);
    }
    if l.ends_with(".dat") {
        println!("text data file (DAT)");
        return cmd_dat::info(file);
    }
    let ext = l.rsplit_once('.').map_or("", |p| p.1);
    if let Some(origin) = gtacore::identify::file_origin(&l, &data) {
        println!("{} file, made for: {origin}", ext.to_ascii_uppercase());
        for line in gtacore::identify::contents(&l, &data).iter().take(20) {
            println!("  {line}");
        }
        return Ok(0);
    }
    println!("unknown file type");
    Ok(2)
}

fn run(args: Vec<String>) -> Result<u8> {
    let mut o = Options::default();
    let mut rest: Vec<String> = Vec::new();
    let Some((command, tail)) = args.split_first() else {
        print!("{USAGE}");
        return Ok(2);
    };
    if command == "--version" {
        println!("GTASAtool {}", env!("CARGO_PKG_VERSION"));
        return Ok(0);
    }
    let mut words = tail.iter();
    while let Some(a) = words.next() {
        let mut value = || words.next().cloned().ok_or_else(|| format!("{a} needs a value"));
        match a.as_str() {
            "--target" => {
                o.target.target = Some(match value()?.as_str() {
                    "pc" => convert::Target::Pc,
                    "mobile" => convert::Target::Mobile,
                    "ps2" => convert::Target::Ps2,
                    _ => return Err("--target is pc, mobile or ps2".into()),
                })
            }
            "--skinned" => {
                o.target.prepare.skinned_to_native = match value()?.as_str() {
                    "native" => true,
                    "keep" => false,
                    _ => return Err("--skinned is keep or native".into()),
                }
            }
            "--one-level" => o.one_level = true,
            "--uv2-in-weights" => o.target.prepare.uv2_in_weights = true,
            "--sort" => o.sort = value()?,
            "--find" => o.find = value()?,
            "--rows" => o.rows = value()?,
            "--brightened" => o.brightened = value()?,
            "--animated" => o.animated = true,
            "--from-ide" => o.from_ide = value()?,
            "--to-ide" => o.to_ide = value()?,
            "--ide" => o.ide_files.push(value()?),
            "--txd-img" => o.txd_imgs.push(value()?),
            "--platform" => o.platform = value()?,
            "--game" => o.game = value()?,
            "--new" => o.new = true,
            "--desc" => o.descending = true,
            "--force" => o.force = true,
            "--allow-structure-change" => o.allow_structure = true,
            "--dry-run" => o.dry_run = true,
            "--always" => o.always = true,
            "--mapcache" => o.mapcache = true,
            "--no-mods" => o.no_mods = true,
            "--compare" => o.compare = value()?,
            "--allow-resize" => o.allow_resize = true,
            "--with-ipl" => o.with_ipl = true,
            "--whole-map" => o.whole_map = true,
            "--exact" => o.exact = Some(gtacore::import::build::read_limit(&value()?)?),
            "--same-size" => o.same_size = true,
            "--recursive" => o.recursive = true,
            "--strip-suffix" => o.strip_suffix = true,
            _ => rest.push(a.clone()),
        }
    }
    dispatch(command, &rest, &o)
}

fn dispatch(command: &str, rest: &[String], o: &Options) -> Result<u8> {
    let p = |i: usize| Path::new(&rest[i]);
    let sub = rest.first().map_or("", String::as_str);
    let n = rest.len();
    match (command, sub) {
        ("detect", _) if n == 1 => return detect(p(0)),
        ("img", "list") if n == 2 => return cmd_img::list(p(1)),
        ("img", "info") if n == 2 => return cmd_img::info(p(1)),
        ("img", "rebuild") if n == 3 => return cmd_img::rebuild(p(1), p(2), o.force),
        ("img", "validate") if n == 2 => return cmd_img::validate(p(1)),
        ("img", "extract") if n >= 3 => return cmd_img::extract(p(1), p(2), &rest[3..]),
        ("img", "replace") if n >= 4 => return cmd_img::replace(p(1), p(2), &rest[3..], o),
        ("img", "add") if n >= 4 => return cmd_img::add(p(1), p(2), &rest[3..], o),
        ("img", "create") if n >= 3 => return cmd_img::create(p(1), &rest[2..], o),
        ("img", "import-check") if n == 3 => return cmd_img::import_check(p(1), p(2), o),
        ("img", "remove") if n >= 4 => return cmd_img::remove(p(1), p(2), &rest[3..]),
        ("img", "uv") if n == 4 => return cmd_img::uv(p(1), p(2), p(3)),
        ("img", "pipes") if n >= 4 => return cmd_img::pipes(p(1), p(2), &rest[3..], o.animated),
        ("img", "prelit") if n >= 4 => return cmd_img::prelit(p(1), p(2), &rest[3..], (!o.brightened.is_empty()).then(|| Path::new(&o.brightened))),
        ("img", "mods-img") if n == 3 => return cmd_img::mods_img(p(1), p(2), o),
        ("game", "import") if n >= 3 => return cmd_game::import(p(1), &rest[2..], o.dry_run, o.allow_resize, o.with_ipl, o.whole_map, o.target.prepare.uv2_in_weights, o.exact),
        ("game", "minfo") if n == 2 => return cmd_game::minfo(p(1), o.dry_run, o.always),
        ("game", "cinfo") if n == 3 => return cmd_game::cinfo(p(1), p(2), o),
        ("game", "limits") if n == 2 => return cmd_game::limits(p(1), o.mapcache),
        ("game", "build") if n == 4 => return cmd_game::build(p(1), p(2), p(3), o.mapcache),
        ("dat", "info") if n == 2 => return cmd_dat::info(p(1)),
        ("dat", "export") if n == 3 => return cmd_dat::export(p(1), p(2)),
        ("dat", "import") if n == 4 => return cmd_dat::import(p(1), p(2), p(3)),
        ("col", "check") if n == 2 => return cmd_map::col_check(p(1)),
        ("col", "convert") if n == 4 => return cmd_map::col_convert(p(1), p(2), &rest[3]),
        ("ipl", "check") if n == 2 => return cmd_map::ipl_check(p(1)),
        ("ipl", "convert") if n == 3 => return cmd_map::ipl_convert(p(1), p(2), &o.from_ide, &o.to_ide),
        ("rw", "check") if n == 2 => return cmd_rw::check(p(1)),
        ("rw", "info") if n == 2 => return cmd_rw::info(p(1)),
        ("dff", "rename") if n >= 4 => return cmd_rw::rename(p(1), p(2), &rest[3..]),
        ("dff", "rename-list") if n == 2 => return cmd_rw::rename_list(p(1)),
        ("dff", "textures") if n == 2 => return cmd_rw::textures(p(1), o),
        ("txd", "export") if n >= 3 => return cmd_rw::txd_export(p(1), p(2), &rest[3..], &o.rows),
        ("dff", "batch") if n >= 3 => return cmd_rw::batch(p(1), p(2), &rest[3..], &o.target),
        ("dff", "convert") if n == 4 && (rest[3] == "pc" || rest[3] == "mobile") => {
            return cmd_rw::convert_file(p(1), p(2), rest[3] == "mobile")
        }
        ("texdb", "compare") if n == 4 && !o.rows.is_empty() => return cmd_texdb::compare_rows(p(1), p(2), p(3), Path::new(&o.rows)),
        ("texdb", "compare") if n == 4 => return cmd_texdb::compare(p(1), p(2), p(3)),
        ("texdb", "take") if n == 4 => return cmd_texdb::take(p(1), p(2), p(3), &o.rows),
        ("texdb", "list") if n == 2 => return cmd_texdb::list(p(1), o),
        ("texdb", "validate") if n == 2 => return cmd_texdb::validate(p(1)),
        ("texdb", "export") if n >= 3 => return cmd_texdb::export(p(1), p(2), &rest[3..], &o.platform),
        ("texdb", "replace") if n >= 4 => return cmd_texdb::replace(p(1), p(2), &rest[3..], o),
        ("texdb", "add") if n >= 4 => return cmd_texdb::add(p(1), p(2), &rest[3..], o),
        ("texdb", "delete") if n >= 4 => return cmd_texdb::delete(p(1), p(2), &rest[3..], o),
        ("texdb", "import-txd") if n == 4 || (o.dry_run && n == 3) => {
            let out = if n == 4 { p(3) } else { Path::new("") };
            return cmd_texdb::import_txd(p(1), p(2), out, o.dry_run, o.allow_resize);
        }
        _ => {}
    }
    print!("{USAGE}");
    Ok(2)
}

fn main() -> ExitCode {
    gtacore::par::begin();
    let args = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    match run(args) {
        Ok(code) => ExitCode::from(code),
        Err(message) => {
            eprintln!("ERROR: {message}");
            ExitCode::from(2)
        }
    }
}
