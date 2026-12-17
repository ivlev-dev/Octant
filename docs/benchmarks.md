# Benchmarks

Criterion benchmarks live in `crates/octant-tests/benches/eval.rs`
(`harness = false`, `[[bench]] name = "eval"`). The composite-system bench is
`crates/octant-tests/benches/system.rs` (`[[bench]] name = "system"`).
`octant-elp2000` and `octant-planetary` have their own benches. CI checks that
they compile (`cargo bench --no-run`); numbers are collected manually.

## Running

```bash
cargo bench -p octant-tests                                  # analytical theories, default kernel
cargo bench -p octant-tests --features parallel              # rayon batch groups
cargo bench -p octant-tests -- a/j2000/state/Earth           # one case
cargo bench -p octant-tests --no-default-features            # portable kernels only
cargo bench -p octant-tests --bench system                   # composite System (needs planetary + ELP data)
cargo bench -p octant-elp2000 --features bench-kernels,parallel
cargo bench -p octant-planetary                              # needs OCTANT_PLANETARY_DIR
```

The `bench-kernels` feature (on by default in `octant-tests`) exposes
`Dataset::kernel_name` and `Dataset::state_with_kernel`, which the `kernels`
group uses to force each backend. It is a measurement hook, not stable API.

## Environment and data

Development machine for the recorded tables: AMD Ryzen 5 3500U (Zen+, 4C/8T),
Linux x86_64, release profile, rustc 1.100.1, AVX2 + FMA selected. The machine
is noisy (governor/frequency/load), so read ratios and record machine,
toolchain, governor, `kernel_name()` and data/archive SHA-256 next to any
published absolute number. The historical tables used
`scaling_governor = conservative` (2.1 GHz max, 1.1–1.5 GHz during runs) or
`performance` (~2.3–3.4 GHz, loadavg 3–5); absolute values across regimes are
not comparable.

Data environments: `OCTANT_PLANETARY_DIR` (default
`/tmp/octant-planetary-out` for `octant-planetary`, `/tmp/opencode/planetary-out`
for `system`), `OCTANT_PLANETARY_DATA` (raw `.ctl`, default
`/tmp/octant-planetary-data`), `OCTANT_SYSTEM_BENCH_ROUNDS`.
`octant-spk`/`octant-jpl` real-kernel checks take `OCTANT_JPL_DE440S`; converted
containers live outside the repository (local cache
`~/.cache/jpl-converted`).

## Universal v4 regression (analytical)

Baseline: master `6b6d58b` (before the universal v4 migration) vs the current
v4 tree, dual-harness measurement, quiet run, minimum of 9 bursts, nanoseconds.
The section record grew from 112 to 128 bytes and analytical bank payloads were
unchanged, so expected differences are only section-table parsing and
file-size/align effects.

Summary:

- existing theory evaluation, `System`, and load time stay within noise
  (ratios 0.90–1.06); isolated outliers on the noisy host were re-measured and
  returned to the normal range;
- `parse_header` on VSOP grew **+2–5 %** because of 128-byte section records;
- committed container sizes grew **+0.03–0.22 %** (VSOP87 5 296 256 → 5 307 712
  B; ELP82B 1 134 976 → 1 135 552 B; planetary 115 371 456 → 115 402 560 B).

Representative cases (before → after, ratio):

| Case | Before | After | Ratio |
|---|---:|---:|---:|
| VSOP87A Earth `state` | 22.15 µs | 21.38 µs | 0.966 |
| VSOP87A `states_into` 64 dates | 1.422 ms | 1.439 ms | 1.012 |
| ELP2000-82B `state` | 235.1 µs | 237.3 µs | 1.009 |
| ELP2000-82B `state_batch` 64 dates | 15.13 ms | 15.47 ms | 1.022 |
| Planetary `state_with` (Mercury) | 1.385 ms | 1.385 ms | parity |
| Planetary `state_batch` 4 dates | 3.422 ms | 3.415 ms | 0.998 |
| Planetary `state_batch` 64 dates | 55.49 ms | 58.69 ms | 1.057 (noise; repeat in norm) |
| Planetary `state_batch` 512 dates, `parallel` | 299.7 ms | 307.5 ms | 1.026 |
| `System` 1000 dates `Auto` | 2.566 s | 2.347 s | 0.915 |
| `System` 1000 dates `Sequential` | 2.174 s | 2.132 s | 0.981 |
| Load VSOP2013 `Container::parse`, `Payload` | 53.29 ms | 53.11 ms | 0.997 |
| Load VSOP2013 `Container::parse`, `HeaderOnly` | 12.56 ms | 12.16 ms | 0.968 |
| Load VSOP2013 `File::dataset`, `Payload` | 78.58 ms | 74.55 ms | 0.949 |
| Load VSOP2013 `File::dataset`, `HeaderOnly` | 22.76 ms | 20.59 ms | 0.905 |
| Load VSOP87 `File::dataset`, `Payload` | 2.315 ms | 2.342 ms | 1.012 |
| Load VSOP87 `File::dataset`, `HeaderOnly` | 1.012 ms | 1.030 ms | 1.018 |
| Load ELP82B `File::dataset`, `Payload` | 2.071 ms | 2.060 ms | 0.995 |

Accuracy is unchanged: `vsop87.chk` oracle **420/420**; planetary official
`.ctl` grid worst **5.106e-11** (tolerance `5.198e-11`); long-range Chebyshev
vectors worst **4.814e-9 au** (tolerance `1e-8 au`); ELP2000-82B Table H worst
**5.241e-6 km** (tolerance `1e-5 km`).

## JPL numerical v4 (historical layout comparison)

The numerical reader evaluates `OCTNUM4` banks with O(1) uniform-grid indexing
and four-lane kernels in `octant-series` (`chebyshev_eval_4dates`,
`chebyshev_eval_4queries`, `chebyshev_eval_4queries_state`; AVX2+FMA primary,
SSE4.1/scalar fallbacks, runtime dispatch; `force-scalar` pins scalar). The
table below is the historical comparison against the former Chebyshev container
layout; it is **not** the current optimization baseline (see O1/O2 below,
whose baseline is commit `a8f1cbf`).

| Case | Speed-up vs former Chebyshev reader |
|---|---:|
| `de440s` single state | **3.7×** |
| Batch of 4 dates | **8.8–10.7×** |
| Batch of 64 dates | **8.8–10.7×** |
| Batch of 1024 dates | **8.8–10.7×** |
| AVX2 vs scalar kernel on batches | **~1.6–1.7×** |

The batch range covers the measured 4/64/1024-date cases on `de440s` (which
shrank from ~40.3 MB in the former Chebyshev layout to 33 328 640 B in v4; SPK input 32 726 016 B).

Historical conversion throughput (streaming `cargo xtask spk convert`, earlier
`1 MiB BufWriter` implementation, same host; current pipeline numbers are in O2):

| Input | SPK bytes | Output | Time | MaxRSS |
|---|---:|---:|---:|---:|
| `de440s.bsp` | 32 726 016 | 33 328 640 B (`de440s.octant`) | — | — |
| `de441_part-1/2.bsp` | ~3.3 GB | 3 374 421 632 B (2 parts merged, 16 sections) | **40.3 s** | **3.23 GB** (includes mmap input pages) |

Peak memory is dominated by mapped input pages, not by a full in-memory copy.
Accuracy: `de440s`/`de440` vs JPL Horizons gives Earth J2000 position difference
**3.73e-14 AU** (0.0056 m), Mars 2025 **0.158 m**, Moon 2025 **2.003 m**
(dominated by DE440s vs DE441 fit/model differences, not the evaluator).

## O1 — numerical evaluation/SIMD optimization

Baseline: commit `a8f1cbf` (parent of the optimization work), release build,
`taskset` pinning, 9 alternating baseline/candidate rounds per case. The host
was **heavily loaded (loadavg 12–20)** during these runs, so absolute values are
indicative only; read the ratios and their order of magnitude, not clean
absolute timings.

What changed:

- precomputed graph paths: all-pairs shortest paths for graphs with ≤ 64 nodes
  (direct-edge fallback for larger containers), plus a compact `FastPathCache`
  in `Workspace` for short paths;
- `ChebFast`: zero-copy view of a Chebyshev bank with precomputed record
  offsets/steps/inverse radius and records, O(1) uniform index (no `floor`/
  `while`);
- `Workspace` caches: `FastPathCache`, Hermite window plan/Newton
  coefficients, tabular and MDA brackets, and parsed MDA records;
- const-generic AVX2+FMA Clenshaw for `K = 1..16` with 3-component kernels
  (`chebyshev_eval_3comp_*`, 4-date/4-query variants), runtime dispatch once
  through `ChebKernel`;
- `states_many`/batch fast paths without BFS or repeated validation;
- `EquinoctialFast` precomputation, inverse-denominator tables for Hermite/MDA,
  and plane reads via `as_slice` instead of `get`;
- no new `unsafe` blocks or `#[allow(unsafe_code)]`: SIMD stays in the existing
  `octant-series/src/sincos/x86.rs` (with safe dispatch in `chebyshev.rs`).

Representative ratios (baseline → candidate; min/median where noted):

| Case | Before | After | Ratio |
|---|---:|---:|---:|
| `de440s` single `state`, no Workspace (min/median) | 1621 / 2127 ns | 191 / 223 ns | **8.5× / 9.5×** |
| `de440s` single `state`, Workspace (min/median) | 777 / 899 ns | 162 / 192 ns | **4.8× / 4.7×** |
| `de440` single, no Workspace / Workspace | — | — | **8.5× / 4.9×** |
| Moon, Workspace | — | — | **~4.3–5.4×** |
| Mars, Workspace | — | — | **~2.6–4.5×** |
| `de440s` batch 4 (same/cross) | — | — | **2.8–3.2×** |
| `de440s` batch 64 | — | — | **2.7×** |
| `de440s` batch 1024 | — | — | **2.75–3.3×** |
| `states_many` 4 bodies × 1 date | — | — | **7.3–9.5×** |
| `states_many` 4×4 grouped / interleaved | — | — | **3.4–3.6× / 6.4–6.5×** |
| `mar099s` / `jup349` | — | — | **2.5–4.1× / 2.5–4.6×** |
| `codes_300ast` (Tabular), Workspace / batch 64 | — | — | **8.2–8.5× / 6.5–6.9×** |
| `sat393_daphnis` (Elements), Workspace / batch 64 | — | — | **2.1× / 1.35×** |
| `ison` (MDA), Workspace / batch 64 | — | — | **2.2× / 1.8×** |
| `siding_spring_s46` (MDA) | — | — | **~1.8×** |
| `c2013a1` single / batch 1024 | — | — | **3.1–3.7× / ~1.9×** |
| AVX2 vs candidate scalar, single / batch | — | — | **~4.1× / 2.0–3.1×** |

Accuracy: 2675 states compared baseline vs candidate across all real containers;
`worst_abs = 9.54e-7 km` (`de440s`/`de440`), relative difference
`≤ 1.75e-13` (Tabular); `sat393`/`ison` are exact (0 difference), `juno`
`1.78e-15`. Tests and Horizons checks pass. Analytical `sincos`/VSOP/ELP/perf
instruction counters are unchanged (ELP/VSOP counters identical).

Trade-offs: a cold one-shot Tabular evaluation **without** `Workspace` is
about **1.45× faster**; with `Workspace` it is ~**8×** (window cache). The
`Workspace` struct grew by ~3–4 KB, and const-generic specialization increased
code size and compile time.

## O2 — loading and converter optimization

Same caveat: paired median measurements on the loaded host; treat ratios as
order-of-magnitude signals, not clean absolutes.

What changed:

- chunked parallel validation of numerical record banks
  (`validate_record_payloads_parallel` / `validate_finite_region_parallel`)
  for `ChebUniformFixed`, `ChebVelocity`, `MDA` and SoA `Tabular`, only with
  `std` + `parallel`, a bank ≥ 1 MiB, and `> 1` worker thread; small,
  sequential, `no_std` and fuzz inputs keep the allocation-free sequential
  loop. A failure reports the lowest failing byte offset as `CorruptSection`
  deterministically;
- `all_finite_slice` remains the auto-vectorisable 8-element loop (manual
  bit-twiddling / 16-wide variants were measured slower and rejected);
- `File::ephemeris()` in `octant-spk`/`octant-jpl` parses and validates once
  (`Ephemeris::from_container`, `OnceLock` caching `Ok`/`Err`, removing the
  double parse in `Payload` mode);
- the `xtask` converter hashes input SHA-256 in background scoped threads
  concurrently with parsing/writing, and hashes/writes the output in a
  dedicated worker through 4 MiB staging buffers (producer/consumer); the
  output stays byte-identical.

| Case | Before | After | Ratio |
|---|---:|---:|---:|
| DE440s `File::open+ephemeris` | 43.5 ms | 35.1 ms | **1.29×** |
| DE440 `File::open+ephemeris` | 232 ms | 175 ms | **1.47×** |
| DE441 `parse Payload` | 4245 ms | 3804 ms | **~1.11×** (min 3229 → 2959) |
| DE441 `File::open+ephemeris` | 3731 ms | 3698 ms | median in noise (min 3423→2855 ms, **1.20×**) |
| DE440s/440/441 `HeaderOnly` | — | — | **0.97–1.03×** (noise) |
| Chunked path: `c2013a1` | 30.4 ms | 13.6 ms | **2.2×** |
| Chunked path: `sat480` | 36.1 ms | 15.2 ms | **2.4×** |
| Chunked path: `sat393_daphnis` | 0.104 ms | 0.032 ms | **~3.3×** |
| Chunked path: `ison` | 0.89 ms | 0.11 ms | **~8×** |
| Convert `de440s` | 0.50 s | 0.33 s | **1.5×** |
| Convert `de440` | 1.66 s | 0.82 s | **2×** (3.7× at lower load earlier) |
| Convert `de441` | 71.1 s | 51.3 s | **1.39×** (earlier baseline ~61 s) |

Notes:

- Output RSS did not grow (~3.25 GB for DE441, dominated by the mmap input).
- SHA-256 remains sequential (~1.5–1.6 GB/s with SHA-NI), which bounds the
  `Payload` speed-up without changing the contract.
- With a cold page cache, `File` wins ~1.26× (DE440).
- Analytical `File::dataset` was not changed (within noise).
- Tests: workspace + `xtask` 94 + `fuzz_like` 100 + `no_std` + rustdoc are green;
  committed data/archive sizes do not change.

## Historical analytical records

## Historical analytical records

The following records predate v4 and are retained as context; they were
measured on earlier analytical bank layouts with the same `octant-series`
kernels. The v4 regression above is the current gate.

### Shared kernels (`octant-series`)

Own 1-ULP Remez `sin`/`cos`, range reduction, AVX2 256-bit primary (4×`f64`)
with SSE4.1 (2×`f64`) and scalar fallbacks, `Reference` only for non-finite or
`> LIMIT = 1e8` rad argument bounds. v0.1→v0.4 extraction of the shared kernels
kept the ordering AVX2 first; measured A/C/E kernel spread vs platform reference
`≤5.7e-14 AU`, absolute L spread on unwrapped B/D `≤1.6e-10 AU` (1.7e-15
relative), portable without hardware FMA `≤7.3e-12 AU`; velocities
`≤2.3e-13 AU/day`.

### VSOP87 single body, kernel comparison (historical)

Ryzen 5 3500U, release, AVX2+FMA. Throughput moved from ~18–19 Mterm/s (v0.1)
to ~115 Mterm/s; Earth `state` 195 µs → 31.7 µs (`avx2`), `sse4.1` 32.5 µs,
`scalar` 87.9 µs, `reference` 201 µs. Batch 9 bodies sequential 376 µs vs
`parallel` 128 µs (rayon). The `vsop87.chk` oracle tolerance is `1e-8 AU` and
`5e-10 AU/day`.

### ELP2000-82B (historical)

`state` ≈ 143.2 µs with AVX2 (~3.8 ns/term, 37 872 terms), 48–143 µs range
depending on run; portable four-lane kernel 583 µs, scalar 728 µs, official
Fortran scalar 1 840 µs. Grid checks: notice Table H **5.241e-6 km**; official
`ELP82B_2` 1800–2200 `2.636e-6 km`, `J2000 ± 4000` `1.951e-5 km`, median
`1.491e-7 km`; kernel spread `≤9.895e-10 km` (positions) and `≤2.328e-10
km/day` (velocity).

### Planetary theories (historical)

`Shared` strategy evaluates `sin`/`cos` once per distinct argument (reuse
7.96× on VSOP2013, 12.36× on TOP2010); `Dense` evaluates four consecutive terms
per call (~3× slower, bit-identical). Multi-date blocking of four dates and
`parallel` batch paths were introduced and measured earlier:
Mercury `state_batch[4]` 3.12 → 1.49 ms (2.09×), `states_batch[64]` all bodies
411.7 → 210.9 ms (1.95×), `parallel` `states_batch[512]` 2.243 → 1.060 s
(2.12×). Load-time P2/P6 history (vectorised validation, parallel validation
with SHA overlap) reduced VSOP2013 `container.payload` from 55.12 → 34.19 ms
(1.61×) and `file.payload` from 85.46 → 52.01 ms (1.64×); VSOP87/ELP containers
stay below the 2 MiB threshold and on the sequential allocation-free path.

The scheduled official `.ctl` reference workflow and its data-free synthetic
counterpart are described in [`planetary.md`](planetary.md) and
[`data.md`](data.md).

## Performance gate

`crates/octant-tests/tests/perf.rs` compares the portable kernel with the
dispatched one in a single process and asserts a ratio, independent of host
speed. It is `#[ignore]`d:

```bash
cargo test --release -p octant-tests --features bench-kernels --test perf -- --ignored --nocapture
```

Expected output on the reference laptop:

```text
dispatched=avx2: scalar 1276.6 µs, dispatched 367.4 µs, speedup 3.48×
```

The threshold is 1.8×: low enough that a noisy runner does not fail, high
enough to catch a lost intrinsic or broken dispatch. The gate skips itself
when no SIMD kernel is available or when the build selected `scalar`/`reference`.

## Numerical policy

- Kernels use fused multiply-add where available and their own `sin`/`cos`
  polynomials (`scripts/gen_sincos.py`, 1 ULP) and Chebyshev Clenshaw/derivative
  recurrences.
- Evaluation may differ by a few ULP between platforms, kernels, compiler
  versions and between `state` and batch methods (different summation order).
  Tests compare with tolerances, never bit equality across kernels/platforms;
  data containers are byte-for-byte reproducible.
- The `vsop87.chk` oracle tolerance is `1e-8 AU` / `5e-10 AU/day`; planetary
  `.ctl` tolerance `5.198e-11`, long-range `1e-8 au`; ELP Table H `1e-5 km`;
  DE/Horizons checked at metre-level differences dominated by kernel fit.
