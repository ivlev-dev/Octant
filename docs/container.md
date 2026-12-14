# `.octant` container format

Status: the shipped format is `format_version = 2` with `term_schema = 6` and
the revision-2 192-byte `OCTBANK3` bank (`bank_version = 2`). It is the only
layout the reader accepts; the converter (`cargo xtask`) writes nothing else.
VSOP87 A–E and ELP2000-82B are committed in this format, and the fetch-only
planetary theories (VSOP2013/VSOP2010/TOP2013/TOP2010) are converted to it.

The container is a self-describing, mmap-friendly, little-endian binary file.
One file represents one theory variant (for example `vsop87a.octant` or
`elp82b.octant`) and contains many sections. A section is one series of one
body and one coordinate component, identified by
`(body_id, coordinate, series_id, alpha)`.

All multi-byte values are little-endian. All offsets are absolute byte offsets
from the beginning of the file. Scalar decoders use `from_le_bytes` on byte
slices, so the file can be read without alignment assumptions. The optional
zero-copy `F64Array`/`I16Array`/`U32Array::as_slice` helpers in `octant-data`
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
| 8 | 2 | `format_version` | `2` |
| 10 | 2 | `header_len` | `128` |
| 12 | 4 | `endianness` | `0x01020304` |
| 16 | 4 | `flags` | `0`; bit 0 signals a metadata blob |
| 20 | 2 | `theory_id` | non-zero; see §9 |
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

Any other `format_version` is rejected with `DataError::UnsupportedVersion`.

## 3. Section table (112 bytes per section)

| Offset | Size | Field |
|---:|---:|---|
| 0 | 2 | `body_id` |
| 2 | 1 | `frame` |
| 3 | 1 | `coordinate_system` (1 = XYZ, 2 = LBR, 3 = elements) |
| 4 | 2 | `units` |
| 6 | 1 | `time_scale` |
| 7 | 1 | `kind` |
| 8 | 2 | `term_schema` (always `6`) |
| 10 | 1 | `alpha` (`t_power`) |
| 11 | 1 | `coordinate` (component index `1..3`, or `1..6` for elements) |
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
| 99 | 1 | `time_unit` (`1` millennium, `2` century) |
| 100 | 1 | `bank_mode` (`1` linear-shared, `2` linear per-term, `3` multi-argument) |
| 101 | 11 | reserved (zero) |

Rules:

- `body_id != 0`; `frame`, `coordinate_system`, `units`, `time_scale`, `kind`,
  `term_schema`, `time_unit` and `bank_mode` are known identifiers;
- `term_schema == 6`, `term_size == 0`, `term_count > 0`, `term_len > 0`;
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
| `frame` | 1 heliocentric ecliptic J2000; 2 heliocentric ecliptic of date; 3 barycentric ecliptic J2000; 4 geocentric ecliptic J2000 |
| `coordinate_system` | 1 XYZ; 2 LBR; 3 elliptic elements (6 components) |
| `units` | 1 AU + rad; 2 AU + rad + dimensionless; 3 km + rad; 4 arcsec + km (ELP) |
| `time_scale` | 1 TDB; 2 TT; 3 UTC |
| `kind` | 1 single-argument cosine; 2 multi-argument sine, or `S·sin(F)+C·cos(F)` for a linear bank; 3 multi-argument cosine |
| `term_schema` | `6` only |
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

VSOP87 stores `S = 0`, `C = A`, `phi0 = B`, `phi1 = C`, `time_unit = 1`,
`alpha = 0..=5`. Planetary series store the official `S`/`C` with
`time_unit = 1`, `alpha = 0..=20`. ELP82B perturbations store `S = A`, `C = 0`,
`time_unit = 2`, `alpha = 0..=2`.

Contribution of a **multi-argument** term `i`:

```text
F_i = B_i + Σ_j m_ij * arg_j(t)
A_eff = A_i + cal.b_i + Σ_k partials_ik * Δ_k
value_i = T^alpha * A_eff * sin_or_cos(F_i)
```

`kind = 2` selects sine, `kind = 3` cosine. This is the ELP82B main problem:
`time_unit = 2`, `arg_max_power = 4`, `arg_ids = [D, lp, l, F]`,
`coef_count = 6`, `cal_kind = 1`, `cal_count = 5`, optional period.
`arg_count` and `arg_max_power` are shared by every term of the section.

### 4.1 Bank header (192 bytes)

| Offset | Size | Field |
|---:|---:|---|
| 0 | 8 | magic `OCTBANK3` |
| 8 | 8 | flags |
| 16 | 8 | `count`, must equal `term_count` |
| 24 | 8 | `args_off` (absolute; `0` = no shared table) |
| 32 | 8 | `args_count` (`0` = no shared table) |
| 40 | 8 | `s_off` |
| 48 | 8 | `c_off` |
| 56 | 8 | `idx_off` (`u32 × count`; `0` = no index) |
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
| 144 | 2 | `bank_version = 2` |
| 146 | 46 | reserved (zero) |

Flags:

| bit | name | meaning |
|---:|---|---|
| 0 | `LINEAR` | `S`/`C` planes; `F = phi0 + phi1*T` |
| 1 | `MULTI_ARG` | `A`/`B`/`m` planes; optional coefs/cal/period |
| 2 | `SHARED_TABLE` | `args_off`/`args_count` and `idx_off` are valid |
| 3 | `PER_TERM_PHI` | `phi0_off`/`phi1_off` are valid |
| 4 | `HAS_COEFS` | `coef_off` is valid |
| 5 | `HAS_CAL` | `cal_b_off` and `cal_partials_off` are valid |
| 6 | `HAS_PERIOD` | `period_off` is valid |
| 7.. | reserved | must be zero |

Exactly one of `LINEAR` and `MULTI_ARG` is set. `bank_mode` in the section must
match: `1` with `LINEAR|SHARED_TABLE`, `2` with `LINEAR|PER_TERM_PHI`, `3`
with `MULTI_ARG`.

- **Linear:** exactly one of `SHARED_TABLE`/`PER_TERM_PHI`; `S` and `C` are
  present; `a/b/m/coefs/cal/period` offsets are zero and the section's
  `coef_count`, `cal_count` and `has_period` are zero; `kind = 2`.
- **Multi-argument:** `A`, `B` and `m` are present, `arg_count >= 1`;
  `s/c/idx/args/phi` offsets are zero; `HAS_COEFS` ⇔ `coef_count > 0`,
  `HAS_CAL` ⇔ `cal_count > 0`, `HAS_PERIOD` ⇔ `has_period`; `kind` is 2 or 3.
  The writer leaves the shared-table/per-term flag bits clear.

### 4.2 Shared argument table

`args_off` is an absolute file offset, 8-aligned, inside the owning bank after
the 192-byte header. It points at two contiguous `f64` planes of `args_count`
entries: `phi0[0..n]` then `phi1[0..n]`, so exactly `16*n` bytes. Every index in
`idx_off` must be `< args_count`.

The table is **per body**, stored in the bank of the first linear-shared
section of that body in table order. Every other linear-shared section of the
body repeats the same absolute `args_off` and `args_count`; the reader rejects a
body that splices two different tables. Per-term and multi-argument sections
have no table and do not participate in the equality check.

### 4.3 Planes, alignment and checksum

- every plane offset is relative to the bank start, 8-aligned and `>= 192`; the
  reference converter aligns planes to 64 bytes, so absolute plane addresses are
  also 64-aligned;
- planes must not overlap; a plane size follows from `count`, `arg_count`,
  `coef_count`, `cal_count` and `has_period`;
- `m` stores little-endian `i16` values as `m[j*count + i]`, coefficients as
  `coefs[j*count + i]` and calibration partials as `partials[k*count + i]`;
- the bank is padded to 64 bytes, so 0..63 bytes of trailing zero padding are
  accepted;
- every `f64` plane and the shared table must be finite;
- `args_count` is not bounded by the section `term_count`: the owning section
  of a body carries the whole body table;
- there is no per-bank checksum: the header `payload_sha256` covers the section
  table, the shared tables and every bank, and the external `SHA256SUMS` covers
  the whole file.

Reading a bank is allocation-free: the shared table is resolved once at parse
time and every plane is addressed in place. The typed views are
`octant_data::Schema6Bank` → `Schema6View::Linear` / `Schema6View::MultiArg`;
`Section::schema6_bank()` returns the bank and `Section::terms_view()` returns
the same view.

## 5. Calibration and provenance fields

`cal.b`/`cal.partials` and `period_years` are stored for provenance and for the
theory evaluator; the container never applies them. For ELP82B the raw
amplitude of the main problem needs calibration (`A_eff`), while perturbation
series usually carry `cal_count = 0`. The third numeric column of the official
ELP files is a period in years that the reference Fortran does not read; it is
stored only when `has_period = 1`.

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
| 12 | `jpl_de.octant` (future) | — | — | — |

VSOP87 validity windows are conservative and per body, in years around J2000:
Mercury/Venus/Earth/Mars ±4000, Jupiter/Saturn ±2000, Uranus/Neptune ±6000,
EMB ±4000, Sun ±4000. EMB and the Sun have no published `p0`; the conservative
value is documented rather than invented.

## 8. Shipped instances

### VSOP87

- `format_version = 2`, `term_schema = 6`, five files;
- `time_unit = 1`, `bank_mode = 2` (`LINEAR|PER_TERM_PHI`), 192-byte header,
  four `f64` planes (`S`, `C`, `phi0`, `phi1`), no shared table;
- section `kind = 2`, `alpha = 0..=5`, `series_id = 0`;
- term mapping: `S = 0`, `C = A` (recomputed `sqrt(S² + K²)`), `phi0 = B`,
  `phi1 = C`;
- 726 sections, 208 823 terms.

| file | sections | terms | bytes |
|---|---:|---:|---:|
| `vsop87a.octant` | 154 | 42 520 | 1 426 048 |
| `vsop87b.octant` | 135 | 35 080 | 1 180 160 |
| `vsop87c.octant` | 143 | 47 766 | 1 586 048 |
| `vsop87d.octant` | 140 | 31 577 | 1 070 272 |
| `vsop87e.octant` | 154 | 51 880 | 1 725 312 |
| **total** | **726** | **208 823** | **6 987 840** |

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
  `arg_max_power = 1`, no calibration, optional period;
- `t_power` 0 or 1 for perturbations and `2` for the solar-eccentricity files.

Layouts:

| series | layout | flags | planes |
|---|---|---|---|
| ELP1–3 | multi-argument (`bank_mode = 3`) | `MULTI_ARG \| HAS_COEFS \| HAS_CAL` | `A`, `B`, `m`, `coefs`, `cal.b`, `cal.partials` |
| ELP4–36 | linear per-term (`bank_mode = 2`) | `LINEAR \| PER_TERM_PHI` | `S`, `C`, `phi0`, `phi1` |

Perturbations use `S = A`, `C = 0`, `phi0 = B + Σ m_j·c_j0` and
`phi1 = Σ m_j·c_j1`, where `c_j0`/`c_j1` are the constant and linear
coefficients of the official argument polynomials and `t` is in Julian
centuries. The raw period column is *not* stored in the linear bank; the
converter audits `2π/|phi1|` against it. The container is 1 460 224 B with
36 sections and 37 872 terms (2 645 multi-argument, 35 227 linear).

### Planetary theories (fetch-only)

The planetary containers are not committed. `cargo xtask planetary convert`
writes the same 192-byte revision-2 header with `time_unit = 1`,
`bank_mode = 1` (`LINEAR|SHARED_TABLE`): the deduplicated `(φ0, φ1)` table once
per body and `S`, `C` plus a `u32` index per term (20 bytes per term). Measured
sizes:

| file | terms | distinct args | bytes |
|---|---:|---:|---:|
| `vsop2013` | 2 607 947 | 327 677 | 57 598 656 (54.9 MiB) |
| `vsop2010` | 2 525 121 | 318 609 | 55 798 720 (53.2 MiB) |
| `top2013` | 336 428 | 34 538 | 7 405 488 (7.1 MiB) |
| `top2010` | 275 738 | 22 303 | 5 994 928 (5.7 MiB) |
| **total** | 5 745 234 | | 126 797 792 (120.9 MiB) |

## 9. Validation

A reader must validate, in order:

1. minimum length, magic, `format_version = 2`, endianness, header length;
2. `total_len == bytes.len()`, alignment, section-table bounds, no overflow;
3. each section: enums, `body_id`, `coordinate`, `alpha`, validity, term
   bounds/alignment, non-overlap;
4. the section extension (`arg_count`, `coef_count`, `arg_set`, `param_set`,
   `arg_ids`, `arg_max_power`, calibration, `has_period`, `series_id`,
   `time_unit`/`bank_mode` and reserved bytes);
5. the schema-6 bank: magic, `bank_version = 2`, known flags, `bank_len`,
   mode-specific plane offsets, non-overlap, the shared-table
   ownership/equality rule, every `u32` index and finiteness of every `f64`;
6. key ordering and per-body consistency;
7. `payload_sha256`;
8. metadata bounds.

All arithmetic must be checked; malformed input must produce a typed error, not
a panic. The relevant `DataError` variants are `InvalidMagic`,
`UnsupportedVersion`, `UnsupportedEndianness`, `InvalidHeader`,
`InvalidSection`, `CorruptSection`, `UnsupportedTermSchema`,
`UnsupportedTermSize`, `UnsupportedBankVersion`, `BadBankFlags`, `BadBankMode`,
`BadTimeUnit`, `UnsupportedFrame`, `UnsupportedCoordinateSystem`,
`UnsupportedUnits`, `UnsupportedTimeScale`, `UnsupportedSeriesKind`,
`MissingTheory`, `MissingBody`,
`BadCoordinate`, `BadArgumentCount`, `BadArgumentId`, `BadArgumentPower`,
`DuplicateArgument`, `BadCoefficientCount`, `BadCalibrationCount`,
`BadCalibrationParameter`, `UnsupportedCalibrationKind`, `UnsupportedArgSet`,
`UnsupportedParamSet`, `InvalidIndex`, `SectionOverlap`, `Unaligned`,
`InconsistentValidity`, `NonFiniteTerm`, `Truncated` and `ChecksumMismatch`.
The dataset-level planetary loader additionally returns
`InvalidValidity { body_id }` for a non-finite/inverted stored window and
`TheoryWindowMismatch { body_id }` when a stored boundary differs from the
documented theory window by more than 400 days; the container parser rejects
non-finite/inverted bounds earlier as `InvalidSection`.

## 10. Compatibility notes

- One layout exists. A container that declares another format version, term
  schema or bank revision is rejected; there is no fallback reader.
- `series_id = 0` makes the key equivalent to a single-series key, so
  `Container::find(body, coordinate, alpha)` keeps working; callers that need a
  specific ELP series use
  `Container::find_series(body, coordinate, series_id, alpha)`.
- `arg_set`/`param_set` accept the values used by the shipped and fetch-only
  converters: `0..=6`.
- The archive name `octant-data-v2.tar.zst` refers to this container
  `format_version = 2`; it does not encode a term schema revision.
