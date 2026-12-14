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

| mode | axis | work inside a task |
|---|---|---|
| `Sequential` | none; single-threaded, date order | `Planetary::states_for_bodies_at_with` per theory group with one reusable `Workspace`; `Elp82b::state` per lunar slot |
| `Dates` | one ray task per date | targets grouped by theory **once per call**; each group calls `Planetary::states_for_bodies_at_with` with the worker's reusable `Workspace` (each body's shared argument table evaluated once) and the Moon calls `Elp82b::state` |
| `Targets` | dates in order, one ray task per target | `Planetary::state` / `Elp82b::state` |
| `Both` | one flat task per `(date, target)` pair | `Planetary::state` / `Elp82b::state` |
| `Auto` | `dates <= 1 && targets <= 1` → `Sequential`; `dates == 1` → `Targets`; `dates > 1`, `targets > 1` and `dates * targets >= AUTO_BOTH_MIN_PAIRS` (4) → `Both`; otherwise `Dates` | — |

`Sequential` never enters a rayon pool, even with the `parallel` feature and a
large request, so it is the deterministic reference for reproducibility tests
and for timing a single thread; `Auto` selects it for the `1 x 1` call.
`Parallelism` is `#[non_exhaustive]`, so future modes can be added without a
breaking change.

`Parallelism::Dates` keeps one planetary workspace and one state buffer per
rayon worker (or one for the whole sequential loop), so no date allocates after
the first one and the theory grouping itself is prepared once per call.
`Targets` and `Both` rely on the thread-local workspace of `Planetary::state`,
which is also allocation-free after the first call on a worker.

The flat `Both` loop wins once there are several `(date, target)` pairs: with
two dates and five targets it uses one task per target instead of filling only
two workers, and the composite benchmark measures it about 20–36 % faster than
`Dates`. For a single target the date axis is used, since `Both` would be the
same loop without the grouping. `Dates` remains the mode to reach for when the
planetary grouping is the point (many dates, several bodies of one container)
and it is within a few percent of `Both` on the 1000-date series.

Rayon is used only with the facade's `parallel` feature (default) and at least
`system::PARALLEL_MIN_TASKS` (2) items on the chosen axis; below that the same
code runs sequentially. The modes never nest: the `Dates` evaluator calls the
sequential `states_for_bodies_at_with` (never `states_for_bodies_batch`), so a
composite call never enters a rayon pool from inside another.

### Rayon pool and worker scratch

When the library owns the first initialization of the global rayon pool (the
`System` paths, and `Planetary::state_batch`/`states_batch` in
`octant-planetary`), it sizes the pool to the number of **physical** CPU cores.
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

`WorkerScratch` — a planetary `Workspace` plus a per-group state buffer — is
cached per thread through `thread_local!`; the parallel and sequential date
loops both reuse it. `Planetary::state` and `states_batch` likewise keep their
per-thread `Workspace` in TLS. After the first call on a worker, dates do not
allocate.

Measured against the previous build on AMD Ryzen 5 3500U (Zen+, 4C/8T),
release profile, `scaling_governor = performance`, ~2.3–3.4 GHz, loadavg 3–5
on 8 logical CPUs, 2026-12 (noisy machine — read the ratios, not the absolute
values):

| Case | Before | After | Speed-up |
|---|---:|---:|---:|
| 1 date, `Sequential` | 3.476 ms | 2.072 ms | 1.68× |
| 1 date, `Auto` | 2.011 ms | 1.955 ms | ~1.03× (within noise) |
| 64 dates, `Auto` | 82.59 ms | 73.63 ms | 1.12× |
| 1000 dates, `Auto` | 1.332 s | 1.127 s | 1.18× |

The scalar math is shared with the theory crates: all modes return bit-identical
states for the same `(target, date)`, and the tests assert exact equality
against the individual `state` calls and between the parallel and sequential
paths.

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
A planetary view registered through `Planetary::with_extrapolation()` skips the
range check exactly as its own `state` does.

Evaluation errors that cannot be predicted from metadata wrap the original
errors in `SystemError::Planet` / `SystemError::Moon` (for example a degenerate
elliptic element set after the Kepler iteration). Those can occur after part of
the matrix was written. `SystemError` implements `Display` and `std::error::Error`
with `source()` on the two wrapped variants.

## Features

| feature | default | effect |
|---|---|---|
| `system` | yes | the module; enables `std`, `planetary` and `elp2000` |
| `parallel` | yes | rayon for `Dates` / `Targets` / `Both` at or above the threshold |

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
`Elp82b::state_cartesian` divided by `AU_KM`.

```bash
cargo test -p octant --test system --all-features -- --nocapture
```
