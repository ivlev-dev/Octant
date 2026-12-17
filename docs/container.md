# `.octant` container format

Status: the shipped format is `format_version = 3` with either `term_schema = 6`
and the revision-3 192-byte `OCTBANK3` bank (`bank_version = 3`) or
`term_schema = 7` and the revision-1 192-byte `OCTCHEB1` Chebyshev bank
(`bank_version = 1`). `format_version = 3` is the only container version the
reader accepts. VSOP87 A–E and ELP2000-82B are committed in schema 6; the
fetch-only planetary theories (VSOP2013/VSOP2010/TOP2013/TOP2010) use schema 6;
converted JPL DE kernels (`de440s`, `de440`, `de441`, …) use schema 7 (see
§8). Older containers are rejected: `format_version` 1 or 2 raises
`DataError::UnsupportedVersion`; a schema-6 bank with revision other than 3 or
a schema-7 bank with revision other than 1 raises
`DataError::UnsupportedBankVersion`. There is no fallback reader.

The container is a self-describing, mmap-friendly, little-endian binary file.
One file represents one theory variant (for example `vsop87a.octant` or
`elp82b.octant`) and contains many sections. A section is one series of one
body and one coordinate component, identified by
`(body_id, coordinate, series_id, alpha)`.

All multi-byte values are little-endian. All offsets are absolute byte offsets
from the beginning of the file. Scalar decoders use `from_le_bytes` on byte
slices, so the file can be read without alignment assumptions. The optional
zero-copy `F64Array`/`I16Array`/`U16Array::as_slice` helpers in `octant-data`
require native little-endian, whole elements and alignment; they return `None`
otherwise, and callers fall back to the `from_le_bytes`/iterator path. Those
three helpers are the only audited `unsafe` code in `container.rs`.

## 1. Terminology

| Term | Meaning |
|---|---|
| container | one `.octant` file |
| section | terms of one body, one coordinate component, one series and one time exponent |
| term | one additive contribution of a series |
| `T` | theory time argument from J2000 (VSOP87: Julian millennia, ELP: Julian centuries) |
| payload | every byte after the 128-byte header |

The coordinate component index (`1..3`) is stored in the section record. The
coordinate *kind* (XYZ or LBR) is stored per section as `coordinate_system`.

## 2. Header (128 bytes)

| Offset | Size | Field | Value / meaning |
|---:|---:|---|---|
| 0 | 8 | `magic` | `OCTANT\0\0` |
| 8 | 2 | `format_version` | `3` |
| 10 | 2 | `header_len` | `128` |
| 12 | 4 | `endianness` | `0x01020304` |
| 16 | 4 | `flags` | `0`; bit 0 signals a metadata blob |
| 20 | 2 | `theory_id` | non-zero; see §7 |
| 22 | 2 | reserved | zero |
| 24 | 8 | `total_len` | file length, multiple of 8 |
| 32 | 8 | `section_table_offset` | `128` |
| 40 | 8 | `section_table_len` | `112 * section_count` |
| 48 | 4 | `section_count` | `> 0` |
| 52 | 4 | reserved | zero |
| 56 | 32 | `payload_sha256` | SHA-256 of `bytes[128..total_len]` |
| 88 | 8 | `metadata_offset` | `0` if absent |
| 96 | 8 | `metadata_len` | `0` if absent |
| 104 | 24 | reserved | zero |

Invariants:

- `header_len == 128`, `section_table_offset == 128`,
  `section_table_len == 112 * section_count`, `section_count > 0`;
- `total_len == file length`, `total_len % 8 == 0`;
- `terms_start = 128 + section_table_len`;
- every `term_offset >= terms_start`, is 8-aligned, and
  `term_offset + term_len <= metadata_offset` (or `<= total_len` without
  metadata);
- `metadata_offset == 0` if and only if `metadata_len == 0`; metadata is
  8-aligned, follows the terms, ends at `total_len` within less than 8 bytes of
  zero padding, and its flag bit agrees with `metadata_len != 0`;
- the header itself is not covered by `payload_sha256`; its fields are
  validated structurally. The SHA-256 of the complete file is recorded only in
  the external `SHA256SUMS`.

Any other `format_version` (notably 1 and 2) is rejected with
`DataError::UnsupportedVersion`.

## 3. Section table (112 bytes per section)

| Offset | Size | Field |
|---:|---:|---|
| 0 | 2 | `body_id` |
| 2 | 1 | `frame` |
| 3 | 1 | `coordinate_system` (1 = XYZ, 2 = LBR, 3 = elements) |
| 4 | 2 | `units` |
| 6 | 1 | `time_scale` |
| 7 | 1 | `kind` |
| 8 | 2 | `term_schema` (`6` analytical, `7` Chebyshev) |
| 10 | 1 | `alpha` (`t_power`; `0` for schema 7) |
| 11 | 1 | `coordinate` (component index `1..3`, or `1..6` for elements; always `1` for schema 7, whose bank stores the full XYZ vector) |
| 12 | 2 | `term_size` (always `0`: terms live in a bank) |
| 14 | 2 | reserved |
| 16 | 8 | `validity_start` (JD in `time_scale`) |
| 24 | 8 | `validity_end` |
| 32 | 8 | `term_offset` (absolute) |
| 40 | 8 | `term_len` (bank length in bytes) |
| 48 | 8 | `term_count` |
| 56 | 8 | reserved |
| 64 | 1 | `arg_count` (`0..=17`) |
| 65 | 1 | `coef_count` (`0..=6`) |
| 66 | 1 | `arg_set` (`0` custom, `1..=6` theory catalogs) |
| 67 | 1 | `param_set` (`0..=6` parameter sets) |
| 68 | 17 | `arg_ids: [u8; 17]` |
| 85 | 1 | `arg_max_power` (`0..=4`) |
| 86 | 1 | `cal_kind` (`0` none, `1` ELP82B main) |
| 87 | 1 | `cal_count` (`0..=8`) |
| 88 | 1 | `has_period` (`0`/`1`) |
| 89 | 8 | `cal_param_ids: [u8; 8]` |
| 97 | 2 | `series_id` |
| 99 | 1 | `time_unit` (`1` millennium, `2` century, `3` TDB seconds past J2000 for schema 7) |
| 100 | 1 | `bank_mode` (`1` linear-shared, `2` linear per-term, `3` multi-argument, `4` Chebyshev for schema 7) |
| 101 | 11 | reserved (zero) |

Rules:

- `body_id != 0`; `frame`, `coordinate_system`, `units`, `time_scale`, `kind`,
  `term_schema`, `time_unit` and `bank_mode` are known identifiers;
- `term_schema` is `6` or `7`; for either, `term_size == 0`, `term_count > 0`
  and `term_len > 0` (for schema 7, `term_count` is the number of Chebyshev
  records);
- `term_offset` is 8-aligned and every term range lies inside the file;
  section term ranges are disjoint and ascending in table order;
- `alpha` is `0..=20`; `validity_start`/`validity_end` are finite and
  `start <= end`;
- sections are sorted by `(body_id, coordinate, series_id, alpha)` and the key
  strictly increases; bodies appear in non-decreasing order;
- all sections of one `body_id` share `frame`, `coordinate_system`, `units`,
  `time_scale` and the exact validity interval, but may mix series, bank modes,
  counts and kinds.

`series_id` identifies independent series of one body. ELP82B uses the ELP file
number (`1..36`); VSOP87 and the planetary theories use `0`.

`arg_ids` names the fundamental arguments used by the terms, in the order in
which the terms store their multipliers:

| ID | Argument |
|---:|---|
| 0 | `D` |
| 1 | `l'` (`lp`) |
| 2 | `l` |
| 3 | `F` |
| 4 | Mercury |
| 5 | Venus |
| 6 | Earth–Moon barycentre |
| 7 | Mars |
| 8 | Jupiter |
| 9 | Saturn |
| 10 | Uranus |
| 11 | Neptune |
| 12 | `ζ` (`zeta`) |
| 13 | Vesta mean longitude |
| 14 | Iris mean longitude |
| 15 | Bamberga mean longitude |
| 16 | Ceres mean longitude |
| 17 | Pallas mean longitude |
| 18 | Jupiter–Saturn beat frequency `μ` |

Only the first `arg_count` identifiers are used; the rest must be zero.
Identifiers must be known and unique among the used entries.

`cal_param_ids` names the calibration partial derivatives:

| ID | Parameter |
|---:|---|
| 0 | `DELNU` |
| 1 | `DELNP` |
| 2 | `DELG` |
| 3 | `DELE` |
| 4 | `DELEP` |

Only the first `cal_count` identifiers are used. `cal_count > 0` requires
`cal_kind != 0`, and `cal_count == 0` requires `cal_kind == 0`.

Numeric identifiers:

| Field | Values |
|---|---|
| `frame` | 1 heliocentric ecliptic J2000; 2 heliocentric ecliptic of date; 3 barycentric ecliptic J2000; 4 geocentric ecliptic J2000; 5 ICRF/J2000 equatorial (schema 7) |
| `coordinate_system` | 1 XYZ; 2 LBR; 3 elliptic elements (6 components) |
| `units` | 1 AU + rad; 2 AU + rad + dimensionless; 3 km + rad; 4 arcsec + km (ELP) |
| `time_scale` | 1 TDB; 2 TT; 3 UTC |
| `kind` | 1 single-argument cosine; 2 multi-argument sine, or `S·sin(F)+C·cos(F)` for a linear bank; 3 multi-argument cosine |
| `term_schema` | `6` (analytical series) or `7` (Chebyshev segments) |
| `time_unit` | 1 Julian millennium; 2 Julian century |
| `bank_mode` | 1 linear-shared; 2 linear per-term; 3 multi-argument |
| `arg_set` | 0 custom; 1 ELP82B; 2 ELP/MPP02; 3 VSOP2013; 4 VSOP2010; 5 TOP2013; 6 TOP2010 |
| `param_set` | 0 theory default; 1 ELP82B DE200; 2..4 ELP/MPP02 models; 5 INPOP10a masses; 6 DE405 masses |

## 4. Term schema 6 — unified term bank

`term_size == 0`; the section points at one `OCTBANK3` bank of `term_len`
bytes. The bank header is 192 bytes and is identical for every mode; the flags
select a linear bank (shared or per-term phases) or a multi-argument bank.

Contribution of a **linear** term `i`, multiplied by the section's `T^alpha`:

```text
F_i = phi0_k + phi1_k*T          (shared table, k = index_i)
F_i = phi0_i + phi1_i*T          (per-term planes)
value_i = S_i*sin(F_i) + C_i*cos(F_i)
```

VSOP87 stores `S = 0` (as a logical zero `ZERO_S` plane), `C = A`,
`phi0 = B`, `phi1 = C`, `time_unit = 1`, `alpha = 0..=5`. Planetary series
store the official `S`/`C` with `time_unit = 1`, `alpha = 0..=20`; the
reference converter interleaves `S`/`C` in one pair plane when both are
present and uses `ZERO_S` for the all-zero sine sections. ELP82B perturbations
store `S = A`, `C = 0` (as `ZERO_C`), `time_unit = 2`, `alpha = 0..=2`.

Contribution of a **multi-argument** term `i`:

```text
F_i = B_i + Σ_j m_ij * arg_j(t)
A_eff = A_i + cal.b_i + Σ_k partials_ik * Δ_k
value_i = T^alpha * A_eff * sin_or_cos(F_i)
```

`kind = 2` selects sine, `kind = 3` cosine. This is the ELP82B main problem:
`time_unit = 2`, `arg_max_power = 4`, `arg_ids = [D, lp, l, F]`,
`coef_count = 6`, `cal_kind = 1`, `cal_count = 5`, no period. The shipped
ELP82B main problem uses `ZERO_B` and `ZERO_CAL_B`: the phase and bias planes
are logically zero (no bytes, `cal.b = 0`), while the calibration partial
derivatives remain present and are still applied. `arg_count` and
`arg_max_power` are shared by every term of the section.

### 4.1 Bank header (192 bytes)

| Offset | Size | Field |
|---:|---:|---|
| 0 | 8 | magic `OCTBANK3` |
| 8 | 8 | flags |
| 16 | 8 | `count`, must equal `term_count` |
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
| 136 | 8 | `bank_len`, must equal `term_len` |
| 144 | 2 | `bank_version = 3` |
| 146 | 46 | reserved (zero) |

Flags (`BANK_FLAGS_KNOWN = 0x1FFF`; bits 13..63 must be zero):

| bit | name | meaning |
|---:|---|---|
| 0 | `LINEAR` | `S`/`C` planes; `F = phi0 + phi1*T` |
| 1 | `MULTI_ARG` | `A`/`B`/`m` planes; optional coefs/cal/period |
| 2 | `SHARED_TABLE` | `args_off`/`args_count` and `idx_off` are valid |
| 3 | `PER_TERM_PHI` | `phi0_off`/`phi1_off` are valid |
| 4 | `HAS_COEFS` | `coef_off` is valid |
| 5 | `HAS_CAL` | `cal_b_off` and `cal_partials_off` are valid |
| 6 | `HAS_PERIOD` | `period_off` is valid |
| 7 | `ZERO_S` | linear sine amplitude `S` is logically zero; `s_off = 0` |
| 8 | `ZERO_C` | linear cosine amplitude `C` is logically zero; `c_off = 0` |
| 9 | `ZERO_A` | multi-argument amplitude `A` is logically zero; `a_off = 0` |
| 10 | `ZERO_B` | multi-argument phase `B` is logically zero; `b_off = 0` |
| 11 | `ZERO_CAL_B` | calibration bias `cal.b` is logically zero; `cal_b_off = 0`; requires `HAS_CAL` |
| 12 | `INTERLEAVED_SC` | shared linear bank stores `[S_i, C_i]` pairs at `s_off`; `c_off = 0` |
| 13..63 | reserved | must be zero |

Exactly one of `LINEAR` and `MULTI_ARG` is set. `bank_mode` in the section must
match: `1` with `LINEAR|SHARED_TABLE`, `2` with `LINEAR|PER_TERM_PHI`, `3`
with `MULTI_ARG`.

- **Linear:** exactly one of `SHARED_TABLE`/`PER_TERM_PHI`; `kind = 2`;
  `a/b/m/coefs/cal/period` offsets are zero and the section's `coef_count`,
  `cal_count` and `has_period` are zero; the multi-argument zero flags
  (`ZERO_A`/`ZERO_B`/`ZERO_CAL_B`) and `HAS_*` flags are clear. Each amplitude
  plane is either present (`ZERO_*` clear, non-zero offset) or logically zero
  (`ZERO_*` set, offset `0`). Both planes may be logically zero: a fully zero
  section is structurally valid. If both `S` and `C` are present, they use two
  separate planes, except that a shared linear bank may set `INTERLEAVED_SC`
  instead (see below). `INTERLEAVED_SC` requires `SHARED_TABLE` and both
  `ZERO_S`/`ZERO_C` clear.
- **Multi-argument:** `m` is present, `arg_count >= 1`; `s/c/idx/args/phi`
  offsets are zero; `HAS_COEFS` ⇔ `coef_count > 0`,
  `HAS_CAL` ⇔ `cal_count > 0`, `HAS_PERIOD` ⇔ `has_period`; `kind` is 2 or 3.
  The shared-table/per-term/interleaved and linear zero flags
  (`SHARED_TABLE`, `PER_TERM_PHI`, `INTERLEAVED_SC`, `ZERO_S`, `ZERO_C`) are
  clear. `A` and `B` are zeroable (`ZERO_A`/`ZERO_B`); with `HAS_CAL`,
  `ZERO_CAL_B` makes the bias plane a logical zero of `count` elements while
  `cal_partials_off` stays present.

**Zero planes.** An all-zero plane is represented canonically by setting its
`ZERO_*` flag and storing offset `0` with no bytes. The plane is not scanned and
does not enter the bank's overlapping-ranges checks; accessors still report the
logical term count and yield `0.0`. The writer (`xtask`) guarantees
canonicality: an all-zero plane always gets its flag. The parser checks
structural consistency: a set flag requires offset `0`, a clear flag requires a
non-zero offset and a present in-bank plane. A zero plane carries no bytes, so
it cannot contain non-finite values; present `f64` planes must be finite.
Fully zero sections are structurally valid.

**Interleaved `S`/`C`.** `INTERLEAVED_SC` is valid only for
`LINEAR | SHARED_TABLE` with both `ZERO_S` and `ZERO_C` clear. `s_off` points
to one contiguous pair plane of `2 * count` `f64` values laid out as
`[S_0, C_0, S_1, C_1, ...]` (`16 * count` bytes, 16 B per term); `c_off` must
be `0`. The views expose `S` and `C` as strided `F64Array`s over the pair
plane, and `LinearView::pair_plane()` returns the contiguous pair plane.
Otherwise `S` and `C` are separate SoA planes or logical zero planes (`ZERO_S`
/ `ZERO_C`).

### 4.2 Shared argument table

`args_off` is an absolute file offset, 8-aligned, inside the owning bank after
the 192-byte header. It points at two contiguous `f64` planes of `args_count`
entries: `phi0[0..n]` then `phi1[0..n]`, so exactly `16*n` bytes.
`args_count` must be in `1..=65 536` (`MAX_SHARED_ARGUMENTS`); `0` is rejected
as `CorruptSection` and values above `65 536` as
`DataError::BadSharedArgumentCount { found }`.

The index plane at `idx_off` is `u16 × count` (little-endian, 2 bytes per
term). Every index must be `< args_count`; the reference converter returns an
error when a body's deduplicated table exceeds `65 536` entries.

The table is **per body**, stored in the bank of the first linear-shared
section of that body in table order. Every other linear-shared section of the
body repeats the same absolute `args_off` and `args_count`; the reader rejects a
body that splices two different tables. Per-term and multi-argument sections
have no table and do not participate in the equality check.

### 4.3 Planes, alignment and checksum

- every plane offset is a byte offset from the bank start (the shared table
  offset `args_off` is absolute, see §4.2), 8-aligned and `>= 192`; the
  reference converter aligns planes and banks to 64 bytes, so released plane
  addresses are also 64-aligned and `term_len` is a multiple of 64;
- planes must not overlap; a plane size follows from `count`, `arg_count`,
  `coef_count`, `cal_count` and `has_period`; zero planes have no range;
- `m` stores little-endian `i16` values as `m[j*count + i]`, coefficients as
  `coefs[j*count + i]` and calibration partials as `partials[k*count + i]`;
- the bank has 0..63 bytes of trailing zero padding to a 64-byte boundary; the
  parser rejects non-zero padding and padding of 64 bytes or more;
- every present `f64` plane and the shared table must be finite;
- `args_count` is bounded by `65 536` but not by the section `term_count`: the
  owning section of a body carries the whole body table;
- there is no per-bank checksum: the header `payload_sha256` covers the section
  table, the shared tables and every bank, and the external `SHA256SUMS` covers
  the whole file.

Reading a bank is allocation-free: the shared table is resolved once at parse
time and every plane is addressed in place. The sequential parser path is also
allocation-free (see §9); with `std` + `parallel`, only the large-container
validation path allocates (a small per-section result vector and the rayon pool
on first use). The typed views are
`octant_data::Schema6Bank` → `Schema6View::Linear` / `Schema6View::MultiArg`;
`Section::schema6_bank()` returns the bank and `Section::terms_view()` returns
the same view.

View API highlights:

- `F64Array` supports contiguous, **zero** (`is_zero()`, logical `len`/`get`/
  `iter` yield zeros, `as_slice()` is `None`, `as_bytes()` is empty) and
  **strided** layouts (every other `f64` of an interleaved pair plane;
  `as_slice()` is `None`, logical `len`/`get`/`iter` work, and `as_bytes()`
  returns the complete backing pair plane). `F64Array::as_bytes()` for a
  contiguous array includes any trailing partial bytes.
- `U16Array`/`U16Iter` are the zero-copy `u16` index views (`as_slice()`
  requires little-endian, whole elements and alignment; otherwise `get`/`iter`
  decode with `from_le_bytes`). `U32Array`/`U32Iter` were removed in
  revision 3.
- `LinearView` exposes `sine_plane()`, `cosine_plane()`,
  `has_sine_plane()`, `has_cosine_plane()`, `is_interleaved_sc()`,
  `pair_plane() -> Option<F64Array>`, `index_plane() -> Option<U16Array>`,
  `argument_index(index) -> Option<u32>`, `argument_count()`, `phase0_plane()`
  and `phase1_plane()`. A shared bank has `has_shared_table()` true; a
  per-term bank has `has_per_term_phases()` true.
- `MultiArgView` exposes zero or present `A`/`B` planes and, when `HAS_CAL` is
  set, `calibration_bias_plane() -> Option<F64Array>` and
  `calibration_partial_plane() -> Option<F64Array>`. With
  `HAS_CAL | ZERO_CAL_B`, `calibration_bias_plane()` is `Some` logical zero
  `F64Array`: `cal.b = 0.0` while the partials continue to apply.

## 5. Calibration and provenance fields

`cal.b`/`cal.partials` and `period_years` are stored for provenance and for the
theory evaluator; the container never applies them. For ELP82B the raw
amplitude of the main problem needs calibration (`A_eff`), while perturbation
series usually carry `cal_count = 0`. The shipped ELP82B main problem stores
`ZERO_CAL_B` (`cal.b = 0`) but keeps the five partial derivative planes. The
third numeric column of the official ELP files is a period in years that the
reference Fortran does not read; it is stored only when `has_period = 1`.

## 6. Body identifiers

| `body_id` | Body |
|---:|---|
| 1 | Mercury |
| 2 | Venus |
| 3 | Earth |
| 4 | Mars |
| 5 | Jupiter |
| 6 | Saturn |
| 7 | Uranus |
| 8 | Neptune |
| 9 | Earth-Moon barycenter (EMB) |
| 10 | Sun |
| 11 | Pluto |
| 12 | Moon |

The official VSOP87 body code `9` maps to EMB in version A and to the Sun in
version E. B/C/D have no code 9.

## 7. Theory identifiers

| `theory_id` | File | Frame | Coordinates | Bodies |
|---:|---|---|---|---|
| 1 | `vsop87a.octant` | heliocentric ecliptic J2000 | XYZ | Mercury..Neptune + EMB |
| 2 | `vsop87b.octant` | heliocentric ecliptic J2000 | LBR | Mercury..Neptune |
| 3 | `vsop87c.octant` | heliocentric ecliptic of date | XYZ | Mercury..Neptune |
| 4 | `vsop87d.octant` | heliocentric ecliptic of date | LBR | Mercury..Neptune |
| 5 | `vsop87e.octant` | barycentric ecliptic J2000 | XYZ | Sun + Mercury..Neptune |
| 6 | `vsop2010.octant` | heliocentric ecliptic J2000 | elements (AU, rad) | Mercury..Neptune, Pluto |
| 7 | `vsop2013.octant` | heliocentric ecliptic J2000 | elements (AU, rad) | Mercury..Neptune, Pluto |
| 8 | `top2010.octant` | heliocentric ecliptic J2000 | elements (AU, rad) | Mercury..Neptune, Pluto |
| 9 | `top2013.octant` | heliocentric ecliptic J2000 | elements (AU, rad) | Mercury..Neptune, Pluto |
| 10 | `elp82b.octant` | geocentric ecliptic J2000 | LBR | Moon |
| 11 | `elpmpp02.octant` (future) | geocentric ecliptic J2000 | LBR | Moon |
| 12 | `jpl_de.octant` (fetch-only) | ICRF/J2000 equatorial | XYZ km | DE bodies: Mercury…Pluto, Earth, Moon, Sun, EMB (schema 7) |

VSOP87 validity windows are conservative and per body, in years around J2000:
Mercury/Venus/Earth/Mars ±4000, Jupiter/Saturn ±2000, Uranus/Neptune ±6000,
EMB ±4000, Sun ±4000. EMB and the Sun have no published `p0`; the conservative
value is documented rather than invented.

## 8. Term schema 7 — Chebyshev bank

`term_schema == 7`, `term_size == 0`, `kind == 4`, `bank_mode == 4`,
`time_unit == 3`, `alpha == 0`, `coordinate == 1`. A schema-7 section describes
one full XYZ vector relative to one centre (`frame = 5`, ICRF/J2000
equatorial; `units = 3`, km and km/s; `time_scale = 1`, TDB). Fields that only
carry meaning for schema-6 trigonometric banks (`arg_count`, `coef_count`,
`arg_max_power`, `arg_set`, `param_set`, `arg_ids`, calibration and
`has_period`) must be zero/empty; violation is `DataError::CorruptSection`.
The section `term_offset` must be 64-byte aligned (`DataError::Unaligned`) and
`term_count` is the number of Chebyshev records.

The section points at one `OCTCHEB1` bank (`bank_version = 1`, `bank_len` =
`term_len`, multiple of 64 bytes). Header (192 bytes):

| Offset | Size | Field |
|---:|---:|---|
| 0 | 8 | magic `OCTCHEB1` |
| 8 | 2 | `bank_version` (`1`) |
| 10 | 2 | `header_len` (`192`) |
| 12 | 4 | flags (must be `0`) |
| 16 | 4 | `target` NAIF ID (`i32`, `> 0`) |
| 20 | 4 | `center` NAIF ID (`i32`, `>= 0`, `!= target`) |
| 24 | 8 | `record_count` (must equal `term_count`) |
| 32 | 8 | `records_off` (bank-relative, 64-aligned, `>= 192`) |
| 40 | 8 | `records_len` (`64 * record_count`) |
| 48 | 8 | `bank_len` (must equal `term_len`) |
| 56 | 8 | reserved (zero) |
| 64 | 128 | reserved (zero) |

All offset fields in this schema are **bank-relative** byte offsets (unlike the
absolute `args_off` of schema 6). Immediately after the header at `records_off`
is a table of 64-byte descriptors, one per record:

| Offset | Size | Field |
|---:|---:|---|
| 0 | 8 | `midpoint_sec` (`f64`, TDB seconds past J2000) |
| 8 | 8 | `radius_sec` (`f64`, `> 0`) |
| 16 | 8 | `position_off` (bank-relative, 64-aligned) |
| 24 | 8 | `velocity_off` (bank-relative, 64-aligned; `0` if derivative velocity) |
| 32 | 4 | `position_coefficients` per component (`u32`, `1..=64`) |
| 36 | 4 | `velocity_coefficients` per component (`u32`; `0` or equal to `position_coefficients`) |
| 40 | 24 | reserved (zero) |

Coefficient planes follow the descriptor table in record order, each starting
on a 64-byte boundary relative to the bank:

* position plane: `3 * position_coefficients` little-endian `f64` values laid
  out as `x[0..k], y[0..k], z[0..k]` in km;
* optional stored velocity plane: `3 * velocity_coefficients` values with the
  same layout in km/s;
* planes must lie inside the bank, be in record order without overlaps, and
  all gaps/padding between planes, descriptors and header must be zero; the
  trailing padding is `< 64` bytes and zero.

Record `i` covers `[midpoint - radius, midpoint + radius]` in TDB seconds past
J2000.0. Records must be in non-overlapping ascending order (`start_i >=
end_{i-1}`; equal adjacent endpoints are allowed and the earlier record is
selected at the shared point). The section validity window in JD(TDB) must
equal `2451545.0 + start/86400` for the first record start and
`2451545.0 + end/86400` for the last record end (bit-exact). Every descriptor
midpoint/radius and every coefficient value must be finite; a non-finite
coefficient raises `DataError::NonFiniteTerm`.

For a record and epoch `et` (TDB seconds past J2000), let
`x = (et - midpoint) / radius` in `[-1, 1]`:

```text
position_c = Σ_{k=0}^{K-1} c_{c,k} T_k(x)                  (km)
velocity_c = Σ_{k=0}^{K-1} v_{c,k} T_k(x)                  (km/s, if stored)
velocity_c = (1 / radius) Σ_{k=1}^{K-1} k c_{c,k} U_{k-1}(x)  (km/s, otherwise)
```

where `c = x,y,z`, `T_k`/`U_k` are Chebyshev polynomials of the first/second
kind. `xtask jpl convert` emits `position_coefficients = (RSIZE - 2)/3` for
SPK type 2 and `(RSIZE - 2)/6` for SPK type 3, preserving every coefficient
`f64` bit-for-bit. Schema-7 banks are zero-copy: the `ChebyshevBank` view
exposes `ChebyshevRecord::position()` / `velocity()` as `F64Array`s over the
stored planes; native little-endian aligned planes use the audited
`F64Array::as_slice` fast path, otherwise evaluation falls back to `get`
without allocation.

The converter groups all SPK segments by `(target, center)` and merges
multi-part kernels (DE441, DE431) into one bank per pair; later inputs
supersede overlapping records. `theory_id = 12` identifies JPL DE containers
(§7).

## 9. Shipped instances

### VSOP87

- `format_version = 3`, `term_schema = 6`, five files;
- `time_unit = 1`, `bank_mode = 2` (`LINEAR|PER_TERM_PHI|ZERO_S`), 192-byte
  header, three stored `f64` planes (`C`, `phi0`, `phi1`); `S` is a logical
  zero plane with no bytes, no shared table;
- section `kind = 2`, `alpha = 0..=5`, `series_id = 0`;
- term mapping: `S = 0` (omitted via `ZERO_S`), `C = A` (recomputed
  `sqrt(S² + K²)`), `phi0 = B`, `phi1 = C`;
- 726 sections, 208 823 terms, 5 296 256 bytes total.

| file | sections | terms | bytes |
|---|---:|---:|---:|
| `vsop87a.octant` | 154 | 42 520 | 1 081 280 |
| `vsop87b.octant` | 135 | 35 080 | 895 424 |
| `vsop87c.octant` | 143 | 47 766 | 1 200 448 |
| `vsop87d.octant` | 140 | 31 577 | 813 376 |
| `vsop87e.octant` | 154 | 51 880 | 1 305 728 |
| **total** | **726** | **208 823** | **5 296 256** |

### ELP2000-82B

- `theory_id = 10`, `body_id = 12` (Moon), `frame = 4`,
  `coordinate_system = 2` (LBR), `units = 4` (arcsec + km), `time_scale = 1`;
- `arg_set = 1`, `param_set = 1` (DE200/LE200 constants), `time_unit = 2`;
- one section per `(coordinate, series_id, t_power)`, `series_id` = ELP file
  number `1..36`;
- main problem (ELP1–3): `arg_ids = [D, lp, l, F]`, `arg_count = 4`,
  `coef_count = 6`, `arg_max_power = 4`, `cal_kind = 1`, `cal_count = 5`;
  `kind = 2` for longitude/latitude and `kind = 3` for the radius;
- perturbations: `arg_count` 4–11 depending on the file, `coef_count = 0`,
  `arg_max_power = 1`, no calibration, no period;
- `t_power` 0 or 1 for perturbations and `2` for the solar-eccentricity files.

Layouts:

| series | layout | flags | stored planes |
|---|---|---|---|
| ELP1–3 | multi-argument (`bank_mode = 3`) | `MULTI_ARG \| HAS_COEFS \| HAS_CAL \| ZERO_B \| ZERO_CAL_B` | `A`, `m`, `coefs`, `cal.partials` (`B` and `cal.b` logical zero) |
| ELP4–36 | linear per-term (`bank_mode = 2`) | `LINEAR \| PER_TERM_PHI \| ZERO_C` | `S`, `phi0`, `phi1` (`C` logical zero) |

Perturbations use `S = A`, `C = 0` (logical zero), `phi0 = B + Σ m_j·c_j0` and
`phi1 = Σ m_j·c_j1`, where `c_j0`/`c_j1` are the constant and linear
coefficients of the official argument polynomials and `t` is in Julian
centuries. The raw period column is *not* stored in the linear bank; the
converter audits `2π/|phi1|` against it. The container is 1 134 976 B with
36 sections and 37 872 terms (2 645 multi-argument, 35 227 linear); its
payload SHA-256 is
`a586d037ab5be58bf1c5d1649586b6381f3dd2dbe5c3e924a6138348a6146d63`.

### Planetary theories (fetch-only)

The planetary containers are not committed. `cargo xtask planetary convert`
writes the same 192-byte revision-3 header with `time_unit = 1`,
`bank_mode = 1` (`LINEAR|SHARED_TABLE`): the deduplicated `(φ0, φ1)` table once
per body, terms stably sorted by argument index (the table and section order do
not change), and `u16` indices. The 27 sections whose sine plane is all zero
use `LINEAR|SHARED_TABLE|ZERO_S` (cosine plane 8 B/term + `u16` index 2 B/term
= 10 B/term); the remaining 1 910 sections store `S` and `C` interleaved as
`[S_i, C_i]` with `LINEAR|SHARED_TABLE|INTERLEAVED_SC` (pair plane 16 B/term
+ `u16` index 2 B/term = 18 B/term). Measured sizes:

| file | terms | distinct args | sections | bytes |
|---|---:|---:|---:|---:|
| `vsop2013` | 2 607 947 | 327 677 | 592 | 52 402 008 (52.40 MB, 49.97 MiB) |
| `vsop2010` | 2 525 121 | 318 609 | 595 | 50 767 768 (50.77 MB, 48.42 MiB) |
| `top2013` | 336 428 | 34 538 | 378 | 6 746 248 (6.75 MB, 6.43 MiB) |
| `top2010` | 275 738 | 22 303 | 372 | 5 455 432 (5.46 MB, 5.20 MiB) |
| **total** | 5 745 234 | | 1 937 | 115 371 456 (115.37 MB, 110.03 MiB) |

The 27 `ZERO_S` sections are distributed as 8 (VSOP2013), 7 (VSOP2010),
6 (TOP2013) and 6 (TOP2010). All four containers use `theory_id` 6–9,
`time_unit = 1` and `bank_mode = 1`.

## 10. Validation

A reader must validate, in order:

1. minimum length, magic, `format_version = 3`, endianness, header length;
2. `total_len == bytes.len()`, alignment, section-table bounds, no overflow;
3. each section: enums, `body_id`, `coordinate`, `alpha`, validity, term
   bounds/alignment, non-overlap;
4. the section extension (`arg_count`, `coef_count`, `arg_set`, `param_set`,
   `arg_ids`, `arg_max_power`, calibration, `has_period`, `series_id`,
   `time_unit`/`bank_mode` and reserved bytes);
5. the schema-6 bank: magic, `bank_version = 3`, known flags
   (`BANK_FLAGS_KNOWN = 0x1FFF`), `bank_len`, mode-specific plane offsets,
   zero-plane offset invariants, `INTERLEAVED_SC` rules, non-overlap, the
   shared-table ownership/equality rule, `args_count` in `1..=65 536`, every
   `u16` index `< args_count`, finiteness of every present `f64` and zero
   trailing padding shorter than 64 bytes;
6. for schema-7 sections: `kind/coordinate/time_unit/bank_mode/alpha` and
   empty schema-6 extension fields, 64-byte section alignment, `OCTCHEB1`
   header/descriptor/planes, record ordering/non-overlap, finiteness and
   section-validity equality;
7. key ordering and per-body consistency;
8. `payload_sha256`;
9. metadata bounds.

All arithmetic must be checked; malformed input must produce a typed error, not
a panic.

**Sequential and parallel paths.** Validation is allocation-free and sequential
in every `no_std` build, in the default `std` build without the `parallel`
feature, and for containers below the parallel threshold. With `std` and
`parallel`, a container of at least **2 MiB** (`bytes.len() >= 2 * 1024 * 1024`)
with at least **2 sections** validates its independent per-section checks
(`validate_section`: enums/extension fields, term bounds and alignment,
schema-6 bank flags, plane offsets/ranges, zero-plane invariants,
`INTERLEAVED_SC` rules, shared-table structure, `u16` index bounds and finite
`f64` values) on a rayon pool. The per-section results are collected in table
order; cross-section checks (term-range overlap, shared-table ownership and
equality, key ordering, per-body metadata consistency) still run sequentially.
Therefore the reported error is exactly the first one the sequential loop would
return. Zero planes are not scanned, and the interleaved pair plane is checked
once as one contiguous `2 * count` `f64` plane rather than via two strided
views. The parallel path allocates one result vector (`Vec<Result<u64,
DataError>>`, ~42 KiB for VSOP2013's 592 sections) and, on first use in a
process, initializes the global rayon pool sized to physical cores (unless
`RAYON_NUM_THREADS`/`RAYON_RS_NUM_CPUS` is set or the application already
created a pool); the resulting `Container` owns no heap storage. For large
`Verify::Payload` parses, the payload SHA-256 runs concurrently with structural
validation (`rayon::join`); structural errors still take priority over
`DataError::ChecksumMismatch`, matching the sequential path. The digest is
merely computed earlier; the comparison still happens only after the
structural validation result is known.

The relevant `DataError` variants are `InvalidMagic`,
`UnsupportedVersion`, `UnsupportedEndianness`, `InvalidHeader`,
`InvalidSection`, `CorruptSection`, `UnsupportedTermSchema`,
`UnsupportedTermSize`, `UnsupportedBankVersion`, `BadBankFlags`, `BadBankMode`,
`BadTimeUnit`, `UnsupportedFrame`, `UnsupportedCoordinateSystem`,
`UnsupportedUnits`, `UnsupportedTimeScale`, `UnsupportedSeriesKind`,
`MissingTheory`, `MissingBody`,
`BadCoordinate`, `BadArgumentCount`, `BadSharedArgumentCount`,
`BadArgumentId`, `BadArgumentPower`, `DuplicateArgument`,
`BadCoefficientCount`, `BadCalibrationCount`, `BadCalibrationParameter`,
`UnsupportedCalibrationKind`, `UnsupportedArgSet`, `UnsupportedParamSet`,
`InvalidIndex`, `SectionOverlap`, `Unaligned`, `InconsistentValidity`,
`NonFiniteTerm`, `Truncated` and `ChecksumMismatch`.
Legacy containers with `format_version` 1 or 2 fail step 1 with
`UnsupportedVersion`; a container with the current format version but
`bank_version` 1 or 2 fails step 5 with `UnsupportedBankVersion`. The
dataset-level planetary loader additionally returns `InvalidValidity { body_id }`
for a non-finite/inverted stored window and `TheoryWindowMismatch { body_id }`
when a stored boundary differs from the documented theory window by more than
400 days; the container parser rejects non-finite/inverted bounds earlier as
`InvalidSection`.

## 11. Compatibility notes

- One layout exists (schema-6 revision-3). A container that declares another
  format version, term schema or bank revision is rejected; there is no
  fallback reader.
- Revision 3 replaced `u32` shared argument indices with `u16` indices
  (`U32Array`/`U32Iter` removed, `U16Array`/`U16Iter` added; `args_count` limited
  to `65 536`), added logical zero planes (`ZERO_*`), added interleaved
  `[S_i, C_i]` pair planes (`INTERLEAVED_SC`), and sorts planetary linear-shared
  terms by argument index.
- `series_id = 0` makes the key equivalent to a single-series key, so
  `Container::find(body, coordinate, alpha)` keeps working; callers that need a
  specific ELP series use
  `Container::find_series(body, coordinate, series_id, alpha)`.
- `arg_set`/`param_set` accept the values used by the shipped and fetch-only
  converters: `0..=6`.
- Schema 7 adds `TermSchema::Chebyshev = 7`, `BankMode::Chebyshev = 4`,
  `TimeUnit::TdbSecond = 3`, `SeriesKind::Chebyshev = 4` and
  `Frame::IcrfEquatorialJ2000 = 5`; schema-6 identifiers and layouts are
  unchanged.
- The archive name `octant-data-v3.tar.zst` refers to this container
  `format_version = 3`; it does not encode a term schema revision, and the
  archive still contains only schema-6 VSOP87/ELP82B containers.
