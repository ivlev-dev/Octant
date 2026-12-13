//! Micro-benchmarks for the VSOP87 A–E evaluator.
//!
//! Environment (recorded 2026-12-14, see `docs/benchmarks.md`):
//! Linux x86_64, rustc 1.100.1, release profile.
//!
//! Run with:
//!
//! ```text
//! cargo bench -p octant-tests
//! cargo bench -p octant-tests --features parallel   # batch groups use rayon
//! ```
//!
//! The first sweep benchmarks `position` and `state` of every body at J2000;
//! a second sweep repeats `position`/`state` for Earth at three epochs to show
//! the `T` dependence. Data is loaded and validated once, outside the timed
//! region.
//!
//! With the default `bench-kernels` feature two more groups are recorded:
//!
//! * `…/kernels/state/<kernel>` — the same evaluation forced through the
//!   scalar, reference, SSE4.1 and AVX2 kernels, so the dispatcher's choice and
//!   the speed of each backend are visible in one report;
//! * `…/batch/…` — `states_for_bodies_into` (all bodies at one epoch) and
//!   `states_into` (many epochs of one body), which are the two batch entry
//!   points.

use std::hint::black_box;

use criterion::{BatchSize, BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use octant_core::{DAYS_PER_JULIAN_MILLENNIUM, JD_J2000, JulianDate};
use octant_tests::{Variant, a, b, c, d, e, load_bytes};

/// Epochs used for the Earth sweep: J2000, +1000 and −2000 years.
fn earth_epochs() -> [f64; 3] {
    [
        JD_J2000,
        JD_J2000 + 1000.0 * 365.25,
        JD_J2000 - 2000.0 * 365.25,
    ]
}

/// Twelve epochs spread over a year, used by the date-batch benchmark.
fn date_batch() -> Vec<f64> {
    (0..12)
        .map(|index| JD_J2000 + f64::from(index) * 30.4375)
        .collect()
}

macro_rules! bench_variant {
    ($criterion:expr, $module:ident, $variant:expr) => {{
        let bytes = load_bytes($variant);
        let dataset = $module::Dataset::from_bytes(&bytes)
            .unwrap_or_else(|error| panic!("load {}: {error}", $variant.file_name()));
        let container = dataset.container();

        let mut group = $criterion.benchmark_group(format!("{}/j2000", $variant.letter()));
        for &body in &$module::Body::ALL {
            let terms: u64 = container
                .sections()
                .filter(|section| section.body_id == body.body_id())
                .map(|section| section.term_count)
                .sum();
            group.throughput(Throughput::Elements(terms));
            let id = |operation: &str| BenchmarkId::new(operation, body.name());
            group.bench_with_input(id("position"), &(), |bencher, ()| {
                bencher.iter(|| black_box(dataset.position(body, JulianDate::J2000)))
            });
            group.bench_with_input(id("state"), &(), |bencher, ()| {
                bencher.iter(|| black_box(dataset.state(body, JulianDate::J2000)))
            });
        }
        group.finish();

        let earth = $module::Body::Earth;
        let terms: u64 = container
            .sections()
            .filter(|section| section.body_id == earth.body_id())
            .map(|section| section.term_count)
            .sum();
        let mut group = $criterion.benchmark_group(format!("{}/earth/epochs", $variant.letter()));
        for jd in earth_epochs() {
            let time = JulianDate::from_jd(jd).expect("finite epoch");
            let millennia = (jd - JD_J2000) / DAYS_PER_JULIAN_MILLENNIUM;
            group.throughput(Throughput::Elements(terms));
            group.bench_with_input(
                BenchmarkId::new("state", format!("T={millennia:+.1}")),
                &time,
                |bencher, time| bencher.iter(|| black_box(dataset.state(earth, *time))),
            );
        }
        group.finish();

        // --- kernel comparison -------------------------------------------------
        #[cfg(feature = "bench-kernels")]
        {
            use octant_vsop87::bench::Kernel;
            let mut group = $criterion.benchmark_group(format!("{}/kernels", $variant.letter()));
            group.throughput(Throughput::Elements(terms));
            for kernel in Kernel::ALL {
                if !Kernel::supports(kernel) {
                    continue;
                }
                let label = format!("{kernel:?}");
                group.bench_with_input(
                    BenchmarkId::new("state", &label),
                    &kernel,
                    |bencher, &kernel| {
                        bencher.iter(|| {
                            black_box(dataset.state_with_kernel(kernel, earth, JulianDate::J2000))
                        })
                    },
                );
            }
            group.finish();
        }

        // --- batch: all bodies at one epoch ------------------------------------
        let all = &$module::Body::ALL;
        let terms: u64 = all
            .iter()
            .map(|body| {
                container
                    .sections()
                    .filter(|section| section.body_id == body.body_id())
                    .map(|section| section.term_count)
                    .sum::<u64>()
            })
            .sum();
        let seed = dataset
            .state(all[0], JulianDate::J2000)
            .expect("seed state");
        let mut group = $criterion.benchmark_group(format!("{}/batch", $variant.letter()));
        group.throughput(Throughput::Elements(terms));
        group.bench_function("bodies/all", |bencher| {
            bencher.iter_batched(
                || vec![seed; all.len()],
                |mut out| {
                    dataset
                        .states_for_bodies_into(all, JulianDate::J2000, &mut out)
                        .expect("batch");
                    black_box(out)
                },
                BatchSize::SmallInput,
            )
        });
        group.bench_function("bodies/one", |bencher| {
            bencher.iter_batched(
                || vec![seed; 1],
                |mut out| {
                    dataset
                        .states_for_bodies_into(&all[..1], JulianDate::J2000, &mut out)
                        .expect("batch");
                    black_box(out)
                },
                BatchSize::SmallInput,
            )
        });

        // --- batch: many epochs of one body ------------------------------------
        let times: Vec<JulianDate<_>> = date_batch()
            .into_iter()
            .map(|jd| JulianDate::from_jd(jd).expect("finite epoch"))
            .collect();
        let earth_terms: u64 = container
            .sections()
            .filter(|section| section.body_id == earth.body_id())
            .map(|section| section.term_count)
            .sum();
        group.throughput(Throughput::Elements(earth_terms * times.len() as u64));
        group.bench_with_input(
            BenchmarkId::new("dates", times.len()),
            &times,
            |bencher, times| {
                bencher.iter_batched(
                    || vec![seed; times.len()],
                    |mut out| {
                        dataset.states_into(earth, times, &mut out).expect("dates");
                        black_box(out)
                    },
                    BatchSize::SmallInput,
                )
            },
        );
        group.finish();
    }};
}

fn bench_all(criterion: &mut Criterion) {
    bench_variant!(criterion, a, Variant::A);
    bench_variant!(criterion, b, Variant::B);
    bench_variant!(criterion, c, Variant::C);
    bench_variant!(criterion, d, Variant::D);
    bench_variant!(criterion, e, Variant::E);
}

criterion_group!(benches, bench_all);
criterion_main!(benches);
