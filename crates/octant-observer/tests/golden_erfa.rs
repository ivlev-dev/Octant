//! ERFA v2.0.1 golden vectors for refraction and observed places.
//!
//! Values are taken verbatim from `src/t_erfa_c.c` of ERFA v2.0.1
//! (commit `9915ba38c9365f8b0738269b8c2ac1fdd5f8dee3`, SHA-256 of
//! `t_erfa_c.c`: `8a92d0099c48df31ca566bea881c19497dc295dba58dba7136cc2f8443c31f15`).
//! The Earth/Sun fixture is the `eraEpv00` output used by
//! `octant-apparent/tests/observer_chain.rs` for the same date.

#![allow(clippy::excessive_precision)]

use octant_apparent::{ApparentPlace, BarycentricState, EarthSunState, ObserverState, Site};
#[cfg(feature = "iau2000a")]
use octant_apparent::{Star, StarExt};
use octant_frames::{PnModel, Rot3, era00, geodetic_to_itrs, pom00, sp00};
use octant_observer::{Refraction, Weather, observe, refco};
use octant_time::__math::sqrt;
#[cfg(feature = "iau2000a")]
use octant_time::Tdb;
use octant_time::{EopSample, EopTable, Epoch, LeapTable, Utc};

fn assert_close(actual: f64, expected: f64, tolerance: f64, label: &str) {
    let diff = (actual - expected).abs();
    assert!(
        diff <= tolerance,
        "{label}: actual={actual:.17e} expected={expected:.17e} diff={diff:.3e} tol={tolerance:.1e}"
    );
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
fn golden_refco_matches_erfa() {
    let weather = Weather::new(800.0, 10.0, 0.9, 0.4).expect("weather in domain");
    let (refa, refb) = refco(weather).expect("refco");
    assert_close(refa, 0.2264949956241415009e-3, 1e-15, "refa");
    assert_close(refb, -0.2598658261729343970e-6, 1e-18, "refb");
}

/// Reproduces the ERFA `eraApio13` diurnal-aberration magnitude and local
/// CIRS-to-observed rotation needed to feed the same raw CIRS coordinates
/// into our `observe`, which by design does not apply aberration again.
fn erfa_apio13_diurnal_aberration(observer: &ObserverState, ri: f64, di: f64) -> ApparentPlace {
    const OM: f64 = 1.002_737_811_911_354_48 * core::f64::consts::TAU / 86_400.0;
    const CMPS: f64 = 299_792_458.0;
    let tt = observer.tt();
    let ut1 = observer.ut1();
    let orient = observer.orientation();
    let site = observer.site().geodetic;
    let theta = era00(ut1);
    let sp = sp00(tt);

    // eraPvtob: W^T * r_ITRS, then rotate by theta and form velocity.
    let itrs = geodetic_to_itrs(site).expect("site ITRS");
    let xyz = pom00(orient.xp, orient.yp, sp)
        .inverse()
        .apply_position([itrs.x_m, itrs.y_m, itrs.z_m]);
    let x = xyz[0];
    let y = xyz[1];
    let (sin_theta, cos_theta) = octant_time::__math::sin_cos(theta);
    let v1 = OM * (-sin_theta * x - cos_theta * y);
    let v2 = OM * (cos_theta * x - sin_theta * y);
    let diurab = sqrt(v1 * v1 + v2 * v2) / CMPS;

    // Local equatorial rotation r = Rz(elong) * W * Rz(theta), matching
    // ERFA `eraApco`'s CIRS-to-local matrix.
    let r = Rot3::rz(theta, 0.0)
        .then(pom00(orient.xp, orient.yp, sp))
        .then(Rot3::rz(site.lon_rad, 0.0));

    // Raw CIRS unit vector -> local equatorial frame -> diurnal aberration.
    let (sin_ri, cos_ri) = octant_time::__math::sin_cos(ri);
    let (sin_di, cos_di) = octant_time::__math::sin_cos(di);
    let cirs = [cos_di * cos_ri, cos_di * sin_ri, sin_di];
    let local = r.apply_position(cirs);
    let f = 1.0 - diurab * local[1];
    let local_ab = [f * local[0], f * (local[1] + diurab), f * local[2]];
    let mut corrected = r.inverse().apply_position(local_ab);
    let norm = sqrt(
        corrected[0] * corrected[0] + corrected[1] * corrected[1] + corrected[2] * corrected[2],
    );
    corrected[0] /= norm;
    corrected[1] /= norm;
    corrected[2] /= norm;
    let mut ra = octant_time::__math::atan2(corrected[1], corrected[0]);
    if ra < 0.0 {
        ra += core::f64::consts::TAU;
    }
    let dec = octant_time::__math::atan2(
        corrected[2],
        sqrt(corrected[0] * corrected[0] + corrected[1] * corrected[1]),
    );
    ApparentPlace {
        ra_cirs_rad: ra,
        dec_cirs_rad: dec,
        unit_cirs: corrected,
        light_time_days: None,
        t_emit_tdb: None,
    }
}

#[test]
fn golden_atio13_matches_erfa() {
    let observer = fixture_observer(PnModel::Iau2006_2000B);
    let ri = 2.710121572969038991;
    let di = 0.1729371367218230438;
    let apparent = erfa_apio13_diurnal_aberration(&observer, ri, di);
    let weather = Weather::new(731.0, 12.8, 0.59, 0.55).expect("weather");
    let observed = observe(&apparent, &observer, Refraction::Standard(weather)).expect("observe");

    assert_close(observed.azimuth_rad, 0.9233952224895122499e-1, 1e-12, "aob");
    assert_close(observed.zenith_rad, 1.407758704513549991, 1e-12, "zob");
    assert_close(
        observed.hour_angle_rad,
        -0.9247619879881698140e-1,
        1e-12,
        "hob",
    );
    assert_close(
        observed.declination_rad,
        0.1717653435756234676,
        1e-12,
        "dob",
    );
    assert_close(observed.ra_observed_rad, 2.710085107988480746, 1e-12, "rob");
}

#[cfg(feature = "iau2000a")]
#[test]
fn golden_atco13_matches_erfa() {
    let model = PnModel::Iau2006_2000A;
    let observer = fixture_observer(model);
    let j2000 = Epoch::<Tdb>::J2000;
    let dec = 0.174;
    let star = Star::new(2.71, dec, 1e-5 * dec.cos(), 5e-6, 0.1, 55.0, j2000).expect("valid star");
    let apparent = star.apparent(&observer, model).expect("apparent star");
    let weather = Weather::new(731.0, 12.8, 0.59, 0.55).expect("weather");
    let observed = observe(&apparent, &observer, Refraction::Standard(weather)).expect("observe");

    assert_close(observed.azimuth_rad, 0.9251774485485515207e-1, 1e-12, "aob");
    assert_close(observed.zenith_rad, 1.407661405256499357, 1e-12, "zob");
    assert_close(
        observed.hour_angle_rad,
        -0.9265154431529724692e-1,
        1e-12,
        "hob",
    );
    assert_close(
        observed.declination_rad,
        0.1716626560072526200,
        1e-12,
        "dob",
    );
    assert_close(observed.ra_observed_rad, 2.710260453504961012, 1e-12, "rob");
    assert_close(
        observed.equation_of_origins_rad.expect("eo"),
        -0.003020548354802412839,
        1e-14,
        "eo",
    );
}

#[test]
fn standard_refraction_zero_pressure_and_domain() {
    let observer = fixture_observer(PnModel::Iau2006_2000B);
    let ri = 2.710121572969038991;
    let di = 0.1729371367218230438;
    let apparent = erfa_apio13_diurnal_aberration(&observer, ri, di);
    let none = observe(&apparent, &observer, Refraction::None).expect("no refraction");
    let zero_pressure = Weather::new(0.0, 12.8, 0.59, 0.55).expect("zero pressure weather");
    let zero =
        observe(&apparent, &observer, Refraction::Standard(zero_pressure)).expect("zero pressure");
    assert_eq!(none.zenith_rad, zero.zenith_rad);
    assert_eq!(none.altitude_rad, zero.altitude_rad);
    assert!(none.azimuth_rad >= 0.0 && none.azimuth_rad < core::f64::consts::TAU);
    assert_eq!(zero.true_zenith_rad, zero.zenith_rad);
    assert!(none.azimuth_rad >= 0.0 && none.azimuth_rad < core::f64::consts::TAU);
}
