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
use octant::system::{Parallelism, System, SystemState, Target};

let vsop = PlanetFile::open_from_env(Theory::Vsop2013)?.dataset()?;
let top = PlanetFile::open_from_env(Theory::Top2013)?.dataset()?;
let moon = MoonFile::open_from_env()?.dataset()?;

let system = System::new()
    .with_planetary(Theory::Vsop2013, &vsop)
    .with_planetary(Theory::Top2013, &top)
    .with_moon(&moon);

let targets = [
    Target::planet(Theory::Vsop2013, Body::Emb),    // Earth–Moon barycentre
    Target::planet(Theory::Vsop2013, Body::Mars),
    Target::planet(Theory::Top2013, Body::Uranus),  // TOP2013: Jupiter..Pluto
    Target::planet(Theory::Top2013, Body::Neptune),
    Target::moon(),
];

let dates = [JulianDate::J2000];
let mut out = vec![SystemState::default(); targets.len() * dates.len()];
system.states_batch(&targets, &dates, &mut out, Parallelism::Auto)?;
```

Registration is keyed by the dataset's own theory: the `theory` argument of
`with_planetary` must match `Planetary::theory()` (checked with `debug_assert`),
so a typo cannot route a target to the wrong container.

## API

| item | meaning |
|---|---|
| `Target::planet(theory, body)` | one planetary body of a theory |
| `Target::moon()` | the Moon from the registered ELP2000-82B dataset |
| `System::new` | empty registry; implements `Default` |
| `System::with_planetary(theory, &Planetary)` | register one container per theory |
| `System::with_moon(&Elp82b)` | register the lunar dataset |
| `SystemState::Planet(State<Cartesian>)` | heliocentric ecliptic-J2000, au and au/day |
| `SystemState::Moon(LunarState)` | geocentric ecliptic-J2000, arcseconds and km |
| `states_batch(targets, dates, out, parallelism)` | caller-owned date-major matrix |
| `states_batch_auto` | the same with `Parallelism::Auto` |
| `states(targets, time, out, parallelism)` | one date, one slot per target |
| `states_auto` | the same with `Parallelism::Auto` |
| `states_batch_vec`, `states_vec` | allocating convenience wrappers |

`SystemState::default()` is a zero planetary state; it is the placeholder used
to size output buffers. `as_planet` / `as_moon` inspect a slot.

## Output layout

The matrix is **date-major**:

```text
out[date * targets.len() + target]
```

The block for date `i` starts at `i * targets.len()` and follows the target
order exactly, so a repeated target occupies repeated slots. `out` must hold
`targets.len() * dates.len()` slots.

## Parallelism

| mode | axis | work inside a task |
|---|---|---|
| `Dates` | one ray task per date | targets grouped by theory **once per call**; each group calls `Planetary::states_for_bodies_at_with` with the worker's reusable `Workspace` (each body's shared argument table evaluated once) and the Moon calls `Elp82b::state` |
| `Targets` | dates in order, one ray task per target | `Planetary::state` / `Elp82b::state` |
| `Both` | one flat task per `(date, target)` pair | `Planetary::state` / `Elp82b::state` |
| `Auto` | `dates == 1` → `Targets` when `targets > 1`, else sequential `Dates`; `dates > 1`, `targets > 1` and `dates * targets >= AUTO_BOTH_MIN_PAIRS` (4) → `Both`; otherwise `Dates` | — |

`Parallelism::Dates` keeps one planetary workspace and one state buffer per
rayon worker (or one for the whole sequential loop), so no date allocates after
the first one and the theory grouping itself is prepared once per call.
`Targets` and `Both` rely on the thread-local workspace of `Planetary::state`,
which is also allocation-free after the first call on a worker.

The flat `Both` loop wins once there are several `(date, target)` pairs: with
two dates and five targets it uses one task per target instead of filling only
two workers, and the composite benchmark measures it about 20–30 % faster than
`Dates`. For a single target the date axis is used, since `Both` would be the
same loop without the grouping. `Dates` remains the mode to reach for when the
planetary grouping is the point (many dates, several bodies of one container)
and it is within a few percent of `Both` on the 1000-date series.

Rayon is used only with the facade's `parallel` feature (default) and at least
`system::PARALLEL_MIN_TASKS` (2) items on the chosen axis; below that the same
code runs sequentially. The modes never nest: the `Dates` evaluator calls the
sequential `states_for_bodies_at_with` (never `states_for_bodies_batch`), so a
composite call never enters a rayon pool from inside another.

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
| `UnsupportedBody { body_id }` | the theory does not carry the body (structurally, or in the registered container) |
| `MissingTheory { theory }` | a target names a theory with no registered dataset |
| `MissingMoon` | a `Target::Moon` without `with_moon` |
| `OutOfRange { body_id, start_jd, end_jd, jd }` | a date outside the container's validity window; the Moon reports body id `12` |

The windows come from the registered containers (section metadata), not from the
documented theory spans. A planetary view registered through
`Planetary::with_extrapolation()` skips the range check exactly as its own
`state` does.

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

The unit tests need no data. The integration tests read
`data/elp82b/octant/elp82b.octant` from the checkout and the fetch-only
VSOP2013/TOP2013 containers from `OCTANT_PLANETARY_DIR`
(default `/tmp/opencode/planetary-out`); when either side is missing they print
a skip line and pass.

```bash
cargo test -p octant --test system --all-features -- --nocapture
```
