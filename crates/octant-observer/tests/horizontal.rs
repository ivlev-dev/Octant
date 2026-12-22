//! Horizontal coordinates, weather validation and refraction domain tests.

use octant_apparent::{
    ApparentPlace, BarycentricState, EarthSunState, ObserverError, ObserverState, Site,
};
use octant_frames::{PnModel, Rot3, era00, pom00, sp00};
use octant_observer::{Refraction, Weather, observe, refco};
use octant_time::__math::{atan2, sin_cos, sqrt};
use octant_time::{EopSample, EopTable, Epoch, LeapEntry, LeapTable, Tai};

const TAU: f64 = core::f64::consts::TAU;
const PI: f64 = core::f64::consts::PI;

fn assert_close(actual: f64, expected: f64, tolerance: f64, label: &str) {
    let diff = (actual - expected).abs();
    assert!(
        diff <= tolerance,
        "{label}: actual={actual:.17e} expected={expected:.17e} diff={diff:.3e}"
    );
}

fn simple_earth_sun() -> EarthSunState {
    let earth = BarycentricState::from_au_per_day([1.0, 0.0, 0.0], [0.0, 0.0, 0.0]).expect("earth");
    let sun = BarycentricState::from_au_per_day([0.0, 0.0, 0.0], [0.0, 0.0, 0.0]).expect("sun");
    EarthSunState::new(earth, sun).expect("states")
}

fn simple_observer(site: Site) -> ObserverState {
    let leap = LeapTable::iers();
    let samples = [
        EopSample {
            mjd_utc: 51_544,
            ut1_minus_utc: 0.0,
            xp: 0.0,
            yp: 0.0,
            dx: 0.0,
            dy: 0.0,
        },
        EopSample {
            mjd_utc: 51_545,
            ut1_minus_utc: 0.0,
            xp: 0.0,
            yp: 0.0,
            dx: 0.0,
            dy: 0.0,
        },
    ];
    let eop = EopTable::new(&samples, "simple").expect("eop");
    let tai = Epoch::<Tai>::from_jd_parts(2_451_545.0, 0.0).expect("J2000 TAI");
    ObserverState::from_tai(site, tai, &leap, &eop, PnModel::Iau2006_2000B, |_| {
        Ok(simple_earth_sun())
    })
    .expect("observer")
}

fn apparent_from_cirs(vector: [f64; 3]) -> ApparentPlace {
    let norm = sqrt(vector[0] * vector[0] + vector[1] * vector[1] + vector[2] * vector[2]);
    let unit = [vector[0] / norm, vector[1] / norm, vector[2] / norm];
    let mut ra = atan2(unit[1], unit[0]);
    if ra < 0.0 {
        ra += TAU;
    }
    let dec = atan2(unit[2], sqrt(unit[0] * unit[0] + unit[1] * unit[1]));
    ApparentPlace {
        ra_cirs_rad: ra,
        dec_cirs_rad: dec,
        unit_cirs: unit,
        light_time_days: None,
        t_emit_tdb: None,
    }
}

fn cirs_for_itrs(observer: &ObserverState, itrs: [f64; 3]) -> ApparentPlace {
    let sp = sp00(observer.tt());
    let w = pom00(observer.orientation().xp, observer.orientation().yp, sp);
    let t = Rot3::rz(era00(observer.ut1()), 0.0).then(w);
    let cirs = t.inverse().apply_position(itrs);
    apparent_from_cirs(cirs)
}

#[test]
fn cardinal_directions_and_azimuth_convention() {
    let observer = simple_observer(Site::new(0.0, 0.0, 0.0).expect("site"));

    // At lat=0, lon=0 the local ENU basis in ITRS is E=[0,1,0],
    // N=[0,0,1], U=[1,0,0].
    let east = observe(
        &cirs_for_itrs(&observer, [0.0, 1.0, 0.0]),
        &observer,
        Refraction::None,
    )
    .expect("east");
    assert_close(east.azimuth_rad, PI / 2.0, 1e-12, "east az");
    assert_close(east.altitude_rad, 0.0, 1e-12, "east alt");
    assert_close(east.zenith_rad, PI / 2.0, 1e-12, "east zenith");

    let north = observe(
        &cirs_for_itrs(&observer, [0.0, 0.0, 1.0]),
        &observer,
        Refraction::None,
    )
    .expect("north");
    assert_close(north.azimuth_rad, 0.0, 1e-12, "north az");
    assert_close(north.altitude_rad, 0.0, 1e-12, "north alt");

    let west = observe(
        &cirs_for_itrs(&observer, [0.0, -1.0, 0.0]),
        &observer,
        Refraction::None,
    )
    .expect("west");
    assert_close(west.azimuth_rad, 3.0 * PI / 2.0, 1e-12, "west az");

    let south = observe(
        &cirs_for_itrs(&observer, [0.0, 0.0, -1.0]),
        &observer,
        Refraction::None,
    )
    .expect("south");
    assert_close(south.azimuth_rad, PI, 1e-12, "south az");

    let zenith = observe(
        &cirs_for_itrs(&observer, [1.0, 0.0, 0.0]),
        &observer,
        Refraction::None,
    )
    .expect("zenith");
    assert_close(zenith.azimuth_rad, 0.0, 1e-12, "zenith az convention");
    assert_close(zenith.zenith_rad, 0.0, 1e-10, "zenith z");
    assert_close(zenith.altitude_rad, PI / 2.0, 1e-10, "zenith alt");

    let nadir = observe(
        &cirs_for_itrs(&observer, [-1.0, 0.0, 0.0]),
        &observer,
        Refraction::None,
    )
    .expect("nadir");
    assert_close(nadir.azimuth_rad, 0.0, 1e-12, "nadir az convention");
    assert_close(nadir.zenith_rad, PI, 1e-10, "nadir z");
    assert_close(nadir.altitude_rad, -PI / 2.0, 1e-10, "nadir alt");
}

#[test]
fn southern_hemisphere_negative_longitude_properties() {
    let observer = simple_observer(Site::new(-0.5, -0.8, 100.0).expect("site"));
    let apparent = apparent_from_cirs([0.3, 0.8, -0.5]);
    let observed = observe(&apparent, &observer, Refraction::None).expect("observed");
    assert!(observed.azimuth_rad >= 0.0 && observed.azimuth_rad < TAU);
    assert!(observed.zenith_rad >= 0.0 && observed.zenith_rad <= PI);
    assert_close(
        observed.altitude_rad,
        PI / 2.0 - observed.zenith_rad,
        1e-15,
        "alt = pi/2 - zenith",
    );
    assert_eq!(observed.zenith_rad, observed.true_zenith_rad);
    assert!(observed.hour_angle_rad.is_finite());
    assert!(observed.declination_rad.is_finite());
    assert!(observed.ra_observed_rad >= 0.0 && observed.ra_observed_rad < TAU);
    assert!(observed.equation_of_origins_rad.expect("eo").is_finite());
}

#[test]
fn weather_domain_and_refraction_domain() {
    assert!(Weather::new(0.0, 10.0, 0.5, 0.55).is_ok());
    assert!(Weather::new(1200.0, -100.0, 0.0, 0.1).is_ok());
    assert!(Weather::new(10.0, 60.0, 1.0, 1e6).is_ok());
    for bad in [
        Weather::new(-1.0, 10.0, 0.5, 0.55),
        Weather::new(1201.0, 10.0, 0.5, 0.55),
        Weather::new(1000.0, -101.0, 0.5, 0.55),
        Weather::new(1000.0, 61.0, 0.5, 0.55),
        Weather::new(1000.0, 10.0, -0.1, 0.55),
        Weather::new(1000.0, 10.0, 1.1, 0.55),
        Weather::new(1000.0, 10.0, 0.5, 0.05),
        Weather::new(1000.0, 10.0, 0.5, 1.1e6),
        Weather::new(f64::NAN, 10.0, 0.5, 0.55),
    ] {
        assert_eq!(bad, Err(ObserverError::InvalidWeather));
    }
    let invalid_literal = Weather {
        pressure_hpa: 2000.0,
        temperature_c: 10.0,
        humidity: 0.5,
        wavelength_um: 0.55,
    };
    assert_eq!(refco(invalid_literal), Err(ObserverError::InvalidWeather));
    let zero = Weather::new(0.0, 10.0, 0.5, 0.55).expect("zero pressure");
    assert_eq!(refco(zero), Ok((0.0, 0.0)));
    // Singular saturation-vapour denominator inside the broad domain must be
    // a typed error rather than NaN/Inf.
    let singular = Weather::new(100.0, 60.0, 0.5, 0.55).expect("domain valid");
    assert!(matches!(
        refco(singular),
        Err(ObserverError::OutOfRange | ObserverError::NonFinite)
    ));

    let observer = simple_observer(Site::new(0.0, 0.0, 0.0).expect("site"));
    let horizon = cirs_for_itrs(&observer, [0.0, 1.0, 0.0]);
    let standard = Weather::standard_optical();
    // True altitude 0° is below the 3° standard-refraction domain.
    assert_eq!(
        observe(&horizon, &observer, Refraction::Standard(standard)).err(),
        Some(ObserverError::OutOfRange)
    );
    // Zero pressure disables refraction and avoids the domain restriction.
    let zero = Weather::new(0.0, 10.0, 0.5, 0.55).expect("zero");
    let zero_observed = observe(&horizon, &observer, Refraction::Standard(zero)).expect("zero");
    assert_eq!(zero_observed.zenith_rad, zero_observed.true_zenith_rad);
    assert_eq!(
        zero_observed.zenith_rad,
        horizon_zenith(&observer, &horizon)
    );

    // At altitude 45°, standard refraction lifts the object (zenith smaller).
    let s = sqrt(0.5);
    let above = cirs_for_itrs(&observer, [s, 0.0, s]);
    let observed = observe(&above, &observer, Refraction::Standard(standard)).expect("refr");
    let none = observe(&above, &observer, Refraction::None).expect("none");
    assert!(observed.zenith_rad < none.zenith_rad);
    assert!(observed.altitude_rad > none.altitude_rad);
    assert_close(
        observed.zenith_rad,
        none.zenith_rad - 1.0e-4,
        1.0e-3,
        "refraction magnitude at 45 deg",
    );
}

fn horizon_zenith(observer: &ObserverState, apparent: &ApparentPlace) -> f64 {
    observe(apparent, observer, Refraction::None)
        .expect("none")
        .zenith_rad
}

#[test]
fn apparent_place_validation_and_observer_required_fields() {
    let observer = simple_observer(Site::new(0.0, 0.0, 0.0).expect("site"));
    let mut bad = apparent_from_cirs([1.0, 0.0, 0.0]);
    bad.ra_cirs_rad = f64::NAN;
    assert_eq!(
        observe(&bad, &observer, Refraction::None).err(),
        Some(ObserverError::NonFinite)
    );
    let mut bad = apparent_from_cirs([1.0, 0.0, 0.0]);
    bad.unit_cirs[0] = f64::INFINITY;
    assert_eq!(
        observe(&bad, &observer, Refraction::None).err(),
        Some(ObserverError::NonFinite)
    );
    let mut bad = apparent_from_cirs([1.0, 0.0, 0.0]);
    bad.dec_cirs_rad = PI;
    assert_eq!(
        observe(&bad, &observer, Refraction::None).err(),
        Some(ObserverError::OutOfRange)
    );
    // Unused helper import sanity: sin_cos exercise for deterministic input.
    let (s, c) = sin_cos(0.5);
    assert!(s > 0.0 && c > 0.0);
}

#[test]
fn leap_table_builder_accepts_custom_entries() {
    let entries = [
        LeapEntry {
            mjd: 41_317,
            ref_mjd: 41_317,
            offset_at_ref: 10.0,
            rate_per_day: 0.0,
        },
        LeapEntry {
            mjd: 41_499,
            ref_mjd: 41_499,
            offset_at_ref: 11.0,
            rate_per_day: 0.0,
        },
    ];
    let table = LeapTable::new(&entries, "custom").expect("table");
    assert_eq!(table.id(), "custom");
}
