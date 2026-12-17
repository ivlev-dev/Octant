# Security policy

Octant is an offline astronomy library. Its attack surface is the `.octant`
container parser, the read-only data loader and the release archive. There is no
network service, account system or privileged daemon.

The full asset list, trust boundaries and residual risks are in
[`THREAT_MODEL.md`](THREAT_MODEL.md).

## Supported versions

Octant is pre-1.0. Security fixes are made on the latest minor line and, when
the fix is low risk, backported one line. Data archives follow the library line
that produced them.

| Version | Supported | Notes |
|---|---|---|
| Unreleased | Yes | v3 containers (`format_version = 3`, `term_schema = 6` revision 3, `bank_version = 3`), ELP2000-82B, data archive v3 |
| `0.2.x` | Critical fixes only | v2 containers, ELP2000-82B, data archive v2 |
| `0.1.x` | Critical fixes only | v1 containers, VSOP87, data archive v1 |
| `< 0.1` | No | development snapshots |
| Data archive v3 | Yes | current release artifact |
| Data archive v2 | Legacy | superseded by v3; hashes remain verifiable |
| Data archive v1 | Legacy | superseded by v2; hashes remain verifiable |

Third-party dependencies are supported at the versions pinned in `Cargo.lock`.
Report vulnerabilities in `memmap2`, `sha2`, `rayon` (now also an optional
dependency of `octant-data` behind `parallel`, pinned `=1.12.0`) or the Rust
toolchain to their maintainers; Octant will bump or pin once a fixed version
exists.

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
  current format is `format_version = 3`, `term_schema = 6` revision 3,
  archive v3);
- the target platform (Linux/macOS/Windows, 32/64-bit) and enabled features
  (`mmap`, `copy-fallback`, `parallel`, `simd`, `force-scalar`, `libm`);
- whether the input is a container, a data directory, an environment variable
  or the packaging scripts;
- a minimal reproducer when possible: the smallest `.octant` file or archive,
  or a byte sequence and the exact call (`Container::parse`, `DataRoot::open`,
  `open_path`, …);
- the observed result (panic, wrong value, out-of-bounds read, hang) and the
  expected result;
- any suggested fix or test.

For data-integrity issues include the SHA-256 of the archive or file and the
output of `./scripts/verify-data.sh` if it applies.

Please do not:

- test against infrastructure you do not own;
- publish details before a fix or a coordinated disclosure date;
- attach the fetch-only IMCCE planetary data (VSOP2013/VSOP2010/TOP2013/TOP2010)
  or large JPL DE SPK/container data to a report; a description is enough.

## What is in scope

- Panic, hang, out-of-bounds read or arithmetic overflow in
  `octant_data::Container::parse` or its accessors.
- Any path-confinement bypass in `DataRoot` or the `OCTANT_*_FILE` resolution:
  traversal, symlink following, absolute escape, unexpected file names, an
  explicit path accepted outside `OCTANT_DATA_DIR`, or an explicit path accepted
  without `OCTANT_DATA_DIR`.
- `unsafe` misuse in the three inventoried files (`octant-data/src/mmap.rs`,
  `octant-data/src/container.rs` `F64Array`/`I16Array`/`U16Array::as_slice`,
  and `octant-series/src/sincos/x86.rs`), including missing target-feature
  checks. The inventory stays exactly three files / five
  `#[allow(unsafe_code)]` attributes (1 in `mmap.rs`, 3 in `container.rs`, 1 in
  `x86.rs`); revision 3 replaced `U32Array` with `U16Array` without adding an
  allow or weakening any check.
- Zero-plane, interleaved `[S_i, C_i]` and `u16` shared-index validation in the
  schema-6 revision-3 parser, including acceptance of structurally valid
  fully-zero sections and rejection of `args_count > 65 536`
  (`BadSharedArgumentCount`) or out-of-range indices.
- Schema-7 (`OCTCHEB1`) Chebyshev bank validation and `octant-jpl` parsing:
  alignment, descriptor/plane bounds, finite coefficients, monotonic
  non-overlapping record intervals, zero padding and validity equality; no
  panics or out-of-bounds reads on mutated/truncated containers.
- Parallel validation (`std` + `parallel`, containers ≥ 2 MiB with ≥ 2
  sections): any divergence from the sequential path — changed error order or
  priority (including `ChecksumMismatch` reported before a structural error in
  the overlapped `Verify::Payload` path), missed check, or panic/data race in
  the rayon pool path.
- Checksum bypass: a container accepted with a wrong `payload_sha256`, or a
  release archive accepted with modified contents.
- Packaging defects that put data files into a `.crate`, or fetch-only IMCCE
  data (VSOP2013/VSOP2010/TOP2013/TOP2010) into a release archive.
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
  evaluating millions of valid terms; the per-file cap is 128 MiB. It is a
  resource limit, not a security boundary.
- Numerical accuracy of VSOP87, ELP2000-82B, VSOP2013/2010 or TOP2013/2010.
  Report coefficient or theory issues upstream (IMCCE) or as ordinary bugs.
- License disputes about the upstream data. See `docs/licenses.md`; this is a
  legal question, not a security report.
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
  fix is merged. The coverage-guided targets are `container`, `container_v3`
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
./scripts/verify-data.sh dist/octant-data-v3.tar.zst
```

The verifier checks the member allowlist, deterministic metadata, the internal
`SHA256SUMS`, every container header (v3 format, schema-6 revision 3, known
flags, zero/interleaved planes, `u16` indices) and every payload digest.
Compare the reported archive SHA-256 with a value obtained independently (a
second mirror, a rebuild, or a downstream lockfile); the archive ships a
checksum, not a signature. The current archive is 2 973 500 bytes with SHA-256
`5f5218991eb01e257bbf9d77efca1d92d7a3c879c403db9aad895e15948a8f98`.

## Security-relevant changes

Changes to the container format, the loader, the `unsafe` inventory, the
packaging script or the supported-version table require a `THREAT_MODEL.md`
update in the same pull request. See §6 of that document for the review
triggers.
