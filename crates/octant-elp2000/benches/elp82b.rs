//! ELP2000-82B throughput benchmark.
//!
//! Dependency-free `harness = false` bench so it builds with the rest of the
//! workspace without adding a benchmark framework. The CPU in the development
//! container scales its clock, so every figure is the **minimum over several
//! short bursts**, which is far more stable than one long run.
//!
//! ```text
//! cargo bench -p octant-elp2000
//! cargo bench -p octant-elp2000 --features bench-kernels   # per-kernel table
//! ```

use std::hint::black_box;
use std::time::{Duration, Instant};

use octant_core::{JulianDate, Tdb};
use octant_elp2000::{Elp82b, LunarState};

/// Bursts per measurement (the minimum is reported).
const ROUNDS: usize = 15;
/// Single-state calls per burst.
const BURST: usize = 64;

const DATA: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../data/elp82b/octant/elp82b.octant"
);

fn jd(value: f64) -> JulianDate<Tdb> {
    JulianDate::from_jd(value).expect("finite date")
}

/// Returns the best (minimum) nanoseconds per call over [`ROUNDS`] bursts of
/// `burst` calls.
///
/// The burst size bounds the wall time of one measurement: a `state_batch` of
/// 1 024 dates costs about 150 µs per call, so measuring it with the 64-call
/// single-state burst would take minutes. Each metric therefore picks a burst
/// that keeps one round well below a second.
fn best_with_burst(mut run: impl FnMut() -> f64, burst: usize) -> f64 {
    debug_assert!(burst > 0);
    let mut best = Duration::from_secs(3600);
    for _ in 0..ROUNDS {
        let start = Instant::now();
        for _ in 0..burst {
            black_box(run());
        }
        let elapsed = start.elapsed();
        if elapsed < best {
            best = elapsed;
        }
    }
    best.as_secs_f64() * 1e9 / burst as f64
}

/// [`best_with_burst`] with the single-state burst size.
fn best(run: impl FnMut() -> f64) -> f64 {
    best_with_burst(run, BURST)
}

/// Burst size for a `state_batch` of `size` dates.
///
/// `size * burst` stays roughly constant, so every batch metric costs the same
/// wall time as one single-state metric.
fn batch_burst(size: usize) -> usize {
    match size {
        0..=1 => 64,
        2..=4 => 32,
        5..=64 => 4,
        _ => 1,
    }
}

fn main() {
    let bytes = match std::fs::read(DATA) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("skipping ELP2000-82B benchmark: {DATA} is not readable ({error})");
            return;
        }
    };
    let dataset = Elp82b::from_bytes(&bytes).expect("parse elp82b.octant");
    println!(
        "series {}  terms {}  kernel {} (width {}, 256-bit if 4)  linear-phase terms {}",
        dataset.series_count(),
        dataset.term_count(),
        dataset.kernel_name(),
        dataset.kernel_width(),
        dataset.linear_terms()
    );

    let dates: Vec<f64> = (0..4096)
        .map(|index| 2_451_545.0 + f64::from(index) * 7.3 - 5_000.0)
        .collect();
    let mut index = 0;

    let per_state = best(|| {
        let date = dates[index % dates.len()];
        index += 1;
        dataset.state_cartesian(jd(date)).expect("in range").x_km
    });
    println!(
        "state_cartesian      {per_state:9.1} ns/state  {:5.2} ns/term",
        per_state / dataset.term_count() as f64
    );

    let mut index = 0;
    let per_state = best(|| {
        let date = dates[index % dates.len()];
        index += 1;
        dataset.state(jd(date)).expect("in range").distance_km
    });
    println!(
        "state                {per_state:9.1} ns/state  {:5.2} ns/term",
        per_state / dataset.term_count() as f64
    );

    // Batch throughput at a few sizes.
    for size in [1_usize, 4, 64, 1024] {
        let times: Vec<_> = dates[..size.min(dates.len())]
            .iter()
            .map(|&value| jd(value))
            .collect();
        let mut out = vec![empty_state(); times.len()];
        let per_batch = best_with_burst(
            || {
                dataset.state_batch(&times, &mut out).expect("batch");
                out[0].distance_km
            },
            batch_burst(size),
        );
        let per_state = per_batch / times.len() as f64;
        println!(
            "state_batch[{size:4}]   {per_state:9.1} ns/state  {:8.1} us/batch",
            per_batch / 1e3
        );
    }

    #[cfg(feature = "bench-kernels")]
    kernel_table(&dataset, &dates);
}

fn empty_state() -> LunarState {
    LunarState {
        longitude_arcsec: 0.0,
        latitude_arcsec: 0.0,
        distance_km: 0.0,
        longitude_rate_arcsec_per_day: 0.0,
        latitude_rate_arcsec_per_day: 0.0,
        distance_rate_km_per_day: 0.0,
    }
}

#[cfg(feature = "bench-kernels")]
fn kernel_table(dataset: &Elp82b<'_>, dates: &[f64]) {
    use octant_elp2000::bench::{Kernel, Phases};

    println!("\n-- kernel x phase mode --");
    for kernel in Kernel::ALL {
        if !kernel.supports() {
            println!("{kernel:?}: not supported on this CPU/build");
            continue;
        }
        for phases in Phases::ALL {
            let mut index = 0;
            let per_state = best(|| {
                let date = dates[index % dates.len()];
                index += 1;
                dataset
                    .state_cartesian_with(jd(date), kernel, phases)
                    .expect("in range")
                    .x_km
            });
            println!(
                "{kernel:>7?}/{phases:>6?}  {per_state:9.1} ns/state  {:5.2} ns/term",
                per_state / dataset.term_count() as f64
            );
        }
    }
}
