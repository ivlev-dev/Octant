# Benchmarks

Criterion benchmarks live in `crates/octant-tests/benches/eval.rs`
(`harness = false`, `[[bench]] name = "eval"`). The composite-system bench is
the dependency-free `crates/octant-tests/benches/system.rs`
(`[[bench]] name = "system"`). CI only checks that they compile
(`cargo bench --no-run`); numbers are collected manually.

## Running

```bash
cargo bench -p octant-tests                                  # default kernel
cargo bench -p octant-tests --features parallel               # rayon batch groups
cargo bench -p octant-tests -- a/j2000/state/Earth            # one case
cargo bench -p octant-tests -- 'A/(kernels|batch)'            # new groups only
cargo bench -p octant-tests --no-default-features             # portable kernels only
cargo bench -p octant-tests --bench system                    # composite System (needs planetary + ELP data)
```

`-p octant-vsop87` has no bench target and runs nothing; use `octant-tests`.

The `bench-kernels` feature (on by default in `octant-tests`) exposes
`Dataset::kernel_name` and `Dataset::state_with_kernel`, which the `kernels`
group uses to force each backend. It is a measurement hook, not part of the
stable API.

## Scenarios

For every variant A–E the benchmark loads and validates the container once,
outside the timed region, then:

| Group | What is measured |
|---|---|
| `<variant>/j2000/position/<body>` | `Dataset::position` at J2000 |
| `<variant>/j2000/state/<body>` | `Dataset::state` at J2000 |
| `<variant>/earth/epochs/state` | Earth `state` at J2000, +1000 and −2000 years |
| `<variant>/kernels/state/<kernel>` | Earth `state` through `Auto`, `Scalar`, `Reference`, `Sse41`, `Avx2` (`Sse41` is the fallback measurement; `Avx2` is the primary path) |
| `<variant>/batch/bodies/all` | `states_for_bodies_into` for every body of the variant |
| `<variant>/batch/bodies/one` | the same call with a single body (call overhead) |
| `<variant>/batch/dates/12` | `states_into` for 12 epochs of Earth |

All bodies of the variant are included; for A that means nine bodies with EMB,
for E nine with the Sun. Each group reports `Throughput::Elements` as the number
of terms in the body's sections, so the report shows terms per second. Inputs and
outputs are passed through `std::hint::black_box`.

The benchmark does not measure container loading, checksum verification, the
optional copy fallback or the one-off kernel selection (which includes a single
pass over the terms to bound the argument magnitude).

## Recorded numbers

Machine: AMD Ryzen 5 3500U (Zen+, 4C/8T), Linux x86_64, rustc 1.100.1, release
profile, AVX2 + FMA selected.

The historical v0.1/v0.4 tables below were recorded with
`scaling_governor = conservative`, `scaling_max_freq = 2.1 GHz` and frequency
during the runs 1.1–1.5 GHz. The schema-6 revision-2 measurements in the
Planetary series, P1/P2/P4 and Composite system sections (and the
current-vs-previous figures in the README) were recorded on 2026-12-14/15
with `scaling_governor = performance`, frequency ~2.3–3.4 GHz and loadavg 3–5
on 8 logical CPUs; they remain the baseline for the revision-3 comparisons in
[Schema-6 revision 3](#schema-6-revision-3-r5-2026-12-15) below. Unless noted,
those absolute tables were measured on revision-2 containers. Absolute numbers
from the two frequency regimes are not directly comparable; compare ratios and
same-run A/B tables. The machine is noisy, so read the ratios rather than
small absolute differences. The P6 load-time measurements below were recorded on
2026-12 with the same release/taskset protocol against `HEAD` `6cbbc76`
(schema-6 revision-3 containers).

Absolute numbers on this laptop are roughly half of what a desktop Zen 2+ gives;
the ratios are what the design was tuned against. Re-record the data archive
SHA-256 and the governor next to any published figure.

### Single body, `state` at J2000 (variant A)

| Case | before (v0.1) | after | speedup |
|---|---|---|---|
| Earth (3 538 terms) | 195 µs | **31.7 µs** | **6.2×** |
| Saturn (7 512 terms) | 419 µs | **64.8 µs** | **6.5×** |
| Neptune (2 636 terms) | 139 µs | **23.2 µs** | **6.0×** |
| Mercury (6 359 terms) | 355 µs | **53.3 µs** | 6.7× |
| Venus (2 357 terms) | 126 µs | **21.0 µs** | 6.0× |
| Mars (7 073 terms) | 386 µs | **62.1 µs** | 6.2× |
| Jupiter (4 434 terms) | 241 µs | **38.3 µs** | 6.3× |
| Uranus (5 289 terms) | 290 µs | **45.2 µs** | 6.4× |
| EMB (3 322 terms) | 178 µs | **28.7 µs** | 6.2× |

Throughput goes from ~18–19 Mterm/s to ~115 Mterm/s.

### Kernels (Earth, variant A, J2000)

Dispatch order is fixed: `Strategy::Reference` only for a non-finite or
`> 1e8` rad argument bound; otherwise `Strategy::Avx2` is tried first, then
`Strategy::Sse41`, then `Strategy::Scalar`. AVX2 256-bit (4×`f64`) is the
primary SIMD path; SSE4.1 is a fallback for CPUs without AVX2, not an
alternative default.

| Kernel | Role | Time | Throughput | vs `reference` |
|---|---|---|---:|---:|
| **`avx2` (4 lanes, 256-bit)** | **primary** | **31.7 µs** | **112 Mterm/s** | **6.3×** |
| `sse4.1` (2 lanes, 128-bit) | fallback | 32.5 µs | 109 Mterm/s | 6.2× |
| `scalar` (own `sin`/`cos`, no SIMD) | fallback | 87.9 µs | 40.2 Mterm/s | 2.3× |
| `reference` (libm, fused `mul_add`) | oracle / out-of-range | 201 µs | 17.6 Mterm/s | 1.0× |
| `Auto` (what users get) | `Strategy::select` | 30.4 µs | 116 Mterm/s | 6.6× |

`reference` is the pre-SIMD algorithm (platform `sin`/`cos`); it is 203 µs here
versus 195 µs for v0.1 because v0.1 also paid for three software `f64::mul_add`
calls per term, while `reference` issues the same calls but is measured through
an indirect call. The portable kernel is 2.2× faster than v0.1 without any
`unsafe`, and the AVX2 path adds another 2.8× on top.

On Zen+ the 256-bit path is split into two 128-bit micro-ops, so AVX2 and SSE4.1
land within 2 % of each other in this particular microbenchmark. That does not
make them interchangeable: AVX2 is the selected path whenever it is available,
SSE4.1 is reached only as a fallback, and on Zen 4/5 and Intel AVX2 parts the gap
is expected to widen in AVX2's favour.

### Batch (variant A)

| Case | Time | Throughput |
|---|---|---|
| `states_for_bodies_into`, 9 bodies, sequential | 376 µs | 113 Mterm/s |
| `states_for_bodies_into`, 9 bodies, `parallel` (rayon) | 128 µs | 331 Mterm/s |
| `states_for_bodies_into`, 1 body (call overhead) | 54 µs | — |
| `states_into`, 12 epochs of Earth | 307 µs | 138 Mterm/s |

Against the v0.1 per-body baseline (~2.0 ms for the nine bodies, from
`Σ terms / 18 Mterm/s`), the sequential batch is 5.3× and the parallel batch is
**15.6×**. Four threads scale 2.95× on this 15 W APU; the AVX2 kernels are
latency-bound enough for SMT to add ~10 % more.

The date batch keeps four epochs in one call and decodes each schema-6 plane
chunk once, but the shared `linear_phase` kernel sums one epoch per pass. It
reaches about the same throughput as the single-epoch kernel; the remaining
difference is cache reuse of the planes.

### Schema-6 plane access (variant A)

The shipped revision-3 containers store per-term linear banks with flags
`LINEAR | PER_TERM_PHI | ZERO_S`: the sine plane is a logical zero with no
bytes, and `C`, `phi0`, `phi1` are present as separate `f64` planes.
`F64Array::as_slice` exposes the aligned little-endian present planes as
`&[f64]`, so `KernelSet::linear_phase` reads them in place; zero planes are
skipped, and strided views (interleaved `[S_i, C_i]`) decode through
`get`/`iter` because `as_slice()` is `None`. There is no `prepare` copy and no
`AoS -> SoA` transpose. Short local comparison against the former v1 AoS build
(same machine and data, release, AVX2+FMA, one date at J2000):

| Case | v1 AoS | schema-6 planes | delta |
|---|---:|---:|---:|
| Earth `state` | 20.5 µs | 17.9 µs | **−13 %** |
| Venus `state` | 14.0 µs | 13.1 µs | **−6 %** |
| Saturn `state` | 40.4 µs | 33.4 µs | **−17 %** |
| Mercury `state` | 35.2 µs | 29.1 µs | **−17 %** |
| Earth `states_into`, 64 dates | 0.993 ms | 0.990 ms | ±0 |
| all 9 bodies, one date | 114 µs | 105 µs | **−8 %** |

These are short best-of runs, not Criterion medians; treat them as a
no-regression check. An unaligned container falls back to a stack decode and
stays within `1e-12` AU of the aligned path.

### Planetary series (VSOP2013, schema-6 revision 2 baseline)

`cargo bench -p octant-planetary` with the containers in
`OCTANT_PLANETARY_DIR` (default `/tmp/octant-planetary-out`). All nine
bodies at one date, 11 dates of the `.ctl` grid, 2 607 947 terms, 327 677
distinct arguments (7.96× reuse).

Measured on 2026-12-14 with AMD Ryzen 5 3500U (Zen+, 4C/8T), release,
`scaling_governor = performance`, ~2.3–3.4 GHz, loadavg 3–5 on 8 logical CPUs
(noisy laptop — read the ratios). All rows use the schema-6 revision-2
containers, AVX2 + FMA, default `Shared` strategy unless noted. The
single-date `state`/per-date `Shared`/`Dense` rows are unaffected by P1/P2; the
batch rows in this table are pre-P1 baselines — see
[Multi-date blocking (P1)](#multi-date-blocking-p1-2026-12) for the historical
rev2 before/after figures and
[Schema-6 revision 3](#schema-6-revision-3-r5-2026-12-15) for the current
revision:

| Path | ns/term | µs per date |
|---|---:|---:|
| VSOP2013, one body (Mercury, 272 360 terms) | 3.50 | 952.8 |
| **VSOP2013, all bodies (`Shared`)** | **3.69** | **9 620** |
| VSOP2013, all bodies (`Dense`, four-term lanes) | 17.24 | 44 974 |
| VSOP2013 `states_batch` (one body over dates) | 3.36 | 915.4 |
| VSOP2013 `state_batch`, 512 dates (sequential bench) | 3.28 | 893.1 |
| VSOP2013 all bodies × dates | 3.17 | 8 274.2 |
| VSOP2013 all bodies × 512 dates | 3.25 | 8 468.7 |
| TOP2013, one body (Jupiter) | 2.56 | 96.9 |
| **TOP2013, all bodies (`Shared`)** | **2.50** | **840.2** |
| TOP2013, all bodies (`Dense`) | 15.03 | 5 057.9 |
| TOP2013 `state_batch`, 512 dates (sequential bench) | 2.65 | 100.6 |
| TOP2013 all bodies × dates | 2.62 | 882.4 |

VSOP2013 has 2 607 947 terms and 327 677 distinct arguments (7.96× reuse);
TOP2013 has 336 428 terms and 34 538 distinct arguments (9.74× reuse). The
argument sharing matters more than the four-lane kernel here: the vector
`sin`/`cos` alone is worth ~2×, while evaluating one phase per 8–12 terms
removes most of the transcendental work. The earlier pre-rev2 baseline measured
52.7 ns/term for platform `sin`/`cos` per term, 17.2 for `Dense` and 5.2 for
`Shared`; the table above supersedes those hot-path figures.

Before P1, with `--features parallel` and 8 threads (`RAYON_NUM_THREADS=8`), a
512-date `state_batch` reached 1.45 ns/term (~423 µs per date) for VSOP2013 and
0.89 ns/term (~35 µs per date) for TOP2013, roughly 2.0× over the 1-thread
batch for VSOP2013 (1 thread: 3.12 ns/term, ~862 µs per date) while the small
TOP2013 container stays cache-bound. `state_batch`, `states_batch` and
`states_for_bodies_batch` use a rayon pool only for at least
`PARALLEL_MIN_DATES = 128` dates.

Revision 2 read the shared argument table zero-copy from the container and was
57.64 MB instead of ≈83 MB; the pre-rev2 loader rebuilt that table in a
`BTreeMap` of 327 k entries. Revision 3 shrinks VSOP2013 to 52 402 008 B
(52.40 MB) with `u16` indices, `ZERO_S` and interleaved `[S_i, C_i]` pair
planes, and sorts terms by argument index. The benchmark's own
`Planetary::from_bytes` parse (which uses `Verify::Payload`) was historically
100.46 ms for VSOP2013 and 11.64 ms for TOP2013; the P2 load-time A/B
measurements below are the pre-P6 baseline, and the P6 parallel-validation
figures are in [Load-time validation and overlap](#load-time-validation-and-overlap-p6-2026-12).
Loading through `File::dataset` adds the payload SHA-256 pass in the default
`Verify::Payload` mode.

### Schema-6 revision 3 (R5, 2026-12-15)

Measured on the same AMD Ryzen 5 3500U (Zen+, 4C/8T), release profile, pinned
with `taskset`, medians, against the revision-2 baseline. Revision 3 adds
`u16` shared-table indices (max 65 536 arguments), `ZERO_S`/`ZERO_C` logical
zero planes, interleaved `[S_i, C_i]` pair planes for shared linear banks and
stable sorting of planetary terms by argument index.

| Case | rev 3 vs rev 2 |
|---|---:|
| VSOP2013 single-date | **−10.5 %** |
| VSOP2013 batch of 4 dates | **−12.9 %** |
| VSOP2013 batch of 64 dates | **−11.9 %** |
| TOP2013 (all cases) | within noise (±1–2 %) |
| Term sorting alone, VSOP2013 | ~12–15 % |
| Interleaved pair plane, batches | +1.7–3.3 % |
| Load time | unchanged within noise (baseline before P6; see [P6](#load-time-validation-and-overlap-p6-2026-12)) |

Accuracy on the revision-3 containers: the official `.ctl` grid worst
difference is **5.106×10⁻¹¹** (tolerance 5.198×10⁻¹¹) over 308 records and the
long-range Chebyshev vectors worst **4.814×10⁻⁹ au** (tolerance 10⁻⁸ au).

### Multi-date blocking (P1, 2026-12)

VSOP2013 schema-6 revision-2 baseline, AMD Ryzen 5 3500U, release, thin LTO,
measured on 2026-12-14 with the current tree against `HEAD` `fff53fe`.
Complete groups of four dates in
`state_batch`/`states_batch`/`states_for_bodies_batch` use four lanes under
`Strategy::Shared`; `Strategy::Dense` and tails of fewer than four dates keep
the single-date path. Results remain bit-identical to per-date calls. On the
current revision-3 build the `.ctl` worst difference is 5.106×10⁻¹¹ (tolerance
5.198×10⁻¹¹) and the long-range Chebyshev worst is 4.814×10⁻⁹ au (tolerance
10⁻⁸ au). The single-date `state()` hot path is unchanged.

| Case | Before | After | Speed-up |
|---|---:|---:|---:|
| Mercury `state_batch[4]` | 3.12 ms | 1.49 ms | 2.09× |
| Mercury `state_batch[11]` | 7.51 ms | 5.04 ms | 1.49× |
| Mercury `state_batch[64]` | 44.3 ms | 23.4 ms | 1.90× |
| all bodies `states_batch[64]` | 411.7 ms | 210.9 ms | 1.95× |
| `parallel` Mercury `state_batch[512]` | 194.0 ms | 116.3 ms | 1.67× |
| `parallel` all bodies `states_batch[512]` | 2.243 s | 1.060 s | 2.12× |

The public safe primitives used by the blocked path are
`FourDateTrig`, `KernelSet::sin_cos_4dates` and
`KernelSet::sum_terms_4dates` in `octant-series`; see
[`planetary.md`](planetary.md#multi-date-blocking).

### Load-time verification (P2, 2026-12)

These P2 figures are the **baseline before P6** (schema-6 revision-2
containers; the P6 section below measures revision-3 containers against `HEAD`
`6cbbc76`). AMD Ryzen 5 3500U, release, pinned with `taskset`, medians,
2026-12-14, current tree against `HEAD` `fff53fe`, measured on schema-6
revision-2 containers (VSOP2013 57.64 MB). Revision-3 load time was unchanged
within noise at R5, before P6. The P2 changes vectorise the finite/index
validation in `octant-data` (same semantics) and leave the default
`Verify::Payload` unchanged; hot `state()` is unchanged.
`sha2` already selects SHA-NI at run time on x86/x86-64 (1.02 GB/s versus
0.15 GB/s with the software fallback); the `asm` feature is not enabled.

| Path | Before | After | Speed-up |
|---|---:|---:|---:|
| VSOP2013 `Container::parse`, `Verify::Payload` | 85.5 ms | 53.0 ms | 1.61× |
| VSOP2013 `Container::parse`, `Verify::HeaderOnly` | 51.0 ms | 18.1 ms | 2.82× |
| VSOP2013 `open_path_with_verify(Payload)` + `dataset()` | 150.0 ms | 80.2 ms | 1.87× |
| VSOP2013 `open_path_with_verify(HeaderOnly)` + `dataset()` | 63.0 ms | 26.9 ms | 2.34× |
| VSOP87 `File::dataset()`, `Verify::Payload` | 1.83 ms | 1.59 ms | −13 % |
| VSOP87 `File::dataset()`, `Verify::HeaderOnly` | — | 0.62 ms | — |
| ELP2000-82B `File::dataset()`, `Verify::Payload` | 1.57 ms | 1.31 ms | −16 % |
| ELP2000-82B `File::dataset()`, `Verify::HeaderOnly` | — | 0.35 ms | — |

`HeaderOnly` is the explicit opt-in `*_with_verify` path: it skips only the
payload SHA-256 (structural validation, path confinement and mmap/`stat`
checks still run), keeps `payload_verified() == false`, and leaves the digest
to a later `File::verify_payload()`. The default constructors remain
`Verify::Payload` in all three theory crates.

### Load-time validation and overlap (P6, 2026-12)

`octant-data` gained an opt-in `parallel` feature (`rayon = "=1.12.0"`),
propagated by `octant`, `octant-vsop87`, `octant-elp2000` and
`octant-planetary` (the `octant` facade enables it by default; the theory
crates keep it opt-in). With `std` + `parallel`, a container of at least
**2 MiB** with at least **2 sections** validates its independent per-section
checks on the rayon pool; smaller containers, `no_std`, builds without
`parallel` and parser properties/fuzz inputs keep the allocation-free
sequential path. For large `Verify::Payload` parses the payload SHA-256 runs
concurrently with structural validation (`rayon::join`), and structural errors
still take priority over `ChecksumMismatch`. Error order is identical to the
sequential path (first section in table order; cross-section checks stay
sequential). The global pool is sized to physical cores on first use unless
`RAYON_NUM_THREADS`/`RAYON_RS_NUM_CPUS` is set or the application already
initialized rayon.

Conditions: AMD Ryzen 5 3500U (Zen+, 4C/8T), release, `taskset`, six
alternating rounds, medians; baseline `HEAD` `6cbbc76`, schema-6 revision-3
containers (VSOP2013 52 402 008 B, VSOP87A 1 081 280 B, ELP82B 1 134 976 B).
`tiny` is a synthetic parser input.

| Scenario | Before ms | After ms | Speed-up |
|---|---:|---:|---:|
| `tiny.parse.header` | 0.0019 | 0.0019 | 1.00× |
| `tiny.parse.payload` | 0.0024 | 0.0020 | 1.20× |
| `vsop87a.sha256` | 0.6894 | 0.6893 | 1.00× |
| `vsop87a.container.header` | 0.0970 | 0.0950 | 1.02× |
| `vsop87a.container.payload` | 0.7873 | 0.7722 | 1.02× |
| `vsop87a.file.header` | 0.5072 | 0.5082 | 1.00× |
| `vsop87a.file.payload` | 1.2853 | 1.2663 | 1.02× |
| `elp82b.sha256` | 0.7209 | 0.7234 | 1.00× |
| `elp82b.container.header` | 0.0610 | 0.0606 | 1.01× |
| `elp82b.container.payload` | 0.7773 | 0.7785 | 1.00× |
| `elp82b.file.header` | 0.3203 | 0.3202 | 1.00× |
| `elp82b.file.payload` | 1.0899 | 1.0964 | 0.99× |
| `vsop2013.sha256` | 32.9013 | 32.9248 | 1.00× |
| `vsop2013.container.header` | 21.8800 | 7.7187 | **2.84×** |
| `vsop2013.container.payload` | 55.1159 | 34.1923 | **1.61×** |
| `vsop2013.file.header` | 30.1871 | 14.8106 | **2.04×** |
| `vsop2013.file.payload` | 85.4578 | 52.0063 | **1.64×** |

The small VSOP87A and ELP82B containers are below the 2 MiB threshold, so they
stay on the sequential path and remain within noise. Steady-state TOP2013
(6.75 MB, above the threshold) likewise improved:
header 2.77 → 1.09 ms, payload 6.88 → 4.47 ms.

Allocations (counting `GlobalAlloc`, after warm-up): tiny, VSOP87 and ELP
report **0 → 0 bytes**; VSOP2013 `container.header`/`container.payload` go
from 0 to **1 allocation / 42 624 B** (the per-section result vector, one
`Result<u64, DataError>` per section for 592 sections). `File`/`dataset` paths
add 1–2 allocations over the container-only parses. The first parallel
validation in a fresh process also pays the one-off rayon pool initialization
(~2–3 ms).

SHA-256 remains `sha2 = "=0.10.9"` with SHA-NI active. `ring 0.17.14` was
measured at 31.536 ms vs 31.544 ms for `sha2` (no gain); the `sha2`/`asm`
feature uses the same SHA-NI path and adds a C dependency; a custom
single-pass hash was not implemented because the overlap already hides most of
validation (payload ≈ SHA + ~1.3 ms for VSOP2013). The interleaved pair-plane
finite check also scans the contiguous `2 * count` pair plane once instead of
two strided views; zero planes are never scanned.

### Composite system (VSOP2013 + TOP2013 + ELP2000-82B, revision-2 baseline)

`cargo bench -p octant-tests --bench system` exercises
`octant::system::System`: five targets in one call, namely VSOP2013 EMB
(294 426 terms) and Mars (309 140), TOP2013 Uranus (81 272) and Neptune
(41 026), and the ELP2000-82B Moon (37 872), 763 736 terms per date. The
planetary containers are read from `OCTANT_PLANETARY_DIR`; set it explicitly
when both benches run against the same conversion. The `system` bench defaults
to `/tmp/opencode/planetary-out`, while the planetary bench defaults to
`/tmp/octant-planetary-out`; the Moon comes from
`data/elp82b/octant/elp82b.octant`. When a file is absent the bench prints the
missing path and exits successfully. The bench uses
`DataRoot::with_max_file_size` (256 MiB) and passes the files through
`File::open_path`, so it does not depend on the default 128 MiB cap or on which
names the bundled-data allowlist carries.

Measured on 2026-12-14 against the schema-6 revision-2 planetary containers and
ELP2000-82B container on AMD Ryzen 5 3500U (Zen+, 4C/8T), release,
`scaling_governor = performance`, ~2.3–3.4 GHz, loadavg 3–5 on 8 logical CPUs
(noisy machine; the absolute values drift between runs, so compare ratios).
The output matrix is allocated once and reused; each row is the minimum over
short bursts (1-date rows use nine bursts; the 1000-date sweep below used one
burst per mode, `OCTANT_SYSTEM_BENCH_ROUNDS=1`). One date, `ns/state` is the
per-target cost:

| Mode | 1 date | ns/state | 1000 dates | ns/state |
|---|---:|---:|---:|---:|
| `Auto` | 2.255 ms | 451 060 | 1.411 s | 282 126 |
| `Dates` | 3.583 ms | 716 634 | 1.569 s | 313 735 |
| `Targets` | 2.008 ms | 401 671 | 2.059 s | 411 898 |
| `Both` | 1.908 ms | 381 676 | 1.456 s | 291 110 |

With one date `Auto` resolves to `Targets`, so both spread the five targets
over the pool; the `Dates` row is the sequential reference (3.583 ms for the
763 736 terms, ~4.7 ns/term, 1.68× faster than the previous 3.476 ms in the
interleaved A/B run below). At 1000 dates `Auto` (which resolves to `Both` at
this size) is the fastest row at 1.411 s; `Both` and `Dates` are within the
run-to-run spread. `Dates` used to be slower than `Both` because it built a
fresh planetary `Workspace` for every group of every date; the workspace is now
reused per rayon worker through TLS (`states_for_bodies_at_with`), which also
makes `Auto` switch to the flat pair loop once there are enough
`(date, target)` pairs. The bench's `Auto crossover` block measures that switch
on 2–32 dates: with five targets, `Both` was 17–36 % faster than `Dates` from
two dates upwards in this run (2 dates −36.3 %, 4 dates −24.1 %, 8 dates
−21.2 %, 16 dates −17.8 %, 32 dates −17.7 %).

Reusing the caller-owned buffer on 64 dates took 84.42 ms versus 88.73 ms for
`states_batch_vec` (+5.1 %) in the same run, i.e. the zero-fill of a fresh
matrix is around the noise floor at this scale. The 1000-date rows use three
bursts by default to keep the run near 30 s on this laptop; set
`OCTANT_SYSTEM_BENCH_ROUNDS=5` (or more) on a faster machine.

Interleaved A/B comparison of the previous tree (`HEAD`, base binary) and the
current tree (two rounds each, alternating base/current; single-process cases
pinned to CPU 0, parallel `System` cases unpinned), same machine and date:

| Case | Before (HEAD) | Current | Speed-up |
|---|---:|---:|---:|
| 1 date, `Sequential` | 3.476 ms | 2.072 ms | 1.68× |
| 1 date, `Auto` | 2.011 ms | 1.955 ms | ~1.03× (within noise) |
| 64 dates, `Auto` | 82.59 ms | 73.63 ms | 1.12× |
| 1000 dates, `Auto` | 1.332 s | 1.127 s | 1.18× |

The A/B and single-sweep tables are separate runs on the same noisy machine, so
their absolute values differ slightly; both show the same ordering. The P4
subsection below supersedes the long-series `Auto` rows above.

### Composite system multi-date batch (P4, 2026-12, revision-2 baseline)

`System` switches at `BATCH_MIN_DATES = 4` dates (with at least one planetary
target) from per-date scalar calls to the four-date blocked planetary batch
path. `Sequential` walks blocks of at most four dates in request order through
`Planetary::state_batch`/`Elp82b::state_batch` without entering rayon. The
other modes evaluate planetary targets in bounded 256-date staging chunks
through `Planetary::state_batch_parallel_with`, using the calling worker's
`WorkerScratch` workspace; inside each four-date block the shared-table path
fans sections over the pool around one `trig4` table (tuned 512-argument table
fill), then lunar slots are filled through `Elp82b::state_batch` chunks at
`>= 128` dates or a parallel loop over four-date blocks below that. The inner
phases run sequentially inside one rayon worker context (`rayon::join` with an
empty sibling), staying on the same global pool; no second pool is entered.
Memory is bounded per worker: staging is at most 256 states per target, so a
1000-date request does not stage the whole matrix.

Measured on 2026-12-15 on the same AMD Ryzen 5 3500U (Zen+, 4C/8T), release,
thin LTO, schema-6 revision-2 planetary containers and the checkout
ELP2000-82B container, with the external harness `/tmp/opencode/t-p4-bench` and
baseline snapshot `/tmp/opencode/t-p4-before` (`git archive HEAD 9142448`).
Five targets:
VSOP2013 EMB and Mars, TOP2013 Uranus and Neptune, ELP2000-82B Moon. Each
binary was run in three alternating process rounds per mode; each invocation
reports the median of its warmed calls (9 calls for 1–32 dates, 7/5 for 64,
3/2 for 1000), and the table is the median across the three process rounds.
`Sequential` was pinned with `taskset -c 0`; `Auto` was unpinned. Output hashes
were identical between baseline and current for every row (bit-identical
results). The shared machine's load varies; the 1–3-date paths are unchanged by
design, so their ratios are noise, while 4 dates onward use the batch path.

| Dates | `Auto` before | `Auto` after | Speed-up | `Sequential` before | `Sequential` after | Speed-up |
|---:|---:|---:|---:|---:|---:|---:|
| 1 | 2.248 ms | 2.063 ms | 1.09× (noise) | 2.194 ms | 2.170 ms | 1.01× (noise) |
| 2 | 3.776 ms | 3.146 ms | 1.20× (noise) | 4.368 ms | 3.733 ms | 1.17× (noise) |
| 3 | 5.586 ms | 5.487 ms | 1.02× (noise) | 5.668 ms | 5.613 ms | 1.01× (noise) |
| 4 | 5.032 ms | 2.828 ms | 1.78× | 9.408 ms | 4.009 ms | 2.35× |
| 8 | 8.869 ms | 4.661 ms | 1.90× | 15.079 ms | 7.907 ms | 1.91× |
| 16 | 17.934 ms | 8.911 ms | 2.01× | 29.841 ms | 15.843 ms | 1.88× |
| 32 | 33.860 ms | 17.229 ms | 1.97× | 72.370 ms | 31.998 ms | 2.26× |
| 64 | 70.900 ms | 33.485 ms | 2.12× | 148.164 ms | 64.267 ms | 2.31× |
| 1000 | 1 147.485 ms | 527.199 ms | 2.18× | 1 964.321 ms | 1 052.143 ms | 1.87× |

`states_batch_vec` (1000 dates, `Auto`, allocates a fresh output `Vec`) measured
(median of three rounds): 1 083.854 ms before, 521.522 ms after (2.08×), same
output hash. A temporary threshold-2 build confirmed that 2–3 dates do not
benefit from the batch path: on `Auto` it regressed from 3.0→4.1 ms (2 dates)
and 4.3→5.6 ms (3 dates) because a partial block still takes the single-date
planetary path while adding dispatch/staging; 4 dates is the first full
four-lane block and the chosen threshold.

Allocations measured with a counting `GlobalAlloc` after four warm-up calls on
one packed path (allocs / bytes per call); `states_batch` receives a
caller-owned output:

| Case | Baseline | Current |
|---|---:|---:|
| 64 dates `Auto` | 0 / 0 | 0 / 0 |
| 64 dates `Sequential` | 6 / 336 | 0 / 0 |
| 64 dates `states_batch_vec` `Auto` | 1 / 17 920 | 1 / 17 920 |
| 1000 dates `Auto` | 0 / 0 | 0 / 0 |
| 1000 dates `Sequential` | 6 / 336 | 0 / 0 |
| 1000 dates `states_batch_vec` `Auto` | 1 / 280 000 | 1 / 280 000 |

The single `states_batch_vec` allocation is its returned `Vec<SystemState>`
(5 targets × 56 bytes per state); both batch paths and `states_batch_vec` add
no per-call workspace allocations after warm-up (the earlier 2/32 small ~1.5 KB
Rayon-injector allocations from calling every four-date par loop from the main
thread are gone after running the inner phases in one worker context).

## Performance gate

`crates/octant-tests/tests/perf.rs` compares the portable kernel with the
dispatched one in a single process and asserts a ratio, so it does not depend on
the CPU. It is `#[ignore]`d because it is timing sensitive and must run in
release mode:

```bash
cargo test --release -p octant-tests --features bench-kernels --test perf -- --ignored --nocapture
```

Expected output on this machine:

```
dispatched=avx2: scalar 1276.6 µs, dispatched 367.4 µs, speedup 3.48×
```

The threshold is 1.8×: far below the measured 3.6× so a noisy runner cannot turn
it red, and high enough to catch a lost intrinsic or a broken dispatch. The gate
skips itself when no SIMD kernel is available or when the build selected
`scalar`/`reference`.

## Numerical policy

- The kernels use fused multiply-add where available and their own `sin`/`cos`
  polynomials (`scripts/gen_sincos.py`), accurate to 1 ULP.
- Consequences: evaluation may differ by a few ULP between platforms, kernels,
  compiler versions and between `state` and `states_into` (different summation
  order). Tests compare with tolerances, never by bit equality.
- Measured cross-kernel spread over every body of every variant
  (`crates/octant-tests/tests/kernels.rs`): SIMD kernels within `5.7e-14` AU of
  the platform reference on A/C/E, and within `1.6e-10` AU (absolute) on the
  unwrapped `L` component of VSOP87B/D, which reaches `9e4` rad — that is
  `1.7e-15` relative; the portable
  kernel without hardware FMA within `7.3e-12` AU. Velocities within
  `2.3e-13` AU/day. The `vsop87.chk` oracle tolerance is `1e-8` AU and
  `5e-10` AU/day.
- The **data** are reproducible: `xtask check` guarantees that the `.octant`
  files are rebuilt byte-for-byte from the raw series, and `A` is computed as
  `sqrt(S² + K²)` rather than platform-specific `hypot`.

## Running records

Record machine, toolchain, governor, kernel name (`Dataset::kernel_name`) and the
data archive SHA-256 next to any published numbers; absolute numbers are
meaningless without them. This laptop throttles hard: a 15 % spread between runs
is normal, which is why the design targets ratios.

## Shared kernels (`octant-series`, v0.4)

The `sin`/`cos` kernels, their coefficients, the range reduction and the SIMD
dispatch moved out of the three theory crates into `octant-series`. The theory
crates keep their own term loops and call `KernelSet::linear_phase` (VSOP87,
ELP perturbations, planetary shared) and `KernelSet::multi_arg_phase` (ELP main
problem); `KernelSet::sin_cos_batch` remains the whole-batch entry point. The
VSOP87 unaligned/foreign-endian fallback decodes terms into stack buffers in
chunks of **16** (`TERM_CHUNK` in `crates/octant-vsop87/src/eval/mod.rs`), not
32. The workspace `unsafe` allowlist is now three files / five
`#[allow(unsafe_code)]` attributes (see [architecture B10](architecture.md)):
`octant-data/src/mmap.rs` (1), `octant-data/src/container.rs` (3 zero-copy
`as_slice` helpers: `F64Array`/`I16Array`/`U16Array`) and
`octant-series/src/sincos/x86.rs` (1); the earlier two-file count predates the
`I16Array`/`U16Array` helpers.

AVX2 256-bit remains the primary path after the move: `Strategy::select` still
returns `Strategy::Avx2` first when AVX2+FMA is present, with SSE4.1 and scalar
as fallbacks. The regression below is in the theory-side phase accumulation, not
in the dispatch choice.

Measured before/after on the same machine and data (minimum of several bursts;
run-to-run spread on this laptop is ±5 %):

| Case | before | after | delta |
|---|---|---|---|
| VSOP87A Earth `state` | 31.5 µs | 32.5 µs | +3.1 % |
| VSOP87A Saturn `state` | 64.8 µs | 68.0 µs | +4.9 % |
| VSOP87A Neptune `state` | 23.2 µs | 24.9 µs | +7.3 % |
| VSOP87A Venus `state` | 21.0 µs | 23.7 µs | +12.9 % |
| VSOP87A `states_for_bodies_into` (9 bodies) | 376 µs | 380 µs | +1.1 % |
| VSOP87A `states_into` (12 epochs) | 293 µs | 327 µs | +12 % |
| Planetary VSOP2013 all bodies (shared) | 5.19 ns/term | 5.68 ns/term | +9.4 % |
| Planetary TOP2013 all bodies (shared) | 4.16 ns/term | 4.17 ns/term | +0.2 % |
| Planetary VSOP2013 all bodies (dense, test-only) | 16.3 ns/term | 19.6 ns/term | +20 % |
| ELP2000 `state` (schema-3, superseded) | 375 µs | 533 µs | **+42 %** |

The ELP row is historical: the crate now reads the schema-6 revision-3 banks
directly and evaluates a state in **143.2 µs** with AVX2 (~3.8 ns/term), i.e.
faster than both schema-3 figures. The planetary rows are pre-rev2 (schema-5)
baselines; the revision-2 figures are in the Planetary series section above and
the current revision-3 deltas are in
[Schema-6 revision 3](#schema-6-revision-3-r5-2026-12-15). The container
revision changes where the shared argument table comes from and how the planes
are packed, not the shared-kernel comparison, so the delta is expected to
remain within noise.

Why the schema-3 ELP2000 path regressed: its phase accumulation multiplied 13 fundamental
arguments into both the phase and the rate for every term — about 26 multiply-add
pairs per term. The old kernel kept that in AVX2 registers four lanes wide; with
the loop back in the theory crate (compiled for the baseline ISA) the same code
runs two lanes wide at best and spills its phases through a buffer. This is the
theory-side phase loop, not the `sin`/`cos` dispatch: the shared AVX2 kernel is
still selected and still evaluates four arguments per call. The `sin`/`cos` part
is unchanged (5.9 ns/term, measured in isolation); swapping the kernel for the
portable one moves the state from 533 µs to 750 µs, which is what the
out-of-line AVX2 batch buys back.

The batch-by-date kernel (`states_into`) pays for three scratch buffers per
chunk, which is the 12 %: it was previously fused with the coefficient loads. The
per-body variation (`Venus` +13 % versus `Saturn` +5 %) follows the section
count: short sections amortise the per-chunk buffer initialisation over fewer
terms.

Recovering the old ELP2000 path required moving its lane loop into
`octant-series` as a shared multi-argument bank kernel. That is exactly what the
schema-6 migration (now revision 3) did: the main problem calls
`KernelSet::multi_arg_phase` and the perturbations call
`KernelSet::linear_phase`, so the theory crate stays on the three-file
`unsafe` allowlist (five `#[allow(unsafe_code)]` attributes, see architecture
B10) and no core kernel lives in `octant-elp2000`.
