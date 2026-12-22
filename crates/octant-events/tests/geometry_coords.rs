//! Tests for illumination geometry, directions and coordinate helpers.

use std::f64::consts::{FRAC_PI_2, PI};

use octant_apparent::ApparentPlace;
use octant_events::{
    Direction, EventsError, Illumination, declination_rad, longitude_rad, right_ascension_rad,
    true_ecliptic_of_date, true_equator_of_date,
};
use octant_frames::{EarthOrientation, PnModel, gcrs_to_cirs, icrs_to_true_equator_of_date};
use octant_time::{
    __math::{sin_cos, sqrt},
    Epoch, Tt,
};

fn unit(v: [f64; 3]) -> Direction {
    Direction::new(v).expect("unit")
}

fn assert_dir_close(a: Direction, b: [f64; 3]) {
    let av = a.as_array();
    for i in 0..3 {
        assert!(
            (av[i] - b[i]).abs() <= 1.0e-11,
            "component {i}: {} vs {}",
            av[i],
            b[i]
        );
    }
}

#[test]
fn illumination_exact_vectors_cardinal_cases() {
    // New moon: body between observer and Sun.
    let new = Illumination::from_observer_vectors([1.0, 0.0, 0.0], [10.0, 0.0, 0.0]).expect("new");
    assert!((new.phase_angle_rad - PI).abs() <= 1.0e-12);
    assert!((new.cos_phase_angle + 1.0).abs() <= 1.0e-12);
    assert!(new.fraction.abs() <= 1.0e-12);

    // Full: observer between body and Sun.
    let full =
        Illumination::from_observer_vectors([1.0, 0.0, 0.0], [-10.0, 0.0, 0.0]).expect("full");
    assert!(full.phase_angle_rad.abs() <= 1.0e-12);
    assert!((full.cos_phase_angle - 1.0).abs() <= 1.0e-12);
    assert!((full.fraction - 1.0).abs() <= 1.0e-12);

    // Quarter: body-to-Sun perpendicular to body-to-observer.
    let quarter =
        Illumination::from_observer_vectors([1.0, 0.0, 0.0], [1.0, 1.0, 0.0]).expect("quarter");
    assert!((quarter.phase_angle_rad - FRAC_PI_2).abs() <= 1.0e-12);
    assert!(quarter.cos_phase_angle.abs() <= 1.0e-12);
    assert!((quarter.fraction - 0.5).abs() <= 1.0e-12);
}

#[test]
fn illumination_scale_invariance_and_domains() {
    let b = [0.7, -0.2, 0.1];
    let s = [-2.0, 4.0, 0.5];
    let one = Illumination::from_observer_vectors(b, s).expect("base");
    let scaled = Illumination::from_observer_vectors(
        [b[0] * 2.5, b[1] * 2.5, b[2] * 2.5],
        [s[0] * 2.5, s[1] * 2.5, s[2] * 2.5],
    )
    .expect("scaled");
    assert!((one.phase_angle_rad - scaled.phase_angle_rad).abs() <= 1.0e-12);
    assert!((one.cos_phase_angle - scaled.cos_phase_angle).abs() <= 1.0e-12);
    assert!((one.fraction - scaled.fraction).abs() <= 1.0e-12);
    assert!((0.0..=1.0).contains(&one.fraction));
    assert!((-1.0..=1.0).contains(&one.cos_phase_angle));
    assert!((0.0..=PI).contains(&one.phase_angle_rad));

    let zero_body = Illumination::from_observer_vectors([0.0; 3], [1.0, 0.0, 0.0]);
    assert_eq!(zero_body, Err(EventsError::OutOfRange));
    let sun_at_body = Illumination::from_observer_vectors([1.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
    assert_eq!(sun_at_body, Err(EventsError::OutOfRange));
    let nan = Illumination::from_observer_vectors([f64::NAN, 0.0, 0.0], [1.0, 0.0, 0.0]);
    assert_eq!(nan, Err(EventsError::NonFinite));
    let inf = Illumination::from_observer_vectors([1.0, 0.0, 0.0], [f64::INFINITY, 0.0, 0.0]);
    assert_eq!(inf, Err(EventsError::NonFinite));
}

#[test]
fn illumination_apparent_directions_and_elongation() {
    let sun = unit([1.0, 0.0, 0.0]);
    let same = unit([1.0, 0.0, 0.0]);
    let opposite = unit([-1.0, 0.0, 0.0]);
    let side = unit([0.0, 1.0, 0.0]);

    let new = Illumination::from_apparent_directions(same, sun).expect("new");
    assert!((new.phase_angle_rad - PI).abs() <= 1.0e-12);
    assert!(new.fraction.abs() <= 1.0e-12);

    let full = Illumination::from_apparent_directions(opposite, sun).expect("full");
    assert!(full.phase_angle_rad.abs() <= 1.0e-12);
    assert!((full.fraction - 1.0).abs() <= 1.0e-12);

    let quarter = Illumination::from_apparent_directions(side, sun).expect("quarter");
    assert!((quarter.phase_angle_rad - FRAC_PI_2).abs() <= 1.0e-12);
    assert!((quarter.fraction - 0.5).abs() <= 1.0e-12);

    // Symmetric in the two direction arguments.
    let swapped = Illumination::from_apparent_directions(sun, side).expect("swapped");
    assert!((quarter.phase_angle_rad - swapped.phase_angle_rad).abs() <= 1.0e-12);
    assert!((quarter.fraction - swapped.fraction).abs() <= 1.0e-12);

    let elong = Illumination::elongation_from_directions(side, sun).expect("elongation");
    assert!((elong - FRAC_PI_2).abs() <= 1.0e-12);
    assert!((elong - (PI - quarter.phase_angle_rad)).abs() <= 1.0e-12);
    let elong_swap =
        Illumination::elongation_from_directions(sun, side).expect("elongation swapped");
    assert!((elong - elong_swap).abs() <= 1.0e-12);
}

#[test]
fn direction_validation_and_angles() {
    assert_eq!(
        Direction::new([0.0, 0.0, 0.0]),
        Err(EventsError::OutOfRange)
    );
    assert_eq!(
        Direction::new([f64::NAN, 0.0, 0.0]),
        Err(EventsError::NonFinite)
    );
    assert_eq!(
        Direction::from_unit([f64::INFINITY, 1.0, 0.0]),
        Err(EventsError::NonFinite)
    );

    let x = unit([2.0, 0.0, 0.0]);
    let y = unit([0.0, 3.0, 0.0]);
    let z = unit([0.0, 0.0, -5.0]);
    assert!((x.dot(x) - 1.0).abs() <= 1.0e-12);
    let cross = x.cross(y);
    assert!((cross[2] - 1.0).abs() <= 1.0e-12);
    assert!((x.separation(y) - FRAC_PI_2).abs() <= 1.0e-12);
    assert!((x.separation(x)).abs() <= 1.0e-12);
    assert!((x.separation(unit([-1.0, 0.0, 0.0])) - PI).abs() <= 1.0e-12);

    assert!(longitude_rad(x).abs() <= 1.0e-12);
    assert!((longitude_rad(y) - FRAC_PI_2).abs() <= 1.0e-12);
    assert!((right_ascension_rad(unit([0.0, -1.0, 0.0])) - 1.5 * PI).abs() <= 1.0e-12);
    assert!((declination_rad(z) + FRAC_PI_2).abs() <= 1.0e-12);
    let lon = longitude_rad(unit([-1.0, -0.0, 0.0]));
    assert!((0.0..2.0 * PI).contains(&lon));
    assert!((lon - PI).abs() <= 1.0e-12);
}

fn place_from_gcrs(unit_cirs: [f64; 3]) -> ApparentPlace {
    let norm = sqrt(
        unit_cirs[0] * unit_cirs[0] + unit_cirs[1] * unit_cirs[1] + unit_cirs[2] * unit_cirs[2],
    );
    let u = [
        unit_cirs[0] / norm,
        unit_cirs[1] / norm,
        unit_cirs[2] / norm,
    ];
    let ra = octant_time::__math::atan2(u[1], u[0]);
    let mut ra_mod = ra;
    if ra_mod < 0.0 {
        ra_mod += 2.0 * PI;
    }
    let xy = sqrt(u[0] * u[0] + u[1] * u[1]);
    let dec = octant_time::__math::atan2(u[2], xy);
    ApparentPlace {
        ra_cirs_rad: ra_mod,
        dec_cirs_rad: dec,
        unit_cirs: u,
        light_time_days: None,
        t_emit_tdb: None,
    }
}

fn check_coordinate_chain(model: PnModel) {
    let tt = Epoch::<Tt>::from_jd_parts(2_451_545.0, 0.0).expect("J2000 TT");
    let orient = EarthOrientation::default();
    let gcrs = [0.6, -0.8, 0.0];
    let q = gcrs_to_cirs(tt, model, orient).expect("Q");
    let unit_cirs = q.apply_position(gcrs);
    let place = place_from_gcrs(unit_cirs);

    let equator = true_equator_of_date(&place, tt, model, orient).expect("true equator");
    let expected_eq = icrs_to_true_equator_of_date(tt, model)
        .expect("true equator transform")
        .apply_position(gcrs);
    assert_dir_close(equator, expected_eq);

    let ecliptic = true_ecliptic_of_date(&place, tt, model, orient).expect("true ecliptic");
    let deps = match model {
        PnModel::Iau2006_2000B => octant_frames::nut00b(tt).deps,
        PnModel::Iau2006_2000A => {
            #[cfg(feature = "iau2000a")]
            {
                octant_frames::nut06a(tt).deps
            }
            #[cfg(not(feature = "iau2000a"))]
            {
                unreachable!("2000A not available without feature")
            }
        }
        _ => unreachable!("known model"),
    };
    let eps = octant_frames::obl06(tt) + deps;
    let (sin_e, cos_e) = sin_cos(eps);
    let expected_ecl = [
        expected_eq[0],
        expected_eq[1] * cos_e + expected_eq[2] * sin_e,
        -expected_eq[1] * sin_e + expected_eq[2] * cos_e,
    ];
    assert_dir_close(ecliptic, expected_ecl);
}

#[test]
fn coordinate_helpers_match_frame_chain() {
    check_coordinate_chain(PnModel::Iau2006_2000B);
    #[cfg(feature = "iau2000a")]
    check_coordinate_chain(PnModel::Iau2006_2000A);
}

#[cfg(not(feature = "iau2000a"))]
#[test]
fn coordinate_helpers_report_unavailable_model() {
    let tt = Epoch::<Tt>::from_jd_parts(2_451_545.0, 0.0).expect("J2000 TT");
    let orient = EarthOrientation::default();
    let place = place_from_gcrs([1.0, 0.0, 0.0]);
    let expected = Err(EventsError::Frame(
        octant_frames::FrameError::ModelUnavailable,
    ));
    let eq = true_equator_of_date(&place, tt, PnModel::Iau2006_2000A, orient);
    assert_eq!(eq, expected);
    let ecl = true_ecliptic_of_date(&place, tt, PnModel::Iau2006_2000A, orient);
    assert_eq!(ecl, expected);
}

#[test]
fn coordinate_helpers_validate_apparent_place() {
    let tt = Epoch::<Tt>::from_jd_parts(2_451_545.0, 0.0).expect("J2000 TT");
    let orient = EarthOrientation::default();
    let model = PnModel::Iau2006_2000B;

    let mut bad = place_from_gcrs([1.0, 0.0, 0.0]);
    bad.ra_cirs_rad = f64::NAN;
    assert_eq!(
        true_equator_of_date(&bad, tt, model, orient),
        Err(EventsError::NonFinite)
    );
    let mut zero = place_from_gcrs([1.0, 0.0, 0.0]);
    zero.unit_cirs = [0.0; 3];
    assert_eq!(
        true_ecliptic_of_date(&zero, tt, model, orient),
        Err(EventsError::OutOfRange)
    );
    let mut non_unit = place_from_gcrs([1.0, 0.0, 0.0]);
    non_unit.unit_cirs = [2.0, 0.0, 0.0];
    assert_eq!(
        true_equator_of_date(&non_unit, tt, model, orient),
        Err(EventsError::OutOfRange)
    );
}
