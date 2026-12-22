//! `libm` numeric smoke test (`no_std` + `libm` path).
//!
//! ```text
//! cargo test -p octant-elpmpp02 --no-default-features --features libm --test libm_smoke
//! ```

#![cfg(all(not(feature = "std"), feature = "libm"))]

use octant_core::{JulianDate, Tdb};
use octant_elpmpp02::{Elpmpp02, Variant};

mod support;

const JD: f64 = 2_444_239.5;
const X: f64 = 43_890.282_40;
const Y: f64 = 381_188.727_45;
const Z: f64 = -31_633.381_65;

#[test]
fn libm_table8_epoch_matches() {
    let path = match support::data_path(Variant::Llr) {
        Some(path) => path,
        None => {
            eprintln!("skipping: set OCTANT_ELPMPP02_FILE to a converted container");
            return;
        }
    };
    let bytes =
        std::fs::read(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    let dataset = Elpmpp02::from_bytes(&bytes).expect("parse container");
    let date = JulianDate::<Tdb>::from_jd(JD).expect("finite date");
    let state = dataset.state_cartesian(date).expect("in range");
    assert!((state.x_km - X).abs() < 1e-3);
    assert!((state.y_km - Y).abs() < 1e-3);
    assert!((state.z_km - Z).abs() < 1e-3);
    assert!(state.velocity().iter().all(|value| value.is_finite()));
}
