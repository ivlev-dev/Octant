# `.octant` container format (v5, universal)

Status: the shipped format is `format_version = 5` with `term_schema = 8`
(`Universal`). Format v5 keeps the v4 128-byte header, 128-byte section
records and bank layouts byte-for-byte, adds a required chunked SHA-256
integrity tree (`CHUNK_SIZE = 4 MiB`, 32-byte chunk digests and a
domain-separated root in `payload_sha256`), and rejects every legacy
version v1..v4. A container has a 128-byte header, 128-byte section records
and exactly one layout per section:

- `bank_kind = 1` (**analytical**): a 192-byte `OCTBANK4` bank
  (`bank_version = 4`) for trigonometric series (VSOP87, ELP2000-82B,
  VSOP2013/VSOP2010, TOP2013/TOP2010). Its flags, planes and payload layout are
  identical to the former schema-6 revision 3; only the magic
  (`OCTBANK4`), bank version (`4`), section record and `term_schema` changed.
- `bank_kind = 2` (**numerical**): a 256-byte `OCTNUM4` bank
  (`bank_version = 4`) holding SPK-style numerical ephemerides: Chebyshev
  segments (SPK types 2/3/14/20), tabular Lagrange/Hermite histories
  (8/9/12/13/18/19-expanded), MDA (1/21), Kepler (5) and elements (15/17).
  Converted JPL DE and other SPK kernels use this bank kind.

Older containers are rejected: v1..v4, old term schemas and `OCTBANK3` /
`OCTCHEB1` fail with `DataError::UnsupportedVersion { found, supported: 5 }`,
`DataError::UnsupportedTermSchema`, `DataError::UnsupportedBankVersion` or
`DataError::UnsupportedNumericEncoding`. There is no legacy fallback reader
and no dual-reader for v4.

The container is a self-describing, little-endian, memory-map-friendly binary
file. One file represents one theory or ephemeris family and contains many
sections. A section identifies one series/bank by the key
`(body_id, target, center, frame_scheme, frame_id, coordinate, series_id, alpha)`.
All multi-byte values are little-endian. Scalar decoders use `from_le_bytes` on
byte slices; the only pointer casts are the three checked zero-copy helpers
`F64Array::as_slice`, `I16Array::as_slice` and `U16Array::as_slice` in
`octant-data/src/container.rs`, which require native little-endian, whole
elements and alignment and otherwise return `None` (the caller falls back to
`from_le_bytes`). Those three helpers plus `octant-data/src/mmap.rs` and
`octant-series/src/sincos/x86.rs` are the complete crate `unsafe` inventory
(three files, five `#[allow(unsafe_code)]` attributes). The `xtask` build tool
has a separate audited `#[allow(unsafe_code)]` in `xtask/src/spk/mmap.rs`.

## 1. Header (128 bytes)

| Offset | Size | Field | Value / meaning |
|---:|---:|---|---|
| 0 | 8 | `magic` | `OCTANT\0\0` |
| 8 | 2 | `format_version` | `5` |
| 10 | 2 | `header_len` | `128` |
| 12 | 4 | `endianness` | `0x01020304` |
| 16 | 4 | `flags` | bit 0 metadata present, bit 1 index present, bit 2 `CHUNKED_SHA256` (required); other bits zero |
| 20 | 2 | `theory_id` | informational (not enforced by the generic parser) |
| 22 | 2 | reserved | zero |
| 24 | 8 | `total_len` | complete file length, multiple of 64 |
| 32 | 8 | `section_table_offset` | `128` |
| 40 | 8 | `section_table_len` | `128 * section_count` |
| 48 | 4 | `section_count` | `> 0` |
| 52 | 4 | reserved | zero |
| 56 | 32 | `payload_sha256` | root SHA-256 over the chunk-digest table (§1.1) |
| 88 | 8 | `metadata_offset` | absolute; `0` if absent |
| 96 | 8 | `metadata_len` | `0` if absent |
| 104 | 8 | `index_offset` | absolute; `0` if absent (`OCTIDX1`) |
| 112 | 8 | `index_len` | `0` if absent |
| 120 | 8 | `chunk_table_offset` | absolute start of the chunk digest table (§1.1) |

Invariants:

- `header_len == 128`, `section_table_offset == 128`,
  `section_table_len == 128 * section_count`, `section_count > 0`;
- `total_len == bytes.len()`, `total_len % 64 == 0`; any other
  `format_version` is rejected with `UnsupportedVersion { found, supported: 5 }`;
- `flags` has bit 2 (`CHUNKED_SHA256`) set and no unknown bits; bit 0/1 agree
  with metadata/index lengths;
- `chunk_table_offset % 64 == 0`, `128 < chunk_table_offset <= total_len`;
  `hashed_len = chunk_table_offset - 128`, `chunk_count = ceil(hashed_len /
  CHUNK_SIZE) > 0`, and `total_len == align64(chunk_table_offset +
  32 * chunk_count)`; trailing alignment padding is zero and `< 64` bytes;
- `(metadata_offset == 0) == (metadata_len == 0)`, the same rule for the index,
  and both flags in `flags` agree with the lengths;
- metadata and index regions are 8-byte aligned, start after the section table
  and end at or before `chunk_table_offset` (they are inside the hashed
  content); they must not overlap each other;
- every section bank is 64-byte aligned and lies inside the content
  `bytes[128..chunk_table_offset)`; the chunk table is followed only by zero
  padding to the 64-byte boundary;
- `payload_sha256` is the root over the chunk digests of the content (section
  table, banks, metadata and index), not a plain SHA-256 of `bytes[128..]`.
  The external `SHA256SUMS` covers the whole file.

### 1.1 Chunked SHA-256 integrity (`CHUNKED_SHA256`)

`CHUNK_SIZE = 4 MiB` (`4 194 304` bytes), `CHUNK_DIGEST_LEN = 32` bytes.

- **Content:** `bytes[128..chunk_table_offset)`, length `hashed_len > 0`.
- **Chunks:** content is split into `chunk_count = ceil(hashed_len / CHUNK_SIZE)`
  consecutive chunks; every chunk except the last is exactly `CHUNK_SIZE` bytes.
- **Chunk table:** at `chunk_table_offset` immediately after the content,
  `chunk_count × 32` bytes: the standard SHA-256 digest of each chunk in order.
  It is followed by zero padding to `total_len =
  align64(chunk_table_offset + 32 * chunk_count)`.
- **Root digest (`payload_sha256`):** standard SHA-256 of the byte string
  `b"OCTANT-V5-CHUNKED-SHA256"` (24 bytes, no NUL) ‖ `u64 LE CHUNK_SIZE` ‖
  `u64 LE hashed_len` ‖ `u64 LE chunk_count` ‖ every 32-byte chunk digest in
  order.
- **Validation:** `Container::parse` always validates the header, chunk table
  placement/size, trailing zero padding, structural layout and offsets inside
  the content (metadata/index and every bank must end at or before
  `chunk_table_offset`). With `Verify::Payload` it recomputes every chunk digest
  (chunks are hashed in parallel on rayon when `std` + `parallel` and
  `chunk_count > 1`), compares each against the table in chunk order and then
  checks the root; any chunk or root mismatch is
  `DataError::ChecksumMismatch { expected, actual }`. With `std` + `parallel`
  `Verify::Payload` also overlaps hashing with structural validation on the
  same pool, and a structural error still wins over `ChecksumMismatch`;
  error selection stays deterministic. Chunk verification allocates only on
  the multi-chunk parallel path (a `Vec` of per-chunk digests); the sequential
  path (all `no_std`, default `std`, single-chunk and fuzz inputs) is
  allocation-free. `Verify::HeaderOnly` never hashes; `Container::verify_payload()`
  runs the same check later.
- **Why v5:** the single whole-payload SHA-256 was sequential and could not use
  multiple cores on multi-GB containers. Content bytes of every bank are
  unchanged from v4; only the header integrity fields/flag, chunk table and
  trailing alignment are new. A v4 container is not accepted; use
  `cargo xtask spk rewrap-v5 --in <v4.octant> --out <v5.octant>` for a
  streaming lossless v4→v5 rewrap (verifies the old v4 payload SHA-256 and
  copies the content byte-for-byte).

## 2. Section table (128 bytes per section)

| Offset | Size | Field |
|---:|---:|---|
| 0 | 2 | `body_id` (`0..=12`; `0` only for a generic numerical NAIF target) |
| 2 | 1 | `frame_scheme` (`0` Octant legacy frame id, `1` NAIF frame id) |
| 3 | 1 | `coordinate_system` (`1` XYZ, `2` LBR, `3` elements) |
| 4 | 2 | `units` (`1` AU+rad, `2` AU+rad+dimensionless, `3` km+rad, `4` arcsec+km) |
| 6 | 1 | `time_scale` (`1` TDB, `2` TT, `3` UTC) |
| 7 | 1 | `kind` (`1..=3` analytical; `4` Chebyshev, `5` Tabular, `6` MDA, `7` Kepler, `8` Elements) |
| 8 | 2 | `term_schema` (`8` Universal) |
| 10 | 1 | `bank_kind` (`1` analytical `OCTBANK4`, `2` numerical `OCTNUM4`) |
| 11 | 1 | `coordinate` (1-based component index within `coordinate_system`) |
| 12 | 4 | `frame_id: i32` (Octant id for schema 0, NAIF id for scheme 1) |
| 16 | 8 | `validity_start: f64` (JD in `time_scale`) |
| 24 | 8 | `validity_end: f64` |
| 32 | 8 | `term_offset: u64` (absolute, 64-byte aligned) |
| 40 | 8 | `term_len: u64` (bank length, multiple of 64) |
| 48 | 8 | `term_count: u64` (terms for analytical, records for numerical) |
| 56 | 4 | `target: i32` (NAIF target; `0` for analytical) |
| 60 | 4 | `center: i32` (NAIF center; `0` for analytical) |
| 64 | 4 | `series_id: u32` (series index within one body/pair) |
| 68 | 2 | `bank_mode: u16` (analytical `1..=3`; numerical = encoding `1..=7`) |
| 70 | 1 | `alpha` (`t_power` `0..=20`; `0` for numerical) |
| 71 | 1 | `time_unit` (`1` Julian millennium, `2` Julian century, `3` TDB seconds past J2000) |
| 72 | 4 | `flags` (bit 0 canonical `body_id` alias for `target`; bit 1 `preferred`; rest zero) |
| 76 | 4 | reserved | zero |
| 80 | 1 | `arg_count` (`0..=17`) |
| 81 | 1 | `coef_count` (`0..=6`) |
| 82 | 1 | `arg_set` (`0` custom, `1..=6` catalogues) |
| 83 | 1 | `param_set` (`0..=6`) |
| 84 | 17 | `arg_ids: [u8; 17]` |
| 101 | 1 | `arg_max_power` (`0..=4`) |
| 102 | 1 | `cal_kind` (`0` none, `1` ELP82B main) |
| 103 | 1 | `cal_count` (`0..=8`) |
| 104 | 1 | `has_period` (`0`/`1`) |
| 105 | 8 | `cal_param_ids: [u8; 8]` |
| 113 | 15 | reserved | zero |

Rules:

- `body_id <= 12`; `frame_scheme` is `0` or `1` (for scheme `0` the legacy
  `frame_id` must be one of the known Octant frames `1..=5`; for scheme `1` it
  must be non-zero). Enumerated identifiers must be known values.
- `term_size` no longer exists: `term_offset`/`term_len` are mandatory and
  aligned to 64 bytes; `term_count > 0`; `term_offset + term_len` lies inside
  the payload and section ranges are disjoint and non-decreasing.
- `validity_start`/`validity_end` are finite and `start <= end`; `alpha <= 20`.
- Sections are sorted by the strictly increasing key
  `(body_id, target, center, frame_scheme, frame_id, coordinate, series_id, alpha)`;
  the full key is available as `Section::key()` and `Container::find_key`.
- **Analytical** sections must have `body_id != 0`, `target = center = 0`,
  `frame_scheme = 0`, `time_unit` 1 or 2, `kind` 2 (sine/linear) or 3
  (multi-argument cosine), `bank_mode` 1..=3 and `arg_count`/`coef_count`/... as
  described below. Analytical sections of one body must agree on frame scheme,
  frame id, coordinate system, units, time scale and validity window (they may
  mix series, bank modes, counts and kinds).
- **Numerical** sections must have `coordinate_system = 1` (XYZ),
  `coordinate = 1` (the bank holds the full XYZ/state vector),
  `alpha = 0`, `time_unit = 3` (TDB seconds past J2000), `bank_mode = encoding`
  (`1..=7`), a numerical `kind` matching the encoding, and every analytical
  extension field (`arg_*`, `coef_*`, `cal_*`, `param_set`, `arg_ids`,
  `cal_param_ids`, `has_period`) zero/empty. `target != center` and both are
  arbitrary `i32` (negative spacecraft ids are allowed). Multiple banks per
  `(target, center)` are allowed; validity windows may differ or overlap.
- `series_id` identifies independent series. Numeric containers assign
  `series_id = 0, 1, …` per `(body_id, target, center)` (e.g. a comet expanded
  into several banks). `preferred` (bit 1) wins bank selection, then higher
  `priority` (numeric bank header), then higher `series_id`.

Argument and calibration identifiers (first `arg_count`/`cal_count` entries are
used, the rest zero, no duplicates):

| ID | Argument | ID | Argument |
|---:|---|---:|---|
| 0 | `D` | 10 | Uranus mean longitude |
| 1 | `l'` (`lp`) | 11 | Neptune mean longitude |
| 2 | `l` | 12 | `ζ` (`zeta`) |
| 3 | `F` | 13 | Vesta mean longitude |
| 4 | Mercury | 14 | Iris mean longitude |
| 5 | Venus | 15 | Bamberga mean longitude |
| 6 | Earth–Moon barycentre | 16 | Ceres mean longitude |
| 7 | Mars | 17 | Pallas mean longitude |
| 8 | Jupiter | 18 | Jupiter–Saturn beat frequency `μ` |
| 9 | Saturn | | |

Calibration partials: `0 DELNU, 1 DELNP, 2 DELG, 3 DELE, 4 DELEP`.
`cal_count > 0` requires `cal_kind != 0`; `cal_count == 0` requires
`cal_kind == 0`.

Identifiers:

| Field | Values |
|---|---|
| `kind` | analytical 1 cosine, 2 sine/linear, 3 multi-argument cosine; numeric 4 Chebyshev, 5 Tabular, 6 MDA, 7 Kepler, 8 Elements |
| `bank_kind` | 1 analytical, 2 numerical |
| `time_unit` | 1 millennium, 2 century, 3 TDB seconds past J2000 |
| `bank_mode` | analytical 1 linear-shared, 2 linear-per-term, 3 multi-argument; numerical 1..=7 encoding |
| `arg_set` | 0 custom, 1 ELP82B, 2 ELP/MPP02, 3 VSOP2013, 4 VSOP2010, 5 TOP2013, 6 TOP2010 |
| `param_set` | 0 default, 1 ELP82B DE200, 2..4 ELP/MPP02, 5 INPOP10a, 6 DE405 masses |
| legacy `frame_id` (scheme 0) | 1 heliocentric ecliptic J2000, 2 heliocentric ecliptic of date, 3 barycentric ecliptic J2000, 4 geocentric ecliptic J2000, 5 ICRF/J2000 equatorial |

Runtime numerical frame: `frame_scheme = 0`, `frame_id = 5`
(ICRF/J2000 equatorial), `units = 3` (km + rad), `time_scale = 1` (TDB).
`octant-spk` rejects any other numerical frame/units/coordinate/time scale at
construction with `EvalError::UnsupportedFrame` or the corresponding typed
`DataError`.

## 3. Analytical bank `OCTBANK4` (`bank_kind = 1`)

`term_len` bytes at `term_offset`; header 192 bytes. The layout, flags, planes
and alignment are identical to schema-6 revision 3; only the magic and version
differ (`OCTBANK4`, `bank_version = 4` at offset 144, reserved bytes zero,
`bank_len % 64 == 0`).

| Offset | Size | Field |
|---:|---:|---|
| 0 | 8 | magic `OCTBANK4` |
| 8 | 8 | flags (`BANK_FLAGS_KNOWN = 0x1FFF`) |
| 16 | 8 | `count == term_count` |
| 24 | 8 | `args_off` (absolute; `0` = no shared table) |
| 32 | 8 | `args_count` (`0` = no shared table; otherwise `1..=65 536`) |
| 40 | 8 | `s_off` |
| 48 | 8 | `c_off` |
| 56 | 8 | `idx_off` (`u16 × count`; `0` = no index) |
| 64 | 8 | `phi0_off` (per-term; `0` = shared table) |
| 72 | 8 | `phi1_off` (per-term) |
| 80 | 8 | `a_off` (multi-argument `A`) |
| 88 | 8 | `b_off` (multi-argument `B`/phase) |
| 96 | 8 | `m_off` (`i16 × arg_count × count`) |
| 104 | 8 | `coef_off` (`f64 × coef_count × count`) |
| 112 | 8 | `cal_b_off` |
| 120 | 8 | `cal_partials_off` (`f64 × cal_count × count`) |
| 128 | 8 | `period_off` |
| 136 | 8 | `bank_len == term_len` |
| 144 | 2 | `bank_version = 4` |
| 146 | 46 | reserved (zero) |

Flags: bit 0 `LINEAR`, bit 1 `MULTI_ARG`, bit 2 `SHARED_TABLE`, bit 3
`PER_TERM_PHI`, bit 4 `HAS_COEFS`, bit 5 `HAS_CAL`, bit 6 `HAS_PERIOD`, bit 7
`ZERO_S`, bit 8 `ZERO_C`, bit 9 `ZERO_A`, bit 10 `ZERO_B`, bit 11 `ZERO_CAL_B`,
bit 12 `INTERLEAVED_SC`; bits 13..63 zero. Exactly one of `LINEAR`/`MULTI_ARG`
is set. `bank_mode`: `1` = `LINEAR|SHARED_TABLE`, `2` = `LINEAR|PER_TERM_PHI`,
`3` = `MULTI_ARG`.

Contribution of a **linear** term `i` (multiplied by `T^alpha`):

```text
F_i = phi0_k + phi1_k * T        (shared table, k = index_i)
F_i = phi0_i + phi1_i * T        (per-term phases)
value_i = S_i * sin(F_i) + C_i * cos(F_i)
```

Contribution of a **multi-argument** term `i`:

```text
F_i = B_i + Σ_j m_ij * arg_j(T)
A_eff = A_i + cal.b_i + Σ_k partials_ik * Δ_k
value_i = T^alpha * A_eff * sin_or_cos(F_i)
```

`kind = 2` is sine/linear, `kind = 3` multi-argument cosine.

- **Linear:** `kind = 2`. Either `S`/`C` are present or their `ZERO_*` flag sets
  offset `0` and removes the bytes. Both may be zero (fully zero section is
  structurally valid). When both are present they normally occupy two separate
  SoA planes; a shared linear bank may instead set `INTERLEAVED_SC`
  (`LINEAR|SHARED_TABLE`, both zero flags clear), storing one contiguous pair
  plane `[S_0, C_0, S_1, C_1, ...]` (`2 * count` `f64`, 16 B/term) at `s_off`
  with `c_off = 0`. Multi-argument flags and planes are absent/zero.
- **Multi-argument:** `kind` 2 or 3, `m_off` present, `arg_count >= 1`;
  shared/per-term/interleaved/linear-zero flags are clear. `HAS_COEFS` iff
  `coef_count > 0`, `HAS_CAL` iff `cal_count > 0`, `HAS_PERIOD` iff
  `has_period`. `A` and `B` are zeroable via `ZERO_A`/`ZERO_B`; with `HAS_CAL`,
  `ZERO_CAL_B` makes the bias plane a logical zero while `cal_partials_off`
  stays present and partials still apply.

**Zero planes.** An all-zero plane sets its `ZERO_*` flag, stores offset `0`
and no bytes; it is not scanned and does not enter overlap checks, while the
view reports the logical length and yields `0.0`. The parser enforces
flag/offset consistency (set flag ⇒ offset `0`; clear flag ⇒ non-zero offset
with an in-bank plane). Fully zero sections are structurally valid. All present
`f64` planes must be finite.

**Shared argument table.** `args_off` is an absolute, 8-aligned offset inside
the bank after the 192-byte header, pointing at `phi0[0..n]` then
`phi1[0..n]` (`16 * n` bytes). `args_count` is in `1..=65_536` (`0` is
corrupt, larger is `DataError::BadSharedArgumentCount { found }`). The index
plane at `idx_off` stores `count` little-endian `u16` values, each
`< args_count`. The table is **per body**, owned by the first linear-shared
section of that body in table order; every other linear-shared section of the
same body must reference the exact same `(args_off, args_count)`.

**Planes and alignment.** Plane offsets are bank-relative, 8-aligned and
`>= 192`; the writer aligns them to 64 bytes. Planes must not overlap; each
plane size follows from the counts (`m` is `i16`, `coefs`/`partials` are
`f64`, layout `m[j*count + i]` / `coefs[j*count + i]`). The bank is padded to a
64-byte boundary with fewer than 64 zero bytes; non-zero padding is rejected.
There is no per-bank checksum: the outer v5 chunk tree (`payload_sha256`
root over all 4 MiB chunk digests) covers the whole payload.

Typed views: `Section::schema6_bank()` → `Schema6Bank` →
`Schema6View::{Linear(LinearView), MultiArg(MultiArgView)}`,
`Section::terms_view()`. `F64Array` supports contiguous, zero (`is_zero()`,
logical `len`/`get`/`iter`, `as_slice() == None`, empty bytes) and strided
(interleaved pair-plane component, `as_slice() == None`, `as_bytes()` is the
backing pair plane) layouts. `U16Array`/`U16Iter` are the zero-copy `u16`
indices (`U32Array`/`U32Iter` no longer exist).

## 4. Numerical bank `OCTNUM4` (`bank_kind = 2`)

`term_len` bytes at `term_offset`; fixed 256-byte header followed by regions.
All offsets inside the bank are **bank-relative** except the region placement
itself (busy regions must lie after the 256-byte header; all gaps/padding and
the trailing bank padding are zero, and the bank ends on a 64-byte boundary so
the trailing padding is shorter than 64 bytes). Region starts for `data_off`,
`descriptor_off`, `time_tags_off` and `aux_off` stay 64-byte aligned; `data_off`
is the start of the coefficient/state region (SoA planes remain 64-aligned).
Fixed-stride coefficient records (encodings 1, 3 and 5) start at `data_off`
(64-aligned), are `record_stride` bytes apart and only need 8-byte alignment
per record: the compact writer stores the exact payload (`record_stride ==
required_bytes`, a multiple of 8) with no per-record padding. Legacy 64-byte-
padded banks (`record_stride > required_bytes`, still a multiple of 8) remain
accepted; every byte of each record tail `[required_bytes..record_stride)` must
be zero. `record_stride` itself must be non-zero, a multiple of 8 and at least
the required payload size.

| Offset | Size | Field |
|---:|---:|---|---|
| 0 | 8 | magic `OCTNUM4\0` |
| 8 | 2 | `bank_version = 4` |
| 10 | 2 | `header_len = 256` |
| 12 | 2 | `bank_kind = 2` |
| 14 | 2 | `encoding` (`1..=7`) |
| 16 | 4 | `flags` |
| 20 | 4 | `target: i32` |
| 24 | 4 | `center: i32` |
| 28 | 4 | `priority: u32` |
| 32 | 8 | `bank_len` (multiple of 64, equals `term_len`) |
| 40 | 8 | `record_count` (equals section `term_count`, `> 0`) |
| 48 | 8 | `data_off` (64-aligned, `0` if unused) |
| 56 | 8 | `data_len` |
| 64 | 8 | `grid_init_sec: f64` |
| 72 | 8 | `grid_step_sec: f64` |
| 80 | 8 | `grid_inv_step_sec: f64` |
| 88 | 2 | `pos_coeffs` |
| 90 | 2 | `vel_coeffs` |
| 92 | 2 | `component_count` |
| 94 | 2 | `degree_or_window` |
| 96 | 4 | `record_stride` (bytes) |
| 100 | 4 | `descriptor_stride` (`0` or `32`) |
| 104 | 8 | `descriptor_off` (64-aligned) |
| 112 | 8 | `time_tags_off` (64-aligned) |
| 120 | 8 | `index_off` (8-aligned; optional block index) |
| 128 | 8 | `index_len` |
| 136 | 8 | `aux_off` (8-aligned; elements parameters) |
| 144 | 8 | `gm_km3_s2: f64` |
| 152 | 8 | `dscale: f64` |
| 160 | 8 | `tscale: f64` |
| 168 | 88 | reserved (zero) |

Header invariants: `target != center`; `target`/`center` equal the section
fields; `section.bank_mode == encoding` and `section.kind` matches the
encoding's `SeriesKind`; `record_count == section.term_count`; finite header
`f64`s; `target != center`. Flags (`NUMERIC_FLAGS_KNOWN = 0x1FF`):

| bit | name | meaning |
|---:|---|---|
| 0 | `UNIFORM_GRID` | uniform grid `grid_init_sec`/`grid_step_sec` |
| 1 | `STORED_VELOCITY` | explicit velocity coefficients |
| 2 | `DERIVED_VELOCITY` | velocity is the derivative of position |
| 3 | `LAGRANGE` | tabular Lagrange interpolation |
| 4 | `SPLIT_HERMITE` | split 12-component Hermite tabular bank |
| 5 | `VELOCITY_ONLY` | encoding 3 stores velocity Chebyshev only |
| 6 | `HAS_BLOCK_INDEX` | optional block-maximum index present |
| 7 | `NORMALIZED_KM` | encoding 3 scales already normalised in km |
| 8 | `LAGRANGE18` | SPKR18/SPKR19 boundary-truncated window semantics |

Encoding map and validation:

1. **`ChebUniformFixed`** (SPK type 2/3, encoding 1) — `UNIFORM_GRID` plus
   exactly one of `STORED_VELOCITY`/`DERIVED_VELOCITY`; `component_count = 3`;
   `pos_coeffs = k` in `1..=64`; `vel_coeffs = 0` (derived) or `k` (stored);
   `record_stride = 3*k*8 + (stored?3*k*8:0)` (compact exact payload; legacy
   `align64` with zero tail accepted); `data_off` points at `record_count`
   fixed records `[x[0..k], y[0..k], z[0..k]]` (+ `[vx,vy,vz]` when stored),
   zero tail to stride (none for compact banks). Record `i` covers
   `[grid_init + i*step, grid_init + (i+1)*step)`. Evaluation uses
   `x = (et - mid)/radius`, `mid = init + (i+0.5)*step`, `radius = step/2`;
   derived velocity is the Chebyshev derivative divided by `radius`. O(1)
   record lookup. No descriptors/tags/index/aux.
2. **`ChebTable`** (SPK type 14, encoding 2) — flags only optional
   `HAS_BLOCK_INDEX`; `descriptor_stride = 32`, `descriptor_off` points at
   `record_count` sorted non-overlapping 32-byte descriptors:
   `midpoint_sec f64`, `radius_sec f64 > 0`, `coeff_off u64` (bank-relative,
   64-aligned), `pos_count u16`, `vel_count u16`, `flags u8` (bit 0 stored
   velocity), reserved[3] zero. Coefficient records are `[x][y][z]`
   (+ `[vx][vy][vz]` if stored), each aligned to 64 bytes with zero tail. The
   optional block index (`index_len = ceil(record_count/64)*8`, 8-aligned) holds
   the maximum end epoch of each 64-record block. `data_off/data_len/time_tags_off/aux_off`
   are zero.
3. **`ChebVelocity`** (SPK type 20, encoding 3) — `UNIFORM_GRID |
   VELOCITY_ONLY` (+ optional `NORMALIZED_KM`); `pos_coeffs = k` (velocity
   coefficients, `1..=64`), `vel_coeffs = 0`, `component_count = 3`,
   `record_stride = 3*(k+1)*8` (compact exact payload; legacy `align64` with
   zero tail accepted). Record per component is
   `[v[0..k], pos_mid]`; `dscale`/`tscale` are positive unless
   `NORMALIZED_KM`. Position is `pos_mid + integral(velocity)`, velocity is
   `Cheb(v) * scales`.
4. **`Tabular`** (SPK types 8/9/12/13/18 and type 19 expanded, encoding 4) —
   flags subset of `LAGRANGE | LAGRANGE18 | SPLIT_HERMITE | STORED_VELOCITY |
   UNIFORM_GRID | HAS_BLOCK_INDEX`. `component_count` is 6 (positions and
   velocities, or positions derivatives for Hermite) or 12 (type 18/19 subtype 0
   split Hermite: `pos[3], pos_vel[3], vel[3], vel_deriv[3]`;
   `SPLIT_HERMITE` requires 12; `LAGRANGE` and `SPLIT_HERMITE` are mutually
   exclusive; `LAGRANGE18` requires non-uniform grid and no split Hermite and
   6 components). `degree_or_window`: Lagrange degree `d` (`1..=64`, window
   `d+1`) or Hermite window (`2..=128`); `record_count >= window`. Time base is
   either the uniform grid or `time_tags_off` with `record_count` strictly
   ascending finite tags. Optional block index holds the maximum epoch/tag of
   each 64-record block. State planes are SoA with `plane_size =
   align64(record_count*8)`: plane `c` lives at `data_off + c*plane_size` and
   holds component `c` over all records (x,y,z,vx,vy,vz order; 12-component
   order for split Hermite). Evaluation follows SPICE `SPKE08/09/12/13/18/19`
   and `SPKR08/09/12/13/18/19` window/truncation semantics; `LAGRANGE18` selects
   the SPKR18/19 boundary-truncated window placement (set on type 18/19
   subtypes 1; also used on type 19 subtype 2 plain Hermite). Type 19 is
   expanded by the converter into separate banks.
5. **`MDA`** (SPK types 1/21, encoding 5) — flags must be zero;
   `degree_or_window = DLSIZE`; `record_stride = DLSIZE*8` (compact exact
   payload; legacy `align64` with zero tail accepted); `data_off` points at
   `record_count` records of `DLSIZE` raw finite `f64` values;
   `time_tags_off` (64-aligned, zero gap after the records) holds
   `record_count` strictly ascending finite final epochs; no descriptor/aux/index.
   Evaluator ports SPICE `SPKE01/SPKE21`.
6. **`Kepler`** (SPK type 5, encoding 6) — flags `UNIFORM_GRID` and/or
   `HAS_BLOCK_INDEX` only; `component_count = 6` (positions+velocities SoA
   planes like tabular); `gm_km3_s2 > 0`; uniform grid or ascending time tags;
   optional block index. Evaluator ports SPICE `SPKE05` two-state two-body
   propagation with cosine weighting.
7. **`Elements`** (SPK types 15/17, encoding 7) — flags must be zero;
   `component_count = 17` (type 15 precessing conic) or `12` (type 17
   equinoctial); `record_count = 1`; `aux_off` points at
   `component_count` finite `f64` parameters; all other regions absent. Needs
   `sin`/`cos`/`sqrt`/`cbrt`: available with `std` (or feature `libm`); without
   either the evaluator returns `EvalError::UnsupportedEncoding { encoding: 7 }`.
   Evaluator ports SPICE `SPKE15/SPKE17`.

Unsupported SPK types are rejected by the converter with a typed
`UnsupportedSpkType` message: 4, 6, 7, 10 (TLE/SGP4), 16 and unknown types.
Encodings 1..=6 evaluate without `libm`.

## 5. Optional container index `OCTIDX1`

The index blob is referenced by header `index_offset`/`index_len` and header
flag bit 1; it lies inside the hashed content and is covered by the v5 chunk
tree. Layout:

- 64-byte header: `OCTIDX1\0` magic (8), version `1` (u16 at 8), header length
  `64` (u16 at 10), reserved 0 (u32 at 12), `pair_count` (u32 at 16),
  `edge_count` (u32 at 20), `pairs_offset u64` (24), `pairs_len u64` (32),
  `edges_offset u64` (40), `edges_len u64` (48), reserved zero (u64 at 56).
- `pair_count` × 32-byte pair entries: `target i32`, `center i32`,
  `section_start u32`, `section_count u32`, `edge_start u32`, `edge_count u32`,
  `reserved u64 = 0`. Pairs are sorted strictly ascending by `(target, center)`
  and reference a contiguous, non-empty run of sections with matching
  target/center.
- `edge_count` × 16-byte edge entries: `target i32`, `center i32`,
  `pair_index u32`, `reserved u32 = 0`. Edges reference a valid pair entry with
  matching target/center.

All offsets inside the index are relative to the index start and 8-aligned when
non-empty; out-of-range/overlapping tables, nonzero padding or malformed
references are rejected with `DataError::CorruptIndex`/`InvalidIndex`. The index
gives O(log pairs) interval lookup for containers with many banks per pair
(e.g. tens of thousands of small-bank spacecraft histories). `Container::index()`
returns `Option<ContainerIndex>`, `Section::find_key`/`sections_for_pair` remain
available.

## 6. Metadata and converter provenance

The optional metadata blob is opaque bytes to `octant-data`
(`Container::metadata()` returns `Option<&[u8]>`). `xtask spk convert` writes a
compact UTF-8 JSON blob containing: format/generator/container/format_version/
term_schema/theory_id/bank_magic/bank_version, canonical frame (`frame_scheme`,
`frame_id`), units/time scale, `input_segments`, `skipped_segments`, `sources`
(name, bytes, SHA-256 of each input SPK), `skipped` segments (target, center,
frame_id), and per-bank `body_id`, `series_id`, `target`, `center`, `encoding`,
`kind`, `priority`, `records`, `spk_type`/`spk_types` and
`original_frame`/`original_frames`, `validity_start_jd`/`validity_end_jd`,
`term_offset`/`term_len`. The metadata is provenance only; the evaluator never
requires it. Analytical containers do not currently write metadata; their
`manifest.toml` is the provenance and inspection aid.

## 7. SPK conversion, frames and provenance

`cargo xtask spk convert --raw <spk|dir>... --out <file.octant>` (alias
`cargo xtask jpl convert`) streams one or more DAF/SPK files into a v5 numerics
container; `cargo xtask spk rewrap-v5 --in <v4.octant> --out <v5.octant>`
losslessly rewraps an existing v4 container:

- DAF/SPK reader supports little- and big-endian files (`ND=2, NI=6`), SPK types
  1, 2, 3, 5, 8, 9, 12, 13, 14, 15, 17, 18, 19, 20, 21; mixed types in one
  kernel are supported; type 19 is expanded into separate banks; types
  4/6/7/10/16/unknown return `UnsupportedSpkType`.
- Pass 1 reads the DAF summary directory and plans banks without loading the
  whole file; pass 2 streams forced coefficients/records into the output.
  Inputs are mmap'ed read-only. Records/banks are merged by `(target, center)`
  for compatible layouts/uniform grids (`BTreeMap`, O(n log n)), with later
  inputs having higher priority; overlap resolution follows SPICE kernel
  precedence and half-open record intervals (equal adjacent endpoints allowed).
  Output is written to a temporary file with incremental chunked SHA-256
  (per 4 MiB chunk, SHA-NI via pinned `sha2 = "=0.10.9"`) and atomically
  renamed; the streaming `PayloadWriter` hashes each 4 MiB chunk in one pass
  while writing (no extra pass), then appends the chunk table, zero padding and
  root digest. Input SHA-256 is computed in background scoped threads. RAM is
  O(banks + small buffers), independent of the multi-GB input size. DE441
  (v5 container with the same 3 130 220 992 B content as the v4 compact
  layout, plus 747 chunks × 32 B + padding = +23 936 B, 16 sections; 3 374 421 632 B
  in the earlier 64-byte-padded layout) converts with MaxRSS ~3.26 GB
  (including mapped input pages). With SHA-NI and chunked hashing the `spk
  convert` command now takes 6.318 s for DE441 (from 44.414 s, 7.03×),
  0.290 s for DE440 (1.832 → 0.290 s, 6.32×) and 0.129 s for DE440s
  (0.691 → 0.129 s, 5.35×); `rewrap-v5` takes 9.04 s for DE441 and less for the
  smaller kernels (see `benchmarks.md`).
- Frames accepted: NAIF `1` (identity), `17` ECLIPJ2000 (X rotation
  `84 381.448″`), `1 900 017` ECLIPJ2000_DE405 (X rotation `84 381.412″`) and
  user `--fixed-frame ID:identity|rotx|roty|rotz:ARCSEC`; rotations are applied
  to coefficients/states (for type 17 the pole RA/Dec is rotated); MDA with a
  non-identity rotation is rejected with `UnsupportedFrameRotation`. Dynamic or
  body-fixed frames (e.g. `10014`, `10081`, `-76000`) are rejected with typed
  `UnsupportedDynamicFrame` unless `--skip-unsupported-frames` is passed (the
  skipped segments are recorded in metadata).
- Output sections use the canonical frame `frame_scheme = 0`, `frame_id = 5`
  (ICRF/J2000 equatorial), XYZ, km/km/s, TDB seconds past J2000, and
  `body_id = 0` for generic targets without a canonical Octant body id.

## 8. Validation

`Container::parse(bytes, verify)` validates, in order:

1. minimum length 128, magic, `format_version = 5`, endianness marker,
   `header_len = 128`, header flags (bit 2 `CHUNKED_SHA256` required, unknown
   bits zero) and reserved fields, `total_len % 64 == 0`, `chunk_table_offset`
   alignment/bounds, `chunk_count`/`total_len` relation and zero trailing
   padding, `section_table` bounds/offsets, `section_count > 0`,
   metadata/index presence/alignment/overlap/containment within the content
   (`< chunk_table_offset`);
2. each section: enums, `body_id`, frame scheme/id, coordinate bound, alpha,
   finite ordered validity, `term_count > 0`, 64-byte aligned `term_offset` and
   multiple-of-64 `term_len`, payload bounds/overlap; analytical extension
   fields and bank mode/kind; numerical extension fields all zero and
   `target != center`, `bank_mode == encoding`, `kind` matching encoding;
3. bank bytes: `OCTBANK4` header/flags/planes/zero-plane invariants,
   interleaved `SC` rules, shared-table ownership/equality, `args_count`
   1..=65 536, `u16` indices, finite `f64`, zero trailing padding; or
   `OCTNUM4` header/flags/record strides/descriptor table/time tags/block
   index/aux parameters/finite planes/encoding-specific invariants, strictly
   ascending non-overlapping descriptors or time tags, zero gaps/padding;
4. sorted strictly increasing section keys, per-body analytical consistency
   (frame/coordinate/units/time scale/validity), table-order term ranges
   disjoint, index blob validation;
5. chunk tree when `Verify::Payload`: every 4 MiB chunk digest against the
   chunk table and the domain-separated root against `payload_sha256`
   (mismatch → `DataError::ChecksumMismatch { expected, actual }`). On `std` +
   `parallel` with more than one chunk, chunks are hashed concurrently on
   rayon, then digests and the root are checked/folded in chunk order and
   structural validation runs in parallel via `rayon::join`; structural errors
   win over checksum errors, matching the sequential order.

All arithmetic is checked (`checked_add`, `checked_mul`, `try_from`), slices
are accessed through `get(..)`, and malformed input produces a typed
`DataError`, never a panic. `DataError` variants include `InvalidMagic`,
`UnsupportedVersion`, `UnsupportedEndianness`, `InvalidHeader`,
`InvalidSection`, `CorruptSection`, `UnsupportedTermSchema`,
`UnsupportedBankVersion`, `UnsupportedBankKind`, `UnsupportedNumericEncoding`,
`UnsupportedFrameScheme`, `UnsupportedFrame`, `UnsupportedCoordinateSystem`,
`UnsupportedUnits`, `UnsupportedTimeScale`, `UnsupportedSeriesKind`,
`BadBankFlags`, `BadBankMode`, `BadTimeUnit`, `BadCoordinate`,
`BadArgumentCount`, `BadSharedArgumentCount`, `BadArgumentId`,
`BadArgumentPower`, `DuplicateArgument`, `BadCoefficientCount`,
`BadCalibrationCount`, `BadCalibrationParameter`, `UnsupportedCalibrationKind`,
`UnsupportedArgSet`, `UnsupportedParamSet`, `InvalidIndex`, `CorruptIndex`,
`SectionOverlap`, `Unaligned`, `ChecksumMismatch`, `MissingTheory`,
`MissingBody`, `InconsistentValidity`, `InvalidValidity`,
`TheoryWindowMismatch`, `NonFiniteTerm`.

**Sequential and parallel paths.** Validation is allocation-free and sequential
in all `no_std` builds, in default `std` without `parallel`, and for containers
below the threshold. With `std` + `parallel`, containers with
`bytes.len() >= 2 MiB` **and** `section_count >= 2` run the independent
per-section checks on a rayon pool (covering both analytical and numerical
banks); results are collected in table order and cross-section checks
(term-range overlap, shared-table ownership/equality, key ordering, per-body
metadata) stay sequential, so the reported error is the first one the
sequential loop would hit. When the container has fewer sections than twice
the worker count (a few very large sections), large numeric record banks
`ChebUniformFixed`, `ChebVelocity`, `MDA` and SoA `Tabular` of at least 1 MiB
are additionally split into chunks across the pool
(`validate_record_payloads_parallel` / `validate_finite_region_parallel`,
only with more than one worker); a failure reports the lowest failing byte
offset as `CorruptSection`, deterministically matching sequential priority.
Small, sequential, `no_std` and fuzz inputs keep the allocation-free
sequential loop; `all_finite_slice` stays an auto-vectorisable 8-element
check. `Verify::Payload` overlaps chunk hashing with structural validation via
`rayon::join`; a structural error still wins over `ChecksumMismatch`. Chunk
verification itself hashes multi-chunk payloads concurrently (results reduced
in chunk order, deterministic); single-chunk and sequential builds hash in
order without allocation. On that path the payload hasher is the pinned `sha2`
crate (`=0.10.9`, runtime SHA-NI on x86/x86-64, portable fallback; no `asm`
feature). The parallel path allocates a small per-section result vector
(`~42 KiB` for VSOP2013), a bounded chunk result (`≤ 4 × threads`), per-chunk
digests for multi-chunk verification, and initializes the global rayon pool on
first use (physical cores unless `RAYON_NUM_THREADS`/`RAYON_RS_NUM_CPUS` or an
application pool is present); `Container` itself owns no heap storage. The
small VSOP87/ELP82B containers stay below 2 MiB and on the sequential path
(one 4 MiB chunk each, +32 B chunk table +32 B padding = +64 B per file).

## 9. Shipped analytical instances

### VSOP87

- `format_version = 5`, `term_schema = 8`, `OCTBANK4` (`bank_version = 4`),
  `bank_kind = 1`, `time_unit = 1`, `bank_mode = 2`
  (`LINEAR|PER_TERM_PHI|ZERO_S`): three stored `f64` planes (`C`, `phi0`,
  `phi1`); `S` is a logical zero plane with no bytes. Section `kind = 2`,
  `alpha = 0..=5`, `series_id = 0`.
- Term mapping: `S = 0` (omitted by `ZERO_S`), `C = A` (recomputed
  `sqrt(S² + K²)`), `phi0 = B`, `phi1 = C`.
- 726 sections, 208 823 terms, **5 308 032 bytes** total (v4 was 5 307 712 B;
  +320 B = +64 B per file for one 32-byte chunk digest, 32-byte zero pad and
  header fields). Content bytes `bytes[128..chunk_table_offset)` are unchanged
  from the v4 layout; v4 itself was +11 456 B vs v3 due to 16-byte-larger
  section records).

| file | sections | terms | bytes (v5) | SHA-256 |
|---|---:|---:|---:|---|
| `vsop87a.octant` | 154 | 42 520 | 1 083 776 | `4acbdcf053c4b188e362368e6c6229dcedf320c32627e93f4ec0b5fa9ee9f4ea` |
| `vsop87b.octant` | 135 | 35 080 | 897 600 | `664d1b50b44ec4c1f2231e509c576a3d01312750e802edbc4de8e54b92ea2abe` |
| `vsop87c.octant` | 143 | 47 766 | 1 202 752 | `f89a5c81e87bab4f293d0af01d333d30080ef0d156d68c3b5c96afdb241471e5` |
| `vsop87d.octant` | 140 | 31 577 | 815 680 | `c0842b643f3053509c21c8fa1ebde074204af289ceffc060b27f25af96d631c7` |
| `vsop87e.octant` | 154 | 51 880 | 1 308 224 | `c3659faf6f89f446c0a03a10f54ebd690aefe485448632c29f1e589e2c52b5d5` |
| **total** | **726** | **208 823** | **5 308 032** | |

### ELP2000-82B

- `theory_id = 10`, `body_id = 12` (Moon), legacy frame `4`
  (geocentric ecliptic J2000), `coordinate_system = 2` (LBR), `units = 4`
  (arcsec + km), `time_scale = 1` (TDB), `arg_set = 1`, `param_set = 1`
  (DE200/LE200), `time_unit = 2` (Julian century).
- 36 sections, `series_id` = ELP file number `1..=36`; main problem ELP1–3 are
  multi-argument (`bank_mode = 3`, `MULTI_ARG|HAS_COEFS|HAS_CAL|ZERO_B|ZERO_CAL_B`,
  `arg_ids = [D, lp, l, F]`, `arg_count = 4`, `coef_count = 6`,
  `arg_max_power = 4`, `cal_kind = 1`, `cal_count = 5`; `kind = 2` for
  longitude/latitude, `kind = 3` for radius); perturbations ELP4–36 are linear
  per-term (`bank_mode = 2`, `LINEAR|PER_TERM_PHI|ZERO_C`; `S = A`,
  `C = 0`, `phi0 = B + Σ m_j*c_j0`, `phi1 = Σ m_j*c_j1`; `arg_count` 4–11,
  `coef_count = 0`, `arg_max_power = 1`, no calibration/period).
- 36 sections, 37 872 terms (2 645 multi-argument, 35 227 linear),
  **1 135 616 bytes** (v4 was 1 135 552 B, +64 B); file SHA-256
  `2a0278556c35ecac86fb679c733735a21a4fe45beaa9c2319dfa0d1c43440ae0`;
  payload root SHA-256
  `6c35f1dbceed55a874deee455005da49f358a1006f3212fa91fa569e589efd59`.

### Planetary theories (fetch-only)

Converted by `cargo xtask planetary convert` with the same 128-byte section
table and `OCTBANK4` bank (`time_unit = 1`, `bank_mode = 1`
`LINEAR|SHARED_TABLE`): one deduplicated `(φ0, φ1)` table per body, terms
stably sorted by argument index, `u16` indices. 27 all-zero-sine sections use
`ZERO_S` (cosine plane + index, 10 B/term); the other 1 910 use
`INTERLEAVED_SC` (`[S_i, C_i]` pairs + index, 18 B/term). Measured v4 sizes
(the converter now writes v5: the same content plus one 32-byte digest per
4 MiB chunk and padding to 64 bytes; reconvert fetch-only containers):

| file | terms | distinct args | sections | bytes |
|---|---:|---:|---:|---:|
| `vsop2013` | 2 607 947 | 327 677 | 592 | 52 411 520 (52.41 MB) |
| `vsop2010` | 2 525 121 | 318 609 | 595 | 50 777 280 (50.78 MB) |
| `top2013` | 336 428 | 34 538 | 378 | 6 752 320 (6.75 MB) |
| `top2010` | 275 738 | 22 303 | 372 | 5 461 440 (5.46 MB) |
| **total** | 5 745 234 | | 1 937 | 115 402 560 (115.40 MB) |

The 27 `ZERO_S` sections are 8 (VSOP2013), 7 (VSOP2010), 6 (TOP2013) and 6
(TOP2010). All four use `theory_id` 6–9, `time_unit = 1`, `bank_mode = 1`.

### JPL DE numerical containers (fetch-only)

`cargo xtask spk convert` writes v5 containers with one `OCTNUM4` bank per merged
`(target, center)` pair, usually encoding 1 (`ChebUniformFixed`, SPK types
2/3), with `body_id` canonical or `0`, `target`/`center` NAIF ids, XYZ km/km/s
in ICRF/J2000 equatorial, TDB seconds past J2000. Data are not committed or
archived; see [`jpl.md`](jpl.md) for supported kernels, frame handling,
accuracy and converted sizes.

## 10. Compatibility notes

- One container format exists (`format_version = 5`, `term_schema = 8`); v1..v4
  containers and old `OCTBANK3`/`OCTCHEB1` banks are rejected with typed errors
  (`UnsupportedVersion { found, supported: 5 }` for v1..v4). There is no legacy
  fallback reader and no dual-reader.
- v5 keeps the v4 128-byte header and section records and the `OCTBANK4` /
  `OCTNUM4` bank layouts, magic and `bank_version = 4` byte-for-byte; content
  `bytes[128..chunk_table_offset)` is byte-identical to v4. It replaces the
  payload SHA-256 with the chunk-table/root tree, sets header flag bit 2, uses
  bytes `120..128` for `chunk_table_offset` and appends the chunk table plus
  zero padding; every container grows by `32 * chunk_count + padding`
  (+64 B for a single-chunk analytical file, +23 936 B for DE441).
- The analytical bank payload layout, flags and planes are identical to the
  former schema-6 revision 3; the container header/section record grew to
  128 bytes in v4 and gained `target`, `center`, `frame_scheme`, `frame_id`,
  `bank_kind`, `series_id: u32`, `flags`, `index_*` and `bank_mode: u16`
  (`term_size` was removed); v5 does not change the section record.
- The section sort key is
  `(body_id, target, center, frame_scheme, frame_id, coordinate, series_id, alpha)`.
  Single-series analytical callers that used `find(body, coordinate, alpha)`
  still work (`series_id = 0`); use `find_series`/`find_key` for explicit
  series/target/center.
- The archive name `octant-data-v5.tar.zst` refers to the container
  `format_version = 5`, `term_schema = 8`; the analytical archive still
  contains only VSOP87 and ELP2000-82B containers. The former
  `octant-data-v4.tar.zst` archive is superseded and removed.
