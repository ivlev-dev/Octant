# Security policy

Octant is an offline astronomy library. Its attack surface is the `.octant`
container parser (analytical `OCTBANK4` and numerical `OCTNUM4` banks, optional
metadata and `OCTIDX1` index), the read-only data loader, the release archive
and the local SPK converter. There is no network service, account system or
privileged daemon.

The full asset list, trust boundaries and residual risks are in
[`THREAT_MODEL.md`](THREAT_MODEL.md).

## Supported versions

Octant is pre-1.0. Security fixes are made on the latest minor line and, when
the fix is low risk, backported one line. Data archives follow the library line
that produced them.

| Version | Supported | Notes |
|---|---|---|
| Unreleased | Yes | universal v5 containers (`format_version = 5`, `term_schema = 8`, chunked SHA-256 with 4 MiB chunks + domain-separated root, `OCTBANK4`/`OCTNUM4` bank v4), prevalidated indices (`ValidatedTermIndices`, Y3), ELP2000-82B, planetary fetch-only, numerical SPK/JPL (`octant-spk`, `octant-jpl`), data archive v5 |
| `0.2.x` | Critical fixes only | earlier containers, ELP2000-82B, earlier data archive |
| `0.1.x` | Critical fixes only | earlier containers, VSOP87, earlier data archive |
| `< 0.1` | No | development snapshots |
| Data archive v5 | Yes | current release artifact (`octant-data-v5.tar.zst`) |
| Data archive v4 | Legacy | superseded by v5 (removed); v1..v4 containers are rejected |
| Data archive v3 | Legacy | superseded by v4; hashes remain verifiable |
| Data archive v2/v1 | Legacy | superseded; hashes remain verifiable |

Third-party dependencies are supported at the versions pinned in `Cargo.lock`.
Report vulnerabilities in `memmap2`, `sha2` (pinned `=0.10.9`; runtime SHA-NI
on x86/x86-64 in both `octant-data` and `xtask`, portable fallback otherwise,
no `asm` feature), `rayon` (optional dependency of `octant-data` behind
`parallel`, pinned `=1.12.0`) or the Rust toolchain to their maintainers;
Octant will bump or pin once a fixed version exists.

## Reporting a vulnerability

**Preferred: GitHub private vulnerability reporting.** Use the *Security* tab of
the repository hosting this project and choose *Report a vulnerability*. The
report stays private until an advisory is published.

If private reporting is unavailable, open a public issue titled
`Security contact requested` **without technical details** and wait for a
private channel. Do not paste a proof of concept, a malicious container or
exploit steps into a public issue.

A useful report contains:

- affected version or commit and the container/archive format version (the
  current format is `format_version = 5`, `term_schema = 8`, chunked SHA-256
  (4 MiB chunks, chunk table + root), analytical `OCTBANK4` v4 or numerical
  `OCTNUM4` v4, archive v5);
- the target platform (Linux/macOS/Windows, 32/64-bit) and enabled features
  (`mmap`, `copy-fallback`, `parallel`, `simd`, `force-scalar`, `libm`);
- whether the input is a container (analytical or numerical), a data directory,
  an environment variable, a release archive or the SPK converter (`xtask spk`);
- a minimal reproducer when possible: the smallest `.octant` file or archive,
  a synthetic `OCTNUM4`/`OCTBANK4` fixture, an SPK header, or a byte sequence
  and the exact call (`Container::parse`, `Container::parse(bytes,
  Verify::HeaderOnly)`, `DataRoot::open`, `open_path`, `Ephemeris::from_bytes`,
  `cargo xtask spk convert`, …);
- the observed result (panic, wrong value, out-of-bounds read, hang, write
  outside `--out`) and the expected result;
- any suggested fix or test.

For data-integrity issues include the SHA-256 of the archive or file and the
output of `./scripts/verify-data.sh` if it applies.

Please do not:

- test against infrastructure you do not own;
- publish details before a fix or a coordinated disclosure date;
- attach the fetch-only IMCCE planetary data (VSOP2013/VSOP2010/TOP2013/TOP2010),
  NAIF/JPL SPK kernels or converted multi-GB `.octant` containers to a report;
  a description or a tiny synthetic fixture is enough.

## What is in scope

- Panic, hang, out-of-bounds read or arithmetic overflow in
  `octant_data::Container::parse` or its accessors for either bank kind,
  metadata or the `OCTIDX1` index.
- Any path-confinement bypass in `DataRoot` or the `OCTANT_*_FILE` resolution:
  traversal, symlink following, absolute escape, unexpected file names, an
  explicit path accepted outside `OCTANT_DATA_DIR`, or an explicit path accepted
  without `OCTANT_DATA_DIR`.
- `unsafe` misuse in the crate inventory: `octant-data/src/mmap.rs`,
  `octant-data/src/container.rs` (`F64Array`/`I16Array`/`U16Array::as_slice`)
  and `octant-series/src/sincos/x86.rs`, including missing target-feature
  checks. The crate inventory is three files / five `#[allow(unsafe_code)]`
  attributes (1 in `mmap.rs`, 3 in `container.rs`, 1 in `x86.rs`); `xtask` has
  one separate audited allow in `xtask/src/spk/mmap.rs`.
- Zero-plane, interleaved `[S_i, C_i]` and `u16` shared-index validation in
  analytical `OCTBANK4` v4 banks, including acceptance of structurally valid
  fully-zero sections and rejection of `args_count > 65 536`
  (`BadSharedArgumentCount`) or out-of-range indices.
- Numerical `OCTNUM4` v4 bank validation: header/flags/version, target/center,
  record strides (fixed encodings 1/3/5: non-zero, multiple of 8, at least the
  exact payload size; compact exact-payload or legacy 64-byte-padded with a
  zero per-record tail), 32-byte descriptors, time tags, block indexes,
  auxiliary parameters, SoA planes, finite values, zero gaps/padding,
  validity/frame/units/time-scale checks and all seven encodings (1..7). No
  panics or out-of-bounds reads on mutated/truncated containers.
- Verification-cache and single-parse behavior: analytic `File::dataset()`
  parses `Container` once in `Payload` mode, builds the dataset from it, and
  caches only the `Ok`/`Err` outcome in a per-handle `OnceLock` (repeated `Ok`
  calls still validate structurally; concurrent first calls may parse in
  parallel); numerical `File::ephemeris()` does the same (`from_container`);
  no cached error or `HeaderOnly` path bypasses structural checks.
- v5 chunked integrity (`format_version = 5`, header flag bit 2
  `CHUNKED_SHA256`, `chunk_table_offset` at bytes `120..128`): content
  `bytes[128..chunk_table_offset)` hashed in 4 MiB chunks, `chunk_count × 32` B
  table after content, zero padding to 64 bytes, `payload_sha256` root =
  SHA-256(domain `OCTANT-V5-CHUNKED-SHA256` || u64 LE CHUNK_SIZE || u64 LE
  hashed_len || u64 LE chunk_count || digests). Any accepted container with a
  bad chunk digest, bad root, malformed table/offset/padding, content running
  past `chunk_table_offset`, or a v1..v4 container accepted without
  `UnsupportedVersion { found, supported: 5 }` is in scope. Parallel
  multi-chunk hashing (`std` + `parallel`, `chunk_count > 1`) must stay
  deterministic (chunk order, structural error priority over
  `ChecksumMismatch`, no data race/panic) and single-chunk/`no_std` stays
  allocation-free.
- Single-date SIMD term sums: safe `KernelSet::sum_terms_1date_*` wrappers
  validate slice lengths and all `u16` argument indices (vector maximum on
  AVX2/SSE4.1) before accessing the trig table; out-of-bounds indices panic
  without an out-of-bounds read, and AVX2/SSE4.1/portable paths are bit-identical.
- Prevalidated index token (Y3): `ValidatedTermIndices` must have private fields
  and be constructible only through `KernelSet::validate_term_indices(index,
  table_len)` (all indices `< table_len`, cap 65 536); `*_prevalidated`
  wrappers must check plane lengths and `trig.len() >= table_len` in O(1)
  before SIMD access, so no forged/stale token or short trig table yields an
  out-of-bounds read. Checked and prevalidated paths share the same arithmetic
  and stay bit-identical.
- Parallel validation (`std` + `parallel`, containers ≥ 2 MiB with ≥ 2
  sections, analytical and numerical, including chunked validation of large
  numeric record banks when sections < 2 × threads): any divergence from the
  sequential path — changed error order or priority (including the lowest
  failing byte offset for `CorruptSection`, `ChecksumMismatch` reported before
  a structural error in the overlapped `Verify::Payload` path), missed check,
  or panic/data race in the rayon pool path.
- Checksum bypass: a container accepted with a wrong chunk digest/root
  (`payload_sha256`) or malformed chunk table/padding, or a release archive
  accepted with modified contents; a `rewrap-v5` success with a wrong old v4
  payload SHA-256 or non-byte-identical content.
- Packaging defects that put data files into a `.crate`, or fetch-only IMCCE
  or NAIF/JPL data into a release archive.
- SPK converter issues: panic, out-of-bounds read, infinite loop, non-bounded
  memory/thread use, non-deterministic/non-byte-identical output or wrong
  chunk table/root in the SHA-NI background input-hash / 4 MiB staging output
  pipeline, or writing outside `--out`/temporary file when converting a
  malformed DAF/SPK file or rewrapping a malformed v4 container; silently
  relabelling an unsupported frame instead of returning a typed error.
- Integer/alignment/endianness assumptions that break a supported platform.
- A malformed container that makes the evaluator return `NaN`/`inf` without a
  typed error when the container itself should have been rejected.

## What is out of scope

- A local attacker who can write the data directory before it is opened. Such
  an attacker can supply a self-consistent container with any coefficients and
  a matching checksum; checksums provide integrity, not authenticity.
- `SIGBUS` caused by truncating or rewriting a file after it has been mapped.
  This is a platform property of `mmap`; use `copy-fallback` or an immutable
  directory. It is documented, not a vulnerability.
- Denial of service from an archive that is enormous on disk, or from
  evaluating millions of valid terms/records. The per-file cap is a resource
  limit (128 MiB analytical, 16 GiB numerical by default,
  `OCTANT_MAX_FILE_SIZE` override), not a security boundary.
- Numerical accuracy of VSOP87, ELP2000-82B, VSOP2013/2010, TOP2013/2010 or
  JPL DE/SPK kernels. Report coefficient/theory/kernel issues upstream (IMCCE,
  NAIF/JPL) or as ordinary bugs.
- License disputes about upstream data. See `docs/licenses.md`; this is a legal
  question, not a security report.
- Vulnerabilities in third-party crates or the Rust toolchain (report upstream).
- Missing hardening that requires a hostile local user with the same privileges
  as the process.
- TOCTOU on the final path component on Windows: reparse points/symlinks are
  checked before opening and file identity is compared around mapping, but there
  is no `O_NOFOLLOW` equivalent; the final-component race is a documented
  residual outside the release matrix (`THREAT_MODEL.md` T-02). On Unix it is
  closed with `O_NOFOLLOW` plus canonicalization checks.

## Our process

- **Acknowledgement:** target within 3 business days.
- **Triage:** target within 7 business days, with a severity assessment and a
  remediation plan.
- **Fix:** target 30 days for high severity, 90 days for other issues, depending
  on complexity. Pre-1.0 APIs may change to fix a soundness issue.
- **Disclosure:** coordinated, default 90 days after acknowledgement or when a
  fixed release is available, whichever comes first. We will credit reporters
  who ask to be credited and will publish a GitHub Security Advisory. A CVE is
  requested for memory-safety and path-confinement issues.
- **Regression:** every confirmed report gets a test or a fuzz seed before the
  fix is merged. The coverage-guided targets are `container`, `container_v4`
  and `theories`; `fuzz/README.md` explains how to add a reproducer.

These are goals, not contractual guarantees. This project has no bug bounty
program.

## Safe harbor

We will not pursue legal action for research that stays within this policy:
testing your own copy of the library and data, avoiding privacy violations and
service disruption, and reporting findings privately before disclosure. If a
third party owns the affected system, get their permission first.

## Verifying a release

```bash
./scripts/verify-data.sh dist/octant-data-v5.tar.zst
```

The verifier checks the member allowlist, deterministic metadata, the internal
`SHA256SUMS`, every container header (`format_version = 5`, required
`CHUNKED_SHA256` flag bit 2, `chunk_table_offset`, 128-byte sections,
`term_schema = 8`, analytical `OCTBANK4`, `bank_version = 4`, known flags,
zero/interleaved planes, `u16` indices), the chunk table, every 4 MiB chunk
digest, the domain-separated root and zero trailing padding, exact sizes and
v5 manifests. Compare the reported archive SHA-256 with a value obtained
independently (a second mirror, a rebuild, or a downstream lockfile); the
archive ships a checksum, not a signature. The current archive is
**2 974 922 bytes** with SHA-256
`e3909c30120cb1320d13e9b72101fcd40feeee5e435fb4607f0573578463e1ee`.

## Security-relevant changes

Changes to the container format, the numeric index/bank layouts, the loader, the
`unsafe` inventory, the SPK converter, the packaging script or the
supported-version table require a `THREAT_MODEL.md` update in the same pull
request. See §6 of that document for the review triggers.
