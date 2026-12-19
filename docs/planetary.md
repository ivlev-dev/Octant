# `octant-planetary`: VSOP2013, VSOP2010, TOP2013, TOP2010

The crate evaluates the official IMCCE analytical planetary theories of
Mercury..Pluto from a universal v5 `.octant` container (`format_version = 5`,
`term_schema = 8`, chunked SHA-256 integrity, analytical `OCTBANK4`,
`bank_version = 4`) and converts the elliptic elements to heliocentric states
with the reference `ELLXYZ` algorithm.

The universal v5 analytical layout is the only layout `octant-planetary` loads
(the `OCTBANK4` bank bytes are unchanged from v4). `cargo xtask planetary
convert` writes it; legacy containers (earlier format versions v1..v4, term
schemas or bank revisions) are rejected when the dataset is built with
`DataError::UnsupportedVersion { found, supported: 5 }`,
`DataError::UnsupportedTermSchema` or `DataError::UnsupportedBankVersion`.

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
| `validity`, `has`, `bodies` | metadata (`validity(body) -> Option<(f64, f64)>`) |
| `extrapolate` | borrowed `Extrapolating<'_>` view that evaluates outside the validity window (state/elements/batch/matrix methods) |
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

In the default `Verify::Payload` mode the first `File::dataset()` call parses
and validates the `Container` **once** and builds the dataset from that same
container (`from_container`), caching the `Ok`/`Err` outcome in a `OnceLock`
(repeated `Ok` calls reuse the digest and re-run structural validation; cached
`Err` returns immediately; concurrent first calls may parse in parallel until
the lock is set). `HeaderOnly` does one `HeaderOnly` parse; repeated
`dataset()` on such a handle still runs a structural parse (only the SHA is
cached), and standalone `verify_payload()` is unchanged. Measured `Payload`
median ratios: VSOP2013 0.669, TOP2013 0.700, VSOP2010 0.725 (X2 in
[`benchmarks.md`](benchmarks.md#x2--single-parse-analytical-loading-and-archive-check)).

With `std` + `parallel` (default in the `octant` facade, opt-in for the
`octant-planetary` crate), containers of at least **2 MiB** with at least
**2 sections** validate their independent per-section checks on the rayon pool
and overlap the payload SHA-256 with structural validation
(`rayon::join`). All four planetary containers (VSOP2013 52.40 MB, VSOP2010
50.77 MB, TOP2013 6.75 MB, TOP2010 5.46 MB) exceed the threshold. Error order
and priority are unchanged: the first structural error in table order wins over
`ChecksumMismatch`, and cross-section checks stay sequential. The sequential
path (no `parallel`, or `no_std`) remains allocation-free; the parallel path
allocates a small result vector and, on first use in a fresh process, the rayon
pool's worker threads. See
[`benchmarks.md`](benchmarks.md#load-time-validation-and-overlap-p6-2026-12).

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

A v5 analytical section stores each term as

```
S·sin(φ0 + φ1·t) + C·cos(φ0 + φ1·t)
```

and an element is `Σ_α t^α · Σ_terms(...)`. The same `(φ0, φ1)` appears in up
to six coordinates and several powers: measured reuse is **7.96×** for VSOP2013
and **12.36×** for TOP2010.

The `(φ0, φ1)` pairs are deduplicated in the file: one table per body
(bounded to `1..=65 536` entries) plus a `u16` index per term. The bank is the
192-byte `OCTBANK4` header (`bank_version = 4`, `time_unit = 1` for Julian
millennia, `bank_mode = 1` linear-shared). Terms are stably sorted by argument
index; the table and section order do not change. The 27 all-zero-sine sections
set `ZERO_S` (cosine plane + `u16` index, 10 B/term); the remaining 1 910
sections use `INTERLEAVED_SC` with `[S_i, C_i]` pairs (`s_off`, `c_off = 0`) plus
a `u16` index, 18 B/term. The loader reads the table and `U16Array` indices
zero-copy instead of rebuilding them; `tests/schema6.rs` (file name kept)
covers the universal v5 analytical layout, zero/interleaved planes, `u16`
indices, the shared-table bookkeeping and the bit-identical `Shared`/`Dense`
strategies. At load time each section's index plane is validated once and a
safe `ValidatedTermIndices` token is kept for native little-endian planes
(Y3), so single-date `sum_terms` skips rescanning indices; unaligned/big-endian
falls back to the checked byte path.

Older layouts are rejected and `octant-planetary` does not load them:
`Planetary::from_bytes`/`File::dataset` fail with
`DataError::UnsupportedVersion { found, supported: 5 }` (format version other
than 5, including v4),
`DataError::UnsupportedTermSchema` or `DataError::UnsupportedBankVersion`.
A shared argument table above 65 536 entries is rejected by the parser with
`DataError::BadSharedArgumentCount { found }`. `convert` only writes universal
v5 containers, so a legacy container must be rebuilt/reconverted before it can
be used (use `cargo xtask spk rewrap-v5` only for numerical containers).

| theory | terms | shared args | measured v4 size (`OCTBANK4`; v5 adds chunk table) |
|---|---:|---:|---:|
| `vsop2013` | 2 607 947 | 327 677 | 52.41 MB (52 411 520 B) |
| `vsop2010` | 2 525 121 | 318 609 | 50.78 MB (50 777 280 B) |
| `top2013` | 336 428 | 34 538 | 6.75 MB (6 752 320 B) |
| `top2010` | 275 738 | 22 303 | 5.46 MB (5 461 440 B) |
| **total** | 5 745 234 | | 115.40 MB (115 402 560 B) |

Sizes are decimal MB. The measured v4 containers are 31 104 B larger than the
previous layout for these four files because the section record grew from 112 to
128 bytes; the analytical bank payload and term layout are unchanged. v5 keeps
the same content and adds one 32-byte SHA-256 digest per 4 MiB chunk plus
64-byte alignment padding (fetch-only containers must be reconverted).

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

### Multi-date blocking

The batch entry points `state_batch`, `states_for_bodies_batch` and
`states_batch` process dates in blocks of four. With the default
`Strategy::Shared`, each complete block is one four-lane pass: the `S`, `C` and
`index` term planes are read once per four dates, the phase planes are read
once to fill a `4 × arguments` phase buffer, and the shared kernel fills one
`FourDateTrig` row `[sin(d0..d3), cos(d0..d3)]` per distinct argument. A single
term pass (`KernelSet::sum_terms_4dates`) then accumulates the four dates with
the same per-date four-lane grouping and fold order
`(lane0 + lane1) + (lane2 + lane3)` as the single-date path.

`Strategy::Dense` and a trailing group of fewer than four dates use the
single-date path. `states_for_bodies_at`/`_with` are always sequential and
single-date. Results are bit-identical to per-date `state()` calls for the same
strategy and kernel (tests cover blocks with tails, repeated bodies and the
parallel matrix), so accuracy is unchanged.

The public safe primitives live in `octant-series`: `FourDateTrig` (a
64-byte-aligned row exposing `sin()`/`cos()`), `KernelSet::sin_cos_4dates`
(four phase values per argument; every lane matches `KernelSet::sin_cos` for
the same kernel bit-for-bit) and `KernelSet::sum_terms_4dates` (sweeps the
`sine`/`cosine`/`index` planes once for four dates; panics on mismatched plane
lengths or an out-of-range index). The single-date `Strategy::Shared` path
uses the matching `KernelSet::sum_terms_1date_u16`, `sum_terms_1date_pairs`,
`sum_terms_1date_sine` and `sum_terms_1date_cosine` kernels (AVX2/SSE4.1/
portable, same four-lane grouping and fold order, bit-identical to scalar;
out-of-range indices panic). See X3 in [`benchmarks.md`](benchmarks.md#x3--simd-single-date-term-sum-for-planetary-theories).

With `--features parallel` and at least `PARALLEL_MIN_DATES` (128) dates, the
`Shared` path builds one four-date `trig4` table in the calling thread's
`Workspace` (phase generation and the four-date kernel are spread over
argument chunks) and parallelises the per-section sums around that shared
read-only table, folding sections in container order afterwards.
`Strategy::Dense` spreads the four-date blocks over the rayon pool directly,
each with its own thread-local workspace. Both parallel paths remain
bit-identical to sequential evaluation.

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
`dataset.extrapolate()` returns a borrowed `Extrapolating<'_>` view that
evaluates anyway (`state`, `state_with`, `state_batch`, `states_batch`,
`states_for_bodies_batch`, …); the original dataset still rejects out-of-window
dates, and the caller owns the risk.

## Accuracy

Against the official `.ctl` grids (33 body/date combinations per family, 11
dates each, elements + ecliptic XYZ and velocities + ICRF XYZ and velocities):

| suite | compared values | worst difference | tolerance |
|---|---|---:|---:|
| official `.ctl` grids (four theories) | 308 records | **5.106×10⁻¹¹** | 5.198×10⁻¹¹ |
| long-range Chebyshev `VSOP2013_ctl.txt` | 245 vectors | **4.814×10⁻⁹ au** | 10⁻⁸ au |

The `.ctl` figures are at the print precision of the reference files (ten
decimals), i.e. indistinguishable from exact. The long-range figure is the
Chebyshev fit itself; the series evaluation is far more accurate. Per-theory
breakdowns are printed by `tests/reference.rs`.

This comparison needs the official IMCCE files, so it is **not** part of
pull-request CI. It runs in the weekly/manual `planetary-reference` workflow;
see [Data](#data-fetch-only-do-not-redistribute).

The pull-request gate is data-free: `tests/structural.rs` covers the container
parser, the v5 analytical bank and rejection of legacy layouts, and
`tests/reference_synthetic.rs` evaluates a universal v5 analytical container with
fixed coefficients (four shared arguments over 18 terms, all six elements and
two time powers) against a hand-summed element table and an independent
classical Kepler solution.

## Performance

The absolute tables below were measured on 2026-12-14 on AMD Ryzen 5 3500U
(Zen+, 4C/8T), release profile, `scaling_governor = performance`,
~2.3–3.4 GHz, loadavg 3–5 on 8 logical CPUs (noisy machine — read the ratios)
on earlier-layout containers with AVX2 + FMA. Previous-layout measurements
(same machine, release, `taskset`, medians) relative to the older baseline: VSOP2013
single-date **−10.5 %**, batch of 4 **−12.9 %**, batch of 64 **−11.9 %**;
TOP2013 stays within noise (±1–2 %). Term sorting accounts for about 12–15 %
on VSOP2013; the interleaved pair plane adds 1.7–3.3 % on batches; v4 kept the
same bank payload and is within noise of the previous analytical layout
(load-time and sizes grew only from 128-byte section records); v5 keeps the
bank bytes and adds chunked SHA-256 (Y2: VSOP2013 `dataset Payload` 42.47 →
26.19 ms, 1.62× over 13 chunks; TOP2010 4.70 → 3.66 ms, 1.28×; VSOP87A/ELP
~1.0× single chunk). See [P6 load-time](benchmarks.md) and
[`benchmarks.md`](benchmarks.md#y2--container-v5-chunked-sha-256-and-sha-ni-converter-current).
The full VSOP2013/TOP2013 table is in [`benchmarks.md`](benchmarks.md).

Single-date paths (`state` hot path is unchanged by P1/P2; the later X3
single-date SIMD term sum improves the `Strategy::Shared` single-date path
further — median Mercury 1254 → 795 µs (1.58×), Jupiter 1450 → 1004 µs
(1.44×), Mars 1.31×, EMB 1.24×, min 1.04–1.22×, with bit-identical results;
Y3 then prevalidates indices once at load: paired median +1.98%, 15/16
single-date scenarios positive, instructions −1.27–1.45%, hashes bit-identical;
see [`benchmarks.md`](benchmarks.md#x3--simd-single-date-term-sum-for-planetary-theories)
and [`benchmarks.md`](benchmarks.md#y3--prevalidated-term-indices-current-planetary-single-date-numbers)):

| path | ns/term | µs per date |
|---|---:|---:|
| VSOP2013, one body (Mercury) | 3.50 | 952.8 |
| **VSOP2013, all bodies (`Shared`)** | **3.69** | **9 620** |
| VSOP2013, all bodies (`Dense`) | 17.24 | 44 974 |
| **TOP2013, all bodies (`Shared`)** | **2.50** | **840.2** |
| TOP2013, all bodies (`Dense`) | 15.03 | 5 057.9 |

### Multi-date blocking (P1)

VSOP2013 historical revision-2 baseline, release, thin LTO, Ryzen 5 3500U,
2026-12-14; before/after adding four-date blocking:

| case | before | after | speed-up |
|---|---:|---:|---:|
| Mercury `state_batch[4]` | 3.12 ms | 1.49 ms | 2.09× |
| Mercury `state_batch[11]` | 7.51 ms | 5.04 ms | 1.49× |
| Mercury `state_batch[64]` | 44.3 ms | 23.4 ms | 1.90× |
| all bodies `states_batch[64]` | 411.7 ms | 210.9 ms | 1.95× |
| `parallel` Mercury `state_batch[512]` | 194.0 ms | 116.3 ms | 1.67× |
| `parallel` all bodies `states_batch[512]` | 2.243 s | 1.060 s | 2.12× |

Results remain bit-identical to per-date calls. The current universal v5
build has worst `.ctl` difference 5.106×10⁻¹¹ (tolerance
5.198×10⁻¹¹) and long-range Chebyshev worst 4.814×10⁻⁹ au (tolerance 10⁻⁸ au).

### Load time and verification (P2)

These P2 figures are the **baseline before P6**. Release, `taskset`, medians,
2026-12, measured on the historical revision-2 VSOP2013 container (57.64 MB);
v4 load time is unchanged within noise, before P6:

| path | before | after | speed-up |
|---|---:|---:|---:|
| `Container::parse`, `Verify::Payload` | 85.5 ms | 53.0 ms | 1.61× |
| `Container::parse`, `Verify::HeaderOnly` | 51.0 ms | 18.1 ms | 2.82× |
| `open_path_with_verify(Payload)` + `dataset()` | 150.0 ms | 80.2 ms | 1.87× |
| `open_path_with_verify(HeaderOnly)` + `dataset()` | 63.0 ms | 26.9 ms | 2.34× |

The gain comes from vectorised finite/index validation in `octant-data` (the
semantics are unchanged); `sha2` already uses runtime SHA-NI on x86/x86-64
(1.02 GB/s vs 0.15 GB/s with the software fallback, no `asm` feature enabled).
`HeaderOnly` skips only the payload SHA-256, as described in
[Load and verification](#load-and-verification). The hot `state()` path is
unchanged.

P6 (parallel validation + SHA overlap, v4-era containers, AMD
Ryzen 5 3500U, release, `taskset`, 6 alternating rounds, medians against
`HEAD` `6cbbc76`) measured on VSOP2013:

| scenario | before | after | speed-up |
|---|---:|---:|---:|
| `container.header` | 21.88 ms | 7.72 ms | 2.84× |
| `container.payload` | 55.12 ms | 34.19 ms | 1.61× |
| `file.header` | 30.19 ms | 14.81 ms | 2.04× |
| `file.payload` | 85.46 ms | 52.01 ms | 1.64× |

Steady TOP2013 improved from 2.77 → 1.09 ms (header) and 6.88 → 4.47 ms
(payload); `sha256` alone is unchanged (`sha2 = "=0.10.9"`, SHA-NI). The
complete table, allocation counts and thread-pool notes are in
[`benchmarks.md`](benchmarks.md#load-time-validation-and-overlap-p6-2026-12).
Reproduce the load measurement with:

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

`convert` writes universal v5 `OCTBANK4` containers (chunked SHA-256); there
is no flag to write a legacy layout. `scripts/fetch-planetary-data.sh` pins every URL and
SHA-256 and prints the conditions; `cargo xtask planetary convert` refuses to
write inside a repository. See `NOTICE` for the attribution.

Tests and benchmarks read `OCTANT_PLANETARY_DIR` and default to
`/tmp/octant-planetary-out` when it is unset; point it at the
directory you converted if you used a different `--out`.

### CI: data-free in pull requests, official in the scheduled run

Pull-request CI never downloads the series. It runs `tests/structural.rs`,
`tests/schema6.rs` and `tests/reference_synthetic.rs`: the last builds a
universal v5 container with known coefficients (four shared arguments
over 18 terms, all six elements and both time powers), checks the elements
against a hand sum and the state against an independent Kepler solution.
`tests/reference.rs` compiles but is a no-op when the data are absent.

The official `.ctl` comparison runs in
`.github/workflows/planetary-reference.yml`, scheduled weekly and available via
*Run workflow*. It fetches the raw series and converts them into universal v5
containers under `/tmp`, then runs `tests/reference` against the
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
boundary — which covers every planetary container (v4 measured sizes; v5 adds
a small chunk table): TOP2010/TOP2013 (5.46 and
6.75 MB), VSOP2010 (50.78 MB) and VSOP2013 (52.41 MB). Use
`DataRoot::with_max_file_size` only if you want a tighter bound.

## Features

| feature | default | effect |
|---|---|---|
| `std` | yes | `std` support; required by `mmap`, `simd` and `parallel` |
| `mmap` | yes | memory-mapped file loading |
| `copy-fallback` | no | read the file into memory instead of mapping it |
| `simd` | yes | compile the AVX2 kernel and dispatch at run time |
| `force-scalar` | no | never select the intrinsic kernel |
| `parallel` | no | evaluate `state_batch` dates on a rayon pool; also enables `octant-data/parallel` (parallel validation and SHA overlap for containers ≥ 2 MiB with ≥ 2 sections, which covers all four planetary containers) |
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
`octant-data/src/container.rs` (3, `F64Array`/`I16Array`/`U16Array::as_slice`)
and `octant-series/src/sincos/x86.rs` (1). `KernelKind` remains the public
vocabulary and maps onto a shared `KernelSet`.
