//! ELP/MPP02 throughput benchmark.
//!
//! ```text
//! OCTANT_ELPMPP02_FILE=/path/to/elpmpp02-llr.octant cargo bench -p octant-elpmpp02
//! cargo bench -p octant-elpmpp02 --features bench-kernels,parallel
//! ```

use std::hint::black_box;
use std::time::{Duration, Instant};

use octant_core::{JulianDate, Tdb};
use octant_elpmpp02::{Elpmpp02, LunarState};

const ROUNDS: usize = 15;
const BURST: usize = 64;

fn jd(value: f64) -> JulianDate<Tdb> {
    JulianDate::from_jd(value).expect("finite date")
}

fn data_path() -> Option<std::path::PathBuf> {
    if let Some(path) = std::env::var_os("OCTANT_ELPMPP02_FILE") {
        return Some(path.into());
    }
    let candidates = [
        std::path::PathBuf::from("/home/ivlev_dev/.cache/elpmpp02-converted/elpmpp02-llr.octant"),
        std::path::PathBuf::from("/tmp/elpmpp02-converted/elpmpp02-llr.octant"),
    ];
    candidates.into_iter().find(|path| path.is_file())
}

fn best_with_burst(mut run: impl FnMut() -> f64, burst: usize) -> f64 {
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

fn best(run: impl FnMut() -> f64) -> f64 {
    best_with_burst(run, BURST)
}

fn batch_burst(size: usize) -> usize {
    match size {
        0..=1 => 64,
        2..=4 => 32,
        5..=64 => 4,
        _ => 1,
    }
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

fn main() {
    let Some(path) = data_path() else {
        eprintln!("skipping ELP/MPP02 benchmark: set OCTANT_ELPMPP02_FILE");
        return;
    };
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!(
                "skipping ELP/MPP02 benchmark: {} is not readable ({error})",
                path.display()
            );
            return;
        }
    };
    let dataset = Elpmpp02::from_bytes(&bytes).expect("parse ELP/MPP02 container");
    println!(
        "variant {}  series {}  terms {} (main {}, perturbations {})  kernel {} (width {})",
        dataset.variant_name(),
        dataset.series_count(),
        dataset.term_count(),
        dataset.main_terms(),
        dataset.perturbation_terms(),
        dataset.kernel_name(),
        dataset.kernel_width()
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

#[cfg(feature = "bench-kernels")]
fn kernel_table(dataset: &Elpmpp02<'_>, dates: &[f64]) {
    use octant_elpmpp02::bench::Kernel;

    println!("\n-- kernel --");
    for kernel in Kernel::ALL {
        if !kernel.supports() {
            println!("{kernel:?}: not supported on this CPU/build");
            continue;
        }
        let mut index = 0;
        let per_state = best(|| {
            let date = dates[index % dates.len()];
            index += 1;
            dataset
                .state_cartesian_with(jd(date), kernel)
                .expect("in range")
                .x_km
        });
        println!(
            "{kernel:>7?}  {per_state:9.1} ns/state  {:5.2} ns/term",
            per_state / dataset.term_count() as f64
        );
    }
}
