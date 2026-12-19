# Data pipeline (v5 universal containers)

Octant ships two analytical theories as a separate, deterministic data archive:

- **VSOP87** (Mercury…Neptune, EMB/Sun) in universal v5 containers
  (`format_version = 5`, `term_schema = 8`, analytical `OCTBANK4`,
  `bank_version = 4`, chunked SHA-256), five files;
- **ELP2000-82B** (the Moon) in a v5 container with the same `OCTBANK4` bank,
  one file.

All four container families (VSOP87, ELP2000-82B, fetch-only planetary
theories, fetch-only JPL DE/SPK) use the **same v5 container format**; the
difference is the bank kind: analytical `OCTBANK4` for series and numerical
`OCTNUM4` for SPK ephemerides. v5 changes only the integrity tree (4 MiB
chunk digests + domain-separated root in `payload_sha256`, header flag bit 2,
`chunk_table_offset` at header bytes `120..128`, chunk table and padding after
the content); section records, bank headers and payload layouts are unchanged
from v4, and legacy v1..v4 containers are rejected. The planetary theories
**VSOP2013/VSOP2010/TOP2013/TOP2010 are fetch-only** and never committed,
packaged or redistributed; **JPL DE kernels** are also fetch-only and converted
locally; see §8 and [`jpl.md`](jpl.md).

Everything here is offline and reproducible. Raw files are vendored
byte-for-byte; converters never edit them. Wire formats are specified in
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
    ├── vsop87a.octant … vsop87e.octant   # v5, OCTBANK4 linear per-term
    ├── manifest.toml
    └── SHA256SUMS                    # containers + manifest

data/elp82b/
├── ELP1 … ELP36                      # raw series, byte-exact
├── README, elp82b.ps                 # upstream documentation
├── PROVENANCE.md
├── SHA256SUMS                        # raw files (38 entries)
└── octant/                           # generated, committed
    ├── elp82b.octant                 # v5, 36 sections
    ├── manifest.toml
    └── SHA256SUMS
```

The generated directories are committed so `check` can compare them
byte-for-byte; they are also the payload of the release archive.

## 2. Reproducing

```bash
cargo xtask convert                 # VSOP87 raw -> data/vsop87/octant + manifest + checksums
cargo xtask check                   # raw hashes + deterministic rebuild + validation

cargo xtask elp82b convert           # ELP2000-82B raw -> data/elp82b/octant
cargo xtask elp82b check

# The same VSOP87 pipeline, spelled explicitly:
cargo xtask vsop87 convert6
cargo xtask vsop87 check6
```

`cargo xtask check` performs, in order:

1. verifies that `data/vsop87/` contains exactly the 45 expected files
   (42 series + `README` + `vsop87.doc` + `vsop87.chk`) plus metadata;
2. verifies every SHA-256 in `data/vsop87/SHA256SUMS`;
3. re-parses and re-validates every raw line;
4. rebuilds all five v5 containers in memory;
5. compares them byte-for-byte with the committed files;
6. regenerates `manifest.toml` and compares it textually;
7. validates every container independently (header, table, bounds, alignment,
   ordering, `OCTBANK4` bank, chunk table and root checksum);
8. verifies `data/vsop87/octant/SHA256SUMS`.

`cargo xtask elp82b check` is the analogous pass for ELP2000-82B: 36 raw files,
record layouts A/B/C, 37 872 terms, one v5 container with 36 sections.
`convert` writes atomically (temporary file + rename).

`cargo xtask convert`/`check` are aliases for `cargo xtask vsop87
convert6`/`check6`; they emit and verify the committed `OCTBANK4` containers
and check raw hashes, byte-for-byte reproducibility, container structure and
bit-for-bit term parity (`S=0` via `ZERO_S`, `C=A`, `phi0=B`, `phi1=C`,
`alpha`).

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
`sqrt` for byte-for-byte reproducibility) and `C = |Σ aᵢ λᵢ′|` within
tolerance; terms sorted by non-increasing `|S| + |K|`. Aggregate counts:
A 42 520, B 35 080, C 47 766, D 31 577, E 51 880 terms; 726 sections; 208 823
terms.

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

- VSOP87 containers use `format_version = 5`, `term_schema = 8`,
  `time_unit = 1`, `bank_mode = 2` and a 192-byte `OCTBANK4` bank
  (`bank_version = 4`) with flags `LINEAR | PER_TERM_PHI | ZERO_S`: the sine
  plane is logically zero and omitted, leaving `C`, `phi0`, `phi1` planes and
  no shared table. The five files store 208 823 terms in 726 sections and total
  **5 308 032 B** (A 1 083 776, B 897 600, C 1 202 752, D 815 680,
  E 1 308 224; v4 was 5 307 712 B, so each file adds 64 B: header integrity
  fields + one 32-byte chunk digest + 32-byte zero pad). Content bytes are
  byte-identical to v4 and the v4 bank payload to schema-6 revision 3. The
  VSOP87, planetary and lunar converters share `xtask/src/container4.rs`.
- `elp82b.octant` uses `format_version = 5` (`theory_id = 10`, geocentric
  ecliptic J2000, LBR, arcsec + km). Main-problem sections carry calibration
  (`cal_kind = 1`, five partials); perturbation sections carry 4..11 arguments
  and no period in the shipped container. `series_id` is the ELP file number
  1..36. It is **1 135 616 B** (v4 was 1 135 552 B, +64 B), 36 sections,
  37 872 terms; file SHA-256
  `2a0278556c35ecac86fb679c733735a21a4fe45beaa9c2319dfa0d1c43440ae0`;
  payload root SHA-256
  `6c35f1dbceed55a874deee455005da49f358a1006f3212fa91fa569e589efd59`.
- The committed ELP container is `term_schema = 8`, `bank_version = 4` with
  `time_unit = 2` (Julian century): multi-argument banks for ELP1–3
  (`bank_mode = 3`; flags
  `MULTI_ARG | HAS_COEFS | HAS_CAL | ZERO_B | ZERO_CAL_B`, stored `A`, `m`,
  six `B1..B6` coefficients and five partials; the phase and `cal.b` planes are
  logical zeros so `cal.b = 0` while partials still apply) and linear per-term
  banks for ELP4–36 (`bank_mode = 2`; flags
  `LINEAR | PER_TERM_PHI | ZERO_C`, `S = A`, `C = 0` logical zero,
  `phi0 = B + Σ m_j·c_j0`, `phi1 = Σ m_j·c_j1`). The raw period column is
  audit-only, is not stored in the linear bank and is cross-checked by the
  converter.
- Committed containers total **6 443 648 B** (VSOP87 + ELP82B; +384 B over
  v4: 6 files × 64 B).
- `A` for VSOP87 is written as `sqrt(S² + K²)` for bit-for-bit determinism;
  ELP amplitudes are stored raw and calibrated by the evaluator.
- Empty series are absent; the evaluator contributes zero. Validity windows are
  conservative and per body: VSOP87 Mercury/Venus/Earth/Mars ±4000 years,
  Jupiter/Saturn ±2000, Uranus/Neptune ±6000, EMB/Sun ±4000; ELP2000-82B
  ±4000 years around J2000.
- No analytical container has a metadata blob in the current writers;
  `manifest.toml` is the human-readable metadata source. Numerical containers
  (`xtask spk convert`) do write a JSON provenance metadata blob.
- Dataset-level validation checks validity windows at runtime. The container
  parser rejects non-finite/inverted bounds as `DataError::InvalidSection`;
  `octant-planetary` additionally returns `DataError::InvalidValidity { body_id }`
  for a non-finite/inverted stored window and
  `DataError::TheoryWindowMismatch { body_id }` when a stored boundary is more
  than **400 days** away from the documented theory window.

## 5. Manifests

Each generated directory has its own `manifest.toml`:

- VSOP87: `format_version = 5`, `container = "v5"`, `term_schema = 8`,
  `term_layout = "octant-v5-linear-per-term"`, `bank_version = 4`, five
  `[[dataset]]` blocks (one per variant), each with `term_schema = 8`,
  `time_unit = "millennium"`, `bank_mode = 2`, sections, counts, whole-file and
  payload-root SHA-256, and the sorted source file list;
- ELP2000-82B: `format_version = 5`, `container = "v5"`, `term_schema = 8`,
  `bank_version = 4`, `term_layout = "octant-v5-analytical"`, one dataset, 36
  `[[source]]` entries and the calibration block, plus the phase-reduction rule.

Both are generated; never edit them by hand. `cargo xtask check` and
`cargo xtask elp82b check` regenerate and compare them.

They share a file name in the repository, so the release archive renames them to
`manifest-vsop87.toml` and `manifest-elp82b.toml`. The archive also ships a
merged `manifest.toml` index for consumers that expect a single file: it lists
the six datasets with theory id, container format, byte size and SHA-256, and
points at the theory manifest for detail. It is generated by
`scripts/package-data.sh` from the staged bytes, not by `xtask`, and contains no
timestamp. The library does not read manifests at run time; they are provenance
and inspection aids.

## 6. Release archive v5

```bash
./scripts/package-data.sh             # reproducibility checks + archive
./scripts/package-data.sh --no-check  # skip cargo xtask checks only
```

produces:

```text
dist/octant-data-v5.tar.zst
dist/SHA256SUMS
```

Contents (fixed ASCII order, flat, no directories):

| File | Role |
|---|---|
| `NOTICE` | code and data attribution, risk acceptance |
| `PROVENANCE-vsop87.md` | VSOP87 source, hashes, verification |
| `PROVENANCE-elp82b.md` | ELP2000-82B source, hashes, verification |
| `SHA256SUMS` | digests of the six containers and three manifests |
| `manifest.toml` | merged index of the six datasets |
| `manifest-vsop87.toml` | generated VSOP87 metadata |
| `manifest-elp82b.toml` | generated ELP2000-82B metadata |
| `vsop87a.octant` … `vsop87e.octant` | v5, `OCTBANK4` linear per-term |
| `elp82b.octant` | v5, `OCTBANK4` (multi-arg + linear) |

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
allowlist, deterministic metadata, internal checksums, every container header
(`format_version = 5`, required `CHUNKED_SHA256` flag, `term_schema = 8`,
128-byte sections, `OCTBANK4` with `bank_version = 4`, known flags `0x1FFF`,
zero/interleaved rules and `u16` indices, `chunk_table_offset`, chunk table
and root), the exact container sizes and both the merged and theory manifests
(`container = "v5"`, v5 `term_layout`).
The current release archive is **`octant-data-v5.tar.zst` — 2 974 922 bytes**,
SHA-256
`e3909c30120cb1320d13e9b72101fcd40feeee5e435fb4607f0573578463e1ee`;
`dist/SHA256SUMS` covers only that archive. The `v5` suffix is the container
`format_version` (= `term_schema = 8`); the v4 archive is superseded and
removed.
Compression parameters were re-checked: `zstd -19 -T1` is already optimal
(`-22` gave no gain; `--ultra -22 --long=27` saved only 803 B, ~0.027%, at
~38 s and a 128 MiB window; reordering files was worse), so the parameters
and bytes are unchanged. `verify-data.sh`, `cargo xtask check` and `cargo
xtask elp82b check` pass byte-for-byte.

### Verify

```bash
./scripts/verify-data.sh                       # default dist/octant-data-v5.tar.zst
./scripts/verify-data.sh path/to/archive.tar.zst
```

The verifier rejects any extra or missing member, a path separator, a symlink,
a non-regular file, wrong mode/owner/mtime, a name containing `vsop2013`,
`vsop2010`, `top2013` or `top2010`, a checksum mismatch, a bad magic/version/
endianness marker, an unaligned or out-of-bounds container, a wrong
`term_schema`/bank revision, and a payload hash that disagrees with the header.
It does not extract to disk.

### Install

```bash
mkdir -p "$HOME/.local/share/octant"
tar --zstd -xf octant-data-v5.tar.zst -C "$HOME/.local/share/octant"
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
  `OCTANT_ELP82B_FILE`, `OCTANT_PLANETARY_FILE`, `OCTANT_SPK_FILE`,
  `OCTANT_JPL_FILE` (`OCTANT_SPK_FILE` takes precedence over
  `OCTANT_JPL_FILE` for the numerical loaders), or the API `open_path`.
  Explicit environment variables are resolved through `DataRoot::from_env()`,
  so `OCTANT_DATA_DIR` is required whenever one is set (otherwise
  `LoadError::DataDirRequiredForExplicitPath`). The path must stay inside the
  canonical root: absolute/`..` escapes return `LoadError::PathNotAllowed`;
  symlinks/reparse points return `LoadError::SymlinkNotAllowed`.
- Files are opened read-only and mapped read-only. Device/inode/size/mtime are
  compared before opening, after opening and after mapping. The payload chunk
  tree (every 4 MiB chunk digest + domain-separated root) is verified by
  `Container::parse(Verify::Payload)`. On x86/x86-64 the pinned `sha2` crate
  (=0.10.9) selects SHA-NI at run time when available (~1 409 MB/s on the
  development host) and falls back to its software implementation otherwise;
  the `asm` feature is not enabled. A
  mapping failure keeps the OS cause in `LoadError::MmapFailed { path, source }`,
  exposed by `std::error::Error::source()`.
- Validation is **allocation-free on the sequential path** in every `no_std`
  build, in the default `std` build without `parallel`, and for small
  containers even when `parallel` is enabled. `octant-data` has an opt-in
  `parallel` feature (`parallel = ["std", "dep:rayon"]`, pinned
  `rayon = "=1.12.0"`), propagated by the `parallel` feature of `octant`,
  `octant-vsop87`, `octant-elp2000`, `octant-planetary`, `octant-spk` and
  `octant-jpl` (default on only in the `octant` facade). With `std` + `parallel`,
  containers of at least **2 MiB** with at least **2 sections** validate their
  independent per-section checks (analytical and numerical banks) on the rayon
  pool, collect results in table order and run cross-section checks (term-range
  overlap, shared-table ownership/equality, key ordering, per-body metadata)
  sequentially, so the reported error is the first one in table order, identical
  to the sequential path. `Verify::Payload` on that path overlaps chunk hashing
  with structural validation; a structural error still takes priority over
  `ChecksumMismatch`, and multi-chunk payloads hash their 4 MiB chunks
  concurrently with digests and root checked/folded in chunk order. The
  parallel path allocates a small result vector (`~42 KiB` for VSOP2013's 592
  sections), per-chunk digests for multi-chunk verification and, on first use in
  a process, the rayon pool's worker threads; the returned `Container` itself
  owns no heap storage. In the shipped data the large planetary containers and
  numerical DE banks (multi-MB) use the parallel path, while VSOP87
  (0.82–1.31 MB) and ELP2000-82B (1.14 MB) stay below 2 MiB on the sequential
  path and are single-chunk containers. See
  [`container.md`](container.md#8-validation) and
  [`benchmarks.md`](benchmarks.md).
- All theory loaders (`octant-vsop87`, `octant-elp2000`, `octant-planetary`,
  `octant-spk`, `octant-jpl`) default to `Verify::Payload`: `File::open*` /
  `File::open_from_env` verify the chunked payload SHA-256 (chunk table +
  root) once per handle (cached in a `OnceLock`) before
  `File::dataset()`/`File::ephemeris()` returns. The first
  analytical `dataset()` call parses and validates the `Container` once and
  builds the dataset from that same container (`from_container`), caching
  `Ok`/`Err`; repeated calls at `Ok` reuse the digest but re-run structural
  validation, and cached `Err` returns immediately (concurrent first calls may
  parse in parallel before `OnceLock` is set). `HeaderOnly` performs one
  `HeaderOnly` parse; repeated `dataset()` on such a handle still does a
  structural parse (only the SHA is cached), and `verify_payload()` is
  unchanged. Keep the returned `Dataset`/`Elp82b`/`Planetary`/`Ephemeris`
  rather than calling the accessor in a hot loop. The
  `File::*_with_verify(..., Verify::HeaderOnly)`
  constructors are an explicit opt-in fast start-up path for a trusted,
  immutable data directory: they skip **only** the payload checksum (the
  structural parser including the v5 header/chunk-table/padding checks, path
  confinement and mmap/`stat` checks still run). In
  `HeaderOnly` mode `payload_verified()` stays `false`; call
  `File::verify_payload()` later to check and cache the digest.
  `File::verify_mode()` reports the requested mode. For manual parsing use
  `Container::parse(bytes, Verify::Payload)`. A v4 container is rejected with
  `UnsupportedVersion { found: 4, supported: 5 }`; for lossless conversion use
  `cargo xtask spk rewrap-v5 --in <v4.octant> --out <v5.octant>` (streaming,
  verifies the old v4 payload SHA-256, copies content byte-for-byte, writes
  chunk table/root; e.g. DE441 9.04 s, RSS ~7.6 MB).
- The per-file limit is **128 MiB** for the analytical loaders
  (`DEFAULT_MAX_FILE_SIZE`). Numerical loaders (`octant-spk`/`octant-jpl`) use
  `DataRoot::new_numeric`, whose default limit is **16 GiB**
  (`DEFAULT_MAX_FILE_SIZE_NUMERIC`) for multi-GB DE containers.
  `OCTANT_MAX_FILE_SIZE` (bytes) overrides the limit for both. The limit is a
  resource limit, not a security boundary: it bounds `mmap` address space and
  parser work, while the trust boundary is the path allowlist plus the checksum.
  Special files, empty files and symlinks are rejected.
- Every shipped archive container is `format_version = 5`, `term_schema = 8`,
  analytical `OCTBANK4` (`bank_version = 4`) with the required `CHUNKED_SHA256`
  flag. Numerical v5 containers use `OCTNUM4` (`bank_version = 4`, encoding
  1..7) with the same header/section format. Any other format version (v1..v4),
  term schema, missing chunked flag, bank kind/version or numeric encoding is
  rejected with `UnsupportedVersion { found, supported: 5 }`,
  `UnsupportedTermSchema`, `InvalidHeader`,
  `UnsupportedBankKind`, `UnsupportedBankVersion` or
  `UnsupportedNumericEncoding`; a shared argument table above 65 536 entries is
  rejected with `DataError::BadSharedArgumentCount { found }`.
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
# v5 is the only layout `convert` writes
cargo xtask planetary convert --raw /tmp/octant-planetary-data --out /tmp/octant-planetary-out
export OCTANT_DATA_DIR=/tmp/octant-planetary-out
# optional explicit path inside OCTANT_DATA_DIR:
# export OCTANT_PLANETARY_FILE=/tmp/octant-planetary-out/vsop2013.octant
```

### Fetch-only JPL/SPK data

JPL DE kernels (`de440s`, `de440`, `de441_part-1/2`, `de442s`, `de442`, older
`de4xx`, plus satellites/asteroids/comets/spacecraft) are **not** vendored,
packaged or redistributed. Fetch them to a scratch directory and convert with
the streaming converter:

```bash
./scripts/fetch-jpl-ephemeris.sh --dest /tmp/jpl-kernels --de440s
cargo xtask spk convert --raw /tmp/jpl-kernels/de440s.bsp --out /tmp/jpl-out/de440s.octant
# DE441: both parts into one container (later input wins on overlaps)
cargo xtask spk convert \
  --raw /tmp/jpl-kernels/de441_part-1.bsp /tmp/jpl-kernels/de441_part-2.bsp \
  --out /tmp/jpl-out/de441.octant
# or the full helper (fetch + convert, defaults ~/.cache/jpl-kernels ~/.cache/jpl-converted):
./scripts/convert-jpl-ephemeris.sh --de440s --de440 --de441
export OCTANT_DATA_DIR=/tmp/jpl-out
# optional explicit family inside OCTANT_DATA_DIR:
# export OCTANT_SPK_FILE=/tmp/jpl-out/de440s.octant
# export OCTANT_JPL_FILE=/tmp/jpl-out/de440s.octant
```

The fetch script checks `Content-Length`, resumes `.part` downloads, computes
SHA-256 locally, writes `<file>.sha256` and `SHA256SUMS.jpl`, supports
`--planets`/`--satellites`/`--asteroids`/`--comets`/`--spacecraft`/`--all`/
`--kernel NAME`, and reuses cached files only when size and digest match.
`xtask spk convert` / alias `jpl convert` reads DAF/SPK little- or big-endian
types 1/2/3/5/8/9/12/13/14/15/17/18/19/20/21, strips dynamic frames or rotates
fixed frames to canonical ICRF/J2000, merges inputs per `(target, center)` with
later-input priority, expands type 19, and writes `OCTNUM4` banks with JSON
provenance metadata (source names, sizes, SHA-256, original frame/type, counts).
It refuses/records unsupported frames and SPK types with typed errors. Output
is now v5 (chunked SHA-256, SHA-NI via pinned `sha2 = "=0.10.9"`; hashes each
4 MiB chunk in one streaming pass, chunk table + root appended; input SHA-256
in background scoped threads). Fixed numeric records (encodings 1/3/5) are
written with compact exact-payload strides (8-byte aligned; legacy
64-byte-padded zero-tail strides remain readable), shrinking the converted
15-kernel set content from 6 278 667 328 B to 5 912 367 104 B (−366 300 224 B,
−5.834%) with bit-identical coefficients and states; v5 adds one 32-byte digest
per 4 MiB chunk plus alignment padding to each file. The v4-padded and
v4-compact caches were compared before migration; `rewrap-v5` can rewrap any
existing v4 compact container losslessly (`de440s` 0.08 s, `de440` 0.44 s,
`sat441` 1.9 s, `jup365` 3.6 s, `de441` 9.04 s; ~7.6 MB RSS). The v5 local
cache is `~/.cache/jpl-converted-v5/` (15 files; content/states bit-for-bit
identical to v4; rewrapped provenance metadata may still mention the old v4
`format_version` string, which is informational only). See
[`jpl.md`](jpl.md) for units, frame rules, accuracy, limits and converted sizes.

`convert` writes the universal v5 layout (`format_version = 5`,
`term_schema = 8`, `OCTBANK4` `bank_version = 4`, chunked SHA-256): a 192-byte header,
`time_unit = 1` (Julian millennium), `bank_mode = 1` (linear-shared), the
deduplicated `(φ0, φ1)` table once per body (bounded to `1..=65 536` entries),
a `u16` index per term, and terms stably sorted by argument index. The 27
all-zero-sine sections set `ZERO_S` (cosine plane + index, 10 B/term); the
remaining 1 910 sections use `INTERLEAVED_SC` with `[S_i, C_i]` pairs plus a
`u16` index (18 B/term). Measured v4 container sizes were VSOP2013 52 411 520 B,
VSOP2010 50 777 280 B, TOP2013 6 752 320 B, TOP2010 5 461 440 B (total
115 402 560 B); v5 adds a 32-byte digest per 4 MiB chunk plus alignment
padding (reconvert; planetary data are fetch-only and not archived).
`cargo xtask planetary check` verifies the v5 layout and rejects any other.
`dump <file>` prints the `term_schema` and, with `--terms`, a section's
shared-table details.

Every dataset loader accepts only `format_version = 5`, `term_schema = 8`; older
layouts (including v4) are rejected at load time. Tests and benchmarks use
`OCTANT_PLANETARY_DIR` and default to `/tmp/octant-planetary-out` (raw reference
files: `OCTANT_PLANETARY_DATA`, default `/tmp/octant-planetary-data`); the
scheduled workflow converts to v5 under `/tmp` as well. The v5 planetary cache
used for local checks is `/home/ivlev_dev/.cache/v5-planetary`.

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
| `crates/octant-planetary/tests/reference.rs` | official `.ctl` + converted v5 containers | `.github/workflows/planetary-reference.yml` (weekly + `workflow_dispatch`) |

`reference_synthetic.rs` builds the current v5 analytical container from fixed
coefficients: one constant argument and three periodic ones, shared by 18 terms
across all six elements (`a, l, k, h, q, p`) and both time powers. It checks
the elements against a hand sum over the shared argument table and the state
against an independent classical Kepler solution; the published Pluto `.ctl`
vector pins the element convention. The structural test keeps the container
parser, schema and validation errors covered.

The scheduled/manual workflow exists because the official `.ctl` grids and the
long-range Chebyshev vectors are the only external numerical oracle. It
downloads the raw series into `/tmp`, converts them into `/tmp`, runs
`tests/reference.rs`, and uploads nothing. `tests/reference.rs` is a no-op
when the data are absent, so the workflow also asserts that all four
containers exist.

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
```

Without `OCTANT_PLANETARY_DIR` the planetary tests and benchmarks look in
`/tmp/octant-planetary-out`; use the variable when the containers live
elsewhere. The `.ctl` files are read from `OCTANT_PLANETARY_DATA` (default
`/tmp/octant-planetary-data`). The `System` test/bench for `octant` defaults to
`/tmp/opencode/planetary-out`.

## 9. Fuzzing and integrity checks

```bash
./fuzz/run-fuzz-like.sh           # deterministic parser harness (200 mutations/seed)
./scripts/check-crate-contents.sh # no data in published crates
```

The fuzz corpus is generated from the committed v5 containers (five VSOP87 files
and `elp82b.octant`) plus synthetic v5 analytical and numerical containers
(with chunk tables and roots); it never uses fetch-only data or legacy fixtures.
`python3 fuzz/scripts/make-corpus.py` writes **1 185 seeds** (~13 MB) covering
the seven numerical encodings, zero/interleaved analytical planes, optional
`OCTIDX1` index, synthetic shared-table layouts and chunk-table boundaries. The
cargo-fuzz targets are `container`, `container_v4` (name kept; now exercises v5
and replaced the former `container_v3`) and `theories`; see
[`../fuzz/README.md`](../fuzz/README.md). The `fuzz_like` fallback ran 100 OK
rounds (200 mutations per seed in the `run-fuzz-like.sh` wrapper) successfully.
CI uploads the archive artifact as `octant-data-v5`; `check-crate-contents.sh`
continues to fail if any data path or `.octant`/`.tar.zst` appears in a crate. Fuzz inputs and tiny
synthetic containers are below the 2 MiB parallel-validation threshold, so they
exercise the sequential allocation-free parser path even with `parallel`
enabled.

## 10. Licensing

Code: `MIT OR Apache-2.0`. Data: VSOP87 and ELP2000-82B are treated as public
domain by risk acceptance, redistributed unmodified with attribution and **not**
relicensed. Planetary VSOP/TOP and NAIF/JPL SPK kernels and their converted
containers are fetch-only and not redistributed by the project. Read
[`licenses.md`](licenses.md) and `NOTICE` before redistributing anything.
