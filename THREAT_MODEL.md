# Octant threat model

Status: applies to the current workspace — universal `.octant` container v5
(`format_version = 5`, `term_schema = 8`, chunked SHA-256 with 4 MiB chunks and
domain-separated root, analytical `OCTBANK4` and numerical `OCTNUM4`,
`bank_version = 4`), data archive **v5** (`octant-data-v5.tar.zst`),
VSOP87 A–E, ELP2000-82B, fetch-only VSOP2013/VSOP2010/TOP2013/TOP2010, and the
fetch-only JPL DE/SPK numerical path (`octant-spk` + `octant-jpl`). Container
and archive formats are specified in [`docs/container.md`](docs/container.md)
and [`docs/data.md`](docs/data.md).

This document covers the library, the data loader, the generated data, the
release archive and the local SPK converter. It is intentionally narrow: Octant
is an offline numerical library, not a service. There is no network, no
authentication, no user database and no privileged daemon.

## 1. Assets

| Asset | Why it matters | Where it lives |
|---|---|---|
| Ephemeris coefficients | wrong values silently produce wrong positions | `data/**/octant/*.octant`, release archive, locally converted SPK containers |
| Container parser | memory safety and availability for any caller | `crates/octant-data/src/{container,numeric,index}.rs` |
| File loader | path confinement, symlink and race handling | `crates/octant-data/src/{store,path,mmap}.rs` |
| Payload digest | detects corruption and tampering, not forgery | container header (chunk-table root), chunk table, `SHA256SUMS` |
| Release archive | the artifact users actually install | `dist/octant-data-v5.tar.zst` |
| License boundary | VSOP/TOP and NAIF/JPL data must not be redistributed | `NOTICE`, `docs/licenses.md`, packaging scripts |
| SPK converter | reads untrusted multi-GB binary SPK files; atomic output | `xtask/src/spk/{daf,convert,mmap}.rs` |
| Build reproducibility | a rebuilt archive must be byte-identical | `scripts/package-data.sh`, `xtask` |

## 2. Trust model

Assumptions:

- The data directory is **local**. Its contents are treated as untrusted *as
  data*: the parser must survive arbitrary bytes, including arbitrary metadata
  and `OCTIDX1` index blobs. The directory itself is assumed controlled by the
  user or system administrator.
- The archive is distributed over an untrusted channel. `SHA256SUMS` detects
  accidental corruption but is not a signature; whoever can replace the archive
  can replace the checksum file too.
- The caller decides which file to open. `OCTANT_DATA_DIR` and explicit paths
  are configuration, not secrets.
- No network access happens at build time or run time. The optional fetch
  scripts (`scripts/fetch-planetary-data.sh`, `scripts/fetch-jpl-ephemeris.sh`,
  `scripts/convert-jpl-ephemeris.sh`) are manual, separate actions.
- Rust dependencies come from crates.io and are pinned by `Cargo.lock`; supply
  chain of the Rust toolchain and crates.io itself is outside this model.
- SPK inputs to `xtask spk convert` are untrusted data as well: the converter
  must return typed errors, never panic or write outside `--out`.

Adversaries **in scope**:

- A corrupted or truncated file: interrupted download, full disk, sparse file,
  filesystem error, broken converter.
- A malicious or buggy container: every header field, section record, bank
  offset, descriptor, time tag, block index and coefficient is attacker-controlled.
- A malicious or malformed SPK/DAF input to the converter (bad summary
  directory, endianness, type tail, truncated words, non-finite values), or a
  malformed v4 input passed to `spk rewrap-v5` (must fail with typed errors,
  validate the old payload SHA-256 and never write outside `--out`).
- A path-injection attempt through the public API or `OCTANT_*_FILE`
  environment variables: `..`, absolute paths, separators, symlinks, odd
  extensions.
- A concurrent rewrite during load: file replaced or truncated between `stat`,
  `open`, `mmap` and use.
- A tampered release archive, including one that adds VSOP2013/TOP or JPL DE
  data.
- Accidental license contamination: shipping fetch-only IMCCE or NAIF/JPL data.

Adversary **explicitly out of scope** (documented residual risk):

- A local attacker who can write the data directory *before* the file is
  opened. Such an attacker can supply a structurally valid container with any
  coefficients and a matching payload digest. Checksums provide integrity, not
  authenticity; there is no signing key.
- An attacker with the same privileges as the process: they can read or change
  memory, environment and outputs regardless of this library.
- Kernel, hypervisor, firmware, RAM or storage-controller faults, including
  `SIGBUS` after the mapped file is truncated.
- Timing and cache side channels in the evaluator.
- Extreme numerical inputs causing slow convergence or meaningless (but finite)
  results. Validity windows are checked, extrapolation is opt-in for analytical
  theories and unavailable for numerical banks.
- Accuracy of the published VSOP87/ELP2000-82B/planetary theories or of JPL DE
  kernels themselves; report those upstream.
- Denial of service through an archive that is enormous on disk; the loader caps
  individual files (128 MiB analytical, 16 GiB numerical by default) but does
  not police the extraction process.

## 3. Threats and mitigations

### T-01 — `mmap` and `SIGBUS`

**Scenario.** Another process truncates or punches a hole in a `.octant` file
after it is mapped. Reading the map raises `SIGBUS` on Unix; the process dies
and cannot report a typed error.

**Impact.** Availability only; no memory corruption (the map is read-only).

**Mitigation.** `MmapStore` keeps the `File` open for the lifetime of the map
so the inode is not recycled; size and identity are compared before mapping and
after mapping. `copy-fallback` reads the file into a `Vec` and does not have
this failure mode. The SPK converter maps its inputs read-only; a concurrent
truncation of an input SPK is the same documented platform property.

**Residual.** A truncation after the final `fstat` is undetectable and can still
raise `SIGBUS`. This is a platform property of `mmap`, not fixable inside the
library. Users who cannot guarantee immutability must use `copy-fallback` and
accept the allocation cost.

**Evidence.** `crates/octant-data/src/mmap.rs`, `store.rs`, `xtask/src/spk/mmap.rs`.

### T-02 — TOCTOU and symlink swap

**Scenario.** The path is replaced between `canonicalize`/`symlink_metadata` and
`open`, or a directory component is swapped for a symlink, so the loader opens a
different file than the one it validated.

**Impact.** Confinement bypass: a file outside `DataRoot` could be read.

**Mitigation.** `DataRoot::new` canonicalizes the root. Named files must be in
the exact allowlist (`ALLOWED_FILE_NAMES`). Explicit `OCTANT_*_FILE` paths are
resolved through `DataRoot::from_env()` and confined to the canonical root;
`open_path` rejects symlinks/reparse points, canonicalizes the requested path
and requires `starts_with(root)`. On Unix the final component is opened with
`O_NOFOLLOW`; on Windows symlinks/junctions are rejected by a pre-open
`symlink_metadata` reparse-point attribute check. Device/inode/size/mtime
snapshots are compared across `stat` → `open` → `fstat` → `mmap` → `fstat`.

**Residual.** There is no `openat2(RESOLVE_NO_SYMLINKS)` or `O_PATH`-based
walk, so an attacker who can rewrite *parent directories* during the window can
still race the canonical path. That requires write access to the data root or
its ancestors, which is outside the model (see §2). On Unix the final component
is protected by `O_NOFOLLOW` plus canonicalization/identity checks. On Windows
there is no portable `O_NOFOLLOW`: a final-component swap between the pre-open
reparse-point check and `open` is a documented residual not closed by the
loader (Windows is outside the release matrix).

**Evidence.** `crates/octant-data/src/path.rs`, `store.rs`, and the `file_env`
tests in each theory crate and `octant-spk/tests/file.rs`.

### T-03 — Path traversal and unexpected file names

**Scenario.** Caller or environment supplies `../../etc/passwd`,
`/tmp/evil.octant`, `vsop87a.octant/../x`, an embedded NUL, a backslash path on
Unix, or an unexpected name such as `vsop2012.octant` or `planetary.octant`.

**Impact.** Reading an unintended file; in the worst case parsing arbitrary
data, which the parser is expected to reject safely.

**Mitigation.** `validate_file_name` rejects empty names, NUL, `/`, `\`, `.`,
`..`, multiple components and any extension other than `.octant`.
`DataRoot::open` restricts access to the allowlisted names: the six bundled
containers (`vsop87a.octant` … `vsop87e.octant`, `elp82b.octant`), the four
fetch-only planetary containers (`vsop2013.octant`, `vsop2010.octant`,
`top2013.octant`, `top2010.octant`) and `jpl_de.octant`. Explicit
`OCTANT_VSOP87A_FILE` … `E`, `OCTANT_ELP82B_FILE`, `OCTANT_PLANETARY_FILE`,
`OCTANT_SPK_FILE` and `OCTANT_JPL_FILE` are resolved through
`DataRoot::from_env()`: the root is required
(`LoadError::DataDirRequiredForExplicitPath` when `OCTANT_DATA_DIR` is
missing), and the path is opened with `open_path`, which requires the canonical
path to stay under the root and keep the `.octant` extension. Escapes via an
absolute path or `..` return `PathNotAllowed`; symlinks/reparse points return
`SymlinkNotAllowed`. `OCTANT_SPK_FILE` takes precedence over `OCTANT_JPL_FILE`.

**Residual.** `open_path` intentionally accepts any `*.octant` inside the root,
so a user who puts a hand-made container there can load it. That is a feature,
and the parser treats it as untrusted input.

**Evidence.** `path.rs` unit tests, `store.rs`, and `crates/octant-*/tests/
file_env.rs` / `octant-spk/tests/file.rs`.

### T-04 — Corrupted or tampered payload

**Scenario.** A byte flips in a coefficient, a file is truncated, or an attacker
edits a container in place (analytical or numerical, including metadata or the
optional index).

**Impact.** Wrong ephemeris values, or a parser error. Wrong values are worse
than a crash because they are silent.

**Mitigation.** Every v5 container carries a chunked integrity tree: content
`bytes[128..chunk_table_offset)` is split into 4 MiB chunks, the header's
`chunk_table_offset` points at a table of `chunk_count × 32`-byte SHA-256
digests, the header flag `CHUNKED_SHA256` is required, and header
`payload_sha256` is the domain-separated root (`b"OCTANT-V5-CHUNKED-SHA256"` ‖
u64 LE `CHUNK_SIZE` ‖ u64 LE `hashed_len` ‖ u64 LE `chunk_count` ‖ digests).
`Container::parse(Verify::Payload)` recomputes every chunk digest, compares
each to the table in order and checks the root; any mismatch is
`DataError::ChecksumMismatch { expected, actual }`. With `std` + `parallel`
and `chunk_count > 1`, chunks hash concurrently on rayon, then checks/fold run
in chunk order with deterministic errors; structural validation is awaited in
parallel and a structural error always wins over `ChecksumMismatch`. Single
chunk/`no_std`/sequential stays allocation-free. `Verify::HeaderOnly` never
hashes, and `Container::verify_payload()`/`File::verify_payload()` perform the
same check later. SHA-256 uses pinned `sha2 = "=0.10.9"` with runtime SHA-NI
on x86/x86-64 (portable fallback, no `asm`). The whole file digest is in the
external `SHA256SUMS`; the release archive ships one and
`scripts/verify-data.sh` re-checks every entry plus chunk table, root and
padding inside each container. The data pipeline (`cargo xtask check`,
`cargo xtask elp82b check`) rebuilds containers and compares them byte-for-byte
with the committed files. The SPK converter hashes inputs into metadata in
background scoped threads and writes output via a temporary file + atomic
rename with streaming per-chunk SHA-256 in `PayloadWriter`; `rewrap-v5`
validates the old v4 payload SHA-256 before writing v5.

Analytical `File::dataset()` performs one `Payload` parse/validation on the
first call and builds the dataset from that same container; `OnceLock` caches
only the verification outcome (`Ok`/`Err`) per handle, so repeated calls at
`Ok` still run structural validation and a cached `Err` is returned without
bypassing any check. Concurrent first calls may parse in parallel until the
`OnceLock` is installed; the outcome is the same. `HeaderOnly` skips only the
digest, never structural validation.

**Residual.** The digest is not a signature. An attacker who can write the
container can recompute it. A modification between the checksum pass and later
reads is covered by T-05/T-01.

All default file loaders (`octant-planetary`, `octant-vsop87`,
`octant-elp2000`, `octant-spk`, `octant-jpl`: `File::open*`,
`File::open_from_env`) use `Verify::Payload` and reject a corrupted payload
before `dataset()`/`ephemeris()` returns. The only way to skip the digest is an
explicit `Verify::HeaderOnly` opt-in through `*_with_verify` (or
`Container::parse(bytes, Verify::HeaderOnly)`), intended for a trusted,
immutable data directory or when the caller hashes the file by other means. In
that mode the structural parser, path confinement and mmap/`stat` snapshot
checks still run, `File::payload_verified()` stays `false`, and
`File::verify_payload()` can check and cache the digest later. `HeaderOnly`
does not change the default and does not accept structurally malformed or
non-finite containers.

**Evidence.** `Container::parse`, `Verify::Payload`, `checksum.rs`,
`crates/octant-{planetary,vsop87,elp2000,spk,jpl}/src/file.rs`,
`scripts/verify-data.sh`, `scripts/package-data.sh`. JPL DE kernels and
planetary data are fetched only by scripts into a scratch directory (with
`Content-Length` and local SHA-256 sidecars) and converted locally; nothing is
bundled in the archive.

### T-05 — Parser bounds, overflow and panics

**Scenario.** A malformed header claims `section_count = 0xffff_ffff`, a
section `term_len` points past the file, a bank plane offset overlaps another
plane, an `OCTNUM4` descriptor table/time-tag/index points out of bounds, or
arithmetic overflows `usize` on a 32-bit target.

**Impact.** Panic (availability), out-of-bounds read (memory safety), or an
infinite loop.

**Parallel numeric validation note.** Chunked numeric validation runs only
inside the already-parallel container path under `std` + `parallel`, for banks
≥ 1 MiB and more than one worker; the sequential loop is retained otherwise
(including all `no_std`/fuzz inputs), and errors are reduced to the lowest
failing byte offset (`CorruptSection`) deterministically.

**Mitigation.** The sequential parser/validation path is `no_std`,
allocation-free and contains no `unsafe`, and validates in the order documented
in `docs/container.md` §8: magic, version (`5`), endianness, header length,
header flags/reserved fields (`CHUNKED_SHA256` required, unknown bits zero),
`total_len == bytes.len()` and `% 64 == 0`, `chunk_table_offset` alignment and
bounds, `hashed_len`/`chunk_count`/`total_len` relation and zero trailing
padding, section-table bounds, metadata/index presence/alignment/overlap and
containment before `chunk_table_offset`;
per-section enums, frame scheme/id, coordinate bound, alpha, finite ordered
validity, `term_count > 0`, 64-byte aligned offsets/multiple-of-64 lengths,
payload bounds/overlap, extension fields; analytical bank layout/planes/
zero-plane invariants/shared-table ownership/`args_count` `1..=65_536`/`u16`
indices; numerical bank header/flags/record strides (fixed encodings 1/3/5:
non-zero, multiple of 8, `>= payload`; compact exact-payload or legacy
64-byte-padded with every tail byte `[payload..stride)` zero)/descriptor table/
ascending time tags/block-index maxima/aux parameters/SoA planes/finiteness;
sorted strictly increasing section keys, per-body analytical consistency,
cross-section range disjointness, optional `OCTIDX1` index structure; chunk
table/root verification when `Verify::Payload`; trailing chunk-table padding
zero and `< 64` bytes.

With `std` and the optional `parallel` feature, containers of at least 2 MiB
with at least two sections run the independent per-section checks (analytical
**and** numerical) on a rayon pool; results are collected in table order and
cross-section checks remain sequential, so the first error in table order is
identical to the sequential path. When such a container has fewer sections
than twice the worker count, large numeric record banks (≥ 1 MiB,
`ChebUniformFixed`/`ChebVelocity`/`MDA`/SoA `Tabular`) are additionally
validated in chunks across the pool (including the per-record tail check for
legacy padded strides); the failing chunk with the lowest byte offset is
selected, returning `CorruptSection` deterministically with the same
kind/priority as the sequential loop. Small inputs, sequential/`no_std`/fuzz
builds keep the allocation-free loop. On that path the chunked payload SHA-256
is computed concurrently with structural validation (multi-chunk payloads hash
4 MiB chunks concurrently, checking/folding in chunk order deterministically),
but validation is still awaited first, so a structural error wins over
`ChecksumMismatch`. The parallel path allocates one bounded per-section result
vector, per-chunk digests for multi-chunk verification, a bounded chunk result
(≤ 4 × threads) and may initialize the global rayon pool (physical-core sized,
respecting `RAYON_NUM_THREADS`/`RAYON_RS_NUM_CPUS`); it performs no unchecked
arithmetic and adds no `unsafe`.

All size arithmetic is checked (`checked_mul`, `checked_add`, `try_from`);
every slice access goes through `get(..)`. Zero planes carry no bytes and are
not scanned or added to overlap ranges. Malformed input maps to a typed
`DataError`, never to a panic. The only `unsafe` in `container.rs` is the
three audited `as_slice` zero-copy helpers (T-06/T-11), not parser logic.

The SPK converter parses untrusted DAF/SPK files with checked bounds, integer/
finite validation, typed error strings (`UnsupportedSpkType`,
`UnsupportedDynamicFrame`, `UnsupportedFrameRotation`, invalid directory/tail),
and writes only to the requested `--out` path. Input SHA-256 (`sha2`/SHA-NI) is
computed in background scoped threads over the read-only mmap; the output
pipeline hands fixed 4 MiB staging buffers to a dedicated writer/hasher thread
(bounded channels, no new `unsafe`), which hashes each 4 MiB chunk in one pass
and then writes the chunk table/pad/root, producing a deterministic stream.
`rewrap-v5` validates the old v4 header/payload SHA-256 and requires regular
files. Numeric-bank validation in the parallel container path (including the
chunked numeric path) preserves deterministic lowest-offset error reporting.

**Residual.** Validation is hand-written. A missing check is a bug; the fuzz
targets and the deterministic `fuzz_like` harness exist to find it. Coverage is
not exhaustive, and `cargo-fuzz` is not run in CI yet.

**Evidence.** `container.rs`, `numeric.rs`, `index.rs`, `xtask/src/spk/{daf,convert}.rs`,
`crates/octant-data/tests/{v2_container,numeric,schema6_rev3}.rs`, `fuzz/**`.

### T-06 — Endianness and alignment

**Scenario.** A container is produced on a big-endian host, or the reader casts
an unaligned pointer to `f64`/`u64`, or assumes the mapping is aligned.

**Impact.** Wrong values, undefined behaviour, or a target-specific crash.

**Mitigation.** The format is explicitly little-endian with a magic endianness
marker `0x01020304`; a wrong marker is rejected. Scalar decoding uses
`from_le_bytes` on byte slices (`read_u16/u32/u64/f64`). The zero-copy
`F64Array`/`I16Array`/`U16Array::as_slice` helpers in `container.rs` are the
only pointer casts (three audited `#[allow(unsafe_code)]` sites); each checks
little-endian target endianness, whole-element length and alignment before
casting, and returns `Option<&[T]>`, with `None` falling back to
`from_le_bytes`. Section terms, bank starts, header/descriptor/time-tag/aux
regions and SoA planes are 64-byte aligned as a format invariant, but compact
fixed records (encodings 1/3/5) only need 8-byte (`f64`) alignment and the
zero-copy/SIMD paths make no 64-byte aligned-load assumption (`as_slice`
checks whole-element alignment; kernels use unaligned loads). Correctness does
not depend on the mapping base address. Numerical evaluators decode
unaligned/foreign-endian coefficient planes through `F64Array::get`/iterators;
supported maps are little-endian.

**Residual.** None identified beyond the invariants above.

**Evidence.** `container.rs` readers; `docs/container.md` §1–§4.

### T-07 — Non-finite and absurd coefficients

**Scenario.** A container stores `NaN`, `±inf`, or values so large that the
evaluator produces `NaN` silently.

**Impact.** Wrong results propagated into user code; possible denial of service
if the caller loops on non-finite values.

**Mitigation.** Every stored `f64` is checked with `is_finite` during
validation:

- analytical `OCTBANK4` planes (linear, shared, per-term and multi-argument,
  including the interleaved `[S_i, C_i]` pair plane checked once as one
  contiguous `2 * count` plane) and multi-argument coefs/calibration/period
  planes; logical zero planes (`ZERO_*`) store no bytes and are not scanned;
- numerical `OCTNUM4` header values (`grid_init/step/inv`, `gm`, `dscale`,
  `tscale`), descriptor midpoints/radii, time tags, block-index values, auxiliary
  parameters, record coefficients and SoA state planes; descriptor intervals
  must be ordered and non-overlapping, time tags strictly ascending, record
  strides/padding validated;
- validity bounds must be finite and ordered in the container parser, and
  `octant-planetary` re-checks them at runtime
  (`DataError::InvalidValidity { body_id }`) and rejects a stored window more
  than 400 days from the documented theory window
  (`DataError::TheoryWindowMismatch { body_id }`). Calibration counts and
  parameter identifiers are validated.

The evaluator itself does not accept out-of-window dates unless the caller
explicitly asks for extrapolation (analytical only); numerical SPK/DE has no
extrapolation.

**Residual.** Finite but numerically hostile coefficients (for example large
multipliers or huge eccentricity in elements/Kepler banks) can still produce
large or meaningless values; the evaluator returns `EvalError::InvalidRecord`
for invalid record parameters where detectable, but finite numeric extreme
inputs are a correctness concern, not a memory-safety one.

**Evidence.** `validate_section`, `Schema6Bank::all_finite`, `parse_numeric_bank`,
`crates/octant-data/tests/{schema6_rev3,numeric}.rs`.

### T-08 — Archive tampering and authenticity

**Scenario.** A user downloads `octant-data-v5.tar.zst` from a mirror that
serves a modified archive and a matching `SHA256SUMS`.

**Impact.** Arbitrary coefficients, or extra files such as fetch-only VSOP2013
or JPL DE containers.

**Mitigation.** The archive is deterministic and its contents are allowlisted:
`scripts/verify-data.sh` rejects any member outside the expected thirteen,
checks metadata (mode 0644, uid/gid 0, mtime 0), verifies `SHA256SUMS` inside
the archive, validates every container header (`format_version = 5`, required
`CHUNKED_SHA256` flag bit 2, `chunk_table_offset`, 128-byte sections,
`term_schema = 8`, `OCTBANK4` with `bank_version = 4`, known flags `0x1FFF`,
zero/interleaved offset invariants, `u16` indices), the chunk table, every
4 MiB chunk digest, the domain-separated root and zero trailing padding, the
exact container sizes and the merged/theory `manifest.toml` v5 fields against
the archived bytes. The packaging script refuses to include planetary or JPL
data. The archive bit pattern is reproducible, so independent rebuilds can be
compared out of band; the current artifact is `octant-data-v5.tar.zst`
(**2 974 922 B**, SHA-256
`e3909c30120cb1320d13e9b72101fcd40feeee5e435fb4607f0573578463e1ee`).

**Residual.** There is no signature or transparency log. A mirror that controls
both files defeats the checksum. Downstreams should pin the archive SHA-256 in
their own lockfile and compare against an independently obtained value. Signing
is a possible future addition, not a current guarantee.

**Evidence.** `scripts/package-data.sh`, `scripts/verify-data.sh`,
`dist/SHA256SUMS`.

### T-09 — Fetch-only data leaks into a release

**Scenario.** A developer runs `cargo xtask planetary convert` or `cargo xtask
spk convert` into the repository, or edits a packaging script, and IMCCE
planetary containers or NAIF/JPL DE containers end up in an archive or a crate.

**Impact.** License violation: IMCCE requires authorisation to reproduce the
VSOP/TOP data and restricts commercial/professional use; NAIF/JPL kernels are
fetch-only in this project. This is a legal and reputational risk, not memory
corruption.

**Mitigation.** The planetary converter refuses to write inside a repository;
the fetch scripts write to scratch directories outside the tree;
`package-data.sh` builds an explicit file list and never scans `data/` for
extra containers; `verify-data.sh` rejects names containing `vsop2013`,
`vsop2010`, `top2013` or `top2010`; `scripts/check-crate-contents.sh` fails if
any crate would package data files. `NOTICE` and `docs/licenses.md` state the
restrictions, including the JPL/SPK fetch-only rule.

**Residual.** A human can still bypass the scripts. Code review of the
packaging list and CI running `verify-data.sh` are the controls.

**Evidence.** `scripts/fetch-planetary-data.sh`, `scripts/fetch-jpl-ephemeris.sh`,
`scripts/convert-jpl-ephemeris.sh`, `scripts/package-data.sh`,
`scripts/verify-data.sh`, `scripts/check-crate-contents.sh`.

### T-10 — License contamination of the code

**Scenario.** Vendored Fortran reference code or an upstream `README` with
unclear terms is copied into the repository and relicensed under MIT/Apache.

**Impact.** Legal risk for redistributors.

**Mitigation.** Only the data files with the documented risk acceptance are
vendored. ELP2000-82B Fortran sources and binaries are explicitly excluded;
VSOP87 `vsop87.f`/`example.f` are excluded. Generated analytical containers are
covered by the same attribution as their source data and are not relicensed.
Numerical SPK/JPL kernels and their containers are not shipped at all. Code and
data licenses are stated separately in `NOTICE` and `docs/licenses.md`.

**Residual.** The upstream VSOP87 and ELP2000-82B archives carry no explicit
license. The project treats them as public domain by risk acceptance, not by a
confirmed legal fact. Redistributors must make their own assessment.

**Evidence.** `NOTICE`, `docs/licenses.md`, `data/*/PROVENANCE.md`.

### T-11 — `unsafe` sites

**Scenario.** A future refactor adds or widens an `unsafe` block; a SIMD kernel
reads past the end of a coefficient buffer or violates target-feature
preconditions.

**Impact.** Memory corruption or undefined behaviour in an otherwise safe
library.

**Mitigation.** `unsafe_code = "deny"` workspace-wide; only explicitly annotated
sites are exempt, each with a SAFETY comment. The library inventory is exactly
**three files** with **five** `#[allow(unsafe_code)]` attributes:

1. `crates/octant-data/src/mmap.rs` — one allow; one read-only
   `MmapOptions::map` call. The `File` stays open, the map is never writable,
   and the checked metadata window is described in T-01/T-02.
2. `crates/octant-data/src/container.rs` — three allows: the zero-copy
   `F64Array::as_slice`, `I16Array::as_slice` and `U16Array::as_slice`
   conversions, each guarded by little-endian, length and alignment checks and
   returning `Option<&[T]>` (fallback: `from_le_bytes`).
3. `crates/octant-series/src/sincos/x86.rs` — one allow: the shared AVX2/FMA
   `sin`/`cos`, Chebyshev and single-date term-sum intrinsics behind runtime
   feature detection, with scalar, portable and reference/libm fallbacks.
   `sincos/chebyshev.rs` and all `KernelSet::sum_terms_1date_*` safe wrappers
   use safe code only; checked wrappers verify slice lengths and validate every
   `u16` argument index against the trig table (AVX2/SSE4.1 vector maximum)
   before any pointer load. The Y3 prevalidated wrappers take a
   `ValidatedTermIndices` token whose private fields can only be created by
   `KernelSet::validate_term_indices(index, table_len)` (all indices <
   `table_len`, cap 65 536); they still check slice lengths and
   `trig.len() >= table_len` in O(1), so out-of-range indices panic without an
   out-of-bounds read on both checked and prevalidated paths. `const CHECK:
   bool` selects the vector check only at compile time; no new `unsafe` or
   `allow` was added. The rejected gather/prefetch variants were not added.

`octant-data` and `octant-series` keep `#![deny(unsafe_code)]` with the
allowlist; every other crate — including `octant-spk`, `octant-jpl`,
`octant-vsop87`, `octant-elp2000` and `octant-planetary` — is
`#![forbid(unsafe_code)]`. **`xtask` adds one separate audited allow**:
`xtask/src/spk/mmap.rs` (one `#[allow(unsafe_code)]`, read-only mapping of SPK
inputs; `xtask/src/main.rs` keeps `#![deny(unsafe_code)]`). CI's `unsafe-audit`
asserts both allowlists and rejects any `unsafe {` block outside them.

**Residual.** A wrong SAFETY comment is not caught by the compiler. Review of
every new `unsafe` block is mandatory; the allowlist and counts are asserted by
CI and documented in `docs/architecture.md` §"Unsafe" and `docs/developers.md`
§10.

**Evidence.** crate-level `#![forbid(unsafe_code)]`/`#![deny(unsafe_code)]`,
`#[allow(unsafe_code)]` inventory, `.github/workflows/ci.yml` `unsafe-audit`.

### T-12 — Resource exhaustion

**Scenario.** A caller points the loader at a multi-gigabyte file or a
`/dev/zero`-like special file; mapping it exhausts address space or tricks the
evaluator into a huge loop.

**Impact.** Denial of service for the process.

**Mitigation.** `DEFAULT_MAX_FILE_SIZE` is 128 MiB for the analytical loaders;
`DataRoot::new_numeric` (used by `octant-spk`/`octant-jpl`) defaults to
**16 GiB** for multi-GB DE containers. `OCTANT_MAX_FILE_SIZE` overrides the
limit. The size is checked before opening and compared with the mapped length.
The cap is a resource limit, not a security boundary: it bounds address space
and parser work, while integrity is enforced by the checksum and the path
allowlist. Non-regular files, empty files and symlinks are rejected. Term and
record counts are bounded by the file, and the parser is linear in input size.
The sequential `octant-data` parser is `no_std` and allocation-free; with `std`
+ `parallel` the large-container path allocates one result vector bounded by
`section_count` plus a bounded chunk result (≤ 4 × threads), and may initialize
the global rayon pool. `copy-fallback` allocates exactly the checked file size.
The SPK converter writes streamed output with bounded buffers (4 MiB staging
buffers, bounded channels, output worker hashing chunks in one pass) and one
scoped hashing thread per input; its peak RSS is dominated by the mmap'ed input
pages, not by a full in-memory copy (`rewrap-v5` streams with ~7.6 MB RSS).
The parallel v5 chunk hasher allocates only per-chunk digests; single-chunk,
`no_std` and non-parallel builds stay allocation-free.

**Residual.** A multi-GB valid container can still take noticeable time to
validate/evaluate (and SHA-256 costs ~seconds at GB/s rates). Extraction of an
archive is not size-policed by the library. The 16 GiB numerical limit is large
by design; callers with tighter requirements should use a lower limit via
`DataRoot::with_max_file_size`.

**Evidence.** `store.rs` (`checked_metadata`, `DEFAULT_MAX_FILE_SIZE`,
`DEFAULT_MAX_FILE_SIZE_NUMERIC`, `new_numeric`), `docs/data.md`.

### T-13 — Version confusion and downgrade

**Scenario.** An old or relabelled container is interpreted with the wrong
header/section/bank layout: `format_version` 1..4 with the old plain payload
SHA-256 (no chunk table), `OCTBANK3`/`OCTCHEB1`, a bank with `bank_version`
other than 4, a missing `CHUNKED_SHA256` flag, a shifted `chunk_table_offset`,
an unknown numeric encoding, or a future version fed to an old reader.

**Impact.** Misparsed sections, wrong coefficients or a crash.

**Mitigation.** Only `format_version = 5` (128-byte header/sections, required
`CHUNKED_SHA256` flag bit 2, valid `chunk_table_offset`/chunk table/padding),
`term_schema = 8`, `bank_kind` 1/2 and `bank_version = 4` are accepted; any
other value is rejected with `UnsupportedVersion { found, supported: 5 }`,
`UnsupportedTermSchema`, `UnsupportedBankKind`, `UnsupportedBankVersion`,
`InvalidHeader` or `UnsupportedNumericEncoding`. Relabelling also breaks the
required `section_table_len = 128 * section_count`, `chunk_count`/`total_len`
relation, chunk table/root checks and bank magic checks (`OCTBANK4`/`OCTNUM4`).
There is no legacy fallback reader and no v4 dual-reader; `rewrap-v5` is the
explicit offline conversion path.

**Residual.** A future schema added without bumping `format_version` would be
read as an unknown schema and rejected (`UnsupportedTermSchema`), not guessed.

**Evidence.** `Header::parse`, `validate_section`, `parse_numeric_bank`,
`docs/container.md` §8–§10.

### T-14 — Change after checksum verification

**Scenario.** The payload digest passes, then the file is modified in place
before the evaluator reads the coefficients.

**Impact.** The evaluator can consume bytes that were never verified.

**Mitigation.** The descriptor identity is checked around mapping; the data
directory is required to be immutable; `copy-fallback` gives a stable snapshot.

**Residual.** `mmap` does not freeze content. An attacker with write access to
the file after validation is outside the model (see §2). For hostile
multi-tenant environments, use `copy-fallback` and keep the directory on a
read-only mount.

**Evidence.** `store.rs` identity snapshots, crate-level risk note.

## 4. Security invariants

These must remain true; a change that breaks one needs a threat-model update:

1. The parser never panics on arbitrary bytes and never reads outside the
   supplied slice (analytical `OCTBANK4`, numerical `OCTNUM4`, metadata and
   `OCTIDX1` index included).
2. No crate `unsafe` outside the three inventoried files and five allow
   attributes (`mmap.rs` 1, `container.rs` 3 `as_slice` helpers, `sincos/x86.rs`
   1); `xtask` has exactly one separate allow in `xtask/src/spk/mmap.rs`.
   Prevalidated index tokens (Y3) are safe code and cannot be forged outside
   `KernelSet::validate_term_indices`.
3. `DataRoot::open` accepts only the allowlisted names; `open_path` stays inside
   the canonical root and rejects symlinks/reparse points. Explicit
   `OCTANT_*_FILE` paths require `OCTANT_DATA_DIR`, resolve through it, and are
   rejected outside the root (`PathNotAllowed`/`SymlinkNotAllowed`).
4. Every accepted container has a verified chunk table and root
   (`payload_sha256`) when the caller uses `Verify::Payload`; the archive
   verifier always checks every 4 MiB chunk digest and the root.
5. All stored `f64` values in a validated container (analytical and numerical)
   are finite.
6. Release archives contain exactly the allowlisted files; never VSOP2013,
   VSOP2010, TOP2013, TOP2010 or JPL DE/SPK data.
7. Crates never contain `data/`, `dist/`, `*.octant` or `*.tar.zst`.
8. Packaging is deterministic: two builds from the same tree are byte-identical.
9. Numerical bank frames/units/time scale are canonical ICRF/J2000 equatorial,
   XYZ, km/km-s, TDB; other frames are rejected, never silently relabelled.

## 5. Verification map

| Control | Command / location |
|---|---|
| Data hashes | `sha256sum -c data/vsop87/octant/SHA256SUMS`, `.../elp82b/octant/SHA256SUMS` |
| Source reproducibility | `cargo xtask check`, `cargo xtask elp82b check` |
| Archive determinism and contents | `./scripts/package-data.sh` (builds twice, compares) |
| Independent archive audit | `./scripts/verify-data.sh` |
| No data in crates | `./scripts/check-crate-contents.sh` |
| Parser tests | `cargo test -p octant-data --all-features` |
| Numerical encodings/graph tests | `cargo test -p octant-spk`, `cargo test -p octant-jpl` |
| SPK converter tests | `cargo test -p xtask` (and `octant-spk --test writer_roundtrip`) |
| Fuzzing (fallback) | `./fuzz/run-fuzz-like.sh 200` |
| Fuzzing (coverage-guided) | `cargo +nightly fuzz run container_v4` (see `fuzz/README.md`; 1 185 v5 seeds) |
| Path confinement | unit tests in `crates/octant-data/src/path.rs` and `store.rs` |
| Unsafe audit | `.github/workflows/ci.yml` `unsafe-audit` |

## 6. Review triggers

Revisit this document when any of the following changes:

- the container format, chunked SHA-256 tree/domain/chunk size, term schema,
  analytical/numeric bank layouts or index blob;
- the loader's path resolution, mmap, copy-fallback or size-limit logic;
- the data archive contents or packaging script;
- the `unsafe` inventory (`octant-data` mmap/as_slice, `octant-series`, `xtask`
  SPK mmap);
- a new data source, especially one with redistribution restrictions;
- the SPK converter or a new SPK/numeric encoding;
- the supported-version policy in `SECURITY.md`;
- an incident, fuzz finding or CVE affecting the parser or loader.

## 7. Known gaps

- `cargo-fuzz` is not run in CI; the deterministic `fuzz_like` harness is the
  current regression net (the coverage-guided corpus is generated manually).
- The archive is checksummed but not signed.
- There is no independent security review of the SIMD kernels (including the
  new Chebyshev kernels in `octant-series`).
- `SIGBUS` on truncation remains a documented platform limitation.
- Windows has no `O_NOFOLLOW`; a final-component reparse/symlink swap between
  the pre-open check and `open` remains a documented residual (T-02, outside the
  release matrix).
- The public-domain status of VSOP87 and ELP2000-82B is an accepted risk, not a
  confirmed legal fact.
- Converted JPL/SPK containers are local artifacts; their trust follows the
  fetched kernel source and the provenance metadata, not a signed distribution.
