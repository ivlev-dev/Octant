# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- `octant-vsop87`: opt-in `prepared` feature (default). `Dataset::prepare` and
  `File::prepared` copy every term into three `f64` columns once (24 bytes per
  term) and return a `PreparedDataset` with `position`, `state`, `states_into`
  and `states_for_bodies_into`; metadata, validity intervals, body, coordinate
  and `alpha` bookkeeping are preserved. The default `Dataset` is unchanged.
- `octant-tests`: prepared-dataset integration tests (every variant, both batch
  entry points, all 420 oracle records, `parallel` on and off) and a
  `prepared` criterion bench.
- `octant-series`: shared `sin`/`cos` kernels with own Remez coefficients, a
  two/three-constant `pi/2` reduction, SSE4.1 and AVX2 dispatch, a branch-free
  scalar fallback and the platform `sin`/`cos` path for arguments beyond `1e8`.
  Public API: `Strategy`, `KernelSet` (`sin_cos`, `sin_cos2`, `sin_cos4`,
  `sin_cos_batch`), `sin_cos`/`sin_cos2`/`sin_cos4`/`reference_sin_cos`, `LIMIT`.
- `octant-series/src/sincos/x86.rs` is now the workspace's only SIMD `unsafe`
  site; `scripts/gen_sincos.py` writes its coefficients.

### Changed

- `octant-data` now accepts exactly one wire format: `format_version = 2`,
  `term_schema = 6` with the revision-2 192-byte `OCTBANK3` bank
  (`bank_version = 2`). Legacy schema readers, the `v1` AoS layout and the
  schema-3 SoA bank were removed from the parser, the converters and the
  fixtures.
- The data release is one deterministic schema-6 rev2 archive
  (`dist/octant-data-v2.tar.zst`): `scripts/package-data.sh` checks the exact
  container sizes and calls `xtask vsop87 check6` / `xtask elp82b check6`, and
  `scripts/verify-data.sh` validates format version, term schema, bank version,
  member set, sizes and the merged/theory manifests.
- `fuzz/`: the schema-1 `container_v1` target and the legacy schema-5 fixtures
  were removed. `container` and `container_v2` now exercise only the schema-6
  revision-2 parser; the corpus generator copies the five VSOP87 containers and
  `elp82b.octant` and emits structural prefixes.
- `octant-vsop87`, `octant-elp2000` and `octant-planetary` evaluate `sin`/`cos`
  through `octant-series`; their duplicated kernels and `x86` modules are gone
  and all three are now `#![forbid(unsafe_code)]`. The workspace therefore has
  **two** `unsafe` sites instead of four (`octant-data/src/mmap.rs` and
  `octant-series/src/sincos/x86.rs`).
- `octant-vsop87` evaluates arguments in chunks of 32 terms through
  `KernelSet::sin_cos_batch`; a call per four terms costs almost twice as much.
- The public theory APIs are unchanged: `Dataset::kernel_name`, planetary
  `KernelKind`, `Strategy` and the batch signatures keep their shape.
- `octant-elp2000` reads the committed schema-6 revision-2 `elp82b.octant`
  (main problem: multi-argument banks; perturbations: linear per-term banks)
  and no longer carries the legacy `TermBank`/`SeriesView`/`LinearCache` path.
  The `linear-phase` feature is gone: the perturbation phases are already
  reduced in the container, so `Elp82b::from_bytes` only materialises the
  calibrated main-problem amplitudes. `cargo xtask elp82b convert/check` now
  owns the committed data; the staging `--out` workflow and the legacy `xtask`
  converter were removed.

### Performance

- VSOP87 prepared dataset (`prepared` feature): one-body `state` is **13–18 %**
  faster with AVX2 (Earth 24.2 → 20.3 µs, Venus 16.0 → 13.6 µs, Saturn
  47.2 → 41.0 µs, ~15 % on average) and **1.5–2×** faster with `force-scalar`.
  A 64-date `states_into` batch is neutral (±2 %): it keeps four epochs in the
  four lanes and never transposed the term records.
- VSOP87: within 5 % of the previous fused kernel (Earth `state` 33 µs versus
  31.5 µs; the single-body 6× speedup over v0.1 is preserved).
- Planetary: within 7 % (5.55 ns/term versus 5.19 ns/term on VSOP2013).
- ELP2000 schema-6 revision 2: **156 µs** per state with AVX2 (~4.1 ns/term,
  11.8× the official Fortran) and 48 µs per state for a 1 024-date `parallel`
  batch; the container is 1 460 224 B instead of 1 931 936 B. See
  `docs/elp2000.md`.

### Added (earlier)

- `octant-planetary`: VSOP2013, VSOP2010, TOP2013 and TOP2010 from the
  schema-6 revision-2 linear bank, 9 bodies (VSOP) and 5 (TOP), 5 745 234 terms
  over the four containers. Heliocentric ecliptic-J2000 states (au, au/day) and elliptic
  elements, ICRF rotation, `state`, `state_xyz`, `state_batch` (date-major,
  rayon with `parallel`), `with_extrapolation`, `validity` **from the container
  sections** with the documented calendar-year window as a debug cross-check.
  Errors: `OutOfBody`, `OutOfRange`, `LengthMismatch`, `Degenerate`.
- Planetary evaluation strategies: `Shared` (one `sin`/`cos` per distinct
  argument, 7.96x reuse on VSOP2013, 12.36x on TOP2010, 5.2 ns/term) and
  `Dense` (four consecutive terms per call, the reference path, 17.2 ns/term).
  Both are bit-identical because `sin_cos(x)` is lane 0 of `sin_cos4`.
- Planetary kernels: AVX2+FMA four-argument `sin`/`cos` (fourth audited
  `unsafe` site, `crates/octant-planetary/src/x86.rs`, temporary until
  `octant-series`), 1-ULP portable polynomial with `force-scalar`, platform
  fallback when an argument can exceed `1e8` rad.
- Planetary accuracy: official `.ctl` grids worst `5.198e-11` over 308 records
  (ten-decimal print precision); `VSOP2013_ctl.txt` long range worst
  `1.280e-9 au` (Neptune), `4.814e-9 au` for Pluto.
- `octant` facade: `planetary` feature (default) re-exporting
  `octant_planetary`.

- `octant-elp2000`: the ELP2000-82B lunar theory, evaluated from the v2
  `elp82b.octant` container (36 sections, 37 872 terms) through the existing
  `octant-data` reader. Geocentric spherical (`LunarState`, arcseconds/km) and
  Cartesian (`LunarCartesianState`, km and km/day) states in the mean dynamical
  ecliptic/equinox of J2000, with Table G/H calibration
  (`B2 = dA/dDELG`, `B3 = dA/dDELE`, `B4 = dA/dDELEP`), analytical velocities
  through the notice's `P/Q` precession matrix, `state_batch`, `extrapolate()`
  and a `SeriesAudit` view.
- ELP accuracy: notice Table H `5.241e-6` km; official `ELP82B_2` grid
  (5 280 dates) `2.636e-6` km over 1800–2200 and `1.951e-5` km over
  `J2000 ± 4000` years (median `1.491e-7` km); kernel spread `≤1e-9` km.
- ELP kernels: AVX2+FMA four-term lanes with a vectorised `sin_cos`, portable
  four-lane and scalar fallbacks, runtime dispatch, `force-scalar`, `simd` and
  `parallel` (`state_batch` on a rayon pool).
- `octant` facade: `elp2000` feature (default) re-exporting `octant_elp2000`.
- `docs/elp2000.md`; `scripts/elp82b-reference.sh` regenerates the official
  Fortran comparison grid without vendoring the Fortran sources.
- `xtask elp82b`: the calibration golden value for the ELP3 `0 0 1 0` term now
  uses the official `-20905.35504324328` (the ELP3 `-2A·DELNU/3` distance scale
  applies to every distance term; the previous regression test passed
  `distance = false`).
- `octant-data`: `elp82b.octant` added to the bundled path allowlist.

- Workspace skeleton: `octant-core`, `octant-data`, `octant-vsop87`, `octant`
  and `octant-tests`.
- `xtask` converter from the official fixed-width VSOP87 files to the
  self-describing `.octant` container, with strict validation and reproducible
  `check`.
- Data packaging script producing a deterministic archive with manifest,
  checksums, NOTICE and provenance (the current name and layout are documented
  in `docs/data.md` §6).
- CI: formatting, clippy, tests, docs, data reproducibility, feature matrix,
  `no_std` build and crate-content checks; the unsafe audit now pins three
  sites (mmap, VSOP87 SIMD, ELP SIMD).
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
