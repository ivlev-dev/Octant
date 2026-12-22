//! Env-gated checks against a locally converted real star catalog container.
//!
//! Real Hipparcos/Gaia data are never committed, vendored or required by CI.
//! When `OCTANT_STARS_OCTANT` is unset the test returns immediately.

use std::fs;

use octant_stars::StarCatalog;
use octant_time::{Epoch, Tdb};

#[test]
fn hipparcos_reference_container_when_available() {
    let Some(path) = std::env::var_os("OCTANT_STARS_OCTANT") else {
        return;
    };
    let bytes = fs::read(path).expect("read reference container");
    let catalog = StarCatalog::from_bytes(&bytes).expect("valid reference container");
    assert_eq!(catalog.len(), 117_955);

    let epoch = Epoch::<Tdb>::from_parts(-3_196, 48_600.0).expect("J1991.25");

    let sirius = catalog.find_by_id(32_349).expect("HIP 32349");
    assert_eq!(sirius.name(), "HIP 32349");
    assert!(!sirius.has_rv());
    let star = sirius.star();
    assert!((star.ra_rad() - 1.767_818_535_9).abs() < 1e-12);
    assert!((star.dec_rad() + 0.291_699_374_8).abs() < 1e-12);
    assert!((star.parallax_arcsec() - 0.379_21).abs() < 1e-12);
    assert_eq!(star.reference_epoch(), epoch);

    let vega = catalog.find_by_id(91_262).expect("HIP 91262");
    assert_eq!(vega.name(), "HIP 91262");
    assert!(!vega.has_rv());
    let star = vega.star();
    assert!((star.ra_rad() - 4.873_554_572_8).abs() < 1e-12);
    assert!((star.dec_rad() - 0.676_890_926_2).abs() < 1e-12);
    assert!((star.parallax_arcsec() - 0.130_23).abs() < 1e-12);
    assert_eq!(star.reference_epoch(), epoch);
}
