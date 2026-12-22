//! Real-kernel sanity check (optional): set `OCTANT_JPL_DE440S` to a converted
//! v6 `de440s.octant` to run.
#![allow(clippy::excessive_precision, clippy::inconsistent_digit_grouping)]

use octant_core::{AU_KM, Cartesian, JulianDate, State, Tdb};
use octant_spk::{Center, Ephemeris, Target, Workspace};

const J2000_EARTH: [f64; 6] = [
    -1.842722784343177e-1,
    8.847811839446797e-1,
    3.838199903352893e-1,
    -1.720224660838933e-2,
    -2.904925902864380e-3,
    -1.259427912196141e-3,
];
const Y2025_MARS: [f64; 6] = [
    -5.274164728925163e-1,
    1.376995857364710e0,
    6.459773197432460e-1,
    -1.270467411479119e-2,
    -3.162816692234347e-3,
    -1.107852840109519e-3,
];

#[test]
fn real_de440s_matches_horizons_and_batch() {
    let Some(path) = std::env::var_os("OCTANT_JPL_DE440S") else {
        eprintln!("skipping: set OCTANT_JPL_DE440S to a converted v6 de440s container");
        return;
    };
    let bytes = std::fs::read(&path).expect("read de440s container");
    let ephemeris = Ephemeris::from_bytes(&bytes).expect("valid v6 de440s");
    assert!(ephemeris.segments().count() >= 14);

    let earth = ephemeris.state_au_et(Target(399), Center(0), 0.0).unwrap();
    let got = [
        earth.position.x,
        earth.position.y,
        earth.position.z,
        earth.velocity.x,
        earth.velocity.y,
        earth.velocity.z,
    ];
    let worst = (0..3)
        .map(|i| (got[i] - J2000_EARTH[i]).abs())
        .fold(0.0_f64, f64::max);
    eprintln!(
        "Earth J2000 dpos = {} au ({} m)",
        worst,
        worst * AU_KM * 1000.0
    );
    assert!(worst * AU_KM * 1000.0 < 1000.0);

    let jd_2025 = 2_460_676.5_f64;
    let et_2025 = (jd_2025 - 2_451_545.0) * 86_400.0;
    let mars = ephemeris
        .state_au_et(Target(4), Center(0), et_2025)
        .unwrap();
    let got = [
        mars.position.x,
        mars.position.y,
        mars.position.z,
        mars.velocity.x,
        mars.velocity.y,
        mars.velocity.z,
    ];
    let worst = (0..3)
        .map(|i| (got[i] - Y2025_MARS[i]).abs())
        .fold(0.0_f64, f64::max);
    eprintln!(
        "Mars 2025 dpos = {} au ({} m)",
        worst,
        worst * AU_KM * 1000.0
    );
    assert!(worst * AU_KM * 1000.0 < 1000.0);

    // Batch of 1024 dates across a year matches scalar evaluation closely.
    let ets: Vec<f64> = (0..1024).map(|i| i as f64 * 31_536.0).collect();
    let mut out =
        vec![State::new(Cartesian::new(0.0, 0.0, 0.0), Cartesian::new(0.0, 0.0, 0.0)); 1024];
    ephemeris
        .state_batch(
            Target(399),
            Center(0),
            &ets.iter()
                .map(|&et| JulianDate::<Tdb>::from_jd(2_451_545.0 + et / 86_400.0).unwrap())
                .collect::<Vec<_>>(),
            &mut out,
        )
        .unwrap();
    assert!(out.iter().all(|state| state.position.x.is_finite()));

    let mut km_a =
        vec![State::new(Cartesian::new(0.0, 0.0, 0.0), Cartesian::new(0.0, 0.0, 0.0)); 1024];
    let mut km_b =
        vec![State::new(Cartesian::new(0.0, 0.0, 0.0), Cartesian::new(0.0, 0.0, 0.0)); 1024];
    let mut ws = Workspace::new();
    ephemeris
        .state_km_et_batch_with(Target(399), Center(0), &ets, &mut km_a, &mut ws)
        .unwrap();
    for (index, &et) in ets.iter().enumerate() {
        km_b[index] = ephemeris.state_km_et(Target(399), Center(0), et).unwrap();
    }
    for index in 0..1024 {
        let dp = (0..3)
            .map(|i| (km_a[index].position_array()[i] - km_b[index].position_array()[i]).abs())
            .fold(0.0_f64, f64::max);
        assert!(
            dp < 1e-6,
            "batch/scalar position mismatch at {index}: {dp} km"
        );
    }
}
