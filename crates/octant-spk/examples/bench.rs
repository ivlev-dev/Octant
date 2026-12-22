//! Release-mode measurement driver for numerical v4 evaluation.
//!
//! Build and run with the default features (AVX2/SSE dispatch) and with
//! `--features force-scalar` to compare scalar and SIMD kernels:
//!
//! `cargo run --release -p octant-spk --example bench -- <file.octant>`

use std::hint::black_box;
use std::time::Instant;

use octant_core::{Cartesian, State};
use octant_spk::{Center, Ephemeris, Query, Target, Workspace};

fn empty_state() -> State<Cartesian> {
    State::new(Cartesian::new(0.0, 0.0, 0.0), Cartesian::new(0.0, 0.0, 0.0))
}

fn bench<F: FnMut(usize)>(name: &str, iterations: usize, calls_per_iter: usize, mut f: F) {
    for _ in 0..(iterations / 10).max(100) {
        f(0);
    }
    let start = Instant::now();
    for index in 0..iterations {
        f(index);
    }
    let elapsed = start.elapsed();
    let ns_per_call = elapsed.as_secs_f64() * 1e9 / (iterations as f64 * calls_per_iter as f64);
    println!("{name:<34} {ns_per_call:>10.2} ns/query  ({elapsed:?})");
}

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args
        .next()
        .expect("usage: bench <file.octant> [filter] [scale]");
    let filter = args.next().filter(|value| value != "all");
    let scale: usize = args
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or(1);
    let wanted = |name: &str| filter.as_deref().is_none_or(|needle| name.contains(needle));
    let bytes = std::fs::read(&path).expect("read container");
    let load_start = Instant::now();
    let ep = Ephemeris::from_bytes(&bytes).expect("valid v4 container");
    println!(
        "loaded {} bytes, {} banks in {:?}, file={}",
        bytes.len(),
        ep.segment_count(),
        load_start.elapsed(),
        path
    );

    macro_rules! run_bench {
        ($name:expr, $iterations:expr, $calls:expr, $body:expr) => {
            if wanted($name) {
                bench($name, ($iterations) * scale, $calls, $body);
            }
        };
    }
    let et0 = 0.0_f64;
    let count = 4_000usize;
    let mut ws = Workspace::new();
    run_bench!("single Earth km", count, 1, |_| {
        let s = ep
            .state_km_et_with(Target(399), Center(0), et0, &mut ws)
            .unwrap();
        black_box(s);
    });
    let mut ws = Workspace::new();
    run_bench!("single Earth AU", count, 1, |_| {
        let s = ep
            .state_au_et_with(Target(399), Center(0), et0, &mut ws)
            .unwrap();
        black_box(s);
    });
    let mut ws = Workspace::new();
    run_bench!("single Mars bary", count, 1, |_| {
        let s = ep
            .state_km_et_with(Target(4), Center(0), et0, &mut ws)
            .unwrap();
        black_box(s);
    });

    for batch in [4usize, 64, 1024] {
        let ets: Vec<f64> = (0..batch).map(|i| i as f64 * 1000.0).collect();
        let mut out = vec![empty_state(); batch];
        let mut ws = Workspace::new();
        let iterations = (200_000 / batch).max(100);
        run_bench!(
            &format!("batch {batch} Earth dates"),
            iterations,
            batch,
            |_| {
                ep.state_km_et_batch_with(Target(399), Center(0), &ets, &mut out, &mut ws)
                    .unwrap();
                black_box(&out);
            }
        );
    }

    // Four bodies at one date, through states_many and through a scalar loop.
    let targets = [399_i32, 4, 5, 3];
    let date = octant_core::JulianDate::<octant_core::Tdb>::J2000;
    let queries: Vec<Query> = targets
        .iter()
        .map(|&target| Query::new(Target(target), Center(0), date))
        .collect();
    let mut out = vec![empty_state(); 4];
    run_bench!("states_many 4 bodies", count, 4, |_| {
        ep.states_many(&queries, &mut out).unwrap();
        black_box(&out);
    });
    let mut ws = Workspace::new();
    run_bench!("4 bodies scalar loop", count, 4, |_| {
        for &target in &targets {
            let s = ep
                .state_au_et_with(Target(target), Center(0), et0, &mut ws)
                .unwrap();
            black_box(s);
        }
    });
}
