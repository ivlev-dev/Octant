# JPL numerical ephemerides (`octant-spk` + `octant-jpl`)

Octant provides two crates for numerical JPL DE / SPK ephemerides in the
universal v5 `.octant` container (chunked SHA-256 integrity):

- **`octant-spk`** — a generic, `#![no_std]`-capable reader and evaluator for
  numerical `OCTNUM4` banks (v5 container): arbitrary `Target(i32)`/`Center(i32)` graph
  resolution (forward and reverse edges, priorities, intervals), all seven
  numeric encodings, batch evaluation and SIMD Chebyshev kernels. It does not
  know about DE bodies or AU units.
- **`octant-jpl`** — the DE-specific facade over `octant-spk`: the `Body` enum
  (Mercury…Pluto, Earth, Moon, Sun, EMB and explicit `*Barycenter` variants),
  AU/AU-day and km/km-s states, heliocentric/geocentric helpers, coverage,
  segments and the `File` loader. The `octant` facade re-exports both crates as
  optional features `spk` and `jpl` (both off by default:
  `features = ["jpl"]` pulls in `octant-spk`).

The kernels are **not bundled** with any crate or release archive. Download
them from NAIF into a scratch directory and convert locally to a v5 container;
existing v4 compact containers can be rewrapped losslessly with `rewrap-v5`.
The converted containers are also not committed. Nothing in this document
changes the redistribution terms of the kernels; see [`licenses.md`](licenses.md)
and `NOTICE`.

## 1. Supported kernels and SPK types

The streaming converter `cargo xtask spk convert` (alias `cargo xtask jpl
convert`) supports little- and big-endian DAF/SPK files (`DAF/SPK`, `ND=2`,
`NI=6`), mixed types in one kernel, and these segment types:

| SPK type | Meaning | Container encoding (`octant-data`) |
|---:|---|---|
| 1, 21 | modified divided differences (MDA) | 5 `MDA` |
| 2, 3 | Chebyshev position (type 2) / position+velocity (type 3) | 1 `ChebUniformFixed` |
| 5 | two-body Kepler propagation | 6 `Kepler` |
| 8, 9, 12, 13 | Lagrange / Hermite tabular histories | 4 `Tabular` |
| 14 | descriptor-selected Chebyshev records | 2 `ChebTable` |
| 15 | precessing conic elements | 7 `Elements` (17 parameters) |
| 17 | equinoctial elements | 7 `Elements` (12 parameters) |
| 18 | subtype 0: split Hermite; subtype 1: Lagrange SPKR18 window | 4 `Tabular` |
| 19 | expanded into separate banks: subtype 0 split Hermite; subtype 1 Lagrange, subtype 2 Hermite with SPKR19 window | 4 `Tabular` |
| 20 | velocity-only Chebyshev | 3 `ChebVelocity` |

Types **4, 6, 7, 10 (TLE/SGP4), 16 and unknown** are rejected with a typed
`UnsupportedSpkType` error (`spk_type`, target, center). Type 19 segments are
expanded by the converter into separate sections/banks. `octant-spk` decodes
every container encoding 1..7; encoding 7 (elements) needs `sin`/`cos`/`sqrt`/
`cbrt`, available with `std` or the `libm` feature (otherwise
`EvalError::UnsupportedEncoding { encoding: 7 }`); encodings 1..6 evaluate
without `libm`.

Typical NAIF `spk/planets/` kernels (all SPK type 2 unless noted):

| Kernel | SPK bytes | Coverage (TDB) | Notes |
|---|---:|---|---|
| `de440s.bsp` | 32 726 016 | 1550–2650 | compact recommended |
| `de440.bsp` | 119 799 808 | 1550–2650 | full precision |
| `de441_part-1.bsp` + `de441_part-2.bsp` | 1 651 119 104 + 1 656 830 976 | −13200…+17191 | long span, parts overlap by 32 days and are merged |
| `de442s.bsp` / `de442.bsp` | 32 701 440 / 119 771 136 | 1550–2650 | DE440 with updated Uranus |
| `de430.bsp` | 119 741 440 | 1550–2650 | older |
| `de432s.bsp` | 10 895 360 | 1550–2650 | earlier compact |
| `de435`, `de438`, `de431_part-1/2`, `a_old_versions/de405…de423` | — | — | supported by the converter; not fetched by default |

`de440t` was not present at the NAIF `spk/planets/` URL when checked (HTTP 404).
The fetch script supports `--de440s`, `--de440`, `--de441`, `--de442s`,
`--de442`, `--de430`, `--de432s`, `--de435`, `--de438`, `--de431`, older
`a_old_versions` kernels (`de405`, `de405s`, `de406s`, `de410`, `de410s`,
`de414`, `de418`, `de421`, `de423`), category groups `--satellites`
(`sat393_daphnis`, `sat480`, `mar099s`, `jup349`), `--asteroids`
(`codes_300ast_20100725`), `--comets` (`siding_spring_s46`,
`c2013a1_s105_merged`, `ison`), `--spacecraft` (`juno_pred_orbit`),
individual `--kernel NAME`, and `--all` (DE440s/DE440/DE441/DE442s/DE442 plus
the representative satellite/asteroid/comet/spacecraft kernels).

## 2. Fetching and converting

```bash
# Download into a scratch directory (default /tmp/octant-jpl-ephemeris).
scripts/fetch-jpl-ephemeris.sh --dest /tmp/jpl-kernels --de440s

# Convert one or more SPK files/directories.
cargo xtask spk convert --raw /tmp/jpl-kernels/de440s.bsp --out /tmp/jpl-out/de440s.octant

# DE441: pass both parts to one conversion (merged into one container).
cargo xtask spk convert \
  --raw /tmp/jpl-kernels/de441_part-1.bsp /tmp/jpl-kernels/de441_part-2.bsp \
  --out /tmp/jpl-out/de441.octant

# Losslessly rewrap an existing v4 `.octant` container to v5 (streaming;
# verifies the old v4 payload SHA-256, copies content byte-for-byte):
cargo xtask spk rewrap-v5 --in /tmp/jpl-out-v4/de441.octant --out /tmp/jpl-out/de441.octant

# Full download + conversion helper (defaults ~/.cache/jpl-kernels and ~/.cache/jpl-converted):
scripts/convert-jpl-ephemeris.sh --de440s --de440 --de441

# Inspect SPK inputs or a converted container:
cargo xtask spk inspect /tmp/jpl-kernels/de440s.bsp
cargo xtask spk dump /tmp/jpl-out/de440s.octant
```

`--raw` accepts one or more SPK files **or directories** (all `*.bsp` files in
sorted order) and is repeatable. `--out` is the single output container.
`--fixed-frame SPEC` defines user fixed frames (repeatable); the syntax is
`ID:identity`, `ID:rotx:ARCSEC`, `ID:roty:ARCSEC` or `ID:rotz:ARCSEC`.
`--skip-unsupported-frames` skips dynamic/unknown-frame segments instead of
failing; skipped segments are recorded in metadata.

### Fetch script checks

NAIF publishes no per-file checksum table next to the kernels, so
`scripts/fetch-jpl-ephemeris.sh`:

1. queries the server `Content-Length` and requires the downloaded byte count
   to match exactly;
2. resumes interrupted downloads with `curl -C -` using `<file>.part`;
3. computes SHA-256 locally and writes `<file>.sha256` and
   `<dest>/SHA256SUMS.jpl`;
4. reuses a cached file only when its size matches and its saved digest still
   matches; complete cached files without a digest get one recorded.

Nothing is written into the repository and no large binary is committed.

### Streaming converter

`xtask spk convert` is a streaming converter, not a whole-file in-memory
loader:

- Pass 1 mmaps each input read-only and reads the DAF summary directory to plan
  segments; pass 2 reads the forced coefficients/records from the same mapping.
- Banks are merged by `(target, center)` (compatible layouts/uniform grids) in a
  `BTreeMap` (O(n log n)); later inputs have higher priority on overlaps and
  segment order within a kernel is respected. Half-open record intervals are
  used; adjacent boundaries are kept. DE441 part-1 + part-2's 32-day overlap is
  cut cleanly on the 4-day grid.
- Output is written sequentially to a temporary file with incremental SHA-256
  and atomically renamed. RAM is O(banks + small buffers), independent of the
  input size. Input SHA-256 digests are computed in background scoped threads
  concurrently with parsing/planning. The streaming `PayloadWriter` formats
  content into 4 MiB staging buffers while a dedicated worker writes them and
  hashes every 4 MiB chunk in one pass (no extra pass), then appends the chunk
  table, zero padding and the domain-separated root digest. SHA-256 uses the
  pinned `sha2 = "=0.10.9"` with runtime SHA-NI (~1 409 MB/s on the development
  host). The DE441 v5 container keeps the 3 130 220 992 B content (16 sections)
  and adds 747 chunks × 32 B + padding = **3 130 244 928 B** (+23 936 B; v4
  compact content versus 3 374 421 632 B in the earlier 64-byte-padded layout).
  With SHA-NI and chunking, `spk convert` measures 0.129 s for DE440s
  (5.35×), 0.290 s for DE440 (6.32×) and 6.318 s for DE441 (7.03×; output
  byte-identical across repetitions and deterministic) at MaxRSS
  ~3.26 GB including mapped input pages. `rewrap-v5` (verifies the old v4
  payload SHA-256, copies content, writes v5 table/root) takes 0.02–0.14 s for
  planetary-sized analytical files, 0.08 s `de440s`, 0.44 s `de440`, 1.9 s
  `sat441`, 3.6 s `jup365`, 9.04 s `de441`, with RSS ~7.6 MB. Rewrapped
  provenance metadata may still contain the old informational `format_version`
  string; the evaluator never reads it. See Y2 in
  [`benchmarks.md`](benchmarks.md#y2--container-v5-chunked-sha-256-and-sha-ni-converter-current).
- Each output section gets `series_id = 0, 1, …` per `(body_id, target, center)`
  (this is how e.g. a comet with 36 149 SPK segments becomes 3 banks).
- Source names, byte counts, SHA-256 digests, `skipped` segments, original
  SPK types and frames, counts and offsets are stored in the container metadata
  JSON (§3 of [`container.md`](container.md#6-metadata-and-converter-provenance)).

### Frames and rotations

The runtime numerical frame is the canonical **ICRF/J2000 equatorial**
(`frame_scheme = 0`, `frame_id = 5`). The converter accepts inertial/fixed
input frames and rotates coefficients/states at conversion time:

| NAIF frame | Handling |
|---|---|
| `1` (J2000/ICRF) | identity |
| `17` (ECLIPJ2000) | rotation about X by `84 381.448″` (J2000 obliquity) |
| `1 900 017` (ECLIPJ2000_DE405) | rotation about X by `84 381.412″` |
| user `--fixed-frame ID:…` | identity or X/Y/Z rotation in arcseconds |
| dynamic/body-fixed (`10014`, `10081`, `-76000`, …) | typed `UnsupportedDynamicFrame { target, center, frame_id }`; skip with `--skip-unsupported-frames` |
| MDA (types 1/21) with non-identity rotation | `UnsupportedFrameRotation` |
| type 17 elements with non-identity rotation | pole RA/Dec vector is rotated and re-encoded |

The original frame is preserved in metadata (`original_frame`/`original_frames`).
The converter does not silently relabel an unsupported frame.

## 3. Container layout for numerical data

See [`container.md`](container.md#4-numerical-bank-octnum4-bank_kind--2) for the
byte-level `OCTNUM4` specification. Summary:

- `format_version = 5`, `term_schema = 8`, `theory_id = 12`, 128-byte header
  and sections, required `CHUNKED_SHA256` header flag bit 2, `chunk_table_offset`
  at bytes `120..128`, chunk table/root in `payload_sha256`; bank bytes are
  unchanged from v4 (`OCTNUM4`, `bank_version = 4`),
  `bank_kind = 2`, `kind` 4..8 depending on the encoding, `coordinate_system = 1`
  (XYZ), `coordinate = 1` (full state vector), `units = 3` (km + rad),
  `time_scale = 1` (TDB), `time_unit = 3` (TDB seconds past J2000), `alpha = 0`,
  `bank_mode = encoding` (1..7), optional extension fields all zero.
- A section key includes `body_id`, `target: i32`, `center: i32`,
  `frame_scheme`, `frame_id`, `coordinate`, `series_id: u32`, `alpha`.
  `body_id` is canonical `1..=12` when known, or `0` for a generic NAIF target
  (satellites, asteroids, comets, spacecraft); the `body_id` alias flag is set
  only for canonical bodies.
- Multiple banks may share a `(target, center)` pair (different `series_id`,
  priorities or partly overlapping windows). Bank selection prefers the section
  `preferred` flag, then higher numeric-bank `priority`, then higher
  `series_id`. The optional `OCTIDX1` container index (`header flags` bit 1)
  provides interval lookup for pairs with many banks (e.g. tens of thousands of
  small banks); without it the reader falls back to scanning/searches.
- Fixed coefficient records of encodings 1/3/5 use compact exact-payload
  strides (8-byte aligned, no per-record padding); legacy 64-byte-padded
  strides with zero tails remain accepted. Region starts and planes stay
  64-byte aligned.
- The banks are zero-copy over the container bytes (slice, `DataStore` or mmap);
  optional `copy-fallback` copies the file instead.

## 4. Public API (`octant-spk`, `octant-jpl`, `octant::spk`/`octant::jpl`)

### Generic numerical reader (`octant-spk`)

```rust
use octant_core::{JulianDate, Tdb};
use octant_spk::{Center, Ephemeris, Query, Target, Workspace};

let bytes = std::fs::read("de440s.octant")?;
let ephem = Ephemeris::from_bytes(&bytes)?; // validates + verifies payload
let earth = ephem.state_au(Target(399), Center(0), JulianDate::<Tdb>::J2000)?;
let km = ephem.state_km_et(Target(399), Center(0), 0.0)?;

let mut out = [km; 4];
let ets = [0.0, 86_400.0, 2.0 * 86_400.0, 3.0 * 86_400.0];
ephem.state_km_et_batch(Target(399), Center(0), &ets, &mut out)?;

let queries = [Query::new(Target(399), Center(0), JulianDate::<Tdb>::J2000)];
let mut many = [km; 1];
ephem.states_many(&queries, &mut many)?;
```

Main items:

| item | meaning |
|---|---|
| `Target(i32)`, `Center(i32)`, `SSB` | NAIF target/center newtypes; `SSB = Center(0)` |
| `Ephemeris::{from_bytes, from_bytes_with_verify, from_store, from_store_with_verify, from_verified_bytes}` | parse/validate (payload verification on `from_bytes`/`from_store`) |
| `state_km`, `state_km_et`, `state_au`, `state_au_et` (+ `_with` Workspace variants) | geometric state in km/km-s or AU/AU-day at `JulianDate<Tdb>` or TDB seconds past J2000 (`et`) |
| `state_batch`, `state_et_batch`, `state_km_batch`, `state_km_et_batch` (+ `_with`) | batch into caller slice; all lengths, times and paths validated before writing |
| `states_many`, `states_many_et`, `states_many_km`, `states_many_km_et` | arbitrary `Query`/`QueryEt` batches (vectorized over groups of four equal pairs) |
| `coverage(target, center)`, `validity()`, `segments()`, `segment_count()` | coverage of one pair, overall hull, `SegmentInfo` iterator |
| `path`, `path_et`, `paths` (only `std`) | resolved graph path (`PathStep`: edges, reversed flag, `section_index`, priority, series) and all distinct edges |
| `Workspace` | caller-owned scratch caching resolved path topology/`FastPathCache`, tabular and MDA brackets, Hermite plan/Newton coefficients and parsed MDA records; `Copy` and allocation-free (~3–4 KB larger than before) |
| `EvalError` | `Container(DataError)`, `MissingSegment { target, center }`, `OutOfRange { target, center, start_jd, end_jd, jd }`, `UnsupportedFrame { frame_scheme, frame_id }`, `NonFiniteTime`, `LengthMismatch { expected, found }`, `UnsupportedEncoding { encoding }`, `InvalidRecord` |

Graph resolution is generic and arbitrary-depth: banks are directed edges
`(target, center)` and the resolver walks them in either direction (reverse
traversal subtracts the state), supports negative ids, detects cycles, prefers
the `preferred` flag, then priority, then `series_id`, and returns
`MissingSegment` when no chain connects the requested pair. A `(target, center)`
pair with a direct bank still resolves in one step. Coverage windows come from
section validity; there is **no extrapolation** — outside coverage or a
required bank's window the result is `OutOfRange`.

`octant-spk` has `#![forbid(unsafe_code)]`; its SIMD Chebyshev kernels live in
`octant-series` (audited `sincos/x86.rs` + the new `sincos/chebyshev.rs`, which
has no `unsafe` blocks).

### JPL DE facade (`octant-jpl`)

```rust
use octant_core::{JulianDate, Tdb};
use octant_jpl::{Body, Ephemeris, File};

let file = File::open_from_env()?; // OCTANT_SPK_FILE, then OCTANT_JPL_FILE, then OCTANT_DATA_DIR/jpl_de.octant
let ephem = file.ephemeris()?;

let earth = ephem.state(Body::Earth, JulianDate::<Tdb>::J2000)?;      // AU, AU/day
let moon_geo = ephem.state_geo(Body::Moon, JulianDate::<Tdb>::J2000)?; // Moon - Earth
let mars_helio = ephem.state_helio(Body::Mars, JulianDate::<Tdb>::J2000)?; // Mars - Sun
let mercury_km = ephem.state_km_et(Body::Mercury, 0.0)?;              // km, km/s

let dates = [JulianDate::<Tdb>::J2000];
let mut out = [mercury_km; 1];
ephem.state_batch(Body::Mercury, &dates, &mut out)?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

`octant-jpl::Ephemeris` API: `state`, `state_et`, `state_km`, `state_km_et`,
`state_helio`, `state_helio_et`, `state_helio_km`, `state_helio_km_et`,
`state_geo`, `state_geo_et`, `state_geo_km`, `state_geo_km_et`, batch forms
`state_batch`, `states_into` (alias), `state_helio_batch`, `state_geo_batch`,
`states_many`, `states_many_et`; metadata `coverage(body)`, `validity()`,
`segments()`, `segment_count()`, `container()`, `spk()`,
`payload_verified()`, `verify_payload()`. `Body` variants:
`Mercury`, `Venus`, `Earth`, `Moon`, `Mars`, `Jupiter`, `Saturn`, `Uranus`,
`Neptune`, `Pluto`, `Sun`, `Emb`, and explicit `MercuryBarycenter` …
`PlutoBarycenter`. `EvalError` is non-exhaustive: `Container(DataError)`,
`UnsupportedBody { body_id }`, `MissingSegment { target, center, body_id }`,
`OutOfRange { body_id, start_jd, end_jd, jd }`, `UnsupportedFrame { frame_scheme,
frame_id }`, `UnsupportedEncoding { encoding }`, `NonFiniteTime`,
`LengthMismatch { expected, found }`, `InvalidRecord`.

### Bodies and derivation

| Body variant | Derivation (barycentric state) |
|---|---|
| `*Barycenter` (`MercuryBarycenter`…`PlutoBarycenter`) | direct segment `1`…`9` relative to SSB (`center = 0`) |
| `Mercury`, `Venus`, `Mars` | planet segment `199`/`299`/`499` relative to its barycentre `1`/`2`/`4` when present, plus the barycentric segment; otherwise the barycentre |
| `Jupiter`, `Saturn`, `Uranus`, `Neptune`, `Pluto` | planet segment `599`…`999` relative to its barycentre when present, otherwise the barycentre (DE kernels usually store only barycentres) |
| `Emb` | direct segment `3` relative to SSB |
| `Earth` | `399` relative to `3` (Earth − EMB) + EMB relative to SSB |
| `Moon` | `301` relative to `3` (Moon − EMB) + EMB relative to SSB |
| `Sun` | direct segment `10` relative to SSB |

`state_helio(body)` is `barycentric(body) - barycentric(Sun)`;
`state_geo(body)` is `barycentric(body) - barycentric(Earth)` (`Sun` and `Earth`
return exactly zero in their own frame). Missing required segments return
`EvalError::MissingSegment`. Giant planets and Pluto are represented by
**barycentres** in DE kernels: the planet-centre offset can reach tens to
thousands of km (JPL Horizons planet-centre differences at J2000: Jupiter
~44 km, Saturn ~234 km, Uranus ~261 km, Neptune ~95 km, Pluto ~1754 km from
Charon). Use `Body::Jupiter` etc. knowing this, or select the explicit
barycentre variants; compare against Horizons barycentre targets `5`…`9` when
no planet segment exists. `Body::Mars` in DE440s falls back to barycentre `4`
because `499` is absent there; Earth `399`/Moon `301`/Mercury `199`/Venus `299`
have dedicated segments.

### Units, frame, time, validity

- Input time is `JulianDate<Tdb>` or TDB seconds past J2000 (`et`); conversion
  is `et = (JD - 2451545.0) * 86_400`, which loses about 30 µs at JD ~2.45e6
  (~1 m at 30 km/s). Use the `_et` variants for full precision.
- `state*` returns AU and AU/day; `*_km*` returns km and km/s. Constants:
  `1 au = 149 597 870.7 km`, `1 day = 86 400 s` (`octant_core::AU_KM`).
- All states are **geometric, ICRF/J2000 equatorial** (`Frame::IcrfEquatorialJ2000`).
  No light-time, aberration, nutation, precession or TT/UTC conversion. The
  analytical theories use ecliptic axes; rotate by the J2000 obliquity before
  comparing.
- `validity()` is the union hull of all bank windows in JD; `coverage(body)` is
  the intersection of the required segments for that body (or the planet pair +
  barycentre when a planet segment exists); `segments()` iterates `SegmentInfo`
  (section index, body id, target, center, encoding, priority, series, records,
  start/end JD, preferred flag).
- There is **no extrapolation**: outside coverage returns
  `EvalError::OutOfRange`. Batch methods validate output length and every epoch
  before writing the first slot (atomic failure).

### Loaders and environment

`octant_spk::File` / `octant_jpl::File`:

- `OCTANT_SPK_FILE` (checked first), then `OCTANT_JPL_FILE`, then
  `OCTANT_DATA_DIR/jpl_de.octant`. `OCTANT_JPL_FILE` remains a compatibility
  alias.
- Explicit paths are confined to the canonical `OCTANT_DATA_DIR` root; without
  `OCTANT_DATA_DIR` an explicit variable returns
  `LoadError::DataDirRequiredForExplicitPath`; escapes/symlinks return
  `PathNotAllowed`/`SymlinkNotAllowed`.
- The numerical loader uses `DataRoot::new_numeric`, whose default size limit is
  **16 GiB** (`DEFAULT_MAX_FILE_SIZE_NUMERIC`; the analytical loaders keep the
  128 MiB `DEFAULT_MAX_FILE_SIZE`). `OCTANT_MAX_FILE_SIZE` (bytes) overrides
  the limit for both.
- Default `open*`/`open_from_env` verify the chunked payload tree
  (`Verify::Payload`: every chunk digest and root); `*_with_verify(Verify::HeaderOnly)` skips only the digest
  (structural validation, path confinement and mmap/stat checks remain) and
  leaves `verify_payload()` for a later check. `File::ephemeris()` parses and
  validates once (`Ephemeris::from_container`) and caches the successful `Ok`
  outcome in a `OnceLock` (a parse error from this path is not cached; a cached
  `Err` is possible after `verify_payload()`), so `Payload` mode no longer
  parses the bytes twice; a repeated call at `Ok` reuses the digest and runs
  structural validation.
  `File::open` with `mmap` maps read-only; `copy-fallback` copies into memory.

### Features

`octant-spk` / `octant-jpl` features: default `std`, `mmap`, `simd`;
additional opt-in `copy-fallback`, `libm`, `force-scalar`, `parallel`
(`force-scalar` pins the portable path; `parallel` enables parallel structural
validation of large containers in `octant-data`). `simd` selects AVX2+FMA
four-date/four-query Chebyshev kernels from `octant-series` (with SSE4.1/scalar
fallbacks). The facade `octant` exposes `spk` and `jpl` features, off by
default.

## 5. Validation and security

`octant-data` validates both `OCTBANK4` and `OCTNUM4` banks before any
evaluation: v5 header (`format_version = 5`, `CHUNKED_SHA256` flag,
`chunk_table_offset`, chunk count/total length relation, zero trailing
padding), offsets and alignment, record strides
(compact exact-payload `f64`-aligned records for encodings 1/3/5, with legacy
64-byte-padded zero-tail strides still accepted), descriptor tables, time tags,
block indexes, auxiliary parameters, SoA planes,
finiteness of every `f64`, zero gaps/padding, section ordering and index blob
structure. Content ends at or before `chunk_table_offset`; `Verify::Payload`
recomputes every 4 MiB chunk digest and the domain-separated root (multi-chunk
payloads hash concurrently on rayon when `parallel` is enabled, with chunk
order and structural-error priority preserved). Numerical sections additionally require canonical frame, XYZ,
km/km-s, TDB seconds, `bank_mode = encoding`, `target != center` and zero
analytical extension fields. Parallel validation (`std` + `parallel`) applies
to containers ≥ 2 MiB with ≥ 2 sections, including numerical banks. When a
container has fewer sections than twice the worker count (a few very large
banks), large numeric record banks (≥ 1 MiB, more than one worker) are
additionally split into chunks within rayon
(`validate_record_payloads_parallel` / `validate_finite_region_parallel` for
`ChebUniformFixed`, `ChebVelocity`, `MDA` and SoA `Tabular`); small, sequential,
`no_std` and fuzz inputs stay on the allocation-free sequential path. A failure
reports the lowest failing byte offset as `CorruptSection`, deterministically
matching sequential priority. No new
`unsafe` sites were added: the crate inventory remains three files / five
`#[allow(unsafe_code)]` attributes (`octant-data/src/mmap.rs`,
`octant-data/src/container.rs`, `octant-series/src/sincos/x86.rs`); `xtask`
has one separate audited allow in `xtask/src/spk/mmap.rs` for mapping inputs.
The prevalidated index tokens added in Y3 live in safe code (`octant-series`:
`ValidatedTermIndices` is a private-field borrow created only by
`KernelSet::validate_term_indices`; `octant-planetary` stores one per section
for native little-endian planes and keeps checked byte paths for
unaligned/big-endian data). No `unsafe` or `allow` was added.
See [`../THREAT_MODEL.md`](../THREAT_MODEL.md).

## 6. Converted data and verification

Converted v5 JPL containers are kept in `~/.cache/jpl-converted-v5/` (not
committed: 15 files); their content and evaluated states are bit-for-bit
identical to the v4 compact set (`~/.cache/jpl-converted-compact/`, content
5 912 367 104 bytes) while each v5 file adds one 32-byte digest per 4 MiB chunk
plus alignment padding (DE441 +23 936 B for 747 chunks; 3 130 220 992 B content
→ 3 130 244 928 B). The earlier 64-byte-padded v4 outputs are kept for
comparison in `~/.cache/jpl-converted-v4pad/` (6 278 667 328 bytes). The
raw-kernel cache `~/.cache/jpl-kernels/` carries `SHA256SUMS.jpl` (17 lines:
one comment plus 16 SHA-256 entries). Compact fixed records (encodings 1/3/5,
exact payload stride) saved 366 300 224 bytes (~5.8%) across the set with
bit-identical coefficients and states. Representative content sizes (compact
layout; v5 adds the small chunk table per table below):

| Container | Bytes | Notes |
|---|---:|---|
| `de440s.octant` | 30 917 760 | SPK 32 726 016; 14 sections, type 2; v4-padded 33 328 640, former schema-7 ~40.3 MB |
| `de440.octant` | 113 315 648 | SPK 119 799 808 (padded 122 155 008) |
| `de441.octant` | 3 130 220 992 | two-part SPK (~3.3 GB), 16 sections (padded 3 374 421 632, −244 200 640 B) |
| `sat393_daphnis.octant` | 3 008 | small satellite kernel (elements banks, unchanged) |
| `sat480.octant` | 11 958 528 | satellite (padded 12 399 744) |
| `siding_spring_s46.octant` | 37 827 520 | comet (padded 37 959 488) |
| `c2013a1_s105_merged.octant` | 8 951 040 | 36 149 segments expanded into 3 banks (padded 9 738 880) |
| `ison.octant` | 62 592 | comet (padded 63 360) |
| `mar099s.octant` | 64 176 256 | satellite (padded 64 331 904) |
| `jup349.octant` | 91 778 816 | Jovian satellite (padded 101 767 936) |
| `codes_300ast_20100725.octant` | 61 630 208 | 300 sections, frame 1900017 → ICRF (unchanged) |
| `juno_pred_orbit.octant` | 33 792 192 | spacecraft (padded 34 256 128) |
| `sat415.octant` | 611 225 856 | satellite (padded 612 641 792) |
| `sat441.octant` | 658 084 096 | satellite |
| `jup365.octant` | 1 155 885 504 | Jovian satellite |

Total: 15 files, 5 912 367 104 content bytes compact (6 278 667 328 bytes
padded; −366 300 224 B, −5.834%; v5 adds chunk tables: DE441 3 130 244 928 B,
i.e. +23 936 B for 747 chunks; in the local cache, none shipped). Full
old→new table and per-kernel percentages are in
[`benchmarks.md`](benchmarks.md#x1--compact-exact-payload-fixed-numeric-records).

Accuracy checks against JPL Horizons and official reference grids:

- `de440s`/`de440` vs Horizons: Earth J2000 position difference `3.73e-14 AU`
  (0.0056 m), Mars 2025 `0.158 m`, Moon 2025 `2.003 m` (dominated by DE440s vs
  DE441 fit differences, not by the evaluator).
- Analytical v4 regression: `vsop87.chk` oracle 420/420; planetary `.ctl`
  worst `5.106e-11` (tolerance `5.198e-11`); long-range Chebyshev worst
  `4.814e-9 au` (tolerance `1e-8 au`); ELP2000-82B Table H worst
  `5.241e-6 km`.
- Compact vs padded conversions are **bit-identical** for coefficients, time
  tags and `state_km_et` on 7 dates per segment (`de440s`/`de440`/`de441` all
  bodies, `codes_300ast` 2100 checks, and the remaining kernels).
- The optional test is `crates/octant-jpl/tests/real_de440s.rs` and the
  generic one is `crates/octant-spk/tests/real_de440s.rs`; set
  `OCTANT_JPL_DE440S` to a converted container. Both skip and pass when it is
  unset.

## 7. Performance

The compute/SIMD work (O1) is measured against commit `a8f1cbf`; the
load/converter work (O2) against the same baseline. X1–X3 are incremental
changes measured against the post-O2 tree; X2 also covers the analytical
loaders, X3 the planetary single-date kernel, Y2 the v5 container/SHA-NI
rewrite and Y3 the prevalidated index tokens (see `benchmarks.md`). The
measurement host was noisy (loadavg 12–20, later varying), so read ratios and
order of magnitude rather than clean absolutes. Full tables and methodology are
in [`benchmarks.md`](benchmarks.md#o1--numerical-evaluationsimd-optimization).

### Y2 — container v5 and SHA-NI (current loading numbers)

Release, paired, noisy host (ratios/order, not clean absolutes; isolated
single-thread DE441 2520 ms vs 8-thread 557 ms = 4.53×):

| Case | v4 (ms) | v5 (ms) | Ratio |
|---|---:|---:|---:|
| DE441 `Container::parse` `Payload` | 2254.6 | 832.1 | **2.71×** (8 threads) |
| DE441 `Ephemeris::from_bytes` | 2200.4 | 788.6 | 2.79× |
| DE441 `File::open_path` + `ephemeris` | 2305.3 | 852.0 | 2.71× |
| DE441 deferred `verify_payload` | 2195.5 | 880.1 | 2.49× |
| DE441 `HeaderOnly` | 245.7 | 254.4 | ~1.04× (noise) |
| DE440 `parse Payload` | 81.6 | 28.4 | 2.88× |
| DE440 `File::open+ephemeris` | 84.2 | 33.0 | 2.55× |
| DE440s `parse Payload` | 24.5 | 11.9 | 2.05× |
| DE440s `File::open+ephemeris` | 24.5 | 10.2 | 2.39× |
| DE440s deferred `verify_payload` | 25.0 | 11.2 | 2.23× |
| VSOP2013 dataset `Payload` | 42.47 | 26.19 | 1.62× (13 chunks) |
| TOP2010 dataset `Payload` | 4.70 | 3.66 | 1.28× |
| VSOP87A/ELP82B dataset `Payload` | — | — | ~1.0× (single chunk, +32–64 B) |

`HeaderOnly` and state evaluation show no regression; VSOP87/ELP single-chunk
payloads only add the 32-byte digest + padding. Chunk verification (`Verify::Payload`)
hashes chunks concurrently with rayon when `std` + `parallel` and
`chunk_count > 1`; single-chunk/no_std/no-parallel stays sequential and
allocation-free. SHA-256 runs through pinned `sha2 = "=0.10.9"` with runtime
SHA-NI (~1 409 MB/s on this host; no `asm` feature).

Converter (`cargo xtask spk convert`, SHA-NI + chunked hashing):

| Input | Before | After | Speed-up |
|---|---:|---:|---:|
| `de440s` | 0.691 s | 0.129 s | 5.35× |
| `de440` | 1.832 s | 0.290 s | 6.32× |
| `de441` | 44.414 s | 6.318 s | 7.03× |

Output SHA/digests are deterministic and stream-identical; DE441 MaxRSS ~3.26 GB
(mapped input). `rewrap-v5` (v4→v5 lossless, validates old SHA): planetary
0.02–0.14 s, `de440s` 0.08 s, `de440` 0.44 s, `sat441` 1.9 s, `jup365` 3.6 s,
`de441` 9.04 s, RSS ~7.6 MB.

### Y3 — prevalidated term indices

`octant-series` adds the public `ValidatedTermIndices<'a>` token (private
fields; created only by `KernelSet::validate_term_indices(index: &[u16],
table_len) -> Option<ValidatedTermIndices>`; all indices must be `< table_len`,
table length capped at 65 536; accessors `as_slice`/`len`/`is_empty`/
`table_len`). Four safe `sum_terms_1date_{u16,pairs,sine,cosine}_prevalidated`
methods take the token, check plane lengths and `trig.len() >= table_len` in
O(1), and run the SIMD/portable kernels without rescanning the index plane.
The checked `sum_terms_1date_*` methods remain; x86 kernels carry a
`const CHECK: bool` generic so the checked path validates vector-wise and the
prevalidated path skips it, with no new `unsafe`/allows. `octant-planetary`
validates each `SectionData` index plane once at load (`SectionData::new`:
native LE slice → token; unaligned/big-endian byte fallback keeps the checked
decoding path), `sum_terms` uses the prevalidated kernels, and `Dataset::build`/
`arguments` document the invariant `trig.len() == ArgumentTable::len()`.
`forbid(unsafe_code)` stays in force. Single Jupiter `state_with` profile:
`validate_indices_u16_avx2` was 6.59% of cycles and is gone; `sum_terms`
66.5% → 73%, `batch_avx2` 11.7% → 14.2%, `elements_at` 12.8% → 10.5%; total
instructions −1.27–1.45% on single-state. Paired medians (noisy host):
planetary single-date 15/16 scenarios positive, median **+1.98%**, geometric
mean +2.18% (Mercury `state_with` 1219.1 → 1178.7 µs +3.43%, `state_batch1`
+3.53%; Jupiter `state_with` 1393.3 → 1380.4 µs +0.93%, `state_batch1` +3.79%;
Mars +0.7–2.3%; EMB `state_with` 1249.6 → 1184.9 µs +5.46%, `elements_with`
−1.14% noise); System 1-date `Sequential` 5.170 → 4.992 ms (+3.56%), `Auto`
5.141 → 4.950 ms (+3.87%); batch 4/64/512, VSOP87, ELP2000, System 64/1000
have Δinstructions 0% (noise ±5%); output hashes base/current are bit-identical
for VSOP2013/TOP2013/VSOP87A/ELP/batch/System. `Dense` (`elements_dense`/
`dense_sum`) stays scalar/reference: without a new gather-kernel API the gain
is negligible and the bit-identical risk is real; `elements_at`/`fill_trig_planes`
are unchanged (no cheap cache without a new SIMD output format); batch 4 and
parallel paths are untouched.

- Uniform fixed Chebyshev banks use O(1) record indexing via a zero-copy
  `ChebFast` view (precomputed offsets/step/inverse radius/records).
- Graph paths are precomputed for small graphs (all-pairs shortest paths for
  ≤ 64 nodes, direct-edge fallback otherwise) and cached in `Workspace` as
  `FastPathCache`.
- `Workspace` caches path topology, tabular/MDA brackets, Hermite plan/Newton
  coefficients and parsed MDA records; `EquinoctialFast` precomputes type 17
  constants; Hermite/MDA use inverse-denominator tables; plane reads go through
  `as_slice`.
- Const-generic AVX2+FMA Clenshaw kernels cover `K = 1..16` with
  3-component variants (`chebyshev_eval_3comp_*`, 4 dates / 4 queries);
  runtime dispatch happens once via `ChebKernel`, with SSE4.1/scalar fallbacks
  and `force-scalar` to pin the portable path. Batch and `states_many` fast
  paths skip BFS and repeated validation. No new `unsafe` was added.
- Results: `de440s` single state nows 1621/2127 → 191/223 ns (min/median,
  **8.5×/9.5×**), with Workspace 777/899 → 162/192 ns (**4.8×/4.7×**); `de440`
  single without Workspace **8.5×**, with Workspace **4.9×**; Moon with Workspace
  ~4.3–5.4×, Mars ~2.6–4.5×; `de440s` batches 2.7–3.3×; `states_many` 4×1
  7.3–9.5×, 4×4 grouped/interleaved 3.4–3.6×/6.4–6.5×; `mar099s` 2.5–4.1×,
  `jup349` 2.5–4.6×; Tabular `codes_300ast` 8.2–8.5× (Workspace) and
  6.5–6.9× (batch 64); `sat393` Elements 2.1×/1.35×; `ison` MDA 2.2×/1.8×;
  `siding` MDA ~1.8×; `c2013a1` 3.1–3.7× single / ~1.9× batch 1024; AVX2 vs
  candidate scalar ~4.1× single, 2.0–3.1× batch.
- Accuracy: 2675 states baseline vs candidate across all real containers,
  `worst_abs = 9.54e-7 km` (`de440s`/`de440`), relative difference
  `≤ 1.75e-13` (Tabular); `sat393`/`ison` exact, `juno` `1.78e-15`; tests and
  Horizons checks pass; analytical `sincos`/VSOP/ELP/perf instruction counters
  are unchanged.
- Trade-offs: cold one-shot Tabular without `Workspace` is ~1.45× faster, with
  `Workspace` ~8× (window cache); `Workspace` grew ~3–4 KB; const-generic
  specialization increased code size and compile time.
- Loading/conversion (O2): `File::open+ephemeris` DE440s 43.5 → 35.1 ms
  (1.29×), DE440 232 → 175 ms (1.47×), DE441 `parse Payload` 4245 → 3804 ms
  (~1.11×), DE441 `File::open+ephemeris` 3731 → 3698 ms (median in noise; min
  3423 → 2855 ms, 1.20×); chunked validation `c2013a1` 30.4 → 13.6 ms (2.2×), `sat480`
  36.1 → 15.2 ms (2.4×), `sat393_daphnis` 0.104 → 0.032 ms, `ison`
  0.89 → 0.11 ms; converter `de440s` 0.50 → 0.33 s (1.5×), `de440`
  1.66 → 0.82 s (2×; 3.7× earlier at lower load), `de441` 71.1 → 51.3 s
  (1.39×; earlier baseline ~61 s). `HeaderOnly` is within noise (0.97–1.03×);
  cold page cache `File` wins 1.26× (DE440); SHA-256 remains sequential
  (~1.5–1.6 GB/s), bounding the `Payload` gain. Output RSS is unchanged
  (~3.25 GB, mmap input). Tests: workspace + `xtask` 94 + `fuzz_like` 100 +
  `no_std` + rustdoc green; committed data/archive sizes unchanged.
- Compact fixed records (X1): total converted set 6 278 667 328 →
  5 912 367 104 B (−366 300 224 B, −5.834%); `de441` 3.37 → 3.13 GB; outputs
  bit-identical; loading improved (`de440s` `parse Payload` min 37.67 →
  32.09 ms, median 42.1 → 35.0, `from_bytes` min 36.9 → 33.0,
  `File::open+ephemeris` min 39.5 → 34.9; `de440` `parse Payload` min
  137.1 → 124.0; `de441` `parse Payload` median 4311 → 3086 ms, `from_bytes`
  min 3007 → 2895, `File::open+ephemeris` min 4114 → 3013, median
  4338 → 3082). Conversion not slower (paired `de441` 137.72 → 122.45 s, RSS
  ~3.26 GB; `de440` 4.58–4.83 → 3.93–4.13 s); computation in noise (paired
  `de441` `state` min 201.1 → 195.8 ns, `state_batch` 121.8 → 115.6 ns).
  16/32-byte record alignment was rejected (would return padding and give back
  55–100+ MB without a proven need).
- Single-parse analytical loading (X2): `VSOP2013` `File::dataset` `Payload`
  134.598 → 88.993 ms (0.669), `TOP2013` 17.462 → 11.848 ms (0.700),
  `VSOP2010` 77.999 → 55.560 ms (0.725), `VSOP87A` 2.492 → 2.086 ms (0.746),
  `ELP82B` 1.805 → 1.600 ms (0.907); `HeaderOnly` in noise; `dataset()` twice
  VSOP2013 159.355 → 130.010 ms. Historical v4-era archive was 2 975 571 B
  (`zstd -19 -T1` already optimal); the current v5 archive is 2 974 922 B
  (SHA-256 `e3909c30…78463e1ee`).
- Planetary single-date SIMD term sums (X3): safe `KernelSet::sum_terms_1date_*`
  methods, bit-identical to scalar, AVX2/SSE4.1/portable fallbacks, vector
  index validation. Jupiter state instructions 10.476B → 5.469B (−47.8%);
  median single-date Mercury 1254 → 795 µs (1.58×), Jupiter 1450 → 1004 µs
  (1.44×), Mars 1183 → 906 µs (1.31×), EMB 1159 → 934 µs (1.24×), min
  1.04–1.22×; Jupiter `elements_with` 1.34×, `state_batch[1]` 1.36×; 4/64
  date batches, VSOP87/ELP/System long series in noise; accuracy hashes
  bit-identical across all bodies.
- Historical comparison vs the former Chebyshev layout (pre-`a8f1cbf`):
  `de440s` single state 3.7× faster, batch 4/64/1024 8.8–10.7×, AVX2 vs scalar
  ~1.6–1.7× on batches.

## 8. Limitations and decisions

- Only geometric states in TDB are supported: no light-time, aberration,
  precession or nutation; no TT/UTC conversion.
- Dynamic/body-fixed frames and unknown frames are rejected by the converter
  (`UnsupportedDynamicFrame`, `UnsupportedFrameRotation`), not silently
  relabelled. `--skip-unsupported-frames` explicitly skips them and records the
  skipped segments.
- SPK types 4, 6, 7, 10 (TLE/SGP4), 16 and unknown are unsupported.
- No runtime multi-file API: multi-part kernels and multiple inputs are merged
  by the converter into one container. Later inputs win on overlaps.
- `de440t` is absent on NAIF; DE441 is two parts merged by the converter.
- The optional `octant-spk` integration test `tests/writer_roundtrip.rs`
  includes `xtask` converter sources via relative paths (`../../../xtask/...`).
  It is a repository test, not suited for publishing the crate standalone.
- `octant-spk` and `octant-jpl` contain no data; the source SPK kernels and the
  converted `.octant` files remain fetch-only and are not committed or
  redistributed.
