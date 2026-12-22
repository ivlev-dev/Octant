//! Synthetic v6 tests for the DE facade: body mapping, chains, coverage, units,
//! batches and errors.
#![allow(clippy::needless_range_loop)]

mod support;

use octant_core::{AU_KM, Cartesian, JulianDate, State, Tdb};
use octant_data::DataError;
use octant_data::FORMAT_VERSION_V6;
use octant_data::ids::NumericEncoding;
use octant_jpl::{Body, Center, Ephemeris, EvalError, Target};
use support::{SectionSpec, assemble, enc1_bank, jd_from_et};

fn constant_bank(target: i32, center: i32, x: f64, y: f64, z: f64) -> Vec<u8> {
    enc1_bank(
        target,
        center,
        0,
        0.0,
        1000.0,
        false,
        &[([vec![x], vec![y], vec![z]], None)],
    )
}

fn section(target: i32, center: i32, bank: Vec<u8>) -> SectionSpec {
    SectionSpec::new(
        target,
        center,
        0,
        jd_from_et(0.0),
        jd_from_et(1000.0),
        NumericEncoding::ChebUniformFixed,
        1,
        bank,
    )
}

fn fixture() -> Vec<u8> {
    let mut sections = vec![
        section(1, 0, constant_bank(1, 0, 10.0, 0.0, 0.0)),
        section(2, 0, constant_bank(2, 0, 20.0, 0.0, 0.0)),
        section(199, 1, constant_bank(199, 1, 0.5, 0.0, 0.0)),
        section(3, 0, constant_bank(3, 0, 100.0, 0.0, 0.0)),
        section(399, 3, constant_bank(399, 3, 1.0, 0.0, 0.0)),
        section(301, 3, constant_bank(301, 3, -0.25, 0.5, 0.0)),
        section(4, 0, constant_bank(4, 0, 40.0, 0.0, 0.0)),
        section(10, 0, constant_bank(10, 0, 0.1, 0.0, 0.0)),
    ];
    assemble(&mut sections)
}

fn approx(a: f64, b: f64, tol: f64) {
    assert!((a - b).abs() <= tol, "expected {b}, got {a}");
}

#[test]
fn legacy_v5_container_is_rejected_with_supported_v6() {
    let mut bytes = fixture();
    bytes[8..10].copy_from_slice(&5_u16.to_le_bytes());
    match Ephemeris::from_bytes(&bytes) {
        Err(EvalError::Container(DataError::UnsupportedVersion { found, supported })) => {
            assert_eq!(found, 5);
            assert_eq!(supported, FORMAT_VERSION_V6);
        }
        other => panic!("expected UnsupportedVersion, got {other:?}"),
    }
}

#[test]
fn bodies_chains_units_and_derived_states() {
    let bytes = fixture();
    let ep = Ephemeris::from_bytes(&bytes).unwrap();
    let time = JulianDate::<Tdb>::J2000;

    let emb = ep.state_km(Body::Emb, time).unwrap();
    approx(emb.position.x, 100.0, 1e-12);
    let earth = ep.state_km(Body::Earth, time).unwrap();
    approx(earth.position.x, 101.0, 1e-12);
    let moon = ep.state_km(Body::Moon, time).unwrap();
    approx(moon.position.x, 99.75, 1e-12);
    approx(moon.position.y, 0.5, 1e-12);
    let sun = ep.state_km(Body::Sun, time).unwrap();
    approx(sun.position.x, 0.1, 1e-12);

    // Planet segment present: Mercury uses 199<-1 + 1<-0.
    let mercury = ep.state_km(Body::Mercury, time).unwrap();
    approx(mercury.position.x, 10.5, 1e-12);
    let mercury_bary = ep.state_km(Body::MercuryBarycenter, time).unwrap();
    approx(mercury_bary.position.x, 10.0, 1e-12);
    // No 299<-2 segment: Venus falls back to barycenter 2.
    let venus = ep.state_km(Body::Venus, time).unwrap();
    approx(venus.position.x, 20.0, 1e-12);
    // Mars falls back to barycenter 4.
    let mars = ep.state_km(Body::Mars, time).unwrap();
    approx(mars.position.x, 40.0, 1e-12);
    assert!(matches!(
        ep.state_km(Body::Pluto, time),
        Err(EvalError::MissingSegment { body_id: 11, .. })
    ));

    // Heeliocentric and geocentric derived states.
    let helio_earth = ep.state_helio_km(Body::Earth, time).unwrap();
    approx(helio_earth.position.x, 100.9, 1e-12);
    let geo_moon = ep.state_geo_km(Body::Moon, time).unwrap();
    approx(geo_moon.position.x, -1.25, 1e-12);
    approx(geo_moon.position.y, 0.5, 1e-12);
    assert_eq!(ep.state_geo_km(Body::Earth, time).unwrap().position.x, 0.0);
    assert_eq!(ep.state_helio_km(Body::Sun, time).unwrap().position.x, 0.0);

    // AU and AU/day conversion.
    let au = ep.state(Body::Earth, time).unwrap();
    approx(au.position.x, 101.0 / AU_KM, 1e-15);
    let au_et = ep.state_et(Body::Earth, 0.0).unwrap();
    approx(au_et.position.x, au.position.x, 1e-12);

    // Coverage intersections for derived bodies.
    assert_eq!(
        ep.coverage(Body::Earth),
        Some((jd_from_et(0.0), jd_from_et(1000.0)))
    );
    assert_eq!(
        ep.coverage(Body::Mercury),
        Some((jd_from_et(0.0), jd_from_et(1000.0)))
    );
    assert_eq!(ep.coverage(Body::Pluto), None);
    assert!(ep.validity().is_some());
    assert!(ep.segments().count() >= 8);
}

#[test]
fn batches_match_scalar_and_validate_atomically() {
    let bytes = fixture();
    let ep = Ephemeris::from_bytes(&bytes).unwrap();
    let dates = [
        JulianDate::<Tdb>::J2000,
        JulianDate::<Tdb>::from_jd(2_451_545.0 + 0.001).unwrap(),
        JulianDate::<Tdb>::from_jd(2_451_545.0 + 0.002).unwrap(),
        JulianDate::<Tdb>::from_jd(2_451_545.0 + 0.003).unwrap(),
        JulianDate::<Tdb>::from_jd(2_451_545.0 + 0.004).unwrap(),
    ];
    let mut out = [State::new(Cartesian::new(0.0, 0.0, 0.0), Cartesian::new(0.0, 0.0, 0.0)); 5];
    ep.state_batch(Body::Earth, &dates, &mut out).unwrap();
    for (slot, date) in out.iter().zip(dates) {
        let scalar = ep.state(Body::Earth, date).unwrap();
        approx(slot.position.x, scalar.position.x, 1e-14);
    }
    let mut km = out;
    ep.state_geo_batch(Body::Moon, &dates, &mut km).unwrap();
    for (slot, date) in km.iter().zip(dates) {
        let scalar = ep.state_geo(Body::Moon, date).unwrap();
        approx(slot.position.x, scalar.position.x, 1e-14);
    }
    let sentinel = State::new(Cartesian::new(9.0, 9.0, 9.0), Cartesian::new(9.0, 9.0, 9.0));
    let mut untouched = [sentinel; 4];
    assert!(matches!(
        ep.state_batch(Body::Earth, &dates[..3], &mut untouched),
        Err(EvalError::LengthMismatch { .. })
    ));
    assert_eq!(untouched, [sentinel; 4]);
}

#[test]
fn generic_queries_and_file_loader() {
    let bytes = fixture();
    let ep = Ephemeris::from_bytes(&bytes).unwrap();
    let queries = [
        octant_jpl::QueryEt::new(Target(3), Center(0), 0.0),
        octant_jpl::QueryEt::new(Target(4), Center(0), 100.0),
    ];
    let mut out = [State::new(Cartesian::new(0.0, 0.0, 0.0), Cartesian::new(0.0, 0.0, 0.0)); 2];
    ep.states_many_et(&queries, &mut out).unwrap();
    approx(out[0].position.x, 100.0 / AU_KM, 1e-15);
    approx(out[1].position.x, 40.0 / AU_KM, 1e-15);
}
