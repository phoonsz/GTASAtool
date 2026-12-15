# PS2 native DFF writer: findings so far (2026-12-06)

Goal: PC/mobile DFF -> PS2 native DFF (the reader is `model/ps2.rs`). Samples used (extracted from the owner's PS2
`MODELS/GTA3.IMG`): d_sign, d_sign01, bridge_1 (static, prelit), infernus (vehicle, 2 UV sets), swat (skinned ped).
No game files go into the repo; tests will use generated fixtures plus a roundtrip PS2 -> PC -> PS2 -> PC on local files.

## 0x510 native chunk
- Chunk body: struct chunk header (type 1, size S, lib 0x1803FFFF), platform u32 = 4, then one record per split:
  u32 size, u32 0, then `size` bytes of DMA chain. Next geometry-extension chunk after it (0x134 pipeline chunk, 16 bytes).
- Declared struct size S = (0x510 chunk size - 12) + 436 * splits. Checked on 17 geometries (exact in every one).
- A split's `size` may exceed the real data: 95/47 bytes of leftover garbage after the data end in the samples.

## Split layout (qword = 16 bytes)
- A tag area, then data blocks. Per batch: one REF tag (id 3, qwc, addr = data offset in qwords from split start, VIF words
  = STCYCL then UNPACK) followed by an empty CNT tag (id 1) per stream, and per batch a closing CNT tag (id 1, qwc 1) with
  the data qword `ITOP n` / `MSCAL 0` (first batch) or `MSCALF` (others) / FLUSH...; the last batch closes with a RET tag (id 6).
- STCYCL imm: low byte CL = number of VU memory slots per vertex (3 static prelit, 4 with normals / skin), high byte WL = 1.
- Streams, VU address in the UNPACK imm (0x8000 = no sign extension flag + address):
  0x6D/0x6C imm 8000 positions (V4-16 /1024, or /128 if prelit; V4-32 float), W holds the ADC "do not draw" bit 0x8000;
  0x65 8001 UV V2-16 /4096 (0x6D 8001 for two sets, 0x64 float); 0x6D C002 prelit colours (day,night as 16-bit lanes);
  0x6E 8002/8003 normals V4-8 /128; 0x6C 8003/8001/8004 skin weights, bone slot in the low 10 bits as (bone+1)*4.
  Address of normals/weights differs by variant (swat: normals 8002, weights 8003; infernus: normals 8003).
- Batches are 46..80 vertices (infernus 54, bridge 78, swat 46). Consecutive batches overlap by 2 vertices (the strip
  continues): block address advances by (num-2)/2 qwords while num counts the overlap. ITOP = num.
- Data area holds every batch's block of one stream together (positions of all batches, then UVs, ...).
- Block `num` is rounded so that the block fills whole qwords (V4-8: num multiple of 4 -> 224 bytes for 54 vertices).

## Status
Implemented in `model/ps2_write.rs` (DECISIONS 93); the plan below is what remains open.

## Plan
1. Strip builder: trivial valid output first (each triangle its own 3-vertex strip, first two ADC) then a greedy stripper.
2. Stream formats per geometry flags (static, prelit, normals, 2 UV, skinned, night colours) + pipeline chunk 0x134 values
   per variant (to learn from more samples: prelit+night props, 2dfx-only, vehicles with damage parts).
3. `Target::Ps2` in `prepare_for_target`, GUI button on, tests: generated fixture -> PS2 -> PC equals the source geometry.
4. Owner tests in PCSX2 (installed on this PC).

## Float pipeline and material ids (second pass)
See DECISIONS 94. Float split: one RET tag (qwc, 0, FLUSH, FLUSH) then inline words per batch: per stream NOP, STMODE 0, STCYCL 0x0104
(0x0105 with skin), UNPACK, data; then ITOP n, MSCALF (first batch) or MSCNT, NOPs for alignment, and the last batch ends FLUSH FLUSH.
Streams: 0x68 8000 positions, 0x64 8001 UVs (0x6C for two sets), 0x6E C002 colours, 0x6A 8003 normals (3 bytes each, padded to words).
