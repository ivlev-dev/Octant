//! Star validation, epoch conversion and domain tests.

use octant_stars::{
    CatalogEpoch, DAYS_PER_JULIAN_YEAR, J2000_JULIAN_YEAR, Star, StarError, epoch_from_julian_year,
};
use octant_time::{Epoch, Tdb};

const TAU: f64 = core::f64::consts::TAU;

#[test]
fn star_constructor_normalizes_ra_and_exposes_fields() {
    let star =
        Star::new(-0.25, 0.5, 1.0e-5, -2.0e-5, 0.01, 10.0, Epoch::<Tdb>::J2000).expect("valid");
    assert!((star.ra_rad() - (TAU - 0.25)).abs() < 1e-15);
    assert_eq!(star.dec_rad(), 0.5);
    assert_eq!(star.pm_ra_cosdec_rad_per_year(), 1.0e-5);
    assert_eq!(star.pm_dec_rad_per_year(), -2.0e-5);
    assert_eq!(star.parallax_arcsec(), 0.01);
    assert_eq!(star.radial_velocity_km_per_s(), 10.0);
    assert_eq!(star.reference_epoch(), Epoch::<Tdb>::J2000);
    assert_eq!(star.reference_julian_year(), 2000.0);
}

#[test]
fn catalog_epoch_converts_both_ways() {
    assert_eq!(CatalogEpoch::J2000.julian_year(), 2000.0);
    assert_eq!(CatalogEpoch::J1991_25.julian_year(), 1991.25);
    assert_eq!(CatalogEpoch::J2016.julian_year(), 2016.0);
    let epoch = CatalogEpoch::J1991_25.to_epoch_tdb().expect("valid");
    let back = CatalogEpoch::from_epoch_tdb(epoch).expect("finite");
    assert!((back.julian_year() - 1991.25).abs() < 1e-12);

    let year_epoch = Star::epoch_from_julian_year_tdb(2016.0).expect("valid");
    let expected = Epoch::<Tdb>::from_jd_parts(
        2_451_545.0,
        (2016.0 - J2000_JULIAN_YEAR) * DAYS_PER_JULIAN_YEAR,
    )
    .expect("valid");
    assert_eq!(year_epoch, expected);
}

#[test]
fn validation_rejects_non_finite_and_out_of_domain_values() {
    let epoch = Epoch::<Tdb>::J2000;
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(
            Star::new(bad, 0.0, 0.0, 0.0, 0.0, 0.0, epoch),
            Err(StarError::NonFinite)
        );
        assert_eq!(epoch_from_julian_year(bad), Err(StarError::NonFinite));
    }
    assert_eq!(
        Star::new(
            0.0,
            core::f64::consts::FRAC_PI_2 + 1e-12,
            0.0,
            0.0,
            0.0,
            0.0,
            epoch
        ),
        Err(StarError::InvalidField)
    );
    assert_eq!(
        Star::new(0.0, 0.0, 1.0e-3 + 1e-12, 0.0, 0.0, 0.0, epoch),
        Err(StarError::OutOfRange)
    );
    assert_eq!(
        Star::new(0.0, 0.0, 0.0, 0.0, -1.0e4 - 1.0, 0.0, epoch),
        Err(StarError::OutOfRange)
    );
    assert_eq!(
        Star::new(0.0, 0.0, 0.0, 0.0, 0.0, 1.0e5 + 1.0, epoch),
        Err(StarError::OutOfRange)
    );
    assert_eq!(epoch_from_julian_year(1.0e12), Err(StarError::OutOfRange));
}

#[test]
fn polar_star_is_accepted_and_negative_parallax_is_documented() {
    let star = Star::from_julian_year_tdb(
        0.0,
        core::f64::consts::FRAC_PI_2,
        0.0,
        0.0,
        -0.5,
        0.0,
        2000.0,
    )
    .expect("negative parallax is handled by pmsafe policy");
    assert_eq!(star.parallax_arcsec(), -0.5);
    let _ = CatalogEpoch::J2016;
}
