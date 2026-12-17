# JPL DE numerical ephemerides (`octant-jpl`)

`octant-jpl` reads **numerical** JPL Development Ephemeris (DE) kernels that
have been converted from NAIF DAF/SPK files into Octant's own `.octant`
container format. The converted container uses a new schema (`term_schema = 7`)
of Chebyshev polynomial segments; existing analytical schema-6 containers
(VSOP87, ELP2000-82B, VSOP2013/2010, TOP2013/2010) are untouched.

The kernels are **not bundled** with the crate or release archive. The helper
script downloads them from NAIF into a scratch directory, and `xtask` converts
them locally.

## 1. Supported kernels and SPK types

| Kernel (NAIF `…/spk/planets/`) | Size | Coverage (TDB) | Notes |
|---|---:|---|---|
| `de440s.bsp` | 32 726 016 B | 1550–2650 | compact recommended, type 2 |
| `de440.bsp` | 119 799 808 B | 1550–2650 | full precision recommended, type 2 |
| `de441_part-1.bsp` + `de441_part-2.bsp` | 1 651 119 104 + 1 656 830 976 B | −13200…+17191 | long span, no lunar damping; parts overlap by 32 days at the boundary and are merged during conversion |
| `de442s.bsp` | 32 701 440 B | 1550–2650 | DE440s with updated Uranus |
| `de442.bsp` | 119 771 136 B | 1550–2650 | DE440 with updated Uranus |
| `de430.bsp` | 119 741 440 B | 1550–2650 | older |
| `de432s.bsp` | 10 895 360 B | 1550–2650 | earlier compact kernel |
| `de435.bsp`, `de438.bsp`, `de431_part-1/2.bsp` | — | — | older/intermediate kernels supported by the converter; not exercised by the fetch-script defaults |
| `a_old_versions/de405.bsp`, `de406s`, `de410`, `de414`, `de418`, `de421`, `de423`, `…s` | — | — | older kernels, same SPK type 2/3 format |

The script supports `--de440s`, `--de440`, `--de441`, `--de442s`, `--de442`,
`--de430`, `--de432s`, `--de435`, `--de438`, `--de431`, old
`a_old_versions` kernels, and `--all` (DE440s, DE440, DE441, DE442s, DE442).
`de440t` was not present at the NAIF `spk/planets/` URL when checked (HTTP 404);
any future SPK type-2/type-3 kernel in frame 1 can still be passed to the
converter directly.

The converter reads binary DAF/SPK files (`DAF/SPK`) with `ND = 2`, `NI = 6`,
in **little-endian or big-endian** byte order:

* **SPK type 2** — Chebyshev position coefficients per record (per SPICE
  terminology “Chebyshev (position only)”); velocity is obtained by
  differentiating the position polynomial. All DE kernels above are type 2.
* **SPK type 3** — Chebyshev position **and** stored velocity coefficients per
  record. Both are preserved as `f64`; the stored velocity is evaluated
  verbatim.

Only reference frame `1` (J2000/ICRF, equatorial) is accepted. Unknown data
types (not 2/3), other frames, malformed directories, non-finite coefficients,
overlapping or out-of-directory records and truncated files are rejected by
the converter without panicking. Satellite/asteroid/spacecraft targets are not
part of the `Body` API; the converter rejects target IDs outside the DE
planet/barycentre/Moon/Sun set.

## 2. Fetching and converting

```bash
# Download into a scratch directory (default /tmp/octant-jpl-ephemeris).
scripts/fetch-jpl-ephemeris.sh --dest /tmp/jpl-kernels --de440s

# Convert one kernel.
cargo xtask jpl convert --raw /tmp/jpl-kernels/de440s.bsp --out /tmp/jpl-out/de440s.octant

# DE441: pass both parts to one output; records are merged per (target, center).
scripts/fetch-jpl-ephemeris.sh --dest /tmp/jpl-kernels --de441
cargo xtask jpl convert \
  --raw /tmp/jpl-kernels/de441_part-1.bsp /tmp/jpl-kernels/de441_part-2.bsp \
  --out /tmp/jpl-out/de441.octant
```

`--raw` accepts one or more SPK files **or directories** (all `*.bsp` files in
sorted order); it may be repeated. `--out` is the single output container.

### Multi-part and multi-input merging

The converter groups all segments by `(target, center)`. Inputs are processed
in command-line order and, like SPICE kernel precedence, a **later** input
supersedes any earlier record whose interval overlaps it (including an
identical interval); adjacent records (`old.end == new.start`) are both kept.
Segments within one SPK file keep SPICE segment order, so the latest segment
wins. Records left after merging are sorted by start epoch and must be
non-overlapping; otherwise conversion fails. The merged group becomes one
`OCTCHEB1` bank with one record list, so DE441 part-1 + part-2 is a single
self-contained `.octant` and the runtime needs only one file. The 32-day
overlap of the official DE441 parts lies on the common 4-day record grid, so
trimming earlier records leaves a continuous non-overlapping series. The
converter's synthetic tests cover later-wins and adjacency; the official
DE441 headers were inspected for both parts, but the full 3.3 GB conversion
was not run as part of the repository tests.

The converter is deterministic for the same input bytes and argument order.
It writes one summary section per merged `(target, center)` pair. Source file
names, byte counts and SHA-256 digests, plus per-section target/center/record
counts, are stored in the container metadata JSON (not required to read the
ephemeris, but available through `Container::metadata()`).

### Fetch script checks

NAIF publishes the kernels without per-file SHA-256 values alongside them, so
`scripts/fetch-jpl-ephemeris.sh`:

1. queries the server `Content-Length` and requires the downloaded byte count
   to match it exactly;
2. computes SHA-256 locally and stores `<file>.sha256` plus
   `<dest>/SHA256SUMS.jpl`;
3. reuses a cached file only if its size and saved digest still match.

Nothing is written into the repository and no large binary is committed.

## 3. Container format (`format_version = 3`, `term_schema = 7`)

A JPL container keeps the existing 128-byte header and 112-byte section record
with `format_version = 3`, `theory_id = 12` (`JPL_DE`). Each section points to
one `OCTCHEB1` bank for one `(target, center)` pair. The complete byte-level
specification is in [`container.md`](container.md#8-term-schema-7--chebyshev-bank).

Section fields used by schema 7:

| Field | Value |
|---|---|
| `body_id` | canonical Octant body id of the target (1…12; see below) |
| `frame` | `5` = ICRF/J2000 equatorial (`Frame::IcrfEquatorialJ2000`) |
| `coordinate_system` | `1` = XYZ (one section stores the full 3-vector) |
| `units` | `3` = km + rad (`Units::KmRad`; angles unused) |
| `time_scale` | `1` = TDB |
| `kind` | `4` = Chebyshev (`SeriesKind::Chebyshev`) |
| `term_schema` | `7` = Chebyshev bank |
| `alpha`, `coordinate` | `0`, `1` |
| `term_size` | `0` |
| `term_count` | number of Chebyshev records in the bank |
| `term_offset` / `term_len` | 64-byte-aligned bank offset / length |
| `time_unit` | `3` = TDB seconds past J2000 (`TimeUnit::TdbSecond`) |
| `bank_mode` | `4` = Chebyshev (`BankMode::Chebyshev`) |
| `series_id` | 0,1,… per body (one bank per target/center after merging) |
| extension `arg_*`, `coef_*`, calibration, period | all zero/empty |

Bank (`OCTCHEB1`, `bank_version = 1`) layout:

* fixed 192-byte header: magic, revision, `target`/`center` NAIF IDs (i32),
  record count, 64-aligned offset/length of the 64-byte descriptor table,
  bank length; reserved bytes zero;
* descriptor `i` (64 bytes): `midpoint_sec`, `radius_sec` (`f64`, TDB seconds
  past J2000), bank-relative 64-aligned offsets of the position and optional
  stored velocity coefficient planes, coefficient counts per component, and
  zero reserved tail;
* coefficient planes in record order, each 64-byte aligned: position
  `x[0..k], y[0..k], z[0..k]` in km; optional stored velocity has the same
  layout in km/s. When no velocity plane is present, velocity is the analytic
  derivative of the position polynomial divided by `radius_sec`;
* zero padding to 64 bytes; no gaps other than such zero padding.

Validation of untrusted bytes rejects wrong magic/revision/header flags,
misaligned bank/descriptor/plane offsets, out-of-bounds or overlapping planes,
non-zero reserved fields or padding, non-positive radius, non-finite midpoints
or coefficients, unsorted/overlapping records, inconsistent coefficient counts
and a section validity window that disagrees with the first/last record bounds.
All arithmetic is checked; the parser uses no new `unsafe` code (coefficient
planes use the existing audited `F64Array::as_slice` helper with scalar
fallback).

Record intervals are `[midpoint - radius, midpoint + radius]` in TDB seconds
past J2000; records are sorted and non-overlapping. At a shared endpoint the
earlier record is selected. The evaluation variable for record `i` is
`x = (et - midpoint_i) / radius_i` and positions/velocities use Clenshaw
recurrences for `T_k(x)` and `U_{k-1}(x)`.

## 4. Public API (`octant-jpl`, re-exported as `octant::jpl`)

```rust
use octant_core::{JulianDate, Tdb};
use octant_jpl::{Body, Ephemeris, File};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let file = File::open_from_env()?;        // OCTANT_JPL_FILE or OCTANT_DATA_DIR/jpl_de.octant
    let ephem = file.ephemeris()?;

    // Geometric barycentric (SSB-relative) state, ICRF/J2000 equatorial.
    let earth = ephem.state(Body::Earth, JulianDate::<Tdb>::J2000)?; // AU, AU/day
    let moon_geo = ephem.state_geo(Body::Moon, JulianDate::<Tdb>::J2000)?; // Moon - Earth
    let mars_helio = ephem.state_helio(Body::Mars, JulianDate::<Tdb>::J2000)?; // Mars - Sun

    // Full precision TDB seconds past J2000; km and km/s variants.
    let et = 0.0;
    let mercury_km = ephem.state_km_et(Body::Mercury, et)?;

    // Batch output into a caller-provided slice (validated before writing).
    let dates = [JulianDate::<Tdb>::J2000];
    let mut out = [mercury_km; 1];
    ephem.state_batch(Body::Mercury, &dates, &mut out)?;
    let _ = (earth, moon_geo, mars_helio);
    Ok(())
}
```

To use another converted container (for example DE440 instead of DE441), set
`OCTANT_DATA_DIR` to its directory and either name it `jpl_de.octant` or set
`OCTANT_JPL_FILE` to a path **inside** that root. An explicit
`OCTANT_JPL_FILE` without `OCTANT_DATA_DIR` returns
`LoadError::DataDirRequiredForExplicitPath`; escapes/symlinks follow the same
security contract as the other loaders. For parsing bytes directly without
`std`, use `Ephemeris::from_bytes(&[u8])` or `Ephemeris::from_store`.

### Bodies

`Body` has planets `Mercury`, `Venus`, `Earth`, `Moon`, `Mars`, `Jupiter`,
`Saturn`, `Uranus`, `Neptune`, `Pluto`, `Sun`, `Emb`, and explicit
`*Barycenter` variants for Mercury…Pluto.

| Body variant | Derivation (barycentric state) |
|---|---|
| `MercuryBarycenter` … `PlutoBarycenter` | direct segment `1`…`9` relative to SSB (`center = 0`) |
| `Mercury`, `Venus`, `Mars` | planet segment `199`/`299`/`499` relative to its barycentre `1`/`2`/`4`, plus the barycentric segment; if the planet segment is absent, the barycentre is used |
| `Jupiter`, `Saturn`, `Uranus`, `Neptune`, `Pluto` | planet segment `599`…`999` relative to its barycentre when present, otherwise the barycentre segment (DE440s has only the barycentres) |
| `Emb` | direct segment `3` relative to SSB |
| `Earth` | `399` relative to `3` (Earth − EMB) + EMB relative to SSB |
| `Moon` | `301` relative to `3` (Moon − EMB) + EMB relative to SSB |
| `Sun` | direct segment `10` relative to SSB |

`state_helio(body)` is `barycentric(body) - barycentric(Sun)`;
`state_geo(body)` is `barycentric(body) - barycentric(Earth)` (`Earth` and
`Sun` give exactly zero in their own frame). Missing required segments return
`EvalError::MissingSegment { target, center, body_id }`.

**Important:** DE kernels represent the giant planets and Pluto by their
**barycentres**; the WGS/planet-centre offset can be tens to thousands of km
(observed vs Horizons planet-centre states at J2000: Jupiter ~44 km, Saturn
~234 km, Uranus ~261 km, Neptune ~95 km, Pluto ~1754 km from Charon). Use
`Body::Jupiter` etc. knowing it resolves to the stored barycentre when no
planet segment exists; compare against Horizons barycentre targets `5`…`9`,
not planet targets `599`…`999`. Mercury, Venus, Mars and Earth have dedicated
planet-relative segments in DE440s (`199`, `299`, `399`; `499` is not in
DE440s, so Mars also falls back to its barycentre).

### Units, frame, time, validity

* Input is `JulianDate<Tdb>`; conversion is
  `et = (JD - 2451545.0) * 86_400` TDB seconds. That expression loses about
  30 µs at JD ~2.45e6 (≈1 m at 30 km/s). `state_et`, `state_km_et`,
  `state_helio_et`, `state_geo_et` accept TDB seconds past J2000 directly for
  full precision.
* `state*` returns AU and AU/day; `*_km*` returns km and km/s. Constants:
  `1 au = 149 597 870.7 km`, `1 day = 86 400 s` (`octant_core::AU_KM`).
* All states are **geometric, ICRF/J2000 equatorial** (`Frame::IcrfEquatorialJ2000`).
  There is no light-time, aberration, nutation, precession or TT/UTC conversion.
  The analytical Octant theories (VSOP87, ELP2000, planetary) use ecliptic
  axes; rotate by the J2000 obliquity before comparing them.
* `validity()` returns the union hull of all bank coverages in JD; `coverage(body)`
  returns the intersection of the required segments for one body (barycentric
  coverage); `segments()` iterates `SegmentInfo` (body, series, target, center,
  records, start/end JD).
* There is **no extrapolation**: outside coverage the result is
  `EvalError::OutOfRange { body_id, start_jd, end_jd, jd }`. Batch methods
  (`state_batch`, `states_into`, `state_helio_batch`, `state_geo_batch`)
  validate output length and every epoch before writing the first slot.
* The batch output is written in place; evaluation uses no allocation and no
  `libm` (only `+ - * /` arithmetic), so `octant-jpl` builds and evaluates on
  `no_std` targets with default features disabled.

## 5. Accuracy and verification

The Chebyshev evaluation is the exact SPICE Type-2/3 algorithm applied to the
stored `f64` coefficients; conversion copies every coefficient bit-for-bit
(no fitting, rounding, or truncation). Remaining differences against SPICE are
only the time conversion (10 ns-level in `*_et`) and floating-point operation
order.

A real `de440s.bsp` was downloaded from NAIF, converted to a 40 340 736-byte
container (14 sections, 109 602 records, SHA-256
`8a77b3b9f0e44dc0bb8af4e83c2f5dcf04784f0d213e2ecae212f8ef9730162e` for the
locally produced file) and compared with JPL Horizons geometric ICRF states
(Horizons currently serves DE441; positions in AU, velocities in AU/day):

* J2000 and 2025-01-01 00:00 TDB, 12 bodies (`Mercury`…`Pluto` barycentres,
  Earth, Moon, Sun, EMB);
* observed worst position difference: **0.454 m at J2000** and **2.00 m at
  2025** (Moon; other bodies ≤0.2 m at 2025 and ≤0.006 m at J2000); worst
  velocity difference ≤0.005 mm/s. This is dominated by DE440s vs DE441
  fit/model differences, not evaluator error.
* Geocentric Moon distance at J2000 ≈0.00257 au and heliocentric Earth
  distance ≈1 au sanity checks pass; scalar and batch evaluations are
  bit-identical.

The optional test is `crates/octant-jpl/tests/real_de440s.rs`:

```bash
OCTANT_JPL_DE440S=/tmp/jpl-out/de440s.octant \
  cargo test -p octant-jpl --test real_de440s --locked -- --nocapture
```

Without `OCTANT_JPL_DE440S` it prints a skip and passes, so CI needs no
fetch-only data. All other tests use synthetic SPK/container fixtures.

## 6. Feature flags (`octant-jpl` / facade)

`octant-jpl` features: `std` (default), `mmap` (default), `copy-fallback`
(off). The facade `octant` exposes optional feature `jpl` (off by default),
which re-exports `pub use octant_jpl as jpl;`; `octant`'s `std`, `mmap`,
`copy-fallback` propagate to `octant-jpl?/…`.

```toml
octant = { version = "0.1", default-features = false, features = ["jpl"] }
# with std + mmap:
octant = { version = "0.1", features = ["jpl"] }
```

## 7. Limitations and decisions

* **No runtime multi-file API.** DE441 parts are merged by the converter into
  one bank per `(target, center)`, so `Ephemeris` opens one container. This
  keeps the `File::open_from_env` environment semantics identical to the
  other theories; if separate containers must be used, evaluate them
  separately (later inputs' precedence is a conversion-time decision).
* **Converter memory.** `xtask jpl convert` reads each SPK into memory and
  accumulates merged records before writing; the full DE441 (3.3 GB of SPK)
  needs several GB of RAM and was not converted end-to-end in tests. `de440s`
  (31 MiB) was converted and verified.
* Only SPK data types 2 and 3, frame 1, and planetary/lunar/barycentre targets
  are supported. DE-specific files with satellite segments cannot be
  represented beyond the supported bodies and are rejected.
* One section stores all three XYZ components (schema 7 is vector-oriented);
  `Section::coordinate` is fixed to `1`.
* Sections of one body must share frame, units, time scale and validity window
  (generic section invariant); the converter merges all records of a
  `(target, center)` pair so a body normally has one bank and one window.
* The source SPK and the converted `.octant` are not committed or
  redistributed; NAIF terms for the kernels apply to the downloaded files.
* Date validity windows are those of the records, not calendar years invented
  by the crate: e.g. DE440s starts at JD 2396752.5 and ends at JD 2506352.5.
