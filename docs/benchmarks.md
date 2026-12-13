# Benchmarks

Criterion benchmarks live in `crates/octant-tests/benches/eval.rs`
(`harness = false`, `[[bench]] name = "eval"`). CI only checks that they
compile (`cargo bench --no-run`); numbers are collected manually.

## Running

```bash
cargo bench -p octant-tests
cargo bench -p octant-tests -- a/j2000/state/Earth
```

`-p octant-vsop87` has no bench target and runs nothing; use `octant-tests`.

## Scenarios

For every variant A–E the benchmark loads and validates the container once,
outside the timed region, then:

| Group | What is measured |
|---|---|
| `<variant>/j2000/position/<body>` | `Dataset::position` at J2000 |
| `<variant>/j2000/state/<body>` | `Dataset::state` at J2000 |
| `<variant>/earth/epochs/state` | Earth `state` at J2000, +1000 and −2000 years |

All bodies of the variant are included; for A that means nine bodies with EMB,
for E nine bodies with the Sun. Each group reports `Throughput::Elements` as
the number of terms in the body's sections, so the report shows terms per
second. Inputs and outputs are passed through `std::hint::black_box`.

The benchmark does not measure container loading, checksum verification or the
optional copy fallback.

## Numerical policy

- The evaluator may use fused multiply-add: `f64::mul_add` with `std` and
  `libm::fma` in `no_std`. FMA is allowed and used in the term accumulation.
- As a consequence, evaluation results may differ by a few ULP between
  platforms, compiler versions and `std`/`libm` paths. This is expected and is
  not a reproducibility guarantee for computed ephemerides.
- The **data** are reproducible: `xtask check` guarantees that the `.octant`
  files are rebuilt byte-for-byte from the raw series, and `A` is computed as
  `sqrt(S² + K²)` rather than platform-specific `hypot`.

## Running records

Record machine, toolchain and the data archive SHA-256 next to any published
numbers; absolute numbers are meaningless without them.
