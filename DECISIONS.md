# Decisions

Why GtaTools does what it does, with the files that showed it. Code comments cite entries as "DECISIONS N".
Entries are in the order they were written; a later entry can supersede an earlier one (it says so in both).
Paths in entries 1-64 name the C++ tree, removed in 65.

## Starting point (before entry 1)
- `core/src/ImgArchive.cpp`, `core/include/ImgArchive.h`: GTA SA VER2 `.img` read/write (same style as TextureDb). Rebuilding an unchanged archive is byte-identical to the original (checked on player.img).
- `core/src/RwChunks.cpp`, `core/include/RwChunks.h`: RenderWare chunk-tree checker for DFF/TXD.
- `apps/cli/gtatool.cpp` + `apps/CMakeLists.txt`: console app for all these file types (`detect`, `img list|validate|extract|replace|add|remove`, `rw check`, `texdb list|validate`). Builds on Linux and Windows with no Win32/ImGui dependency.
- `tests/test_img.cpp`: 9 new tests. All 53 core tests pass on Linux.
- `tools/imgtool.py` (earlier Python prototype, superseded by gtatool).

## 1. ImGui integration not done
- ImGui integration not done. The Windows GUI cannot be compiled here, so I left `main.cpp` alone. The core and the CLI are the parts I could test. Wiring the IMG browser into the ImGui app is the next step.

## 2. Affiliate names with spaces
- Affiliate names with spaces (`affiliate=example text`) now read the whole quoted value. Regression test added.

## 3. PS3 `.tmb` files are rebuilt on save
- PS3 `.tmb` files are rebuilt on save: one record per texture, in TXT order. Replaced textures get a new small mip, deleted ones are dropped, added ones are appended. Unchanged records are copied byte-for-byte.
   - **Unverified:** the 8x8 DXT and 1x1 RGBA tail contents are a box-filtered guess. The real game convention is unknown, and I could not test the game.

## 4. Release build warnings
- Release build warnings (C4005 for `WIN32_LEAN_AND_MEAN` / `NOMINMAX`) fixed by guarding the `#define`s in `main.cpp` and `ImageIO.cpp`.

## 5. VER2 name fields are kept raw
- VER2 name fields are kept raw on rebuild, because the originals have leftover bytes after the terminating zero.

## 6. Replacement rules for DFF/TXD
- Replacement rules for DFF/TXD: the chunk tree must be valid, and top-level chunks must be clumps (DFF) or a texture dictionary (TXD). A change in the top-level clump count is blocked unless `--allow-structure-change` is given. `--force` writes anyway and prints warnings.

## 7. Container chunk types
- Container chunk types were taken from the observed player DFFs, not from a complete RenderWare spec. Other file types may need more entries in `CONTAINERS`.
   - **Severity rule:** only a first top-level clump that is broken, or a file with no chunks, is an error. Problems inside containers, or after a valid first chunk (raw pixel or vertex data, or layouts the checker does not know), are warnings. About 1,200 `gta_int.img` DFFs hit those warnings, so they are not proof of a bad file.
   - `gta_int.img` (1,967 entries, VER2) contains 1,901 DFF, 35 COL, 26 IPL and 5 IFP entries. COL, IPL and IFP are not checked yet.

## 8. The 21 overrunning DFFs in `cutscene.img` are reported as warnings, not errors
- The 21 overrunning DFFs in `cutscene.img` are reported as warnings, not errors. The uploaded file is an unmodified copy of the game's archive, so these entries ship that way. Each clump header claims 0.5–10 KB more than its directory entry holds, and the next entry starts right after the allocation. The cause is unknown. The game may load them fine, or it may show missing geometry. I did not test in-game. Nothing is repaired.

## 9. PNG import and DFF viewer not built
- PNG import and DFF viewer not built. They need a DFF geometry parser and a viewer, which is a separate piece of work.

## 10. Layout recovery for drifted directories (PC player.img)
- Layout recovery for drifted directories (PC player.img). The PC directory is self-consistent but points at the wrong bytes after the first entry. `ImgArchive::Parse` checks that each DFF/TXD entry starts with a RenderWare chunk (type or library-id check), and if not, scans the data for entries. Names come from the directory in order. Mismatches are listed as warnings (here: `zorromask.dff`/`zorro.txd` swapped, and one DFF with no directory name, kept as `unnamed_542.dff`). The rebuild writes a consistent directory, and the rebuilt PC file reads back with 0 problems.
    - I compared with `gta-img` (connorhaigh): its V2 reader takes the length from the first 16-bit field and ignores the second, so it would also trust the directory. It has no recovery.

## 11. `gtatool img rebuild`
- `gtatool img rebuild` writes the archive with a directory that matches the data. SA archives rebuild byte-identical.

## Not verified (as of entry 11)
- Whether the game loads modified archives or `.tmb` files without crashing.
- The `.tmb` tail pixel convention (see 3).

## 12. Unlisted data is counted and blocks rebuild unless forced
- Parse counts non-zero sectors that no directory entry or the header covers (`Archive::unlistedSectors()`) and adds a warning.
- `img rebuild` refuses when that count is non-zero, unless `--force` is given. Build() drops those bytes, and so do gta-img and fastman92's IMG Console (both read from the source).
- Recovered layouts skip this check and say so in a warning. Recovery turns every data run into an entry, so nothing is dropped there.
- Build() already rejects entries over 65535 sectors and names outside 1-23 ASCII bytes, matching gta-img's limits.

## 13. Overstated geometry sizes: preserved, not corrected
- In the 21 cutscene DFFs the geometry count in the 0x1A list matches the number of geometry headers (checked by scan). Most geometries chain exactly; others declare sizes a few hundred bytes larger than the distance to the next geometry. The summed overlap is close to, but not exactly, the clump overrun, so the exact rule is not proven.
- Earlier note that geometry headers sit "inside" the previous geometry's extension was wrong: the overlap is size inflation, not nesting.
- Save keeps entry bytes verbatim (no size rewriting), because a "corrected" layout is unproven and could break loading. A test pins this.

## 14. Rule for the cutscene clump overrun (supersedes the "unproven" part of 13)
- In all 21 overrunning DFFs of the clean cutscene.img: every geometry with flag bit 0x20000 declares 4 bytes per vertex that the file does not store, and the sum equals the clump overrun exactly. Geometries without that flag chain exactly. It is not compression; the stored data is just shorter than the declared sizes.
- `rw::ExplainClumpOverrun` implements this; `img validate` says "explained" or "NOT explained". Geometry headers are found by byte-wise scan (chunk sizes are not 4-aligned).
- The rule does NOT hold for the 3 overrunning DFFs in gta_int.img (off by 24 bytes in two, half in one). They stay "NOT explained".
- Save is unchanged: bytes are written verbatim. The rule is a diagnostic, not a rewrite, since the game loads these files as shipped.

## 15. Overrun rule restated in UV sets (refines 14)
- DragonFF (gtaLib/native_ps2.py) reads the UV-set count from geometry flag bits 16-23 and 4 bytes per vertex per set. The earlier "bit 0x20000" is that count being 2. The rule is now: missing = 4 x vertices x (sets - 1) for native geometries (flag 0x01000000).
- Same result on the 21 cutscene files; additionally explains gta_int's int_rest_main (3 sets, exactly 8 x vertices). int_boxing07 and range_main (3 sets) still do not fit (actual 4 x vertices - 24), so they stay "NOT explained".
- Other tools read through native data by its packet structure, not by declared chunk sizes. IMG directory: DragonFF reads the size as a u32; the others as u16. Not changed here.

## 16. Directory size fields
- VER2 row = u32 offset, u16 sectors, u16 second word, 24-byte name. gta-img writes the second word as 0 ("unused"); IMG Console names the two words second-priority and first-priority size and uses the second word when non-zero; DragonFF reads both as one u32. All real files here (cutscene, gta_int, both player.img) have 0 in the second word.
- We read the first u16 as the size, write 0 in the second, and now warn when a file has a non-zero second word.

## 17. DragonFF check of the three gta_int overruns (run with the user's permission)
- int_boxing07 (2762 verts) and range_main (1889 verts): DragonFF loads them and recovers every declared vertex, one UV layer and prelit colours for each, though the flags declare 3 UV sets. The data is complete; only declared sizes are inflated.
- int_rest_main (1670 verts): DragonFF fails on the file as stored, because it follows the declared native-chunk size past the end of the file. With zeros appended up to the declared clump size it loads all 1670 verts, one UV layer, prelit colours. So its data is complete too.
- Still unexplained: why boxing07 and range_main are 4 x verts - 24 short while rest_main is exactly 8 x verts short. Stored data in all three = 1 UV set + prelit colours, so the 3-set count in the flags does not match what is stored.
- A game-side check is still missing: nothing here shows whether the game reads these files.

## 18. gta_int and cutscene geometry is mobile WDGL, not PS2 (corrects 13-15)
- Tracing DragonFF showed `native_wdgl.py` is the reader that runs on gta_int.img, not `native_ps2.py`. My "PS2-style" description in 13-15 was wrong: this is the mobile (War Drum OpenGL) layout. The 4-bytes-per-vertex-per-UV-set rule in 14/15 is still what matches the 21 cutscene files, but its explanation in terms of PS2 UV packets is not established.
- WDGL native chunk (0x510) body: u32 attribute count, 24-byte descriptors (id, type, normalized, components, stride, offset), then one interleaved buffer of vertices x stride. `rw::ReadWdglGeometries` reads that without using declared sizes; `gtatool rw info FILE` prints it.
- Checked against DragonFF on int_boxing07, range_main and int_rest_main: vertex counts and x/y/z ranges identical. int_rest_main (which DragonFF cannot read as stored) is readable here.
- In all three, the 0x510 declared size exceeds 4 + 24 x attributes + vertices x stride by exactly the clump's overrun (11024, 13360, 7532). Still unexplained what those bytes are or why the declared sizes include them.
- A relation of this kind did not hold for the other WDGL geometries across the archives when I tried it with a crude vertex lookup, so it is not a general rule.

## 19. WDGL DFF -> PC DFF converter (`gtatool dff convert IN OUT pc`)
- Target platform: PC, chosen because it is the best documented and DragonFF can read it back. Others are not written yet.
- Copied unchanged: clump struct, frame list, material lists, atomics, clump extension, plugin chunks (e.g. night vertex colours 0x253F2F9). Rebuilt: geometry struct (flags recomputed: positions, textured+1 UV set, prelit, normals; native bit cleared), prelit colours, UVs (shorts divided by 512 as DragonFF reads them), triangles, morph target with a bounding sphere computed from the vertices, and a PC bin mesh (triangle lists per material, u32 indices).
- Strips are expanded with the same winding as DragonFF; degenerate triangles are dropped. Rebuilt triangle counts equal each geometry header's count on all three gta_int files.
- Declared sizes in the source are ignored; the walker follows the real end of each vertex buffer. Output sizes are exact, so the converted files pass `rw check` with 0 problems and 0 warnings (the sources overrun).
- Checked with DragonFF on int_boxing07, range_main and int_rest_main: vertices, UVs, prelit colours, triangles (set, material, winding) and material counts are identical to the originals.
- Not supported (reported as errors, not guessed): skinned geometry (bone attributes, plugin 0x116), geometry that is already PC style, truncated files. The extra-colour attribute (id 6) is not turned into a plugin chunk; an existing 0x253F2F9 chunk is copied.
- NOT verified: that the game loads the output. Texture conversion is not done: the command lists the texture names the materials need (`texture needed:`), but no TXD is written.
- Multi-geometry files (the cutscene vehicles) are handled by the same loop but have not been converted or checked yet.

## 20. Priority is mobile: PC DFF -> mobile DFF (`gtatool dff convert IN OUT mobile`)
- The user wants to build IMGs for mobile more than for PC, so the PC->mobile direction is the main one; 19 (mobile->PC) is kept as the check path.
- Mobile layout written, copied from what shipped files do: geometry struct of 40 bytes (flags, triangle count, vertex count, 1 morph target, sphere, hasVertices 0, hasNormals 0; no inline triangles, UVs or colours), native chunk 0x510 = attribute table + one interleaved buffer, Bin Mesh 0x50E with u16 indices. Attributes: id 0 float x3 (offset 0); id 1 short x2 = UV x 512 (offset 12); id 2 signed byte x3 normalized, one padding byte (normals, only when the PC geometry has them); id 3 ubyte x4 normalized (prelit). Stride 20, or 24 when both normals and prelit exist.
- Triangle lists (bin mesh flag 0, geometry strip bit clear): shipped files contain 531 of these (cutscene 509, gta_int 22), so lists are a form the game already ships. Strips are not generated.
- Geometry flags written: native bit, 1 UV set (bits 16-23), positions, textured, prelit, normals, light/modulate copied from the source. The shipped flags have extra bits (0x200 and a 2-set count in vehicles) whose meaning is unknown and are not reproduced.
- Sizes are written exact. Shipped files carry inflated sizes; we do not copy them, because the cause is unknown and exact sizes are what a normal RenderWare reader expects. The game has not been tested with either.
- Only the first UV set is kept (warning). UVs outside +-64 are an error (short fixed point, 1/512). Skinned geometry, geometry with several morph targets, files not in library 0x1803FFFF, and files that are already mobile are rejected with an error.
- Verified with DragonFF: mobile -> PC -> mobile on int_boxing07, range_main and int_rest_main gives identical vertices, UVs (1/512 exact), prelit colours and triangles (set, material, winding), material counts, and a readable atomic.
- NOT verified: the game loads the output; normals (no gta_int sample has them, so the byte encoding follows DragonFF's reader and the cutscene attribute table only); vehicles/skinned models.

## 21. player.zip (mobile, PS3, PC): mobile player models are standard skinned DFFs; PC names were shifted (name fix removed in 88)
- mobile `player.img` (shared with PS3): 152 DFFs, each holding 3 clumps, all skinned (plugin 0x116), geometry stored inline in the usual PC way (struct of ~29 KB), NOT the WDGL native layout. So the WDGL layout is not used for these models, and `dff convert` rejects them (skin). Mobile skinned models need no conversion from PC to be readable by the same code as PC; what differs is shown below.
- Comparing with `pc_player.img` after name correction: 146 of 152 mobile DFFs are byte-identical to the PC file of the same name. The 6 that differ are real edits: cowboy (214 vs 213 vertices), cs_hands (741 vs 230 vertices, 1164 vs 276 triangles), hands (739 vs 258, 1152 vs 300), neck (same geometry counts, flags 0x10076 vs 0x10036), torso and vest (401 vs 405 vertices). All six carry geometry flags 0x10076 where PC has 0x10036 (an added 0x40 bit).
- The PC archive's directory names were shifted by one row against its data: every data run is as long as the NEXT row says. The tool detects this (>= 90% of sector counts match the next row and clearly more than match the own row), assigns each name to its own data (row k+1 -> data k, row 0 -> the last run), and warns. The earlier "zorromask.dff holds a TXD / zorro.txd holds a DFF" finding and the "data entry with no name = afro duplicate" were symptoms of this shift, not separate anomalies. One extra data run (an identical copy of afro) still has no name.
- Consequence for `img rebuild` of a shifted file: the rebuilt archive carries the corrected names. It is therefore a different file from the one given; not tested in the game.
- Texture databases: mobile `player.pvr.*` (256 px), PS3 `playerhi.ps3.*` (512 px). Entry names are `<txdname>_<texturename>` (e.g. `afro_face_afro`), with `affiliate=` for textures shared between TXDs. The PC TXD names were shifted in the same way, so matching PC textures to texdb entries needs the corrected names.
- Not done: reading PC TXDs, converting textures to the PVR/PS3 formats, a game test.

## 22. TXD reader, `texdb import-txd`, `gtacore` library
- `txd::Read` decodes PC (D3D9) TXDs, level 0 only (8888/888/565/555/1555/4444/L8/A8L8/DXT1/3/5). Against the mobile player db: 346/347 non-affiliate textures hash-identical, 47 affiliates matched; only `jeansdenim_legs` differs (real difference).
- `gtatool texdb import-txd DB.txt SRC.img|.txd OUTDIR [--dry-run] [--allow-resize]` never touches the original; writes via saveAs. Skips textures whose `img=` hash already matches and affiliates.
- Size guard: when the TXD size differs from the db size (e.g. PS3 hi 512 px vs PC 256 px) the texture is skipped unless `--allow-resize`, so a db is never silently downsized.
- Core (TextureDb, ImgArchive, RwChunks, DffConvert, TxdReader) is the static library `gtacore`; `gtatool` and the texdb GUI are separate programs.

## 23. GtaToolGui: a GUI for gtatool in the look of MobileTexDBEditor
- Separate program `GtaToolGui.exe` (apps/gui, target in apps/CMakeLists.txt, MSVC only like the editor). `MobileTexDBEditor` and `gtatool` are unchanged. The window code has no Win32: `GtaToolApp*.cpp` hold all UI and logic and only talk to a small `Platform` interface (dialogs, textures, PNG); `GtaToolGui_win32.cpp` implements it with Win32 + Direct3D 11 (copied from the editor's main.cpp), `gui/headless` implements it with scripted answers and a software rasteriser.
- Same look: the theme (`ApplyTheme` is the editor's `applyBlackTheme`), menu bar, list left / preview middle / properties right / status line, dialogs without title bar, EN/RU switch. Not shared as code with main.cpp (that file is one translation unit with its own text table); a later cleanup could move the theme into a common header.
- Opens .img, .txd, .dff and texture-database .txt (button, Ctrl+O, drag and drop, command line). Operations, all in memory until saved:
  - IMG: list with size/type/check/state, TXD entries show their textures, DFF entries show RenderWare and WDGL findings; replace, add (bulk dialog), remove, extract, validate, DFF -> PC / mobile conversion (save as file, or replace the entry); Save writes `.bak` of the original once, Save As writes a new file. Saving asks first when unlisted sectors would be dropped or the directory had to be recovered (the `--force` cases of the CLI).
  - TXD: textures and PNG export. DFF: check, WDGL info, conversion.
  - Texture database: browse/preview, validate, PNG export, import from TXD/IMG through a plan dialog (the `--dry-run` list; sizes that differ are blocked unless "allow a different size"), Save / Save As. Editing (replace from image, add, delete) was added later, see section 29.
- The bulk add/replace dialog uses the CLI's checks (`guiops::CheckForArchive`): name, RenderWare structure, top-level chunk type, chunk count; "allow a changed top-level chunk count" and "ignore check problems" are the `--allow-structure-change` and `--force` switches.
- `ops` (core/src/Ops.cpp, formerly apps/gui/GuiOps.cpp) holds the checks that gtatool and GtaToolGui both use (`img validate`, `rw check`, replace/add checks) as functions that return data. Covered by tests/test_ops.cpp.
- Verified on Linux with the headless harness (screens of every mode, add/replace/remove/save/reload round trips, texdb import and save, Russian) and with the unit tests. NOT verified: the Win32/Direct3D shell (GtaToolGui_win32.cpp) was written against the editor's code but not compiled or run here; real game files were not used (sample IMG/TXD/DFF/texdb are generated by the harness).
- Not done: 3D view of DFF models, image-to-TXD, editing texture databases beyond TXD import, remembering window state.

## 24. gta_int.img "broken" DFFs: nested sizes in mobile native geometry
- The GUI/CLI flagged ~1200 of the 1967 gta_int.img DFFs (4855 warnings). They are not damaged: the outer clump matches the file, every vertex buffer lies inside the file with valid positions, but the nested size fields (the 0x510 chunk declares less than its attribute table + vertices*stride) do not describe the data, so a size-driven walk reads garbage.
- `rw::Check` now moves those warnings into `Walk::notes` (one informational line) when the first chunk is a clump that fits the file and every native geometry is readable (`IsShippedNativeLayout`). Files with an unreadable buffer keep their warnings. Result: 163 -> 11 warnings; the remaining ones are the known overruns (UV-set rule, int_boxing07, range_main).
- Not established: what the 64-72 bytes after the vertex buffer are (colour-like data) and why declared sizes are short; the game reads these files, so only the outer sizes are trusted here.

## 25. DFF visualizer (`mesh::LoadDff`, `mesh::RenderSoftware`)
- Core (`gtacore`): `DffMesh.h/.cpp` reads PC DFFs directly (struct triangles, first UV set, prelit, normals; computed when missing; frame transforms applied through atomics) and mobile WDGL DFFs through `convert::WdglToPc`. Skinned PC models show in bind pose. Camera: orbit (yaw/pitch), distance in model radii, pan, wireframe, back-face culling.
- Rendering is a software rasteriser (z-buffer, perspective-correct UV, headlight), uploaded as an ordinary texture, so it works in the Win32 shell and the headless harness alike. Hardware rendering was deliberately left out for now (not needed yet); `Platform::renderModel` exists with a default of 0 = "no GPU path" so a Direct3D 11 version can be added without touching the app. When added, front faces are counter-clockwise on screen (checked: with software culling of area > 0 the outside of the bath shows).
- Textures are not drawn yet (`TextureSet` is already part of the API; materials carry the lower-case texture name). Next: PC IMG = its own .txd, mobile = texdb .txt chosen by the user.
- WdglToPc now drops a plugin chunk that runs past the end of the file with a warning (night vertex colours, 0x253F2F9, in gta_int.img); before, those ~1200 files failed to convert at all.
- Checked on real files: player.img 152/152 models load; gta_int.img 1887/1901 (the 14 others start with chunk 0x2B, not a clump); cutscene.img 233/317 (84 are skinned mobile native geometry, which the converter does not support yet).

## 26. Skinned models: how they work on mobile, reading and making them
- Two kinds of skinned DFF exist in the mobile data. (a) Player and clothing models (`player.img`) are ordinary PC style skinned DFFs (skin plugin 0x116 with per-vertex data inside the chunk), byte-identical to PC for 146/152 files: no conversion is needed for them. (b) Cutscene models (`cutscene.img`, 84 files) are WDGL native geometry.
- Native skin layout: the vertex buffer carries attribute 4 (bone weights, 4 x unsigned byte normalised, or unsigned short normalised in some files) and attribute 5 (bone indices, 4 x unsigned byte). The 0x116 chunk holds only `[struct sub header 12][platform u32 = 2][bone count u32][bone count x 16 floats]`, the inverse bind matrices (the 4th column is padding with garbage). The frame list keeps its 0x11E hierarchy plugin unchanged.
- PC skin chunk (0x116): `[bones u8][used bones u8][max weights u8][pad]`, used bone list, 4 index bytes per vertex, 4 float weights per vertex, bone matrices (16 floats each), 12 zero bytes (no skin split data).
- `WdglToPc` builds that chunk from the native data; `PcToWdgl` does the reverse (weights quantised to bytes whose sum is exactly 255, indices copied, matrices copied with the padding column set to 0,0,0,1).
- Verified: all 84 skinned cutscene geometries converted to PC match DragonFF's reading of the mobile file (indices exact, bone count and matrices exact, weights equal). DragonFF divides unsigned short weights by 65435 instead of 65535 (a typo in its `unpack_attrib`), so for the ~10 files with ushort weights its numbers are 0.15% high; ours are right. Round trip mobile -> PC -> mobile: indices exact, weights within one byte step; `cs9mm` vertex buffer byte-identical.
- Not verified: that the game accepts a generated skinned mobile file (no device test); skinned models are shown in bind pose only; skin split data is not produced.
- Cutscene.img now loads 317/317 models in the viewer.

## 27. `img create`, `--target`, platform preparation; top-level extension chunk; vehicle parts in the viewer
- `convert::PrepareForTarget` decides from the data (never from names): `ClassifyDff` = not a model / PC / PC skinned (skin plugin in a geometry extension) / mobile native. Target PC: native -> PC. Target mobile: PC -> native, skinned PC stays PC style (the mobile player.img holds PC style skinned models) unless `--skinned native` (cutscene.img style). Non-DFF files are copied; a TXD for mobile gets a warning (textures live in the texdb).
- `gtatool img create NEW.img FILE|FOLDER... --target pc|mobile [--skinned keep|native] [--force]`; `--target` also works on `img add` and `img replace`. Each conversion is printed with the textures the model needs.
- Whether the mobile game accepts a PC style *unskinned* model, and whether mobile gta3.img (cars, props) is native like gta_int.img, is not verified: no such IMG has been seen. Native is the default for unskinned models because that is what every unskinned mobile model seen so far is.
- Bug: the add/replace check reported "top-level chunk type 0x3 is not 0x10" for every DFF that ends with a top-level extension chunk (cars, many props). Now the first chunk must be the clump (or dictionary) and later top-level chunks may be extensions (0x03). Same fix in the GUI check.
- Bug: `PcToWdgl` stripped trailing zero bytes before checking the clump size, so a PC file whose last data bytes were zero was refused ("claims more bytes"). An exact clump size is now trusted.
- `WdglToPc`: when the mobile file ends before its atomics (gta_int.img `ammo_box_c2`), one atomic per geometry is created on frame 0 and an empty clump extension added, with a warning; before, the PC file had no atomic and would draw nothing.
- Viewer: parts whose frame name ends in `_dam` or `_vlo` are not drawn (vehicles hold every part twice plus a very low detail body, which piled up). Not verified on a real car file.

## 28. "clump claims N bytes more than stored" is the shipped layout, and the rule is now exact
- The check compares the clump's size field with the bytes the IMG entry really holds (whole sectors, so padding is already counted); on well formed files (player.img, PC player IMG) it never fires, so the arithmetic is right. It fires on mobile native DFFs whose size fields were written for a different buffer than the one stored.
- Exact rule, found by decoding int_boxing07 and range_main (previously "4 x vertices - 24, unexplained"): every native geometry declares its buffer as `4 + 24 x kinds + vertices x (12 + 4 x UV sets + 4 x prelit + 4 x normals)`, where kinds = 1 (positions) + (UV sets > 0) + prelit + normals, all taken from the geometry flags. The stored buffer has one UV pair only and may hold an extra colour attribute (id 6) with its own descriptor. Declared minus stored, summed over the geometries, equals the clump's excess: 21/21 cutscene.img files and 3/3 gta_int.img files (int_rest_main, int_boxing07, range_main) are now explained; before, 2 were not.
- Messages now say "shipped layout, not damage". Severity stays Warning (a clump that claims more than it holds is unusual), but an explained one is a property of the original game files, and rebuilding the IMG keeps those bytes untouched.

## 86. COL files in the 3D view (written between 28 and 29; was numbered 24 by mistake)
- A COL file holds several collision models, each in its own local frame (near its origin), so the GUI shows one model at a time with a selector instead of stacking them.
- `core/src/ColMesh.cpp` reads COL1, COL2 and COL3 models (port of INU_Core `core/col.py`, `read_col`): faces, box and sphere primitives (spheres as an icosahedron). Shadow mesh and face groups are not drawn. Triangle counts match the Python reader on gta3.img (lahills_1.col: 19 models, 6741 faces, 12 boxes).
- The GUI opens standalone `.col` files and `.col` entries of an archive, shows them in the same 3D view as DFF models, and lists the model/face/box/sphere counts under "Collision".
- Tests: tests/test_colmesh.cpp (COL1 box and face, non-COL input, truncated model).

## 29. GtaToolGui replaces MobileTexDBEditor
- GtaToolGui now does everything the editor did, so MobileTexDBEditor is obsolete (its code is left in place, unchanged). The last gap was editing a texture database:
  - Replace (`Ctrl+R`): one image file through a dialog; with several textures selected, a folder of images named like the textures (`name.png/.jpg/.jpeg/.bmp`). Affiliates are never replaced; the message names the texture they use.
  - Add (`Ctrl+I`) and dropping image files into the window: one batch dialog (same list as the TXD import). A file named like a texture replaces it, any other file is added; the size column shows `current > new *` when the resolution changes (allowed, as in the editor).
  - A file named like an affiliate replaces the texture the affiliate uses (state "Via affiliate"). If two files target the same texture the one named exactly like it wins, the other is "Duplicate" (blocked). A dangling affiliate is "Blocked".
  - Remove (`Del`): one or several textures, after a confirmation. Entries are only marked deleted until Save.
  - png= / img= rows are written by `TextureDatabase::replace/add` (hash of the file bytes and of the pixels), as in the editor.
- `Platform` got `loadImage` and `imageSize` (Win32: the imaging component through `imageio`; headless: uncompressed BMP only), so the app code still has no Win32.
- The action buttons of a database wrap onto a second row; the footer reserves the height.
- The command line tool has no image editing (no image decoder outside Windows); `texdb import-txd` stays the scripted route.
- Verified with the headless harness (drop of mixed files, apply, Save in place with .bak files, `gtatool texdb validate` of the result, single / folder replace, affiliate refusal, delete, Russian). The Win32 shell was cross-compiled with mingw-w64 but not run.

## 30. Parts list for DFF, model list for COL, explained overruns are notes
- DFF: the viewer no longer decides what is hidden. Every atomic is a `mesh::Part` with a name (its frame name, else "geometry N") and a role (normal, `_dam` damaged, `_vlo` low detail); duplicates stay flagged. The right pane lists all parts with a checkbox (All / None / Default, Ctrl+click = show only that part). `RenderOptions::partVisible` carries the choice; empty means `DefaultVisibleParts` (normal and not overlapping). Damaged, low detail and overlapping parts start switched off but can be turned on.
- COL: the previous/next arrows above the preview are gone; the right pane lists every collision model (name, faces, boxes, spheres) and a click shows it.
- gta3.img (the mobile vehicle archive, 177 entries): 166 DFFs, all explained by the exact rule of decision 28 and all loadable. A clump whose excess equals the prediction is now a NOTE (Check column "ok", info line in the report, no warning count); an excess the rule cannot explain stays a warning. validate: gta3.img 0 problems / 0 warnings, cutscene.img 0 / 0.
- Tree: the user's tree (ColMesh, duplicate-part detection, loadImage) replaced ours as the base; everything since decision 28 was applied on top of it.

## 31. Mobile headers undercount the extra colour attribute; a file cut at its header size is salvaged (cn2_ringking.dff)
Mobile native geometry stores a per-vertex extra colour (attribute id 6) in the vertex buffer, but the 0x510 size and every size above it
(geometry, extension, geometry list, clump) are written as if it were not there: declared = 4 + 24*(kinds without id 6) + verts*(12+4+4).
The real data is longer than the clump header says. In gta_int.img 1212 of 1887 DFFs are like this, and in every one the full data
(night colours, atomics, clump extension) is present inside the IMG entry. Readers must follow the real layout and the IMG entry size,
never cut a file at its clump size.
cn2_ringking.dff as received is exactly 12 + clump size = 17877 bytes, i.e. it was cut at the header by whatever extracted it; the
real file is 17877 + 2240 (1332 + 908, the two undercounts) = 20117 bytes (10 sectors). Geometry 1 reads exactly by the real layout
(buffer 327*24, night colours 4 + 327*4, mesh extension, 2dfx, then geometry 2 at the expected byte). For such cut files the converter
keeps the stored vertices of the last geometry, drops triangles that need the rest, creates atomics and warns. Re-extracting the entry
from the IMG with a tool that uses the IMG directory size gives the complete file.

## 32. MobileTexDBEditor removed
GtaToolGui covers every function of the old editor, so its program (src/main.cpp), its build (the root CMakeLists.txt built only
MobileTexDBEditor.exe) and demo.jpg were deleted. TextureDb (gtatool texdb, the GUI's database view) and ImageIO (GUI image import /
png export) stay in the core. The root CMakeLists.txt now builds tools/ (gtatool everywhere, GtaToolGui on Windows) and, with
-DGTATOOLS_TESTS=ON, the tests; CMakePresets.json gained a "linux" preset. The README describes gtatool and GtaToolGui and keeps the
texture database notes.

## 33. UV sets are counted at their real size in the overrun rule (sandking.dff)
sandking.dff (gta3.img) was the only file whose clump overrun (11516 bytes) the rule did not explain. 34 of its 35 geometries follow
the rule; the one at byte 129264 (1204 vertices, flags 0x01010476) stores its UVs as floats (8 bytes a set, stride 24) and its declared
size counts them at that size (4 + 72 + 1204 x 24 = 28972 = the stored buffer). The rule assumed 4 bytes a set, predicted less than the
buffer and gave up. It now takes the UV set size from the UV attribute descriptor (short pair 4, float pair 8); the predicted overrun
is then 11516, exact. The file itself was always read and converted correctly.

## 34. A PC model's TXD is named by the IDE, not by the model

- `countryW.ide` (game data/maps/country/): `17471, cuntybitx, cuntwlandse, 299, 0`. The model `cuntybitx.dff` (in models/gta3.img) uses the dictionary `cuntwlandse.txd`, which is also in models/gta3.img. No `cuntybitx.txd` exists anywhere in the install, so a lookup by the model's own name finds nothing.
- So the TXD for a PC DFF is found in two steps: the IDE gives the dictionary name (object sections objs, tobj, weap, cars, peds, anim; the third field after the id and the model), then the dictionary is looked for in the archives that may hold it. The archives are read by directory and one entry at a time (gta3.img is 937 MB), never loaded whole.
- Implemented in `core/src/TxdLookup.cpp` (IdeMap, FindTxd, UsedTextures) and `img::ReadDirectory` / `img::ReadEntry`; `gtatool dff textures` and GtaToolGui's Textures menu use them. Checked on the game install: `gtatool dff textures "gta3 extraido/cuntybitx.dff" --txd-img gta3.img` reports 12 textures, all found.
- Tests: tests/test_txdlookup.cpp (IDE sections, first entry wins, IMG lookup, unreadable archives, texture check).

## 35. PVRTC 4bpp records are RLE-coded in 16-byte units
- `texdb` PVRTC 4bpp records (encoding 0x8C02) keep the RLE flag in the record header (`rle` != 0 in 739 of the 773 textures in gta3.txt),
  but the flag value does not say which stream is raw. The RLE unit has to be 16 bytes (two 64-bit PVRTC blocks). With the 8-byte unit
  used before, the decoded blocks were noise (mean error 22.5 against DXT); with 16 the mean is 6.9 over 773 textures (ETC1 8.4).
- Checked on `711doors1` and `creme128` (gta3.txt): the same mean with the Python decoder pasted by the owner, a port of it in C++, and
  the Rust crate `texture2ddecoder` 0.1.2 (`decode_pvrtc_4bpp`) on the same dump, so the remaining error is not in the decoder.
- Still wrong: about 40 cut-out and fence textures (sjmfnce, metfence2_64HV, ...) have errors above 20. Turning off the transparent
  table (10.4) or the punch-through rule (9.8) makes the mean worse, so those rules stay. 4bpp stays visible (owner decision).
- 2bpp is still refused. It has not been tested with the 16-byte unit.
- The PowerVR Native_SDK repository has no PVRTC decoder (checked from the repository pages, not the PVRTexLib source).

## 36. PVRTC 2bpp decodes; its RLE unit is 32 bytes
- The 2bpp decoder is `core/src/PvrtcDecode2bpp.cpp`. The block rules (direct mode, the H/V/H&V interpolated modes selected by colour A
  bit 0, the 8x4 word layout and the quadrant mapping) were read from the 2bpp path of Imagination's `PVRTDecompress.cpp` (MIT, in the
  PowerVR Native SDK, `framework/PVRCore/texture/PVRTDecompress.cpp`). The code is a new implementation written for this project, not a
  copy of that file. Its output is bit-exact with an earlier direct port of the reference on all 6915 2bpp textures in gta3.txt (FNV-1a
  hash comparison). The file credits the reference at the top; its MIT licence text, once removed at the owner's request, is back since entry 97 (the project is now published).
  The 4bpp decoder in `TextureDb.cpp` is still our own.
- The RLE unit for 2bpp is 32 bytes. Found by testing the RLE-coded 2bpp records (293 of 6908) against DXT: unit 8 gives mean 26.9,
  16 gives 20.5, 32 gives 2.9. Records with `rle=0` are raw and do not depend on the unit. Across all 2bpp textures the mean error is
  3.96 over 6915 textures, with one above 20 (the direct-mode-only decoder gave 8.6 with 245 above 20).
- The 4bpp unit stays 16 bytes: with 32 the 4bpp mean is 24.5 (16 gives 7.0), so each format has its own unit size.
- Tested: `tests/test_pvrtc2.cpp` (direct modulation 0 and 1, truncated payload). Not tested in the game.

## 37. Row properties in the .txt databases: the full set, and what the editor shows
- Surveyed all 16 texdb `.txt` files (Android and PS3, 33,660 lines, every row including affiliates and the `cat=`/`defaultformat=`
  header lines). Keys on texture rows: flags written as `key=1` (camnorm 212 rows, decalz 222, forcez 14, hassibling 2278 incl.
  affiliates, noalphatest 50, streammode 520); `mipmode=0` (430 rows; absence means 1); numbers `alphamode` (1, 2), `detailtile`
  (11 values 20..250), `format` (1, 3, 4, 6, 7, 8), `hasdetail` and `isdetail` (1..14). Plus `affiliate=` (string, not editable).
- Not present in any game `.txt`: `category id` and `hasbias`, which the external TXD tool shows. Not added: their meaning and
  storage key are unknown. Also not present: the `txtgrass0_1` example from that tool.
- What the editor does: `texdb::textureProperties()` lists the keys above (flags as on/off, numbers with a select box of the
  observed values). Flags are written as `key=1`; off removes the key, except `mipmode`, which is written as `mipmode=0`.
- The meanings of the numeric keys (format, detailtile, hasdetail, isdetail) are not known from the files. The editor shows the
  numbers as they are in the database.
- Tested: `Properties_*` in tests/test_texdb.cpp (round trip keeps the other keys and their order).
- Checked on every row of the 16 files (33,644 entries, affiliates included): each known property was read and written back, and
  no row changed. No key on any row is outside the editor's list.
- The editor: side panel "Properties" button, Entry > Properties, and a Properties column in the import/add batch for new textures
  (the values are written when the batch is applied). Headless screenshots of the popup were checked; the batch apply and
  the OK on an existing row were not run end to end in the GUI.
- Searched the original game files for `hasbias`, `catid`, `category` and `txtgrass`: none found in the Android OBBs (main and
  patch, including every texdb text inside them), the PC ISO, the Android and PS3 folders, or the Steam PC install. `camnorm` and
  `decalz` are in the official OBB texts, so the keys the editor shows come from the game. The OBBs contain no native library
  (libGTASA.so is in the APK, which is not here), so whether the engine parses `hasbias` or `category id` is not decided yet.

## 38. Encodings in the game's texdb .dat files, and the per-texture store format
- Record encoding words counted in the game's own .dat files (record headers walked from the first record):
  mobile.pvr.dat 0x8033 x182, 0x8363 x15; mobile.dxt.dat 0x83F3 x182, 0x83F0 x15; gta_int.pvr.dat 0x8C01 x2193, 0x8C02 x245,
  0x1401 x5; gta3.pvr.dat 0x8C01 x9184, 0x8C02 x784, 0x8363 x145, 0x8033 x45, 0x190A x2; gta3.etc.dat 0x8D64 x9184, 0x8033 x740,
  0x8363 x146, 0x8034 x88, 0x190A x2; txd.pvr.dat 0x8C02 x239, 0x8033 x147, 0x8C01 x139, 0x8363 x7, 0x83F0 x5, 0x83F3 x1, 0x1401 x1.
- So the game's "uncompressed" records are RGBA4444 (0x8033), RGB565 (0x8363) and RGBA5551 (0x8034); RGBA8888 (0x1401) is rare.
  Records of different encodings sit side by side in one .dat, so each texture carries its own encoding word.
- The `.unc.tmb` files hold only the small mip: mobile.unc.tmb 0x1401 (1x1) x197; gta_int.unc.tmb 0x8033 x245, 0x8363 x2193,
  0x1401 x5. No `.unc.dat` exists in any folder.
- The editor can store a texture as Auto (raw RGBA8888 on the mobile files, DXT on PS3/Xbox 360 as before), RGBA8888, RGBA4444,
  DXT1 or DXT5. ETC1, PVRTC and RGB565/RGBA5551 encoders are not written yet, so they are not offered.
- Whether the engine loads raw RGBA8888 or 4444 records of a full-size texture is not checked in game.
- Tested: `StoreAs_*` in tests/test_texdb.cpp (the chosen encoding word is written and reads back).

## 39. Model textures on mobile and PS3 come from the texdb folders
- The mobile and PS3 games have no TXD files for models. Their textures are the entries of the texture databases:
  `<game>/texdb/<name>/<name>.txt` (with its .dat/.toc), next to the archives `<game>/texdb/<name>.img` (seen in
  android\gtasa\texdb and ps3\PS3_GAME\USRDIR\texdb, the same layout on both).
- So a model's material names are looked up by name, case-insensitively, in the databases. The database named like the
  archive the model came from (gta3.img -> gta3.txt) is tried first, then the others by name. The first one that holds a
  name wins. The source of each texture is shown in the viewer and by `gtatool dff textures`.
- The lookup only runs when no TXD is found (PC models keep the IDE -> TXD path, DECISIONS 34).
- Tested: `TexdbLookup_*` in tests/test_texdb.cpp. Checked by hand on ammo_box_c2.dff (gta_int.img) and bbb_lr_slv1.dff
  (gta3.img) through a junction to the real texdb folder: all textures found and drawn in the viewer.
- Not checked: PS3 DFFs (the folder layout matches, but no PS3 model was opened), and no cache of the opened databases
  yet, so each model selection opens its databases again.

## 40. Mobile/PS3 database images are shown as stored (the flip described below was removed)
- Superseded: the owner compared mobile mecgrl2 (PVR and DXT) as stored and flipped with the model. As stored is right for
  both records, so `TexturesFromDatabases` no longer flips rows. crogrl1 (mobile) is wrong both as stored and flipped; its
  cause is still open. The evidence below is kept as history.
- The texdb images decode top row first (the PNG from `texdb export` is upright). Mobile model UVs use V = 0 at the bottom.
  Shown on crogrl1.dff (gta3.img) with its texture CROGRL1 (gta3.txt, 128x256 row): without the flip the head samples the
  black waistcoat and the arms the white hands; with the flip the woman's face is on the head and the skin, hair and
  clothes land where they belong.
- So `TexturesFromDatabases` flips the rows of every loaded texture. The shared renderer and the PC TXD path are unchanged
  (PC textures keep their own convention).
- Tested: `TexdbLookup_TextureComesFromTheDatabaseBesideTheArchive` checks the first loaded row equals the last decoded row.
- Not checked: PS3 models; the PVR copy of CROGRL1 is 256x256 while the DXT and ETC copies and the .txt row are 128x256,
  so the viewer uses the DXT copy (first platform in the database), which renders correctly.
- Check against the PC copy of the same texture: MECGRL2 exists in the mobile gta3.txt (128x256, exported as PNG) and in the
  PC mecgrl2.txd (128x256). Mean absolute pixel difference (every second pixel): unflipped 74.1, V-flipped 53.8,
  H-flipped 72.2, both flipped 69.1. So the mobile texdb rows are stored bottom-up relative to the PC TXD. The PC path
  needs no flip. DragonFF (Blender importer) confirms the PC convention: TXD row 0 is the top, and DFF V = 0 is the top
  (it imports V as 1 - v for Blender's bottom-left origin). Source: github.com/Parik27/DragonFF (ops/dff_importer.py, txd_importer.py).
- megrl2.dff in the PC gta3.img does not exist; the file is mecgrl2.dff (Michelle). A Liberty City fix mod reports that
  Rockstar's Michelle texture is flipped in the original game, so the PC view is the stored data and may keep that flaw.

## 41. Viewer uses the PVR record of a mobile texture when there is one
- crogrl1's UVs cover the whole 0-1 square. The PVR record is 256x256; the DXT and ETC records and the .txt row are
  128x256 (the DXT record's header and stored size both match 128x256, so it is not cut short). Stretching the 128x256
  image over the square would squeeze it sideways.
- So `TexturesFromDatabases` decodes the PVR record first and falls back to the first platform that decodes.
- Tested: `TexdbLookup_PvrRecordIsPreferred` (the loaded image is the PVR one). Not checked in game or on a PowerVR device.
- Open: whether the game itself shows the 256x256 PVR copy on a PowerVR device; the DXT/ETC copies are not changed.

## 42. (Superseded by 43 and 40) Texture orientation: PC TXD and mobile texdb were both shown flipped
- PC: superseded by 43. The PC textures are shown as stored (no flip), except the ones named in
  `kPcTexturesFlippedInGame` (TxdLookup.cpp).

## 43. PC textures are shown as stored; mecgrl2 is the one the game draws upside down
- A survey of 24 PC character models (sheets rendered with and without the V flip, judged by the owner): the unflipped
  render was right for every model except mecgrl2, and the two-texture models (bmycr, bmydrug, wfyst) could not be
  judged because the survey renderer loads one texture.
- mecgrl1, mecgrl2 and mecgrl3 have identical UV layouts (head at V about 0.07), and the owner says mecgrl1 and mecgrl3 are
  right unflipped. The TXD headers of mecgrl2, crogrl2 and crogrl3 are identical except for the name. So mecgrl2's
  texture image itself is stored upside down, and the game draws it that way too (the owner confirmed).
- So `TexturesOf` shows PC textures as stored and flips only the names in `kPcTexturesFlippedInGame` (mecgrl2).
  No general rule has been found; a model whose texture is flipped in the game needs its name added there.
- Open: the two-texture models (bmycr, bmydrug, wfyst) are not checked; the viewer's per-model flip has not been tried on
  other PC models.
- Mobile (corrected later, see 40): the owner compared mobile MECGRL2 (PVR and DXT) as stored and flipped with the model, and
  as stored is right. Database textures are not flipped; only the PC names in `PC_TEXTURES_FLIPPED_IN_GAME` are.
- crogrl1 and crogrl2 (mobile) are wrong in the game files themselves (44).

## 44. Mobile crogrl1 and crogrl2 are bugged in the game files, not in the viewer
- The owner found that both mobile models look wrong in the game's own files: as stored and flipped, both textures and
  the models disagree, so no orientation fixes them. The geometry parses cleanly (no RW warnings), and both texdb records
  are 128x256 like mecgrl2's. They stay as stored; the viewer is not changed for them.
- Open for a later check: the PC crogrl2 texture looked right on the survey sheet, so only the mobile files are affected.

## 45. PC to mobile: UVs outside the fixed-point range are written as floats
- The mobile UV attribute is a short pair in 1/512 units, so it only holds -64..64. Some PC geometries (in the gta3 models
  that failed batch conversion with "does not fit the mobile fixed-point format") have larger UVs (texture tiling).
- Such a geometry now gets a float UV attribute (descriptor type 0, 2 components, 8 bytes a vertex). The descriptor table
  already allows this; the game's format is not changed. The writer warns "UVs outside +-64 stored as float".
- Geometries with UVs in range are written as before (short pair, 4 bytes a vertex).
- Tested: `Convert_PcToMobileStoresOutOfRangeUvsAsFloatAndReadsThemBack` (value 100.0 survives the trip back to PC).
- Open: not verified in the game; a PS3 build with float UVs has not been run.

## 46. Text .dat files share no layout, so they are edited as lines and values
- Surveyed the Android, PS2 and PS3 data folders: tables split by tabs, spaces or commas, keyword sections
  (carcols.dat, carmods.dat, shopping.dat), prefix row types (weapon.dat), and long numeric rows (water.dat).
- object.dat has rows with a missing comma ("20.0<tabs>0.99"), so values split on commas AND whitespace.
- Comment marks: '#', ';', "//" anywhere; '*' only at the start of a line (object.dat).
- Most files are CRLF; colorcycle.dat and water.dat are LF; several have no final newline. weapon.dat uses the
  single byte 0xA3 as a row prefix. So the reader keeps every byte and an edit rewrites only the changed values.
- The CSV carries a hash of the original, so it cannot be applied to a different version of the file.
- A number rewritten in another form (0.00000 -> 0) is not a change: spreadsheets do that on save. A ';' delimiter and
  a UTF-8 BOM are accepted for the same reason.
- Binary files with the .dat extension (paths/ROADBLOX.DAT, audio/CONFIG) are refused.
- Tests: tests/test_dat.cpp. Open: edited files have not been tested in the game.

## 47. The Rust port keeps Dear ImGui and the C++ behaviour
- The GUI library stayed (Dear ImGui, through imgui-sys 1.89.2), so the design carries over; the Win32 + D3D11 shell is
  written against the `windows` crate. imgui-sys has no backends, so the draw-list renderer and input are our own.
- A file dialog runs its own message loop in the middle of a frame, so the window procedure only records drops, close
  and resize; the main loop applies them.
- Parity was checked against the C++ build: command line output over 60 commands, DFF conversion bytes on real vehicle
  and ped files, and headless GUI screenshots and saved files.
- Open: PVRTC/ETC1/565 decoding was not compared against the C++ decoders on real files; the real window's file
  dialogs, drag and drop and unsaved-changes prompt were not exercised.
- Tests: rust/crates/gtacore/tests and the unit tests beside dat.rs, img.rs and pvrtc2.rs.

## 48. Android and PS3 keep the IDE files beside texdb, not beside models
- PS3 USRDIR/texdb/gta_int.img and USRDIR/data/maps/interior/props.ide (same on Android): `2054, CJ_CAPT_HAT, CJ_AMMO`.
  The lookup only knew `models`, so cj_capt_hat.dff was reported as using cj_capt_hat.txd.
- The data folder is now the sibling of `models`, or of `texdb` when there is no `models` folder above the file.
- Rust version only (the C++ tree is no longer changed).
- Test: game_data_folder_is_beside_texdb in rust/crates/gtacore/tests/txdlookup.rs.

## 49. An entry is only trimmed when what is removed is zeros (gta_int.img, mobile)
- `exact_bytes` cut an entry where the last top-level chunk ended. For the mobile files of entry 31 that is before the end of the data, so loading, extracting and batch conversion lost night colours, atomics and sometimes vertices: about 12,000 of the 15,300 Android and PS3 DFFs were affected.
- Now the cut happens only when every byte after that point is zero; otherwise the whole entry (sector size) is kept.
- Test: `exact_bytes_keeps_data_past_the_clump_size` in rust/crates/gtacore/tests/img.rs. The C++ tree still has the old behaviour.

## 50. A DFF can start with a UV animation dictionary (sfw_waterfall.dff, chinafurn1.dff)
- 25 mobile DFFs in gta3.img and gta_int.img (water, neon signs, lawns) have chunk 0x2B before the clump. The converters and the classifier asked for the clump at byte 0, so these could not be viewed or converted.
- Now leading 0x2B chunks are skipped and copied unchanged in front of the converted clump. The archive replace/add check and the mobile layout note accept them too (the latter silenced two false warnings, chinafurn1.dff and tr_man_glass.dff).
- Test: `uv_animation_dictionary_before_the_clump` in rust/crates/gtacore/tests/model.rs.

## 51. A breakable plugin can declare only its header (aw_streettree1.dff)
- In aw_streettree1.dff and aw_streettree2.dff (mobile gta3.img) chunk 0x253F2FD declares 52 bytes and the vertex, triangle and material arrays follow it. The next geometry was therefore not found.
- When no chunk header follows the declared size, the length is taken from the counts: 56 + 24 per vertex + 8 per triangle + 76 per material. Both geometries of that file then end exactly on the next chunk. The PC output gets the real size.
- Test: `breakable_plugin_that_declares_only_its_header` in rust/crates/gtacore/tests/model.rs.

## 52. Textures can come from a parent dictionary or vehicle.txd (PC)
- IDE `txdp` sections give a TXD a parent ("child, parent"), and cars also use models/generic/vehicle.txd. Textures the model's own TXD lacks are now looked up there, parents first.
- There is no generic.txd fallback: the install has no such file and default.dat has its TEXDICTION line commented out.
- Test: `textures_come_from_parents_and_vehicle_txd` in rust/crates/gtacore/tests/txdlookup.rs.

## 53. An explained clump overrun is reported nowhere (mrwhoop.dff, PS3)
- `img validate` already treated it as information, but `rw check`, the properties panel and the replace/add check still called it a problem. All of them now accept it.

## 54. Vehicle paint comes from carcols.dat (mrwhoop.dff)
- Paintable materials carry marker colours: 60,255,0 first, 255,0,175 second, 0,255,255 third, 255,0,255 fourth. Light materials use 255,175,0 / 0,255,200 / 185,255,0 / 255,60,0.
- data/carcols.dat has the colour table (`col`) and per-model combinations (`car`, pairs; `car4`, fours). The GUI preview applies the first one by default; "None" shows the markers. Files are never changed.
- Tests: rust/crates/gtacore/tests/carcols.rs.

## 55. The txd database is searched right after the model's own (mrwhoop.dff, PS3)
- vehiclegeneric256 and other car textures are in both texdb/cutscene and texdb/txd, and cutscene won only by sorting first. The txd database holds the shared vehicle textures (also vehiclescratch64, which cutscene lacks), so it now comes before the others. This is inferred from the contents, not checked against the game.
- Test: `texture_databases_are_searched_own_then_txd_then_by_name` in rust/crates/gtacore/tests/txdlookup.rs.

## 56. Some PC dictionaries are Direct3D 8 (wheels.txd, misc.txd, outro.txd)
- The native texture header has platform 8. The layout is that of platform 9, except that the format field holds "has alpha" and the last header byte is the DXT number (0 = not compressed, format from raster flags & 0x0F00).
- wheels.txd and misc.txd are DXT1; outro.txd is a palette image, read by the existing palette code.
- Test: `direct3d_8_textures_are_read` in rust/crates/gtacore/tests/txdlookup.rs.

## 57. The preview can show night vertex colours; mobile attribute 6 repeats them
- Night colours are plugin 0x253F2F9 in the geometry extension: u32 (zero = none), then RGBA per vertex. The preview has a "Night colours" checkbox when a model has them; files are not changed.
- In 374 sampled Android models (gta3.img, gta_int.img, cn2_ringking.dff among those requested) the extra colour attribute (id 6) of the vertex buffer equalled that chunk byte for byte in all 320 geometries that had it, so the converter keeps copying the chunk.
- Test: `night_colours_can_be_shown_instead_of_day_colours` in rust/crates/gtacore/tests/model.rs.

## 58. No note for the explained size overrun
- Entries 28, 33 and 53 showed a note for mobile clumps whose declared size the geometry flags explain (260 entries in each of the Android and PS3 sets, csbobcat92.dff among them). The owner asked to drop it: `img validate`, `rw check` and the GUI now say nothing about such a file. An unexplained overrun is still a warning.
- Test: `a_healthy_mobile_archive_says_nothing_about_sizes` in rust/crates/gtacore/tests/model.rs.

## 59. PS3 models\MINFO.BIN matches DFF entries by position; it blocks added IMG entries
- Superseded in part by 64: gtatool now makes the file again, so it no longer has to be removed.
- `PS3_GAME/USRDIR/models/MINFO.BIN` (41100 bytes, 20550 little-endian u16) holds one model id per DFF entry, in the order the game
  reads the archive directories (0xFFFF = no model info). Read from EBOOT.ELF: directory loader 0x3eacfc, cache load 0x2a48c4,
  sequential read 0x2a4c5c. The name is only used to check the id, so one added DFF makes every later one look unknown, and those
  go into a 550-slot list ("Too many objects without modelinfo structures").
- Without the file the game looks models up by name. Confirmed on RPCS3: with MINFO.BIN renamed, an added entry in gta3.img no
  longer crashes the game (before, any added file did).
- (At the time) rename or remove it after changing which DFF entries the archives hold; no tool code handled the file yet.
- Not explained: removing entries did not crash even with the file present.

## 60. PC to mobile takes triangle materials from the bin mesh when the struct disagrees
- miku.dff (a PC skin mod): all 3941 triangles of the geometry struct have material 0, while the bin mesh (0x50E, u32 indices)
  splits them into materials 0..3. The converter read only the struct, so the mobile file drew everything with the first texture.
- The game draws from the bin mesh. When its set of materials differs from the struct's, its triangles are used.
- Fixed in the Rust tool only (owner works in rust/); the C++ DffConvert still has the old behaviour.
- Test: `pc_to_mobile_takes_materials_from_the_bin_mesh`.

## 61. PS3 `.obb.idx` / `.zip.idx`
- PS3Data.obb, PS3DataMain.obb, PS3DataText.zip and PS3DataText2.zip (disc) are zips with every entry stored. Beside each,
  `NAME.idx`: u32 count, then per file u32 data offset, u32 size, u16 name length, name; little-endian, no folder entries
  (PS3DataMain.obb has one, `audio/CONFIG/`, left out), sorted by name ignoring case.
- EBOOT.ELF 0x194acc: with an `.idx` it loads it as it is (no sort, no size or count check; the file search compares ignoring
  case). Without one it walks the zip's local headers itself, skips folders and sorts. No size of an `.obb`, `.zip` or `.idx`
  was found as a constant in the executable (scripts/tools/obbrefs.py in the Ghidra folder).
- Archives are searched in the order DataText, DataText2, Data, DataMain (0x33cee8, 0x196f90).
- 182 files are stored in two or three of the archives (all copies identical on the disc), so a change must go into every
  copy. `gtatool game pack` does that, makes `models/MINFO.BIN` anew (entry 64) and writes the `.idx` of each rewritten
  archive. Tests: `crates/gtatool/tests/game.rs`.
- Rust only (`gtatool obb idx|check`, `gtatool game`).

## 62. Renaming the textures a DFF asks for
- The name is the first string (0x02) of a material's Texture chunk (0x06). A new name changes that string chunk's length and
  the declared size of every chunk around it by the same amount, never recomputing them (mobile sizes are not exact).
- The result is loaded again and refused if names, triangle or vertex counts differ from what is expected. MatFX and specular
  map names are left alone. miku.dff on PS3 finds its textures by these names in the texture database.
- Test: `renaming_a_texture_changes_only_the_name`.

## 63. (Removed in 87) GUI game folder session (owner's request)
- Choosing the folder unpacks everything into `<USRDIR>.gtatool-work`; closing the program packs saved changes into
  `<USRDIR>.gtatool-new`, moves the rewritten archives and `.idx` into the folder (first replaced copy kept as `.orig`) and
  removes both. No saved change: nothing is written. A work folder left by a crash is reused. Test: `zipidx::tests::index_lists_files_sorted_ignoring_case`.

## 64. Making MINFO.BIN again
- Contents: for each DFF entry of `texdb/gta3.img`, `texdb/gta_int.img`, `texdb/cutscene.img`, in that order and in directory
  order, the id that the IDE files named in `default.dat`/`gta.dat` give the name (sections objs, tobj, anim, peds, cars, weap,
  hier), or 0xFFFF; zeros up to 20550. `player.img` is not counted. Built this way from the stock PS3 folder it is identical to
  the shipped file.
- The game (0x3eacfc, 0x2a3a70) takes the next id for each DFF and checks only that the model at that id has this name. If not,
  the file counts as no model, with no search by name; so one added or removed entry spoils everything after it.
- `game pack` and the GUI make it from what is packed; if an IDE list or image is missing it is left out as before.
  A loose folder needs `game minfo` again after DFF entries or IDE model lines change.
- Not covered: further IMG lines in gta.dat that hold DFF files. Not yet checked in the game: loading with a remade file.
- Test: `minfo_follows_the_images`.

## 65. Only the Rust code is kept

- 2026-12-05, on the owner's order: the C++ tree (apps, core, vendor, tests, CMake files, CI workflow) was removed and the
  contents of rust/ moved to the top folder. Earlier entries keep their C++ paths.
- Copy of the folder as it was (without build outputs): ..\gtatools-src-backup.zip. The reports folder moved to
  ..\gtatools-reports.

## 87. No game folder window, no separate beta builds (owner's request; written after 65, was numbered 66 by mistake)

- The GUI window of entry 63 was removed (with its skin.txt writer); the owner did not find it useful. The command line
  keeps `game` and `obb`. Renaming the textures a model asks for stays in the GUI.
- `beta/` was deleted; the programs are built from the one source into `target/release`.

## 66. PS2 TXD and native DFF (read only)
- TXD platform "PS2\0": all 3991 TXDs of the PS2 gta3, gta_int, player and cutscene images open. Level 0 and the palette sit
  behind 80 byte GIF packets; swizzled when the packet's TRXREG is half the size; 8 bit palettes swap index bits 3 and 4;
  alpha 128 = opaque. weemap.txd shows the layout.
- DFF platform 4: per material split a DMA chain of VIF unpacks. ITOP is the real vertex count (blocks are padded).
  Strips restart per batch; position w bit 15 = no triangle. Positions / 128 when prelit, else / 1024; UV / 4096.
  Skin: low 10 bits of each weight = (bone + 1) * 4. bridge_1.dff converts to its declared 187 vertices, 112 triangles.
- 15185 of 15188 PS2 DFFs convert; int_boxing07.dff style files with 3 UV sets are refused.
- Reference read for the rules: DragonFF (GPL) and librw (MIT); the code here is written from the format rules.
- Not checked: skin weights, normals and night colours against the PC files; no converted file was tried in a game.

## 67. import-txd matches rows by texture name too
- gta3.txt names rows by texture alone; matching only txd_texture added 25785 rows in a dry run with the PS2 gta3.img.
- txd_texture is tried first, then the texture name. A row wanted by differing images is skipped. When most matches are by
  plain name, unknown textures are not added. `texdb compare` writes a CSV of the same relations.

## 68. Small PS2 textures are padded before swizzling
- hud.txd radar_gangG (16x16, 4 bit) uploads 16x8: its storage is 32x16. The storage size is twice TRXREG; decode there and
  crop. Before this they were read as linear and looked like noise.
- ld_chat.txd dpad_lr has a 1555 palette (raster format 0x24104), now read.

## 69. COL, IFP and binary IPL replacing an IMG entry are checked against it (gtacore::adapt)
- COL, IFP and binary IPL replacing an IMG entry are checked against it (gtacore::adapt): PS2 style collision is merged (entry order and model ids; a model is taken from the file only when bounds or counts differ), missing animations are kept from the entry, an IPL with a different object count is reported as a problem. Not tested in-game.

## 70. (Made optional in 89) Saving gta3.img, gta_int.img or cutscene.img inside a game's texdb folder (GUI, and CLI 
- Saving gta3.img, gta_int.img or cutscene.img inside a game's texdb folder (GUI, and CLI img replace/add/remove) makes models/MINFO.BIN anew; the first previous one is kept as MINFO.BIN.bak. Elsewhere, or without an existing MINFO.BIN, nothing happens.

## 71. gtacore::ps3import (CLI game import, GUI Tools menu)
- gtacore::ps3import (CLI game import, GUI Tools menu): DFF/COL/IFP/DAT replace same-named IMG entries, IPL and new files are skipped, TXD textures go to the texdb rows (same size only), textures the imported models need and no database has are added from the sources. Plan first, .bak on apply. Not tested in-game.

## 72. Replaced and added textures on PS3/360 databases are written with a mip chain down to 1x1 
- Replaced and added textures on PS3/360 databases are written with a mip chain down to 1x1 (as the originals are), and rows no longer get mipmode=0 there. Before, a row edited back to mipmode=1 described a chain that was not in the record. Other platforms unchanged. Not tested in-game.

## 73. Replacing a texture adds alphamode=2 to a row that has none only when the new image has 
- Replacing a texture adds alphamode=2 to a row that has none only when the new image has transparency; before, every replaced opaque row became an alpha row.

## 74. The PS3 import can take textures whose size differs from the row's (CLI `--allow-resize`, 
- The PS3 import can take textures whose size differs from the row's (CLI `--allow-resize`, GUI "textures of any size"); the row gets the source's size. Off by default. Not tested in-game.

## 75. PC/PS2 to mobile
- PC/PS2 to mobile: a model with night colours (plugin 0x253F2F9) gets them as vertex attribute 6 too, and the sizes of the native chunk and its parents are declared without it (24 + 4 x vertices short), as in the PS3 originals. Without it converted models were wrongly lit. The owner confirmed in RPCS3 (PC gta3.img import, 2026-12-05) that night lighting looks right.

## 76. `gtacore::identify` holds the origin of files and judges whole archives by their DFFs and 
- `gtacore::identify` holds the origin of files and judges whole archives by their DFFs and TXDs (`gtatool img info`, Origin in the Archive section). docs/FORMATS.md records the observations.

## 77. ANP3 animations are skipped by their declared frame data size (agrees with all 148 ANP3 
- ANP3 animations are skipped by their declared frame data size (agrees with all 148 ANP3 files of the PC gta3.img); the per-object walk knew only frame types 3 and 4 and gave up on levelxre.ifp.

## 78. IMG list
- IMG list: an origin filter; IFP entries list their animations and binary IPL entries their placed objects, with a text filter.

## 79. A .txd file opened on its own can be edited (PC, Direct3D 8/9 only)
- A .txd file opened on its own can be edited (PC, Direct3D 8/9 only): replace, add, rename, remove (gtacore::texture::txd_edit). Untouched textures keep their bytes. New and replaced pixels are DXT1/DXT5, or 32-bit if the old texture was uncompressed; palette textures become DXT. Sizes must be powers of two. Checked on 367 PC dictionaries (identical when unchanged; 364 with a first texture replaced and read back). Not yet checked in the game.

## 80. PS2 dictionaries can be edited too
- PS2 dictionaries can be edited too: replace, rename, remove (no add). Replace writes over the old pixels and palette, so size, depth, swizzling, upload packets and mip count stay; palette textures are quantised (median cut) when the image has more colours than fit. Checked on the 2772 PS2 dictionaries: identical when unchanged, and 25965 textures replaced with their own image read back with the same first level. Mip levels and the result in a PS2 game or emulator were not checked.

## 81. Importing PS2 vehicles into the PS3 game crashed it (the 57 vehicles of the PS2 gta3.img, 
- Importing PS2 vehicles into the PS3 game crashed it (the 57 vehicles of the PS2 gta3.img, found by halving the import and testing each part in RPCS3). A PS2 vehicle carries its collision in plugin 0x253F2FA as a headerless COL1 body; PC and mobile hold a COL3 block there, so the game read floats as pointers. model::colconv rewrites the plugin as COL3 when the PS2 model is converted (spheres, boxes, faces and 16-bit vertices; no shadow mesh; surface bytes reordered as in the PC models of the same cars, lighting byte 0). Checked against the PC models: counts, bounds and sphere shapes equal. The game itself has not run it yet.

## 82. Importing the PS2 gta3.img, gta_int.img and cutscene.img into the PS3 game opens the 
- Importing the PS2 gta3.img, gta_int.img and cutscene.img into the PS3 game opens the game, but playing shows wrong results (2026-12-06): a car (stretch) has plain paint with gold edges, models fail to load or look broken, some objects are invisible. Not yet bisected. Known: the converted stretch has the same parts and bounds as the PS3 original (so the geometry is not missing); differences are in flags/material/lighting. Suspects: vehicle and object materials, normals (PS2 stores none or int8), textures skipped for size, IPL not imported. Method when resumed: restore the originals (Desktop\texdb backup; the state with the imports is kept in Desktop\texdb com-ps2-import), import only gta3, look at the same spot, then split by category.

## 83. Binary IPL (map placement) files of a PS2 source are now imported into the PS3 game 
- Binary IPL (map placement) files of a PS2 source are now imported into the PS3 game (gtacore::iplconv, used by ps3import). Model ids differ between the games (4005 ids name another model in the PS2 and PS3 IDE files), so each placement gets the id its model name has in the PS3 data\*.ide; placements of models the PS3 lacks are dropped, LOD indexes follow the kept placements and the parked-car offset is moved. The source's IDE files are read from the DATA folder above the .img. Without them, or if the file is not a plain binary IPL, the entry is kept. Dry run against the PS2 gta3.img: 157 IPLs replaced, 57 not in the game, 4 files lose 1 to 3 placements. The PS2 map has fewer placements than the PS3 one (173 against 271 in countn2_stream0), so the world will look like the PS2 one. Text IPL files in data\maps are not handled. Not yet run in the game.

## 84. Texture name clashes made the import damage the PS3 textures (2026-12-06)
- Texture name clashes made the import damage the PS3 textures (2026-12-06). The PS2 holds other pictures under names the PS3 uses for its own: "yellow" (plain yellow in the PS3, a helipad "H" in the PS2), "cedar2" (green tree against a yellow bush), "vehiclewhite128" (white against a shattered-glass picture), CROGRL1 and others. The import replaced the PS3 row with whatever PS2 TXD had that name; the written pixels equal the PS2 decode (checked), so the fault was the choice, not the writing. Now a replacement is skipped ("other picture" in the report) when the 16x16 box-averaged mean difference to the game's texture is above 12 of 255; the same picture re-encoded stays under 10. Dry run of the three PS2 archives against a copy of the original game: 133 textures kept, among them the ones above. 2026-12-06 also: the converted stretch has the same parts, materials, colours and normals as the PC model (compared part by part), so the model is not what makes the car look wrong. IPL import is off by default (CLI --with-ipl): the PS3 map is the PC one and the PS2 map has fewer placements.

## 85. Code split into modules (owner's request, 2026-12-06)

- No behaviour change. Split: `texture/db`, `model/convert`, `model/mesh` (gtacore) and `app/commands`, `app/util` (GUI)
  into folders; `adapt`, `iplconv`, `ps3import` became `import::{adapt, ipl, ps3}`. Public paths of the split modules
  are unchanged (re-exported).
- Built programs moved from the root to `dist/`; the duplicate "GtaToolGui - Copy.exe" was deleted. The temporary test
  `zz_ps2_survey.rs` (read a folder on another computer, always failed here) was removed.
- Copy of the folder before this: `..\gtatool-v2-final-backup.zip`.

## 88. IMG names are read raw, as the directory lists them (owner's request, 2026-12-06; supersedes the name fix in 21)

- The owner wants the crude names. Row i of the directory names data run i, also when the layout is recovered by
  scanning. The one-row shift detection of 21 (PC player.img: names moved to the data whose size they match) was
  removed, so it no longer warns "shifted by one row" and no longer renames anything.
- Consequence: in a recovered PC player.img, names sit on the data the directory row points to by order, as other tools
  show them; a rebuild writes those names. Extra data runs past the last row are still kept as `unnamed_N.dff/txd`,
  since they have no row. The "listed as dff but data is txd" warning stays, as a hint.
- Name bytes were already raw: up to the first NUL, case kept, leftover bytes after the NUL kept on rebuild (5).
- Test: `names_shifted_by_one_row_are_kept_as_the_directory_lists_them`.

## 89. GUI clean-up for modders; MINFO.BIN only on request; retextures go through the PS3 import (owner's request, 2026-12-06)

- MINFO.BIN (supersedes the automatic part of 70): saving gta3/gta_int/cutscene.img inside a game's texdb folder no
  longer rewrites models/MINFO.BIN by itself. GUI: Settings > "Update models/MINFO.BIN when saving a game IMG", off by
  default. CLI: `--minfo` on `img replace/add/remove` and `game import`. `game minfo` and `game pack` are unchanged.
- PS3 import, "other picture" (narrows 84): only textures from a PS2 dictionary are compared with the game's picture. A
  PC or edited TXD with another picture under a game name is a retexture and replaces the row. The comparison grid now
  follows the texture size below 16 pixels (a 2x1 texture filled 2 of 256 cells, so every small picture looked the
  same). Test: `ps3_import_takes_a_retexture_but_keeps_the_game_picture_against_a_ps2_name_clash`.
- Menus: the four "Batch DFFs ..." items, the "Native skinned models" toggle and File > "New IMG from DFF files
  (mobile/PC)" became one Tools > "Convert DFFs (batch)" window (files: the open IMG's DFFs or picked files; target;
  folder or new IMG; skinned as native). Writing into a folder asks before replacing files there, and a report names
  every file that failed or has warnings (before: a count only, files replaced silently).
- "Import into a PS3 game, textures of any size" became a tick box in the import's preview, shown when textures were
  skipped for their size. Entry > "Export PNG from TXDs" was removed: Extract asks "the files or only PNG images". The
  Convert buttons under the list of a lone DFF were removed (they are in the properties panel and the Tools menu), and
  so was the greyed Replace button shown with nothing open. Save / Save As are greyed out when the open file cannot be
  saved (they did nothing). Ctrl+E is shown only on the item it runs.
- Settings menu: themes Dark (as before), Dark grey (lighter, neutral greys, no coloured highlights) and Light; the
  language moved here. Kept in gtatool-gui-settings.txt beside the program. Status colours (OK / warning / problem)
  are darker on the light theme to stay readable.
  The 3D view's background follows the theme too (`RenderOptions::background`; the GPU view clears to the middle of the
  software view's gradient).
- The texture name editor of a DFF and its button are translated (they were English only) and carry a one-line hint.
- CLI: the help without arguments lists every command (it left out game import/minfo, dat, obb, txd export, dff
  rename); `detect` also names COL, IFP, IPL and DAT files.

## 90. A TXD in the IMG list shows the models that use it (owner's request, 2026-12-06)

- Selecting a TXD entry lists "Used by": the models the IDE files give it, its txdp parent and its child dictionaries.
  Names in the open IMG are clickable, others are greyed ("not in this IMG").
- It costs nothing per click: `IdeMap` keeps the reverse index (TXD -> models, built while the IDE files are read; the
  first model listing wins, as for `txd_for`), and the IDE files are read once per game and shared with the 3D view.
  The DFFs are not opened (that would parse every model of the IMG on each click).
- Without IDE files (an IMG outside a game folder, nothing added under Textures > Add IDE files) only the DFF of the same
  name is offered, with a warning saying so.
- Test: `a_txd_lists_the_models_that_use_it_and_its_child_dictionaries`.

## 91. OBB/ZIP, MINFO.BIN and the mecgrl2 flip removed from the program (owner's request, 2026-12-06)

- The program no longer reads .obb/.zip archives (`game list/extract/pack`, `obb`, `--add`, gamedir.rs, zipidx.rs gone) and
  no longer writes models/MINFO.BIN (`game minfo`, `--minfo`, the GUI setting, archive/minfo.rs gone). Supersedes the
  parts of 43, 61, 64 and 89 that describe them. `game import` works on an unpacked USRDIR only.
- The .idx writer (format in 61) and the MINFO.BIN builder were kept as separate crates outside the repository
  (in a private folder: `obb-idx` and `minfo`), each with a test.
- mecgrl2 is no longer drawn flipped (43): the game draws it upside down, but the texture is unused, so the bug stays.

## 92. Extract window: DFF form and TXD form chosen together (owner's request, 2026-12-06)

- Extract / Extract all opens one window when the entries hold DFFs or TXDs: DFFs as stored, PC or mobile/PS3 (a DFF already
  in that form is copied unchanged, `prepare_for_target`), TXDs as files or PNG images, into one folder. The chosen buttons
  stay highlighted; OK runs it. Replaces the old two-button question (the PNG-only path shares `write_txd_pngs`).
- PS2 as an output: see 93.

## 93. PC/mobile DFF written as PS2 native (owner's request, 2026-12-06; format in docs/PS2-DFF-WRITER-NOTES.md)

- `model::ps2_write::pc_to_ps2` (the reverse of `ps2_to_pc`; `Target::Ps2`, `--target ps2`, Extract window button). Mobile native goes
  through PC first; a DFF already PS2 native is copied unchanged. Written from the layout of five of the owner's PS2 models
  (d_sign, d_sign01, bridge_1, infernus, swat): one split per material, DMA chain per batch, streams grouped after the tag area,
  struct size declared 436 bytes per split above the real one, plugin order bin mesh, native, skin, 0x134, night colours, rest.
- Triangles are unit strips (3 vertices, the first two flagged "do not draw", odd ones pre-swapped), batches of at most 72 (3 slots),
  51 (4 slots) or 45 (skinned) vertices, below the 78/54/46 seen in the game's files. Valid but about twice the size; a real stripper is a TODO.
- Positions /1024 (/128 prelit) as 16 bit, float when out of range; UVs /4096 (float for one set out of range); normals /128; skin bone slot
  in the low 10 bits of each weight. Refused with a clear message: untextured, no colours and no normals, prelit skinned, skinned without
  normals, two UV sets out of range.
- A vehicle's collision goes back to the headerless COL1 body (`colconv::col3_to_col1_body`; the lighting byte is written as 0).
- Tests: generated model -> PS2 -> reads back (model.rs), COL3 -> COL1 -> same body, and `tests/ps2_write.rs`, which does PS2 -> PC -> PS2 -> PC
  on a folder named by GTATOOL_PS2_SAMPLES and compares every triangle (all five samples pass). NOT yet tested in PCSX2.

## 94. PS2 writer, second pass: float pipeline, material pipeline ids, survey of every IMG (owner's request, 2026-12-06)

- The game's own PS2 files use two vertex pipelines. 16 bit (split header word 1 = 0): positions /1024 (/128 prelit), UVs /4096,
  tag area then data blocks. Float (word 1 = 1, no 0x134 chunk, no plugin 0x1F in the materials): positions, UVs as floats, colours,
  normals, all inline in one RET tag, triangles joined by repeated vertices because positions carry no "do not draw" bit; skinned
  models in the float form keep their weights in REF tags (5 slots, imm 0x8004) beside the inline tag. Found with the owner's
  GTA_INT / CUTSCENE / GTA3 IMGs (survey script in the session notes; `examples/ps2_survey.rs` repeats the roundtrip).
- The writer picks float when a value is out of the 16 bit range, when two corners of a triangle would land on one grid point (small
  models lost triangles), when the grid step is more than 0.4% of the model's size (a 0.18 unit marker came back visibly smaller with
  the 1/128 step of prelit geometry), and for skinned models with vertex colours or without normals. Against the game's own choice on
  18888 PS2 geometries it agrees on 16929; it uses float where the game used 16 bit 1052 times (bigger file, nothing lost) and 16 bit
  where the game used float 907 times (the game's reason is not in the data; size alone does not decide it: extents under 2 units are
  64% float, above 8 units 1%).
- Reader fix found on the way: `ps2_to_pc` read the float form's two UV sets (command 0x6C, address 0x8001) as skin weights unless the
  geometry has a skin; it now reads them as UVs.
- Materials of a 16 bit geometry carry plugin 0x1F = (0x131, 0x53F200xx), the vertex program id: 0x81 prelit, 0x83 prelit with night
  colours, 0x8F that with an environment map and normals, 0x85 lit, 0x87 / 0x8B lit with an environment map (0x8B when it has strength
  and there are two UV sets or the material has alpha), 0x89 skinned. The writer sets it (first in the extension) and drops it in
  float geometry. Against the game's files: 73064 materials the same, 591 different (436 are 0x87 vs 0x8B).
- Prelit geometry stores no normals; non-prelit with normals stores no colours; geometry with neither stores colours; untextured
  geometry still has a UV stream (zeros). A geometry whose triangles are all degenerate gets one degenerate triangle so its vertices survive.
- Survey (`cargo run --release -p gtacore --example ps2_survey -- IMG...`; every DFF written as PS2 and read back with the same drawn
  triangles, parts and face orientation, the orientation being the area weighted sum of the triangle normals; a first version only
  counted triangles and missed a winding bug at batch starts): PS2 GTA3 12816 of 12816 (GTA3_1 is the same data), gta_int 1886 of 1889,
  cutscene 315 of 316, player 154 of 154; PS3 (gta3, gta_int, player, cutscene) 15336 of 15336 into PS2; PC (Steam gta3, gta_int,
  player, cutscene) 15322 of 15325. Not ok: 3 models with 3 UV sets (int_boxing07, range_main, int_rest_main; the PS2 reader does not
  read three sets either) and csremington92, whose parts count differs only by an empty geometry.
- Not tested in the PS2 game or an emulator.

## 95. Second UV set kept in the bone weight attribute on request (owner's request, 2026-12-11)

The mobile vertex format has seven attribute types (position, UV, normal, colour, bone weight, bone index, night
colour) and one UV set; `_rpGeometryNativeRead` cuts `numTexCoordSets` to 1. The PS2 cars' env2 ("x" map) parts have
two UV sets (PS2 `sadler.dff` geometry 2: flags 0x010200f3), and the PS2 car FX pass reads the second one. Option
`PrepareOptions::uv2_in_weights` (`--uv2-in-weights`, also on `game import`): an unskinned geometry with two sets
keeps the second as attribute 4 (bone weight), float pair; on the PS3 that attribute is the RSX input ATTR1
(BLENDWEIGHT), which the sa_patches car env2 shaders read. Stock shaders do not read it. Default off; the warning
"only the first of 2 UV sets is kept" stays when it is off. Test: model.rs
pc_to_mobile_keeps_the_second_uv_set_in_the_weight_attribute_on_request.

## 96. Gaps between IMG entries keep the directory layout (2026-12-11)

`gta3.img` written by the old prelit tool (`work\prelit`, also in the sa_patches mods) has one gap of 125 sectors
before `bobcat.dff` (entry 9346); every entry is inside the file and none overlap, and the game reads it. The parser
required each entry to start exactly where the previous one ended, fell back to the chunk scan and stopped with
"scan found 3 entries but the directory lists 13557". Now an entry may start after the previous end (a gap); an
entry that starts before it (overlap) still makes the directory invalid. Non-zero gap sectors are counted as
unlisted data (warning; a rebuild drops them). Tests: img.rs gap_between_entries_keeps_the_directory_layout,
overlapping_entries_are_not_a_valid_directory.

## 97. Final test pass over every platform's files, and what it found (2026-12-14)

Every texture dictionary (PC, PS2), every record of every texture database (PS3 and Android: ps3, dxt, etc, pvr, 360),
every DFF of every IMG (PC, PS2, PS3, Android) converted to PC, mobile and PS2 and back, and every command.

- A texture stored as RGBA4444 in a PS3 database had its 16 bit words written little-endian, so it came out with the
  channels mixed (mean error about 85 of 255 on every database). The words are big-endian there, in the .dat and in the
  .tmb. Test: texdb.rs ps3_rgba4444_is_written_as_big_endian_words.
- The .txt was saved with CR LF; the game's own files use LF. The file's line ends are kept, so an unchanged database
  now saves byte-identical. Test: texdb.rs the_text_file_keeps_its_line_ends.
- Encoding 0x190A (GL_LUMINANCE_ALPHA, one byte each) was not decoded: telewireslong and telewireslong2 of the
  Android gta3 (etc, pvr). It matches their DXT copies.
- PS2 textures with a 16 bit (1555) palette could not be written (LD_CHAT.TXD), nor one whose mip chain ends with an
  empty packet (LD_OTB.TXD, 2 x 2). Test: ps2.rs replaces_a_ps2_texture_with_a_16_bit_palette.
- Left as limits: shirt.dff of the PS2 player.img is refused as a natively skinned mobile model ("an extension chunk
  runs past its parent"); 3 UV set models; ANPK animations are not listed.
- ETC1 and PVRTC copies of some textures differ from the DXT ones in the files themselves (finishFlag is a flat grey
  block in the ETC data), not in decoding.
- The licence notices of MobileTexDBEditor (rod1onov98, MIT), from which the project started, and of the PowerVR
  reference decoder are in the files that descend from them.

## 98. The program is called GTASAtool (owner's request, 2026-12-14)

First public release, version 1.0.0. The programs are GTASAtool.exe and GTASAtoolGui.exe; folders and crates keep the names
gtacore, gtatool and gtatool-gui. Older entries say GtaTools / gtatool.

## 99. MINFO.BIN back, for the mods folder (owner's request, 2026-12-15)

- Reverses the MINFO part of 91. `GTASAtool game minfo USRDIR [--dry-run]` (`gtacore::data::minfo`) builds
  models/MINFO.BIN (format in 64) from the files the game loads with the mods patch: `USRDIR/mods/<name>` first, then
  the game's .obb/.zip archives in USRDIR. Archives are read only, and only stored entries (every entry of the PS3
  archives is stored); there is still no obb writer. Without archives the loose USRDIR is read.
- Result goes to `mods/models/MINFO.BIN` (an older one kept as .bak). When the game's own MINFO.BIN already fits and
  mods has none, nothing is written (one file fewer for the game to load).
- Checked 2026-12-15: from the BLUS31584 archives alone the build equals the game's MINFO.BIN byte for byte; the
  ps3testesrpcs3 mods folder (gta3.img, gta_int.img, IDEs) needs none.
- A mods file whose name case differs from the archive's is reported (the game does not load it, see the
  mods-original-case rule); exit code 1.


## 100. `game minfo --always` (owner's request, 2026-12-15)
- The owner wants mods/models/MINFO.BIN present after every SA_Patcher build, also when the game's own list fits
  (the MINFO patch is "required" and should leave its file). `--always` writes it then (bytes = the built list, equal
  to the game's own in that case). Default behaviour unchanged. Test: tests/minfo.rs (dry run writes nothing).

## 101. texdb compare counts alpha
- `difference` compared R, G and B only. Gang-tag masks hold their shape in alpha: `ganggraf01_LA_m` is black with the
  tag in alpha on the PS3, black with alpha 0 everywhere on the PC (all 2048 DXT1 blocks are transparent black: checked
  in the raw data), and colour with alpha 0 on the PS2 (same raster format as ganggraf03_la, which decodes with alpha up
  to 211). PC and PS3 came out "similar" (both black) and PS2 "different" (54.5, colour nobody sees).
- Now the larger of two means: colour, each colour weighted by its own alpha (a colour under alpha 0 never shows), and
  alpha. For opaque pictures this is the old RGB mean. (A plain mean over four channels divided an alpha-only change
  by 4: the tag mask, 48 apart in alpha, fell under the limit.) Used only by `texdb compare` (limit 20); import is not affected.
  Test: cmd_texdb::tests::alpha_counts_and_hidden_colour_does_not.

## 102. `dff rename` with one pair
- The command needed two OLD=NEW pairs: the argument guard was `n >= 5` where `n` counts the subcommand, the two paths
  and the pairs (`txd export` uses the same counting). Now `n >= 4`. Found by texclash.py (2026-12-15).

## 103. `game import --whole-map`: the PS2 map with the PS3's model numbers (2026-12-16)
- The owner wants every PS2 map file in the PS3 game, then a patch that picks the best of each. The import took only
  DFF, COL, IFP, DAT and binary IPL entries that the game already had; text IDE and IPL files, the PS2's extra entries
  (87: line01..09, budha_whel*, binary IPLs such as countn2_stream9) and loose path data were skipped.
- 4242 ids name another model in the PS2 and the PS3 IDE files (the country maps were renumbered after the PS2), and
  main.scm asks for models by id. So the PS2 IDE files go in with the PS3's id for each name (`import::mapfiles`); a
  model only the PS2 has gets a free id above every id in use (18631+); the PS3-only definitions of a replaced IDE are
  kept, appended in sections of their kind; 2dfx lines take the id of their model's name. Text IPL inst lines and
  binary IPLs take the same numbering, so no placement is dropped.
- Loose files go to the game's file of the same path below DATA (case ignored). Folders are read with subfolders.
- PS2 pictures replace the game's even when they differ (the "other picture" rule of DECISIONS 84 is off). Names
  whose PS2 TXDs disagree still keep the game's picture ("conflict").
- int_boxing07, range_main, int_rest_main (PS2 gta_int) set 3 UV sets in the geometry flags, but their VIF data
  only unpacks two (no unpack for a third exists in the reader): read as two.
- Result on the original PS3 files: 13262 + 1939 archive entries replaced, 87 added, 63 data files, 0 failed, 0
  placements dropped; img and texdb validate clean. Test: mapfiles::tests::keeps_target_ids_adds_new_ones_and_keeps_target_only_models.

## 104. The PS3 holds 14000 map models; whole-map keeps a game-only model only if the script may use it (2026-12-16)
- The first `--whole-map` import crashed RPCS3 while loading the IDE files (access violation reading 0x1c in
  CFileLoader::LoadObject at 0x3e8920): the IDE files defined 14005 plain map models (objs without flag 0x1000). The
  EBOOT's CAtomicModelInfo store runs from 0x92cdac to the next store at 0x9ec430 = 14000 entries of 56 bytes (the
  Android source has NUM_ATOMIC_MODEL_INFOS 14000). The original game defines 13983.
- Of the 170 models only the PS3 IDE files define, none is placed by any IPL, named in the EBOOT, or named in the
  script; 12 have ids that appear as int16/int32 constants in mainPS3.scm or scriptps3.img. Those 12 are kept, the
  rest left out ("dropped model"). With no script below USRDIR\data\script all are kept, as before.
- The import now counts the map models of every IDE file the game will have and stops above 14000. PS2 map: 13847.
- Tests: mapfiles::tests::script_ids_and_atomic_count.
- The second build crashed in cacheLoadCol (0x3e4554): models/CINFO.BIN (CColAccel cache) holds collision bounds and
  IPL flags by model id for the original map. A changed map needs the EBOOT patch `mapcache` (SA_Patcher), which makes
  the game read the IDE/IPL/COL files as the PC does; GTASAtool cannot rebuild that cache.

## 105. Map limits (`game limits`), the IDE files gta.dat lists, and one picture per TXD (2026-12-16)
- `game limits USRDIR [--mapcache]` (data::limits) counts the game plus its mods folder against the PS3's tables, all
  equal to the Android source: model ids < 20000 (TXD slots start there), objs 14000 (DECISIONS 104), damage 70,
  tobj 169, weap 51, anim + hier 92, cars 212, peds 278, MINFO slots 20550, COL files 255 (+1 generic), streamed IPL
  256, text IPL 64 (CColAccel sections), TXD 5000. Collision models: without patch `mapcache` the game reads
  CINFO.BIN, so a changed map is wrong whatever the count (printed as a NOTE); with it, 20000. Exit 1 over a limit or
  with two names on one id.
- Collision models counted = COLL/COL2/COL3 blocks of the archives' COL files whose model an IDE defines
  (LoadCollisionFile). The original game has 10155 such blocks; CINFO.BIN recorded 10145: the 10 others are timed
  models (casinoblock*_nt, htl_fan_*_dy...) whose model does not own its collision. COL4 blocks end a file's loading.
- `leveldes\leveldes.ide` sits in the PS3 data folder but neither default.dat nor gta.dat lists it; its
  china_town_gateb has id 16701, which countn2.ide gives lod_rockgp1_05. The whole-map import read every IDE in the
  folder and so numbered by it (two names on 16701 in SFe.ide). Now it reads only the IDE lines of default.dat and
  gta.dat.
- Textures: the mobile database already holds one picture per TXD. When any row NAME has hassibling=1, the game first
  looks for NAME_<current TXD name> (TextureDatabaseRuntime::GetTexture; PS3 0x81f84, "%s_%s" at 0x70485c; the
  current TXD name is set by CTxdStore::SetCurrentTxd). gta3 has 971 such rows and 1152 children, either a picture
  of their own or `affiliate=`. The import used to skip a name when two TXDs gave different pictures ("conflict",
  518 in the PS2 map) or when a PS2 picture differed from the game's ("other picture"). Now the picture most TXDs
  give takes NAME (the game's stays on "other picture"), every other TXD gets its own row NAME_<txd>, and NAME gets
  hassibling=1. PS2 map: 547 such rows. 277 conflicts remain, all one case: the game already has NAME_<txd> as an
  affiliate of another row and the PS2 picture for that TXD differs; an affiliate cannot take a picture of its own
  (the game crashes), so it stays as the game has it. No model is renamed; the patcher's texclash (NAME_cN plus
  `dff rename`) does the same job the hard way.
- Tests: limits::tests::counts_col_blocks, texdb ps3_import_gives_each_txd_its_own_picture_when_the_sources_differ,
  and the "other picture" test now checks the child row.

## 106. `game build USRDIR LIST OUT [--mapcache]`: mods made from a list, never in place (2026-12-16)
- Installing mods one over another left no way to take one out, and each import read the previous one's output.
  `game build` (import::build) copies the game's own gta3/gta_int archives and databases and data files out of the
  .obb archives into OUT\.work, applies the list's mods in order with the normal import (a later mod wins), and
  writes into OUT\mods only the files that then differ from the game's, plus MINFO.BIN and the limit table
  (OUT\build-report.txt, one CSV per mod). Removing a mod = deleting its line and building again.
- List lines: `NAME | OPTIONS | PATH | PATH...`; options whole-map, allow-resize, with-ipl, copy (folder copied into
  mods as it is) or `-`. OUT\mods is replaced only when it holds the `.gtasatool-build` mark.
- The PS2-map list gives the same 74 files as the in-place import (compared byte for byte) plus data\maps\txd.ide,
  which the game does not read.
- Test: build::tests::reads_list_lines.

## 107. Placed models need a collision model: streamed IPL LOD links and PS2-only COL blocks (2026-12-16)
- The fourth PS2-map build crashed on the loading screen: access violation reading 0x0 in CEntity::GetBoundRect
  (0x3349c8), from CEntity::Add (0x332b60) <- CWorld::Add (0x382aa4) <- LoadScene for a text IPL (0x3ea118; the last
  line read was LAn.ipl's cull zone "imp_la"). GetBoundRect reads the model's collision model; objs models get one
  only from a COL block of their name, and a LOD from its child: in LoadScene a LOD with exactly one child shares that
  child's collision (FileLoader LoadScene; CColAccel IPLACTION_SHARE_LOD_COL). LOD models have no COL blocks of their
  own in the PS3 game (lodroads01_lan.dff exists, no block), so a LOD left with no child or several crashes.
- Cause 1, in `import::ipl::remap`: the LOD field of a streamed binary IPL (lan_stream3.ipl) indexes the placements
  of its parent text IPL (LAn.ipl; CIplStore::LoadIpl uses the parent's pEntityArray), not the file's own list. The
  remap treated it as its own index: values past the file's length became -1, the rest pointed at wrong LODs.
  1269 LOD models of the PS2 map lost every child. Now the field is kept as it is (the text IPL is written line for
  line, so the parent indices stay valid). This also broke LODs in any earlier `--with-ipl` import.
- Cause 2, in `import::adapt::col`: merging a PS2 COL file into the game's entry kept only the models the entry had
  ("left out" warning). The PS2 gives some LODs and PS2-only models their own blocks (vegasn_3.col lodasNroad071b;
  lan2_1.col superlodlan2a/b, LODs of several LODs). Those blocks are now appended; the game skips a block whose model
  no IDE defines.
- `game limits` (and so `game build`) now reports placed models that will have no collision model, simulating the
  sharing above per text IPL with its `<name>_stream*` parts (limits::without_collision). Original game: 0. Fourth
  build: 1282 (the crash). Fixed build: 0.
- Tests: ipl::tests::renames_ids_drops_unknown_models_and_keeps_lod_indices_of_the_parent_ipl,
  adapt::tests::merges_collision_keeping_ids_and_missing_models (block only in the file kept),
  limits::tests::a_lod_takes_the_collision_of_its_only_child.

## 108. A TXD's picture goes where the game reads it: NAME_<txd> rows and affiliate parents (2026-12-16)
- The owner wants every PS2 picture in the PS2-map build. The fifth build still kept 277 game pictures: the import
  looked up `<txd>_NAME` (the player naming) and then NAME, so a TXD whose game row is `NAME_<txd>` landed on NAME;
  when NAME_<txd> was an affiliate (2285 affiliate rows in gta3, 541 of them with hassibling=1, e.g.
  "ahoodfence2_lod" "affiliate=ahoodfence2" hassibling=1), the picture was skipped as a conflict.
- Now the row is the one TextureDatabaseRuntime::GetTexture reads for that TXD: NAME_<txd> when the row NAME has
  hassibling=1, else NAME; an affiliate is followed to its root, and the picture is decided at the root with every
  TXD that reaches it. The picture most of them give replaces the root (the affiliates keep pointing at it). A TXD
  with another picture: if the row it read is its own NAME_<txd> affiliate, that row is replaced by a picture row of
  the same name (keeping hassibling); otherwise it gets NAME_<txd> beside the shared row, and hassibling=1 on it.
- PS2 map: 0 conflicts (was 277), 298 affiliates turned into picture rows, 2364 txd-texture rows in all; texdb
  validate OK, game limits OK.
- Test: texdb::ps3_import_puts_a_txd_picture_on_the_row_its_affiliate_points_to.

## 109. `game build` new-map: a PC map mod with models of its own (cs_assault) (2026-12-15)
- A PC map mod (modloader style, here cs_assault: cs_assault.img with 3 DFF + 3 TXD, cs_assault.ide with 5 objs,
  cs_assault.ipl with 2 inst lines, cs_assault.col (COL3), gtadat.txt with IMG/IDE/COLFILE/IPL lines, and a PC .asi
  plugin) goes in with the list option `new-map`.
- Ids: the mod's own ids (19000..19004) are ignored; each model gets the next free id after the game's highest
  (mapfiles::assign), under 20000 where TXD slots start (PS2-map build: 18653..18657). A name the game already defines
  is refused (that is a replacement, not a new map).
- The IDE is written with those ids to data/maps/<mod>/ and gta.dat gets `IDE data\maps\<mod>\x.ide` after its
  last IDE line. The IPL is NOT a new file: the first build had `IPL data\maps\cs_assault\cs_assault.ipl` and crashed
  while loading (RPCS3 log: the game asked for "mods/data/maps/cs_assault/cs_assault.ipl " with a trailing space, then
  "data/maps/...ipl"; the open at 0x33d274 returned null, read at 0x0 in the IPL loader called at 0x3ea190, r30 = the
  gta.dat line). The game passes an IPL line with its line end turned into a space; the archive search ignores that,
  so the game's own IPLs open, but the mods patch opens a file in no archive by the name as asked, space included.
  The IDE line is read without it (cs_assault.ide opened). So the mod's IPL sections are appended to the end of the
  last map IPL that gta.dat names and that has an inst section (data/maps/Audiozon.ipl), keeping its line ends; at
  the end, the LOD indices its streamed files use stay valid. No IMG or COLFILE line: the DFFs and the
  COL go into gta3.img (mobile makes a model's TXD slot from its IDE line, CBaseModelInfo::SetTexDictionary, and the
  PS3 archives hold no .txd entries; textures come from the texture database). The lines are spelled like the files
  in mods/ because a file in no archive is opened by the name gta.dat gives (patch_modsmem); on RPCS3 case does not
  matter, the console's disk is untested for this.
- Textures of the mod's TXDs never replace the game's: a name the game has gets NAME_<txd> beside it (hassibling=1);
  a new name gets a plain row; two mod TXDs with different pictures of one new name (assault_lm_08 in
  assault_door_011.txd and cs_assault.txd): the first read takes NAME, the other NAME_<txd>.
- Not on the PS3: the .asi (PC code: the three doors, opened by proximity, and the clock fixed at 00:00); the doors
  are defined but not placed. Spawn point from the mod's readme: 22.05, -83.86, 804.58, interior 0.
- Tests: build::tests::a_new_map_gets_free_ids_its_own_files_and_gta_dat_lines,
  texdb::ps3_import_of_a_new_txd_keeps_the_game_picture_of_a_shared_name.

## 110. `game cinfo`: models/CINFO.BIN computed from the game's IDE, IPL and COL files (2026-12-16)
- Format (little-endian, made on a PC debug build: padding is 0xCD): i32 n + n x 48-byte CColAccelItem (min, max, centre,
  radius, i32 model, u8 level, u8 has volumes, 2 pad); i32 n + n x i32 section sizes; 256 x 52-byte IplDef (always 256);
  i32 n + n x 24-byte CColDefAccelItem (CRect left/top/right/bottom, i16 first/last model, in-memory-always, interior,
  2 pad); i32 n + n x 20-byte CIplAccelItem. `data::cinfo::Cinfo` parses and writes it; `compare` reports per table.
- `GTASAtool game cinfo USRDIR OUT.BIN [--compare ORIG.BIN] [--no-mods]` runs the game's own STATE_SAVING path
  (CColAccel.cpp, CGame::Initialise): default.dat then gta.dat in order (IDE builds the model table; tobj `_nt`/`_dy`
  twins share the first one's collision, which is why 10 COL blocks are not recorded); at the first IPL line object.dat
  makes its models dynamic (CDummyObject, dummy pool; the file is comma separated), the COL and IPL slots are numbered
  in image order (gta3, gta_int, the IMG lines), and every COL slot is loaded in slot order by LoadCollisionFileFirstTime
  (a block's own model id, else its name; a model that does not own its collision is skipped) = table 1 and the
  collision file bounds (every placement with a collision model of level > 0 adds its bound rect; grown by 120).
  Each text IPL then creates its placements (pools of 13000 buildings and 2802 dummies with CPool::New/Delete),
  SetupRelatedIpls loads its `<name>_stream*` IPLs for their bounds (LoadIplBoundingBox: bound rect union, grown by 200,
  350 when a model draws beyond 150; first/last pool index per type; saved copy = IplDef) in disk order from where the
  last read ended (GetNextFileOnCd), AddBuildingInstancesToWorld applies LOD links (children counts, underwater,
  shared LOD collision, LOD distance 400, big building flag) and addIPLEntity records the streamed placements whose
  action is not 0 = items and sections; the streams are then removed (their pool slots free again). Streamed IPLs no
  text IPL owns (barriers1, truthsfarm...) are loaded at the end (LoadAllRemainingIpls).
- Floats follow the PC build's x87: every statement is evaluated in extended precision and stored as an f32
  (CMatrix::SetRotate, matrix * vector, the heading transform). Plain f32 maths gives 4 IPL bounds and 18 collision file
  bounds one ulp away from the original; with the statement rule all records are equal.
- Result on the original PS3 files (archives only, `--no-mods`): all five tables identical, 565180 bytes, byte for byte
  equal to models/CINFO.BIN. Without --no-mods the mods folder is read as the game reads it.
- `game build` now also writes mods/models/CINFO.BIN from the built files when it differs from the game's own (an
  error computing it is reported, not fatal: patch `mapcache` makes the game ignore the file anyway).
- Not modelled: placements of models with no collision model (the game crashes; a note is printed), a streamed
  IPL loaded a second time with real entities (the cache is written once).
- Tests: tests/cinfo.rs (mini game: records, round trip and comparison, build writes the file).

## 111. PVRTC 4bpp decoder follows the reference arithmetic exactly (2026-12-16)
- The 4bpp decoder (codec.rs `decode_pvrtc4`) used 8-bit endpoint colours and one division: up to 4 levels off the reference
  in colour on ~96% of texels and a different alpha scale. It now works as the 2bpp one and Imagination's PVRTDecompress:
  endpoints at 5 bits (alpha 4), four neighbour blocks with weights summing to 16, then (x>>1)+(x>>6) for colour, x+(x>>4)
  for alpha, then the modulation mix 0/3/5/8 (punch-through table 0/4/4/8, code 2 = alpha 0). Checked bit for bit against
  the independent crate texture2ddecoder 0.1.2 (random blocks, 4bpp 4x4..64x64, non-square; 2bpp RGB 8x4..128x32): 0 texels differ.
  ETC1 and DXT1/DXT5 decoders were compared the same way: ETC1 identical, DXT identical (DXT1 3-colour texel 3 is transparent
  here, opaque black there; DXT5 colour block is always 4-colour here, as in D3D).
- 2bpp (0x8C01) stays RGB: alpha is ignored, as the format name says. 3-bit alpha is used as 2*a of 15 (translucent texels
  top out at 238, not 255): on 78 game 4bpp textures this matched the DXT copies better than bit replication (46 textures
  against 13), so it stays. Open: whether the real PowerVR hardware shows 255.
- PVR copies of non-square textures are square (PVRTC1) and stretched; compare after resampling (DECISIONS 41).
- Measured, the PVR 4bpp copies of fences are blurry at the edges (inherent to PVRTC), their colour is garbage under alpha 0.
- Tests: tests/codec_quality.rs (hand-made opaque/translucent/punch-through/2bpp blocks, wrap at the edges, golden hashes).

## 112. PVRTC encoder (4bpp RGBA and 2bpp RGB) (2026-12-16)
- There was no PVRTC encoder. `texture::encode_pvrtc_level(img, four_bpp)` and `encode_pvrtc_chain` (pvrtc_enc.rs, written
  for this project, power-of-two sizes only). A pixel is a bilinear blend of the colours of four blocks, so the blocks are
  solved together: start from the principal axis of each block, quantise (RGB554/555 or ARGB3443/3444), pick the modulation
  with the exact decoder arithmetic, solve A and B by least squares over the whole image (Gauss-Seidel, 2x2 per block),
  repeat up to 14 rounds, stop after two rounds without a 0.5% gain, keep the best round. 2bpp: direct bits or interpolated
  cells per block, stored cells tuned together with the texels derived from them.
- Alpha: soft alpha (16..239 within reach of a block) uses the alpha form; hard 0/255 uses opaque endpoints with the
  punch-through table, so cut-outs give exact 0/255. Colour error is weighted by alpha.
- Round trip PSNR (generated 128x128): PVR4 37-39 dB, PVR2 32-38, DXT1 37-47. Game textures (ETC copy as source, 168): PVR4
  39.0 dB, PVR2 35.8, DXT1 47.3. Alpha of soft-alpha game textures is only 20-27 dB (unity1, dukbrid1_LAS, comptfurnitsign3,
  wattsstax1_LAe): a 3-bit alpha capped at 238, 4x4 blocks and bilinear blending cannot hold fine alpha detail.
- Jitter (owner, otb_numbers 2bpp: text edges dotted, the game's PVR smooth; PSNR hides it). Cause found: the 2bpp
  interpolated-cell mode (stored cells exact, the texels between them averaged) puts a checkerboard along edges, and the
  encoder picked it whenever it was a little closer in MSE. Not the cause: punch-through (4bpp opaque images never use
  it), endpoint oscillation (A/B dumped from the game's file and ours look alike; pulling A and B towards their
  neighbours changed nothing visible and hurt non-tiling images), 4bpp (its modulation is per texel). Fix: block by block,
  a smooth block (source range under 60 levels) keeps the interpolated cells only if they are closer; a contrasty block
  (text, edges) takes direct bits even when they are up to 2.5 times worse in error, and the modulation choice carries a
  small cost for differing weights of side-by-side texels (10 per weight step). Direct bits everywhere was tried: it
  dithers smooth ramps. Cost: otb_numbers 24.93 -> 24.80 dB, 2bpp game average 35.83 -> 35.49 dB; encode 336 ms per
  2bpp texture (speed declared unimportant). The PNGs out/show_*_fixed.png are the check; simple numbers (Laplacian of
  the error, 3x3 median speckle, diagonal energy) did not separate dotted from smooth.
- Test: pvrtc_flat_and_smooth_images_come_out_without_dither.
- Not wired into `texdb` saving (no StoreAs variant): the owner decides first. No reference encoder (PVRTexTool) available to
  compare; none was downloaded.
- Tests: codec_quality (round trip floors, cut-out exact, tiny sizes, size refusal, chain length).

## 113. DXT encoder: endpoints refitted (2026-12-16)
- The colour block used the two pixels of extreme luminance. Now also the ends of the principal axis, each refitted by least
  squares from the indices for up to 4 rounds, best error kept; DXT5 alpha also tries the 0/255 layout. Game textures (168):
  DXT1 47.00 -> 47.30 dB, DXT5 colour 46.79 -> 47.07, DXT5 alpha 94.70 -> 95.35; noise image 36.62 -> 37.26.
- ETC1 still has no encoder.

## 120. Conversion sweep: what blocked or lost data, and the fixes (2026-12-16)

Method: `.claude\skills\convert-sweep` (every DFF/COL/IPL of PC, PS2, PS3 files through the converters, CSV + failure
groups) and `GTASAtool img import-check TARGET.img SOURCE` (new: what the GUI's bulk replace blocks, one line per file).
Results (files that failed or were blocked, before -> after): PC->PS3 0 failures but 1 COL (peds.col); PS2->PS3/PC
import 354 IPL blocked + 1 DFF, now 0; PS3->PC 1 blocked (rccam.dff); PC->PS2 3 DFF refused, now 0.
- **IPL "map placement differs" (354 files of the PS2 gta3.img and gta_int.img into a PS3 or PC archive).** True without
  IDE files: the ids of the PS2 differ from the PC and PS3 ones (DECISIONS 83). New `ipl convert IN OUT --from-ide DIR
  --to-ide DIR` (binary: `ipl::remap`; text: `mapfiles::ipl`), also `img replace` and `img import-check` with the same
  two options: the ids are renumbered by model name and the count rule is not applied to a renumbered file. Placements of
  models the target does not define are dropped (binary) or keep their id (text) and are listed as WARNINGS, never
  silently. PC/PS3/Android share one numbering: without the options IPL is checked and copied. `ipl check` reads header
  offsets and counts (binary) and sections and `inst` lines (text). Tests: iplfile.rs.
- **PS3 rccam.dff -> PC ended 16 bytes short** (the clump extension holds the collision plugin whose last words are zero;
  `to_pc` cut the file at the last non-zero byte). Now the end is the larger of that and the declared clump size when
  the latter fits in the file (a declared size that is too small, DECISIONS 31, still loses to the data; the first
  version of this fix cut at the declared size and broke 12000 PS3 models: the sweep showed it). Test: model.rs
  wdgl_to_pc_keeps_a_collision_plugin_that_ends_in_zero_bytes.
- **COL files as a whole** (`model::colfile`, `col check`, `col convert IN OUT pc|mobile|ps2`): a strict block walker.
  peds.col (PC and PS2 alike) declares male01, fatmale02 and b_wom1 one byte too long: the next block is taken where its
  fourcc is (within 16 bytes) and each case is a warning. COL3 -> COL2 for the PS2 (all PS2 files are COL2): the 12 shadow
  header bytes go, offsets move up; a shadow mesh (flag 0x10, 17 files of the PC gta3.img) is dropped with a warning
  (COL2 has none; unverified in PCSX2). Offsets/counts/vertices of every block are checked; the 3D view's reader does not
  read peds.col's COLL blocks (counts do not follow its COL1 layout; cause not found), so version 1 and 4 blocks get no
  vertex check.
- **COL4 is written as COL3.** Three PS3 loaders read collision files: the streaming loader FUN_0033bb88 (LoadCollisionFile)
  compares the tag with COLL, COL2, COL3 and COL4 (four readers, as in the Android source); the first-time loader
  FUN_003edb7c (every COL slot at map load, Android LoadCollisionFileFirstTime) and the by-name loader
  (ghidra\decompiled\eboot\part_019.c ~21957) know only COLL, COL2 and COL3 and stop at any other tag. So a COL4 block makes
  the models after it get no bounds at map load; `limits.rs` and entry 105 were right that COL4 ends loading there (a first
  note of this entry said the opposite, from the streaming loader alone; corrected). Android Ver4 differs from Ver3 by one
  field, `m_pShadEdges`, at the end of the header: `colfile::convert` writes COL4 as COL3 for every target (4 bytes
  removed, offsets above them moved up) and warns when the shadow edge list was in use (it stays in the block, unused).
  For the PS2 it goes on to COL2 through the COL3 path. Test: colfile.rs col4_becomes_col3_for_every_target_and_col2_for_the_ps2
  (COL3 + COL4 + COL3 gives three COL3 blocks, the middle one identical to its COL3 twin). No shipped file has a COL4 block;
  the Ver4 layout is the Android source's, not checked on a real file.
- **Morph targets.** `to_mobile` refused geometries with more than one. The game uses target 0 only
  (`RpGeometryGetMorphTarget(g, 0)` everywhere in the Android source, the instancers read the count and ignore it), so
  target 0 is kept and the others dropped with a warning naming how many. No file of the PC, PS2 or PS3 IMGs has more
  than one (the refusal never fired in the sweeps). Test: model.rs pc_to_mobile_keeps_morph_target_zero_...
- **UV sets.** The mobile native format holds ONE set by design: shipped PS3 vehicles (elegant.dff) have flags with 2 sets
  (0x010208F3) and a buffer of one (declared 3004 bytes, stored 2516 = 4 bytes less per vertex), and
  `_rpGeometryNativeRead` cuts the count to 1 (entry 95). So dropping the second set is what the game's own files are;
  only the option `--uv2-in-weights` keeps it (in the bone weight attribute; stock shaders ignore it). Making the game USE
  it is an EBOOT + shader job (the car env2 patch of sa_patches). PS2: 3 sets (int_boxing07, range_main, int_rest_main of
  the PC gta_int.img) were refused; now the first two are written and the third is dropped with a warning. Test: model.rs
  pc_to_ps2_keeps_two_of_three_uv_sets_and_says_so.
- Left as they are: texture count notes (370 per PS2 import: the model asks for more or fewer textures than the entry),
  "N triangles were rebuilt but the header says M" (20 PS3 files whose header disagrees with their bin mesh).

## 121. `img mods-img`: USRDIR/mods/MODS.IMG for the EBOOT patch modsimg (2026-12-16)
- With the PS3 patch `modsimg` (sa_patches, ghidra\scripts\patch_modsimg.py) the game opens `mods/MODS.IMG` (exactly this
  spelling; the console's file system is case sensitive) and, while it reads each archive's directory, gives every entry
  whose name equals a MODS.IMG entry (case ignored, whole 24-byte field) MODS.IMG's position and size. Covered: the
  streamed archives (texdb/gta3.img, gta_int.img, cutscene.img, data/paths/carrec.img, data/script/scriptps3.img, any
  gta.dat IMG line), the clothes directory of texdb/player.img and the cutscene directory of anim/cuts.img (.CUT, .IFP).
  anim/anim.img is never read by the PS3 game (only listed in its archive cache); its 133 IFPs are all in gta3/gta_int.img
  too and stream from there. Cutscene .DAT files are read loose from anim/cuts/<name>.DAT, never from cuts.img.
- Only replacement: names, order and count of the original directories stay as they are, so MINFO.BIN (entries 64, 99)
  needs nothing; a name that no archive has is never read. The command therefore refuses such names unless `--new`, and
  warns (exit 1) about names only in anim.img or .DAT names of cuts.img. Names: 1-23 characters (the game's 24-byte field
  with its zero). Entries must start below sector 0x100000 (2 GB): the patch uses that bit for cutscene positions.
- `game cinfo` reads a COL or IPL entry of MODS.IMG instead of the original's and orders its read after the gta.dat
  images (MODS.IMG is opened after them, so its CdStream handle sorts after theirs). `GameFiles::open("mods/mods.img")` is
  the mods folder's MODS.IMG (a different case is listed in `wrong_case`).
- Source: the PS3 EBOOT (addresses in .claude\skills\eboot-code-patch\addresses.md, section "Mods image"); the stock
  directories were checked in the PS3 obbs: realSize 0 everywhere and every archive's entries back to back.
  Tests: modsimg.rs (names, targets, refusals, GameFiles), cinfo.rs mods_img_entry_replaces_the_collision_file.

## 122. PS2 16 bit positions: the grid comes from the material's vertex program, not the prelit flag (2026-12-16)

- The owner saw the 3D markers (cylinder.dff, hoop.dff) tiny with the PS2 map. They are geometry WITHOUT prelit colours
  whose materials use vertex program 0x53F20081 (a prelit program); the reader chose the 1/1024 grid by the prelit flag,
  so they came out 8 times too small. diamond_3.dff (prelit, 0x80) was right.
- Rule now (`ps2.rs` material_grid_128): per split, the material's plugin 0x1F id decides: 0x80/0x81/0x83/0x8F -> 1/128,
  0x85/0x87/0x89/0x8B -> 1/1024; any other id (0x84 on vehicles, 0xB0 on reefer) or none -> the prelit flag, as before.
- Checked on the owner's PS2 GTA3.IMG: 30 geometries change (19 with 0x81, 11 with 0x83: markers, cables, goggles, LA
  night windows, sfse night lights, ...). Each converted model's extents now equal the PS3 model of the same name within
  the 16 bit step. The 60 vehicles with 0x84 are left on the old rule (not checked).
- The writer (`ps2_write.rs`) already pairs 0x81 with prelit only, so its output is unchanged.

## 123. Added texture rows keep the model's spelling: the game's lookup is case-sensitive (2026-12-16)
- The owner saw compfukhouse3 (PS2 map) drawn white. Its PS2 model asks for `Bow_dlct_plstr_cnrb`, which the PS3
  database lacked; the import added it as `bow_dlct_plstr_cnrb` (the lower-cased key it collects names under).
- TextureDatabaseRuntime finds a row by the hash at PS3 0x7af44 (`h = h*33 + byte`, then `h + (h >> 5)`) over the
  name exactly as passed; GetTexture (0x81ef0) and its caller 0x66eb0 do not lower it. So a row that differs only in
  case is never found and the material has no texture. The original game: 0 model texture names that match a row only
  case-insensitively (12964 gta3 models). The PS2-map build: 6, all added rows (Bow_dlct_plstr_cnrb, SW_Sale_01,
  SW_WhatU, lan2superLOD01, lan2superLOD02, nitwin01_LA_m). The TXD part of NAME_<txd> is lower case in every
  original row (1073 of 1073 real ones), so those rows are left as they are.
- `mesh::Material` keeps `spelling` (the name as written; `texture` stays lower case for the lookups that use it) and
  `Model::texture_spellings()` gives one spelling per name. The import's `needed` keeps the first model's spelling; the row and its NAME_<txd> children get it. Two
  spellings of one name among the imported models are reported as "case variants" (one row cannot serve both).
- Checked on the rebuilt PS2 map: 0 case-only mismatches in gta3 and gta_int. No unit test (the import needs a
  convertible model; none is built in the tests).

## 124. PS2 geometry flagged with normals but sent without them loses the flag (2026-12-16)
- The owner found the Four Dragons casino interior wrong in the PS2-map build: black pagoda roofs, the ceiling gone
  (the sky showed through). The models, vertex colours, texture names and pictures all matched the PS3 originals.
  The difference: the PS2 triad_main geometry has flags 0x1001E (normals) but its VIF data holds no normal unpack, so
  the PC/mobile geometry carried the normals flag with every normal 0. The PS3 originals of these interiors have real
  normals (0x1001F) and the PS3 lights them; with zero normals the lighting is broken.
- The PS2 building pipelines do not use normals (prelit colours only), so the literal port is a geometry with no
  normals: `ps2_to_pc` now sets the normals flag only when some vertex has a decoded normal.

## 125. PS2 building atomics get the PC/mobile building pipeline plugin (2026-12-17)
- The PS2 picks a map atomic's pipeline from its Right To Render plugin (0x1F: 0x131, id); ids 0x53F20080/82/8C/8E/90
  are CCustomBuildingPipeline, the odd ones the day/night pipeline (PS2 EE 0x4c03f0 / 0x4c0480).
- The PC and mobile games read only their pipeline plugin 0x253F2F3 (0x53F2009C building, 0x53F20098 day/night), or
  pick day/night when the geometry has night colours (Android CustomBuildingRenderer::IsCBPCPipelineAttached).
- So converted PS2 buildings without night colours (Caligula's casino floor, mafcasmain1-4 in gta_int.img; 195
  atomics in gta_int, 416 in gta3) were drawn by the generic pipeline: no ambient term, the floor in two tones. The
  PS3's own files carry 0x253F2F3 = 0x53F2009C on such models.
- `ps2_to_pc` now adds 0x253F2F3 = 0x53F2009C to an atomic whose RtR id is a PS2 building id and that has no pipeline
  plugin; the RtR chunk is kept. Odd (day/night) ids are left alone. Confirmed in RPCS3 by the owner (casino floor).
- Tested: `a_ps2_building_atomic_gets_the_pc_building_pipeline` (tests/ps2.rs); mafcasmain2 PS2 -> PC -> mobile keeps it.

## 126. Work on all threads, results in the order of the input (2026-12-24)
- Making the mods folder of the PS2 map took 63 s, all on one thread. `par::map` runs a pure function over a list on all
  threads (std only) and returns the results in order; everything that depends on order (which row a name gets, the
  notes, the archive layout) still runs on one thread afterwards. Files are the same byte for byte with any number of
  threads (`GTASATOOL_THREADS=1` to compare).
- On it: model conversion and TXD reading of an import, DXT encoding, `.tmb` pictures, `dff batch`, `txd export`,
  `texdb compare`. Work goes in batches of 512, so a game's converted files are never all in memory.
- Less work for the same bytes: the 16 pixels of a DXT block are compared at once; a block equal to the one before is
  copied; mip levels of power-of-two pictures add up the sums of the level above (an average of averages would round
  differently, sums do not); neighbouring untouched DAT records are copied in one read (a 1 MB buffer was cleared for
  every record); `game build` moves its files into mods.
- Checked on the PS2 map (75 changed files) and the full SA_Patcher runs with and without it: all files identical to 1.3.0.

## 127. `img prelit`: the PS2 vertex light in the PS3 models, in Rust (2026-12-24)
- Was SA_Patcher's prelit_ps2.py (4 minutes in Python). Same rule: the PS2 vertex at the same place (1/64 unit) with the
  nearest UV, else the nearest one of the geometry.
- Equal distances decide which vertex wins, so the sums must be Python's: sum() of floats adds up the rounding errors
  since Python 3.12 (Neumaier). `python_sum` does the same. gta3.img (5,381,365 vertices matched) and gta_int.img come out
  byte for byte as from the script.

## 128. `img prelit`: a corner's light comes from its triangle, not from its place alone (2026-12-24)
- The owner saw a hard-edged dark area on a Los Santos sidewalk with SA_Patcher's "PS2 light on buildings". Where two surfaces
  meet, the PS2 has several vertices at one place, often with the same UV, each with its own light; the rule of 127 took the first.
- PS2 and PS3 models have the same triangles and materials (sw_diner1.dff: 2622, farmhouse02.dff: 1534), only the vertices
  are cut differently. So a PS3 vertex takes the colour of that corner of the same triangle (material + three places within
  1/64 unit). Of several, the one most of its triangles have, then the nearest UV. Without such a triangle: the rule of 127.
- Measure: the PS3's light is the PS2's + 18. Colours more than 25 away from that, gta3.img: 375,730 before, 39,348 now of
  10.6 million; gta_int.img: 150,136 before, 69,936 now of 2.0 million. 99% / 97% of the vertices are matched by triangle.
- Not one byte other than the colours changes. The rest that is far away was not looked at one by one (vg_mun_xtras3.dff is the largest: 20,025): the PS2 may really have other light there.
- Seen in the game (RPCS3) by the owner: the sidewalk corner is even. The dark fence in the start alley (laejeffers04.dff,
  boardgate_law) is the PS2's own light (34 against 206 round the corner); a PS2 picture at 06:48 shows the same.
- SA_Patcher's prelit_ps2.py had the old rule and is gone; its patch asks for 1.4.1, which is why `--version` exists.

## 129. PS2 models with the weights before the positions lost their skin (2026-12-24)
- Found by diechrist with the PS2 map: 11 skinned models of gta3.img came out with all weights 0 (bball_net, bones, fhandl, fhandr,
  lhand, mtsafe, parachute, rhand, shandl, shandr, tattoo_kit). They are in the PS2's float form: a REF tag unpacks the weights
  (V4-32, 0x8004) before the inline positions (V3-32, 0x8000) open the batch, and `ps2.rs` dropped weights without vertices.
  Now they wait for the positions. 88 models of the PS2's cutscene.img had the same fault.
- These models use the PS2's own skin pipeline (Right To Render 0x131, 0x11002), whose data holds one set of colours: the night
  colours in the plugin (mtsafe, parachute) are never drawn. They are dropped for skinned geometry; kept, the PS3 sends the model to
  its building pipeline, which has no skinned shader.
- Checked: weights (within 0.0001), bones, matrices, triangles and day colours of the 11 equal the PC's; 49,551 points of the 88
  cutscene models equal the PC's. Of 27,991 PS2 DFFs converted to PC and to mobile only these change; `game build` with the
  whole PS2 map differs in these 11 models of gta3.img and nowhere else. Not yet seen in the game.

## 130. The row the game reads for a TXD: spelling, marks, owners and parents (2026-12-24)
- Found with SA_Patcher's PS2 map: "black256" of GAP.txd and SCUMMY.txd had its PS2 picture on a row the game never reads.
- GetEntry (PS3 0x7ecc8) compares a hash of the name as it is written (0x7af44, no lowering), first match in the list. The TXD part of
  NAME_<txd> is the TXD's stored name, copied as the first IDE line writes it (AddTxdSlot; 0x610240 hands it to GetTexture). So
  "black256_gap" and "black256_GAP" are two rows, and only the second is read: gen_int5.ide says GAP. 693 of the 3,019 TXD names in the IDE
  files are not all lower case; the import wrote every NAME_<txd> in lower case. Now it takes the IDE's spelling (after the
  import's own changes to the IDE files), and a row in another spelling is not taken for the TXD's own.
- The original PS3 database has the same slip (143 rows in lower case for a TXD spelled otherwise in gta3, 13 in gta_int) and three rows spelled as
  the IDE does. An import replaces what it brings; the rest stays as the game has it.
- hassibling counts on every row passed on the way from NAME to its picture, not on NAME only (kb_ivy2_256 is an affiliate of a marked row).
  When the TXD's row was already there as an affiliate the mark was not set at all (telewireslong2). In a whole map a NAME_<txd> row
  that is there but not marked is used and NAME gets the mark.
- A picture row named NAME_<txd> belongs to that TXD: its picture goes there whatever the others that point to it hold
  (dirty01_boxybld2_sfw); before, the majority took it and the owner's went to NAME_<txd>_<txd>, which nothing reads.
- A name the database holds in two spellings (BLOCKlod, BLOCKLOD: 14 names in gta3, 9 in gta_int): each model reads its own spelling, so
  all of them get the TXD's picture. A texture a model needs must be in the database of the model's archive: the same name in another one does
  not count (skylightkb, shitydoor1_256, kbcornice_2_128 were nowhere to be found by their models).
- txdp: where a model's TXD lacks the texture, the PS2 shows the parent's; the PS3 has no parents and reads NAME_<own TXD> or NAME. In a whole map
  that TXD now counts as holding the parent's picture (ws_rooftarmac1 in Idlewood, ws_freeway1).
- Checked by following GetTexture for every texture of every model with an IDE line, against img= of the PS2 picture: 30,385 pairs whose
  TXD holds the texture, 439 wrong before (323 + 113 another picture, 3 nothing), 0 now; 278 through a parent, 12 wrong before, 0 now. Everything
  outside texdb is byte-identical. Not yet seen in the game.
- Tests: texdb ps3_import_spells_a_txd_row_as_the_ide_does, ps3_import_gives_every_txd_the_row_the_game_reads,
  ps3_import_gives_a_txd_the_picture_of_its_parent.

## 131. texdb compare --rows: chosen pairs, the exact row, any size (2026-12-24)
- For SA_Patcher's texclash (game without the PS2 map). `compare` looks a TXD texture up ignoring case and by the TXD_texture name of the
  player databases, and calls every larger database picture "database is larger" without looking at it. So it missed cscrackpipe01 of
  labig2int2 (another picture at another size), called desn2_peckers' sw_olddrum1 fine, and listed 119 textures the game already shows
  right through NAME_<txd>.
- `--rows LIST` takes TXD, texture and database row (as spelled) a line; the caller looks the row up as the game does (130). Pictures of
  two sizes are compared at the smaller width and height, each pixel the alpha-weighted mean of the ones it covers. Same limit of 20.
- Seen with it: rows of the original PS3 database that are never found for their spelling (ws_oldpaintedyello of SFSE_hubstuff,
  ws_scaffoldscreen of scaffolding_SFX, a51_handrail of CEphotoblockcs_t, sw_wheel1 of CE_terminal).
- Test: cmd_texdb pictures_of_two_sizes_are_compared.

## 132. `img prelit`: the phone version's +18 is taken off the PS3's own colours (2026-12-24)
- The phone version, and so the PS3, holds the PC's vertex light + 18, in the same vertex order, stopping at 255: exactly so in 31,494,366 of
  31,911,174 values of gta3.img. It cannot be read anywhere as a number; it is added into each colour. A few hundred models never got it.
- So the light is undone on the PS3's own value (128 looked for the PS2 colour of each corner, and 1.5% of the values of gta3, 14% of gta_int, came
  from another corner). Per geometry: every vertex with a PS2 vertex at its place votes (PS3 = PS2 + 18, or PS3 = PS2); no colour under 18.
- The PS2's light stops at 230 where the PC goes on to 255, but for 119 models (int_boxing07, range_main, tag_01). min(x - 18, 230) gives the PS2's
  value at 255 too.
- The PS2's colour is taken only where its triangle has another light and no PS2 vertex at the place has the undone colour (chapel_sfn, vgseland08_lvs).
- Some models have the day colours again where the night ones belong (ryders_wall_stuf.dff, 402 of 402 corners). When most places of a set have no such colour
  on the PS2, the set is another light and takes the PS2's, also from a corner within 0.1 units (a picture stands 0.04 further off its wall on the PS3).
- `--brightened LIST`: models known to have the sum that the PS2 has not or cut another way (123 names; alphbrk*_las).
- The copy of the night colours in the plugin 0x253F2F9 is written too; it kept the old light and `dff convert ... pc` reads that one.
- Reading: files with several geometries declare sizes without the night colours (bigsprunkpole, bar_barrier10: only the first was read, the model was
  left); gaps no rule explains (aw_streettree1); a last chunk or clump that claims more than the file has (range_main). The geometries can be in another
  order than the PS2's (bar_barrier10): paired by the places they share.
- Checked with SA_Patcher's ghidra/scripts/tools/modelcheck.py on all 14,865 models: about 12,500 were 18 too bright, none now; 13,051 models change, and only in
  colour bytes. Not yet seen in the game.
- Tests: the_added_18_is_taken_off_again, geometries_after_one_with_night_colours.

## 133. `img prelit`: where "PS3 = PC + 18" does not hold (2026-12-24)
- Found by drawing 145 places of the map side by side: trees black and casino signs dark on the PS3 only, after 132.
- 27 models (trees and bushes such as sm_veg_tree4, new_bushtest, veg_palm04; chapel_sfn, model_plane_big1) have a mesh or a light of the phone version's
  own: taking 18 off made new_bushtest 0 (PS2 and PC: 60). They are listed as `=name` in the --brightened file and take the light of the nearest PS2 vertex,
  as before 132. Which ones: after 132 their average light was more than 5 away from both the PS2's and the PC's. A rule without the list (few shared places
  and another average) also caught 11 models of the PC's own mesh, where the undone value is exact.
- casinoblock3_nt and casinoblock41_nt (drawn at night only) have one set, which holds the PS2's NIGHT light: the PS2 set that more places agree with.
- 18 models have no night light on the PS2 (ap_jumbo_01, cj_airprt_bar): it draws the day light at all hours; the PC has zeros there and the PS3 18. Night = day.
- No day colours on the PS2 (otb_machine): the night set of its converted file is a filler of 255 and is not used.
- Check for this: the average light of every model against both games, whatever the mesh (modelcheck.py compares corners and cannot see it).

## 134. `texdb take` and `img uv`: the phone version compressed the PC's textures again and cut its positions off (2026-12-24)
- Found by the owner in drawings of 145 places: the PS3 looked washed, with compression artefacts, and "misaligned" on nearly every one.
- 11,382 of the 12,125 pictures that have a PC twin of the same size are the PC's, compressed a second time (typical difference 2.4 of 255). PC and PS3
  use the same DXT1; DXT3 becomes DXT5 with the colour half untouched. `texdb take` stores the PC's first level as it is; the smaller levels are made from it.
  gta3: 86% of the PC textures are then exactly the PC's in the PS3 database (1.7% before), gta_int 90%. The rest share a name with another picture.
- One of the three versions differs: the other two decide (`--rows`: `+ROW` the PC's although it looks different, `-ROW` the database's). stormdrain2_nt, CJ_WOOD1,
  sm_bark_light: PS2 = PC, the PS3 20-60 darker. pinkshop: PS2 = PS3.
- Texture positions are shorts in steps of 1/512; the shader only divides. 99.5% of 14.9 million values are the PC's floats cut toward zero, not rounded: a shift of up to a
  step, always to the same side. `img uv` rounds those (and only those) from the PC's file: 6.05 million in 14,072 models; 99.9% are then the nearest step.
- hasdetail=N: the picture is multiplied by detail picture N (mobile database, isdetail=N) x 2, repeated detailtile/10 times. All are about neutral (0.9 to 1.04) but 14,
  "Detail_Darken" = 0.71, on 128 rows of light walls: the phone version's way to tame its own +18 light. Not wanted with the PS2's light.
- Tests: only_a_cut_off_position_is_rounded, dxt3_becomes_dxt5_with_the_same_colours.

## 135. `img pipes`: PS3 models without the building pipeline mark are lit like loose objects (2026-12-24)
- Found by the owner in the Four Dragons casino: the slot machines (kb_bandit_u, gta_int.img) far too bright, with vertex light and pictures equal to the PS2's.
- The PS2 file says for every atomic which pipeline draws it (Right To Render 0x1F: 0x131, 0x53F20080/82/8C/8E/90 = building). The mobile game reads its own plugin 0x253F2F3
  or takes the building pipeline when there are night colours (IsCBPCPipelineAttached, DECISIONS 125). With neither, CObject / CEntity set bLightObject: the ambient and sun light of peds and
  cars is added to the light stored in the vertices. 600 models of the PS3 are buildings on the PS2 and have neither (452 in gta3, 148 in gta_int; stock files too).
- `img pipes` adds 0x253F2F3 = 0x53F2009C to those atomics, as the PS3's own chinafurn2 has it: 16 bytes, and the sizes of extension, atomic and clump.
- Left alone: models without vertex colours on the PS3 (63: gym_bike, blockpallet; the phone version gave them normals, they need the light), and by default the 22 with UV animations (triad_neon),
  because the stock building pipeline does not play them (SA_Patcher's patch uvanimbld does: `--animated`).
- Breakable things (dyn_post_box, cr_ammobox) hold data after the last geometry that no size counts: the atomics are looked for after it.
- Checked byte by byte: nothing but the mark and three sizes a mark changes. Test: a_ps2_building_without_night_colours_is_marked.

## 136. Reading only what is asked for, writing on all threads (2026-12-24)
- `img extract` of three names read and copied the whole archive (900 MB, 1.8 GB of memory); `texdb export` opened the .dat three times for each of 12,500 rows and wrote PNGs on one thread.
- `archive::img::ArchiveFile` reads the directory and the entries asked for; when the directory does not fit the data it falls back to parsing the whole file. `par::map_by`: work that writes files,
  files of the same name in their order on one thread. `par::in_order`: threads work, the results are used in the input's order, with a limit on how many wait (memory stays small).
- Same bytes, messages and exit codes as 1.4.1 plus 129-135: 79 commands, 121,000 files, with all threads and with GTASATOOL_THREADS=1. One difference: when a write fails halfway, some later files may already be there.

## 137. Smaller levels of pictures with alpha are averaged by alpha (2026-12-24)
- Found while checking why plants look darker on the PS3: `texdb take` (134) builds the smaller levels again, with a plain average. The game's shader cuts at alpha 0.5, so thin things lost their area: at level 3, 124
  rows of gta3 kept under 70% of it, fences and wires (fence_64, telewires_law, des_indrails) nearly none.
- The stock database averages all channels weighted by alpha: RGB = sum(rgb * a) / sum(a), A = sum(a * a) / sum(a), each level from the one above. Hard cut-outs come out
  almost always the same as the stock levels; soft alpha a little more solid (alpha +3 of 255 at level 1, +13 at level 3), so the stock was probably not made with one rule. Average
  alpha error against 784 stock pictures, plain and by alpha: level 1 7.4 / 3.5, level 2 18.1 / 8.0, level 3 31.4 / 13.5. Opaque pictures do not change.

## 138. Textures: DXT only, compressed once, from the original picture (2026-12-25)
- Owner: DXT1 and DXT5, but without losing quality on the way as the phone version did (134).
- dxt_enc.rs: the smallest plain squared error of the decoded block. No dithering, no weights. First candidate = the 1.4.2 encoder, so no block is worse. Then cluster fit
  (all cuts of the pixels ordered along the main axis, each channel, the grey line and the line between the best end points); for fixed indices the best 5:6:5 end
  points by the decoder's own rounding; indices and end points in turn until neither changes. DXT1 also with three colours, never the clear index in an opaque picture.
  Alpha: both layouts, all end point pairs near the ends. Pixels outside a level smaller than 4x4 do not count.
- PS2 pictures, RMSE 1.4.2 -> now: gta3 RGB 4.49 -> 4.12, alpha 1.58 -> 1.14; gta_int 4.55 -> 4.18, 1.53 -> 1.11; 0 of 10.3 million blocks worse. Ten times more
  candidates give 0.2% less: the rest is the limit of DXT. The PS2 map takes 175 s instead of 16.
- picture.rs: a picture carries its file's DXT data and smaller levels. DXT1 and DXT5 of a TXD are stored byte for byte, DXT3 keeps its colour halves; levels the file lacks are
  made from the first one. The PS2's own smaller levels are read (729 textures, down to 8x8).
- A row whose img= is the source's picture was "identical" and kept the game's copy: 1,587 of the PS2 map's rows were compressed worse there. Now stored again
  when a new copy is closer; a second import changes nothing.
- Alpha pictures are DXT5; DXT1 with holes only when the PC file is that (record 0x83F0: the PS3 does not know 0x83F1).

## 139. `--exact LIMIT` / `exact=LIMIT`: pictures without DXT, off by default (2026-12-25)
- The PS3 loader (0x7e1c4, 0x545c8, upload 0x550ec) shows right: DXT1, DXT5, RGB565 (0x8363, rows with format=8) and RGBA8888 (0x1401, format=1), the last two line by line
  (0x77ee44 = 1). RGBA4444 is set up as swizzled but copied as it is; RGBA5551 has wrong smaller levels; LA8 and DXT1A have no format.
- Video memory: in RGB565 and RGBA8888 every smaller level keeps the first one's line length (4 and 8 bytes a pixel with levels; DXT1 0.67, DXT5 1.33). The streaming
  limit (0x2800000) counts pixels, not bytes.
- Up to 256x256, as in the stock databases. All seven databases are opened by the same call (0x816c4).

## 140. Added opaque pictures get no alphamode (2026-12-25)
- Every added row was written with alphamode=2. The game turns on the alpha test for any alphamode and blending for 2, and the stock databases have it only on some rows
  (gta3: 874 of 12,447). Now an added row has it only when its picture has alpha, as `replace` already did (73).

## 141. PS2 models that ask for a pipeline the PS2 does not have are drawn without effects (2026-12-25)
- Found by the owner: the taxi of the first cutscenes (cstaxi92) shone all over. Its atomics have MatFX on (0x120 = 1), environment maps of strength 1.0 and the Right To Render id 0x1100E.
- The PS2 game (v1.03, list at 0x60497c, lookup 0x3c1798) registers 28 pipelines: 0x1001-0x1003, 4-7, 0x11001/2 (skin) and 0x53F20080-0x93. RenderWare's MatFX ones, 0x1100B-0x11010, are
  not there: the lookup gives nothing and the default pipeline draws the atomic, without the effect. The phone version had taken MatFX off its own copies of these models.
- `ps2_to_pc` now writes 0x120 = 0 on such atomics: 18 cutscene models, smlplane_door, 15 models of interiors (kitchen units, int_boxing07, range_main).
- Atomics with the PS2's car pipeline (0x53F20084) in a model that is no vehicle (12 cutscene cars) get the plugin 0x253F2F3 = 0x53F2009A: the PS3 gives the car pipeline only to vehicles, to
  this mark, and to six names in its program (0x7c1b78).
- Test: an_effect_without_a_ps2_pipeline_is_off_and_cars_outside_vehicles_are_marked.

## 142. Textures that the PS2 draws from one level get no smaller ones (2026-12-25)
- Found by the owner in the prologue: the leaves of the palms (veg_palm04) are thin and jagged on the PS2, a blurred, fuller mass on the PS3.
- The PS2's file has one level of vegaspalm01_128 and of all but 248 of the textures in gta3.img (raster flag 0x8000, and the size of the pixel data). It samples that level at every distance. We made
  the levels down to 1x1 for every picture, and the PS3 blends between them (trilinear).
- The PS3's databases can say it: mipmode=0 in the row and bit 0 of the record's height clear (430 stock rows); the game then sets no mip filter (batexdb_runtime.cpp).
- `Picture::single`: set for a PS2 texture without smaller levels; the row gets mipmode=0 and the record one level. A PS2 texture with levels keeps them and loses mipmode=0. A row made from
  the same picture before is stored again when it still has the chain. `texdb replace|add --one-level` for pictures that come as image files.
- Cost: distant surfaces shimmer as on the PS2; the RSX reads more texture memory per pixel far away. A quarter less data in the files and in video memory.
- Test: a_picture_drawn_from_one_level_gets_no_smaller_ones.

## 143. The pieces of a model keep the order the PS2 draws them in (2026-12-25)
- Found while comparing the prologue's police car: the bin mesh of a PS2 file lists its splits in drawing order, with see-through materials last (cscopcarla92 body: ..., 14, 9, 15). `ps2_to_pc` and the
  mobile writer grouped by material number, so the windows (9) were drawn, with depth, before the pieces behind them (10 to 15).
- 386 models of the PS2 v1.03 came out in another order: 347 of gta3.img (mostly land with blended edges), 15 of gta_int, 24 cutscene models.
- Now both steps keep the source's order; materials that the source's bin mesh does not name follow by number.
- Test: pieces_stay_in_the_order_the_ps2_draws_them.

## 146. The DXT encoder with AVX2, same blocks (2026-12-26)
- Nearly all the time of `game build`, `texdb take` and `texdb import-txd` is the encoder of 138. Speed on real work (half-size pictures, one thread): DXT1 0.20 -> 0.70 million pixels a second, DXT5 0.27 -> 0.91.
- `dxt_wide.rs`: the cuts and the ends, eight at once, operation by operation as in the plain version (no fused multiply-add), chosen when the program runs. A test compares both.
- Exact shortcuts: `settle` stops at indices another start already went on from; the ends of blocks of one colour are remembered; the best 16 of a table of cuts give the first limit.
- DECISIONS 126 holds: `game build` of the PS2 map (80 files), `texdb take` and `texdb import-txd` write the same files as 1.4.3.
- Seconds, 1.4.3 -> now (Ryzen 5 5600): map 99.7 -> 34.7, take 91.7 -> 20.3, import-txd 149.1 -> 25.5. Link-time optimization gave nothing.

## 147. Own PNG writer (2026-12-26)
- The one of Windows took most of the time of the exports. `png.rs`: filter by the smallest sum, one look back, codes for every block. txd export 12.8 -> 7.0 s, texdb export 6.4 -> 3.4 s, files 9% smaller.
- 38,428 pictures of both exports have the same pixels (read with Pillow; 400 also with the reader of Windows). Pictures are still read by Windows.

## 150. The number of threads follows the use of the processor (2026-12-30)
- phoonsz: not a fixed part of the cores, but what the computer has free, before and during the work. `par` looks every 250 ms at the time of all cores (GetSystemTimes) minus its own (GetProcessTimes) and
  leaves the other programs the cores they use; threads that have to rest look again every 10 ms, thread 0 always works. Less than 1.5 busy cores do not count: a computer nobody uses has them (virus scanner, the system writing this
  program's files). The first look is taken when the program starts and counts before the first long piece of work, at least 50 ms later. The program runs below normal priority, unless somebody chose another one.
- `GTASATOOL_THREADS=n` still asks for exactly n. The files are the same with any number (checked: texdb take of gta3, all threads and governed).
- Ryzen 5 5600, texdb take of gta3 (155 s of work): 20 s with all threads, 21 s governed, 23 s while others want 4 or 8 of the 12 threads; those keep 79 % of their speed.

## 151. `txd export --rows LIST`, `texdb take` without batches (2026-12-30)
- LIST: lines "TXD, tab, texture": only those pictures are written. SA_Patcher's map steps need some hundred of several thousand; writing the files took most of the time (29 s of 121 s -> 1 s).
- `take` prepared the dictionaries 64 at a time and every batch waited for its last large picture. The database keeps the pictures anyway, so all are prepared in one go.
