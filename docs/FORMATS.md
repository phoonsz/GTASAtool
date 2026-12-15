# Formats of the three versions (PC, PS2, PS3)

Observed on the owner's copies on 2026-12-05 (PS3: BLUS31584). Counts of versions come from a sample of about 60
files of each type per archive, not from every file.

## RenderWare version

Every sampled DFF and TXD of all three games has library id 0x1803FFFF (3.6.0.3). The versions differ in the
platform data inside the chunks, not in the RenderWare version.

## Per type

| Type | PC | PS2 | PS3 |
|---|---|---|---|
| DFF | standard geometry; skinned in player.img | PS2 native geometry; player.img sampled as standard skinned | mobile (WDGL) native; player.img and some cutscene models standard skinned |
| TXD | platform 8 / 9 (Direct3D) | platform 0x00325350 (`PS2\0`) | none in the IMGs: textures are in `texdb/<name>` |
| COL | mostly COL3, a few COL2 | COL2 | as PC |
| IPL | binary (`bnry`), 164 in gta3.img | binary, 221 in gta3.img | as PC |
| IFP | ANP3 | ANP3 (one ANPK in gta3.img) | ANP3 |

## Archives (VER2)

| Archive | PC | PS2 | PS3 |
|---|---|---|---|
| gta3.img | 16316 | 16243 | 13557 (PC's counts per type without the 2759 TXDs) |
| gta_int.img | 2484 | 2478 | 1967 |
| cutscene.img | 634 | 632 | 317 |
| player.img | 542 | 550 | 152 |

The PS2 folder also has `MODELS/GTA3_1.IMG` with the same counts per type as GTA3.IMG.

## PS3 specifics

- `models/MINFO.BIN`: model ids of the DFF entries of gta3, gta_int and cutscene (DECISIONS 64; the tool for it now lives outside this repo, see TODO.md).
- Models with night colours carry them as vertex attribute 6 and declare their sizes without it (DECISIONS 75).
- `models/grass` of PC and PS2 does not exist on PS3, and no run was seen opening `data/plants.dat`.

## How the tool judges an archive (`gtacore::identify`)

By its DFFs and TXDs: any PS2 data means PS2, mobile native models mean mobile / PS3, Direct3D TXDs mean PC;
conflicting signs are reported as mixed. PC format models without textures (PS3 player.img) and archives with only
COL, IFP or IPL are reported as "cannot tell". `GTASAtool img info ARCHIVE.img` prints the evidence.

## Open questions

- Importing the whole PS2 gta3.img into PS3 crashes at the end of loading; the file at fault is not known.
- Binary IPLs differ in count between PS2 and PC and are not converted.
