//! Prepared (SoA) versus borrowed (AoS) VSOP87 dataset.
//!
//! `Dataset::prepare` copies every term into three `f64` columns once. This
//! benchmark shows what that copy buys on the two hot paths:
//!
//! * one date — `state`, the single-body call;
//! * 64 dates — `states_into`, which evaluates four dates per pass.
//!
//! Earth, Venus and Saturn cover a short, a medium and a long series. The data
//! is loaded, validated and prepared once, outside the timed region.
//!
//! ```text
//! cargo bench -p octant-tests --bench prepared
//! cargo bench -p octant-tests --bench prepared -- --sample-size 20 --measurement-time 1
//! ```

use std::hint::black_box;

use criterion::{BatchSize, BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use octant_core::{JD_J2000, JulianDate};
use octant_tests::{Variant, a, load_bytes};

/// Bodies used by the benchmark.
const BODIES: [a::Body; 3] = [a::Body::Earth, a::Body::Venus, a::Body::Saturn];

/// 64 epochs on a 3-day grid, starting at J2000.
fn dates(count: usize) -> Vec<JulianDate<octant_core::Tdb>> {
    (0..count)
        .map(|index| {
            JulianDate::from_jd(JD_J2000 + f64::from(index as u32) * 3.0).expect("finite date")
        })
        .collect()
}

fn term_count(dataset: &a::Dataset<'_>, body: a::Body) -> u64 {
    dataset
        .container()
        .sections()
        .filter(|section| section.body_id == body.body_id())
        .map(|section| section.term_count)
        .sum()
}

fn bench_prepared(criterion: &mut Criterion) {
    let bytes: &'static [u8] = Box::leak(load_bytes(Variant::A).into_boxed_slice());
    let dataset = a::Dataset::from_bytes(bytes).expect("VSOP87A dataset");
    let prepared = dataset.prepare();

    // --- one date -----------------------------------------------------------
    let mut group = criterion.benchmark_group("prepared/one-date");
    for body in BODIES {
        group.throughput(Throughput::Elements(term_count(&dataset, body)));
        let time = JulianDate::J2000;
        group.bench_with_input(
            BenchmarkId::new("borrowed", body.name()),
            &time,
            |bencher, time| bencher.iter(|| black_box(dataset.state(body, *time))),
        );
        group.bench_with_input(
            BenchmarkId::new("soa", body.name()),
            &time,
            |bencher, time| bencher.iter(|| black_box(prepared.state(body, *time))),
        );
    }
    group.finish();

    // --- 64 dates -----------------------------------------------------------
    let times = dates(64);
    let mut group = criterion.benchmark_group("prepared/dates-64");
    for body in BODIES {
        group.throughput(Throughput::Elements(
            term_count(&dataset, body) * times.len() as u64,
        ));
        let seed = dataset.state(body, times[0]).expect("seed state");
        group.bench_with_input(
            BenchmarkId::new("borrowed", body.name()),
            &times,
            |bencher, times| {
                bencher.iter_batched(
                    || vec![seed; times.len()],
                    |mut out| {
                        dataset.states_into(body, times, &mut out).expect("batch");
                        black_box(out)
                    },
                    BatchSize::SmallInput,
                )
            },
        );
        group.bench_with_input(
            BenchmarkId::new("soa", body.name()),
            &times,
            |bencher, times| {
                bencher.iter_batched(
                    || vec![seed; times.len()],
                    |mut out| {
                        prepared.states_into(body, times, &mut out).expect("batch");
                        black_box(out)
                    },
                    BatchSize::SmallInput,
                )
            },
        );
    }
    group.finish();
}

criterion_group!(benches, bench_prepared);
criterion_main!(benches);
