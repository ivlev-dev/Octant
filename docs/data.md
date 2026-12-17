# Data pipeline

Octant ships two analytical theories as a separate, deterministic data archive:

- **VSOP87** (Mercury…Neptune, EMB/Sun) in container format `format_version = 3`
  with `term_schema = 6` revision-3 linear per-term banks, five files;
- **ELP2000-82B** (the Moon) in container format `format_version = 3` with
  `term_schema = 6` revision-3 banks, one file.

The planetary theories **VSOP2013/VSOP2010/TOP2013/TOP2010 are fetch-only** and
are never committed, packaged or redistributed; see §8. The **JPL DE numerical
ephemerides** (`octant-jpl`, schema 7 Chebyshev banks) are also fetch-only and
converted locally from NAIF SPK kernels; see §8.1 and [`jpl.md`](jpl.md).

Everything in this document is offline and reproducible. Raw files are vendored
byte-for-byte; the converters never edit them. The wire formats are specified in
[`container.md`](container.md); licensing in [`licenses.md`](licenses.md);
security in [`../THREAT_MODEL.md`](../THREAT_MODEL.md).

## 1. Layout

```text
data/vsop87/
├── README, vsop87.doc, vsop87.chk    # upstream documentation, byte-exact
├── PROVENANCE.md                     # source, date, citation, hashes
├── SHA256SUMS                        # raw files (45 entries)
├── VSOP87A.ear … VSOP87E.sun         # 42 raw series files
└── octant/                           # generated, committed
    ├── vsop87a.octant … vsop87e.octant   # v3, schema-6 rev3 linear per-term
    ├── manifest.toml
    └── SHA256SUMS                    # containers + manifest

data/elp82b/
├── ELP1 … ELP36                      # raw series, byte-exact
├── README, elp82b.ps                 # upstream documentation
├── PROVENANCE.md
├── SHA256SUMS                        # raw files (38 entries)
└── octant/                           # generated, committed
    ├── elp82b.octant                 # container v3, 36 sections
    ├── manifest.toml
    └── SHA256SUMS
```

The generated directories are committed so that `check` can compare against
them byte-for-byte. They are also the payload of the release archive.

## 2. Reproducing

```bash
# VSOP87 raw -> data/vsop87/octant + manifest + checksums
cargo xtask convert
cargo xtask check

# ELP2000-82B raw -> data/elp82b/octant + manifest + checksums
cargo xtask elp82b convert
cargo xtask elp82b check

# The same VSOP87 pipeline, spelled explicitly
cargo xtask vsop87 convert6
cargo xtask vsop87 check6
```

`cargo xtask check` performs, in order:

1. verifies that `data/vsop87/` contains exactly the expected 45 files
   (42 series + `README` + `vsop87.doc` + `vsop87.chk`) plus its metadata;
2. verifies every SHA-256 in `data/vsop87/SHA256SUMS`;
3. re-parses and re-validates every raw line;
4. rebuilds all five containers in memory;
5. compares them byte-for-byte with the committed files;
6. regenerates `manifest.toml` and compares it textually;
7. validates every container independently (header, table, bounds, alignment,
   ordering, payload checksum);
8. verifies `data/vsop87/octant/SHA256SUMS`.

`cargo xtask elp82b check` is the analogous pass for ELP2000-82B: 36 raw files,
record layouts A/B/C, 37 872 terms, one v3 schema-6 revision-3 container with
36 sections. `convert` writes atomically (temporary file + rename).

`cargo xtask convert` and `cargo xtask check` are aliases for
`cargo xtask vsop87 convert6`/`check6`. They emit and verify the committed
schema-6 revision-3 containers in `data/vsop87/octant/`. `check6` checks raw
SHA-256, byte-for-byte reproducibility, container structure and bit-for-bit term
parity (`S=0` via `ZERO_S`, `C=A`, `phi0=B`, `phi1=C`, `alpha`).

`cargo xtask elp82b convert`/`check` own the committed schema-6 revision-3 Moon
container (`convert6`/`check6` are aliases). `check` verifies raw hashes,
deterministic rebuild, structural parsing, per-section layout/flags, bit-for-bit
term parity against the raw parser and the audit-only period/`phi1` cross-check.
The container has 36 sections and 37 872 terms; see §4.

The raw-format details, anomalies and per-file hashes are in
[`elp2000.md`](elp2000.md) and `data/*/PROVENANCE.md`.

## 3. Raw formats

### VSOP87

Fixed-width Fortran records, 132 printable ASCII columns per line:

```text
header: 17x,i1,4x,a7,12x,i1,17x,i1,i7
term:   1x,4i1,i5,12i3,f15.11,2f18.11,f14.11,f20.11
```

The parser enforces 132 columns after `\n`/`\r\n`, no tabs, BOM or non-ASCII;
header letter/version against the file variant, body name, coordinate tag
(`XYZ`/`LBR`), frame text; `coord` 1..=3, `alpha` 0..=5, sequential term
numbers, unique `(coord, alpha)`; term codes equal to the header; finite
coefficients; `A = sqrt(S² + K²)` (mathematically `hypot(S, K)`; the writer uses
`sqrt` for byte-for-byte reproducibility) and `C = |Σ aᵢ λᵢ′|` within tolerance; terms
sorted by non-increasing `|S| + |K|`. Aggregate counts: A 42 520, B 35 080,
C 47 766, D 31 577, E 51 880 terms, 726 sections, 208 823 terms.

### ELP2000-82B

Three fixed-column layouts (the first record of each file is a header and is
skipped):

- `ELP1`–`ELP3` (layout A, 99 columns): `4I3, 2X, F13.5, 6(2X, F10.2)` —
  multipliers, amplitude, six partials;
- `ELP4`–`ELP9`, `ELP22`–`ELP36` (layout B, 45 columns):
  `5I3, 1X, F9.5, 1X, F9.5, 1X, F9.3` — ζ, D, l′, l, F, phase, amplitude,
  period;
- `ELP10`–`ELP21` (layout C, 63 columns): eleven integer multipliers, phase,
  amplitude, period.

Parsing must be column-based: negative integers are printed flush against their
neighbours. `ELP34`–`ELP36` are multiplied by `t²` even though their headers omit
the suffix; the notice wins over the header. See [`elp2000.md`](elp2000.md) for
the full anomaly list and verification report.

## 4. Conversion decisions

- VSOP87 containers use `format_version = 3`, `term_schema = 6`,
  `time_unit = 1`, `bank_mode = 2` and a 192-byte `OCTBANK3` bank
  (`bank_version = 3`) with flags `LINEAR | PER_TERM_PHI | ZERO_S`: the
  sine plane is logically zero and omitted, leaving `C`, `phi0`, `phi1` planes
  and no shared table. The five files store 208 823 terms in 726 sections and
  total 5 296 256 B (A 1 081 280, B 895 424, C 1 200 448, D 813 376,
  E 1 305 728). The VSOP87, planetary and lunar converters share
  `xtask/src/container6.rs`; this is the only layout the reader accepts.
- `elp82b.octant` uses `format_version = 3` (`theory_id = 10`, geocentric
  ecliptic J2000, LBR, arcsec + km). Main-problem sections carry calibration
  (`cal_kind = 1`, five partials); perturbation sections carry 4..11 arguments
  and no period in the shipped container. `series_id` is the ELP file number
  1..36.
- The committed ELP container is `term_schema = 6`, `bank_version = 3` with
  `time_unit = 2` (Julian century): multi-argument banks for ELP1–3
  (`bank_mode = 3`; flags
  `MULTI_ARG | HAS_COEFS | HAS_CAL | ZERO_B | ZERO_CAL_B`, stored `A`, `m`,
  six `B1..B6` coefficients and five partials; the phase and `cal.b` planes are
  logical zeros so `cal.b = 0` while partials still apply) and linear per-term
  banks for ELP4–36 (`bank_mode = 2`; flags
  `LINEAR | PER_TERM_PHI | ZERO_C`, `S = A`, `C = 0` logical zero,
  `phi0 = B + Σ m_j·c_j0`, `phi1 = Σ m_j·c_j1`). The raw period column is
  audit-only, is not stored in the linear bank and is cross-checked by the
  converter. Its measured size is 1 134 976 B, SHA-256
  `4dc35c6d24a8973236e361dba0249f8fe4053aaf4d0415ba93224fecba5eaed4`
  (payload `a586d037ab5be58bf1c5d1649586b6381f3dd2dbe5c3e924a6138348a6146d63`).
  The committed containers total 6 431 232 B (VSOP87 + ELP82B).
- `A` for VSOP87 is written as `sqrt(S² + K²)` for bit-for-bit determinism;
  ELP amplitudes are stored raw and calibrated by the evaluator.
- Empty series are absent; the evaluator contributes zero. Validity windows are
  conservative and per body: VSOP87 Mercury/Venus/Earth/Mars ±4000 years,
  Jupiter/Saturn ±2000, Uranus/Neptune ±6000, EMB/Sun ±4000; ELP2000-82B
  ±4000 years around J2000.
- No container has a metadata blob in the current writers; `manifest.toml` is
  the human-readable metadata source.
- Dataset-level validation checks validity windows at runtime. The container
  parser rejects non-finite/inverted bounds as `DataError::InvalidSection`;
  `octant-planetary` additionally returns `DataError::InvalidValidity { body_id }`
  for a non-finite/inverted stored window and
  `DataError::TheoryWindowMismatch { body_id }` when a stored boundary is more
  than **400 days** away from the documented theory window.

## 5. Manifests

Each generated directory has its own `manifest.toml`:

- VSOP87: `format_version = 3`, five `[[dataset]]` blocks (one per variant),
  each with `term_schema = 6`, `time_unit = "millennium"`, `bank_mode = 2`,
  sections, counts, whole-file and payload SHA-256, and the sorted source file
  list; `term_layout = "schema6-rev3-linear-per-term"`, `bank_version = 3`;
- ELP2000-82B: `format_version = 3`, one dataset, 36 `[[source]]` entries and
  the calibration block. The ELP manifest records `container = "v3"`,
  `term_schema = 6`, `bank_version = 3`, `term_layout = "schema6-rev3"`, and
  the phase-reduction rule.

Both are generated; never edit them by hand. `cargo xtask check` and
`cargo xtask elp82b check` regenerate and compare them.

They share a file name in the repository, so the release archive renames them to
`manifest-vsop87.toml` and `manifest-elp82b.toml`. The archive also ships a
merged `manifest.toml` index for consumers that expect a single file: it lists
the six datasets with their theory id, container format, byte size and SHA-256,
and points at the theory manifest for detail. It is generated by
`scripts/package-data.sh` from the staged bytes, not by `xtask`, and contains no
timestamp.

The library does not read manifests at run time; they are provenance and
inspection aids.

## 6. Release archive v3

```bash
./scripts/package-data.sh            # reproducibility checks + archive
./scripts/package-data.sh --no-check # skip cargo xtask checks only
```

produces:

```text
dist/octant-data-v3.tar.zst
dist/SHA256SUMS
```

Contents (fixed ASCII order, flat, no directories):

| File | Role |
|---|---|
| `NOTICE` | code and data attribution, risk acceptance |
| `PROVENANCE-vsop87.md` | VSOP87 source, hashes, verification |
| `PROVENANCE-elp82b.md` | ELP2000-82B source, hashes, verification |
| `SHA256SUMS` | digests of the six containers and three manifests |
| `manifest.toml` | merged index of the six datasets (theory, format, size, SHA-256) |
| `manifest-vsop87.toml` | generated VSOP87 metadata |
| `manifest-elp82b.toml` | generated ELP2000-82B metadata |
| `vsop87a.octant` … `vsop87e.octant` | v3, schema-6 rev3 linear per-term |
| `elp82b.octant` | v3, schema-6 rev3 (multi-arg + linear) |

That is 13 files. `SHA256SUMS` covers the nine payload files (six containers,
three manifests); `NOTICE`, the two `PROVENANCE` files and `SHA256SUMS` itself
are not listed, matching the archive convention.

Determinism: entries are written in fixed order with mode 0644, uid/gid 0,
mtime 0 and empty owner names (ustar), then compressed with single-threaded
`zstd -19`. The merged index is built from the staged bytes, so it is
reproducible too. The script builds the archive **twice** and aborts if the
bytes differ. `--no-check` skips only the `cargo xtask` rebuild checks; source
checksums are always verified. No network access is used.

After building, the script verifies `dist/SHA256SUMS`, then runs
`scripts/verify-data.sh --quiet`, which independently checks the member
allowlist, deterministic metadata, the internal checksums, every container
header (format version 3, `term_schema = 6`, `bank_version = 3`, known flags
`0x1FFF`, zero/interleaved rules and `u16` indices), the exact container sizes
and both the merged and theory manifests. The current release archive is
`octant-data-v3.tar.zst` (2 973 500 bytes, SHA-256
`5f5218991eb01e257bbf9d77efca1d92d7a3c879c403db9aad895e15948a8f98`);
the extracted payload is 6 684 654 bytes across the 13 files, and
`dist/SHA256SUMS` covers only that archive. The archive name keeps the `v3`
suffix because it is the container `format_version`, not a schema revision.

### Verify

```bash
./scripts/verify-data.sh                       # default dist v3 archive
./scripts/verify-data.sh path/to/archive.tar.zst
```

The verifier rejects any extra or missing member, a path separator, a symlink,
a non-regular file, wrong mode/owner/mtime, a name containing `vsop2013`,
`vsop2010`, `top2013` or `top2010`, a checksum mismatch, a bad magic/version/
endianness marker, an unaligned or out-of-bounds container, and a payload hash
that disagrees with the header. It does not extract to disk.

### Install

```bash
mkdir -p "$HOME/.local/share/octant"
tar --zstd -xf octant-data-v3.tar.zst -C "$HOME/.local/share/octant"
cd "$HOME/.local/share/octant" && sha256sum -c SHA256SUMS
export OCTANT_DATA_DIR="$HOME/.local/share/octant"
```

The archive is flat, so the same `OCTANT_DATA_DIR` serves VSOP87 and the Moon;
the manifests and provenance files sit next to the containers but are not read
by the loader.

The archive is **not** embedded in any `.crate`;
`scripts/check-crate-contents.sh` fails if data paths, `*.octant` or
`*.tar.zst` appear in a package listing.

## 7. Runtime lookup and security

- `OCTANT_DATA_DIR` selects the data root. The loader opens `vsop87a.octant` …
  `vsop87e.octant`, `elp82b.octant`, the four planetary containers
  (`vsop2013/vsop2010/top2013/top2010.octant`) and the fetch-only JPL DE
  container `jpl_de.octant` inside it by exact name.
- Explicit paths: `OCTANT_VSOP87A_FILE` … `OCTANT_VSOP87E_FILE`,
  `OCTANT_ELP82B_FILE`, `OCTANT_PLANETARY_FILE`, `OCTANT_JPL_FILE`, or the API
  `open_path`.
  The environment variables are resolved through `DataRoot::from_env()`, so
  `OCTANT_DATA_DIR` is required whenever one of them is set (otherwise
  `LoadError::DataDirRequiredForExplicitPath`). The path must stay inside the
  canonical root: absolute/`..` escapes and other paths outside the root return
  `LoadError::PathNotAllowed`; symlinks/reparse points return
  `LoadError::SymlinkNotAllowed`.
- Files are opened read-only and mapped read-only. Device/inode/size/mtime are
  compared before opening, after opening and after mapping. The payload SHA-256
  is verified by `Container::parse(Verify::Payload)`. On x86/x86-64 the pinned
  `sha2` crate selects SHA-NI at run time when available and falls back to its
  software implementation otherwise; the `asm` feature is not enabled. A
  mapping failure keeps the OS cause in `LoadError::MmapFailed { path, source }`,
  exposed by `std::error::Error::source()`.
- Validation is **allocation-free on the sequential path** in every `no_std`
  build, in the default `std` build without `parallel`, and for small
  containers even when `parallel` is enabled. `octant-data` has an opt-in
  `parallel` feature (`parallel = ["std", "dep:rayon"]`, pinned
  `rayon = "=1.12.0"`), propagated by the `parallel` feature of `octant`,
  `octant-vsop87`, `octant-elp2000` and `octant-planetary` (default on only in
  the `octant` facade). With `std` + `parallel`, containers of at least
  **2 MiB** with at least **2 sections** validate their independent
  per-section checks on the rayon pool, collect the per-section results in
  table order and run the cross-section checks (term-range overlap,
  shared-table ownership/equality, key ordering, per-body metadata) sequentially,
  so the reported error is the first one in table order, identical to the
  sequential path. `Verify::Payload` on that path overlaps the payload SHA-256
  with structural validation; a structural error still takes priority over
  `ChecksumMismatch`. The parallel path allocates a small result vector
  (`~42 KiB` for VSOP2013's 592 sections) and, on first use in a process, the
  rayon pool's worker threads; the returned `Container` itself owns no heap
  storage. In the shipped data the large planetary containers (VSOP2013
  52.40 MB, VSOP2010 50.77 MB, TOP2013 6.75 MB, TOP2010 5.46 MB) use the
  parallel path, while VSOP87 (0.81–1.31 MB) and ELP2000-82B (1.13 MB) stay
  below the 2 MiB threshold on the sequential path. See
  [`container.md`](container.md#10-validation) and
  [`benchmarks.md`](benchmarks.md#load-time-validation-and-overlap-p6-2026-12).
- All four theory loaders (`octant-vsop87`, `octant-elp2000`,
  `octant-planetary`, `octant-jpl`) default to `Verify::Payload`: `File::open*` /
  `File::open_from_env` verify the payload SHA-256 once per handle (cached in a
  `OnceLock`) before `File::dataset()` returns; repeated `dataset()` calls
  reuse the digest but re-run structural/theory validation. Keep the returned
  `Dataset`/`Elp82b`/`Planetary` rather than calling `dataset()` in a hot loop.
  The `File::*_with_verify(..., Verify::HeaderOnly)` constructors are an
  explicit opt-in fast start-up path for a trusted, immutable data directory:
  they skip **only** the payload SHA-256 (the structural parser, path
  confinement and mmap/`stat` checks still run). In `HeaderOnly` mode
  `File::dataset()` does not check the checksum and `File::payload_verified()`
  stays `false`; call `File::verify_payload()` later to check and cache the
  digest. `File::verify_mode()` reports the requested mode. For manual parsing
  use `Container::parse(bytes, Verify::Payload)`.
- The per-file limit is 128 MiB. This is a resource limit, not a security
  boundary: it bounds `mmap` address space and parser work, while the trust
  boundary is the path allowlist plus the checksum. The largest containers
  (VSOP2013 52.40 MB and VSOP2010 50.77 MB) fit well inside it. Special files,
  empty files and symlinks are rejected.
- Every shipped archive container is `format_version = 3`, `term_schema = 6`
  revision 3. The fetch-only JPL DE containers are also `format_version = 3`
  but use `term_schema = 7` (`OCTCHEB1` revision 1). Any other format version,
  term schema or bank revision is rejected with `UnsupportedVersion`,
  `UnsupportedTermSchema` or `UnsupportedBankVersion` when the dataset is
  built; a shared argument table above 65 536 entries is rejected with
  `DataError::BadSharedArgumentCount { found }`. Schema-7 banks additionally
  reject misalignment, non-finite coefficients/descriptors, overlapping or
  unsorted records, reserved/padding bytes and mismatched section validity as
  described in [`container.md`](container.md#8-term-schema-7--chebyshev-bank).
- Treat the data directory as immutable. Truncating a file after `mmap` can
  raise `SIGBUS`; this is a documented residual risk. Use the `copy-fallback`
  feature or a read-only mount if that matters.
- On Unix the final component is opened with `O_NOFOLLOW` plus symlink checks.
  On Windows reparse points are checked before open, but a final-component swap
  between that check and `open` remains a documented residual
  (`THREAT_MODEL.md` T-02); Windows is outside the release matrix.
- No network access at build or run time.

The full model, including what a local attacker outside the trust boundary can
do, is in [`../THREAT_MODEL.md`](../THREAT_MODEL.md).

## 8. Fetch-only planetary data

VSOP2013, VSOP2010, TOP2013 and TOP2010 are **not** vendored, not in the
archive, not in any crate and not in the fuzz corpus:

```bash
./scripts/fetch-planetary-data.sh /tmp/octant-planetary-data
# schema-6 revision 3 is the only layout `convert` writes
cargo xtask planetary convert --raw /tmp/octant-planetary-data --out /tmp/octant-planetary-out
# point OCTANT_DATA_DIR at the chosen directory; an explicit
# OCTANT_PLANETARY_FILE must stay inside it
export OCTANT_DATA_DIR=/tmp/octant-planetary-out
# export OCTANT_PLANETARY_FILE=/tmp/octant-planetary-out/vsop2013.octant
```

`convert` writes the unified schema-6 revision-3 `OCTBANK3` bank
(`bank_version = 3`): a 192-byte header, `time_unit = 1` (Julian millennium),
`bank_mode = 1` (linear-shared), the deduplicated `(φ0, φ1)` table once per body
(bounded to `1..=65 536` entries), `u16` index per term, and terms stably sorted
by argument index. The 27 all-zero-sine sections set `ZERO_S` (cosine plane +
index, 10 B/term); the remaining 1 910 sections use `INTERLEAVED_SC` with
`[S_i, C_i]` pairs plus a `u16` index (18 B/term). The four containers total
115 371 456 B (110.03 MiB, 115.37 MB): VSOP2013 52 402 008 B, VSOP2010
50 767 768 B, TOP2013 6 746 248 B, TOP2010 5 455 432 B (5 745 234 terms).
`cargo xtask planetary check` verifies that layout and rejects any other.
`dump <file>` prints the `term_schema` and, with `--terms`, the size of a
section's shared table.

Every dataset loader accepts only `format_version = 3`, `term_schema = 6`
revision 3; older layouts are rejected at load time.
Tests and benchmarks use `OCTANT_PLANETARY_DIR` and default to
`/tmp/octant-planetary-out` (raw reference files: `OCTANT_PLANETARY_DATA`,
default `/tmp/octant-planetary-data`); the scheduled workflow converts to
revision 3 under `/tmp` as well.

The fetch script pins SHA-256 digests for all upstream files and writes only to
the requested scratch directory. The converter refuses to write its output
inside a repository. IMCCE requires authorisation to reproduce these data and
restricts commercial/professional use; see [`licenses.md`](licenses.md) §4.

### CI: synthetic in pull requests, official in the scheduled run

The official series are large (~700 MB of raw files) and licence-restricted, so
they are not a pull-request dependency. The numerical coverage is split:

| suite | data | runs |
|---|---|---|
| `crates/octant-planetary/tests/structural.rs` | generated in memory | every push/PR (`ci.yml`) |
| `crates/octant-planetary/tests/reference_synthetic.rs` | generated in memory | every push/PR (`ci.yml`) |
| `crates/octant-planetary/tests/schema6.rs` | generated in memory; real containers when present | every push/PR (`ci.yml`) |
| `crates/octant-planetary/tests/reference.rs` | official `.ctl` + converted containers | `.github/workflows/planetary-reference.yml` (weekly + `workflow_dispatch`) |

`reference_synthetic.rs` builds a schema-6 revision-3 container from fixed
coefficients: one constant argument and three periodic ones, shared by 18 terms
across all six elements (`a, l, k, h, q, p`) and both time powers. It checks
the elements against a hand sum over the shared argument table and the state
against an independent classical Kepler solution; the published Pluto `.ctl`
vector pins the element convention. A regression in the argument gather or in
`ELLXYZ` therefore fails without any IMCCE file. The structural test keeps the
container parser, schema and validation errors covered.

The scheduled/manual workflow exists because the official `.ctl` grids and the
long-range Chebyshev vectors are the only external numerical oracle. It
downloads the raw series into `/tmp`, converts them into `/tmp`, runs
`tests/reference.rs`, and uploads nothing: no data is committed, cached or
redistributed. `tests/reference.rs` is a no-op when the data are absent, so the
workflow also asserts that all four containers exist.

Local equivalent (everything outside the repository):

```bash
scripts/fetch-planetary-data.sh /tmp/octant-planetary-data
cargo xtask planetary convert --raw /tmp/octant-planetary-data --out /tmp/octant-planetary-out

# official .ctl grid + long-range vectors (the scheduled workflow)
OCTANT_PLANETARY_DIR=/tmp/octant-planetary-out \
OCTANT_PLANETARY_DATA=/tmp/octant-planetary-data \
  cargo test -p octant-planetary --release --test reference -- --nocapture

# data-free suites used by pull-request CI
cargo test -p octant-planetary --test structural --test reference_synthetic --test schema6

rm -rf /tmp/octant-planetary-data /tmp/octant-planetary-out
```

Without `OCTANT_PLANETARY_DIR` the planetary tests and benchmarks look in
`/tmp/octant-planetary-out`; use the variable when the containers live
elsewhere. The `.ctl` files are read from `OCTANT_PLANETARY_DATA` (default
`/tmp/octant-planetary-data`). The `System` test/bench for `octant` defaults to
`/tmp/opencode/planetary-out`.

## 8.1 Fetch-only JPL DE kernels

JPL DE kernels (`de440s`, `de440`, `de441_part-1/2`, `de442s`, `de442`, older
`de4xx`) are **not** vendored, packaged or redistributed. Fetch them to a
scratch directory and convert to schema-7 Chebyshev containers:

```bash
./scripts/fetch-jpl-ephemeris.sh --dest /tmp/jpl-kernels --de440s
cargo xtask jpl convert --raw /tmp/jpl-kernels/de440s.bsp --out /tmp/jpl-out/de440s.octant
# DE441: both parts into one container (later input wins on overlaps)
cargo xtask jpl convert \
  --raw /tmp/jpl-kernels/de441_part-1.bsp /tmp/jpl-kernels/de441_part-2.bsp \
  --out /tmp/jpl-out/de441.octant
export OCTANT_DATA_DIR=/tmp/jpl-out
# optional explicit name inside OCTANT_DATA_DIR:
export OCTANT_JPL_FILE=/tmp/jpl-out/de440s.octant
```

`fetch-jpl-ephemeris.sh` checks `Content-Length`, computes SHA-256 locally and
writes `<file>.sha256` and `SHA256SUMS.jpl`; it reuses a cached file only when
size and digest still match. `xtask jpl convert` reads binary DAF/SPK little-
or big-endian type-2/type-3 segments in frame 1, merges all segments by
`(target, center)` (multi-part inputs are supported) and writes one
`OCTCHEB1` bank per pair with a JSON provenance metadata blob (source names,
bytes, SHA-256, per-section counts). The container is `theory_id = 12`,
`term_schema = 7`; `octant-jpl` never extrapolates and reports
`EvalError::OutOfRange` outside a required segment's records. See
[`jpl.md`](jpl.md) for units, frames, body derivation, the barycentre caveat
for giant planets/Pluto and verification against JPL Horizons.

## 9. Fuzzing and integrity checks

```bash
./fuzz/run-fuzz-like.sh           # deterministic parser harness
./scripts/check-crate-contents.sh # no data in published crates
```

The fuzz corpus is generated from the committed schema-6 revision-3 containers
(five VSOP87 files and `elp82b.octant`); it never uses fetch-only data or legacy
fixtures. `python3 fuzz/scripts/make-corpus.py` writes 4 845 seeds. Details and
the cargo-fuzz targets (`container`, `container_v3`, `theories`) are in
[`../fuzz/README.md`](../fuzz/README.md). Fuzz inputs and tiny synthetic
containers are below the 2 MiB parallel-validation threshold, so they always
exercise the sequential allocation-free parser path even with `parallel`
enabled.

## 10. Licensing

Code: `MIT OR Apache-2.0`. Data: VSOP87 and ELP2000-82B are treated as public
domain by risk acceptance, redistributed unmodified with attribution and **not**
relicensed. Planetary VSOP/TOP data are fetch-only. Read [`licenses.md`](licenses.md)
and `NOTICE` before redistributing anything.
