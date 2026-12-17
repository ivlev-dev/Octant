# Octant threat model

Status: applies to the current workspace (container format v3 with
`term_schema = 6` revision 3, data archive v3): VSOP87 A–E, ELP2000-82B, and
the fetch-only VSOP2013/VSOP2010/TOP2013/TOP2010 theories. Container and
archive formats are specified in [`docs/container.md`](docs/container.md) and
[`docs/data.md`](docs/data.md).

This document covers the library, the data loader, the generated data and the
release archive. It is intentionally narrow: Octant is an offline numerical
library, not a service. There is no network, no authentication, no user database
and no privileged daemon.

## 1. Assets

| Asset | Why it matters | Where it lives |
|---|---|---|
| Ephemeris coefficients | wrong values silently produce wrong positions | `data/**/octant/*.octant`, release archive |
| Container parser | memory safety and availability for any caller | `crates/octant-data/src/container.rs` |
| File loader | path confinement, symlink and race handling | `crates/octant-data/src/{store,path,mmap}.rs` |
| Payload digest | detects corruption and tampering, not forgery | container header, `SHA256SUMS` |
| Release archive | the artifact users actually install | `dist/octant-data-v3.tar.zst` |
| License boundary | VSOP/TOP data must not be redistributed | `NOTICE`, `docs/licenses.md`, packaging script |
| Build reproducibility | a rebuilt archive must be byte-identical | `scripts/package-data.sh`, `xtask` |

## 2. Trust model

Assumptions:

- The data directory is **local**. Its contents are treated as untrusted *as
  data*: the parser must survive arbitrary bytes. The directory itself is
  assumed to be controlled by the user or the system administrator.
- The archive is distributed over an untrusted channel. `SHA256SUMS` detects
  accidental corruption but is not a signature; whoever can replace the archive
  can replace the checksum file too.
- The caller decides which file to open. `OCTANT_DATA_DIR` and explicit paths
  are configuration, not secrets.
- No network access happens at build time or run time. The optional
  `scripts/fetch-planetary-data.sh` is a manual, separate action.
- Rust dependencies come from crates.io and are pinned by `Cargo.lock`; supply
  chain of the Rust toolchain and crates.io itself is outside this model.

Adversaries **in scope**:

- A corrupted or truncated file: interrupted download, full disk, sparse file,
  filesystem error, broken converter.
- A malicious or buggy container: every header field, section record, bank
  offset and coefficient is attacker-controlled.
- A path-injection attempt through the public API or `OCTANT_*_FILE`
  environment variables: `..`, absolute paths, separators, symlinks, odd
  extensions.
- A concurrent rewrite during load: file replaced or truncated between
  `stat`, `open`, `mmap` and use.
- A tampered release archive, including one that adds VSOP2013/TOP data.
- Accidental license contamination: shipping fetch-only IMCCE data.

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
  results. Validity windows are checked, extrapolation is opt-in.
- Accuracy of the published VSOP87/ELP2000-82B theories themselves; report
  those upstream, not as Octant vulnerabilities.
- Denial of service through an archive that is enormous on disk; the loader
  caps individual files (128 MiB) but does not police the extraction process.

## 3. Threats and mitigations

### T-01 — `mmap` and `SIGBUS`

**Scenario.** Another process truncates or punches a hole in a `.octant` file
after it is mapped. Reading the map raises `SIGBUS` on Unix; the process dies
and cannot report a typed error.

**Impact.** Availability only; no memory corruption (the map is read-only).

**Mitigation.** `MmapStore` keeps the `File` open for the lifetime of the map
so the inode is not recycled; size and identity are compared before mapping and
after mapping. Loading is documented as requiring an immutable data directory.
`copy-fallback` reads the file into a `Vec` and does not have this failure mode.

**Residual.** A truncation after the final `fstat` is undetectable and can still
raise `SIGBUS`. This is a platform property of `mmap`, not fixable inside the
library. Users who cannot guarantee immutability must use `copy-fallback` and
accept the allocation cost.

**Evidence.** `crates/octant-data/src/mmap.rs`, `store.rs` (`open_mmap`),
crate-level risk note.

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

**Evidence.** `crates/octant-data/src/path.rs`, `store.rs` (`resolve_name`,
`resolve_path`, `reject_symlink`, `open_read_only`), and the `file_env` tests
in each theory crate.

### T-03 — Path traversal and unexpected file names

**Scenario.** Caller or environment supplies `../../etc/passwd`,
`/tmp/evil.octant`, `vsop87a.octant/../x`, an embedded NUL, a backslash path on
Unix, or an unexpected name such as `vsop2012.octant` or `planetary.octant`.

**Impact.** Reading an unintended file; in the worst case parsing arbitrary
data, which the parser is expected to reject safely.

**Mitigation.** `validate_file_name` rejects empty names, NUL, `/`, `\`, `.`,
`..`, multiple components and any extension other than `.octant`.
`is_allowed_file_name` restricts `DataRoot::open` to the ten allowlisted names:
the six bundled containers (`vsop87a.octant` … `vsop87e.octant`,
`elp82b.octant`) and the four fetch-only planetary containers
(`vsop2013.octant`, `vsop2010.octant`, `top2013.octant`, `top2010.octant`).
Explicit `OCTANT_VSOP87A_FILE` … `E`, `OCTANT_ELP82B_FILE` and
`OCTANT_PLANETARY_FILE` are resolved through `DataRoot::from_env()`: the root is
required (`LoadError::DataDirRequiredForExplicitPath` when `OCTANT_DATA_DIR` is
missing), and the path is opened with `open_path`, which requires the canonical
path to stay under the root and to keep the `.octant` extension. Escapes via an
absolute path or `..` return `PathNotAllowed`; symlinks/reparse points return
`SymlinkNotAllowed`.

**Residual.** `open_path` intentionally accepts any `*.octant` inside the root,
so a user who puts a hand-made container there can load it. That is a feature,
and the parser treats it as untrusted input.

**Evidence.** `path.rs` unit tests, `store.rs`, and `crates/octant-*/tests/
file_env.rs` (`OCTANT_*_FILE` confinement).

### T-04 — Corrupted or tampered payload

**Scenario.** A byte flips in a coefficient, a file is truncated, or an attacker
edits a container in place.

**Impact.** Wrong ephemeris values, or a parser error. Wrong values are worse
than a crash because they are silent.

**Mitigation.** Every container carries `payload_sha256` over `bytes[128..]`;
`Container::parse(Verify::Payload)` recomputes it. The whole file digest is in
the external `SHA256SUMS`; the release archive ships one and
`scripts/verify-data.sh` re-checks every entry plus the payload digest inside
each container. The data pipeline (`cargo xtask check`, `cargo xtask elp82b
check`) rebuilds containers and compares them byte-for-byte with the committed
files.

**Residual.** The digest is not a signature. An attacker who can write the
container can recompute it. A modification between the checksum pass and later
reads is covered by T-05/T-01.

All default file loaders (`octant-planetary`, `octant-vsop87`,
`octant-elp2000`: `File::open*`, `File::open_from_env`) use `Verify::Payload`
and reject a corrupted payload before `dataset()` returns. The only way to skip
the digest is an explicit `Verify::HeaderOnly` opt-in through `*_with_verify`
(or `Container::parse(bytes, Verify::HeaderOnly)`), intended for a trusted,
immutable data directory or when the caller hashes the file by other means. In
that mode the structural parser, path confinement and mmap/`stat` snapshot
checks still run, `File::payload_verified()` stays `false`, and
`File::verify_payload()` can check and cache the digest later. `HeaderOnly`
does not change the default and does not accept structurally malformed or
non-finite containers.

**Evidence.** `Container::parse`, `Verify::Payload`, `checksum.rs`,
`crates/octant-{planetary,vsop87,elp2000,jpl}/src/file.rs` (or `variant.rs` for
the VSOP87 variants), `scripts/verify-data.sh`, `scripts/package-data.sh`.
JPL DE kernels are fetched only by `scripts/fetch-jpl-ephemeris.sh` into a
scratch directory (with `Content-Length` and local SHA-256 sidecars) and are
converted locally; no DE SPK/container is bundled in the archive.

### T-05 — Parser bounds, overflow and panics

**Scenario.** A malformed header claims `section_count = 0xffff_ffff`,
`term_len` points past the file, a bank plane offset overlaps another plane, or
arithmetic overflows `usize` on a 32-bit target.

**Impact.** Panic (availability), out-of-bounds read (memory safety), or an
infinite loop.

**Mitigation.** The sequential parser/validation path is `no_std`,
allocation-free and contains no `unsafe`, and validates in the order documented
in `docs/container.md` §10: magic, version, endianness, header length,
`total_len == bytes.len()`, 8-byte alignment, section-table bounds, per-section
enums and validity, term bounds and non-overlap, section extension fields, key
ordering, per-body consistency, payload digest, metadata bounds. With `std` and
the optional `parallel` feature, containers of at least 2 MiB with at least two
sections run the independent per-section checks on a rayon pool; results are
collected in table order and cross-section checks remain sequential, so the
first error in table order is identical to the sequential path. On that path
the payload SHA-256 is computed concurrently with structural validation, but
validation is still awaited first, so a structural error wins over
`ChecksumMismatch`. The parallel path allocates one bounded result vector
(one entry per section, ~42 KiB for VSOP2013) and may initialize the global
rayon pool (physical-core sized, respecting `RAYON_NUM_THREADS`/
`RAYON_RS_NUM_CPUS`); it performs no unchecked arithmetic and adds no `unsafe`.
All size
arithmetic is checked (`checked_mul`, `checked_add`, `try_from`); every slice
access goes through `get(..)`. `term_offset` must not decrease across sections,
so term ranges are disjoint. Bank planes must be 8-aligned, inside `term_len`,
non-overlapping and match the declared counts; schema 6 rejects non-finite
`f64` values. Revision 3 also validates zero-plane flags against offsets (a set
`ZERO_*` flag requires offset `0`, a clear flag a non-zero offset), rejects
`INTERLEAVED_SC` unless it is a shared linear bank with both `S` and `C`
present (`s_off` pair plane, `c_off = 0`), bounds `args_count` to `1..=65 536`
(`BadSharedArgumentCount`), checks every `u16` index against `args_count`, and
requires zero trailing padding shorter than 64 bytes. Zero planes carry no
bytes and are not scanned or added to overlap ranges. Malformed input maps to a
typed `DataError`, never to a panic. The only `unsafe` in `container.rs` is the
three audited `as_slice` zero-copy helpers (T-06/T-11), not parser logic.

**Residual.** Validation is hand-written. A missing check is a bug; the fuzz
targets and the deterministic `fuzz_like` harness exist to find it. Coverage is
not exhaustive, and `cargo-fuzz` is not run in CI yet.

Schema-7 (`OCTCHEB1`) sections are checked by the same parser before checksum:
`term_schema`, kind/mode/time-unit enums, empty schema-6 extension fields,
64-byte section alignment, 192-byte bank header/revision/flags/target/center,
64-byte descriptor table bounds, checked plane offsets/lengths without overlaps
or unordered planes, zero gaps/padding, finite midpoints/radii/coefficients,
strictly ascending non-overlapping record intervals and exact validity equality.
The zero-copy `ChebyshevRecord` planes reuse `F64Array::as_slice` (no new
allow). No schema-7 byte can reach unchecked slicing; fuzz-like mutation and
truncation tests cover the new parser path.

**Evidence.** `container.rs` (parser and unit tests),
`crates/octant-data/tests/{v2_container,schema6_rev3,schema7}.rs`, `fuzz/**`.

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
`from_le_bytes`. Term offsets and section tables are required to be 8-aligned
as a format invariant, but correctness does not depend on the mapping base
address.

**Residual.** None identified beyond the invariants above.

**Evidence.** `container.rs` readers; `docs/container.md` §2–§4.

### T-07 — Non-finite and absurd coefficients

**Scenario.** A container stores `NaN`, `±inf`, or values so large that the
evaluator produces `NaN` silently.

**Impact.** Wrong results propagated into user code; possible denial of service
if the caller loops on non-finite values.

**Mitigation.** Every stored `f64` is checked with `is_finite` during
validation: schema-6 bank planes (linear, shared, per-term and multi-argument,
including the interleaved `[S_i, C_i]` pair plane, checked once as one
contiguous `2 * count` plane) and multi-argument coefs/calibration/period
planes. Logical zero planes (`ZERO_*`) store no bytes and are not scanned;
accessors yield `0.0` and a calibrated bank with `HAS_CAL | ZERO_CAL_B` still
applies its stored partials. Validity bounds must be
finite and ordered in the container parser, and `octant-planetary` re-checks
them at runtime (`DataError::InvalidValidity { body_id }`) and rejects a stored
window more than 400 days from the documented theory window
(`DataError::TheoryWindowMismatch { body_id }`). Calibration counts and
parameter identifiers are validated. The evaluator itself does not accept
out-of-window dates unless the caller explicitly asks for extrapolation.

**Residual.** Finite but numerically hostile coefficients (for example large
multipliers) can still produce large angles. The evaluator handles argument
reduction; extreme inputs are a correctness concern for the theory crate, not a
memory-safety one.

**Evidence.** `validate_section`, `Schema6Bank::all_finite`,
`crates/octant-data/tests/schema6_rev3.rs` (zero planes, interleaved pairs,
`u16` indices, `BadSharedArgumentCount`).

### T-08 — Archive tampering and authenticity

**Scenario.** A user downloads `octant-data-v3.tar.zst` from a mirror that
serves a modified archive and a matching `SHA256SUMS`.

**Impact.** Arbitrary coefficients, or extra files such as fetch-only VSOP2013
containers.

**Mitigation.** The archive is deterministic and its contents are allowlisted:
`scripts/verify-data.sh` rejects any member outside the expected thirteen, checks
metadata (mode 0644, uid/gid 0, mtime 0), verifies `SHA256SUMS` inside the
archive, validates every container header (`format_version = 3`,
`term_schema = 6`, `bank_version = 3`, known flags `0x1FFF`, zero/interleaved
offset invariants, `u16` indices) and payload digest, verifies the exact
container sizes and checks the merged/index `manifest.toml` against the
archived bytes. The packaging script refuses to include planetary data. The
archive bit pattern is reproducible, so independent rebuilds can be compared
out of band; the current artifact is `octant-data-v3.tar.zst` (2 973 500 B,
SHA-256 `5f5218991eb01e257bbf9d77efca1d92d7a3c879c403db9aad895e15948a8f98`).

**Residual.** There is no signature or transparency log. A mirror that controls
both files defeats the checksum. Downstreams should pin the archive SHA-256 in
their own lockfile and compare against an independently obtained value. Signing
is a possible future addition, not a current guarantee.

**Evidence.** `scripts/package-data.sh`, `scripts/verify-data.sh`,
`dist/SHA256SUMS`.

### T-09 — Fetch-only planetary data leaks into a release

**Scenario.** A developer runs `cargo xtask planetary convert` into the
repository, or edits the packaging script, and VSOP2013/VSOP2010/TOP2013/TOP2010
containers end up in an archive or a crate.

**Impact.** License violation: IMCCE requires authorisation to reproduce those
data and restricts commercial/professional use. This is a legal and
reputational risk, not memory corruption.

**Mitigation.** The converter refuses to write inside a repository; the fetch
script writes to a scratch directory outside the tree; `package-data.sh` builds
an explicit file list and never scans `data/` for extra containers;
`verify-data.sh` rejects names containing `vsop2013`, `vsop2010`, `top2013` or
`top2010`; `scripts/check-crate-contents.sh` fails if any crate would package
data files. `NOTICE` and `docs/licenses.md` state the restriction.

**Residual.** A human can still bypass the scripts. Code review of the packaging
list and CI running `verify-data.sh` are the controls.

**Evidence.** `scripts/fetch-planetary-data.sh`, `scripts/package-data.sh`,
`scripts/verify-data.sh`, `scripts/check-crate-contents.sh`.

### T-10 — License contamination of the code

**Scenario.** Vendored Fortran reference code or an upstream `README` with
unclear terms is copied into the repository and relicensed under MIT/Apache.

**Impact.** Legal risk for redistributors.

**Mitigation.** Only the data files with the documented risk acceptance are
vendored. ELP2000-82B Fortran sources and binaries are explicitly excluded;
VSOP87 `vsop87.f`/`example.f` are excluded. Generated containers are covered by
the same attribution as their source data and are not relicensed. Code and data
licenses are stated separately in `NOTICE` and `docs/licenses.md`.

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
sites are exempt, each with a SAFETY comment. `octant-data` and `octant-series`
keep `#![deny(unsafe_code)]` with the allowlist below; every other crate is
`#![forbid(unsafe_code)]`. The inventory is exactly **three files** with
**five** `#[allow(unsafe_code)]` attributes:

1. `crates/octant-data/src/mmap.rs` — one allow; one read-only
   `MmapOptions::map` call. The `File` stays open, the map is never writable,
   and the checked metadata window is described in T-01/T-02.
2. `crates/octant-data/src/container.rs` — three allows: the zero-copy
   `F64Array::as_slice`, `I16Array::as_slice` and `U16Array::as_slice`
   conversions, each guarded by little-endian, length and alignment checks and
   returning `Option<&[T]>` (fallback: `from_le_bytes`).
3. `crates/octant-series/src/sincos/x86.rs` — one allow: the shared AVX2/FMA
   `sin`/`cos` kernel behind runtime feature detection, with scalar, portable
   and reference/libm fallbacks.

The `octant-series` extraction is complete: `octant-vsop87`, `octant-elp2000`
and `octant-planetary` contain no `unsafe` and call the shared kernels. A
regression that reintroduces a per-theory SIMD site or widens the allowlist
must fail review; the `unsafe-audit` CI step asserts the three files and the
counts (1, 3, 1) and rejects any `unsafe {` block outside them.

The parser/validation logic and the theory term loops are `unsafe`-free; the
container zero-copy helpers are the only decoding `unsafe`. SIMD kernels operate
on already-validated coefficient arrays and use masked or remainder-handled
tail loops; the scalar path is the reference and is bit-identical by test.

**Residual.** A wrong SAFETY comment is not caught by the compiler. Review of
every new `unsafe` block is mandatory; the allowlist and counts are asserted by
CI and documented in `docs/architecture.md` B10/§9.1.

**Evidence.** crate-level `#![forbid(unsafe_code)]`/`#![deny(unsafe_code)]`,
`#[allow(unsafe_code)]` inventory, `.github/workflows/ci.yml` `unsafe-audit`,
`docs/architecture.md` §"unsafe".

### T-12 — Resource exhaustion

**Scenario.** A caller points the loader at a multi-gigabyte file or a
`/dev/zero`-like special file; mapping it exhausts address space or tricks the
evaluator into a huge loop.

**Impact.** Denial of service for the process.

**Mitigation.** `DEFAULT_MAX_FILE_SIZE` is 128 MiB; the size is checked before
opening and compared with the mapped length. The cap is a resource limit, not a
security boundary: it bounds address space and parser work, while integrity is
enforced by the checksum and the path allowlist. Non-regular files, empty files
and symlinks are rejected. Term counts are bounded by `term_len`, which is
bounded by the file, and the parser is linear in input size. The sequential
`octant-data` parser is `no_std` and allocation-free; with `std` + `parallel`
the large-container path allocates one result vector bounded by `section_count`
(one `Result<u64, DataError>` per section, ~42 KiB for VSOP2013) and may
initialize the global rayon pool, so allocation remains bounded by the input
size. `copy-fallback` allocates exactly the checked file size.

**Residual.** A 128 MiB container with millions of tiny terms can still take
noticeable time to validate and evaluate. Extraction of an archive is not
size-policed by the library.

**Evidence.** `store.rs` (`checked_metadata`), `DEFAULT_MAX_FILE_SIZE`,
`docs/data.md`.

### T-13 — Version confusion and downgrade

**Scenario.** A revision-2 (or earlier) container is relabelled with
`format_version = 3`, a `bank_version` other than 3 is supplied, or a future
version is fed to an old reader, so section records, flags or planes are
interpreted with the wrong layout.

**Impact.** Misparsed sections, wrong coefficients or a crash.

**Mitigation.** Only `format_version = 3` (112-byte section records),
`term_schema = 6` and revision-3 banks (`bank_version = 3`, flags in
`0x1FFF`) are accepted; any other value is rejected with `UnsupportedVersion`,
`UnsupportedTermSchema` or `UnsupportedBankVersion`. Revision-1/2 containers
fail at the header (`format_version` 1/2) and a relabelled rev2 bank fails at
the bank header (`bank_version` 2). Relabelling also changes the required
`section_table_len = 112 * section_count` and fails the header invariant.
There is no legacy fallback reader.

**Residual.** A future schema added without bumping `format_version` would be
read as an unknown schema and rejected (`UnsupportedTermSchema`), not guessed.

**Evidence.** `Header::parse`, `validate_section`, `docs/container.md` §9–§10.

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
   supplied slice.
2. No `unsafe` outside the three inventoried files and five allow attributes
   (`mmap.rs` 1, `container.rs` 3 `as_slice` helpers, `sincos/x86.rs` 1).
3. `DataRoot::open` accepts only the ten allowlisted names; `open_path` stays
   inside the canonical root and rejects symlinks/reparse points. Explicit
   `OCTANT_*_FILE` paths require `OCTANT_DATA_DIR`, resolve through it, and are
   rejected outside the root (`PathNotAllowed`/`SymlinkNotAllowed`).
4. Every accepted container has a verified `payload_sha256` when the caller uses
   `Verify::Payload`; the archive verifier always checks it.
5. All stored `f64` values in a validated container are finite.
6. Release archives contain exactly the allowlisted files; never VSOP2013,
   VSOP2010, TOP2013 or TOP2010.
7. Crates never contain `data/`, `dist/`, `*.octant` or `*.tar.zst`.
8. Packaging is deterministic: two builds from the same tree are byte-identical.

## 5. Verification map

| Control | Command / location |
|---|---|
| Data hashes | `sha256sum -c data/vsop87/octant/SHA256SUMS`, `.../elp82b/octant/SHA256SUMS` |
| Source reproducibility | `cargo xtask check`, `cargo xtask elp82b check` |
| Archive determinism and contents | `./scripts/package-data.sh` (builds twice, compares) |
| Independent archive audit | `./scripts/verify-data.sh` |
| No data in crates | `./scripts/check-crate-contents.sh` |
| Parser tests | `cargo test -p octant-data --all-features` |
| Fuzzing (fallback) | `./fuzz/run-fuzz-like.sh` |
| Fuzzing (coverage-guided) | `cargo +nightly fuzz run container_v3` (see `fuzz/README.md`) |
| Path confinement | unit tests in `crates/octant-data/src/path.rs` and `store.rs` |

## 6. Review triggers

Revisit this document when any of the following changes:

- the container format, a term schema or a bank layout;
- the loader's path resolution, mmap or copy-fallback logic;
- the data archive contents or packaging script;
- the `unsafe` inventory (`octant-data` mmap/as_slice and `octant-series`);
- a new data source, especially one with redistribution restrictions;
- the supported-version policy in `SECURITY.md`;
- an incident, fuzz finding or CVE affecting the parser or loader.

## 7. Known gaps

- `cargo-fuzz` is not run in CI; the deterministic `fuzz_like` harness is the
  current regression net.
- The archive is checksummed but not signed.
- There is no independent security review of the SIMD kernels.
- `SIGBUS` on truncation remains a documented platform limitation.
- Windows has no `O_NOFOLLOW`; a final-component reparse/symlink swap between
  the pre-open check and `open` remains a documented residual (T-02, outside the
  release matrix).
- The public-domain status of VSOP87 and ELP2000-82B is an accepted risk, not a
  confirmed legal fact.
