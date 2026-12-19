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
containers live outside the repository. Current v5 caches:
`~/.cache/jpl-converted-v5` (15 files; content and states bit-for-bit identical
to v4 compact) and `~/.cache/v5-planetary`; the v4 compact and 64-byte-padded
comparison outputs (`~/.cache/jpl-converted-compact`,
`~/.cache/jpl-converted-v4pad`) are historical baselines.

## Y2 — container v5 (chunked SHA-256) and SHA-NI converter (current)

Release, paired runs on the noisy development host (ratios/order, not clean
absolutes; host load varied). Format v5 keeps the section/bank content
byte-for-byte and replaces the whole-payload SHA-256 with a 4 MiB chunk tree
(chunk table after content, domain-separated root in `payload_sha256`).
`Container::parse(Verify::Payload)` hashes chunks concurrently on rayon when
`std` + `parallel` and `chunk_count > 1`; single-chunk, `no_std` and
no-`parallel` builds stay sequential and allocation-free. SHA-256 now comes
from pinned `sha2 = "=0.10.9"` with runtime SHA-NI (measured ~1 409 MB/s on
this host; portable fallback otherwise, no `asm` feature).

Load (`v4` baseline → `v5`, all paired, release; `HeaderOnly` and state
evaluation are in noise / no regression):

| Case | v4 (ms) | v5 (ms) | Ratio |
|---|---:|---:|---:|
| DE441 `Container::parse` `Payload` | 2254.6 | 832.1 | **2.71×** |
| DE441 `Ephemeris::from_bytes` | 2200.4 | 788.6 | 2.79× |
| DE441 `File::open_path`+`ephemeris` | 2305.3 | 852.0 | 2.71× |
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

Chunk scaling isolated on DE441: single-thread `Payload` ~2520 ms → 8-rayon
~557 ms (**4.53×**), 4 threads ~754 ms; the paired 2.71× includes structural
validation and file I/O outside hashing. DE441 content is 3 130 220 992 B;
v5 adds 747 chunks × 32 B + padding = **+23 936 B** (3 130 244 928 B).
VSOP87 files each gain +64 B; ELP82B +64 B; archived analytical content bytes
are unchanged.

Converter (`cargo xtask spk convert`, SHA-NI + streaming per-chunk hashing in
`PayloadWriter`; no extra pass; input SHA-256 in background scoped threads;
deterministic output SHA):

| Input | Before | After | Speed-up |
|---|---:|---:|---:|
| `de440s` | 0.691 s | 0.129 s | 5.35× |
| `de440` | 1.832 s | 0.290 s | 6.32× |
| `de441` | 44.414 s | 6.318 s | 7.03× |

DE441 MaxRSS ~3.26 GB (mapped input pages). `cargo xtask spk rewrap-v5 --in
<v4.octant> --out <v5.octant>` (streaming, validates old v4 payload SHA-256,
copies content byte-for-byte, writes chunk table/root): planetary 0.02–0.14 s,
`de440s` 0.08 s, `de440` 0.44 s, `sat441` 1.9 s, `jup365` 3.6 s, `de441`
9.04 s, RSS ~7.6 MB. Rewrapped provenance metadata may retain the old v4
`format_version` string (informational only). The fuzz corpus now has 1 185
seeds (v5 chunk tables included); `fuzz_like` 100 OK.

## Y3 — prevalidated term indices (current planetary single-date numbers)

`octant-series` exposes `ValidatedTermIndices<'a>` (private fields; created
only by `KernelSet::validate_term_indices(index, table_len) -> Option<...>`,
all indices `< table_len`, cap 65 536). The four safe
`sum_terms_1date_{u16,pairs,sine,cosine}_prevalidated` methods check plane
lengths and `trig.len() >= table_len` in O(1) and skip the whole-plane index
scan; the checked `sum_terms_1date_*` APIs remain. x86 kernels use
`const CHECK: bool` for checked vs prevalidated paths; no new `unsafe`/allows
(3 files / 5 allows in the workspace + 1 xtask allow). `octant-planetary`
validates `SectionData` indices once at load (native slice → token;
unaligned/big-endian byte fallback stays checked) and `sum_terms` uses the
prevalidated kernels; `Dataset::build`/`arguments` keep the invariant
`trig.len() == ArgumentTable::len()`; `forbid(unsafe_code)` is unchanged.

Single Jupiter `state_with` profile: `validate_indices_u16_avx2` was **6.59%**
of cycles and is eliminated; `sum_terms` 66.5% → 73%, `batch_avx2` 11.7% →
14.2%, `elements_at` 12.8% → 10.5%; instructions −1.27–1.45% on single-state.
Paired medians (release, same noisy host, ratios/small deltas):
planetary single-date 15/16 scenarios positive, median **+1.98%**, geometric
mean +2.18%:

| Scenario | Before (µs) | After (µs) | Delta |
|---|---:|---:|---:|
| Mercury `state_with` | 1219.1 | 1178.7 | +3.43% |
| Mercury `state_batch1` | — | — | +3.53% |
| Jupiter `state_with` | 1393.3 | 1380.4 | +0.93% |
| Jupiter `state_batch1` | — | — | +3.79% |
| Mars (`state_with`/`batch1`) | — | — | +0.7–2.3% |
| EMB `state_with` | 1249.6 | 1184.9 | +5.46% |
| EMB `elements_with` | — | — | −1.14% (noise) |
| System 1-date `Sequential` | 5.170 ms | 4.992 ms | +3.56% |
| System 1-date `Auto` | 5.141 ms | 4.950 ms | +3.87% |

Batch 4/64/512, VSOP87, ELP2000 and System 64/1000 show Δinstructions 0% and
wall deltas within noise (±5%). Output hashes base vs current are
**bit-identical** across VSOP2013/TOP2013/VSOP87A/ELP, batch and System.
`Dense` (`elements_dense`/`dense_sum`) deliberately stays scalar/reference: a
new gather-kernel API would be needed for a meaningful win and bit-identical
risk is not worth it; `elements_at`/`fill_trig_planes` are unchanged (no cheap
caching without a new SIMD output format); batch 4 and parallel paths are
untouched.

## Universal v4 regression (analytical; historical baseline before v5)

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
shrank from ~40.3 MB in the former Chebyshev layout to 33 328 640 B in the
64-byte-padded v4 layout and to 30 917 760 B with compact exact-payload fixed
records; SPK input 32 726 016 B).

Historical conversion throughput (streaming `cargo xtask spk convert`, earlier
`1 MiB BufWriter` implementation, same host; outputs in this table are the
historical 64-byte-padded v4 layout, and current pipeline numbers are in O2):

| Input | SPK bytes | Output | Time | MaxRSS |
|---|---:|---:|---:|---:|
| `de440s.bsp` | 32 726 016 | 33 328 640 B (`de440s.octant`) | — | — |
| `de441_part-1/2.bsp` | ~3.3 GB | 3 374 421 632 B (2 parts merged, 16 sections) | **40.3 s** | **3.23 GB** (includes mmap input pages) |

With the compact fixed-record layout (X1) the same converted set shrinks from
6 278 667 328 B to 5 912 367 104 B (−366 300 224 B, −5.8%): `de440s.octant`
30 917 760 B, `de440.octant` 113 315 648 B, `de441.octant` 3 130 220 992 B
(−244 200 640 B). Coefficient vectors and evaluated states are bit-identical
to the padded conversion; loading/validation and converter timings stayed
within host noise or improved (paired runs under loaded host).

Peak memory is dominated by mapped input pages, not by a full in-memory copy.
Accuracy: `de440s`/`de440` vs JPL Horizons gives Earth J2000 position difference
**3.73e-14 AU** (0.0056 m), Mars 2025 **0.158 m**, Moon 2025 **2.003 m**
(dominated by DE440s vs DE441 fit/model differences, not the evaluator).

## O1 — numerical evaluation/SIMD optimization

Baseline before X1–X3: commit `a8f1cbf` (parent of the optimization work),
release build,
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

## O2 — loading and converter optimization (v4-era baseline before Y2)

Baseline before X1–X3, measured on v4 containers. **Superseded as the current
load/converter numbers by Y2 (v5 + SHA-NI) above**; kept as history. Same
caveat: paired median measurements on the loaded host; treat ratios as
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
  (`Ephemeris::from_container`, `OnceLock` caching `Ok`; `Err` only via
  `verify_payload()`, removing the double parse in `Payload` mode);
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
- Analytical `File::dataset` was not changed in O2 (within noise; X2 below
  changes the `Payload` path to a single parse).
- Tests: workspace + `xtask` 94 + `fuzz_like` 100 + `no_std` + rustdoc are green;
  committed data/archive sizes do not change.

## X1 — compact exact-payload fixed numeric records (v4 layout; content unchanged in v5)

Caveat: these incremental measurements were taken on the same **noisy host**
(loadavg varied during runs), so read the ratios and the byte counts as the
facts; absolute timings are indicative only. These are v4 numbers; v5 keeps the
same content bytes and adds chunk tables (see Y2).

What changed (`OCTNUM4`, fixed encodings 1 `ChebUniformFixed`, 3
`ChebVelocity`, 5 `MDA`):

- parser/validator requires `record_stride >= required_payload`,
  `record_stride % 8 == 0` and non-zero; legacy 64-byte-padded containers are
  still accepted when every byte of each record tail
  `[payload..record_stride)` is zero;
- the converter writes `record_stride == payload` (`3*k*8`,
  `3*k*8*2` when velocity is stored, `3*(k+1)*8`, or `dlsize*8`) with records
  only 8-byte aligned (no per-record 64-byte padding). Headers, descriptors,
  `data_off`, SoA planes, `time_tags` and `aux` remain 64-byte aligned;
  `bank_len`/`total_len` stay multiples of 64. `ChebTable`, `Tabular` and
  `Elements` layouts are unchanged (except MDA `time_tags_off` follows the
  compact records and stays 64-byte aligned);
- SIMD/zero-copy never requires a 64-byte-aligned record: there is no
  aligned-load assumption, `F64Array::as_slice`/`ChebFast` work because records
  are multiples of 8. `scripts/verify-data.sh` is untouched (the analytical
  release archive contains no numeric banks).

Converted JPL set (`~/.cache/jpl-converted-v4pad/` → `-compact/`):

| Kernel | Padded (B) | Compact (B) | Delta (B) | Delta |
|---|---:|---:|---:|---:|
| `de440s.octant` | 33 328 640 | 30 917 760 | −2 410 880 | −7.234% |
| `de440.octant` | 122 155 008 | 113 315 648 | −8 839 360 | −7.236% |
| `de441.octant` | 3 374 421 632 | 3 130 220 992 | −244 200 640 | −7.237% |
| `jup349.octant` | 101 767 936 | 91 778 816 | −9 989 120 | −9.816% |
| `jup365.octant` | 1 155 885 504 | 1 085 223 104 | −70 662 400 | −6.113% |
| `sat441.octant` | 658 084 096 | 631 283 584 | −26 800 512 | −4.073% |
| `sat415.octant` | 612 641 792 | 611 225 856 | −1 415 936 | −0.231% |
| `sat480.octant` | 12 399 744 | 11 958 528 | −441 216 | −3.558% |
| `c2013a1_s105_merged.octant` | 9 738 880 | 8 951 040 | −787 840 | −8.090% |
| `codes_300ast_20100725.octant` | 61 630 208 | 61 630 208 | 0 | 0% |
| `mar099s.octant` | 64 331 904 | 64 176 256 | −155 648 | −0.242% |
| `siding_spring_s46.octant` | 37 959 488 | 37 827 520 | −131 968 | −0.348% |
| `juno_pred_orbit.octant` | 34 256 128 | 33 792 192 | −463 936 | −1.354% |
| `ison.octant` | 63 360 | 62 592 | −768 | −1.212% |
| `sat393_daphnis.octant` | 3 008 | 3 008 | 0 | 0% |
| **Total (15 files)** | **6 278 667 328** | **5 912 367 104** | **−366 300 224** | **−5.834%** |

`sat393_daphnis` (elements) and `codes_300ast` (tabular) have no fixed-record
encodings and are unchanged.

Correctness: coefficients, time tags and `state_km_et` on 7 dates per segment
are **bit-identical** between padded and compact conversions (`de440s`,
`de440`, `de441` across all bodies; `codes_300ast` 2100 checks; the other
converted kernels likewise).

Conversion and loading (paired runs, noisy host; ratios / min where noted):

- converter not slower: paired `de441` 137.72 → 122.45 s, RSS ~3.26 GB without
  growth; `de440` 4.58–4.83 → 3.93–4.13 s;
- `de440s` `parse Payload` min 37.67 → 32.09 ms (median 42.1 → 35.0),
  `from_bytes` min 36.9 → 33.0 ms, `File::open+ephemeris` min 39.5 → 34.9 ms;
- `de440` `parse Payload` min 137.1 → 124.0 ms;
- `de441` `parse Payload` min 3057 → 3058 ms (median 4311 → 3086 ms),
  `from_bytes` min 3007 → 2895 ms, `File::open+ephemeris` min 4114 → 3013 ms
  (median 4338 → 3082 ms);
- computation is in the noise (30-round paired `de441`): `state` min
  201.1 → 195.8 ns, `state_batch` min 121.8 → 115.6 ns — not worse.

Rejected: 16- or 32-byte record alignment would reintroduce padding and give
back 55–100+ MB of the savings without a proven need.

## X2 — single-parse analytical loading and archive check (v4-era; archive now v5)

Caveat: release build, paired runs on a noisy host; ratios in the table are
median pair ratios, min values in ms are base → after. Header-only and compute
rows are within noise. The archive noted below was the v4-era artifact; the
current archive is `octant-data-v5.tar.zst` (see Y2 and `data.md`).

What changed:

- `octant-vsop87`, `octant-elp2000` and `octant-planetary`: `File::dataset()`
  in `Verify::Payload` mode parses and validates the `Container` **once** and
  builds the dataset from that container (`from_container`), caching the
  `OnceLock` outcome `Ok`/`Err`. Repeated `dataset()` calls reuse the cached
  digest (`Ok` → structural re-parse/build; `Err` → return the cached error);
  `verify_payload()` and repeated-call semantics are preserved. `HeaderOnly`
  does one `HeaderOnly` parse. `from_bytes`/`from_store` already parsed once;
  API, errors and zero-copy are unchanged.
- Concurrent first calls may parse in parallel until the `OnceLock` is set;
  correctness is unchanged. A repeated `dataset()` on a `HeaderOnly` handle
  still does a structural parse (only the SHA is cached), and standalone
  `verify_payload()` is unchanged.

| Case | Min before → after (ms) | Median pair ratio |
|---|---:|---:|
| VSOP87A `Payload` | 2.492 → 2.086 | 0.746 |
| VSOP87A `HeaderOnly` | 0.816 → 0.951 | 1.016 (noise) |
| ELP82B `Payload` | 1.805 → 1.600 | 0.907 |
| ELP82B `HeaderOnly` | 0.675 → 0.704 | 1.016 |
| VSOP2013 `Payload` | 134.598 → 88.993 | **0.669** |
| VSOP2013 `HeaderOnly` | 47.707 → 46.512 | 0.992 |
| TOP2013 `Payload` | 17.462 → 11.848 | **0.700** |
| TOP2013 `HeaderOnly` | 7.193 → 7.559 | 1.072 (noise) |
| VSOP2010 `Payload` | 77.999 → 55.560 | 0.725 |
| VSOP2010 `HeaderOnly` | 25.740 → 24.039 | 1.031 |
| TOP2010 `Payload` | 7.935 → 5.988 | 0.737 |
| TOP2010 `HeaderOnly` | 3.117 → 3.061 | 0.982 |
| `dataset()` twice, VSOP2013 | 159.355 → 130.010 | 0.778 |
| `dataset()` twice, TOP2013 | 21.777 → 16.871 | 0.772 |

`verify_payload`, `from_bytes` and state computation did not regress (within
noise).

Historical v4 release archive at the time of X2:
`dist/octant-data-v4.tar.zst` was **2 975 571 B**, SHA-256
`31be48aa7ba380491eefcef1c376101141c5c0110cbf08a509eaa7871d1bea14`
(13 files). It is superseded and removed; the current v5 archive is
`dist/octant-data-v5.tar.zst` — **2 974 922 B**, SHA-256
`e3909c30120cb1320d13e9b72101fcd40feeee5e435fb4607f0573578463e1ee`
(13 files; see Y2 and `docs/data.md`). `scripts/verify-data.sh` passes and
`cargo xtask check` / `cargo xtask elp82b check` remain byte-for-byte
reproducible.

## X3 — SIMD single-date term sum for planetary theories (before Y3)

Caveat: same noisy host; profile/instruction counts and the bit-for-bit hashes
are deterministic, while wall timings are read as ratios. Y3 (above) builds on
this single-date path by prevalidating index planes; the X3 absolute timings
below are the pre-Y3 baseline.

What changed:

- new safe `KernelSet` methods in `octant-series`: `sum_terms_1date_u16`,
  `sum_terms_1date_pairs`, `sum_terms_1date_sine` (`ZERO_C`) and
  `sum_terms_1date_cosine` (`ZERO_S`), computing
  `Σ(S·sin + C·cos)` (or the one-sided sum) with the scalar four-accumulator
  grouping `i % 4` and fold `(a0 + a1) + (a2 + a3)`;
- AVX2 path uses `hadd_pd` + permute for the interleaved pair plane and four
  terms per vector, with plain multiply/add (no FMA), so every path is
  **bit-identical** to scalar. SSE4.1, portable/Scalar/Reference, `no_std`,
  `libm` and `force-scalar` fallbacks all preserve the same grouping;
- term indices are validated once per call with a vector maximum
  (`validate_indices_u16_avx2` / `_sse41_`, `max_epu16`), costing ~6% of the
  profile while keeping out-of-bounds -> panic safety; `_mm256_i32gather_pd`
  was rejected (~2× slower on Zen+) and prefetch rejected (~20% slower);
- wired into `octant-planetary/src/series.rs` (`SectionData::sum_terms` native
  slice paths; byte fallback for unaligned/big-endian planes is unchanged; the
  duplicate scalar `sum_terms_slices_*` helpers were removed),
  `BodyData::elements_shared`/`elements_at`, and a native-LE fast path in
  `fill_trig_planes`. `Dense`, the 4-date batch and parallel paths are
  untouched.

Profile (single Jupiter state): `elements_shared` 74.8% → new
`sum_terms_1date_avx2_pairs` 66% (`batch_avx2` 10.3% → 14.8%); instruction
count per Jupiter state **10.476B → 5.469B (−47.8%)**. The kernel is
memory/latency-bound on Zen+ (~5.2 MB pair-plane + ~0.5 MB trig/state), so
wall-clock gains are more modest:

| Planetary single-date case (median) | Before (µs) | After (µs) | Speed-up |
|---|---:|---:|---:|
| Mercury | 1254 | 795 | **1.58×** |
| Jupiter | 1450 | 1004 | **1.44×** |
| Mars | 1183 | 906 | **1.31×** |
| EMB | 1159 | 934 | **1.24×** |

- min ratios 1.04–1.22× (EMB min 0.95 is noise);
- Jupiter `elements_with` 1.34× median, `state_batch[1]` 1.36×;
  `state_batch[4]`/`state_batch[64]` use unchanged code (noise);
- VSOP87/ELP/System long series stay within ±5% min noise with no regression;
  System single-date `Sequential`/`Auto` median 1.09×/1.16×;
- hash comparison against the baseline for all bodies in VSOP2013, TOP2013,
  VSOP87A, ELP and System is **bit-identical**; official `.ctl` worst
  `5.106e-11` and long-range `4.814e-9` are unchanged.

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
