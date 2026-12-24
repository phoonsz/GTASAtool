# GTASAtool

Tools for GTA San Andreas files of PC, PS2, PS3 and mobile: IMG archives, DFF models, TXD textures, COL collision and the
mobile / PS3 texture databases (`.txt/.dat/.toc/.tmb`).

```text
GTASAtool        command line, windows / linux / macos
GTASAtoolGui     window (dear imgui + directx 11), windows only, english / russian
```

both use the same core (`crates/gtacore`), so everything the gui does goes through the same checks as the command line.

GTASAtool grew out of [MobileTexDBEditor](https://github.com/rod1onov98/MobileTexDBEditor) by rod1onov98; see [credits](#credits).

# GTASAtool

```text
GTASAtool detect  FILE                      what kind of file it is, and whether it passes checks
GTASAtool --version
GTASAtool img info     ARCHIVE.img                             which version it is made for (docs/FORMATS.md)
GTASAtool img list     ARCHIVE.img
GTASAtool img validate ARCHIVE.img
GTASAtool img extract  ARCHIVE.img OUTDIR [NAME...]
GTASAtool img replace  ARCHIVE.img OUT.img FILE... [--allow-structure-change] [--force] [--target pc|mobile|ps2]
GTASAtool img add      ARCHIVE.img OUT.img FILE... [--target pc|mobile|ps2]
GTASAtool img remove   ARCHIVE.img OUT.img NAME...
GTASAtool img rebuild  ARCHIVE.img OUT.img [--force]
GTASAtool img create   OUT.img FILE|FOLDER... --target pc|mobile [--skinned keep|native] [--force]
GTASAtool img mods-img FOLDER OUT.img --game USRDIR [--new] [--force]   PS3 mods/MODS.IMG (patch modsimg): each file replaces the same-named entry in any game .img
GTASAtool rw check     FILE.dff|FILE.txd     renderware chunk-tree check
GTASAtool rw info      FILE.dff              mobile native geometry: attributes, vertex buffer, position range
GTASAtool dff convert  IN.dff OUT.dff pc|mobile
GTASAtool dff textures FILE.dff [--ide FILE...] [--txd-img IMG...]   the TXD the IDE gives the model, where it is, and its textures
GTASAtool dat info     FILE.dat                                text .dat: data lines and sections
GTASAtool dat export   FILE.dat OUT.csv                        one csv row per data line
GTASAtool game import  USRDIR SOURCE... [--dry-run] [--allow-resize] [--with-ipl]   PC/PS2 files into a PS3 game
GTASAtool col check|convert FILE.col [OUT.col pc|mobile|ps2]   collision blocks checked; COL3 -> COL2 for the PS2
GTASAtool ipl check|convert FILE.ipl [OUT.ipl] [--from-ide DIR --to-ide DIR]   placements renumbered by model name
GTASAtool img import-check TARGET.img SOURCE.img|FOLDER   what the GUI bulk replace would block
GTASAtool game minfo   USRDIR [--dry-run] [--always]   mods/models/MINFO.BIN for the game plus its mods folder
GTASAtool game cinfo   USRDIR OUT.BIN [--compare ORIG.BIN] [--no-mods]   models/CINFO.BIN computed from the game's IDE/IPL/COL (original reproduced byte for byte)
GTASAtool game limits  USRDIR [--mapcache]   game + mods against the PS3 tables, and placed models with no collision
GTASAtool game build   USRDIR LIST OUT [--mapcache]   a mods folder made from scratch from a list of mods
GTASAtool dff rename   IN.dff OUT.dff OLD=NEW...               change the texture names a model asks for
GTASAtool dff rename-list LIST                                 the same for many models: lines of IN.dff, OUT.dff, OLD=NEW... (tabs)
GTASAtool img prelit   PS3.img OUT.img PS2.img... [--brightened LIST]   the PS2 vertex light (day and night) in the PS3 map models
GTASAtool img uv       PS3.img OUT.img PC.img                  the PC's texture positions, rounded and not cut off, in the PS3 models
GTASAtool img pipes    PS3.img OUT.img PS2.img... [--animated] PS3 models the PS2 draws as buildings marked as buildings
GTASAtool dat import   FILE.dat IN.csv OUT.dat                 apply the edited csv (empty line number adds a row, -N deletes)
GTASAtool texdb compare  DATABASE.txt SOURCE.img|SOURCE.txd REPORT.csv   TXD textures against the database
GTASAtool texdb take     DATABASE.txt PC.img OUTDIR [--rows LIST]   the PC's own compressed textures, stored as they are
GTASAtool texdb list     DATABASE.txt [--sort name|size|alpha|state] [--desc] [--find TEXT]
GTASAtool texdb validate DATABASE.txt
GTASAtool texdb export   DATABASE.txt OUTDIR [NAME...]          png per texture (windows)
GTASAtool texdb replace  DATABASE.txt OUTDIR FILE|FOLDER...     replace by image name (windows)
GTASAtool texdb add      DATABASE.txt OUTDIR FILE|FOLDER...     new texture from image (windows)
GTASAtool texdb delete   DATABASE.txt OUTDIR NAME...
GTASAtool texdb import-txd DATABASE.txt SOURCE.img|SOURCE.txd OUTDIR [--dry-run] [--allow-resize]
```

writes never change the input; results go to a new file. exit code 0 = ok, 1 = validation problems, 2 = error.
`GTASAtool` with no arguments prints every command.

`--target` converts dffs to the platform of the archive when needed (mobile native geometry <-> pc). skinned pc models are kept as they are for mobile (the game's player / clothing models are stored that way) unless `--skinned native` is given. see `DECISIONS.md` for how each case was worked out.

# GTASAtoolGui

Opening a text `.dat` file shows it as a table: edit cells, duplicate or delete rows, undo (Ctrl+Z), export and import CSV. Save keeps a `.bak`.

open an `.img`, `.txd`, `.dff`, `.col` or texture database `.txt` with the button, `Ctrl+O`, drag and drop, or on the command line.

```text
.img   list with size / type / check / state, textures of the selected txd, 3d view and parts of the selected dff,
       collision models of the selected col, replace, add (bulk dialog), remove, extract, validate,
       dff -> pc / mobile, save (keeps .bak) / save as
.txd   textures, export png; in an img also "Used by": the models the IDE files give that TXD (click to go there; greyed when
       the img lacks them), its parent TXD and its child TXDs (txdp); PC and PS2 dictionaries: replace, rename, remove, save; add on PC only (DECISIONS 79, 80)
.dff   3d view (software renderer) with a list of parts to show / hide, check, wdgl info, convert to pc / mobile,
       textures: the TXD from the IDE files (the game data folder, plus Textures > Add IDE files), found in the open
       archive, the archives under Textures > Add archives that hold TXDs, or next to the model; the list of textures used
.col   list of collision models, 3d view
.txt   texture database: preview, replace, add, delete, export png, bulk add/replace, affiliates,
       validate, import from txd / img, save / save as
```

menus:

```text
File       open, save, save as, close, exit
Entry      replace, properties, add files, extract (asks: the files or only PNG images when TXDs are selected),
           extract all, export png, remove, select all
Tools      validate, convert the selected dff to pc / mobile, convert dffs (batch): the open img's dffs or picked
           files, to pc or mobile, into a folder (asks before replacing files there) or a new img;
           import from txd / img (texture database), import pc/ps2 files into a ps3 game
Textures   ide files and archives the 3d view looks in for a model's txd
Settings   theme (dark, dark grey, light), 
           language (english, russian). Kept in gtatool-gui-settings.txt beside the program.
```

Texture names the model asks for (dff panel): each material of a model names the texture it draws with. Type another
name and press Apply names to point that part at another texture (as `GTASAtool dff rename`); the model entry is
changed in the open img, and saving writes it.

nothing is written until you save. replacing or adding files goes through the same checks as the command line; the two options in the dialog are the `--allow-structure-change` and `--force` switches.

shortcuts:

```text
Ctrl + O        open
Ctrl + S        save
Ctrl + Shift+S  save as
Ctrl + R        replace selected
Ctrl + I        add files
Ctrl + E        extract (img) / export png (texture files)
Ctrl + A        select all
Delete          remove / delete selected
```

# building

```text
cargo build --release      GTASAtool.exe, GTASAtoolGui.exe, gtatool_gui_shot.exe in target/release
cargo test --release
```

needs rust 1.99+ and, on windows, the msvc build tools. the first build downloads the crates in `Cargo.lock`.
`gtatool_gui_shot` runs the gui without a window and writes screenshots.

# project structure

```text
crates/gtacore/src/
  archive/     img
  model/       rw (chunk check), convert/ (native, binmesh, to_pc, to_mobile), mesh/ (model, view, render),
               ps2, colmesh, colconv, rename
  texture/     db/ (texture database: properties, record, lines, write, save), codec, txd, txd_edit, lookup, ps2, ...
  data/        dat, carcols
  import/      adapt (fit one entry), ipl (id remap), ps3 (import into a PS3 game folder)
  identify.rs  which game version a file or IMG is for
  ops.rs       checks and operations shared by the command line and the GUI
crates/gtacore/tests/   tests, all from generated files
crates/gtatool/         command line: main.rs + cmd_*.rs per command group
crates/gtatool-gui/     app/ (state; commands/ split by area: textures, entries, export, conversion; util), views/,
                        src/bin/gtatool_gui (windows shell), src/bin/gtatool_gui_shot (screenshot harness)
dist/                   built programs handed out (not in git)
```

`DECISIONS.md` says why things are done the way they are, with the files that showed it. this project was first written in
c++; that tree was removed (DECISIONS 65).

# mobile texture databases

a database is a set of files next to each other:

```text
gta_int.txt
gta_int.dxt.dat
gta_int.dxt.toc
```

if there are several platform pairs, all `<name>.<platform>.dat/.toc` are found and kept when rebuilding. unchanged records are copied byte-for-byte, so nothing gets recompressed for no reason.

## supported formats

What each platform's files can do:

| File | PC | PS2 | PS3 / mobile |
|---|---|---|---|
| IMG (VER2) | read, edit, rebuild byte-identical | same | same |
| DFF model | read, convert | read, convert, write | read, convert, write (mobile native geometry) |
| TXD | read, replace, add, rename, remove | read, replace, rename, remove (no add) | in the texture database instead |
| texture database | - | - | read, replace, add, delete (`ps3`, `dxt`, `etc`, `pvr`, `360`) |
| COL | read | read, COL1 <-> COL3 vehicle form | read |
| IFP / IPL | lists `ANP3` animations and binary IPL | same | same |
| text DAT | table, CSV out and in | same | same |

Texture database pixel formats decoded: RGBA8888, RGBA4444, RGBA5551, RGB565, LA8, DXT1, DXT5, ETC1, PVRTC 2bpp and
4bpp. A replaced or added texture can be stored as RGBA8888, RGBA4444, DXT1 or DXT5 (default: DXT on PS3 and Xbox 360,
RGBA8888 on the mobile files). There is no ETC1 or PVRTC encoder.

## texture rows (png= / img=)

new and replaced textures get a complete txt row:

```text
"name" width=64 height=64 png=<hash> img=<hash> mipmode=0 alphamode=2
```

```text
img=   hash32 over the RGBA8 pixels of the imported image
png=   hash32 over the bytes of the imported image file
```

`img=` is verified against real data (lossless textures). the `png=` rule is not verified; both values are only fingerprints of the source image. when replacing a texture the old `png=` / `img=` are updated instead of being left stale. if the file hash is not known, `png=` is dropped.

the Add dialog accepts several files at once; they go through the same replace-or-add batch as dropping files into the window.

## sorting the list

click a column header (name, size, alpha, state) to order the list by it. click again to reverse, a third time to return to the database order. name sorting ignores case and compares numbers by value (`tex2` before `tex10`); size sorts by pixel count. sorting only changes what the list shows: entries, selection, batch actions and saved files are not affected.

## bulk add / replace

dropping several files into the window, or picking several in the Add dialog, opens a confirmation list before anything changes. it uses the same list style as the texture list: name, size and state (`Modified` = an existing texture gets replaced, `New` = it is added).

- replaced textures are listed first, then new ones. for a replacement the size column shows `current > new`; a `*` and a tooltip mark a resolution change.
- hover a name to see the file it comes from.
- every row has a checkbox: untick a file to leave it out. Apply shows how many files will be applied; Cancel (or Esc) changes nothing.

files that are not images are skipped and counted. while the list is open, shortcuts and further drops are ignored.

## affiliate textures

an affiliate row in the txt looks like `"smokeII_3" "affiliate=smoke"`. it has no image of its own and no record in the dat (its toc offset is -1); the game uses the image of the texture named in `affiliate=` (here `smoke`).

- the list and the properties panel show the size of the texture it uses, and the preview / export show that texture's image.
- selecting an affiliate shows `Uses image of: <name>` with a **Go to** button that selects and scrolls to that texture. selecting a normal texture lists the affiliates that use it (click a name to jump to it).
- **an affiliate itself is never replaced** (giving it an image of its own crashes the game). instead, adding a file named like an affiliate replaces **the texture it uses**:
  - adding a single file asks first: `"smokeII_3" is an affiliate, it uses the image of "smoke". Replace that texture with this image instead?`
  - in a bulk add/replace the row reads `smokeII_3  >  smoke` with the state `Via affiliate`, and the size column shows the target's current size against the new one.
  - every affiliate that uses that texture changes with it.
  - only one file may replace a texture: if a batch contains `smoke` and `smokeII_3`, the file named exactly like the texture wins and the other is listed as `Blocked` (hover for the reason). a file whose affiliate points to a missing texture is `Blocked` as well.
  - the Replace button on a selected affiliate and replace-from-folder still refuse affiliates (replace the texture it uses instead; use **Go to** in the properties panel).
- the row itself is saved unchanged.

## saving

- **Save** (`Ctrl+S`) writes the changes over the database's own files (txt, dat, toc, sz, tmb). Files that did not change are not touched. Before a file is replaced the original is copied to `<name>.bak`, only if no backup exists yet, so the `.bak` always holds the original files from before your first save. Delete the `.bak` files if you want a fresh backup next time. After saving, the database is loaded again from disk (search, sort order and the selected texture are kept).
- **Save As** (`Ctrl+Shift+S`) still writes a complete copy to another folder and leaves the source untouched.

## how texdb is read

first GTASAtoolGui opens `.txt` file and takes its basename.

then it searches same directory for matching platform databases:

```text
<basename>.<platform>.dat
<basename>.<platform>.toc
```

`.toc` contains dat size and offsets for texture records.

GTASAtoolGui checks toc/dat size, reads texture record headers and uses data from txt to build texture list.

for preview it tries available platform databases until texture can be decoded.

record header contains encoding, width, height and payload information. if stored mip chain flag is present, decoder still takes first/full-resolution mip for preview.

## renderware / samp mobile notes

this tool was made around actual gta sa mobile / samp mobile texture databases, including stuff like loading screens, hud elements, speedometers and other client textures.

mobile texture packs are not same thing as normal pc renderware txd workflow. here database is split into txt metadata + dat payload + toc offsets, sometimes with several platform variants.

that's why replacing texture is not just "open txd and save image" — dat and toc need to stay synchronized with txt entries and record offsets.

GTASAtoolGui handles this rebuild automatically.

## limitations

```text
pc and ps2 .txd files can be edited in the window (not from the command line)
no etc1 or pvrtc encoder: edited textures of those databases are stored as rgba8888, rgba4444 or dxt
ps2 textures keep their size and format; textures cannot be added to a ps2 dictionary
models with 3 uv sets cannot be written for the ps2
dffs of older renderware versions (gta iii / vice city) are refused
animations in the old ANPK form (the cutscene .ifp files) are not listed
one ps2 player.img model (shirt.dff) cannot be turned into a natively skinned mobile model
converted files are checked by reading them back, not in every game on every console
```

## Importing PC or PS2 files into a PS3 game

GUI: Tools > Import PC/PS2 files into a PS3 game... CLI: `GTASAtool game import USRDIR SOURCE.img|FOLDER... [--dry-run] [--allow-resize] [--with-ipl]`. Models, collision, animations and data go into the game's IMG entries of the same name (PS2 models are converted); textures go into the texture databases. A texture whose size differs is skipped unless `--allow-resize` (GUI: a tick box in the preview of the import); a texture from a PS2 dictionary whose picture differs a lot from the game's under the same name is kept as the game has it (DECISIONS 84). Textures from PC or edited dictionaries always go in, so retextures work (DECISIONS 89). models/MINFO.BIN is not touched by the import: run `GTASAtool game minfo USRDIR` afterwards (it reads the .obb archives and the mods folder, and writes mods/models/MINFO.BIN only when the game's own one no longer fits). IPL map files are not imported unless `--with-ipl` (the PS3 map is the PC one). Nothing is written with `--dry-run`; ps3-import-report.csv lists every file. First originals are kept as .bak.

Texture names: when TXDs hold different pictures under one name, each TXD gets its own picture as a `NAME_<txd>` row
with `hassibling=1` on NAME, the game's own per-TXD lookup; a TXD's picture goes on the row the game reads for it,
following affiliates to the row they point to (DECISIONS 105, 108).

### game build

`GTASAtool game build USRDIR LIST OUT [--mapcache]` starts from the game's own files (its .obb archives, never an
earlier build), applies the mods of LIST in order and writes OUT/mods with only the files that differ from the game's,
plus MINFO.BIN, a report and the limit check (exit 1 when the game would not load it). Remove a mod = delete its line
and build again. LIST has one mod per line, `NAME | OPTIONS | PATH | PATH ...` (`#` starts a comment), options:

- `whole-map`: a whole map of another version (the PS2 one), ids translated to the game's numbering (DECISIONS 103)
- `allow-resize`, `with-ipl`: as for game import
- `new-map`: a PC map mod with models of its own (IMG/DFF/TXD/COL, IDE, text IPL): free model ids, the IDE in
  data/maps/<mod>/ with a gta.dat line, the placements added to the end of the last map IPL, textures beside the
  game's (DECISIONS 109). PC plugins (.asi) are not used.
- `copy`: files already in the PS3's form, copied into mods as they are
- `-`: none

`--mapcache` means the EBOOT has the SA_Patcher patch mapcache, which a changed map needs (models/CINFO.BIN is made
for the original map). `game limits` checks a game folder the same way.

# tested

On a copy of the PC, PS2, PS3 (BLUS31584) and Android game files, December 2026: every TXD opened, rewritten byte for
byte and edited; every texture database record decoded and databases edited and reopened; every DFF converted between
the PC, PS2 and mobile forms and read back; every IMG rebuilt byte for byte. The tests in the repository (`cargo test`)
use generated files only; no game file is part of this project.

# credits

- **[MobileTexDBEditor](https://github.com/rod1onov98/MobileTexDBEditor) by rod1onov98** (MIT): GTASAtool started from
  it. The texture database code and the texture views still descend from it and carry its licence
  (`crates/gtacore/src/texture/LICENSE-MobileTexDBEditor`, `crates/gtatool-gui/LICENSE-MobileTexDBEditor`).
- **[PowerVR Native SDK](https://github.com/powervr-graphics/Native_SDK)** by Imagination Technologies (MIT): the block
  rules of the PVRTC decoders (notice in `crates/gtacore/src/texture/pvrtc2.rs`).
- **[DragonFF](https://github.com/Parik27/DragonFF)** and **[librw](https://github.com/aap/librw)**: references for how
  the RenderWare formats are laid out and for checking results. No code of theirs is part of GTASAtool.
- **Magic.TXD**: the model for the texture functions. **gta-img** and **IMG Console**: compared with for the archive
  rules. No code of theirs is part of GTASAtool.
- [Dear ImGui](https://github.com/ocornut/imgui), [imgui-rs](https://github.com/imgui-rs/imgui-rs) and
  [windows-rs](https://github.com/microsoft/windows-rs): see [THIRD-PARTY-NOTICES](THIRD-PARTY-NOTICES.md).

# license

[MIT](LICENSE). The files named under credits keep their authors' notices.

Not affiliated with or endorsed by Rockstar Games, Take-Two Interactive or Sony. "Grand Theft Auto" and "PlayStation"
are trademarks of their owners. You need your own copy of the game; keep backups of your files.
