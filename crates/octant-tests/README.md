# octant-tests

Workspace-level integration tests and Criterion benchmarks for Octant v0.1
(VSOP87 A–E). The crate is private (`publish = false`) and owns only test and
benchmark code; it does not modify the library crates or the data.

## Layout

| Path | Purpose |
|---|---|
| `src/lib.rs` | `vsop87.chk` parser, data paths, variant/body mapping |
| `tests/oracle.rs` | all 420 A–E `vsop87.chk` records (positions and velocities) |
| `tests/oracle_raw.rs` | from-source replay of one raw VSOP87B series |
| `tests/consistency.rs` | A↔B, C↔D, E(planet)−E(Sun)≈A, finiteness/continuity for `T > 0` |
| `tests/boundaries.rs` | validity edges, `OutOfRange`, `extrapolate()`, `T = 0`, `alpha = 0` |
| `tests/loader.rs` | truncated/empty/huge/corrupt containers, bad header/section fields, symlink/FIFO |
| `tests/container_metadata.rs` | explicit `coordinate_system`/`coordinate` in the regenerated containers |
| `benches/eval.rs` | Criterion `position`/`state` benchmarks |

## Data

Defaults point at the repository:

* containers: `data/vsop87/octant/vsop87{a..e}.octant`;
* oracle: `data/vsop87/vsop87.chk`;
* raw series: `data/vsop87/VSOP87*.{mer,ven,ear,...}`.

Overrides: `OCTANT_DATA_DIR` (container directory), `OCTANT_CHK_FILE`,
`OCTANT_RAW_DIR`.

The check-file parser understands the CP/M `0x1A` end marker, the missing final
newline and the variable line lengths. Of the 500 epoch blocks, 420 A–E records
are evaluated and the 80 version-0 (elliptic element) blocks are counted and
skipped.

## Oracle results

`cargo test -p octant-tests --test oracle -- --nocapture` reports:

| Variant | max position error | max velocity error |
|---|---:|---:|
| VSOP87A | 3.140e-10 | 8.218e-11 |
| VSOP87B | 3.658e-10 | 1.029e-10 |
| VSOP87C | 4.321e-10 | 9.066e-11 |
| VSOP87D | 2.794e-10 | 7.934e-11 |
| VSOP87E | 2.989e-10 | 8.219e-11 |

Tolerances are `1e-8` AU/rad and `5e-10` AU/day (rad/day). All 420 records are
within them.

The largest velocity error (VSOP87B Mercury, JD 2378495) is above the older
`1e-10` figure. It is not an evaluator bug: the converter stores
`A = sqrt(S² + K²)`, while `vsop87.chk` used the printed `A` column (11
decimals) and prints velocities with 10 decimals. `tests/oracle_raw.rs`
recomputes the same series from `VSOP87B.mer`:

* raw with `sqrt(S²+K²)` vs container: `2.4e-14` AU/day;
* raw with printed `A` vs chk: `3.9e-11` rad/day (print rounding);
* the two amplitude conventions differ by `6.4e-11` rad/day.

B/D spherical longitudes are compared modulo `2π`
(`atan2(sin Δ, cos Δ)`); the raw series is unnormalised (for example
`−5212.92 rad`), while chk prints `2.12256 rad`.

## `T > 0` consistency results

Sampled from `T = 0` to the per-body validity edge (Jupiter/Saturn to `T = 1.9`,
others to `T = 3.9`), including 32 deterministic pseudo-random dates per body.
Observed maxima across the three relations (AU/rad and AU/day):

| Body | max position | max velocity | position threshold |
|---|---:|---:|---:|
| Mercury | 6.5e-7 | 1.5e-8 | 2e-6 |
| Venus | 9.1e-7 | 4.3e-9 | 2e-6 |
| Earth | 1.8e-6 | 6.5e-9 | 4e-6 |
| Mars | 3.7e-6 | 5.3e-8 | 1e-5 |
| Jupiter | 1.3e-6 | 3.4e-9 | 2e-5 |
| Saturn | 7.7e-6 | 1.2e-8 | 1e-4 |
| Uranus | 4.5e-5 | 1.6e-8 | 2e-4 |
| Neptune | 5.7e-5 | 9.6e-9 | 3e-4 |

The velocity threshold is `1e-5` AU/day. The analytic-versus-central-difference
continuity probe uses `h = 1e-8` millennia and stays within
`1e-9 + 1e-6·|v|`; the observed maximum is `8.9e-9`.

## Regenerated containers

The current `vsop87{a..e}.octant` files store `coordinate_system` at section
offset 3 and `coordinate` at offset 11 explicitly. `tests/container_metadata.rs`
inspects the raw section bytes and asserts offset 11 is non-zero and the legacy
alternate slot at offset 15 is zero for every section, so loading does not rely
on the fallback inference.

## Commands

```text
cargo fmt -p octant-tests
cargo clippy -p octant-tests --all-targets --all-features -- -D warnings
cargo test -p octant-tests --all-features
cargo bench -p octant-tests --no-run
```

## Benchmark environment

Recorded on 2026-12-14:

* Linux 7.3.8-1-cachyos-bore-lto (x86_64);
* AMD Ryzen 5 3500U with Radeon Vega Mobile Gfx, 8 logical CPUs (4 cores × 2);
* 33 GiB RAM;
* rustc 1.100.1, cargo 1.100.1;
* Criterion 0.7 (`default-features = false`, `cargo_bench_support`).

`benches/eval.rs` benchmarks `position` and `state` for every body of every
variant at J2000, plus Earth at J2000, +1000 and −2000 years. Data is loaded and
validated once outside the timed region; `Throughput::Elements` is set to the
body's term count.
