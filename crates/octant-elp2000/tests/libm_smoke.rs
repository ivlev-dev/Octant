//! `libm` numeric smoke test (`no_std` + `libm` path).
//!
//! The library's unit tests are `std`-gated, so they cannot exercise the
//! `libm` branch of `sin`/`cos`/`atan2`. This integration test is compiled only
//! for `--no-default-features --features libm[,linear-phase]` and checks one
//! official Table H epoch end-to-end through the `libm` code path. Without
//! `linear-phase` it also covers the direct multiplier evaluation, which is the
//! minimal `no_std` configuration.
//!
//! ```text
//! cargo test -p octant-elp2000 --no-default-features --features libm --test libm_smoke
//! cargo test -p octant-elp2000 --no-default-features --features libm,linear-phase --test libm_smoke
//! ```

#![cfg(all(not(feature = "std"), feature = "libm"))]

use octant_core::{JulianDate, Tdb};
use octant_elp2000::Elp82b;

/// Table H, JD 2 469 000.5 (km, J2000 mean ecliptic/equinox).
const JD: f64 = 2_469_000.5;
const X: f64 = -361_602.985_36;
const Y: f64 = 44_996.995_10;
const Z: f64 = -30_696.653_16;
/// The notice prints five decimals; the reference Fortran lands at 4.9e-6 km.
const TOLERANCE: f64 = 1.0e-5;

#[test]
fn libm_table_h_epoch_matches() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../data/elp82b/octant/elp82b.octant"
    );
    let bytes = std::fs::read(path).expect("read elp82b.octant");
    let dataset = Elp82b::from_bytes(&bytes).expect("parse elp82b.octant");

    let date = JulianDate::<Tdb>::from_jd(JD).expect("finite date");
    let state = dataset.state_cartesian(date).expect("in range");
    assert!(
        (state.x_km - X).abs() <= TOLERANCE
            && (state.y_km - Y).abs() <= TOLERANCE
            && (state.z_km - Z).abs() <= TOLERANCE,
        "position {:?} differs from Table H",
        state.position()
    );
    assert!(state.velocity().iter().all(|value| value.is_finite()));
}
