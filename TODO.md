# TODO: tools missing from GTASAtool

Anything I (Claude) miss while working goes here, with the date and what it was needed for. Remove an item when it is done.

- [ ] `GTASAtool txd list FILE.txd|IMG [NAME...]`: names, sizes, format, mip count of every texture, without writing PNGs.
      (2026-12-06: had to run `txd export` to see what is inside FRONTEN1/2/3.TXD.)
- [ ] `GTASAtool gxt list|dump|export FILE.gxt` (and import): tables, keys, text; PS2 8-bit and PS3 16-bit versions.
      (2026-12-06: checking which FE* menu keys a PS3 american.gxt holds needed hand-written Python.)
- [ ] EBOOT helpers as commands or scripts kept in the project: calls into an address range, users of a descriptor via the
      TOC (now private helper scripts, callsin.py and tocrefs.py).
- [ ] PS2 ELF (SLUS_209.46) support: symbol/string search and a page-table reader for the PS2 menu.
- [ ] MINFO.BIN: not used for now (DECISIONS 91). Builder kept outside the repo in a private folder (`minfo build|refresh`);
      the PS3 .obb index writer is in the same place (obb-idx). Bring either back only if the game needs them.
- [ ] COL conversion between any two platforms (PC, mobile/PS3, PS2: COL1/COL2/COL3 bodies, vehicle plugin) as a command and an Extract option (owner's request, 2026-12-06).
- [ ] IPL comparison between the games (PC text/binary, PS2, PS3/mobile): how the coordinates, rotations and ids changed, worked out mathematically (owner's request, 2026-12-06).
- [ ] PS2 writer: a real strip builder (unit strips make files about twice the size), 3 UV sets (the PS2 reader refuses them too), skin tail bytes, why the game uses float where the 16 bit form fits (1202 geometries), 0x87 vs 0x8B, a test in PCSX2.
