//! Observer state, apparent-star golden chain and body/light-time tests.
//!
//! The composite `apparent_star` golden values were produced once with an
//! out-of-tree harness linked against ERFA v2.0.1 (tag `v2.0.1`, commit
//! `9915ba38c9365f8b0738269b8c2ac1fdd5f8dee3`): `eraUtctai`, `eraTaitt`,
//! `eraEors`, `eraEpv00`, `eraPnm06a`, `eraBpn2xy`, `eraS06`, `eraEra00`,
//! `eraSp00`, `eraApco` and `eraAtciq`. The Earth/Sun states below are the
//! `eraEpv00` output at TT = (2456384.5, 0.97003164359259253) and are passed
//! to our observer through a synthetic closure, so no ephemeris crate is
//! needed.

#![allow(clippy::excessive_precision)]

use octant_apparent::{
    ApparentBodyOptions, ApparentError, BarycentricState, Deflection, EarthSunState,
    GeometricState, LightTimeOptions, ObserverError, ObserverState, Site, Star,
    StarApparentOptions, StarExt, StarPropagationOptions, apparent_body, apparent_body_geometric,
    apparent_star, astrometric_body, geometric_body, propagate_star,
};
use octant_frames::{GeodeticWgs84, PnModel};
use octant_time::{EopSample, EopTable, Epoch, LeapTable, Tai, Tdb, Utc};

const TWOPI: f64 = core::f64::consts::TAU;

fn assert_close(actual: f64, expected: f64, tolerance: f64, label: &str) {
    let diff = (actual - expected).abs();
    assert!(
        diff <= tolerance,
        "{label}: actual={actual:.17e} expected={expected:.17e} diff={diff:.3e} tol={tolerance:.1e}"
    );
}

fn assert_vec3(actual: [f64; 3], expected: [f64; 3], tolerance: f64, label: &str) {
    for i in 0..3 {
        assert_close(actual[i], expected[i], tolerance, &format!("{label}[{i}]"));
    }
}

fn fixture_eop() -> [EopSample; 2] {
    [
        EopSample {
            mjd_utc: 56_384,
            ut1_minus_utc: 0.1550675,
            xp: 2.47230737e-7,
            yp: 1.82640464e-6,
            dx: 0.0,
            dy: 0.0,
        },
        EopSample {
            mjd_utc: 56_385,
            ut1_minus_utc: 0.1550675,
            xp: 2.47230737e-7,
            yp: 1.82640464e-6,
            dx: 0.0,
            dy: 0.0,
        },
    ]
}

fn fixture_site() -> Site {
    Site::new(-0.527800806, -1.2345856, 2738.0).expect("valid site")
}

fn fixture_earth_sun() -> EarthSunState {
    // eraEpv00 at TT = (2456384.5, 0.97003164359259253).
    let earth = BarycentricState::from_au_per_day(
        [
            -0.97417043766901634,
            -0.21152008203538797,
            -0.091758302425478583,
        ],
        [
            0.0036436582423750833,
            -0.015428731944935825,
            -0.0066892202378644947,
        ],
    )
    .expect("valid earth");
    let heliocentric = [
        -0.97345826501215749,
        -0.2092153065587693,
        -0.090699647709202746,
    ];
    let helio_vel = [
        0.0036373660146885385,
        -0.015428401098908235,
        -0.0066889237449130985,
    ];
    let sun = BarycentricState::from_au_per_day(
        [
            earth.position_au[0] - heliocentric[0],
            earth.position_au[1] - heliocentric[1],
            earth.position_au[2] - heliocentric[2],
        ],
        [
            earth.velocity_au_per_day[0] - helio_vel[0],
            earth.velocity_au_per_day[1] - helio_vel[1],
            earth.velocity_au_per_day[2] - helio_vel[2],
        ],
    )
    .expect("valid sun");
    EarthSunState::new(earth, sun).expect("valid states")
}

fn fixture_observer(model: PnModel) -> ObserverState {
    let leap = LeapTable::iers();
    let samples = fixture_eop();
    let eop = EopTable::new(&samples, "synthetic-2013-04-16").expect("valid EOP");
    let utc = Epoch::<Utc>::from_jd_parts(2_456_384.5, 0.969254051, &leap).expect("valid UTC");
    ObserverState::from_utc(fixture_site(), utc, &leap, &eop, model, |_tdb| {
        Ok(fixture_earth_sun())
    })
    .expect("observer state")
}

#[test]
fn site_validates_and_normalizes() {
    let site = Site::new(-0.25, 0.5, 100.0).expect("valid");
    assert_close(site.geodetic.lon_rad, TWOPI - 0.25, 1e-15, "lon");
    assert_eq!(site.geodetic.lat_rad, 0.5);
    assert_eq!(site.geodetic.height_m, 100.0);
    assert_eq!(
        Site::new(f64::NAN, 0.0, 0.0),
        Err(ObserverError::InvalidSite)
    );
    assert_eq!(
        Site::new(0.0, core::f64::consts::FRAC_PI_2 + 1e-12, 0.0),
        Err(ObserverError::InvalidSite)
    );
    assert_eq!(
        Site::new(0.0, 0.0, 1e9 + 1.0),
        Err(ObserverError::InvalidSite)
    );
    let from_geo = Site::from_geodetic(GeodeticWgs84 {
        lon_rad: TWOPI + 0.25,
        lat_rad: -0.5,
        height_m: -10.0,
    })
    .expect("valid");
    assert_close(from_geo.geodetic.lon_rad, 0.25, 1e-12, "lon wrap");
}

#[test]
fn observer_requires_eop_and_propagates_errors() {
    let leap = LeapTable::iers();
    let samples = fixture_eop();
    let eop = EopTable::new(&samples, "synthetic").expect("valid EOP");
    let tai = Epoch::<Tai>::from_jd_parts(2_456_384.5, 0.96965914359259253).expect("TAI");
    // The table covers MJD 56384..56385 UTC; one year later is outside.
    let tai_later = Epoch::<Tai>::from_jd_parts(2_456_749.5, 0.5).expect("TAI later");
    let site = fixture_site();
    assert_eq!(
        ObserverState::from_tai(
            site,
            tai_later,
            &leap,
            &eop,
            PnModel::Iau2006_2000B,
            |_| Ok(fixture_earth_sun()),
        ),
        Err(ObserverError::MissingEop)
    );
    assert_eq!(
        ObserverState::from_tai(site, tai, &leap, &eop, PnModel::Iau2006_2000B, |_| Err(
            ObserverError::Ephemeris
        ),),
        Err(ObserverError::Ephemeris)
    );
    let bad_state = EarthSunState {
        earth: BarycentricState {
            position_au: [f64::NAN, 0.0, 0.0],
            velocity_au_per_day: [0.0; 3],
        },
        sun: fixture_earth_sun().sun,
    };
    assert_eq!(
        ObserverState::from_tai(site, tai, &leap, &eop, PnModel::Iau2006_2000B, |_| Ok(
            bad_state
        ),),
        Err(ObserverError::InvalidState)
    );
}

#[test]
fn observer_state_matches_erfa_apco_geometry() {
    let observer = fixture_observer(PnModel::Iau2006_2000B);
    assert_eq!(observer.site(), fixture_site());
    assert_eq!(observer.model(), PnModel::Iau2006_2000B);
    // ERFA t_apco13/apco13 geometry values for the same synthetic Earth/Sun.
    assert_vec3(
        observer.observer_barycentric().position_au,
        [
            -0.97418271073208551,
            -0.21151301904898623,
            -0.091798401894973847,
        ],
        1e-10,
        "observer_barycentric.position",
    );
    assert_vec3(
        observer.sun_to_observer_unit(),
        [
            -0.97364255725868987,
            -0.20924521216034789,
            -0.090755781538862823,
        ],
        1e-10,
        "sun_to_observer_unit",
    );
    assert_close(
        observer.sun_distance_au(),
        0.99982332409139185,
        1e-10,
        "sun_distance_au",
    );
    assert_vec3(
        observer.velocity_over_c(),
        [
            2.0787049945205506e-5,
            -8.9553601332388372e-5,
            -3.8633389930558729e-5,
        ],
        1e-12,
        "velocity_over_c",
    );
    assert_close(observer.bm1(), 0.99999999502775605, 1e-12, "bm1");
    assert_eq!(observer.orientation().xp, 2.47230737e-7);
    assert_eq!(observer.orientation().yp, 1.82640464e-6);
    assert!(
        observer
            .geocentric()
            .position_m
            .iter()
            .all(|v| v.is_finite())
    );
    assert!(observer.ut1().seconds_of_day().is_finite());
}

#[cfg(feature = "iau2000a")]
#[test]
fn golden_apparent_star_matches_erfa_atciq() {
    let observer = fixture_observer(PnModel::Iau2006_2000A);
    let j2000 = Epoch::<Tdb>::J2000;

    let dec = 0.174;
    let star = Star::new(2.71, dec, 1e-5 * dec.cos(), 5e-6, 0.1, 55.0, j2000).expect("valid star");
    let place = apparent_star(&star, &observer, PnModel::Iau2006_2000A).expect("apparent");
    assert_close(place.ra_cirs_rad, 2.7102974865123404, 1e-11, "j2000 ra");
    assert_close(place.dec_cirs_rad, 0.17283379216905342, 1e-11, "j2000 dec");
    assert!(place.light_time_days.is_none());
    assert!(place.t_emit_tdb.is_none());
    assert_close(
        place.unit_cirs[0] * place.unit_cirs[0]
            + place.unit_cirs[1] * place.unit_cirs[1]
            + place.unit_cirs[2] * place.unit_cirs[2],
        1.0,
        1e-14,
        "unit norm",
    );

    // Catalog at J1991.25 propagated by the ERFA-compatible pmsafe chain.
    let j1991_25 = Epoch::<Tdb>::from_jd_parts(2_400_000.5, 48_348.562_5).expect("epoch");
    let dec1 = 0.5;
    let star1991 = Star::new(
        1.0,
        dec1,
        2.0e-5 * dec1.cos(),
        -3.0e-5,
        0.05,
        -12.0,
        j1991_25,
    )
    .expect("valid star");
    let place1991 = star1991
        .apparent(&observer, PnModel::Iau2006_2000A)
        .expect("apparent");
    assert_close(place1991.ra_cirs_rad, 1.0009764220713628, 1e-11, "j1991 ra");
    assert_close(
        place1991.dec_cirs_rad,
        0.50002024104038889,
        1e-11,
        "j1991 dec",
    );

    let astrometric = star1991.astrometric(&observer).expect("astrometric");
    assert!(astrometric.unit_icrs.iter().all(|v| v.is_finite()));
    assert!(astrometric.distance_au.is_none());
}

#[test]
fn star_apparent_is_deterministic_with_both_models() {
    let star = Star::from_julian_year_tdb(1.234, 0.789, 1e-5, -2e-5, 0.01, 10.0, 2000.0)
        .expect("valid star");
    let observer = fixture_observer(PnModel::Iau2006_2000B);
    let p1 = star
        .apparent(&observer, PnModel::Iau2006_2000B)
        .expect("apparent");
    let p2 = apparent_star(&star, &observer, PnModel::Iau2006_2000B).expect("apparent");
    assert_eq!(p1, p2);
    assert!(p1.ra_cirs_rad.is_finite() && p1.dec_cirs_rad.is_finite());
    assert!((0.0..TWOPI).contains(&p1.ra_cirs_rad));
    assert_eq!(
        star.apparent_with_options(
            &observer,
            PnModel::Iau2006_2000B,
            StarApparentOptions {
                exact_space_motion: true,
            },
        ),
        Err(ApparentError::UnsupportedOption)
    );
}

#[test]
fn pole_star_propagation_and_apparent_do_not_divide_by_zero() {
    let epoch = Epoch::<Tdb>::J2000;
    let near_pole = Star::new(
        0.7,
        core::f64::consts::FRAC_PI_2 - 1e-10,
        1e-6,
        -1e-6,
        0.01,
        5.0,
        epoch,
    )
    .expect("valid star");
    let target = Epoch::<Tdb>::from_jd_parts(2_451_545.0, 365.25 * 5.0).expect("epoch");
    let propagated = propagate_star(&near_pole, target, StarPropagationOptions::default())
        .expect("pole-safe propagation");
    assert!(propagated.catalog.dec_rad().is_finite());
    assert!(propagated.catalog.pm_ra_cosdec_rad_per_year().is_finite());
    assert!(propagated.catalog.pm_dec_rad_per_year().is_finite());

    let observer = fixture_observer(PnModel::Iau2006_2000B);
    let place = near_pole
        .apparent(&observer, PnModel::Iau2006_2000B)
        .expect("pole apparent");
    assert!(place.ra_cirs_rad.is_finite() && place.dec_cirs_rad.is_finite());
}

#[test]
fn state_unit_conversions_and_validation() {
    let s = BarycentricState::from_km([149_597_870.7, 0.0, 0.0], [0.0, 29.78, 0.0]).expect("valid");
    assert_close(s.position_au[0], 1.0, 1e-15, "pos km");
    let expected_vel = 29.78 * 86_400.0 / 149_597_870.7;
    assert_close(s.velocity_au_per_day[1], expected_vel, 1e-15, "vel");
    let g = GeometricState::from_au_per_day([1.0, 2.0, 3.0], [0.0; 3]).expect("valid");
    assert_eq!(g.position_au, [1.0, 2.0, 3.0]);
    assert_eq!(
        BarycentricState::new([f64::INFINITY, 0.0, 0.0], [0.0; 3]),
        Err(ApparentError::InvalidState)
    );
    assert_eq!(
        GeometricState::from_km([0.0; 3], [f64::NAN, 0.0, 0.0]),
        Err(ApparentError::InvalidState)
    );
    assert_eq!(
        EarthSunState::new(
            s,
            BarycentricState {
                position_au: [0.0; 3],
                velocity_au_per_day: [f64::NAN, 0.0, 0.0],
            },
        ),
        Err(ApparentError::InvalidState)
    );
}

#[test]
fn body_light_time_and_geometric_comparison() {
    let observer = fixture_observer(PnModel::Iau2006_2000B);
    let target_state = BarycentricState::from_au_per_day([0.5, 0.2, -0.1], [0.0, 0.001, 0.0])
        .expect("valid target");
    let opts = ApparentBodyOptions::default();
    let place = apparent_body(
        &observer,
        PnModel::Iau2006_2000B,
        |_tdb| Ok(target_state),
        opts,
    )
    .expect("apparent body");
    assert!(place.ra_cirs_rad.is_finite() && place.dec_cirs_rad.is_finite());
    let tau = place.light_time_days.expect("body has light time");
    let r_obs = observer.observer_barycentric().position_au;
    let dx = target_state.position_au[0] - r_obs[0];
    let dy = target_state.position_au[1] - r_obs[1];
    let dz = target_state.position_au[2] - r_obs[2];
    let expected_tau = (dx * dx + dy * dy + dz * dz).sqrt() / octant_apparent::C_AU_PER_DAY;
    assert_close(tau, expected_tau, 1e-10, "light_time");
    let t_emit = place.t_emit_tdb.expect("emission epoch");
    let dt = observer
        .tdb()
        .difference(t_emit)
        .expect("finite difference")
        .to_seconds()
        / 86_400.0;
    assert_close(dt, tau, 1e-12, "t_emit - t_obs == -tau");

    // The geometric adapter sees a fixed observer at t_obs and the same
    // geometric vector; its result must agree with the barycentric path.
    let rel_pos = [dx, dy, dz];
    let rel_vel = target_state.velocity_au_per_day;
    let geom = apparent_body_geometric(
        &observer,
        PnModel::Iau2006_2000B,
        |_tdb| GeometricState::new(rel_pos, rel_vel),
        opts,
    )
    .expect("apparent geometric");
    assert_close(geom.ra_cirs_rad, place.ra_cirs_rad, 1e-12, "geom ra");
    assert_close(geom.dec_cirs_rad, place.dec_cirs_rad, 1e-12, "geom dec");

    let gp = geometric_body(&observer, |_tdb| Ok(target_state)).expect("geometric body");
    assert_close(
        gp.distance_au,
        expected_tau * octant_apparent::C_AU_PER_DAY,
        1e-12,
        "distance",
    );
    assert_eq!(gp.epoch_tdb, observer.tdb());

    let astro =
        astrometric_body(&observer, |_tdb| Ok(target_state), opts).expect("astrometric body");
    assert_eq!(astro.light_time_days, Some(tau));
    assert_eq!(astro.t_emit_tdb, Some(t_emit));
    assert!(astro.distance_au.is_some());
}

#[test]
fn observer_eop_dx_dy_changes_cirs_direction_and_leap_day_is_continuous() {
    let leap = LeapTable::iers();
    let base_samples = fixture_eop();
    let eop_base = EopTable::new(&base_samples, "base").expect("valid EOP");
    let mut shifted = fixture_eop();
    let mas = 0.001 * octant_time::DAS2R;
    for sample in &mut shifted {
        sample.dx = mas;
        sample.dy = mas;
    }
    let eop_shifted = EopTable::new(&shifted, "shifted").expect("valid EOP");
    let site = fixture_site();
    let utc = Epoch::<Utc>::from_jd_parts(2_456_384.5, 0.969254051, &leap).expect("UTC");
    let observer_base =
        ObserverState::from_utc(site, utc, &leap, &eop_base, PnModel::Iau2006_2000B, |_| {
            Ok(fixture_earth_sun())
        })
        .expect("observer");
    let observer_shifted = ObserverState::from_utc(
        site,
        utc,
        &leap,
        &eop_shifted,
        PnModel::Iau2006_2000B,
        |_| Ok(fixture_earth_sun()),
    )
    .expect("observer");
    let star = Star::new(1.0, 0.5, 0.0, 0.0, 0.01, 0.0, Epoch::<Tdb>::J2000).expect("star");
    let a = apparent_star(&star, &observer_base, PnModel::Iau2006_2000B).expect("apparent");
    let b = apparent_star(&star, &observer_shifted, PnModel::Iau2006_2000B).expect("apparent");
    let dx = b.unit_cirs[0] - a.unit_cirs[0];
    let dy = b.unit_cirs[1] - a.unit_cirs[1];
    let dz = b.unit_cirs[2] - a.unit_cirs[2];
    let shift = (dx * dx + dy * dy + dz * dz).sqrt();
    assert!(shift > 1e-10 && shift < 1e-7, "shift = {shift} rad");

    // Leap day 2016-12-31: EOP samples step UT1-UTC by +1 s while TAI-UTC
    // steps 36 -> 37, so UT1 remains continuous through the leap second.
    let leap_samples = [
        EopSample {
            mjd_utc: 57_753,
            ut1_minus_utc: 0.5,
            xp: 0.0,
            yp: 0.0,
            dx: 0.0,
            dy: 0.0,
        },
        EopSample {
            mjd_utc: 57_754,
            ut1_minus_utc: 1.5,
            xp: 0.0,
            yp: 0.0,
            dx: 0.0,
            dy: 0.0,
        },
        EopSample {
            mjd_utc: 57_755,
            ut1_minus_utc: 1.5,
            xp: 0.0,
            yp: 0.0,
            dx: 0.0,
            dy: 0.0,
        },
    ];
    let leap_eop = EopTable::new(&leap_samples, "leap").expect("valid EOP");
    let utc_before =
        Epoch::<Utc>::parse_utc_iso8601("2016-12-31T23:59:60.5Z", &leap).expect("leap second");
    let utc_after =
        Epoch::<Utc>::parse_utc_iso8601("2017-01-01T00:00:00.5Z", &leap).expect("next second");
    let tai_before = utc_before.to_tai(&leap).expect("TAI");
    let tai_after = utc_after.to_tai(&leap).expect("TAI");
    let obs_before = ObserverState::from_tai(
        site,
        tai_before,
        &leap,
        &leap_eop,
        PnModel::Iau2006_2000B,
        |_| Ok(fixture_earth_sun()),
    )
    .expect("observer before");
    let obs_after = ObserverState::from_tai(
        site,
        tai_after,
        &leap,
        &leap_eop,
        PnModel::Iau2006_2000B,
        |_| Ok(fixture_earth_sun()),
    )
    .expect("observer after");
    let tai_dt = tai_after.difference(tai_before).expect("dt").to_seconds();
    let ut1_dt = obs_after
        .ut1()
        .difference(obs_before.ut1())
        .expect("dt")
        .to_seconds();
    assert_close(tai_dt, 1.0, 1e-6, "TAI step");
    assert_close(ut1_dt, 1.0, 1e-6, "UT1 continuity");
}

#[test]
fn body_options_and_errors() {
    let observer = fixture_observer(PnModel::Iau2006_2000B);
    let target = BarycentricState::from_au_per_day([2.0, 0.0, 0.0], [0.0; 3]).expect("valid");
    let no_deflection = ApparentBodyOptions {
        deflection: Deflection::None,
        light_time: LightTimeOptions::default(),
    };
    let a = apparent_body(
        &observer,
        PnModel::Iau2006_2000B,
        |_| Ok(target),
        no_deflection,
    )
    .expect("body");
    let b = apparent_body(
        &observer,
        PnModel::Iau2006_2000B,
        |_| Ok(target),
        ApparentBodyOptions::default(),
    )
    .expect("body");
    assert!(a.ra_cirs_rad.is_finite() && b.ra_cirs_rad.is_finite());

    let too_few = ApparentBodyOptions {
        deflection: Deflection::None,
        light_time: LightTimeOptions {
            max_iter: 1,
            tol_days: 1e-13,
        },
    };
    assert_eq!(
        apparent_body(&observer, PnModel::Iau2006_2000B, |_| Ok(target), too_few,),
        Err(ApparentError::NoConvergence)
    );
    assert_eq!(
        apparent_body(
            &observer,
            PnModel::Iau2006_2000B,
            |_| {
                Ok(BarycentricState {
                    position_au: [f64::NAN, 0.0, 0.0],
                    velocity_au_per_day: [0.0; 3],
                })
            },
            no_deflection,
        ),
        Err(ApparentError::InvalidState)
    );
    let r_obs = observer.observer_barycentric().position_au;
    assert_eq!(
        apparent_body(
            &observer,
            PnModel::Iau2006_2000B,
            |_| Ok(BarycentricState::from_au_per_day(r_obs, [0.0; 3]).expect("valid")),
            ApparentBodyOptions {
                deflection: Deflection::None,
                light_time: LightTimeOptions {
                    max_iter: 4,
                    tol_days: 1e-13,
                },
            },
        ),
        Err(ApparentError::OutOfRange)
    );
    assert_eq!(
        apparent_body(
            &observer,
            PnModel::Iau2006_2000B,
            |_| Err(ApparentError::Ephemeris),
            ApparentBodyOptions {
                deflection: Deflection::None,
                light_time: LightTimeOptions {
                    max_iter: 4,
                    tol_days: 1e-13,
                },
            },
        ),
        Err(ApparentError::Ephemeris)
    );
}
