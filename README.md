# Octant

Analytical ephemerides in Rust, built around a single self-describing data
container. v0.1 covers the VSOP87 A–E planetary solutions (heliocentric and
barycentric positions plus analytic velocities, AU and radians); v0.2 adds the
ELP2000-82B lunar theory (geocentric arcseconds/kilometres, J2000 ecliptic);
v0.3 adds VSOP2013/VSOP2010 and TOP2013/TOP2010 (fetch-only). The shared
`sin`/`cos` kernels live in `octant-series`. The optional `octant-jpl` crate
reads **numerical JPL DE** ephemerides (`de440s`, `de440`, `de441`, `de442`, …)
converted locally to schema-7 Chebyshev containers (`OCTCHEB1`); it is
zero-allocation, `no_std`-capable and `#![forbid(unsafe_code)]`.

The library does not ship numerical data inside Rust crates. Data is installed
separately (the `octant-data-v3.tar.zst` release archive, or the vendored tree
during development) and is memory-mapped read-only, checksum-verified and
path-restricted.

## Status

v0.1 implements the VSOP87 A–E solutions: the unified `.octant` container, a
read-only mmap loader with path allowlisting and checksums, and positions plus
analytic velocities for the nine VSOP87 bodies (including EMB and the Sun).
The data pipeline is reproducible and the integration suite covers the official
`vsop87.chk` oracle.

v0.2 adds `octant-elp2000`: the ELP2000-82B lunar theory from the official 36
files (37 872 terms) in the same schema-6 revision-3 container format, with
calibration against DE200/LE200 (the main-problem bias plane is a logical zero,
partials remain stored and applied), the notice's Table H oracle, the shared
AVX2+FMA kernels, a portable `no_std` + `libm` path and an optional rayon
batch.

v0.3 adds `octant-planetary`: the VSOP2013/VSOP2010 and TOP2013/TOP2010
analytical theories of Mercury..Pluto in the schema-6 revision-3 linear
container, with shared-argument evaluation (7.96x reuse on VSOP2013),
interleaved `S`/`C` pair planes or logical zero planes, `u16` shared-table
indices, shared AVX2+FMA `sin`/`cos` kernels, `no_std` + `libm` support and an
optional rayon batch. The data are **fetch-only** (IMCCE conditions of use); see
[`docs/planetary.md`](docs/planetary.md) for units, accuracy and provenance, and
[`docs/architecture.md`](docs/architecture.md) for the design and
[`docs/container.md`](docs/container.md) for the binary format.
Developer guide: [`docs/developers.md`](docs/developers.md).

## Workspace

| Crate | Role |
|---|---|
| `octant-core` | Time (`JulianDate<Tdb>`), coordinates, frames, core errors. `no_std`, no dependencies. |
| `octant-data` | `.octant` container, `DataStore`/`DataRoot`/`MmapStore`, SHA-256, path security, optional `parallel` validation/overlap for large containers. |
| `octant-series` | Shared `sin`/`cos` kernels: AVX2 256-bit (4×`f64`) primary path, SSE4.1/scalar fallback, runtime dispatch. `no_std` works without `libm` via the portable polynomial up to `|x| <= 1e8`; `libm` is optional for platform-quality `sin`/`cos` beyond that. Holds the workspace's only SIMD `unsafe` module (`sincos/x86.rs`). |
| `octant-vsop87` | VSOP87 semantics and evaluator, per-variant features. |
| `octant-elp2000` | ELP2000-82B lunar theory evaluator (geocentric J2000). |
| `octant-planetary` | VSOP2013/2010 and TOP2013/2010 planetary theories (heliocentric J2000). |
| `octant-jpl` | Numerical JPL DE ephemerides from schema-7 Chebyshev `.octant` containers: barycentric/heliocentric/geocentric states, ICRF/J2000 equatorial, AU/day and km/s, batch zero-allocation; feature `jpl` in the facade (optional). |
| `octant` | Facade that re-exports the stable API (`jpl` feature off by default). |
| `octant-tests` | Cross-crate integration tests. |
| `xtask` | Standalone data converter/checker (not published). |

## Build

Toolchain: Rust stable (verified with 1.100.1), edition 2024 (see
`rust-toolchain.toml`; MSRV 1.85). CI pins 1.100.1 explicitly.

```bash
cargo build --workspace --all-features
cargo test --workspace --all-features
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

## Data

In a checkout the generated containers are already present:

```bash
cargo xtask check            # VSOP87 schema-6 rev3 containers
cargo xtask elp82b check     # ELP2000-82B schema-6 rev3 container

# VSOP87 in this checkout
export OCTANT_DATA_DIR="$PWD/data/vsop87/octant"

# Moon: switch the root in this checkout (an explicit path must stay inside it).
# The flat release archive uses one OCTANT_DATA_DIR for both VSOP87 and the Moon.
export OCTANT_DATA_DIR="$PWD/data/elp82b/octant"
export OCTANT_ELP82B_FILE="$PWD/data/elp82b/octant/elp82b.octant"
```

The VSOP87 files are `data/vsop87/octant/vsop87a.octant` … `vsop87e.octant`
(format version 3, schema-6 revision-3 linear per-term banks with `ZERO_S`;
5 296 256 B total); the Moon is `data/elp82b/octant/elp82b.octant` (format
version 3, schema-6 revision 3: 3 multi-argument + 33 linear sections,
37 872 terms, 1 134 976 B).

The planetary data are **not vendored** (IMCCE conditions of use). Fetch and
convert them into a scratch directory:

```bash
scripts/fetch-planetary-data.sh /tmp/octant-planetary-data
cargo xtask planetary convert --raw /tmp/octant-planetary-data --out /tmp/octant-planetary-out
cargo xtask planetary check   --raw /tmp/octant-planetary-data --out /tmp/octant-planetary-out
export OCTANT_DATA_DIR=/tmp/octant-planetary-out
# Optional explicit path, confined to OCTANT_DATA_DIR:
export OCTANT_PLANETARY_FILE=/tmp/octant-planetary-out/vsop2013.octant
```

JPL DE numerical kernels are **fetch-only** (never committed or bundled). Fetch
from NAIF and convert to a schema-7 container:

```bash
./scripts/fetch-jpl-ephemeris.sh --dest /tmp/jpl-kernels --de440s
cargo xtask jpl convert --raw /tmp/jpl-kernels/de440s.bsp --out /tmp/jpl-out/jpl_de.octant
export OCTANT_DATA_DIR=/tmp/jpl-out
# optional explicit family inside OCTANT_DATA_DIR:
# export OCTANT_JPL_FILE=/tmp/jpl-out/jpl_de.octant
```

For DE441 pass both parts to one conversion:
`cargo xtask jpl convert --raw /tmp/jpl-kernels/de441_part-1.bsp /tmp/jpl-kernels/de441_part-2.bsp --out /tmp/jpl-out/de441.octant`.
The optional facade feature `jpl` re-exports `octant::jpl` (`Body`, `Ephemeris`,
`File`, `EvalError`):

```rust
use octant::JulianDate;
// Cargo features: ["jpl"]
let file = octant::jpl::File::open_from_env()?;
let ephem = file.ephemeris()?;
let moon_geo = ephem.state_geo(octant::jpl::Body::Moon, JulianDate::J2000)?;
println!("Moon x = {:.9} AU", moon_geo.position.x);
```

States are geometric **ICRF/J2000 equatorial** (not ecliptic like the
analytical theories), AU and AU/day (`*_km` variants km and km/s). Giant
planets and Pluto resolve to DE barycentre segments when no planet segment is
present; see [`docs/jpl.md`](docs/jpl.md) for supported kernels, format,
validity, body derivation and verification.

The Moon is read from `data/elp82b/octant/elp82b.octant`; point
`OCTANT_DATA_DIR` at its directory or keep the containers together (as in the
release archive). An explicit `OCTANT_ELP82B_FILE` must lie inside
`OCTANT_DATA_DIR`; without `OCTANT_DATA_DIR` the loader returns
`LoadError::DataDirRequiredForExplicitPath`, and paths escaping the root
(absolute/`..`/symlinks) are rejected with `PathNotAllowed` or
`SymlinkNotAllowed`.

To install the release archive:

```bash
mkdir -p "$HOME/.local/share/octant"
tar --zstd -xf octant-data-v3.tar.zst -C "$HOME/.local/share/octant"
(cd "$HOME/.local/share/octant" && sha256sum -c SHA256SUMS)
export OCTANT_DATA_DIR="$HOME/.local/share/octant"
```

The current archive is 2 973 500 bytes with SHA-256
`5f5218991eb01e257bbf9d77efca1d92d7a3c879c403db9aad895e15948a8f98`; the `v3`
suffix is the container `format_version`. Its 13 files total 6 684 654 payload
bytes.

The archive contains 13 files: six containers (`vsop87a.octant` …
`vsop87e.octant`, `elp82b.octant`; all `format_version = 3`, `term_schema = 6`,
`bank_version = 3`), the two theory manifests (`manifest-vsop87.toml`,
`manifest-elp82b.toml`), the merged `manifest.toml` index, `NOTICE`, both
`PROVENANCE` files and `SHA256SUMS`. It never contains
VSOP2013/VSOP2010/TOP2013/TOP2010 data.

`OCTANT_DATA_DIR` must contain `vsop87a.octant` … `vsop87e.octant`; add
`elp82b.octant` (and, if you converted them, the planetary containers) there
for the Moon. The manifests are provenance and inspection aids — the library
does not read them at run time. Explicit per-variant paths
(`OCTANT_VSOP87A_FILE` … `E`, `OCTANT_ELP82B_FILE`, `OCTANT_PLANETARY_FILE`)
are also accepted, but only inside the canonical `OCTANT_DATA_DIR` root:
`OCTANT_DATA_DIR` is required whenever one is set (otherwise
`LoadError::DataDirRequiredForExplicitPath`), and escapes/symlinks are rejected
with `PathNotAllowed`/`SymlinkNotAllowed`. There is no implicit search and no
network access.

Regenerate and verify the data (requires the vendored raw files):

```bash
cargo xtask convert          # writes schema-6 rev3 data/vsop87/octant/
cargo xtask elp82b convert   # writes data/elp82b/octant/
cargo xtask check            # VSOP87 hashes + byte-for-byte reproducibility
cargo xtask elp82b check     # ELP2000-82B hashes + reproducibility
./scripts/package-data.sh    # builds and verifies dist/octant-data-v3.tar.zst
./scripts/verify-data.sh     # independent archive audit
```

## Usage

```rust
use octant::{
    DataRoot, JulianDate, Tdb,
    vsop87::a::{Body, File},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Or use File::open_from_env() with OCTANT_DATA_DIR.
    let root = DataRoot::new("data/vsop87/octant")?;
    let file = File::open(&root)?;
    let dataset = file.dataset()?;

    let state = dataset.state(Body::Earth, JulianDate::<Tdb>::J2000)?;
    println!(
        "x = {:.9} AU, vx = {:.12} AU/day",
        state.position.x, state.velocity.x
    );
    Ok(())
}
```

Evaluation outside a body's validity window returns
`EvalError::OutOfRange`. Extrapolation is explicit and opt-in: all three theory
families expose `validity(...) -> Option<(f64, f64)>` (JD, TDB; planetary takes
the body) and `extrapolate() -> Extrapolating<'_>`, a borrowed view that skips
the range check:

```rust
let state = dataset.extrapolate().state(Body::Earth, time);
```

Batch evaluation fills caller-provided slices and allocates nothing:

```rust
// Many epochs of one body (four per pass on AVX2).
let times: Vec<JulianDate<Tdb>> = /* ... */;
let mut states = vec![dataset.state(Body::Earth, times[0])?; times.len()];
dataset.states_into(Body::Earth, &times, &mut states)?;

// Many bodies at one epoch; with `parallel` this uses the rayon pool.
let bodies = Body::ALL;
let mut states = vec![dataset.state(bodies[0], time)?; bodies.len()];
dataset.states_for_bodies_into(&bodies, time, &mut states)?;
```

The Moon uses the same loader and container format:

```rust
use octant::elp2000::File;

let file = File::open_from_env()?; // OCTANT_ELP82B_FILE or OCTANT_DATA_DIR
let moon = file.dataset()?;
let lunar = moon.state(JulianDate::<Tdb>::J2000)?;
println!(
    "longitude = {:.6} arcsec, distance = {:.6} km",
    lunar.longitude_arcsec, lunar.distance_km
);
```

By default `File::dataset()` verifies the payload SHA-256 once per handle in
all three loaders (`octant-vsop87`, `octant-elp2000`, `octant-planetary`). With
the `parallel` feature (default in the `octant` facade) and containers of at
least 2 MiB with at least 2 sections — the planetary containers — `octant-data`
validates sections on a rayon pool and overlaps the payload SHA-256 with
structural validation, keeping the same error order and priority (structural
errors before `ChecksumMismatch`). For a trusted, immutable data directory the
`File::*_with_verify(..., Verify::HeaderOnly)`
constructors are an explicit opt-in fast start-up path: they still run the full
structural parser, path confinement and mmap/`stat` checks, but **skip the
payload checksum** (`File::payload_verified()` stays `false`; call
`File::verify_payload()` later to hash and cache the result). The default stays
`Verify::Payload`.

VSOP2013/VSOP2010/TOP2013/TOP2010 use `octant-planetary` with
`OCTANT_PLANETARY_FILE` inside `OCTANT_DATA_DIR` (fetch-only, see above), or
the bundled-name path through `OCTANT_DATA_DIR`.

Mixed planetary and lunar systems use `octant::system` (feature `system`,
default): one call evaluates a target list across several theories into a
date-major matrix.

```rust
use octant::JulianDate;
use octant::planetary::{Body, Theory};
use octant::system::{Parallelism, System, Target};

// Datasets opened as in the examples above: VSOP2013, TOP2013 and ELP2000-82B.
let system = System::new()
    .with_planetary(&vsop2013)
    .with_planetary(&top2013)
    .with_moon(&moon);

let targets = [
    Target::planet(Theory::Vsop2013, Body::Mars),
    Target::planet(Theory::Top2013, Body::Neptune),
    Target::moon(),
];
let dates = [JulianDate::J2000];
let batch = system.states_batch_vec(&targets, &dates, Parallelism::Auto)?;
// batch.get(date, target), or the flat batch.as_slice()[date * targets.len() + target]
let mars_au = batch.get(0, 0).and_then(|state| state.to_cartesian_au());
```

`System::with_planetary` files a dataset under its own `Planetary::theory()`, so the
container cannot disagree with the target routing. `SystemBatch` owns the
date-major matrix and indexes it with `get(date, target)`; `SystemState::units()`
reports whether a slot is in au or in arcseconds/kilometres, and
`SystemState::to_cartesian_au()` normalises both (the Moon through the exact
`octant::AU_KM`).

`Parallelism::{Auto, Sequential, Dates, Targets, Both}` spreads the work over
rayon when the `parallel` feature is on and there are at least two dates, targets
or pairs; `Sequential` is the deterministic single-thread reference (and what
`Auto` picks for a `1 x 1` call), and `Dates` groups targets by theory so one
shared workspace serves each container. See [`docs/system.md`](docs/system.md) for
the layout, unit, error and atomicity rules.

## Performance

The evaluator picks a kernel once per dataset. **AVX2 256-bit (4×`f64`) is the
primary SIMD path** and `Strategy::Avx2` is selected first whenever the CPU has
AVX2+FMA. SSE4.1 (2 lanes) and the portable scalar kernel are fallbacks for CPUs
without AVX2, for `force-scalar` builds, and for arguments beyond the polynomial
reduction limit (which take the reference path: platform `sin`/`cos`, `libm`
when enabled, or the portable fallback without `std`/`libm`).

Schema-6 revision-2 baseline measurements on AMD Ryzen 5 3500U (Zen+), release
profile, `scaling_governor = performance`, ~2.3–3.4 GHz, loadavg 3–5 on 8
logical CPUs, 2026-12. The machine is noisy, so read the ratios:

| Case | Before | Current | Speed-up |
|---|---:|---:|---:|
| VSOP87A Earth, `state` | 20.88 µs | 15.09 µs | 1.38× |
| ELP2000 `state` | 168.0 µs | 143.2 µs | 1.17× |
| Planetary Mercury, `state_with` | 938.9 µs | 725.7 µs | 1.29× |
| Planetary Mercury, `state_batch[1]` | 1209.7 µs | 725.1 µs | 1.67× |
| System 1 date, `Sequential` | 3.476 ms | 2.072 ms | 1.68× |
| System 1 date, `Auto` | 2.011 ms | 1.955 ms | ~1.03× (within noise) |
| System 64 dates, `Auto` | 82.59 ms | 73.63 ms | 1.12× |
| System 1000 dates, `Auto` | 1.332 s | 1.127 s | 1.18× |

Schema-6 revision-3 (interleaved/zero planes, `u16` indices, sorted planetary
terms) vs revision 2, measured on the same machine in release mode pinned with
`taskset`, medians (R5): VSOP2013 single-date **−10.5 %**, batch of 4
**−12.9 %**, batch of 64 **−11.9 %**; TOP2013 stays within noise (±1–2 %).
Term sorting alone accounts for about 12–15 % on VSOP2013, and the interleaved
pair plane adds 1.7–3.3 % on batches; load time was unchanged within noise at
R5 (baseline before P6).

P6 (parallel validation of large containers and payload SHA overlap in
`octant-data`, `HEAD 6cbbc76`, same machine, release, `taskset`, six alternating
rounds, medians) speeds up the planetary load paths: VSOP2013 `File::dataset`
payload 85.46 → **52.01 ms** (1.64×), header-only 30.19 → **14.81 ms** (2.04×),
container validation only 21.88 → **7.72 ms** (2.84×). VSOP2010/TOP2013/TOP2010
also exceed the 2 MiB threshold; the small VSOP87 and ELP82B containers stay on
the allocation-free sequential path within noise. See
[`docs/benchmarks.md`](docs/benchmarks.md#load-time-validation-and-overlap-p6-2026-12).

Accuracy on the current build: the official `vsop87.chk` oracle passes all 420
A–E records, the planetary `.ctl` reference grid has a worst difference of
5.106×10⁻¹¹ against a tolerance of 5.198×10⁻¹¹ (long-range Chebyshev vectors
4.814×10⁻⁹ au against 10⁻⁸ au), and ELP2000-82B matches notice Table H within
5.241×10⁻⁶ km (tolerance 10⁻⁵ km).

The earlier v0.1 baseline below was measured on the same laptop with
`scaling_governor = conservative` (max 2.1 GHz, 1.1–1.5 GHz during runs), so
its absolute numbers are not directly comparable with the table above:

| Case | Before | After |
|---|---|---|
| Earth, `state` at J2000 | 195 µs | 32 µs (6.2×) |
| Saturn, `state` at J2000 | 419 µs | 65 µs (6.5×) |
| 9 bodies, batch, sequential | ~2.0 ms | 376 µs (5.3×) |
| 9 bodies, batch, `parallel` | — | 128 µs (15.6×) |

The portable kernel alone is 2.2× faster than the previous implementation
without any `unsafe`. See [`docs/benchmarks.md`](docs/benchmarks.md) for the
full tables, the kernel comparison, the performance gate and the accuracy
budget.

Features that affect performance: `simd` (default), `force-scalar` (never use
SIMD, for CI and debugging), `parallel` (`rayon` for `states_for_bodies_into`
and `octant-data`'s parallel validation/overlap SHA for containers ≥ 2 MiB with
≥ 2 sections; default in the `octant` facade, opt-in per crate).
The `sin`/`cos` kernels themselves live in `octant-series`, which is shared by
VSOP87, ELP2000 and the planetary theories.

The workspace keeps `unsafe` to three documented files (five
`#[allow(unsafe_code)]` attributes): `octant-data/src/mmap.rs` (the read-only
memory map, one allow), `octant-data/src/container.rs` (the checked zero-copy
`F64Array`/`I16Array`/`U16Array::as_slice` helpers, three allows) and
`octant-series/src/sincos/x86.rs` (the AVX2 primary kernel and its SSE4.1
fallback, one allow). `octant-data` and `octant-series` use
`#![deny(unsafe_code)]` with only those exceptions; every other crate is
`#![forbid(unsafe_code)]`.

For `no_std` targets pass the container bytes directly:

```toml
octant = { version = "0.1", default-features = false, features = ["vsop87a"] }
```

```rust
let dataset = octant::vsop87::a::Dataset::from_bytes(&FLASH_DATA)?;
```

`octant-series` and `octant-vsop87` no longer require `libm` in `no_std`:
without `std` or `libm` the reference kernel falls back to the portable
polynomial, accurate up to `LIMIT = 1e8` rad (the shipped VSOP87 argument
bound is ~2.8e6). Add `libm` for platform-quality `sin`/`cos` beyond that limit.
`octant-elp2000` and `octant-planetary` still require `libm` in `no_std`:
their `math.rs` shims need `sqrt`/`atan2`, and the planetary crate also
`hypot`/`powf`; both emit `compile_error!` without `std`/`libm`.

See [`docs/data.md`](docs/data.md) for the data pipeline, validation rules,
checksums and runtime security model, and [`docs/benchmarks.md`](docs/benchmarks.md)
for performance work.

## Data attribution and licensing

The source code is `MIT OR Apache-2.0`. The VSOP87 and ELP2000-82B data are
treated as public domain, attributed to Bretagnon & Francou (1988) and
Chapront-Touzé & Chapront (1983, 1988) respectively, and distributed by IMCCE;
they are **not** relicensed under the code licenses. VSOP2013/VSOP2010 and
TOP2013/TOP2010 are fetch-only and are not redistributed by this project.

Read [`NOTICE`](NOTICE), [`docs/licenses.md`](docs/licenses.md) and both
[`data/vsop87/PROVENANCE.md`](data/vsop87/PROVENANCE.md) and
[`data/elp82b/PROVENANCE.md`](data/elp82b/PROVENANCE.md) before redistributing
the data.
