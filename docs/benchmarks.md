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
cargo bench -p octant-tests --bench prepared                  # prepared (SoA) vs borrowed dataset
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

### Prepared (SoA) dataset (variant A)

`crates/octant-tests/benches/prepared.rs` compares `Dataset::state` and
`Dataset::states_into` against the opt-in `PreparedDataset` from
`Dataset::prepare`:

```bash
cargo bench -p octant-tests --bench prepared
cargo bench -p octant-tests --bench prepared -- --sample-size 40 --measurement-time 2.5
```

`prepare` copies every term into three `f64` columns once (24 bytes per term,
~1 MiB for ~43 000 terms) and removes both the per-call section decode and the
per-vector `AoS -> SoA` transpose. Same machine and build as above; ratios are
the stable part, the absolute times move with the governor.

| Case | borrowed (AoS) | prepared (SoA) | delta |
|---|---:|---:|---:|
| Earth `state`, 1 date (3 538 terms) | 24.2 µs | 20.3 µs | **+16.0 %** |
| Venus `state`, 1 date (2 357 terms) | 16.0 µs | 13.6 µs | **+14.5 %** |
| Saturn `state`, 1 date (7 512 terms) | 47.2 µs | 41.0 µs | **+13.1 %** |
| Earth `states_into`, 64 dates | 1.141 ms | 1.167 ms | −2 % |
| Venus `states_into`, 64 dates | 807 µs | 795 µs | +1 % |
| Saturn `states_into`, 64 dates | 2.476 ms | 2.499 ms | −1 % |

The single-date gain is the transpose the kernel no longer performs: on this
Zen+ APU the polynomial dominates the loop, so ~15 % is what a transpose costs
there (a desktop Zen 2+ splits 256-bit ops differently and the share can grow).
Repeat runs move Saturn between 13 % and 18 %; the three-body average stays at
**~15 %**. The 64-date batch is **neutral by construction**: it already keeps
four epochs in the four lanes, so there was never a transpose to remove — only
the section decode, which is small next to the `sin`/`cos` work and is offset by
the plan indirection. The batch therefore stays a wash, not a win; do not expect
the single-date number there.

`--features force-scalar` is where the copy pays the most: on the portable kernel
each term is decoded byte by byte (`f64::from_le_bytes` from eight `u8` loads),
while the prepared columns are plain `f64` slices.

| Case, `force-scalar` | borrowed | prepared | delta |
|---|---:|---:|---:|
| Earth `state`, 1 date | 122.7 µs | 79.3 µs | **+35 %** |
| Venus `state`, 1 date | 88.1 µs | 44.9 µs | **+49 %** |
| Saturn `state`, 1 date | 287.7 µs | 146.6 µs | **+49 %** |

### Planetary series (VSOP2013, schema-6 revision 2)

`cargo bench -p octant-planetary` with the containers in
`OCTANT_PLANETARY_DIR` (default `/tmp/opencode/planetary-schema6rv2`). All nine
bodies at one date, 11 dates of the `.ctl` grid, 2 607 947 terms, 327 677
distinct arguments (7.96× reuse).

**The figures below are a pre-rev2 baseline**, measured on schema-5 containers.
Revision 2 keeps the same evaluation loop and only relocates the shared
`(φ0, φ1)` table into the container, so the hot path is expected to stay within
run-to-run noise. A dedicated rev2 run will publish the final numbers.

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

Load time is not comparable across revisions. The pre-rev2 figure decomposed
into ≈84 ms of payload SHA-256, ≈16 ms of structural validation and ≈128 ms
building the shared argument table in a `BTreeMap` of 327 k entries. Revision 2
reads that table zero-copy from the container — the third component is gone —
and the container is 57.64 MB instead of ≈83 MB. A rev2 load measurement is
pending and will be recorded separately.

### Composite system (VSOP2013 + TOP2013 + ELP2000-82B)

`cargo bench -p octant-tests --bench system` exercises
`octant::system::System`: five targets in one call, namely VSOP2013 EMB
(294 426 terms) and Mars (309 140), TOP2013 Uranus (81 272) and Neptune
(41 026), and the ELP2000-82B Moon (37 872), 763 736 terms per date. The
planetary containers are read from `OCTANT_PLANETARY_DIR`; set it explicitly
when both benches run against the same conversion. The `system` bench defaults
to `/tmp/opencode/planetary-out`, while the planetary bench defaults to
`/tmp/opencode/planetary-schema6rv2`; the Moon comes from
`data/elp82b/octant/elp82b.octant`. When a file is absent the bench prints the
missing path and exits successfully. The bench uses
`DataRoot::with_max_file_size` (256 MiB) and passes the files through
`File::open_path`, so it does not depend on the default 128 MiB cap or on which
names the bundled-data allowlist carries.

These composite numbers were also recorded with schema-5 containers and are a
**pre-rev2 baseline**. The evaluation path is unchanged, so they are expected to
hold within the run-to-run spread, but the final rev2 measurement is separate.

The output matrix is allocated once and reused; each row is the minimum over
short bursts (run-to-run spread on this laptop is ±10–15 %, so read the ratios).
One date, `ns/state` is the per-target cost:

| Mode | 1 date | ns/state | 1000 dates | ns/state |
|---|---:|---:|---:|---:|
| `Auto` | 2.2 ms | 436 000 | 1.65 s | 331 000 |
| `Dates` | 3.9 ms | 783 000 | 1.71 s | 341 000 |
| `Targets` | 2.1 ms | 423 000 | 2.26 s | 453 000 |
| `Both` | 1.9 ms | 389 000 | 1.70 s | 340 000 |

With one date `Auto` resolves to `Targets`, so both spread the five targets
over the pool; the `Dates` row is the sequential reference (3.9 ms for the
763 736 terms, 5.1 ns/term). At 1000 dates the whole matrix is 1.65–2.3 s:
`Both` and `Dates` are now within noise of each other, and `Auto` (which
resolves to `Both` at this size) is the fastest row. `Dates` used to be about
15 % slower than `Both` because it built a fresh planetary `Workspace` for every
group of every date; the workspace is now reused per rayon worker
(`states_for_bodies_at_with`), which also makes `Auto` switch to the flat pair
loop as soon as it has a handful of `(date, target)` pairs. The bench's
`Auto crossover` block measures that switch on 2–32 dates: with five targets,
`Both` is up to about 30 % faster than `Dates` from two dates upwards (at eight
dates the two are within noise).

Reusing the caller-owned buffer changes the 64-date call by only ±3 %
(105–107 ms) versus `states_batch_vec`, i.e. the zero-fill of the fresh matrix
is below the noise floor at this scale. The 1000-date rows use three bursts by
default to keep the run near 30 s on this laptop; set
`OCTANT_SYSTEM_BENCH_ROUNDS=5` (or more) on a faster machine.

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

The planetary rows are pre-rev2 (schema-5) baselines. The container
revision changes only where the shared argument table comes from, not the
shared-kernel comparison, so the delta is expected to remain within noise.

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
