# Benchmarks

Criterion benchmarks live in `crates/octant-tests/benches/eval.rs`
(`harness = false`, `[[bench]] name = "eval"`). CI only checks that they
compile (`cargo bench --no-run`); numbers are collected manually.

## Running

```bash
cargo bench -p octant-tests                                  # default kernel
cargo bench -p octant-tests --features parallel               # rayon batch groups
cargo bench -p octant-tests -- a/j2000/state/Earth            # one case
cargo bench -p octant-tests -- 'A/(kernels|batch)'            # new groups only
cargo bench -p octant-tests --no-default-features             # portable kernels only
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

Machine: AMD Ryzen 5 3500U (Zen+, 4C/8T), `scaling_governor = conservative`,
`scaling_max_freq = 2.1 GHz`, frequency during the runs 1.1–1.5 GHz,
Linux x86_64, rustc 1.100.1, release profile, AVX2 + FMA selected.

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

The date batch runs four epochs per pass: it loads each `A`, `B`, `C` once and
keeps the four epochs in the four lanes, so it needs no 3×4 transpose. It reaches
138 Mterm/s versus 113 Mterm/s for the single-epoch kernel.

### Planetary series (VSOP2013, schema 5)

`cargo bench -p octant-planetary` with the containers in
`OCTANT_PLANETARY_DIR` (default `/tmp/opencode/planetary-out`). All nine bodies
at one date, 11 dates of the `.ctl` grid, 2 607 947 terms, 327 677 distinct
arguments (7.96× reuse):

| Path | ns/term | µs per date | Speed-up |
|---|---:|---:|---:|
| platform `sin`/`cos` per term (`Dense` + libm) | 52.7 | 137 500 | 1× |
| `Dense`, AVX2 four-term lanes | 17.2 | 44 800 | 3.1× |
| **`Shared`, AVX2 four-argument lanes** | **5.2** | **13 600** | **10.1×** |
| `states_batch` (all bodies × dates) | 5.2 | 13 600 | 10.1× |
| `state_batch`, 512 dates, `parallel` (8 threads) | 2.3 | 637 | 21.6× |
| one body (Mercury, 272 360 terms) | 5.4 | 1 460 | — |

TOP2013 reaches 4.1 ns/term (1 370 µs per date, 9.74× reuse). The argument
sharing matters more than the four-lane kernel here: the vector `sin`/`cos`
alone is worth ~2×, while evaluating one phase per 8–12 terms removes most of
the transcendental work. The `parallel` feature spreads `state_batch` dates over
a rayon pool; on this 8-thread container the batch is memory-bound and reaches
about 2.4× (2.3 ns/term for VSOP2013; TOP2013 reaches 0.9 ns/term because the
336 k-term container stays in cache).

Load time for the 83 MB VSOP2013 container is ≈230 ms: 84 ms of payload
SHA-256, 16 ms of structural validation and ≈128 ms building the shared argument
table (`BTreeMap` of 327 k entries). The table can be built lazily if that cost
ever matters.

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
crates keep their own term loops and call `KernelSet::sin_cos_batch` once per
32-term chunk; the workspace `unsafe` count dropped from four to two.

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
| ELP2000 `state` | 375 µs | 533 µs | **+42 %** |

Why ELP2000 regresses: its phase accumulation multiplies 13 fundamental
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

Recovering ELP2000 requires one of:

1. moving the ELP lane loop into `octant-series` as a shared multi-argument bank
   kernel (the v2 bank layout is shared with the planetary theories anyway);
2. allowing a third `unsafe` site for ELP's fused kernel;
3. accepting the regression.

Option 1 is the one that keeps the two-site invariant; it is a follow-up because
the planetary argument table and batch traits are scheduled for the next stage.
