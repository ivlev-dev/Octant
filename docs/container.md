# `.octant` container format, version 1

Status: v0.1, VSOP87 payload only.

The container is a self-describing, mmap-friendly, little-endian binary file.
One file represents one theory variant (for example `vsop87a.octant`) and
contains many sections. A section is one `(body, coordinate, alpha)` series.

All multi-byte values are little-endian. All offsets are absolute byte offsets
from the beginning of the file. The file must be readable without alignment
assumptions: decoders use `from_le_bytes` on byte slices.

## 1. Terminology

| Term | Meaning |
|---|---|
| container | one `.octant` file |
| section | terms of one body, one coordinate component and one time exponent |
| term | `A * cos(B + C*T) * T^alpha` |
| `T` | Julian millennia TDB from J2000: `(JD - 2451545.0) / 365250` |
| payload | every byte after the 128-byte header |

The coordinate component index (`1..3`) is stored in the section record. The
coordinate *kind* (XYZ or LBR) is a property of the theory: for VSOP87,
`theory_id` 1/3/5 are XYZ and 2/4 are LBR. Version 0.1 does not repeat it per
section.

## 2. Header (128 bytes)

| Offset | Size | Field | Value / meaning |
|---:|---:|---|---|
| 0 | 8 | `magic` | `OCTANT\0\0` |
| 8 | 2 | `format_version` | `1` |
| 10 | 2 | `header_len` | `128` |
| 12 | 4 | `endianness` | `0x01020304` |
| 16 | 4 | `flags` | `0`; bit 0 would signal metadata (reserved) |
| 20 | 2 | `theory_id` | `1..=5` for VSOP87A..E |
| 22 | 2 | reserved | zero |
| 24 | 8 | `total_len` | file length, multiple of 8 |
| 32 | 8 | `section_table_offset` | `128` |
| 40 | 8 | `section_table_len` | `64 * section_count` |
| 48 | 4 | `section_count` | `> 0` |
| 52 | 4 | reserved | zero |
| 56 | 32 | `payload_sha256` | SHA-256 of `bytes[128..total_len]` |
| 88 | 8 | `metadata_offset` | `0` if absent |
| 96 | 8 | `metadata_len` | `0` if absent |
| 104 | 24 | reserved | zero |

Invariants:

- `header_len == 128`, `section_table_offset == 128`;
- `section_table_len == 64 * section_count`, `section_count > 0`;
- `total_len == file length`, `total_len % 8 == 0`;
- `terms_start = 128 + section_table_len`;
- every `term_offset >= terms_start`, is 8-aligned, and
  `term_offset + term_len <= metadata_offset` (or `<= total_len` without
  metadata);
- `metadata_offset == 0` if and only if `metadata_len == 0`; metadata is
  8-aligned, follows the terms and ends exactly at `total_len`;
- the header itself is not covered by `payload_sha256`; its fields are
  validated structurally.

The SHA-256 of the complete file is recorded only in the external
`SHA256SUMS`.

## 3. Section table (64 bytes per section)

| Offset | Size | Field |
|---:|---:|---|
| 0 | 2 | `body_id` |
| 2 | 1 | `frame` |
| 3 | 1 | `coordinate_system` (1 = XYZ, 2 = LBR) |
| 4 | 2 | `units` |
| 6 | 1 | `time_scale` |
| 7 | 1 | `kind` |
| 8 | 2 | `term_schema` |
| 10 | 1 | `alpha` |
| 11 | 1 | `coordinate` (component index `1..3`) |
| 12 | 2 | `term_size` |
| 14 | 2 | reserved (zero) |
| 16 | 8 | `validity_start` (JD in `time_scale`) |
| 24 | 8 | `validity_end` |
| 32 | 8 | `term_offset` |
| 40 | 8 | `term_len` |
| 48 | 8 | `term_count` |
| 56 | 8 | reserved (zero) |

The section record has no dedicated axis field in the published table. v0.1
stores the component at offset 11 (formerly reserved) and readers must accept a
zero there by falling back to offset 15, where early containers placed it.

Numeric identifiers:

| Field | Values |
|---|---|
| `frame` | 1 heliocentric ecliptic J2000; 2 heliocentric ecliptic of date; 3 barycentric ecliptic J2000 |
| `coordinate_system` | 1 XYZ; 2 LBR; 3 elements (future) |
| `coordinate` | 1..3: X/Y/Z for XYZ theories, L/B/R for LBR theories |
| `units` | 1 AU + rad; 2 AU + rad + dimensionless (elements, future); 3 km + rad (future) |
| `time_scale` | 1 TDB; 2 TT; 3 UTC |
| `kind` | 1 cosine series |
| `term_schema` | 1 (`A`, `B`, `C` as `f64`) |

Invariants:

- `body_id != 0`;
- `term_schema == 1`, `term_size == 24`, `term_len == term_count * term_size`,
  `term_count > 0`;
- `alpha <= 20` (v0.1 uses `0..=5`);
- `validity_start`/`validity_end` are finite and `start <= end`;
- section ranges do not overlap;
- sections are sorted by `(body_id, coordinate, alpha)` and the key strictly
  increases; `term_offset` increases in the same order;
- all sections of one `body_id` share frame, coordinate system, units, time
  scale and validity.

## 4. Term schema v1 (24 bytes per term)

| Offset | Size | Field |
|---:|---:|---|
| 0 | 8 | `A: f64` (AU or rad) |
| 8 | 8 | `B: f64` (rad) |
| 16 | 8 | `C: f64` (rad per Julian millennium) |

Contribution of a term of a section with exponent `alpha`:

```text
A * cos(B + C * T) * T^alpha
```

Terms are stored in the order of the source file (decreasing `|S| + |K|` for
VSOP87). `alpha` belongs to the section, not to the term.

`A` is recomputed as `sqrt(S^2 + K^2)` (mathematically `hypot(S, K)`) during
conversion; the square-root form is used because it is bit-for-bit
deterministic across platforms, unlike some `hypot` implementations. `B` and
`C` are taken from the source. The redundant `S`, `K` and the twelve integer
multipliers are validated during conversion and are not stored.

## 5. Body identifiers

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

The official VSOP87 body code `9` maps to EMB in version A and to the Sun in
version E. B/C/D have no code 9.

## 6. Theory identifiers

| `theory_id` | File | Frame | Coordinates | Bodies |
|---:|---|---|---|---|
| 1 | `vsop87a.octant` | heliocentric ecliptic J2000 | XYZ | Mercury..Neptune + EMB |
| 2 | `vsop87b.octant` | heliocentric ecliptic J2000 | LBR | Mercury..Neptune |
| 3 | `vsop87c.octant` | heliocentric ecliptic of date | XYZ | Mercury..Neptune |
| 4 | `vsop87d.octant` | heliocentric ecliptic of date | LBR | Mercury..Neptune |
| 5 | `vsop87e.octant` | barycentric ecliptic J2000 | XYZ | Sun + Mercury..Neptune |

Validity windows are conservative and per body, in years around J2000:
Mercury/Venus/Earth/Mars ±4000, Jupiter/Saturn ±2000, Uranus/Neptune ±6000,
EMB ±4000, Sun ±4000. EMB and the Sun have no published `p0`; the conservative
value is documented rather than invented.

## 7. Size

For VSOP87 v0.1:

- terms: `208_823 * 24 = 5_011_752` bytes;
- section table: `726 * 64 = 46_464` bytes;
- headers: `5 * 128 = 640` bytes;
- total: `5_058_856` bytes across the five files (≈ 4.82 MiB), no metadata.

## 8. Validation

A reader must validate, in order:

1. minimum length, magic, format version, endianness, header length;
2. `total_len == bytes.len()`, alignment, section-table bounds, no overflow;
3. each section: enums, `body_id`, `alpha`, schema/size, term length, offsets,
   alignment, bounds, non-overlap, validity, sort order;
4. `payload_sha256`;
5. metadata bounds.

All arithmetic must be checked; malformed input must produce a typed error, not
a panic.
