# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- `octant-series`: shared `sin`/`cos` kernels with own Remez coefficients, a
  two/three-constant `pi/2` reduction, SSE4.1 and AVX2 dispatch, a branch-free
  scalar fallback and the reference path for arguments beyond `LIMIT` (platform
  `sin`/`cos`, `libm` when enabled, or the portable polynomial up to `LIMIT`
  when neither is available). Public API: `Strategy`, `KernelSet` (`sin_cos`,
  `sin_cos2`, `sin_cos4`, `sin_cos_batch`, `linear_phase`,
  `multi_arg_phase`), `sin_cos`/`sin_cos2`/`sin_cos4`/`reference_sin_cos`,
  `LIMIT`.
- `octant-series/src/sincos/x86.rs` holds the shared SIMD intrinsics;
  `scripts/gen_sincos.py` writes `sincos/coeffs.rs`.
- `octant-data::parallel` (feature `std`): `physical_core_count()` (Linux
  sysfs/proc topology, fallback to `std::thread::available_parallelism`) and
  `rayon_thread_limit()` (returns `None` when `RAYON_NUM_THREADS` or
  `RAYON_RS_NUM_CPUS` is set). The library sizes the global rayon pool to
  physical cores on first initialization and leaves an application-created pool
  untouched.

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
  and all three are now `#![forbid(unsafe_code)]`.
- `octant-vsop87` calls `KernelSet::linear_phase` on aligned planes; the
  unaligned/foreign-endian fallback decodes terms into stack buffers in chunks
  of 16 (`TERM_CHUNK` in `eval/mod.rs`), matching the AVX2 lane width.
- The public theory APIs are unchanged: `Dataset::kernel_name`, planetary
  `KernelKind`, `Strategy` and the batch signatures keep their shape.
- `octant-elp2000` selects its term kernel from a conservative bound over the
  stored coefficients and validity window: `KernelKind::Reference` (platform
  `sin`/`cos`, `libm` in `no_std`) when the bound is `NaN` or exceeds
  `octant_series::LIMIT`, otherwise AVX2 or portable four-term lanes; the
  shipped container stays on AVX2. `extrapolate()` re-checks the bound per state
  and switches to `Reference` at run time before the polynomial reduction
  saturates.
- `octant::system` (`WorkerScratch`) and `octant-planetary` (`Workspace`)
  reuse per-worker scratch through thread-local storage, so parallel dates
  allocate nothing after the first call on a worker.
- `octant-elp2000` reads the committed schema-6 revision-2 `elp82b.octant`
  (main problem: multi-argument banks; perturbations: linear per-term banks)
  and no longer carries the legacy `TermBank`/`SeriesView`/`LinearCache` path.
  The perturbation phases are already reduced in the container, so
  `Elp82b::from_bytes` only materialises the calibrated main-problem amplitudes. `cargo xtask elp82b convert/check` now
  owns the committed data; the staging `--out` workflow and the legacy `xtask`
  converter were removed.

### Performance

Measured on AMD Ryzen 5 3500U (Zen+, 4C/8T), release profile,
`scaling_governor = performance`, ~2.3–3.4 GHz, loadavg 3–5 on 8 logical CPUs
in 2026-12 (noisy machine; compare ratios). `Before` is the previous tree.

- VSOP87A Earth `state`: 20.88 µs → **15.09 µs** (1.38×); the official
  `vsop87.chk` oracle stays green on all 420 A–E records.
- ELP2000 schema-6 revision 2: `state` **168.0 µs → 143.2 µs** (1.17×),
  ~3.8 ns/term with AVX2 (12.8× the official Fortran), and 48 µs per state for
  a 1 024-date `parallel` batch; the container is 1 460 224 B instead of
  1 931 936 B. See `docs/elp2000.md`.
- Planetary: Mercury `state_with` 938.9 µs → **725.7 µs** (1.29×),
  `state_batch[1]` 1209.7 µs → **725.1 µs** (1.67×); all bodies `Shared` at
  3.69 ns/term (VSOP2013) and 2.50 ns/term (TOP2013) on schema-6 revision 2.
  The `.ctl` reference grid stays within tolerance with worst 5.026×10⁻¹¹
  (5.03×10⁻¹¹ rounded) over 308 records.
- Composite `octant::system`: 1 date `Sequential` 3.476 ms → **2.072 ms**
  (1.68×), 1 date `Auto` 2.011 ms → 1.955 ms (~1.03×, within noise), 64 dates
  `Auto` 82.59 ms → **73.63 ms** (1.12×), 1000 dates `Auto` 1.332 s → **1.127 s**
  (1.18×), with the global rayon pool sized to physical cores and per-worker
  TLS scratch reuse.

### Added (earlier)

- `octant-planetary`: VSOP2013, VSOP2010, TOP2013 and TOP2010 from the
  schema-6 revision-2 linear bank, 9 bodies (VSOP) and 5 (TOP), 5 745 234 terms
  over the four containers. Heliocentric ecliptic-J2000 states (au, au/day) and elliptic
  elements, ICRF rotation, `state`, `state_xyz`, `state_batch` (date-major,
  rayon with `parallel`), `with_extrapolation`, `validity` **from the container
  sections** with the documented calendar-year window checked at load time.
  Errors: `EvalError::{UnsupportedBody, OutOfRange, LengthMismatch, Degenerate}`;
  `DataError::{InvalidValidity, TheoryWindowMismatch}` for a bad stored window.
- Planetary evaluation strategies: `Shared` (one `sin`/`cos` per distinct
  argument, 7.96x reuse on VSOP2013, 12.36x on TOP2010, 5.2 ns/term) and
  `Dense` (four consecutive terms per call, the reference path, 17.2 ns/term).
  Both are bit-identical because `sin_cos(x)` is lane 0 of `sin_cos4`.
- Planetary kernels: AVX2+FMA four-argument `sin`/`cos` through
  `octant-series` (no `unsafe` in the theory crate), 1-ULP portable polynomial
  with `force-scalar`, reference fallback when an argument can exceed `1e8` rad.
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
  `no_std` builds and crate-content checks; the unsafe audit pins the documented
  allowlist (see the current entry under `Unreleased`).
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

- `Dataset::from_bytes` performs one extra pass over the terms to bound the
  argument magnitude; datasets whose arguments exceed `LIMIT = 1e8` select the
  reference kernel (platform `sin`/`cos`, `libm` when enabled, or the portable
  fallback when neither is available).

### Fixed

- The `unsafe` allowlist is three files / five `#[allow(unsafe_code)]`
  attributes: `octant-data/src/mmap.rs` (1, read-only map),
  `octant-data/src/container.rs` (3: `F64Array`/`I16Array`/`U32Array::as_slice`)
  and `octant-series/src/sincos/x86.rs` (1, SIMD intrinsics). `I16Array::as_slice`
  and `U32Array::as_slice` now return `Option<&[i16]>`/`Option<&[u32]>`; the CI
  `unsafe-audit` job asserts the file set and the 1/3/1 allow counts and rejects
  `unsafe {` blocks outside those files.
- `octant-series` and `octant-vsop87` compile `no_std` without `libm`: the
  reference kernel falls back to the portable polynomial up to `LIMIT = 1e8`
  (shipped VSOP87 arguments stay below it). `octant-elp2000` and
  `octant-planetary` still require `libm` in `no_std`: their `math.rs` shims
  need `sqrt`/`atan2` (the planetary crate also `hypot`/`powf`); `lib.rs`
  emits `compile_error!` otherwise.
- Explicit `OCTANT_VSOP87*_FILE`, `OCTANT_ELP82B_FILE` and
  `OCTANT_PLANETARY_FILE` paths are confined to `OCTANT_DATA_DIR`:
  `DataDirRequiredForExplicitPath` without the root, and
  `PathNotAllowed`/`SymlinkNotAllowed` for escapes and symlinks. The Windows
  final-component TOCTOU is documented as a residual (Windows is outside the
  release matrix); Unix uses `O_NOFOLLOW` plus canonicalization.
- `octant-planetary` validates stored validity windows at runtime instead of
  `debug_assert!`: `InvalidValidity { body_id }` for non-finite/inverted
  windows and `TheoryWindowMismatch { body_id }` outside a 400-day tolerance.
- `LoadError::MmapFailed { path, source }` retains the OS error and exposes it
  through `std::error::Error::source()`.
- Documentation fact-check: SHA-256 comes from the pinned `sha2` crate (not an
  in-crate implementation, and there is no CRC32C helper), tests are listed by
  their real paths, and stale references to removed precomputed-cache and
  feature material are gone from the docs.
- Unsafe allowlist wording in the `octant-vsop87` and `octant-elp2000` crate
  docs now matches the audited three-file / five-`#[allow(unsafe_code)]` list
  (`mmap.rs` 1, `container.rs` 3, `sincos/x86.rs` 1).
- `octant-vsop87` gates the `variant` macro module on the variant features, so
  `cargo test -p octant --no-default-features` no longer warns about an unused
  `define_vsop87_variant` macro.
