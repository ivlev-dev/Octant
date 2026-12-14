# `octant-planetary`: VSOP2013, VSOP2010, TOP2013, TOP2010

The crate evaluates the official IMCCE analytical planetary theories of
Mercury..Pluto from a schema-6 revision-2 `.octant` container and converts the
elliptic elements to heliocentric states with the reference `ELLXYZ` algorithm.

Schema-6 revision 2 is the only layout `octant-planetary` loads.
`cargo xtask planetary convert` writes it; schema 5 and schema-6
revision 1 are legacy layouts and are rejected when the dataset is built.

| theory | fitted to | bodies | container |
|---|---|---|---|
| VSOP2013 | INPOP10a | Mercury, Venus, EMB, Mars, Jupiter..Pluto | `vsop2013.octant` |
| VSOP2010 | DE405 | same | `vsop2010.octant` |
| TOP2013 | INPOP10a | Jupiter..Pluto | `top2013.octant` |
| TOP2010 | DE405 | Jupiter..Pluto | `top2010.octant` |

## API

```rust
use octant_core::{JulianDate, Tdb};
use octant_planetary::{Body, File, Planetary, Strategy, Theory, Workspace};

let file = File::open_from_env(Theory::Vsop2013)?;   // OCTANT_PLANETARY_FILE / OCTANT_DATA_DIR
let mut dataset = file.dataset()?;                    // validates the container
let state = dataset.state(Body::Mars, JulianDate::<Tdb>::J2000)?;
assert!((state.position.x).is_finite());

// Reuse a workspace in hot loops (the shared strategy needs a `sin`/`cos` table).
let mut workspace = Workspace::new();
let _ = dataset.state_with(Body::Mars, JulianDate::<Tdb>::J2000, &mut workspace)?;

// Batch, date-major over all bodies.
let dates = [JulianDate::<Tdb>::J2000];
let mut out = vec![state; dates.len() * dataset.bodies().len()];
dataset.states_batch(&dates, &mut out)?;
```

Main entry points:

| item | meaning |
|---|---|
| `Planetary::from_bytes` / `from_store` / `File::dataset` | parse and validate a container |
| `state`, `state_with`, `state_xyz` | heliocentric ecliptic-J2000 state, au and au/day |
| `state_icrf` | the same state rotated into the ICRF frame of the reference code |
| `elements` | `a` (au), `l` (rad), `k, h, q, p` (dimensionless) |
| `state_batch`, `states_batch` | caller-owned output slices, validated before writing |
| `validity`, `has`, `bodies` | metadata |
| `with_extrapolation` | view that evaluates outside the validity window |
| `set_strategy` | `Shared` (default) or `Dense` (reference path) |
| `kernel`, `term_count`, `argument_count` | diagnostics |

Errors are [`EvalError`]: `UnsupportedBody`, `OutOfRange { start_jd, end_jd, jd }`,
`LengthMismatch { expected, found }`, `Degenerate { body_id, jd }`. Container
problems surface as [`octant_data::DataError`].

## Load and verification

`File` opens the container read-only (mmap by default, `copy-fallback` on
request) and validates it in two steps: a structural parse of the whole file and
a SHA-256 digest of the payload (`bytes[128..]`). The default constructors
always compare the digest before `dataset()` succeeds:

| item | verification |
|---|---|
| `File::open`, `open_path`, `open_from_env`, `open_copy`, `open_path_copy` | `Verify::Payload` (default) |
| `File::*_with_verify(..., Verify::HeaderOnly)` | structure only; **the checksum is not checked** |
| `File::verify_payload` | runs the payload digest once and caches the result |
| `File::payload_verified` | whether this handle has a successful digest |
| `File::verify_mode` | the mode requested at open time |

`Verify::HeaderOnly` is an opt-in fast start-up path for a trusted, immutable
data directory. It removes the SHA-256 pass only: every structural check, the
`DataRoot` path allowlist and the mmap/`stat` TOCTOU checks run exactly as
before, and the format and the data are untouched. In that mode `dataset()`
does **not** check the checksum — `payload_verified()` stays `false` — so call
`verify_payload()` once the first evaluation is running (or at any later
point) to close the gap:

```rust
use octant_data::Verify;

let file = File::open_path_with_verify(&root, "vsop2013.octant", Verify::HeaderOnly)?;
let dataset = file.dataset()?;       // structural validation only
// ... start evaluating ...
file.verify_payload()?;              // SHA-256, cached per handle
```

Both paths report corruption as `DataError::ChecksumMismatch`; the difference is
only *when* the check happens.

## Units, frame and time

* **Time**: `JulianDate<Tdb>`; the internal variable is
  `t = (JD − 2451545)/365250` Julian millennia. Every section declares
  `time_unit = 1` (millennium); any other unit is rejected at load time.
* **Frame**: heliocentric ecliptic J2000, the frame the theories are defined in.
  `state_icrf` applies the rotation the official `.ctl` files use
  (`ε = 23°26′21.41136″`, `φ = −0.05188″`; TOP2010 uses `21.40960″`/`−0.05028″`).
* **Units**: au, au/day, radians.
* No light-time, aberration or nutation: VSOP/TOP end at the J2000 ecliptic.

## Series, strategies and kernels

A schema-6 revision-2 section stores each term as

```
S·sin(φ0 + φ1·t) + C·cos(φ0 + φ1·t)
```

and an element is `Σ_α t^α · Σ_terms(...)`. The same `(φ0, φ1)` appears in up
to six coordinates and several powers: measured reuse is **7.96×** for VSOP2013
and **12.36×** for TOP2010.

The `(φ0, φ1)` pairs are deduplicated in the file: one table per body plus a
`u32` index per term. The bank is the 192-byte `OCTBANK3` header
(`bank_version = 2`, `time_unit = 1` for Julian millennia,
`bank_mode = 1` linear-shared) with `S`, `C` and the index per term, i.e.
20 bytes per term instead of 32 in the legacy 32-byte layout. The loader reads
the table zero-copy instead of rebuilding it; `tests/schema6.rs` covers the
revision-2 layout, the shared-table bookkeeping and the bit-identical
`Shared`/`Dense` strategies.

Schema 5 and schema-6 revision 1 are legacy layouts and `octant-planetary` does
not load them: `Planetary::from_bytes`/`File::dataset` fail with
`DataError::UnsupportedTermSchema` or `DataError::UnsupportedBankVersion`.
`convert` only writes revision 2, so a legacy container must be rebuilt before
it can be used.

| theory | terms | shared args | schema 5 | schema-6 rev 2 |
|---|---:|---:|---:|---:|
| `vsop2013` | 2 607 947 | 327 677 | 83.67 MB | 57.64 MB |
| `vsop2010` | 2 525 121 | 318 609 | 81.02 MB | 55.84 MB |
| `top2013` | 336 428 | 34 538 | 10.90 MB | 7.43 MB |
| `top2010` | 275 738 | 22 303 | 8.96 MB | 6.02 MB |
| **total** | 5 745 234 | | 184.54 MB (176.0 MiB) | 126.93 MB (121.04 MiB) |

Sizes are decimal MB except where MiB is stated. Revision 2 is about 31%
smaller than schema 5 for the four theories.

* `Strategy::Shared` (default) evaluates `sin`/`cos` once per distinct argument
  and gathers the value for every term.
* `Strategy::Dense` evaluates four consecutive terms per call, reading the phase
  planes sequentially. It is the reference path for tests and is ~3× slower.

`KernelKind::sin_cos` is defined as lane 0 of `KernelKind::sin_cos4` for every
kernel (scalar polynomial, AVX2+FMA four-lane, platform/libm fallback), so the
two strategies return bit-identical results. The AVX2 kernel is selected at
run time (`simd`, not `force-scalar`) and falls back to the 1-ULP portable
polynomial otherwise; when the largest argument of a container could exceed
`1e8` rad the platform implementation is used instead.

The accumulation order is per section into a local sum and then into the
element. That is not cosmetic: at `|t| = 6.5` the mean longitude reaches
1.5×10⁵ rad (one ULP is 3×10⁻¹¹ rad), and adding every term into the large
accumulator instead costs ~7×10⁻¹⁰ rad and ~2×10⁻¹⁰ au in position.

## Validity

The window comes **from the container sections**; `Theory::validity_jd` keeps the
documented calendar-year interval and `Planetary::from_bytes` checks the stored
window against it at runtime (no longer only a `debug_assert!`): a non-finite or
inverted stored window returns `DataError::InvalidValidity { body_id }`, and a
stored boundary more than **400 days** away from the documented boundary returns
`DataError::TheoryWindowMismatch { body_id }` (the tolerance allows for
published theory-window rounding).

| theory | planets (calendar years) | Pluto |
|---|---|---|
| VSOP2013, TOP2013 | −4000 … +8000 | 1500 … 3000 |
| VSOP2010, TOP2010 | −3000 … +3000 | 1500 … 3000 |

Pluto is published only for 1500–3000 (`VSOP2013/ephemerides/README.pdf`,
"Remark for Pluto"), which is why every container stores that narrower window
for Pluto. A date outside the window returns `OutOfRange`; there is no clamping.
`with_extrapolation()` evaluates anyway, and the caller owns the risk.

## Accuracy

Against the official `.ctl` grids (33 body/date combinations per family, 11
dates each, elements + ecliptic XYZ and velocities + ICRF XYZ and velocities):

| theory | compared values | worst difference |
|---|---|---|
| VSOP2013 | 99 records | 4.997×10⁻¹¹ |
| VSOP2010 | 99 records | 5.020×10⁻¹¹ |
| TOP2013 | 55 records | 5.026×10⁻¹¹ |
| TOP2010 | 55 records | 4.997×10⁻¹¹ |

The current schema-6 revision-2 run compares 308 records over the four theories
with worst difference 5.026×10⁻¹¹ (5.03×10⁻¹¹ rounded; test tolerance
5.198×10⁻¹¹). These are at the print precision of the reference files (ten
decimals), i.e. indistinguishable from exact.
Against the 245 Chebyshev state vectors of
`VSOP2013_ctl.txt` (−4500…+4500) the worst position difference is
**1.280×10⁻⁹ au** (Neptune) and 4.814×10⁻⁹ au for Pluto, which is the
Chebyshev fit itself; the series evaluation is far more accurate.

This comparison needs the official IMCCE files, so it is **not** part of
pull-request CI. It runs in the weekly/manual `planetary-reference` workflow;
see [Data](#data-fetch-only-do-not-redistribute).

The pull-request gate is data-free: `tests/structural.rs` covers the container
parser, the revision-2 bank and rejection of legacy layouts, and
`tests/reference_synthetic.rs` evaluates a schema-6 revision-2 container with
fixed coefficients (four shared arguments over 18 terms, all six elements and
two time powers) against a hand-summed element table and an independent
classical Kepler solution.

## Performance

Measured on 2026-12-14 on AMD Ryzen 5 3500U (Zen+, 4C/8T), release profile,
`scaling_governor = performance`, ~2.3–3.4 GHz, loadavg 3–5 on 8 logical CPUs
(noisy machine — read the ratios). All figures use the schema-6 revision-2
containers and AVX2 + FMA; the full VSOP2013/TOP2013 table is in
[`benchmarks.md`](benchmarks.md).

| path | ns/term | µs per date |
|---|---:|---:|
| VSOP2013, one body (Mercury) | 3.50 | 952.8 |
| **VSOP2013, all bodies (`Shared`)** | **3.69** | **9 620** |
| VSOP2013, all bodies (`Dense`) | 17.24 | 44 974 |
| VSOP2013 `state_batch`, 512 dates (sequential) | 3.28 | 893.1 |
| **TOP2013, all bodies (`Shared`)** | **2.50** | **840.2** |
| TOP2013, all bodies (`Dense`) | 15.03 | 5 057.9 |

With `--features parallel` and 8 threads, a 512-date `state_batch` reaches
1.45 ns/term (~423 µs per date) for VSOP2013 and 0.89 ns/term (~35 µs per
date) for TOP2013. With the `parallel` feature and 128+ dates the batch runs on
a rayon pool; the earlier pre-rev2 baseline measured 5.2 ns/term (`Shared`) for
VSOP2013 and 4.0 ns/term for TOP2013.

The benchmark's own `Planetary::from_bytes` parse (no payload digest) takes
100.46 ms for the 57.64 MB VSOP2013 container and 11.64 ms for the 7.43 MB
TOP2013 container. Revision 2 reads the shared argument table zero-copy from
the container; the earlier schema-5 load baseline (138.6 ms default
`Verify::Payload`, 69.6 ms `HeaderOnly`, 66.7 ms deferred `verify_payload()`)
included rebuilding the 327 k-entry argument table and is not comparable.
`Verify::HeaderOnly` still removes the payload digest and `verify_payload()`
still moves it off the start-up path; the rev2 `HeaderOnly`/deferred split has
not been re-measured separately. Reproduce the load measurement with:

```bash
cargo test -p octant-planetary --release --test file_verify -- --ignored --nocapture
```

Reproduce the throughput figures with:

```bash
cargo bench -p octant-planetary
```

## Data: fetch-only, do not redistribute

The series are IMCCE data and their use is subject to conditions
(<https://www.imcce.fr/mentions-legales>). They are **not** in this repository,
not in the published crates and not in any release archive of the library.

```bash
scripts/fetch-planetary-data.sh /tmp/octant-planetary-data
cargo xtask planetary convert --raw /tmp/octant-planetary-data --out /tmp/octant-planetary-out
export OCTANT_DATA_DIR=/tmp/octant-planetary-out
# Optional explicit path; it must stay inside OCTANT_DATA_DIR:
# export OCTANT_PLANETARY_FILE=/tmp/octant-planetary-out/vsop2013.octant
```

`convert` writes schema-6 revision-2 containers; there is no flag to write a
legacy layout. `scripts/fetch-planetary-data.sh` pins every URL and
SHA-256 and prints the conditions; `cargo xtask planetary convert` refuses to
write inside a repository. See `NOTICE` for the attribution.

Tests and benchmarks read `OCTANT_PLANETARY_DIR` and default to
`/tmp/opencode/planetary-schema6rv2` when it is unset; point it at the
directory you converted if you used a different `--out`.

### CI: data-free in pull requests, official in the scheduled run

Pull-request CI never downloads the series. It runs `tests/structural.rs`,
`tests/schema6.rs` and `tests/reference_synthetic.rs`: the last builds a
schema-6 revision-2 container with known coefficients (four shared arguments
over 18 terms, all six elements and both time powers), checks the elements
against a hand sum and the state against an independent Kepler solution.
`tests/reference.rs` compiles but is a no-op when the data are absent.

The official `.ctl` comparison runs in
`.github/workflows/planetary-reference.yml`, scheduled weekly and available via
*Run workflow*. It fetches the raw series and converts them into schema-6
revision-2 containers under `/tmp`, then runs `tests/reference` against the
`.ctl` grids and the long-range Chebyshev vectors. Nothing is committed, cached
or uploaded, because the IMCCE conditions forbid redistribution.

Local equivalent:

```bash
scripts/fetch-planetary-data.sh /tmp/octant-planetary-data
cargo xtask planetary convert --raw /tmp/octant-planetary-data --out /tmp/octant-planetary-out

# what the scheduled workflow runs
OCTANT_PLANETARY_DIR=/tmp/octant-planetary-out \
OCTANT_PLANETARY_DATA=/tmp/octant-planetary-data \
  cargo test -p octant-planetary --release --test reference -- --nocapture

# data-free pull-request suites
cargo test -p octant-planetary --test structural --test reference_synthetic --test schema6
```

The four container names are on the `DataRoot` name allowlist
(`octant_data::path::ALLOWED_FILE_NAMES`), so `File::open`/`open_from_env` find
them in `OCTANT_DATA_DIR` by exact name. An explicit `OCTANT_PLANETARY_FILE` is
confined to the canonical `OCTANT_DATA_DIR` root: `OCTANT_DATA_DIR` is required
whenever the explicit variable is set (otherwise the loader returns
`LoadError::DataDirRequiredForExplicitPath`), and paths outside the root
(including absolute/`..` escapes) or symlinks are rejected with
`LoadError::PathNotAllowed` / `LoadError::SymlinkNotAllowed`.
`DataRoot::new` allows up to 128 MiB per file — a resource limit, not a security
boundary — which covers every revision-2 container: TOP2010/TOP2013 (6.02 and
7.43 MB), VSOP2010 (55.84 MB) and VSOP2013 (57.64 MB). Use
`DataRoot::with_max_file_size` only if you want a tighter bound.

## Features

| feature | default | effect |
|---|---|---|
| `std` | yes | `std` support; required by `mmap`, `simd` and `parallel` |
| `mmap` | yes | memory-mapped file loading |
| `copy-fallback` | no | read the file into memory instead of mapping it |
| `simd` | yes | compile the AVX2 kernel and dispatch at run time |
| `force-scalar` | no | never select the intrinsic kernel |
| `parallel` | no | evaluate `state_batch` dates on a rayon pool |
| `libm` | no | `sqrt`/`atan2`/`hypot`/`powf` (and platform-quality `sin`/`cos` beyond `LIMIT`) for `no_std` builds |
| `bench-kernels` | no | cross-kernel measurement hooks (not stable) |

`no_std` builds need `libm`; the shared argument table uses `alloc` in both
modes. `octant-series` itself compiles without `std` or `libm` (portable
`sin`/`cos` fallback up to `LIMIT = 1e8`), but this crate's `math.rs` shims
return `NaN` for `sqrt`/`atan2`/`hypot`/`powf` without `libm`, and `lib.rs`
rejects `no_std` without `libm` with `compile_error!` (the failure is in the
orbit/frame math, not `sin`/`cos`). `force-scalar` only changes run-time
selection, so the SIMD code stays compiled and linted while CI exercises the
portable path.

## `unsafe`

The crate is `forbid(unsafe_code)`. The `sin`/`cos` kernels and their
AVX2 256-bit primary (SSE4.1 fallback) dispatch live in `octant-series`, which
owns the workspace's only SIMD `unsafe` module (`sincos/x86.rs`). The workspace
allowlist is three files with five `#[allow(unsafe_code)]` attributes:
`octant-data/src/mmap.rs` (1, read-only map),
`octant-data/src/container.rs` (3, `F64Array`/`I16Array`/`U32Array::as_slice`)
and `octant-series/src/sincos/x86.rs` (1). `KernelKind` remains the public
vocabulary and maps onto a shared `KernelSet`.
