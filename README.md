# Octant

Analytical ephemerides in Rust, built around a single self-describing data
container. v0.1 covers the VSOP87 A–E planetary solutions (heliocentric and
barycentric positions plus analytic velocities, AU and radians); v0.2 adds the
ELP2000-82B lunar theory (geocentric arcseconds/kilometres, J2000 ecliptic).

The library does not ship numerical data inside Rust crates. Data is installed
separately (release archive, or the vendored tree during development) and is
memory-mapped read-only, checksum-verified and path-restricted.

## Status

v0.1 implements the VSOP87 A–E solutions: the unified `.octant` container, a
read-only mmap loader with path allowlisting and checksums, and positions plus
analytic velocities for the nine VSOP87 bodies (including EMB and the Sun).
The data pipeline is reproducible and the integration suite covers the official
`vsop87.chk` oracle.

v0.2 adds `octant-elp2000`: the ELP2000-82B lunar theory from the official 36
files (37 872 terms) in the same container format, with calibration against
DE200/LE200, the notice's Table H oracle, an AVX2+FMA kernel, a portable
`no_std` path and an optional rayon batch.

v0.3 adds `octant-planetary`: the VSOP2013/VSOP2010 and TOP2013/TOP2010
analytical theories of Mercury..Pluto in the schema-5 linear-phase container,
with shared-argument evaluation (7.96x reuse on VSOP2013), an AVX2+FMA
`sin`/`cos` kernel, `no_std` + `libm` support and an optional rayon batch. The
data are **fetch-only** (IMCCE conditions of use); see
[`docs/planetary.md`](docs/planetary.md) for units, accuracy and provenance, and
[`docs/architecture.md`](docs/architecture.md) for the design and
[`docs/container.md`](docs/container.md) for the binary format.

## Workspace

| Crate | Role |
|---|---|
| `octant-core` | Time (`JulianDate<Tdb>`), coordinates, frames, core errors. `no_std`, no dependencies. |
| `octant-data` | `.octant` container, `DataStore`/`DataRoot`/`MmapStore`, SHA-256, path security. |
| `octant-series` | Shared `sin`/`cos` kernels, coefficients and SSE4.1/AVX2 dispatch. The workspace's only SIMD `unsafe` site. |
| `octant-vsop87` | VSOP87 semantics and evaluator, per-variant features. |
| `octant-elp2000` | ELP2000-82B lunar theory evaluator (geocentric J2000). |
| `octant-planetary` | VSOP2013/2010 and TOP2013/2010 planetary theories (heliocentric J2000). |
| `octant` | Facade that re-exports the stable API. |
| `octant-tests` | Cross-crate integration tests. |
| `xtask` | Standalone data converter/checker/packager (not published). |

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
cargo xtask check            # VSOP87 containers
cargo xtask elp82b check     # ELP2000-82B container
export OCTANT_DATA_DIR="$PWD/data/vsop87/octant"
```

The planetary data are not vendored (IMCCE conditions of use). Fetch and
convert them into a scratch directory:

```bash
scripts/fetch-planetary-data.sh /tmp/octant-planetary-data
cargo xtask planetary convert --raw /tmp/octant-planetary-data --out /tmp/octant-planetary-out
cargo xtask planetary check   --raw /tmp/octant-planetary-data --out /tmp/octant-planetary-out
export OCTANT_DATA_DIR=/tmp/octant-planetary-out
```

The Moon is read from `data/elp82b/octant/elp82b.octant`; point
`OCTANT_ELP82B_FILE` at an explicit file or keep it next to the VSOP87
containers under `OCTANT_DATA_DIR`.

To install a release archive:

```bash
mkdir -p "$HOME/.local/share/octant"
tar --zstd -xf octant-data-v1.tar.zst -C "$HOME/.local/share/octant"
(cd "$HOME/.local/share/octant" && sha256sum -c SHA256SUMS)
export OCTANT_DATA_DIR="$HOME/.local/share/octant"
```

`OCTANT_DATA_DIR` must contain `vsop87a.octant` … `vsop87e.octant` and
`manifest.toml`. Explicit per-variant paths (`OCTANT_VSOP87A_FILE` … `E`) are
also accepted and must stay inside a data root. There is no implicit search and
no network access.

Regenerate and verify the data (requires the vendored raw files):

```bash
cargo xtask convert     # writes data/vsop87/octant/
cargo xtask check       # hashes + byte-for-byte reproducibility
./scripts/package-data.sh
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
`EvalError::OutOfRange`. Extrapolation is explicit and opt-in:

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

## Performance

The evaluator picks a kernel once per dataset: AVX2+FMA (4 terms at a time),
SSE4.1+FMA (2 terms), or a portable scalar kernel with the crate's own
`sin`/`cos`. Measured on a Ryzen 5 3500U (Zen+, `conservative` governor):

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
SIMD, for CI and debugging), `parallel` (`rayon` for `states_for_bodies_into`).
The `sin`/`cos` kernels themselves live in `octant-series`, which is shared by
VSOP87, ELP2000 and the planetary theories.

The workspace has exactly two `unsafe` sites: `octant-data/src/mmap.rs` (the
read-only memory map) and `octant-series/src/sincos/x86.rs` (the AVX2/SSE4.1
intrinsics). Every other crate is `forbid(unsafe_code)`.

For `no_std` targets pass the container bytes directly:

```toml
octant = { version = "0.1", default-features = false, features = ["libm", "vsop87a"] }
```

```rust
let dataset = octant::vsop87::a::Dataset::from_bytes(&FLASH_DATA)?;
```

See [`docs/data.md`](docs/data.md) for the data pipeline, validation rules,
checksums and runtime security model, and [`docs/benchmarks.md`](docs/benchmarks.md)
for performance work.

## Data attribution and licensing

The source code is `MIT OR Apache-2.0`. The VSOP87 data is treated as public
domain, attributed to Bretagnon & Francou (1988) and distributed by IMCCE; it is
**not** relicensed under the code licenses. Read [`NOTICE`](NOTICE) and
[`data/vsop87/PROVENANCE.md`](data/vsop87/PROVENANCE.md) before redistributing
the data.
