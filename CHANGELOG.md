# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Container v5 (chunked SHA-256), SHA-NI converter, prevalidated indices (breaking)

#### Added

- **Container v5** (`format_version = 5`, `term_schema = 8`): header
  128 B and section 128 B records are unchanged in layout; `OCTBANK4` /
  `OCTNUM4` (`bank_version = 4`) bank bytes, flags and planes are unchanged
  from v4 and content `bytes[128..chunk_table_offset)` is byte-identical.
  Header flag bit 2 `CHUNKED_SHA256` is now required; header bytes `120..128`
  hold `chunk_table_offset`; content is split into `CHUNK_SIZE = 4 MiB`
  chunks, `chunk_count = ceil(hashed_len / CHUNK_SIZE)` 32-byte SHA-256
  digests form the chunk table at `chunk_table_offset` followed by zero
  padding to `total_len = align64(chunk_table_offset + 32 * chunk_count)`.
  `payload_sha256` is now the root
  `SHA-256(b"OCTANT-V5-CHUNKED-SHA256" || u64 LE CHUNK_SIZE || u64 LE
  hashed_len || u64 LE chunk_count || chunk digests)`. The parser validates
  version/flag/offset/lengths/padding/content bounds; `Verify::Payload`
  checks every chunk digest and the root (`ChecksumMismatch { expected,
  actual }`) and, with `std` + `parallel` and `chunk_count > 1`, hashes
  chunks concurrently on rayon with deterministic chunk-order checking and
  structural-error priority; single-chunk/`no_std`/no-`parallel` stays
  allocation-free sequential. `Verify::HeaderOnly` never hashes;
  `Container::verify_payload()` and the `File` verification caches remain.
- **SHA-NI everywhere in `xtask`:** the hand-written software SHA-256 is
  replaced by pinned `sha2 = "=0.10.9"` (runtime SHA-NI on x86/x86-64,
  ~1 409 MB/s on the development host; portable fallback; no `asm` feature).
  The streaming `PayloadWriter` hashes every 4 MiB chunk in one pass while
  writing (no extra pass), then writes the chunk table/pad/root; input
  SHA-256 runs in background scoped threads.
- **`cargo xtask spk rewrap-v5 --in <v4.octant> --out <v5.octant>`:**
  streaming lossless v4→v5 rewrap; validates the old v4 payload SHA-256,
  copies content byte-for-byte and writes the v5 header/chunk table/root
  (RSS ~7.6 MB; DE441 9.04 s, `de440` 0.44 s, `de440s` 0.08 s, `sat441` 1.9 s,
  `jup365` 3.6 s, planetary 0.02–0.14 s). Rewrapped provenance metadata may
  still carry the old informational v4 `format_version` string.
- **Y3 prevalidated term indices:** `octant-series` exposes
  `ValidatedTermIndices<'a>` (private fields; created only by
  `KernelSet::validate_term_indices(index: &[u16], table_len: usize) ->
  Option<ValidatedTermIndices>)`, which checks every index `< table_len`
  (cap 65 536; accessors `as_slice`/`len`/`is_empty`/`table_len`). Four safe
  `sum_terms_1date_{u16,pairs,sine,cosine}_prevalidated` methods check plane
  lengths and `trig.len() >= table_len` in O(1) and skip the per-call index
  scan; checked `sum_terms_1date_*` methods stay, and x86 kernels use
  `const CHECK: bool`. No new `unsafe`/allows (workspace 3 files / 5 allows,
  `xtask/src/spk/mmap.rs` 1). `octant-planetary` validates each
  `SectionData` index plane once at load (native LE slice → token;
  unaligned/big-endian byte fallback keeps the checked path), `sum_terms`
  uses the prevalidated kernels, and `Dataset::build`/`arguments` keep the
  invariant `trig.len() == ArgumentTable::len()`; `forbid(unsafe_code)`
  preserved.

#### Changed (breaking)

- **Breaking:** only `format_version = 5` with header flag
  `CHUNKED_SHA256` is accepted; v1..v4 containers are rejected with
  `DataError::UnsupportedVersion { found, supported: 5 }`. There is no
  dual-reader for v4. `FORMAT_VERSION_V5`/`LATEST_FORMAT_VERSION = 5` are
  exported; `FORMAT_VERSION_V4`/`V3` remain only as legacy source-compat
  aliases of 5.
- **Committed analytical data regenerated to v5** (same content bytes):
  VSOP87 total **5 308 032 B** (A 1 083 776, B 897 600, C 1 202 752,
  D 815 680, E 1 308 224; +320 B over v4) and ELP82B **1 135 616 B**
  (+64 B). Release archive is now `dist/octant-data-v5.tar.zst`:
  **2 974 922 B**, SHA-256
  `e3909c30120cb1320d13e9b72101fcd40feeee5e435fb4607f0573578463e1ee`
  (13 files; v4 archive removed). Manifests are v5 (`format_version = 5`,
  `container = "v5"`, v5 `term_layout`, `bank_version = 4`,
  `term_schema = 8`); caches `~/.cache/v5-planetary` and
  `~/.cache/jpl-converted-v5` (15 files; content/states bit-for-bit equal to
  v4). `package-data.sh`/`verify-data.sh` verify v5 headers, chunk table,
  root, padding, exact sizes and manifests; `check-crate-contents.sh` updated
  to v5.
- **Fuzz:** `make-corpus.py` generates v5 chunked sealing/chunk-table seeds:
  **1 185 seeds**; `fuzz_like` 100 OK; `octant.dict` covers `format_version
  5`/flag bit 2; CI artifact is `octant-data-v5`.
- **Converter/output data:** converted JPL v5 files keep compact exact-payload
  content (same as v4 compact, 5 912 367 104 content bytes across 15 files)
  and add one 32-byte digest per 4 MiB chunk plus padding: DE441 content
  3 130 220 992 B → **3 130 244 928 B** (+23 936 B, 747 chunks). Fetch-only
  planetary containers must be reconverted to v5 (v4 measured sizes: VSOP2013
  52 411 520 B, VSOP2010 50 777 280 B, TOP2013 6 752 320 B, TOP2010
  5 461 440 B).

#### Performance (Y2/Y3; noisy host, ratios/order)

- **Y2 load (v4→v5, paired release):** DE441 `Container::parse Payload`
  2254.6 → 832.1 ms (**2.71×**; isolated 1T 2520 ms → 8T 557 ms = **4.53×**,
  4T 754 ms); `Ephemeris::from_bytes` 2200.4 → 788.6 ms; `File::open_path+
  ephemeris` 2305.3 → 852.0 ms; deferred `verify_payload` 2195.5 → 880.1 ms;
  `HeaderOnly` 245.7 → 254.4 ms (~1.04× noise). DE440 `Payload` 81.6 →
  28.4 ms (2.88×), `File::open+ephemeris` 84.2 → 33.0 ms; DE440s `Payload`
  24.5 → 11.9 ms (2.05×), `open+ephemeris` 24.5 → 10.2 ms (2.39×), deferred
  verify 25.0 → 11.2 ms; VSOP2013 dataset 42.47 → 26.19 ms (1.62×, 13 chunks),
  TOP2010 4.70 → 3.66 ms (1.28×); VSOP87A/ELP ~1.0× (single chunk, +32–64 B);
  HeaderOnly/state without regressions.
- **Y2 converter (`xtask spk convert` with SHA-NI + chunked hashing):**
  `de440s` 0.691 → 0.129 s (**5.35×**), `de440` 1.832 → 0.290 s (6.32×),
  `de441` 44.414 → 6.318 s (**7.03×**), MaxRSS ~3.26 GB (mapped input),
  deterministic output SHA.
- **Y3 prevalidated indices:** single Jupiter `state_with` profile:
  `validate_indices_u16_avx2` 6.59% cycles → gone; `sum_terms` 66.5→73%,
  `batch_avx2` 11.7→14.2%, `elements_at` 12.8→10.5%; instructions
  −1.27–1.45%. Paired medians: planetary single-date 15/16 positive, median
  **+1.98%**, geomean +2.18% (Mercury `state_with` 1219.1 → 1178.7 µs
  +3.43%, `state_batch1` +3.53%; Jupiter 1393.3 → 1380.4 µs +0.93%,
  `state_batch1` +3.79%; Mars +0.7–2.3%; EMB 1249.6 → 1184.9 µs +5.46%,
  `elements_with` −1.14% noise); System 1-date `Sequential` 5.170 → 4.992 ms
  (+3.56%), `Auto` 5.141 → 4.950 ms (+3.87%); batch 4/64/512, VSOP87, ELP,
  System 64/1000 Δinstructions 0% (noise ±5%); output hashes base/current
  bit-identical. `Dense` (`elements_dense`/`dense_sum`) kept scalar/reference;
  `elements_at`/`fill_trig_planes` unchanged; batch4/parallel untouched.
- Documentation updated for v5/Y2/Y3: `docs/container.md`, `docs/data.md`,
  `docs/jpl.md`, `docs/benchmarks.md`, `docs/developers.md`,
  `docs/architecture.md`, `docs/licences`/`docs/licenses.md`, `NOTICE`,
  `README.md`, `THREAT_MODEL.md`, `SECURITY.md`, `fuzz/README.md`.

### Historical: universal `.octant` v4 and numerical SPK/JPL ephemerides (superseded by v5)

#### Added

- **Universal container v4** (`format_version = 4`, `term_schema = 8`):
  128-byte header (metadata and index flags/offsets, `payload_sha256` over
  `bytes[128..]`, `total_len % 64 == 0`), 128-byte section records with
  `target: i32`, `center: i32`, `frame_scheme`, `frame_id: i32`, `bank_kind`,
  `series_id: u32`, `flags` (`preferred`, canonical `body_id` alias) and
  `bank_mode: u16`; `term_size` removed. Sections are sorted by
  `(body_id, target, center, frame_scheme, frame_id, coordinate, series_id, alpha)`.
  Optional metadata blob and optional `OCTIDX1` graph index (64-byte header,
  sorted `(target, center)` pairs, edges, interval lookup for pairs with many
  banks).
- **Analytical bank `OCTBANK4`** (`bank_kind = 1`, `bank_version = 4`):
  identical 192-byte header, flags, planes, zero-plane/interleaved `S`/`C`
  rules and layout as the former schema-6 revision 3; only magic, bank version
  and container section/term schema changed. Payload layouts and binaries of
  VSOP87/ELP/planetary banks are unchanged.
- **Numerical bank `OCTNUM4`** (`bank_kind = 2`, `bank_version = 4`): 256-byte
  header (target/center/priority, grid/scales, counts, descriptor/time-tag/
  block-index/aux offsets, `gm`, flags bits 0..8 including `UNIFORM_GRID`,
  `STORED_VELOCITY`, `DERIVED_VELOCITY`, `LAGRANGE`, `SPLIT_HERMITE`,
  `VELOCITY_ONLY`, `HAS_BLOCK_INDEX`, `NORMALIZED_KM`, `LAGRANGE18`/window18).
  Seven encodings with typed parser/evaluator support:
  1. `ChebUniformFixed` (SPK 2/3, O(1) record indexing, stored or derived
     velocity),
  2. `ChebTable` (SPK 14, 32-byte descriptors, optional block index),
  3. `ChebVelocity` (SPK 20, velocity-only, scaled/normalised),
  4. `Tabular` (SPK 8/9/12/13/18 and expanded type 19, 6/12 components,
     Lagrange/Lagrange18/Hermite/split Hermite, uniform or time tags),
  5. `MDA` (SPK 1/21),
  6. `Kepler` (SPK 5, two-body cosine-weighted propagation),
  7. `Elements` (SPK 15/17, precessing conic/equinoctial; needs `std` or
     `libm`).
- New crate **`octant-spk`** (generic numerical reader, `#![forbid(unsafe_code)]`,
  `no_std` + `std`/`mmap`/`copy-fallback`/`libm`/`simd`/`force-scalar`/
  `parallel`): `Target(i32)`, `Center(i32)`, `SSB`, `Ephemeris::{from_bytes,
  from_bytes_with_verify, from_store, from_store_with_verify, from_verified_bytes}`,
  `state_km/state_km_et/state_au/state_au_et` (+ `_with` Workspace),
  `state_batch/state_et_batch/state_km_batch/state_km_et_batch`, `states_many*`,
  `coverage`, `validity`, `segments`, `path/path_et/paths`, `File` with
  `OCTANT_SPK_FILE` → `OCTANT_JPL_FILE` → `OCTANT_DATA_DIR/jpl_de.octant`.
  Arbitrary-depth forward/reverse graph resolution (BFS, negative ids, cycles,
  `preferred`/priority/series selection, interval coverage), batches validate
  all inputs before writing, no extrapolation.
- New SIMD primitives in `octant-series`: `chebyshev_eval_4dates`,
  `chebyshev_eval_4queries`, `chebyshev_eval_4queries_state` (AVX2+FMA,
  SSE4.1/scalar fallbacks) in `sincos/chebyshev.rs` (no new `unsafe`).
- Rewritten crate **`octant-jpl`** as a DE facade over `octant-spk`: `Body`
  (Mercury…Pluto, Earth, Moon, Sun, Emb, `*Barycenter`), `state*` in AU/AU-day
  and `*_km*` in km/km-s, `state_helio*`, `state_geo*`, `state_batch`,
  `states_into`, `state_helio_batch`, `state_geo_batch`, `states_many*`,
  `coverage(body)`, `validity`, `segments`, `container`, `File` with
  `OCTANT_JPL_FILE` (`OCTANT_SPK_FILE` also accepted) and numerical 16 GiB
  `DataRoot::new_numeric`. Planet variants use planet segments when present
  and fall back to barycentres; DE kernels usually store only barycentres for
  Jupiter…Pluto (planet-centre difference up to ~1754 km for Pluto). States
  are geometric ICRF/J2000 equatorial in TDB.
- Facade `octant`: features `spk` and `jpl` (both off by default), re-exporting
  `octant_spk` as `octant::spk` and `octant_jpl` as `octant::jpl`;
  `parallel` propagated.
- `octant-data`: `DataRoot::new_numeric` /
  `DEFAULT_MAX_FILE_SIZE_NUMERIC = 16 GiB`, `OCTANT_MAX_FILE_SIZE` env
  override, new `DataError` variants (`UnsupportedNumericEncoding`,
  `UnsupportedBankKind`, `CorruptIndex`, `CorruptSection`, ...), parallel
  validation extended to numerical banks for containers ≥ 2 MiB with
  ≥ 2 sections; `OCTBANK4` magic/version and `OCTNUM4` validation including
  descriptor/time-tag/block-index bounds, finite planes, sorted/ascending
  sequences, strides and zero padding.
- `xtask spk` command group (`jpl` retained as an alias):
  - `spk convert --raw <spk|dir>... --out <file.octant> [--fixed-frame
    ID:transform:ARCSEC]... [--skip-unsupported-frames]`: streaming, mmap
    inputs, pass-1 DAF planning, later-input priority, uniform-segment merge
    (`BTreeMap`, O(n log n)), half-open intervals, type 19 expansion,
    incremental SHA-256, atomic rename; RAM independent of multi-GB input
    (DE441 3 130 220 992 B compact container, 16 sections; 3 374 421 632 B in
    the earlier 64-byte-padded layout; ~40.3 s on a quiet host initially,
    then O2 pipeline 71.1 → 51.3 s and compact paired 137.72 → 122.45 s on a
    loaded host). SPK types
    1/2/3/5/8/9/12/13/14/15/17/18/19/20/21; types 4/6/7/10/16/unknown →
    `UnsupportedSpkType`.
  - Frames: NAIF 1 identity, 17 ECLIPJ2000 (`84 381.448″`), 1 900 017
    ECLIPJ2000_DE405 (`84 381.412″`), user fixed frames; rotations applied to
    coefficients/states (type 17 pole RA/Dec for elements); MDA non-identity
    rotation → `UnsupportedFrameRotation`; dynamic/body-fixed frames →
    `UnsupportedDynamicFrame` or skipped and recorded.
  - `spk inspect`, `spk dump`.
- Scripts: `scripts/fetch-jpl-ephemeris.sh` (Content-Length check, `.part`
  resume, SHA-256 sidecars and `SHA256SUMS.jpl`, categories `--planets`/
  `--satellites`/`--asteroids`/`--comets`/`--spacecraft`/`--all`/`--kernel`);
  new `scripts/convert-jpl-ephemeris.sh` (full fetch + conversion);
  `scripts/package-data.sh`/`verify-data.sh`/`check-crate-contents.sh` moved
  to v4 and aware of `octant-spk`.
- `fuzz`: target `container_v4` replaced `container_v3`; corpus generator
  produces 1 065 seeds (~13 MB) with the seven numerical encodings, index
  variants and synthetic analytical layouts; `fuzz_like` 200 mutations/seed
  pass. CI artifact is `octant-data-v4`; `unsafe-audit` additionally pins the
  single `xtask/src/spk/mmap.rs` allow.

#### Performance (O1/O2, baseline `a8f1cbf`)

Measured on a noisy host (loadavg 12–20; release, taskset, 9 alternating
rounds); ratios are the signal, absolutes are indicative. Full tables in
`docs/benchmarks.md`.

- Numerical compute/SIMD (O1): precomputed graph paths (all-pairs ≤ 64 nodes +
  direct fallback, `FastPathCache`), zero-copy `ChebFast` view with O(1)
  uniform index, `Workspace` caches (Hermite plan/Newton coefficients,
  tabular/MDA brackets, parsed MDA records), const-generic AVX2+FMA Clenshaw
  `K = 1..16` 3-component kernels (`chebyshev_eval_3comp_*`, 4 dates/4
  queries, dispatch once via `ChebKernel`), `states_many`/batch fast paths
  without BFS/re-validation, `EquinoctialFast`, inverse-denominator tables and
  `as_slice` plane reads; no new `unsafe`/allows. `de440s` single state
  1621/2127 → 191/223 ns (8.5×/9.5×), with `Workspace` 777/899 → 162/192 ns
  (4.8×/4.7×); `de440` single 8.5×/4.9×; batches 2.7–3.3×; `states_many` 4×1
  7.3–9.5×; Tabular `codes_300ast` 8.2–8.5× with Workspace; AVX2 vs candidate
  scalar ~4.1× single, 2.0–3.1× batch. Accuracy over 2675 states across all
  real containers: worst_abs 9.54e-7 km (`de440s`/`de440`), relative
  ≤ 1.75e-13 (Tabular); tests/Horizons pass; analytical instruction counters
  unchanged. Trade-offs: cold one-shot Tabular without `Workspace` ~1.45×
  (with `Workspace` ~8×), `Workspace` +3–4 KB, larger code/compile time.
- Loading/conversion (O2): chunked parallel validation of numeric banks
  (`ChebUniformFixed`/`ChebVelocity`/`MDA`/SoA `Tabular`, ≥ 1 MiB, > 1 worker,
  only inside the already-parallel container path; deterministic lowest-offset
  `CorruptSection`; small/sequential/`no_std`/fuzz inputs keep the
  allocation-free loop), `all_finite_slice` kept as the auto-vectorised
  8-element scan, single-parse `File::ephemeris()` (`from_container`,
  `OnceLock` `Ok` (and `Err` only via `verify_payload()`), no double parse in
  `Payload` mode), `xtask spk
  convert` input SHA-256 in scoped background threads and 4 MiB staging
  producer/consumer output writer/hasher (byte-identical output, no new
  `unsafe`). `File::open+ephemeris` DE440s 43.5 → 35.1 ms (1.29×), DE440
  232 → 175 ms (1.47×), DE441 `parse Payload` 4245 → 3804 ms (~1.11×);
  `c2013a1` 30.4 → 13.6 ms (2.2×), `sat480` 36.1 → 15.2 ms (2.4×); converter
  `de440s` 0.50 → 0.33 s, `de440` 1.66 → 0.82 s, `de441` 71.1 → 51.3 s
  (1.39×), RSS ~3.25 GB unchanged. Workspace + `xtask` 94 + `fuzz_like` 100 +
  `no_std` + rustdoc tests green; committed data/archive sizes unchanged.
- Historical comparison vs the former schema-7 Chebyshev layout remains in
  `docs/benchmarks.md` (single 3.7×, batch 8.8–10.7×) and is not the current
  baseline.

#### X1–X3 (compact numeric records, single-parse analytical loaders, planetary single-date SIMD)

- **X1 — compact exact-payload `OCTNUM4` fixed records:** encodings 1
  `ChebUniformFixed`, 3 `ChebVelocity` and 5 `MDA` now write
  `record_stride == payload` (multiple of 8, no per-record 64-byte padding),
  while headers/descriptors/planes/`data_off`/`time_tags`/`aux` and
  `bank_len`/`total_len` stay 64-byte aligned. The validator requires
  `record_stride >= payload`, `% 8 == 0`, non-zero, and still accepts legacy
  64-byte-padded strides when every tail byte in
  `[payload..record_stride)` is zero. `ChebTable`/`Tabular`/`Elements` layouts
  are unchanged (MDA `time_tags_off` is compact but 64-aligned). Zero-copy/SIMD
  never required 64-byte-aligned records. All 15 converted kernels were
  reconverted to `~/.cache/jpl-converted-compact/`: 6 278 667 328 →
  5 912 367 104 B (−366 300 224 B, −5.834%), e.g. `de440s` 33 328 640 →
  30 917 760 B, `de440` 122 155 008 → 113 315 648 B, `de441` 3 374 421 632 →
  3 130 220 992 B. Coefficients, time tags and `state_km_et` on 7 dates per
  segment are bit-identical to padded outputs. Paired noisy-host checks:
  converter not slower (`de441` 137.72 → 122.45 s, RSS ~3.26 GB; `de440`
  4.58–4.83 → 3.93–4.13 s), loading improved (`de440s` parse `Payload` min
  37.67 → 32.09 ms, `File::open+ephemeris` min 39.5 → 34.9 ms; `de441`
  `parse Payload` median 4311 → 3086 ms, `File::open+ephemeris` min
  4114 → 3013 ms), computation in noise. 16/32-byte record alignment rejected
  (would give back 55–100+ MB without a proven need). `verify-data.sh`
  unaffected.
- **X2 — single-parse analytical loading and archive check:** in
  `octant-vsop87`, `octant-elp2000` and `octant-planetary`, `File::dataset()`
  in `Verify::Payload` mode parses/validates `Container` once and builds the
  dataset from that same container (`from_container`), caching `Ok`/`Err` in
  `OnceLock`; repeated calls reuse the digest (structural re-parse at `Ok`,
  cached error at `Err`). `HeaderOnly` does one `HeaderOnly` parse; standalone
  `verify_payload()` and `from_bytes`/`from_store` parsing are unchanged.
  Concurrent first calls may parse in parallel until `OnceLock` is set.
  Median pair ratios (release, noisy host): VSOP2013 `Payload` 0.669 (min
  134.598 → 88.993 ms), TOP2013 0.700 (17.462 → 11.848 ms), VSOP2010 0.725
  (77.999 → 55.560 ms), VSOP87A 0.746 (2.492 → 2.086 ms), ELP82B 0.907
  (1.805 → 1.600 ms), TOP2010 0.737; `HeaderOnly` in noise; `dataset()` twice
  VSOP2013 0.778 (159.355 → 130.010 ms). Release archive remains
  2 975 571 B / SHA-256
  `31be48aa7ba380491eefcef1c376101141c5c0110cbf08a509eaa7871d1bea14`
  (13 files; historical v4 artifact superseded by v5); `zstd -19 -T1` confirmed optimal (`-22` no gain,
  `--ultra -22 --long=27` only −803 B / −0.027% at ~38 s and 128 MiB window,
  file reorder worse). `verify-data.sh`, `cargo xtask check` and `cargo xtask
  elp82b check` pass byte-for-byte.
- **X3 — SIMD single-date planetary term sums:** new safe `KernelSet` methods
  `sum_terms_1date_u16`, `sum_terms_1date_pairs`, `sum_terms_1date_sine`
  (`ZERO_C`) and `sum_terms_1date_cosine` (`ZERO_S`) with exact scalar
  four-accumulator grouping `i % 4` and fold `(a0+a1)+(a2+a3)`, mul+add without
  FMA; AVX2 (`hadd_pd`+permute for pairs, 4 terms/vector, `max_epu16` vector
  index validation), SSE4.1, portable/Scalar/Reference/no_std/libm/force-scalar
  are bit-identical; `_mm256_i32gather_pd` (~2× slower on Zen+) and prefetch
  (~20% slower) rejected; out-of-bounds index panics. Wired into
  `octant-planetary/src/series.rs` native slice paths, `elements_shared`/
  `elements_at` and native-LE `fill_trig_planes`; byte fallbacks and
  Dense/4-date/parallel paths unchanged. Single Jupiter profile:
  `elements_shared` 74.8% → `sum_terms_1date_avx2_pairs` 66%; instructions per
  Jupiter state 10.476B → 5.469B (−47.8%). Median single-date Mercury
  1254 → 795 µs (1.58×), Jupiter 1450 → 1004 µs (1.44×), Mars 1183 → 906 µs
  (1.31×), EMB 1159 → 934 µs (1.24×), min 1.04–1.22× (EMB min 0.95 noise);
  Jupiter `elements_with` 1.34×, `state_batch[1]` 1.36×; batch4/64 and
  VSOP87/ELP/System long series in noise (±5% min, no regression); hashes
  bit-identical for all bodies in VSOP2013/TOP2013/VSOP87A/ELP/System; `.ctl`
  worst 5.106e-11 and long-range 4.814e-9 unchanged.
- `docs/benchmarks.md`, `docs/jpl.md`, `docs/container.md`,
  `docs/developers.md`, `docs/architecture.md`, `docs/data.md`, `README.md`,
  `THREAT_MODEL.md`, `SECURITY.md` and `fuzz/README.md` updated for X1–X3.

#### Changed (breaking)

- **Breaking:** only container `format_version = 4` with `term_schema = 8` is
  accepted. Legacy v1..v3 containers, old term schemas and `OCTBANK3`/
  `OCTCHEB1` banks are rejected with `DataError::UnsupportedVersion
  { found, supported: 4 }`, `UnsupportedTermSchema` or
  `UnsupportedBankVersion`. Removed old schema-7 Chebyshev API (`ChebyshevBank`,
  `ChebyshevRecord`, `ChebyshevIter`, `TermView::Chebyshev`,
  `Section::chebyshev_bank`) and old container v3 reader.
- **Breaking:** section record is 128 bytes with the new key; `term_size` is
  gone; `Section` exposes `target`, `center`, `frame_scheme`, `frame_id`,
  `series_id: u32`, `flags` and `key()`; `Container::find_key` added.
- **Breaking:** analytical container data commit regenerated for v4 (bank
  payloads unchanged; section table 16 B/section larger):
  VSOP87 total 5 307 712 B (A 1 083 712, B 897 536, C 1 202 688, D 815 616,
  E 1 308 160), ELP82B 1 135 552 B (historical v4 sizes; v5 = +64 B/file).
  Release archive was
  `dist/octant-data-v4.tar.zst`: **2 975 571 B**, SHA-256
  `31be48aa7ba380491eefcef1c376101141c5c0110cbf08a509eaa7871d1bea14`
  (13 files, v4/OCTBANK4; historical — superseded and removed in v5). v3
  archive removed.
- Fetch-only planetary v4 containers: VSOP2013 52 411 520 B, VSOP2010
  50 777 280 B, TOP2013 6 752 320 B, TOP2010 5 461 440 B (total 115 402 560 B,
  +31 104 B).
- Analytical v4 regression vs master `6b6d58b` (dual-harness, min of 9 bursts):
  existing theories/System/load time within noise (0.90–1.06); VSOP parse
  header +2–5 % due to 128-byte sections; sizes +0.03–0.22 %. Committed
  container bytes remain reproducible.
- `octant-planetary/tests/reference.rs` doc note updated to v4; reference
  checks unchanged: `.ctl` worst 5.106e-11 (tol 5.198e-11), long-range
  4.814e-9 au (tol 1e-8 au); `vsop87.chk` oracle 420/420; ELP Table H
  5.241e-6 km.
- Numerical/JPL performance: `de440s` single state 3.7× faster than the former
  schema-7 Chebyshev container; batch 4/64/1024 dates 8.8–10.7× faster; AVX2
  vs scalar ~1.6–1.7× on batches. Converted DE440s is 30 917 760 B compact
  (SPK 32 726 016; 33 328 640 B in the initial 64-byte-padded v4 layout; old
  schema-7 was ~40.3 MB). Accuracy vs Horizons: Earth J2000
  3.73e-14 AU (0.0056 m), Mars 2025 0.158 m, Moon 2025 2.003 m (DE440s/DE441
  difference).
- Documentation rewritten/updated for v4: `docs/container.md`,
  `docs/jpl.md`, `docs/data.md`, `docs/architecture.md`, `docs/benchmarks.md`,
  `docs/developers.md`, `docs/planetary.md`, `docs/elp2000.md`,
  `THREAT_MODEL.md`, `SECURITY.md`, `NOTICE`, `docs/licenses.md`, `README.md`.

### Earlier development (pre-v4 milestones)

- **VSOP87 A–E** (`octant-vsop87`) with positions, analytic velocities,
  heliocentric/barycentric variants, per-body validity, `extrapolate()` view,
  batch API, `vsop87.chk` oracle 420/420 and a reproducible converter.
- **ELP2000-82B** (`octant-elp2000`): 36 official files, 37 872 terms,
  Table G/H calibration, Table H/`ELP82B_2` verification, geocentric
  arcsec/km and km/day states, batch and audit views.
- **VSOP2013/VSOP2010 and TOP2013/TOP2010** (`octant-planetary`, fetch-only):
  linear-shared argument table, `u16` indices, interleaved/zero planes,
  heliocentric J2000 states, ICRF rotation, `Shared`/`Dense` strategies,
  multi-date blocking and scheduled official `.ctl` reference workflow.
- **Shared `octant-series`**: own 1-ULP Remez `sin`/`cos`, AVX2+FMA primary and
  SSE4.1/scalar/reference fallbacks, runtime dispatch, `force-scalar`; all
  theory crates `forbid(unsafe_code)`.
- **`octant-data`**: mmap/copy loaders, path confinement, TOCTOU snapshots,
  payload SHA-256, parallel validation of large containers with SHA overlap,
  structured `DataError`/`LoadError`, deterministic release archive and
  verification scripts.
- **`octant::system`**: mixed planetary + lunar target batches with
  date-major output, unit normalisation and `Parallelism` modes.
- Root documentation, license files, `NOTICE`/provenance and CI (fmt, clippy,
  tests, docs, data checks, feature matrix, `no_std` builds, package contents,
  `unsafe-audit`).
