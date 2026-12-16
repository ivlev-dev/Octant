# `octant::system`: planets and the Moon in one call

`system` is the facade module that evaluates a **mixed** target list — planets
from one or more VSOP2013/VSOP2010/TOP2013/TOP2010 containers plus the
ELP2000-82B Moon — into a single date-major matrix. It coordinates the existing
evaluators; the theory crates, the containers and the AVX2 primary kernel are
unchanged.

Enabled by the `system` feature (default). It requires `std`.

## Example

```rust
use octant::JulianDate;
use octant::elp2000::File as MoonFile;
use octant::planetary::{Body, File as PlanetFile, Theory};
use octant::system::{Parallelism, System, Target};

let vsop = PlanetFile::open_from_env(Theory::Vsop2013)?.dataset()?;
let top = PlanetFile::open_from_env(Theory::Top2013)?.dataset()?;
let moon = MoonFile::open_from_env()?.dataset()?;

let system = System::new()
    .with_planetary(&vsop)
    .with_planetary(&top)
    .with_moon(&moon);

let targets = [
    Target::planet(Theory::Vsop2013, Body::Emb),    // Earth–Moon barycentre
    Target::planet(Theory::Vsop2013, Body::Mars),
    Target::planet(Theory::Top2013, Body::Uranus),  // TOP2013: Jupiter..Pluto
    Target::planet(Theory::Top2013, Body::Neptune),
    Target::moon(),
];

let dates = [JulianDate::J2000];
let batch = system.states_batch_vec(&targets, &dates, Parallelism::Auto)?;
let mars_au = batch.get(0, 1).and_then(|state| state.to_cartesian_au());
```

Registration is keyed by the dataset's own theory: `with_planetary` files the
dataset under `Planetary::theory()`, so there is no separate theory argument
that could disagree with the data (and no checked hint to get wrong).

## API

| item | meaning |
|---|---|
| `Target::planet(theory, body)` | one planetary body of a theory |
| `Target::moon()` | the Moon from the registered ELP2000-82B dataset |
| `Target::{theory, body, is_moon}` | inspect a target |
| `System::new` | empty registry; implements `Default` |
| `System::with_planetary(&Planetary)` | register one container per theory, keyed by `dataset.theory()` |
| `System::with_moon(&Elp82b)` | register the lunar dataset |
| `SystemState::Planet(State<Cartesian>)` | heliocentric ecliptic-J2000, au and au/day |
| `SystemState::Moon(LunarState)` | geocentric ecliptic-J2000, arcseconds and km |
| `SystemState::{units, is_planet, is_moon}` | which unit pair / variant a slot carries |
| `SystemState::to_cartesian_au()` | `Option<State<Cartesian>>` in au and au/day |
| `SystemBatch` | owning date-major view returned by `states_batch_vec` |
| `states_batch(targets, dates, out, parallelism)` | caller-owned date-major matrix |
| `states_batch_auto` | the same with `Parallelism::Auto` |
| `states(targets, time, out, parallelism)` | one date, one slot per target |
| `states_auto` | the same with `Parallelism::Auto` |
| `states_batch_vec`, `states_vec` | allocating convenience wrappers |

`SystemState::default()` is a zero planetary state; it is the placeholder used
to size output buffers. `as_planet` / `as_moon` inspect a slot by reference.

## Units

A slot keeps the units of its source: planets are heliocentric in au and
au/day, the Moon is geocentric in arcseconds, kilometres and per-day rates.
`SystemState::units()` returns a `SystemUnits` enumerating the pair, and
`SystemState::to_cartesian_au()` normalises both:

* a planetary slot is returned unchanged;
* a lunar slot is converted analytically from spherical `(λ, β, r)` to
  Cartesian au, with the per-day angular rates transformed the same way as the
  ELP2000 evaluator and every length divided by `octant::AU_KM`
  (`149 597 870.7 km`, the exact IAU 2012 astronomical unit).

The origin is part of the frame, not of the units: the converted Moon stays
geocentric while planets stay heliocentric.

## Output layout

The matrix is **date-major**:

```text
out[date * targets.len() + target]
```

The block for date `i` starts at `i * targets.len()` and follows the target
order exactly, so a repeated target occupies repeated slots. `out` must hold
`targets.len() * dates.len()` slots.

`states_batch_vec` wraps that matrix in a `SystemBatch` that stores the width
and date count, so callers do not repeat the arithmetic:

```rust
let batch = system.states_batch_vec(&targets, &dates, Parallelism::Auto)?;
let slot = batch.get(date, target);          // Option<&SystemState>
let row = batch.date_states(date);           // Option<&[SystemState]>
let flat = batch.as_slice();                 // &[SystemState]
assert_eq!(batch.len(), batch.date_count() * batch.target_count());
```

`SystemBatch::new(states, targets, dates)` performs the checked wrap-around-safe
shape validation. The view implements `Deref<Target = [SystemState]>`,
`AsRef<[SystemState]>` and `IntoIterator`, so it can be passed wherever the flat
slice was used before.

## Parallelism

`Parallelism` selects the axis for a request. Two regimes share the same
public modes:

- **Short series** (fewer than `system::BATCH_MIN_DATES` = 4 dates, or a
  Moon-only non-sequential request) use the per-date scalar paths described in
  the first table below.
- **Long series** (4 or more dates with at least one planetary target) switch
  all modes to the four-date blocked batch path. The threshold is the shortest
  full block of `octant-planetary`'s four-lane kernel: one to three dates have
  no complete block, and the interleaved A/B benchmark shows 2–3 dates regress
  on `Auto` (no batch gain, extra dispatch) while 4 dates onward improve. The
  threshold is exported as `octant::system::BATCH_MIN_DATES`.

### Short-series modes

| mode | axis | work inside a task |
|---|---|---|
| `Sequential` | none; single-threaded, date order | `Planetary::states_for_bodies_at_with` per theory group with one reusable `Workspace`; `Elp82b::state` per lunar slot |
| `Dates` | one ray task per date | targets grouped by theory **once per call**; each group calls `Planetary::states_for_bodies_at_with` with the worker's reusable `Workspace` (each body's shared argument table evaluated once) and the Moon calls `Elp82b::state` |
| `Targets` | dates in order, one ray task per target | `Planetary::state` / `Elp82b::state` |
| `Both` | one flat task per `(date, target)` pair | `Planetary::state` / `Elp82b::state` |
| `Auto` | `dates <= 1 && targets <= 1` → `Sequential`; `dates == 1` → `Targets`; `dates > 1`, `targets > 1` and `dates * targets >= AUTO_BOTH_MIN_PAIRS` (4) → `Both`; otherwise `Dates` | — |

### Long-series batch path

| mode | dispatch |
|---|---|
| `Sequential` | date blocks of up to four dates in request order; each target goes through `Planetary::state_batch` or `Elp82b::state_batch` over the block; no rayon is entered, and the theory-crate thread-local workspaces are reused. Deterministic and allocation-free after warm-up. |
| `Auto`, `Dates`, `Targets`, `Both` | planetary targets are evaluated in bounded chunks (at most 256 dates) through `Planetary::state_batch_parallel_with` using the calling worker's `WorkerScratch` workspace, then lunar slots through `Elp82b::state_batch` over chunks for series of at least 128 dates (or one parallel loop over four-date blocks for shorter series). Inside each four-date block the shared-table planetary path fans its sections over the rayon pool around one shared `trig4` table, so the large four-date table is not duplicated per worker. The planetary target loop and the lunar pass are sequential phases executed inside one rayon worker context, so the pool is never entered from inside an outer rayon task and repeated section calls do not allocate injector blocks. Without the `parallel` feature this is the serial batch path. |

The step from per-date scalar calls to four-date batches is where the speed-up
comes from: the shared term planes are read once for four lanes and each
block's sections run around one argument table. For example, on 64 dates
`Sequential` stops evaluating four independent single-date states per block;
`Auto` keeps the pool busy without the per-worker `trig4` duplication that a
naive block-parallel loop would pay. Memory stays bounded: one 256-date staging
buffer per worker is reused across chunks, and a 1000-date request does not
stage the whole matrix in a scratch allocation. Lunar targets keep their exact
ELP2000 values and unit conversion; a Moon-only request in a non-sequential
mode keeps the short-series date-axis path because there is no planetary batch
work to exploit.

`Sequential` never enters a rayon pool, even with the `parallel` feature and a
large request, so it is the deterministic reference for reproducibility tests
and for timing a single thread; `Auto` selects it for the `1 x 1` call.
No call enters a second rayon pool: nested work-sharing stays on the process's
one global pool.
`Parallelism` is `#[non_exhaustive]`, so future modes can be added without a
breaking change.

In the short-series `Dates` path one planetary workspace and one state buffer
live per rayon worker (or one for the whole sequential loop), so no date
allocates after the first one and the theory grouping itself is prepared once
per call. `Targets` and `Both` rely on the thread-local workspace of
`Planetary::state`, which is also allocation-free after the first call on a
worker.

The flat `Both` loop wins once there are several `(date, target)` pairs below
the batch threshold: with two dates and five targets it uses one task per
target instead of filling only two workers, and the earlier composite benchmark
measured it about 20–36 % faster than `Dates`. For a single target the date axis
is used, since `Both` would be the same loop without the grouping.

Rayon is used only with the facade's `parallel` feature (default) and at least
`system::PARALLEL_MIN_TASKS` (2) items on the chosen axis; below that the same
code runs sequentially. No call enters a second pool: below the threshold
`Dates` calls the sequential `states_for_bodies_at_with` and `Targets`/`Both`
call `Planetary::state`, while the long-series path runs its planetary
section-parallel phases and its lunar pass as sequential phases inside one
rayon worker context on the same global pool.

### Rayon pool and worker scratch

When the library owns the first initialization of the global rayon pool (the
`System` paths, `Planetary::state_batch`/`states_batch` in `octant-planetary`,
and large-container validation in `octant-data`), it sizes the pool to the
number of **physical** CPU cores. The first parallel validation or batch in a
fresh process pays a one-off pool initialization (~2–3 ms).
The deterministic helper lives in `octant-data/src/parallel.rs`:
`physical_core_count()` counts distinct `(physical_package_id, core_id)` pairs
from `/sys/devices/system/cpu/cpu*/topology` on Linux, falls back to
`physical id`/`core id` (or `cpu cores`) in `/proc/cpuinfo`, and finally to
`std::thread::available_parallelism`; the result is clamped to the logical CPUs
available to the process and is always at least 1.

`RAYON_NUM_THREADS` and the legacy `RAYON_RS_NUM_CPUS` are respected: when
either variable is set, `rayon_thread_limit()` returns `None` and the library
leaves rayon's own environment parsing (including invalid or zero values)
untouched. If the application already initialized the global pool, or runs
inside its own pool, `ThreadPoolBuilder::build_global()` is a no-op and that
existing pool is used.

`WorkerScratch` — a planetary `Workspace`, a per-group state buffer and the
bounded parallel-path staging vectors (`planet_batch`/`moon_batch`, at most 256
states each) — is cached per thread through `thread_local!`; the short-series
date loops and the long-series sequential path both reuse it. `Planetary::state`,
`state_batch` and `state_batch_parallel` likewise keep their per-thread
`Workspace` in TLS. After the first call on a worker, dates do not allocate.

Loading the planetary datasets through `File::dataset()` uses the default
`Verify::Payload`; with the facade's `parallel` feature on (default) the large
planetary containers (VSOP2013 52.40 MB, VSOP2010 50.77 MB, TOP2013 6.75 MB,
TOP2010 5.46 MB — all ≥ 2 MiB and ≥ 2 sections) validate their sections on the
same global pool and overlap payload SHA-256 with validation, while the ELP
container (1.13 MB) stays on the allocation-free sequential parse. Error order
is identical to the sequential path (structural errors before
`ChecksumMismatch`). See
[`benchmarks.md`](benchmarks.md#load-time-validation-and-overlap-p6-2026-12).

Measured against the previous build on AMD Ryzen 5 3500U (Zen+, 4C/8T),
release profile, `scaling_governor = performance`, ~2.3–3.4 GHz, loadavg 3–5
on 8 logical CPUs, 2026-12 (noisy machine — read the ratios, not the absolute
values). The table is the earlier P1–P3 round that predates the long-series path:

| Case | Before | After | Speed-up |
|---|---:|---:|---:|
| 1 date, `Sequential` | 3.476 ms | 2.072 ms | 1.68× |
| 1 date, `Auto` | 2.011 ms | 1.955 ms | ~1.03× (within noise) |
| 64 dates, `Auto` | 82.59 ms | 73.63 ms | 1.12× |
| 1000 dates, `Auto` | 1.332 s | 1.127 s | 1.18× |

The P4 long-series measurements (five targets, interleaved baseline/current
rounds, raw data and method in
[`benchmarks.md`](benchmarks.md#composite-system-multi-date-batch-p4-2026-12-revision-2-baseline))
show the crossover at `BATCH_MIN_DATES = 4`; 1–3 dates keep the old scalar path
so their ratios are noise on the shared machine:

| Dates | `Auto` before → after | Speed-up | `Sequential` before → after | Speed-up |
|---:|---:|---:|---:|---:|
| 1 | 2.248 → 2.063 ms | 1.09× (noise) | 2.194 → 2.170 ms | 1.01× (noise) |
| 2 | 3.776 → 3.146 ms | 1.20× (noise) | 4.368 → 3.733 ms | 1.17× (noise) |
| 3 | 5.586 → 5.487 ms | 1.02× (noise) | 5.668 → 5.613 ms | 1.01× (noise) |
| 4 | 5.032 → 2.828 ms | 1.78× | 9.408 → 4.009 ms | 2.35× |
| 8 | 8.869 → 4.661 ms | 1.90× | 15.079 → 7.907 ms | 1.91× |
| 16 | 17.934 → 8.911 ms | 2.01× | 29.841 → 15.843 ms | 1.88× |
| 32 | 33.860 → 17.229 ms | 1.97× | 72.370 → 31.998 ms | 2.26× |
| 64 | 70.900 → 33.485 ms | 2.12× | 148.164 → 64.267 ms | 2.31× |
| 1000 | 1 147.485 → 527.199 ms | 2.18× | 1 964.321 → 1 052.143 ms | 1.87× |

`states_batch_vec` on 1000 dates improved from 1 083.85 ms to 521.52 ms
(2.08×) with the same output hash; after warm-up `states_batch` allocates 0
bytes for 64/1000 dates in both `Auto` and `Sequential`, and
`states_batch_vec` allocates only its output `Vec` (280 000 bytes at 1000
dates, 17 920 at 64).

The scalar math is shared with the theory crates: all modes return bit-identical
states for the same `(target, date)`, and the tests assert exact equality
against the individual `state` calls and between the parallel and sequential
paths. The long-series batch path keeps that invariant: the planetary batch
returns bit-identical states to per-date calls and the lunar batch is the same
per-date evaluation loop.

## Errors and atomicity

Lengths, body support, dataset presence and every date's validity window are
validated before the first write, so these errors leave `out` untouched:

| variant | when |
|---|---|
| `LengthMismatch { expected, found }` | `out.len() != targets.len() * dates.len()` |
| `UnsupportedBody { target }` | the theory does not carry the body (structurally, or in the registered container) |
| `MissingTheory { target }` | a target names a theory with no registered dataset |
| `MissingMoon` | a `Target::Moon` without `with_moon` |
| `OutOfRange { target, start_jd, end_jd, jd }` | a date outside the container's validity window |

The request-dependent variants carry the offending `Target`, whose `Display`
is `vsop2013 Mars` or `Moon`, so an error names the exact slot that failed
without the caller mapping a body id back to a theory. The windows come from the
registered containers (section metadata), not from the documented theory spans.
`System` registers immutable dataset references (`&Planetary`, `&Elp82b`), not
extrapolating views, so every registered dataset is range-checked against its
container window (`Planetary::validity(body)` / `Elp82b::validity()`); use the
`Extrapolating` view of the theory directly to evaluate outside the window.

Evaluation errors that cannot be predicted from metadata wrap the original
errors in `SystemError::Planet` / `SystemError::Moon` (for example a degenerate
elliptic element set after the Kepler iteration). Those can occur after part of
the matrix was written. `SystemError` implements `Display` and `std::error::Error`
with `source()` on the two wrapped variants.

## Features

| feature | default | effect |
|---|---|---|
| `system` | yes | the module; enables `std`, `planetary` and `elp2000` |
| `parallel` | yes | rayon for `Dates` / `Targets` / `Both` below the batch threshold, section/date parallelism in the long-series batch path, and (via `octant-data/parallel`) parallel validation plus SHA overlap for large containers (≥ 2 MiB, ≥ 2 sections) |

`--no-default-features --features std` builds without the module, which is what
the facade's minimal configuration checks.

## Testing

The unit tests need no data (they cover `Parallelism::Auto` resolution,
`Target`/`SystemState` accessors, the au conversion arithmetic and the
`SystemBatch` view). The integration tests read
`data/elp82b/octant/elp82b.octant` from the checkout and the fetch-only
VSOP2013/TOP2013 containers from `OCTANT_PLANETARY_DIR`
(default `/tmp/opencode/planetary-out`); when either side is missing they print
a skip line and pass. With the data present they check every parallelism mode
against the individual `state` calls, `SystemBatch::get` against a flat
`states_batch` matrix, and `SystemState::to_cartesian_au` for the Moon against
`Elp82b::state_cartesian` divided by `AU_KM`. Long-series tests cover 4, 5 and
9 dates (one full block plus partial tails) across all modes, repeated and
interleaved targets (including two Moon slots), and atomic `OutOfRange`
validation on a series with a bad trailing date.

```bash
cargo test -p octant --test system --all-features -- --nocapture
```
