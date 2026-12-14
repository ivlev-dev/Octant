# `.octant` container format, versions 1 and 2

Status: v0.1 shipped version 1 (VSOP87 payload only). Version 2 is the
multi-argument extension introduced for ELP2000-82B (and later ELP/MPP02,
VSOP2013/TOP2013). Term schema 6 has two bank revisions: revision 1 is the
128-byte shared-argument bank shipped for the planetary theories, revision 2 is
the unified 192-byte bank that also covers per-term phases and ELP-style
multi-argument terms. Both revisions remain readable during the migration;
section schema id `6` is unchanged. Version 1 is unchanged: every v1 file keeps
parsing exactly as before, and a v2 reader also accepts v1 files.

The container is a self-describing, mmap-friendly, little-endian binary file.
One file represents one theory variant (for example `vsop87a.octant` or
`elp82b.octant`) and contains many sections. A section is one series of one
body and one coordinate component, identified by
`(body_id, coordinate, series_id, alpha)` in v2 and by
`(body_id, coordinate, alpha)` in v1.

All multi-byte values are little-endian. All offsets are absolute byte offsets
from the beginning of the file. The file must be readable without alignment
assumptions: decoders use `from_le_bytes` on byte slices.

## 1. Terminology

| Term | Meaning |
|---|---|
| container | one `.octant` file |
| section | terms of one body, one coordinate component, one series and one time exponent |
| term | one additive contribution of a series (see §4–§8) |
| `T` | theory time argument from J2000 (VSOP87: Julian millennia, ELP: Julian centuries) |
| payload | every byte after the 128-byte header |

The coordinate component index (`1..3`) is stored in the section record. The
coordinate *kind* (XYZ or LBR) is stored per section as `coordinate_system`.

## 2. Header (128 bytes, identical in v1 and v2)

| Offset | Size | Field | Value / meaning |
|---:|---:|---|---|
| 0 | 8 | `magic` | `OCTANT\0\0` |
| 8 | 2 | `format_version` | `1` or `2` |
| 10 | 2 | `header_len` | `128` |
| 12 | 4 | `endianness` | `0x01020304` |
| 16 | 4 | `flags` | `0`; bit 0 signals a metadata blob |
| 20 | 2 | `theory_id` | see §11 |
| 22 | 2 | reserved | zero |
| 24 | 8 | `total_len` | file length, multiple of 8 |
| 32 | 8 | `section_table_offset` | `128` |
| 40 | 8 | `section_table_len` | `64 * section_count` (v1) or `112 * section_count` (v2) |
| 48 | 4 | `section_count` | `> 0` |
| 52 | 4 | reserved | zero |
| 56 | 32 | `payload_sha256` | SHA-256 of `bytes[128..total_len]` |
| 88 | 8 | `metadata_offset` | `0` if absent |
| 96 | 8 | `metadata_len` | `0` if absent |
| 104 | 24 | reserved | zero |

Invariants:

- `header_len == 128`, `section_table_offset == 128`;
- `section_table_len == record_size * section_count`, `section_count > 0`,
  where `record_size` is 64 for v1 and 112 for v2;
- `total_len == file length`, `total_len % 8 == 0`;
- `terms_start = 128 + section_table_len`;
- every `term_offset >= terms_start`, is 8-aligned, and
  `term_offset + term_len <= metadata_offset` (or `<= total_len` without
  metadata);
- `metadata_offset == 0` if and only if `metadata_len == 0`; metadata is
  8-aligned, follows the terms and ends exactly at `total_len`;
- the header itself is not covered by `payload_sha256`; its fields are
  validated structurally. The SHA-256 of the complete file is recorded only in
  the external `SHA256SUMS`.

The reader dispatches on `format_version`: `1` selects 64-byte section
records, `2` selects 112-byte records. Any other version is rejected with
`DataError::UnsupportedVersion`. Relabelling a v1 file as v2 (or the reverse)
fails the section-table length invariant.

## 3. Section table

### 3.1 Common part (first 64 bytes)

| Offset | Size | Field |
|---:|---:|---|
| 0 | 2 | `body_id` |
| 2 | 1 | `frame` |
| 3 | 1 | `coordinate_system` (1 = XYZ, 2 = LBR) |
| 4 | 2 | `units` |
| 6 | 1 | `time_scale` |
| 7 | 1 | `kind` |
| 8 | 2 | `term_schema` |
| 10 | 1 | `alpha` (`t_power`) |
| 11 | 1 | `coordinate` (component index `1..3`) |
| 12 | 2 | `term_size` (bytes per term; `0` for the SoA banks, schemas 3 and 5) |
| 14 | 1 | reserved (zero in both versions) |
| 15 | 1 | `coordinate_fallback` (legacy axis slot; zero in writers) |
| 16 | 8 | `validity_start` (JD in `time_scale`) |
| 24 | 8 | `validity_end` |
| 32 | 8 | `term_offset` |
| 40 | 8 | `term_len` |
| 48 | 8 | `term_count` |
| 56 | 8 | reserved (zero) |

v1 stores the component at offset 11 (formerly reserved); readers accept a zero
there by falling back to offset 15, where early containers placed it. Writers
always write offset 11 and zero at offset 15. The same rule applies to v2.
`arg_set` and `param_set` live in the v2 extension at offsets 66 and 67, not in
this common part.

### 3.2 Version 2 extension (offsets 64..112)

| Offset | Size | Field |
|---:|---:|---|
| 64 | 1 | `arg_count` (`0..=17`; `1..=17` for schema 2) |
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
| 99 | 1 | `time_unit` (`0` for schema-6 revision 1; `1` millennium, `2` century) |
| 100 | 1 | `bank_mode` (`0` for revision 1; `1` linear-shared, `2` linear per-term, `3` multi-argument) |
| 101 | 11 | reserved (zero) |

`series_id` identifies independent series of one body. ELP82B uses the ELP file
number (`1..36`); single-series data (including every v1 file and a VSOP87 SoA
container) uses `0`.

`time_unit` and `bank_mode` belong to term schema 6. A schema-6 section whose
both bytes are zero is **revision 1**: a 128-byte shared-argument bank with no
`time_unit`. A schema-6 revision-2 section stores both bytes and a 192-byte bank
(§8). Every other schema, and revision 1, must leave offsets 99..112 zero.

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
| 18 | `μ`, the Jupiter–Saturn beat frequency |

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

The extension is validated for every v2 section regardless of `term_schema`.
Schema 1 does not encode arguments, calibration or periods, so it must leave
`arg_count`, `coef_count`, `cal_count` and `has_period` at zero; a non-zero
value is rejected instead of silently dropping data. Schemas 5 and the linear
revision-2 schema 6 use `arg_count` and `arg_max_power` but no coefficients,
calibration or periods. A multi-argument schema-6 bank uses all of them.

Numeric identifiers:

| Field | Values |
|---|---|
| `frame` | 1 heliocentric ecliptic J2000; 2 heliocentric ecliptic of date; 3 barycentric ecliptic J2000; 4 geocentric ecliptic J2000 (v2) |
| `coordinate_system` | 1 XYZ; 2 LBR; 3 elliptic elements (VSOP2013/TOP2013), 6 components |
| `coordinate` | 1..3 for XYZ/LBR; 1..6 for elements |
| `units` | 1 AU + rad; 2 AU + rad + dimensionless; 3 km + rad; 4 arcsec + km (ELP) |
| `time_scale` | 1 TDB; 2 TT; 3 UTC |
| `kind` | 1 single-argument cosine; 2 multi-argument sine, or `S·sin(F)+C·cos(F)` for schemas 5 and 6; 3 multi-argument cosine |
| `term_schema` | 1, 2, 3, 5, 6 (see §4–§8) |
| `time_unit` | 0 revision-1 schema 6; 1 Julian millennium; 2 Julian century |
| `bank_mode` | 0 revision-1 schema 6; 1 linear-shared; 2 linear per-term; 3 multi-argument |
| `arg_set` | 0 custom; 1 ELP82B; 2 ELP/MPP02; 3 VSOP2013; 4 VSOP2010; 5 TOP2013; 6 TOP2010 |
| `param_set` | 0 theory default; 1 ELP82B DE200; 2..4 ELP/MPP02 models; 5 INPOP10a masses; 6 DE405 masses |

Frame identifier 4 belongs to the v2 wire format. `octant-core` does not expose
a matching `Frame` variant yet; the container accepts the identifier and the
lunar theory crate owns its interpretation.

### 3.3 Key, order and consistency

- v1 key: `(body_id, coordinate, alpha)`.
- v2 key: `(body_id, coordinate, series_id, alpha)`.
- Sections are sorted by key and the key strictly increases. A duplicate or
  out-of-order section is rejected with `DataError::InvalidIndex`.
- `term_offset` must not decrease: section term ranges are disjoint and
  ascending in table order (`DataError::SectionOverlap`).
- All sections of one `body_id` share `frame`, `coordinate_system`, `units`,
  `time_scale` and the validity interval
  (`DataError::InconsistentValidity`). v1 additionally requires identical
  `kind`, `term_schema` and `term_size`. v2 deliberately allows one body to mix
  schemas and kinds: ELP82B stores the main problem, planetary and tidal series
  as separate sections with different `arg_count`, `coef_count` and `kind`.
- `alpha` (`t_power`) is `0..=20`; ELP82B uses `0..=2`, ELP/MPP02 `0..=3`.
- `validity_start`/`validity_end` are finite and `start <= end`.
- `term_count > 0`, `term_len > 0`.

## 4. Term schema 1 — v1 AoS (24 bytes)

| Offset | Size | Field |
|---:|---:|---|
| 0 | 8 | `A: f64` (AU or rad) |
| 8 | 8 | `B: f64` (rad) |
| 16 | 8 | `C: f64` (rad per Julian millennium) |

Contribution: `A * cos(B + C*T) * T^alpha`. `term_size == 24`,
`term_len == term_count * 24`, `kind == 1`. This is the only schema allowed in
a v1 container; v2 accepts it for compatibility but converters emit the SoA
bank instead.

`A` is recomputed as `sqrt(S^2 + K^2)` during conversion (bit-for-bit
deterministic, unlike some `hypot` implementations); `B` and `C` are taken
from the source. `S`, `K` and the twelve integer multipliers are validated
during conversion and not stored.

## 5. Term schema 2 — multi-argument AoS (variable size)

The record size is

```text
term_size = align8(2*arg_count + 16 + 8*coef_count + cal_bytes + period_bytes)
cal_bytes    = 8 + 8*cal_count   if cal_count > 0, else 0
period_bytes = 8                 if has_period,   else 0
```

| Offset | Size | Field |
|---:|---:|---|
| 0 | `2*arg_count` | `multipliers: [i16; arg_count]` |
| `2*arg_count` | 8 | `A: f64` — raw amplitude |
| `2*arg_count + 8` | 8 | `B: f64` — phase, rad |
| `2*arg_count + 16` | `8*coef_count` | `coefs: [f64; coef_count]` (raw B1..B6) |
| … | 8 | `cal.b: f64` — constant calibration bias |
| … | `8*cal_count` | `cal.partials: [f64; cal_count]` |
| … | 8 | `period_years: f64` |
| … | pad | zero padding to `term_size` |

`arg_count >= 1`, `term_len == term_count * term_size`.
The helper `octant_data::multi_arg_term_size` computes the same size.

Contribution:

- `kind == 2`: `A_eff * sin(B + Σ m_j * arg_j) * T^alpha`;
- `kind == 3`: `A_eff * cos(B + Σ m_j * arg_j) * T^alpha`;
- `kind == 1` is also accepted by the parser for the multi-argument layouts
  (VSOP87-style banks), but a v1-shaped single-argument cosine must not use
  this schema.

`A_eff = A` when `cal_count == 0`; otherwise
`A_eff = A + cal.b + Σ cal.partials[k] * Δparam[k]` (calibration semantics
belong to the theory crate).

## 6. Term schema 3 — SoA term bank

`term_size == 0`. `term_offset` points at a *term bank*; `term_len` is the
complete bank size and `term_count` is the number of terms.

Bank header (80 bytes, relative to the bank start):

| Offset | Size | Field |
|---:|---:|---|
| 0 | 8 | magic `OCTBANK\0` |
| 8 | 8 | `a_off` — `count` × `f64` amplitudes |
| 16 | 8 | `b_off` — `count` × `f64` phases |
| 24 | 8 | `c_off` — `count` × `f64` linear coefficients (VSOP87; `0` for ELP) |
| 32 | 8 | `m_off` — `arg_count * count` × `i16` multipliers |
| 40 | 8 | `coef_off` — `coef_count * count` × `f64` source coefficients |
| 48 | 8 | `cal_b_off` — `count` × `f64` calibration biases |
| 56 | 8 | `cal_partials_off` — `cal_count * count` × `f64` partials |
| 64 | 8 | `period_off` — `count` × `f64` periods, years |
| 72 | 8 | flags/reserved (zero) |

Rules:

- every offset is relative to the bank start, 8-aligned and `>= 80`;
- `offset == 0` means the array is absent. `a_off`/`b_off` are always required;
  `c_off` is optional (ELP leaves it zero); the other arrays are required
  exactly when the corresponding count is non-zero;
- array sizes follow from `term_count`, `arg_count`, `coef_count`, `cal_count`
  and `has_period`; a non-zero offset with the wrong size is corrupt;
- arrays must not overlap and must lie inside `term_len`; optional 8-byte
  padding may separate arrays, and up to 7 bytes of trailing padding are
  accepted (so `term_len` need not fall exactly on an array end);
- all `f64` values must be finite.

Arrays are SoA, so four consecutive terms of one column are contiguous:

```text
multipliers:  m[j*count + i]        (j = argument, i = term)
coefficients: coefs[j*count + i]
partials:     partials[k*count + i]
```

Contribution follows the schema-2 formula; `c_off` supplies the `C` term of a
VSOP87-style single-argument cosine (`A * cos(B + C*T) * T^alpha`).

## 7. Term schema 5 — linear-phase SoA bank

`term_size == 0`. `term_offset` points at a *linear-phase bank*; `term_len` is
the complete bank size and `term_count` is the number of terms. This is the
layout used by the VSOP2013/VSOP2010/TOP2013/TOP2010 prototypes.

Bank header (128 bytes, relative to the bank start):

| Offset | Size | Field |
|---:|---:|---|
| 0 | 8 | magic `OCTBANK2` |
| 8 | 8 | `count`, must equal `term_count` |
| 16 | 8 | `phi0_off` — `count` × `f64` |
| 24 | 8 | `phi1_off` — `count` × `f64` |
| 32 | 8 | `s_off` — `count` × `f64` sine amplitudes |
| 40 | 8 | `c_off` — `count` × `f64` cosine amplitudes |
| 48 | 8 | `m_off` — `17 * count` × `i32` provenance multipliers, or `0` |
| 56 | 8 | flags (bit 0: multiplier plane present; other bits zero) |
| 64 | 8 | `bank_len`, must equal `term_len` |
| 72 | 56 | reserved (zero) |

Contribution of term `i`:

```text
(S_i * sin(phi0_i + phi1_i*T) + C_i * cos(phi0_i + phi1_i*T)) * T^alpha
```

`kind = 2` names this `S·sin + C·cos` combination; `coordinate_system = 3`
(elliptic elements, components `1..6`), `units = 2` (AU, rad, dimensionless)
in the prototype containers.

Rules:

- every plane offset is relative to the bank start, 8-aligned and `>= 128`;
- `phi0`, `phi1`, `s`, `c` are required and have exactly `count` values;
- when flag bit 0 is clear, `m_off` must be zero; when it is set, the `i32`
  plane holds `17 * count` values as `m[j*count + i]` (argument `j`, term `i`);
- planes must not overlap; every `phi0`, `phi1`, `s` and `c` value must be
  finite;
- `bank_len` equals `term_len` and the bank is padded up to 64 bytes by the
  reference converter, so up to 63 bytes of trailing zero padding are accepted;
- the multiplier plane is provenance only; the evaluator can ignore it.

The arguments themselves are named by the section `arg_ids`; `arg_max_power`
is `1` because every argument is linear in `T` in these theories. Schema 5
repeats the `(phi0, phi1)` pair of every term; schema 6 stores the
deduplicated table once per body (§8).

## 8. Term schema 6 — unified term bank

`term_size == 0`; the section points at one bank. Two revisions share the
schema id, the section layout and the evaluation rules; they differ only in the
bank header and in which modes are available. The reader dispatches on the
section's `time_unit`/`bank_mode` bytes: both zero means revision 1, both set
means revision 2 (§3.2).

| revision | header | modes |
|---|---:|---|
| 1 | 128-byte `OCTBANK3` | linear, shared argument table |
| 2 | 192-byte `OCTBANK3`, `bank_version = 2` | linear shared, linear per-term, multi-argument |

Contribution of a **linear** term `i`, multiplied by the section's `T^alpha`:

```text
F_i = phi0_k + phi1_k*T          (shared table, k = index_i)
F_i = phi0_i + phi1_i*T          (per-term planes)
value_i = S_i*sin(F_i) + C_i*cos(F_i)
```

VSOP87 stores `S = 0`, `C = A`, `phi0 = B`, `phi1 = C`, `time_unit = 1`,
`alpha = 0..=5`. Planetary series (VSOP/TOP) store the official `S`/`C` with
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

### 8.1 Revision 1 — shared-argument linear bank

Bank header (128 bytes, relative to the bank start):

| Offset | Size | Field |
|---:|---:|---|
| 0 | 8 | magic `OCTBANK3` |
| 8 | 8 | `count`, must equal `term_count` |
| 16 | 8 | `args_off` — absolute file offset of the body argument table |
| 24 | 4 | `arg_table_count` (`u32`, `>= 1`) |
| 28 | 4 | reserved (zero) |
| 32 | 8 | `s_off` — `count` × `f64` |
| 40 | 8 | `c_off` — `count` × `f64` |
| 48 | 8 | `idx_off` — `count` × `u32` |
| 56 | 8 | flags (zero) |
| 64 | 8 | `bank_len`, must equal `term_len` |
| 72 | 56 | reserved (zero) |

The argument table is at `args_off`: two contiguous `f64` planes of
`arg_table_count` entries, `phi0[0..n]` then `phi1[0..n]`, so exactly `16*n`
bytes. `idx[i]` must be `< arg_table_count`. Term `i` costs 20 bytes plus one
16-byte table entry per distinct `(phi0, phi1)` pair of the body, so the
official VSOP2013 container shrinks from 79.8 to 54.9 MiB with no change in
evaluation.

### 8.2 Revision 2 — unified bank (`bank_version = 2`)

Bank header (192 bytes):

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

`bank_mode` in the section must match the flags: `1` with
`LINEAR|SHARED_TABLE`, `2` with `LINEAR|PER_TERM_PHI`, `3` with `MULTI_ARG`.
The invariants of each mode:

- linear: exactly one of `SHARED_TABLE`/`PER_TERM_PHI`; `S` and `C` present;
  `a/b/m/coefs/cal/period` absent; `kind = 2`;
- multi-argument: `A`, `B` and `m` present, `arg_count >= 1`;
  `s/c/idx/args/phi` absent; `HAS_COEFS` ⇔ `coef_count > 0`, `HAS_CAL` ⇔
  `cal_count > 0`, `HAS_PERIOD` ⇔ `has_period`; `kind` 2 or 3.

A reader exposes the same evaluation API for both revisions; revision 1 is a
linear shared bank with no `time_unit`. The converter writes revision 2 for the
planetary containers (`time_unit = 1`, `bank_mode = 1`); revision-1 containers
remain readable so that they can be rebuilt byte-for-byte.

### 8.3 One table per body, owned by its first bank

The linear shared table is **per body**: not per section and not per file.

- No `(phi0, phi1)` pair repeats inside one section: measured on the four
  official theories, `distinct == term_count` in every section. A per-section
  table would therefore cost 16 + 20 = 36 bytes per term, worse than schema 5.
- A per-file table would share another 4% (187 797 distinct arguments for
  VSOP2013 instead of 327 677) at the cost of a file-level region, a header
  change and cross-body indexing. The evaluator's unit is a body, with its own
  validity window and GM, so the per-body table is also the natural zero-copy
  unit.
- Measured per-body sharing is 7.96x (VSOP2013) and 12.36x (TOP2010).

The table is stored inside the bank of the **first** linear-shared section of
the body in table order (the lowest key), and every other shared section of that
body repeats the same absolute `args_off` and `args_count`. The reader validates
that equality, so a body cannot splice two different tables, and a reader never
has to search for the owner. Per-term and multi-argument sections have no table
and do not participate in the equality check.

### 8.4 Alignment, padding and checksum

- every plane offset is relative to the bank start, 8-aligned and
  `>= 128` (revision 1) or `>= 192` (revision 2); the reference converter aligns
  planes to 64 bytes, so absolute plane addresses are 64-aligned as well;
- every `u32` index must be `< args_count`; `m` stores little-endian `i16`
  values laid out as `m[j*count + i]`, coefficients as `coefs[j*count + i]` and
  calibration partials as `partials[k*count + i]`;
- the bank is padded to 64 bytes, so up to 63 bytes of trailing zero padding are
  accepted;
- all `f64` planes and the shared table must be finite;
- `args_count` is not bounded by the section `term_count`: the owning section of
  a body carries the whole body table, which is usually larger than its own
  series;
- there is no per-bank checksum, exactly as for schemas 3 and 5: the header
  `payload_sha256` covers the section table, the argument tables and every bank,
  and the external `SHA256SUMS` covers the whole file.

Reading a schema-6 bank is allocation-free: `args_off` is resolved to the shared
table once at parse time, and every plane is addressed in place. Revision 2 is
exposed through `octant_data::Schema6Bank` → `Schema6View::Linear` /
`Schema6View::MultiArg`; revision 1 keeps the
`octant_data::SharedLinearPhaseBank` view for compatibility, and
`Section::schema6_bank()` returns the unified bank for both revisions.

## 9. Calibration and provenance fields

`cal.b`/`cal.partials` and `period_years` are stored for provenance and for the
theory evaluator; the container never applies them. For ELP82B the raw
amplitude of the main problem needs calibration (`A_eff`), while perturbation
series usually carry `cal_count = 0`. The third numeric column of the official
ELP files is a period in years that the reference Fortran does not read; it is
stored only when `has_period = 1`.

## 10. Body identifiers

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

## 11. Theory identifiers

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

## 12. ELP2000-82B in a v2 container

- `theory_id = 10`, `body_id = 12` (Moon), `frame = 4`,
  `coordinate_system = 2` (LBR), `units = 4` (arcsec + km), `time_scale = 1`;
- `arg_set = 1`, `param_set = 1` (DE200/LE200 constants);
- one section per `(coordinate, series_id, t_power)`, `series_id` = ELP file
  number `1..36`;
- main problem (ELP1–3): `arg_ids = [D, lp, l, F]`, `arg_count = 4`,
  `coef_count = 6`, `arg_max_power = 4`, `cal_kind = 1`, `cal_count = 5`;
  `kind = 2` for longitude/latitude and `kind = 3` for the radius;
- perturbations: `arg_count` 4–11 depending on the file, `coef_count = 0`,
  `arg_max_power = 1`, no calibration, optional period;
- `t_power` 0 or 1 for perturbations and `2` for the solar-eccentricity files;
  ELP82B has no `t^3`.

The converter picks the layout while legacy formats are still accepted. The
migration target is schema-6 revision 2: ELP1–3 become one multi-argument bank
per section and ELP4–36 become linear banks with a shared body table. Raw
amplitudes are stored; calibration is applied by the evaluator.

## 13. Size

For VSOP87 v0.1:

- terms: `208_823 * 24 = 5_011_752` bytes;
- section table: `726 * 64 = 46_464` bytes;
- headers: `5 * 128 = 640` bytes;
- total: `5_058_856` bytes across the five files (≈ 4.82 MiB), no metadata.

For ELP82B: 37 872 terms; the SoA bank costs `8 bytes per f64 column element`
plus the 80-byte header per section, so the file is roughly 2–4 MB depending on
section layout and optional arrays.

For the planetary families, schema 5 stores four `f64` values per term
(32 bytes); schema 6 stores `S`, `C` and the `u32` index (20 bytes) plus one
16-byte argument per distinct `(phi0, phi1)` pair of each body. Measured
containers:

| file | terms | distinct args | schema 5 | schema 6 |
|---|---:|---:|---:|---:|
| `vsop2013` | 2 607 947 | 327 677 | 83 666 752 B (79.8 MiB) | 57 598 656 B (54.9 MiB) |
| `vsop2010` | 2 525 121 | 318 609 | 81 020 224 B (77.3 MiB) | 55 798 720 B (53.2 MiB) |
| `top2013` | 336 428 | 34 538 | 10 898 608 B (10.4 MiB) | 7 405 488 B (7.1 MiB) |
| `top2010` | 275 738 | 22 303 | 8 956 656 B (8.5 MiB) | 5 994 928 B (5.7 MiB) |
| **total** | 5 745 234 | | 184 542 240 B (176.0 MiB) | 126 797 792 B (120.9 MiB) |

Schema 6 is therefore 31% smaller for this family; the byte layout is chosen at
conversion time and both layouts evaluate bit-identically.

Revision 2 keeps the same linear planes and adds 64 bytes to each bank header.
Its multi-argument mode stores, per term, `2*arg_count + 16` bytes plus
`8*coef_count`, `8*cal_count`, 8 bytes of `cal.b` and 8 bytes of period where
present, in separate planes; the ELP82B main problem is the only multi-argument
series.

## 14. Validation

A reader must validate, in order:

1. minimum length, magic, format version, endianness, header length;
2. `total_len == bytes.len()`, alignment, section-table bounds, no overflow;
3. each section: enums, `body_id`, `coordinate` (offset 11, fallback 15),
   `alpha`, validity, term bounds/alignment, non-overlap;
4. v2: the section extension (`arg_count`, `coef_count`, `arg_set`,
   `param_set`, `arg_ids`, `arg_max_power`, calibration, `has_period`,
   `series_id`, `time_unit`/`bank_mode` and reserved bytes);
5. term layout for the schema: `term_size`, `term_len == term_count*term_size`
   (schemas 1, 2), bank header, `bank_version`, flags and planes
   (schemas 3, 5, 6), the schema-6 argument-table ownership/equality rule and
   every `u32` index (`0 <= idx < args_count`), and finiteness of every `f64`
   value;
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
`BadCoordinate`, `BadArgumentCount`, `BadArgumentId`, `BadArgumentPower`,
`DuplicateArgument`, `BadCoefficientCount`, `BadCalibrationCount`,
`BadCalibrationParameter`, `UnsupportedCalibrationKind`, `UnsupportedArgSet`,
`UnsupportedParamSet`, `InvalidIndex`, `SectionOverlap`, `Unaligned`,
`InconsistentValidity`, `NonFiniteTerm`, `Truncated` and `ChecksumMismatch`.

## 15. Compatibility notes

- A v1 file is never rewritten; v1 layout, key and validity rules are frozen.
- A v2 reader accepts v1 files by dispatching on `format_version`; a v1-only
  reader rejects v2 with `UnsupportedVersion`.
- `series_id = 0` makes the v2 key equivalent to the v1 key for single-series
  data, so `Container::find(body, coordinate, alpha)` keeps working; v2 callers
  use `Container::find_series(body, coordinate, series_id, alpha)`.
- Where the v2 specification left a choice, this document fixes it explicitly:
  - schema 5 is a 128-byte `OCTBANK2` SoA bank with `phi0`/`phi1`/`S`/`C`
    planes and an optional `i32` provenance multiplier plane, matching the
    VSOP2013/TOP2013 prototype;
  - schema 6 revision 1 is a 128-byte `OCTBANK3` bank with `S`, `C` and `u32`
    index planes plus one `phi0`/`phi1` table per body, owned by the body's
    first schema-6 section; every other section of the body repeats the same
    absolute `args_off` and `args_count`. Revision 2 is a 192-byte `OCTBANK3`
    bank (`bank_version = 2`) that keeps the revision-1 linear planes and adds
    per-term phases and a multi-argument mode; the section `time_unit` and
    `bank_mode` select the layout. Revisions 1 and 2 evaluate identically, so
    the layout is a storage choice, not an accuracy choice;
  - revision-2 `bank_mode` values are `1` linear-shared, `2` linear per-term
    and `3` multi-argument; the architecture note that used `2` for
    multi-argument is superseded by this document;
  - v2 sections of one body may mix schemas, kinds, counts and schema-6
    revisions, but must share frame, coordinate system, units, time scale and
    validity. The planetary theory crate requires all sections of a body to use
    the same linear-phase schema (5 or 6); revision 2 is the migration target;
  - a schema-3 bank may carry under 8 bytes of trailing padding; schema-5 and
    schema-6 banks are padded to 64 bytes, so under 64 bytes are accepted;
  - schema 1 (inside a v2 container) must zero the extension counts;
  - unused `arg_ids`, the revision-1 reserved tail and the revision-2 tail after
    offset 101 must be zero;
  - `arg_set`/`param_set` accept the values used by the prototype: 0..=6.
