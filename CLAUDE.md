# CLAUDE.md — context for continuing work on GTASAtool

All-in-one Rust toolset for GTA San Andreas files, mobile first (also PC): IMG archives, DFF models, TXD textures,
COL collision and the mobile texture database (`.txt/.dat/.toc`). The owner speaks Portuguese/English; reply in the
language of their last message. They work on Windows. Never push to GitHub or commit unasked; never edit the PC game folder; back up game files before changing them. 

**Read `DECISIONS.md` before changing format logic.** Every rule there was worked out against real game files; the
entry numbers are referenced in code comments.

## Code

Rust only (the C++ original was removed, DECISIONS 65). C++ file names in DECISIONS.md and in code comments refer to it.
Dear ImGui is 1.89.2 (from imgui-sys), driven through raw FFI wrappers in `crates/gtatool-gui/src/im.rs`; the Windows
shell is `src/bin/gtatool_gui/`. Window messages are queued in the window procedure, because file dialogs re-enter it
during a frame (DECISIONS 47).

## Priorities (from the owner)

The focus is understanding the PS2 version and making it work in the PS3 port (BLUS31584, run in RPCS3). That port is built on the PC game: ids, IDE, IPL and data are the PC's, so most PC things work in it. Convert PS2 -> PC format -> PS3, and use the PC twin of a file as the reference when something looks wrong (this is how the vehicle collision crash was found). Five goals: (1) multiplatform IMG tool that identifies each .img's origin; (2) MagicTXD-like texture functions; (3) good filtering of files inside .img/.ifp/.ipl; (4) convert files between origins (PS2 -> PS3) so they work; (5) study RenderWare of all versions. Hardware (D3D11) rendering is deferred; the software renderer is the current path.

Game tests are done by the owner in RPCS3 (they answer opened/crashed, or send a screenshot). To find a crash, split the import in halves (`img::Archive::load/erase/build`) and have each part tested; restore texdb\gta3.img, texdb\gta3 and models\MINFO.BIN between rounds.

## Layout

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

## Build and test

```bash
cargo build --release
cargo test --release
```

Large modules are folders (`mod.rs` + parts); a part reaches its siblings through `use super::*`, and its items are
`pub(super)` unless they are part of the public API (re-exported from `mod.rs`). Keep new code in the part it belongs to.

## Format knowledge you will need (details in DECISIONS.md)

- RenderWare chunk header: type u32, size u32, library u32 (0x1803FFFF for SA). Clump 0x10, struct 0x01, frame list
  0x0E, geometry list 0x1A, geometry 0x0F, material list 0x08, extension 0x03, atomic 0x14, skin 0x116, bin mesh
  0x50E, native data 0x510, night colours 0x253F2F9, frame name 0x253F2FE.
- Mobile native (WDGL) geometry: geometry flags have 0x01000000. 0x510 body = u32 attribute count + 24-byte
  descriptors (id: 0 pos, 1 UV, 2 normal, 3 prelit, 4 weights, 5 bone indices, 6 extra/night colour; type: 0 float,
  1 byte, 2 ubyte, 3 short, 4 ushort; normalized; components; stride; offset) + interleaved buffer of verts*stride.
  Short UVs are fixed point /512.
- **Size fields in mobile files do not describe the data.** Never trust nested sizes; follow the real layout
  (descriptor count, verts*stride). Two known directions:
  - Header too big ("clump claims N bytes more than stored", vehicles/cutscene): declared buffer =
    4 + 24*kinds + verts*(12 + uvSetBytes*sets + 4*prelit + 4*normals), sets = (flags>>16)&0xFF, uvSetBytes from the
    UV descriptor (4 short pair, 8 float pair — sandking.dff). File stores one UV set. ExplainClumpOverrun predicts
    the overrun exactly → shown as a NOTE, not a warning (DECISIONS 28, 33).
  - Header too small (extra colour attribute id 6 not counted, e.g. cn2_ringking.dff, 1212 gta_int files): the real
    data continues past the clump's declared end and IS present in the IMG entry. Never cut a file at its clump
    size; use the IMG directory size (DECISIONS 31). Files already cut that way are salvaged with a warning.
- Skin: PC 0x116 = [bones u8, used u8, maxW u8, pad][used list][4 idx bytes/vertex][4 float weights/vertex]
  [bone matrices][12 zero bytes]. Mobile native skin = [sub header][platform u32=2][bones u32][bones×16 floats];
  weights/indices are in the vertex buffer. Player/clothing models on mobile are PC-style skinned; cutscene models
  are native. Platform choice is data-driven (ClassifyDff), not hardcoded by name.
- IMG VER2: "VER2", count, 32-byte entries (offset sectors u32, size sectors u16, streaming size u16, name 24).

## Conventions

- Writes never change the input; outputs go to a new file (GUI Save keeps `.bak`).
- Exit codes: 0 ok, 1 validation problems, 2 error.
- Front faces are counter-clockwise on screen (keep for a future D3D11 path; `Platform::renderModel` hook returns 0).
- Every format finding gets a numbered DECISIONS.md entry naming the file that showed it, plus a test built from a
  generated fixture (no game files in tests; see the generators under crates/gtacore/tests).

## What exists for the PS2 -> PS3 work (details in DECISIONS 59-84)

- `gtacore::identify`: origin of a file or .img (PS2 / PC / Mobile-PS3); IFP and IPL contents. GUI filters by origin.
- `gtacore::texture::txd_edit`: replace/add/rename/remove textures of PC TXDs; PS2 TXDs: replace/rename/remove (no add).
- `gtacore::model::ps2` converts PS2 DFF to PC; `model::colconv` rewrites the PS2 vehicle collision plugin (headerless COL1) as COL3 - without it the PS3 game crashes after loading (DECISIONS 81).
- `gtacore::import::ps3` (GUI: Tools > Import PC/PS2 files into a PS3 game; CLI `GTASAtool game import USRDIR SOURCE... [--dry-run] [--allow-resize] [--with-ipl]`): DFF/COL/IFP/DAT into IMG entries, TXD textures into texdb. A texture whose picture differs a lot from the game's under the same name keeps the game's picture for other TXDs and goes in as NAME_<txd> for its own (DECISIONS 84, 105). IPL is off by default; `import::ipl` can translate PS2 binary IPL ids by model name (ids differ between PS2 and PS3) but the PS2 map has fewer placements than the PC/PS3 one.
- `game limits USRDIR [--mapcache]` checks the game + mods against the PS3 tables; `game build USRDIR LIST OUT` makes a mods folder from scratch from a list of mods (DECISIONS 105, 106). Texture name clashes go in as NAME_<txd> rows with hassibling=1, the game's own per-TXD lookup; a TXD's picture goes on the row the game reads for it, through affiliates (DECISIONS 108). List option `new-map` adds a PC map mod with its own IDE/IPL/COL (new ids, gta.dat lines; DECISIONS 109).
- Known open problem: after importing the PS2 gta3/gta_int/cutscene the game opens but looks wrong in play (DECISIONS 82). The converted stretch matches the PC model part by part, so look at textures, materials in the game's shader and streaming next. Restore from the .bak files the tool keeps (texdb\*.img.bak and texdb\<db>\*.bak) or from the owner's backup folder.

## Owner's standing rules

- Do not install packages (pip etc.) without asking.
- Run third-party code (e.g. DragonFF, used for comparisons) only with the owner's approval.
- Don't scan every entry of large IMGs unless asked — the owner checks those themselves.

## Open work

- `GTASAtool rw check` on a single extracted vehicle DFF still reports the explained header overrun as a PROBLEM;
  only `img validate` and the GUI apply ExplainClumpOverrun. Make rw check consistent.
- Textures in the 3D viewer: PC DFF done (IDE -> TXD, see DECISIONS 34); mobile texdb `.txt` still open.
- Hardware (D3D11) renderer — deferred by the owner.
- End-to-end test: PC DFF -> mobile + `texdb import-txd` pipeline.
- Skin split data is never produced (12 zero bytes written).
- PS2 imports run in RPCS3 so far: PS2 vehicles open (after the collision fix), full PS2 gta3.img, gta_int and cutscene open; the look in play is unresolved (see above).
- `.tmb` tail-pixel convention unverified; IMG GUI polish.
- Not done: vehicle shadow mesh, IPL text files, grass/vegetation (plants.dat; needs EBOOT analysis), PS2 TXD mip levels in game, reverse PS3 -> PS2 conversion.
