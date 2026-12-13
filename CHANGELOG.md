# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Workspace skeleton: `octant-core`, `octant-data`, `octant-vsop87`, `octant`
  and `octant-tests`.
- `xtask` converter from the official fixed-width VSOP87 files to the
  self-describing `.octant` container, with strict validation, reproducible
  `check`, and `package` commands.
- Data packaging script producing `octant-data-v1.tar.zst` with manifest,
  checksums, NOTICE and provenance.
- CI: formatting, clippy, tests, docs, data reproducibility, feature matrix,
  `no_std` build and crate-content checks.
- Root documentation, license files and data attribution (`NOTICE`).

### Performance

- Vectorised evaluator: AVX2+FMA (four terms at a time) and SSE4.1+FMA (two
  terms) kernels with run-time dispatch, plus a portable scalar kernel; selected
  once per dataset. `Dataset::kernel_name` reports the choice.
- The evaluator carries its own Remez `sin`/`cos` polynomials
  (`scripts/gen_sincos.py`, 1 ULP) instead of calling the platform `libm`.
- `f64::mul_add` is no longer used unconditionally: without
  `target-feature = "fma"` it was a correctly rounded *software* FMA, which was
  the single largest cost in the old evaluator.
- Batch entry points `Dataset::states_into` (four epochs per pass) and
  `Dataset::states_for_bodies_into`, both allocation-free, with the optional
  `parallel` feature evaluating bodies on a rayon pool.
- Feature flags `simd` (default), `force-scalar` (portable path, used by CI) and
  `parallel`; `bench-kernels` exposes measurement hooks.
- Measured on a Ryzen 5 3500U: Earth `state` 195 µs → 32 µs (6.2×), nine-body
  batch 2.0 ms → 376 µs sequential and 128 µs with `parallel`.
- Accuracy: SIMD kernels agree with the platform reference within 5.7e-14 AU on
  variants A/C/E, and within 1.6e-10 AU (absolute, 1.7e-15 relative) on the
  unwrapped `L` component of B/D; the portable kernel without hardware FMA stays
  within 7.3e-12 AU. `vsop87.chk` stays 420/420.

### Changed

- `octant-vsop87` drops `forbid(unsafe_code)` in favour of `deny(unsafe_code)`
  with exactly one `#[allow(unsafe_code)]` module (`eval/x86.rs`); the workspace
  now has two documented unsafe sites instead of one.
- `Dataset::from_bytes` performs one extra pass over the terms to bound the
  argument magnitude; datasets whose arguments exceed 1e8 fall back to the
  platform `sin`/`cos`.
