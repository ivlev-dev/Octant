//! libm numeric smoke test (no_std + libm path).
//!
//! The unit tests in the library are `std`-gated, so they cannot exercise the
//! `libm` branch. This integration test is compiled only for
//! `--no-default-features --features libm,vsop87a` and checks one official
//! `vsop87.chk` record end-to-end through the libm code path.
//!
//! Run with:
//!
//! ```text
//! cargo test -p octant-vsop87 --no-default-features --features libm,vsop87a \
//!     --test libm_smoke
//! ```

#![cfg(all(not(feature = "std"), feature = "libm", feature = "vsop87a"))]

use octant_core::{JulianDate, Tdb};
use octant_vsop87::vsop87::a::{Body, Dataset};

/// Official VSOP87A Earth record at J2000 from `vsop87.chk`.
const X: f64 = -0.177_135_458_6;
const Y: f64 = 0.967_241_623_7;
const Z: f64 = -0.000_003_900_0;
const VX: f64 = -0.017_207_624_0;
const VY: f64 = -0.003_158_788_1;
const VZ: f64 = 0.000_000_106_9;

const POSITION_TOLERANCE: f64 = 5e-9;
const VELOCITY_TOLERANCE: f64 = 5e-10;

#[test]
fn libm_earth_j2000_matches_vsop87_chk() {
    let path = if let Some(path) = std::env::var_os("OCTANT_VSOP87A_FILE") {
        std::path::PathBuf::from(path)
    } else if let Some(dir) = std::env::var_os("OCTANT_DATA_DIR") {
        std::path::PathBuf::from(dir).join("vsop87a.octant")
    } else {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../data/vsop87/octant/vsop87a.octant")
    };
    let bytes =
        std::fs::read(&path).unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    let dataset = Dataset::from_bytes(&bytes).expect("parse vsop87a.octant");

    let state = dataset
        .state(Body::Earth, JulianDate::<Tdb>::J2000)
        .expect("Earth is inside its validity window");

    assert!(
        (state.position.x - X).abs() <= POSITION_TOLERANCE
            && (state.position.y - Y).abs() <= POSITION_TOLERANCE
            && (state.position.z - Z).abs() <= POSITION_TOLERANCE,
        "position {:?} differs from vsop87.chk",
        state.position
    );
    assert!(
        (state.velocity.x - VX).abs() <= VELOCITY_TOLERANCE
            && (state.velocity.y - VY).abs() <= VELOCITY_TOLERANCE
            && (state.velocity.z - VZ).abs() <= VELOCITY_TOLERANCE,
        "velocity {:?} differs from vsop87.chk",
        state.velocity
    );
}
