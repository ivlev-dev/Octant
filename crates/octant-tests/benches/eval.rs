//! Micro-benchmarks for the VSOP87 A–E evaluator.
//!
//! Environment (recorded 2026-12-14, see `BENCHMARKS.md`):
//! Linux x86_64, rustc 1.100.1, release profile.
//!
//! Run with:
//!
//! ```text
//! cargo bench -p octant-tests
//! ```
//!
//! The first sweep benchmarks `position` and `state` of every body at J2000;
//! a second sweep repeats `position`/`state` for Earth at three epochs to show
//! the `T` dependence. Data is loaded and validated once, outside the timed
//! region.

use std::hint::black_box;

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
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
