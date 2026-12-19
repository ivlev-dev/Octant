# Octant

Analytical and numerical ephemerides in Rust, built around a single
self-describing `.octant` container format v5 (universal schema, 128-byte
header and sections, chunked SHA-256 integrity). The workspace contains:

- **VSOP87 A–E** (`octant-vsop87`, v0.1): heliocentric and barycentric
  positions plus analytic velocities, AU and radians;
- **ELP2000-82B** (`octant-elp2000`, v0.2): geocentric lunar theory in
  arcseconds/kilometres, J2000 ecliptic;
- **VSOP2013/VSOP2010 and TOP2013/TOP2010** (`octant-planetary`, v0.3):
  fetch-only IMCCE planetary theories;
- **shared `sin`/`cos` kernels** (`octant-series`, v0.4);
- **numerical SPK/JPL DE ephemerides**: generic `octant-spk` (seven numerical
  encodings, arbitrary target/center graph, SIMD Chebyshev kernels) and the DE
  facade `octant-jpl` (DE440s/DE440/DE441/…, satellites/asteroids/comets/
  spacecraft kernels converted from NAIF SPK). Both are `#![forbid(unsafe_code)]`,
  `no_std`-capable (with `std`/`mmap`/`copy-fallback`/`libm`/`parallel`
  features) and zero-allocation on the evaluation path.

The library does not ship data inside Rust crates. Data is installed
separately (the `octant-data-v5.tar.zst` release archive, or the vendored tree
during development) and is memory-mapped read-only, checksum-verified and
path-restricted.

## Status

- Universal v5 container (`format_version = 5`, `term_schema = 8`): 128-byte
  header, 128-byte section records sorted by
  `(body_id, target, center, frame_scheme, frame_id, coordinate, series_id, alpha)`,
  optional metadata JSON and optional `OCTIDX1` graph index. Header flag bit 2
  `CHUNKED_SHA256` is required; bytes `120..128` hold `chunk_table_offset`;
  content `bytes[128..chunk_table_offset)` is hashed in 4 MiB chunks, their
  32-byte SHA-256 digests form the chunk table at the end of content (then zero
  pad to 64 bytes), and `payload_sha256` is the domain-separated root
  (`b"OCTANT-V5-CHUNKED-SHA256"` ‖ `u64 LE CHUNK_SIZE` ‖ `u64 LE hashed_len` ‖
  `u64 LE chunk_count` ‖ digests). `Verify::Payload` checks every chunk and the
  root; with `std` + `parallel` multi-chunk hashing runs on rayon with
  deterministic chunk-order/structural-error priority, single-chunk/no_std
  stays allocation-free. `sha2 = "=0.10.9"` provides runtime SHA-NI (~1 409
  MB/s). Analytical `OCTBANK4` (`bank_version = 4`) preserves the schema-6
  revision-3 bank layout/flags/planes; numerical `OCTNUM4` (`bank_version = 4`)
  stores SPK-style Chebyshev, tabular, MDA, Kepler and elements banks. Bank
  layouts and v4 content are unchanged. Old v1..v4 containers and
  `OCTBANK3`/`OCTCHEB1` banks are rejected with typed errors
  (`UnsupportedVersion { found, supported: 5 }`); there is no dual-reader.
  `cargo xtask spk rewrap-v5 --in <v4> --out <v5>` rewraps v4 losslessly.
- VSOP87/ELP2000-82B data are v5: VSOP87 **5 308 032 B** (A 1 083 776,
  B 897 600, C 1 202 752, D 815 680, E 1 308 224; +320 B vs v4, +64 B/file) and
  ELP82B **1 135 616 B** (+64 B); content bytes are byte-identical to v4
  (which kept the same bank payload). Planetary fetch-only containers use the
  same v5 layout (measured v4 sizes: VSOP2013 52 411 520 B, VSOP2010
  50 777 280 B, TOP2013 6 752 320 B, TOP2010 5 461 440 B; reconvert for v5).
  JPL DE containers are converted locally from NAIF SPK; none are committed or
  bundled. Fixed numerical records (`OCTNUM4` encodings 1/3/5) use compact
  exact-payload strides (8-byte aligned, no per-record padding; legacy
  64-byte-padded zero-tail strides remain accepted), shrinking converted
  content from 6 278 667 328 B to 5 912 367 104 B (−366 300 224 B, −5.834%;
  `de441` content 3 130 220 992 B, v5 with 747 chunks **3 130 244 928 B**
  (+23 936 B); `de440` 113 315 648 B, `de440s` 30 917 760 B content) with
  bit-identical coefficients and states; v5 adds 32 B per 4 MiB chunk plus
  padding. Analytical `File::dataset()` parses the container once in `Payload`
  mode (`from_container`), caching the `Ok`/`Err` outcome in `OnceLock`;
  `File::ephemeris()` does the same for numerical containers.
- Y3 prevalidated indices: `octant-series` exposes `ValidatedTermIndices`
  (created only by `KernelSet::validate_term_indices`, cap 65 536) and four
  safe `sum_terms_1date_*_prevalidated` kernels; `octant-planetary` validates
  each section index plane once at load and skips the per-call scan. Paired
  single-date planetary median +1.98% (15/16 positive; Mercury `state_with`
  +3.43%), System 1-date Seq +3.56% / Auto +3.87%, instructions −1.27–1.45%,
  outputs bit-identical; no new `unsafe`.
- Performance (current v5 load/conversion, paired ratios on a noisy host,
  release): DE441 `Container::parse Payload` 2254.6 → 832.1 ms (**2.71×**);
  isolated single-thread 2520 ms → 8-thread 557 ms (**4.53×**, 4 threads
  754 ms); DE441 `Ephemeris::from_bytes` 2200.4 → 788.6 ms, `File::open_path+
  ephemeris` 2305.3 → 852.0 ms, deferred `verify_payload` 2195.5 → 880.1 ms;
  `HeaderOnly` 245.7 → 254.4 ms (~1.04× noise). DE440 `Payload` 81.6 → 28.4 ms
  (2.88×), DE440s `Payload` 24.5 → 11.9 ms (2.05×), `open+ephemeris` 24.5 →
  10.2 ms (2.39×); VSOP2013 dataset 42.47 → 26.19 ms (1.62×, 13 chunks),
  TOP2010 4.70 → 3.66 ms (1.28×); VSOP87A/ELP ~1.0× (single chunk, +32–64 B).
  `cargo xtask spk convert` with SHA-NI + chunked hashing: DE440s 0.691 →
  0.129 s (**5.35×**), DE440 1.832 → 0.290 s (6.32×), DE441 44.414 → 6.318 s
  (**7.03×**), RSS ~3.26 GB (mapped input); `rewrap-v5` DE441 9.04 s.
  Historical baseline below (v4-era measurements on the same noisy host).
- Performance: vs the pre-optimization baseline `a8f1cbf` (noisy host,
  loadavg 12–20; ratios, not clean absolutes), `de440s` single state improved
  8.5×/9.5× (min/median, 1621/2127 → 191/223 ns), or 4.8×/4.7× with
  `Workspace` (777/899 → 162/192 ns); batches 2.7–3.3×; `states_many` 4×1
  7.3–9.5×; Tabular `codes_300ast` 8.2–8.5× with Workspace; AVX2 vs scalar
  ~4.1× single and 2.0–3.1× batch. Loading/conversion: DE440s
  `File::open+ephemeris` 1.29×, DE440 1.47×, chunked validation 2.2–2.4× on
  c2013a1/sat480, `spk convert` 1.5–2× (DE440s/DE440) and 1.39× (DE441).
  Incremental X1–X3 changes (same noisy host, ratios): compact records cut the
  JPL set by 5.834% with bit-identical outputs and no slowdown in conversion
  (`de441` paired 137.72 → 122.45 s; `File::open+ephemeris` min 4114 → 3013 ms);
  single-parse analytical loading cut VSOP2013 `Payload` 0.669× (134.598 →
  88.993 ms), TOP2013 0.700×, VSOP2010 0.725×, VSOP87A 0.746×, ELP82B 0.907×;
  planetary single-date SIMD term sums (`KernelSet::sum_terms_1date_*`,
  bit-identical to scalar) cut Jupiter state instructions 10.476B → 5.469B
  (−47.8%) and median single-date Mercury 1254 → 795 µs (1.58×), Jupiter
  1450 → 1004 µs (1.44×), Mars 1.31×, EMB 1.24× (min 1.04–1.22×; batches and
  other theories in noise). Historical vs the former schema-7 Chebyshev layout:
  single 3.7×, batch 4/64/1024 8.8–10.7×. Analytical theory regression vs the
  master baseline is within noise (see [`docs/benchmarks.md`](docs/benchmarks.md)).
- Accuracy unchanged: `vsop87.chk` oracle 420/420; planetary `.ctl` reference
  worst 5.106e-11 (tolerance 5.198e-11), long-range 4.814e-9 au (tolerance
  1e-8 au); ELP2000-82B Table H worst 5.241e-6 km.

## Workspace

| Crate | Role |
|---|---|
| `octant-core` | Time (`JulianDate<Tdb>`), coordinates, frames, core errors. `no_std`, no dependencies. |
| `octant-data` | `.octant` v5 container, `DataStore`/`DataRoot`/`MmapStore`, chunked SHA-256 (chunk table + root, SHA-NI via `sha2`), path security, optional `parallel` validation/chunk hashing for large containers. |
| `octant-series` | Shared `sin`/`cos` and Chebyshev kernels: AVX2 256-bit primary, SSE4.1/scalar fallback, runtime dispatch; `chebyshev_eval_4dates`/`chebyshev_eval_4queries`; single-date `KernelSet::sum_terms_1date_*` term sums; `ValidatedTermIndices` and `*_prevalidated` variants. |
| `octant-vsop87` | VSOP87 A–E semantics and evaluator, per-variant features. |
| `octant-elp2000` | ELP2000-82B lunar theory evaluator (geocentric J2000). |
| `octant-planetary` | VSOP2013/2010 and TOP2013/2010 planetary theories (heliocentric J2000). |
| `octant-spk` | Generic numerical v5 `OCTNUM4` reader/evaluator: 7 encodings, precomputed/cached graph paths, batches and `Workspace` caches (path, tabular/MDA brackets, Hermite plan, MDA records), const-generic SIMD, `no_std`/`libm`; `forbid(unsafe_code)`. |
| `octant-jpl` | JPL DE facade over `octant-spk`: `Body`, AU/AU-day and km/km-s states, coverage/segments, `File`; feature `jpl` in the facade (optional). |
| `octant` | Facade that re-exports the stable API (`spk` and `jpl` features off by default). |
| `octant-tests` | Cross-crate integration tests and benchmarks. |
| `xtask` | Standalone data converter/checker (`convert`, `elp82b`, `planetary`, `spk` with `convert`/`rewrap-v5`, `jpl` alias for `spk`), pinned `sha2`/SHA-NI, not published. |

## Build

Toolchain: Rust stable (verified with 1.100.1), edition 2024 (MSRV 1.85; see
`rust-toolchain.toml`).

```bash
cargo build --workspace --all-features
cargo test --workspace --all-features
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
```

## Data

In a checkout the generated analytical containers are already present:

```bash
cargo xtask check            # VSOP87 v5 containers
cargo xtask elp82b check     # ELP2000-82B v5 container

# VSOP87 in this checkout
export OCTANT_DATA_DIR="$PWD/data/vsop87/octant"

# Moon: switch the root in this checkout (an explicit path must stay inside it).
export OCTANT_DATA_DIR="$PWD/data/elp82b/octant"
export OCTANT_ELP82B_FILE="$PWD/data/elp82b/octant/elp82b.octant"
```

The VSOP87 files are `data/vsop87/octant/vsop87a.octant` … `vsop87e.octant`
(v5, `OCTBANK4` linear per-term banks with `ZERO_S`; 5 308 032 B total); the
Moon is `data/elp82b/octant/elp82b.octant` (v5, `OCTBANK4`: 3 multi-argument +
33 linear sections, 37 872 terms, 1 135 616 B).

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

JPL DE / SPK kernels are **fetch-only** (never committed, archived or bundled).
Fetch from NAIF and convert to a v5 numerical container:

```bash
./scripts/fetch-jpl-ephemeris.sh --dest /tmp/jpl-kernels --de440s
cargo xtask spk convert --raw /tmp/jpl-kernels/de440s.bsp --out /tmp/jpl-out/de440s.octant
# or: cargo xtask jpl convert ... (alias)
export OCTANT_DATA_DIR=/tmp/jpl-out
export OCTANT_SPK_FILE=/tmp/jpl-out/de440s.octant   # or OCTANT_JPL_FILE
```

For DE441 pass both parts to one conversion (later input wins on overlaps):
`cargo xtask spk convert --raw /tmp/jpl-kernels/de441_part-1.bsp /tmp/jpl-kernels/de441_part-2.bsp --out /tmp/jpl-out/de441.octant`.
`scripts/convert-jpl-ephemeris.sh` wraps full download + conversion (defaults
`~/.cache/jpl-kernels` and `~/.cache/jpl-converted`; DE440s/DE440/DE441 etc.).
The optional facade feature `jpl` re-exports `octant::jpl` (`Body`, `Ephemeris`,
`File`, `EvalError`); `spk` re-exports generic `octant::spk`:

```rust
use octant::JulianDate;
// Cargo features: ["jpl"]
let file = octant::jpl::File::open_from_env()?;
let ephem = file.ephemeris()?;
let moon_geo = ephem.state_geo(octant::jpl::Body::Moon, JulianDate::J2000)?;
println!("Moon x = {:.9} AU", moon_geo.position.x);
```

States are geometric **ICRF/J2000 equatorial** in TDB (not ecliptic like the
analytical theories), AU and AU/day (`*_km` variants km and km/s). Giant
planets and Pluto resolve to DE barycentre segments when no planet segment is
present; planets use `199/299/399/499/…` when present with fallback to the
barycentre. See [`docs/jpl.md`](docs/jpl.md) for supported kernels, frame
rotation rules, body derivation and verification.

To install the release archive:

```bash
mkdir -p "$HOME/.local/share/octant"
tar --zstd -xf octant-data-v5.tar.zst -C "$HOME/.local/share/octant"
(cd "$HOME/.local/share/octant" && sha256sum -c SHA256SUMS)
export OCTANT_DATA_DIR="$HOME/.local/share/octant"
```

The current archive is **2 974 922 bytes** with SHA-256
`e3909c30120cb1320d13e9b72101fcd40feeee5e435fb4607f0573578463e1ee`; the `v5`
suffix is the container `format_version`. Its 13 files contain six containers
(`vsop87a.octant` … `vsop87e.octant`, sizes 1 083 776 / 897 600 / 1 202 752 /
815 680 / 1 308 224 B, and `elp82b.octant` 1 135 616 B; all v5/OCTBANK4), two
theory manifests (`format_version = 5`, `container = "v5"`), the merged
`manifest.toml` index, `NOTICE`, both `PROVENANCE` files and `SHA256SUMS`. It
never contains VSOP2013/VSOP2010/TOP2013/TOP2010 or JPL DE data; the v4 archive
is superseded and removed.

`OCTANT_DATA_DIR` must contain `vsop87a.octant` … `vsop87e.octant`; add
`elp82b.octant` (and, if converted, the planetary/numerical containers) there.
Explicit per-variant paths (`OCTANT_VSOP87A_FILE` … `E`, `OCTANT_ELP82B_FILE`,
`OCTANT_PLANETARY_FILE`, `OCTANT_SPK_FILE`, `OCTANT_JPL_FILE`) are accepted only
inside the canonical `OCTANT_DATA_DIR` root; `OCTANT_DATA_DIR` is required
whenever one is set (otherwise `LoadError::DataDirRequiredForExplicitPath`),
and escapes/symlinks are rejected with `PathNotAllowed`/`SymlinkNotAllowed`.
Analytical loaders cap files at 128 MiB; numerical loaders default to 16 GiB
(`DataRoot::new_numeric`); `OCTANT_MAX_FILE_SIZE` overrides the cap.

Regenerate and verify the data (requires the vendored raw files):

```bash
cargo xtask convert          # writes v5 data/vsop87/octant/
cargo xtask elp82b convert   # writes v5 data/elp82b/octant/
cargo xtask check            # VSOP87 hashes + byte-for-byte reproducibility
cargo xtask elp82b check     # ELP2000-82B hashes + reproducibility
./scripts/package-data.sh    # builds and verifies dist/octant-data-v5.tar.zst
./scripts/verify-data.sh     # independent archive audit (chunk table/root, sizes, manifests)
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

Evaluation outside a body's validity window returns `EvalError::OutOfRange`.
Extrapolation is explicit and opt-in: all three analytical theory families
expose `validity(...) -> Option<(f64, f64)>` (JD, TDB; planetary takes the body)
and `extrapolate() -> Extrapolating<'_>`, a borrowed view that skips the range
check. Numerical SPK/DE ephemerides do **not** extrapolate.

Batch evaluation fills caller-provided slices and allocates nothing:

```rust
let times: Vec<JulianDate<Tdb>> = /* ... */;
let mut states = vec![dataset.state(Body::Earth, times[0])?; times.len()];
dataset.states_into(Body::Earth, &times, &mut states)?;
```

The Moon uses the same loader and container format:

```rust
use octant::elp2000::File;

let file = File::open_from_env()?; // OCTANT_ELP82B_FILE or OCTANT_DATA_DIR/elp82b.octant
let moon = file.dataset()?;
let lunar = moon.state(JulianDate::<Tdb>::J2000)?;
println!("longitude = {:.6} arcsec, distance = {:.6} km", lunar.longitude_arcsec, lunar.distance_km);
```

The planetary theories use `octant-planetary` with `OCTANT_PLANETARY_FILE`
inside `OCTANT_DATA_DIR` (fetch-only) or through `OCTANT_DATA_DIR`:

```rust
use octant::planetary::{Body, File, Theory};

let file = File::open_from_env(Theory::Vsop2013)?;
let dataset = file.dataset()?;
let state = dataset.state(Body::Mars, JulianDate::<Tdb>::J2000)?;
```

Mixed planetary and lunar systems use `octant::system` (feature `system`,
default): one call evaluates a target list across several theories into a
date-major matrix. `System::with_planetary` files a dataset under its own
`Planetary::theory()`; `SystemBatch` indexes with `get(date, target)`;
`SystemState::to_cartesian_au()` normalises planet and Moon slots to au/au-day.
`Parallelism::{Auto, Sequential, Dates, Targets, Both}` controls rayon use.
See [`docs/system.md`](docs/system.md) for the layout, unit, error and
atomicity rules.

## Performance

The analytical evaluator picks a kernel once per dataset. **AVX2 256-bit
(4×`f64`) is the primary SIMD path** and `Strategy::Avx2` is selected first
whenever the CPU has AVX2+FMA. SSE4.1 (2 lanes) and the portable scalar kernel
are fallbacks for CPUs without AVX2, for `force-scalar` builds, and for
arguments beyond the polynomial reduction limit (which take the reference path).
The numerical reader uses O(1) uniform-grid indexing via a zero-copy
`ChebFast` view, precomputed graph paths (all-pairs ≤ 64 nodes, direct-edge
fallback), `Workspace` caches (FastPathCache, tabular/MDA brackets, Hermite
plan/Newton coefficients, parsed MDA records), compact exact-payload fixed
records (8-byte aligned; legacy padded records still accepted) and
const-generic AVX2+FMA Clenshaw `K = 1..16` three-component kernels in
`octant-series` (`chebyshev_eval_3comp_*`, 4-date/4-query, dispatch once via
`ChebKernel`), with the same `force-scalar`/SSE4.1/scalar fallbacks. Planetary
single-date `Strategy::Shared` sums use the safe `KernelSet::sum_terms_1date_*`
kernels (AVX2/SSE4.1/portable, bit-identical to scalar). Pass a reusable
`Workspace` to the `*_with` methods in hot loops; it is `Copy`, allocation-free
and grew ~3–4 KB with the new caches. A cold one-shot Tabular call without
`Workspace` is ~1.45× faster, with `Workspace` ~8× (window cache).

Y3 prevalidated indices (current planetary single-date): `ValidatedTermIndices`
skips the per-call index scan after one load-time validation; paired medians
15/16 positive, median **+1.98%** (geomean +2.18%; Mercury `state_with`
1219.1 → 1178.7 µs +3.43%, Jupiter 1393.3 → 1380.4 µs +0.93%, EMB 1249.6 →
1184.9 µs +5.46%; System 1-date `Sequential` 5.170 → 4.992 ms +3.56%,
`Auto` 5.141 → 4.950 ms +3.87%), instructions −1.27–1.45%, batch 4/64/512 and
other theories in noise, all output hashes bit-identical.

Historical v4 analytical regression vs the master baseline `6b6d58b` (dual-harness, quiet
run, min of 9 bursts; same-machine ratios) stays within noise for existing
theories and `System`/load time (0.90–1.06); parse-header on VSOP grows +2–5 %
because of the 128-byte sections. Committed file sizes grew +0.03–0.22 %.

JPL compute/SIMD (historical O1 baseline before X1–X3: `a8f1cbf`, release, taskset, 9
alternating rounds on a noisy host with loadavg 12–20 — ratios/order, not clean
absolutes):
`de440s` single state 1621/2127 → 191/223 ns (8.5×/9.5×), with Workspace
777/899 → 162/192 ns (4.8×/4.7×); `de440` single 8.5×/4.9×; Moon with
Workspace ~4.3–5.4×, Mars ~2.6–4.5×; `de440s` batches 2.7–3.3×; `states_many`
4×1 7.3–9.5×, 4×4 3.4–3.6×/6.4–6.5×; `mar099s` 2.5–4.1×, `jup349` 2.5–4.6×;
Tabular `codes_300ast` 8.2–8.5× (Workspace) / 6.5–6.9× (batch 64); `sat393`
Elements 2.1×/1.35×; `ison` MDA 2.2×/1.8×; `siding` MDA ~1.8×; `c2013a1`
3.1–3.7× single / ~1.9× batch 1024; AVX2 vs candidate scalar ~4.1× single,
2.0–3.1× batch. Accuracy baseline vs candidate over 2675 states across all
real containers: worst absolute difference 9.54e-7 km (`de440s`/`de440`),
relative ≤ 1.75e-13 (Tabular), `sat393`/`ison` exact, `juno` 1.78e-15;
analytical instruction counters unchanged.

Load/conversion (historical v4-era O2, baseline before X1–X3, same loaded-host caveat; current v5 numbers are in Status above and `docs/benchmarks.md` Y2): chunked
parallel numeric
validation (≥ 1 MiB banks, > 1 worker, only inside the already-parallel
container path) cut `c2013a1` 30.4 → 13.6 ms and `sat480` 36.1 → 15.2 ms;
single-parse `File::ephemeris` cut DE440s 43.5 → 35.1 ms (1.29×) and DE440
232 → 175 ms (1.47×); DE441 `parse Payload` 4245 → 3804 ms (~1.11×); the
converter pipeline cut DE440s 0.50 → 0.33 s, DE440 1.66 → 0.82 s, DE441
71.1 → 51.3 s (1.39×) with unchanged RSS (~3.25 GB) and byte-identical output.
Incremental X1–X3 (same noisy-host caveat; ratios and deterministic counts):
compact records cut the converted JPL set 6 278 667 328 → 5 912 367 104 B
(−5.834%) with bit-identical outputs and no conversion slowdown (`de441`
paired 137.72 → 122.45 s; `File::open+ephemeris` min 4114 → 3013 ms); single-parse
analytical loading cut VSOP2013 `Payload` 0.669× (min 134.598 → 88.993 ms),
TOP2013 0.700×, VSOP2010 0.725×, VSOP87A 0.746×, ELP82B 0.907×; planetary
single-date SIMD term sums cut Jupiter state instructions 10.476B → 5.469B
(−47.8%) and median single-date Mercury 1254 → 795 µs (1.58×), Jupiter
1450 → 1004 µs (1.44×), Mars 1183 → 906 µs (1.31×), EMB 1159 → 934 µs (1.24×),
min 1.04–1.22×, with bit-identical hashes across all bodies. Historical vs the
former Chebyshev container layout: single state 3.7×, batch 4/64/1024
8.8–10.7×, AVX2 vs scalar ~1.6–1.7× on batches. Full tables, conditions and
the historical measurements are in [`docs/benchmarks.md`](docs/benchmarks.md).

Accuracy on the current build: the official `vsop87.chk` oracle passes all 420
A–E records, the planetary `.ctl` reference grid has a worst difference of
5.106×10⁻¹¹ against a tolerance of 5.198×10⁻¹¹ (long-range Chebyshev vectors
4.814×10⁻⁹ au against 10⁻⁸ au), ELP2000-82B matches notice Table H within
5.241×10⁻⁶ km (tolerance 10⁻⁵ km), and `de440s`/`de440` match Horizons to
0.0056 m (Earth J2000), 0.158 m (Mars 2025) and 2.003 m (Moon 2025; DE440s vs
DE441 fit difference). The O1 baseline-vs-candidate comparison across 2675
states on all real containers gives worst absolute difference 9.54e-7 km
(`de440s`/`de440`) and relative ≤ 1.75e-13 (Tabular); tests and Horizons checks
pass.

## `unsafe` and security

The workspace keeps `unsafe` to three crate files (five
`#[allow(unsafe_code)]` attributes): `octant-data/src/mmap.rs` (read-only
memory map, one allow), `octant-data/src/container.rs` (checked zero-copy
`F64Array`/`I16Array`/`U16Array::as_slice` helpers, three allows) and
`octant-series/src/sincos/x86.rs` (AVX2 primary kernel and SSE4.1 fallback, one
allow). `octant-data` and `octant-series` use `#![deny(unsafe_code)]` with only
those exceptions; every other crate, including `octant-spk` and `octant-jpl`,
is `#![forbid(unsafe_code)]`. `xtask` has one separately audited allow in
`xtask/src/spk/mmap.rs` for mapping SPK inputs; CI's `unsafe-audit` enforces
both allowlists. The parser never panics on arbitrary bytes and validates
bounds, alignment, finiteness, enums, zero padding and checksums; see
[`THREAT_MODEL.md`](THREAT_MODEL.md) and [`SECURITY.md`](SECURITY.md).

## Data attribution and licensing

The source code is `MIT OR Apache-2.0`. The VSOP87 and ELP2000-82B data are
treated as public domain, attributed to Bretagnon & Francou (1988) and
Chapront-Touzé & Chapront (1983, 1988) respectively, distributed by IMCCE; they
are **not** relicensed under the code licenses. VSOP2013/VSOP2010/TOP2013/TOP2010
are fetch-only and not redistributed. JPL/NAIF SPK kernels are fetch-only and
converted locally; the project neither ships nor relicenses them. Read
[`NOTICE`](NOTICE), [`docs/licenses.md`](docs/licenses.md) and both
[`data/vsop87/PROVENANCE.md`](data/vsop87/PROVENANCE.md) and
[`data/elp82b/PROVENANCE.md`](data/elp82b/PROVENANCE.md) before redistributing
the data.
