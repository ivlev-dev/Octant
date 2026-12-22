//! Synthetic v6 numerical container tests for all seven encodings, graph
//! resolution, priority/coverage, batch atomicity and evaluator errors.
#![allow(
    clippy::approx_constant,
    clippy::inconsistent_digit_grouping,
    clippy::needless_range_loop,
    clippy::cloned_ref_to_slice_refs
)]

mod support;

use octant_core::{Cartesian, State};
use octant_data::ids::NumericEncoding;
use octant_data::{
    DataError, FORMAT_VERSION_V6, NUMERIC_FLAG_LAGRANGE, NUMERIC_FLAG_LAGRANGE18,
    NUMERIC_FLAG_SPLIT_HERMITE, NUMERIC_FLAG_STORED_VELOCITY, Verify,
};
use octant_spk::{Center, Ephemeris, EvalError, QueryEt, Target, Workspace};
use support::{
    SectionSpec, TableRecord, assemble, elements_bank, enc1_bank, enc2_bank, enc3_bank, et_from_jd,
    jd_from_et, kepler_bank, mda_bank, sample_cheb_record, tabular_bank,
};

fn state(px: f64, py: f64, pz: f64, vx: f64, vy: f64, vz: f64) -> State<Cartesian> {
    State::new(Cartesian::new(px, py, pz), Cartesian::new(vx, vy, vz))
}

fn clenshaw(coeffs: &[f64], x: f64, derivative: bool) -> f64 {
    if coeffs.is_empty() {
        return 0.0;
    }
    let two = 2.0 * x;
    if derivative {
        let mut b1 = 0.0;
        let mut b2 = 0.0;
        for k in (1..coeffs.len()).rev() {
            let b0 = two * b1 - b2 + k as f64 * coeffs[k];
            b2 = b1;
            b1 = b0;
        }
        b1
    } else {
        let mut b1 = 0.0;
        let mut b2 = 0.0;
        for k in (1..coeffs.len()).rev() {
            let b0 = two * b1 - b2 + coeffs[k];
            b2 = b1;
            b1 = b0;
        }
        x * b1 - b2 + coeffs[0]
    }
}

fn approx(a: f64, b: f64, tol: f64) {
    assert!(
        (a - b).abs() <= tol,
        "expected {b}, got {a}, diff {}",
        (a - b).abs()
    );
}

#[test]
fn legacy_v5_container_is_rejected_with_supported_v6() {
    let pos = sample_cheb_record(1, 0.0);
    let bank = enc1_bank(1, 0, 0, 0.0, 100.0, false, &[(pos, None)]);
    let mut sections = vec![SectionSpec::new(
        1,
        0,
        0,
        jd_from_et(0.0),
        jd_from_et(100.0),
        NumericEncoding::ChebUniformFixed,
        1,
        bank,
    )];
    let mut bytes = assemble(&mut sections);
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
fn cheb_uniform_derived_stored_batch_and_boundaries() {
    let pos0 = sample_cheb_record(3, 1.0);
    let pos1 = sample_cheb_record(3, 5.0);
    let bank = enc1_bank(
        1,
        0,
        0,
        0.0,
        100.0,
        false,
        &[(pos0.clone(), None), (pos1.clone(), None)],
    );
    let mut sections = vec![SectionSpec::new(
        1,
        0,
        0,
        jd_from_et(0.0),
        jd_from_et(200.0),
        NumericEncoding::ChebUniformFixed,
        2,
        bank,
    )];
    let bytes = assemble(&mut sections);
    let ep = Ephemeris::from_bytes(&bytes).unwrap();
    assert!(ep.payload_verified());

    let check = |et: f64, expected_record: usize, x: f64| {
        let got = ep.state_km_et(Target(1), Center(0), et).unwrap();
        let coeffs = if expected_record == 0 { &pos0 } else { &pos1 };
        let radius = 50.0;
        for component in 0..3 {
            let (px, py, pz) = match component {
                0 => (got.position.x, got.velocity.x, 0.0),
                1 => (got.position.y, got.velocity.y, 0.0),
                _ => (got.position.z, got.velocity.z, 0.0),
            };
            let _ = (py, pz);
            let expected_pos = clenshaw(&coeffs[component], x, false);
            let expected_vel = clenshaw(&coeffs[component], x, true) / radius;
            approx(px, expected_pos, 1e-11);
            approx(py, expected_vel, 1e-11);
        }
    };
    check(0.0, 0, -1.0);
    check(25.0, 0, -0.5);
    check(99.999, 0, (99.999 - 50.0) / 50.0);
    check(100.0, 1, -1.0);
    check(175.0, 1, 0.5);
    check(200.0, 1, 1.0);

    // Board boundary between records: 100.0 belongs to record 1.
    let before = ep.state_km_et(Target(1), Center(0), 100.0 - 1e-6).unwrap();
    let at = ep.state_km_et(Target(1), Center(0), 100.0).unwrap();
    assert_ne!(before.position.x, at.position.x);

    // SIMD batch matches scalar.
    let ets = [0.0, 25.0, 150.0, 200.0];
    let mut batch = [state(0.0, 0.0, 0.0, 0.0, 0.0, 0.0); 4];
    ep.state_km_et_batch(Target(1), Center(0), &ets, &mut batch)
        .unwrap();
    for (index, &et) in ets.iter().enumerate() {
        let scalar = ep.state_km_et(Target(1), Center(0), et).unwrap();
        approx(batch[index].position.x, scalar.position.x, 1e-12);
        approx(batch[index].velocity.x, scalar.velocity.x, 1e-12);
    }

    // Stored velocity bank.
    let stored_bank = enc1_bank(
        2,
        0,
        0,
        0.0,
        100.0,
        true,
        &[(pos0.clone(), Some(sample_cheb_record(3, 20.0)))],
    );
    let mut sections = vec![SectionSpec::new(
        2,
        0,
        0,
        jd_from_et(0.0),
        jd_from_et(100.0),
        NumericEncoding::ChebUniformFixed,
        1,
        stored_bank,
    )];
    let bytes = assemble(&mut sections);
    let ep = Ephemeris::from_bytes(&bytes).unwrap();
    let got = ep.state_km_et(Target(2), Center(0), 25.0).unwrap();
    let vel = sample_cheb_record(3, 20.0);
    approx(got.velocity.x, clenshaw(&vel[0], -0.5, false), 1e-12);
    approx(got.position.x, clenshaw(&pos0[0], -0.5, false), 1e-12);
}

#[test]
fn cheb_table_with_block_index_and_shared_boundary() {
    let mut records = Vec::new();
    for index in 0..70 {
        let mid = index as f64 * 10.0 + 5.0;
        records.push(TableRecord {
            mid,
            radius: 5.0,
            position: [vec![index as f64], vec![0.0], vec![0.0]],
            velocity: Some([vec![index as f64 * 0.5], vec![0.0], vec![0.0]]),
        });
    }
    let bank = enc2_bank(3, 0, 0, &records, true);
    let mut sections = vec![SectionSpec::new(
        3,
        0,
        0,
        jd_from_et(0.0),
        jd_from_et(700.0),
        NumericEncoding::ChebTable,
        70,
        bank,
    )];
    let bytes = assemble(&mut sections);
    let ep = Ephemeris::from_bytes(&bytes).unwrap();
    for (et, expected) in [
        (0.0, 0.0),
        (5.0, 0.0),
        (9.9, 0.0),
        (10.0, 0.0),
        (10.1, 1.0),
        (355.0, 35.0),
        (699.9, 69.0),
    ] {
        let got = ep.state_km_et(Target(3), Center(0), et).unwrap();
        approx(got.position.x, expected, 1e-12);
        approx(got.velocity.x, expected * 0.5, 1e-12);
    }
    assert!(matches!(
        ep.state_km_et(Target(3), Center(0), 701.0),
        Err(EvalError::OutOfRange { .. })
    ));

    // Derived velocity when descriptors do not store velocity.
    let derived = enc2_bank(
        4,
        0,
        0,
        &[TableRecord {
            mid: 0.0,
            radius: 100.0,
            position: [
                vec![1.0, 2.0, 3.0],
                vec![0.0, 1.0, 0.0],
                vec![5.0, 0.0, 0.0],
            ],
            velocity: None,
        }],
        true,
    );
    let mut sections = vec![SectionSpec::new(
        4,
        0,
        0,
        jd_from_et(-100.0),
        jd_from_et(100.0),
        NumericEncoding::ChebTable,
        1,
        derived,
    )];
    let bytes = assemble(&mut sections);
    let ep = Ephemeris::from_bytes(&bytes).unwrap();
    let got = ep.state_km_et(Target(4), Center(0), 50.0).unwrap();
    approx(
        got.position.x,
        clenshaw(&[1.0, 2.0, 3.0], 0.5, false),
        1e-12,
    );
    approx(
        got.velocity.x,
        clenshaw(&[1.0, 2.0, 3.0], 0.5, true) / 100.0,
        1e-12,
    );
}

#[test]
fn cheb_velocity_integral_scales_and_normalized() {
    let record = [
        vec![2.0, 0.5, 10.0],
        vec![0.0, 0.0, 0.0],
        vec![1.0, 0.0, 0.0],
    ];
    let bank = enc3_bank(
        5,
        0,
        0,
        0.0,
        200.0,
        2.0,
        4.0,
        false,
        std::slice::from_ref(&record),
    );
    let mut sections = vec![SectionSpec::new(
        5,
        0,
        0,
        jd_from_et(0.0),
        jd_from_et(200.0),
        NumericEncoding::ChebVelocity,
        1,
        bank,
    )];
    let bytes = assemble(&mut sections);
    let ep = Ephemeris::from_bytes(&bytes).unwrap();
    let got = ep.state_km_et(Target(5), Center(0), 50.0).unwrap();
    // x=-0.5, raw v = 2 + 0.5*(-0.5) = 1.75; integral of raw v from 0 to -0.5
    // in x times radius 100 = (2*(-0.5)+0.25*0.25)*100 = -93.75.
    approx(got.velocity.x, 1.75 * (2.0 / 4.0), 1e-12);
    approx(got.position.x, 10.0 * 2.0 + (-93.75) * 0.5, 1e-12);
    approx(got.velocity.z, (1.0) * 0.5, 1e-12);

    let normalized = enc3_bank(
        6,
        0,
        0,
        0.0,
        200.0,
        100.0,
        100.0,
        true,
        std::slice::from_ref(&record),
    );
    let mut sections = vec![SectionSpec::new(
        6,
        0,
        0,
        jd_from_et(0.0),
        jd_from_et(200.0),
        NumericEncoding::ChebVelocity,
        1,
        normalized,
    )];
    let bytes = assemble(&mut sections);
    let ep = Ephemeris::from_bytes(&bytes).unwrap();
    let got = ep.state_km_et(Target(6), Center(0), 50.0).unwrap();
    approx(got.velocity.x, 1.75, 1e-12);
    approx(got.position.x, 10.0 - 93.75, 1e-12);
}

fn polynomial(t: f64, c: [f64; 4]) -> f64 {
    c[0] + c[1] * t + c[2] * t * t + c[3] * t * t * t
}

fn poly_derivative(t: f64, c: [f64; 4]) -> f64 {
    c[1] + 2.0 * c[2] * t + 3.0 * c[3] * t * t
}

#[test]
fn tabular_lagrange_uniform_nonuniform_and_workspace() {
    // SPK type 8: uniform Lagrange degree 3 (window 4).
    let c_pos = [1.0, 2.0, 3.0, 4.0];
    let c_vel = [5.0, -1.0, 0.5, 0.25];
    let n = 12;
    let times: Vec<f64> = (0..n).map(|i| i as f64 * 10.0).collect();
    let mut planes = vec![Vec::new(); 6];
    for &t in &times {
        planes[0].push(polynomial(t, c_pos));
        planes[1].push(-polynomial(t, c_pos));
        planes[2].push(2.0 * polynomial(t, c_pos));
        planes[3].push(polynomial(t, c_vel));
        planes[4].push(poly_derivative(t, c_vel));
        planes[5].push(0.5 * t);
    }
    let bank = tabular_bank(
        7,
        0,
        0,
        NUMERIC_FLAG_LAGRANGE,
        3,
        true,
        0.0,
        10.0,
        None,
        &planes,
    );
    let mut sections = vec![SectionSpec::new(
        7,
        0,
        0,
        jd_from_et(0.0),
        jd_from_et(110.0),
        NumericEncoding::Tabular,
        n as u64,
        bank,
    )];
    let bytes = assemble(&mut sections);
    let ep = Ephemeris::from_bytes(&bytes).unwrap();
    let mut ws = Workspace::new();
    for et in [0.0, 5.5, 23.4, 55.0, 109.0] {
        let got = ep
            .state_km_et_with(Target(7), Center(0), et, &mut ws)
            .unwrap();
        approx(got.position.x, polynomial(et, c_pos), 1e-7);
        approx(got.position.y, -polynomial(et, c_pos), 1e-7);
        approx(got.velocity.x, polynomial(et, c_vel), 1e-7);
        approx(got.velocity.y, poly_derivative(et, c_vel), 1e-7);
        approx(got.velocity.z, 0.5 * et, 1e-7);
    }

    // SPK type 9: nonuniform Lagrange degree 2 (window 3).
    let c_quad = [2.0, -1.0, 0.5, 0.0];
    let tags = [0.0, 1.0, 4.0, 10.0, 20.0, 35.0];
    let mut planes = vec![Vec::new(); 6];
    for &t in &tags {
        planes[0].push(polynomial(t, c_quad));
        planes[1].push(t * t);
        planes[2].push(-t);
        planes[3].push(1.0 + t);
        planes[4].push(2.0);
        planes[5].push(0.0);
    }
    let bank = tabular_bank(
        8,
        0,
        0,
        NUMERIC_FLAG_LAGRANGE,
        2,
        false,
        0.0,
        0.0,
        Some(&tags),
        &planes,
    );
    let mut sections = vec![SectionSpec::new(
        8,
        0,
        0,
        jd_from_et(0.0),
        jd_from_et(35.0),
        NumericEncoding::Tabular,
        6,
        bank,
    )];
    let bytes = assemble(&mut sections);
    let ep = Ephemeris::from_bytes(&bytes).unwrap();
    for et in [0.0, 0.5, 7.0, 15.0, 30.0, 35.0] {
        let got = ep
            .state_km_et_with(Target(8), Center(0), et, &mut ws)
            .unwrap();
        approx(got.position.x, polynomial(et, c_quad), 1e-8);
        approx(got.position.y, et * et, 1e-8);
        approx(got.velocity.x, 1.0 + et, 1e-8);
        approx(got.velocity.y, 2.0, 1e-8);
    }

    // SPK type 18 subtype 1 (Lagrange 6-element packets, SPKR18 window).
    let bank = tabular_bank(
        9,
        0,
        0,
        NUMERIC_FLAG_LAGRANGE | NUMERIC_FLAG_LAGRANGE18,
        3,
        false,
        0.0,
        0.0,
        Some(&tags),
        &planes,
    );
    let mut sections = vec![SectionSpec::new(
        9,
        0,
        0,
        jd_from_et(0.0),
        jd_from_et(35.0),
        NumericEncoding::Tabular,
        6,
        bank,
    )];
    let bytes = assemble(&mut sections);
    let ep = Ephemeris::from_bytes(&bytes).unwrap();
    let got = ep.state_km_et(Target(9), Center(0), 12.0).unwrap();
    approx(got.position.x, polynomial(12.0, c_quad), 1e-8);
}

#[test]
fn tabular_type18_subtype1_truncates_window_like_spkr18() {
    let c = [0.0, 0.0, 0.0, 1.0]; // t^3
    let tags = [0.0, 1.0, 2.0, 3.0, 4.0];
    let mut planes = vec![Vec::new(); 6];
    for &t in &tags {
        planes[0].push(t * t * t);
        planes[1].push(t * t);
        planes[2].push(t);
        planes[3].push(1.0);
        planes[4].push(2.0 * t);
        planes[5].push(-1.0);
    }
    let build = |flags: u32, target: i32| {
        let bank = tabular_bank(
            target,
            0,
            0,
            flags,
            3,
            false,
            0.0,
            0.0,
            Some(&tags),
            &planes,
        );
        let mut sections = vec![SectionSpec::new(
            target,
            0,
            0,
            jd_from_et(0.0),
            jd_from_et(4.0),
            NumericEncoding::Tabular,
            5,
            bank,
        )];
        assemble(&mut sections)
    };
    let spkr09_bytes = build(NUMERIC_FLAG_LAGRANGE, 20);
    let spkr18_bytes = build(NUMERIC_FLAG_LAGRANGE | NUMERIC_FLAG_LAGRANGE18, 21);
    let spkr09 = Ephemeris::from_bytes(&spkr09_bytes).unwrap();
    let spkr18 = Ephemeris::from_bytes(&spkr18_bytes).unwrap();
    // At ET=0.5 SPKR09 uses the four points 0..3 (exact for t^3); SPKR18
    // truncates to the three points 0..2, giving a quadratic interpolant.
    let et = 0.5;
    let expected_spkr09 = c[3] * et * et * et;
    approx(
        spkr09
            .state_km_et(Target(20), Center(0), et)
            .unwrap()
            .position
            .x,
        expected_spkr09,
        1e-10,
    );
    approx(
        spkr18
            .state_km_et(Target(21), Center(0), et)
            .unwrap()
            .position
            .x,
        -0.25,
        1e-10,
    );
    // Symmetric truncation near the upper boundary at ET=3.5: points 2..4.
    let et = 3.5;
    approx(
        spkr09
            .state_km_et(Target(20), Center(0), et)
            .unwrap()
            .position
            .x,
        c[3] * et * et * et,
        1e-10,
    );
    approx(
        spkr18
            .state_km_et(Target(21), Center(0), et)
            .unwrap()
            .position
            .x,
        43.25,
        1e-10,
    );
}

#[test]
fn tabular_hermite_uniform_nonuniform_and_split() {
    let c = [0.0, 0.0, 0.0, 1.0]; // t^3
    let d = [1.0, 2.0, 0.0, 0.0]; // 1 + 2t
    let n = 10;
    let times: Vec<f64> = (0..n).map(|i| i as f64 * 10.0).collect();
    let mut planes = vec![Vec::new(); 6];
    for &t in &times {
        planes[0].push(polynomial(t, c));
        planes[1].push(t);
        planes[2].push(-t);
        planes[3].push(poly_derivative(t, c));
        planes[4].push(1.0);
        planes[5].push(-1.0);
    }
    // Plain Hermite uniform (SPK type 12), flags = 0, window 4.
    let bank = tabular_bank(10, 0, 0, 0, 4, true, 0.0, 10.0, None, &planes);
    let mut sections = vec![SectionSpec::new(
        10,
        0,
        0,
        jd_from_et(0.0),
        jd_from_et(90.0),
        NumericEncoding::Tabular,
        n as u64,
        bank,
    )];
    let bytes = assemble(&mut sections);
    let ep = Ephemeris::from_bytes(&bytes).unwrap();
    for et in [0.0, 23.4, 50.0, 89.0] {
        let got = ep.state_km_et(Target(10), Center(0), et).unwrap();
        approx(got.position.x, polynomial(et, c), 1e-6);
        approx(got.position.y, et, 1e-9);
        approx(got.velocity.x, poly_derivative(et, c), 1e-6);
        approx(got.velocity.y, 1.0, 1e-9);
    }

    // Plain Hermite nonuniform (SPK type 13), flags = 0, window 4.
    let tags = [0.0, 1.0, 3.0, 7.0, 12.0, 20.0, 30.0, 45.0];
    let mut planes = vec![Vec::new(); 6];
    for &t in &tags {
        planes[0].push(polynomial(t, c));
        planes[1].push(t);
        planes[2].push(-t);
        planes[3].push(poly_derivative(t, c));
        planes[4].push(1.0);
        planes[5].push(-1.0);
    }
    let bank = tabular_bank(11, 0, 0, 0, 4, false, 0.0, 0.0, Some(&tags), &planes);
    let mut sections = vec![SectionSpec::new(
        11,
        0,
        0,
        jd_from_et(0.0),
        jd_from_et(45.0),
        NumericEncoding::Tabular,
        8,
        bank,
    )];
    let bytes = assemble(&mut sections);
    let ep = Ephemeris::from_bytes(&bytes).unwrap();
    for et in [0.0, 2.0, 15.5, 30.0, 44.0] {
        let got = ep.state_km_et(Target(11), Center(0), et).unwrap();
        approx(got.position.x, polynomial(et, c), 1e-6);
        approx(got.velocity.x, poly_derivative(et, c), 1e-6);
        approx(got.position.y, et, 1e-8);
        approx(got.velocity.y, 1.0, 1e-8);
    }

    // Split Hermite (SPK type 18 subtype 0): 12 components.
    let mut planes = vec![Vec::new(); 12];
    for &t in &tags {
        planes[0].push(polynomial(t, c));
        planes[1].push(t);
        planes[2].push(-t);
        planes[3].push(poly_derivative(t, c));
        planes[4].push(1.0);
        planes[5].push(-1.0);
        planes[6].push(polynomial(t, d));
        planes[7].push(t * t);
        planes[8].push(-t);
        planes[9].push(poly_derivative(t, d));
        planes[10].push(2.0 * t);
        planes[11].push(-1.0);
    }
    let bank = tabular_bank(
        12,
        0,
        0,
        NUMERIC_FLAG_SPLIT_HERMITE,
        4,
        false,
        0.0,
        0.0,
        Some(&tags),
        &planes,
    );
    let mut sections = vec![SectionSpec::new(
        12,
        0,
        0,
        jd_from_et(0.0),
        jd_from_et(45.0),
        NumericEncoding::Tabular,
        8,
        bank,
    )];
    let bytes = assemble(&mut sections);
    let ep = Ephemeris::from_bytes(&bytes).unwrap();
    for et in [0.5, 15.5, 40.0, 44.5] {
        let got = ep.state_km_et(Target(12), Center(0), et).unwrap();
        approx(got.position.x, polynomial(et, c), 1e-6);
        approx(got.velocity.x, polynomial(et, d), 1e-6);
        approx(got.position.y, et, 1e-8);
        approx(got.velocity.y, et * et, 1e-8);
    }
}

#[test]
fn mda_linear_motion_and_epoch_selection() {
    let record0 = (0.0, [1.0, 2.0, 3.0], [0.5, -1.0, 2.0], vec![0.0; 45]);
    let record1 = (0.0, [1.0, 2.0, 3.0], [0.5, -1.0, 2.0], vec![0.0; 45]);
    let bank = mda_bank(13, 0, 0, 15, &[record0, record1], &[100.0, 200.0]);
    let mut sections = vec![SectionSpec::new(
        13,
        0,
        0,
        jd_from_et(0.0),
        jd_from_et(200.0),
        NumericEncoding::Mda,
        2,
        bank,
    )];
    let bytes = assemble(&mut sections);
    let ep = Ephemeris::from_bytes(&bytes).unwrap();
    for (et, expected_delta) in [(0.0, 0.0), (50.0, 50.0), (150.0, 150.0), (200.0, 200.0)] {
        let got = ep.state_km_et(Target(13), Center(0), et).unwrap();
        approx(got.position.x, 1.0 + expected_delta * 0.5, 1e-12);
        approx(got.position.y, 2.0 - expected_delta, 1e-12);
        approx(got.velocity.x, 0.5, 1e-12);
        approx(got.velocity.y, -1.0, 1e-12);
    }
}

fn circular_state(radius: f64, gm: f64, t: f64) -> [f64; 6] {
    let omega = (gm / (radius * radius * radius)).sqrt();
    let angle = omega * t;
    [
        radius * angle.cos(),
        radius * angle.sin(),
        0.0,
        -radius * omega * angle.sin(),
        radius * omega * angle.cos(),
        0.0,
    ]
}

#[test]
fn kepler_circular_orbit_uniform_and_nonuniform() {
    let gm = 398_600.4418;
    let radius = 7000.0;
    let s0 = circular_state(radius, gm, 0.0);
    let s1 = circular_state(radius, gm, 1000.0);
    let bank = kepler_bank(14, 0, 0, gm, true, 0.0, 1000.0, &[s0, s1], None);
    let mut sections = vec![SectionSpec::new(
        14,
        0,
        0,
        jd_from_et(0.0),
        jd_from_et(1000.0),
        NumericEncoding::Kepler,
        2,
        bank,
    )];
    let bytes = assemble(&mut sections);
    let ep = Ephemeris::from_bytes(&bytes).unwrap();
    for et in [0.0, 250.0, 500.0, 999.0, 1000.0] {
        let got = ep.state_km_et(Target(14), Center(0), et).unwrap();
        let expected = circular_state(radius, gm, et);
        approx(got.position.x, expected[0], 1e-5);
        approx(got.position.y, expected[1], 1e-5);
        approx(got.velocity.x, expected[3], 1e-8);
        approx(got.velocity.y, expected[4], 1e-8);
    }

    let tags = [0.0, 1000.0, 2500.0];
    let states = [
        circular_state(radius, gm, 0.0),
        circular_state(radius, gm, 1000.0),
        circular_state(radius, gm, 2500.0),
    ];
    let bank = kepler_bank(15, 0, 0, gm, false, 0.0, 0.0, &states, Some(&tags));
    let mut sections = vec![SectionSpec::new(
        15,
        0,
        0,
        jd_from_et(0.0),
        jd_from_et(2500.0),
        NumericEncoding::Kepler,
        3,
        bank,
    )];
    let bytes = assemble(&mut sections);
    let ep = Ephemeris::from_bytes(&bytes).unwrap();
    for et in [0.0, 500.0, 1500.0, 2500.0] {
        let got = ep.state_km_et(Target(15), Center(0), et).unwrap();
        let expected = circular_state(radius, gm, et);
        approx(got.position.x, expected[0], 1e-4);
        approx(got.position.y, expected[1], 1e-4);
        approx(got.velocity.x, expected[3], 1e-7);
        approx(got.velocity.y, expected[4], 1e-7);
    }
}

#[test]
fn elements_type15_and_type17_circular() {
    let gm = 398_600.4418;
    let radius = 7000.0;
    // Type 15: circular, no J2, pole z, periapsis x.
    let mut params15 = vec![0.0; 17];
    params15[0] = 0.0; // epoch
    params15[1..4].copy_from_slice(&[0.0, 0.0, 1.0]);
    params15[4..7].copy_from_slice(&[1.0, 0.0, 0.0]);
    params15[7] = radius; // p
    params15[8] = 0.0; // ecc
    params15[9] = 3.0; // J2 flag off
    params15[10..13].copy_from_slice(&[0.0, 0.0, 1.0]);
    params15[13] = gm;
    params15[14] = 0.0;
    params15[15] = 6378.0;
    let bank15 = elements_bank(16, 0, 0, &params15);
    let mut sections = vec![SectionSpec::new(
        16,
        0,
        0,
        jd_from_et(0.0),
        jd_from_et(10_000.0),
        NumericEncoding::Elements,
        1,
        bank15,
    )];
    let bytes = assemble(&mut sections);
    let ep = Ephemeris::from_bytes(&bytes).unwrap();
    for t in [0.0, 1234.5, 5000.0] {
        let got = ep.state_km_et(Target(16), Center(0), t).unwrap();
        let expected = circular_state(radius, gm, t);
        approx(got.position.x, expected[0], 1e-5);
        approx(got.position.y, expected[1], 1e-5);
        approx(got.velocity.x, expected[3], 1e-8);
        approx(got.velocity.y, expected[4], 1e-8);
    }

    // Type 17: equinoctial circular orbit.
    let omega = (gm / (radius * radius * radius)).sqrt();
    let params17 = [
        0.0,                // epoch
        radius,             // a
        0.0,                // h
        0.0,                // k
        0.0,                // mean longitude at epoch
        0.0,                // p
        0.0,                // q
        0.0,                // d(argp+node)/dt
        omega,              // mean longitude rate
        0.0,                // dnode/dt
        0.0,                // RA pole
        1.5707963267948966, // Dec pole (z)
    ];
    let bank17 = elements_bank(17, 0, 0, &params17);
    let mut sections = vec![SectionSpec::new(
        17,
        0,
        0,
        jd_from_et(0.0),
        jd_from_et(10_000.0),
        NumericEncoding::Elements,
        1,
        bank17,
    )];
    let bytes = assemble(&mut sections);
    let ep = Ephemeris::from_bytes(&bytes).unwrap();
    for t in [0.0, 1234.5, 5000.0] {
        let got = ep.state_km_et(Target(17), Center(0), t).unwrap();
        let angle = omega * t;
        let expected_pos = [-radius * angle.sin(), radius * angle.cos(), 0.0];
        let expected_vel = [
            -radius * omega * angle.cos(),
            -radius * omega * angle.sin(),
            0.0,
        ];
        approx(got.position.x, expected_pos[0], 1e-5);
        approx(got.position.y, expected_pos[1], 1e-5);
        approx(got.velocity.x, expected_vel[0], 1e-8);
        approx(got.velocity.y, expected_vel[1], 1e-8);
    }

    // Invalid elements (non-positive semi-latus rectum) are rejected.
    let mut bad = params15;
    bad[7] = -1.0;
    let bank = elements_bank(18, 0, 0, &bad);
    let mut sections = vec![SectionSpec::new(
        18,
        0,
        0,
        jd_from_et(0.0),
        jd_from_et(100.0),
        NumericEncoding::Elements,
        1,
        bank,
    )];
    let bytes = assemble(&mut sections);
    let ep = Ephemeris::from_bytes(&bytes).unwrap();
    assert!(matches!(
        ep.state_km_et(Target(18), Center(0), 0.0),
        Err(EvalError::InvalidRecord)
    ));
}

#[test]
fn graph_negative_ids_reverse_priority_cycle_and_batch_atomicity() {
    let a = enc1_bank(
        -10,
        -5,
        1,
        0.0,
        1000.0,
        false,
        &[(sample_cheb_record(1, 1.0), None)],
    );
    let b = enc1_bank(
        -5,
        0,
        1,
        0.0,
        1000.0,
        false,
        &[(sample_cheb_record(1, 2.0), None)],
    );
    let low = enc1_bank(
        1,
        0,
        10,
        0.0,
        1000.0,
        false,
        &[(sample_cheb_record(1, 10.0), None)],
    );
    let high = enc1_bank(
        1,
        0,
        20,
        0.0,
        1000.0,
        false,
        &[(sample_cheb_record(1, 20.0), None)],
    );
    let cycle_a = enc1_bank(
        3,
        4,
        1,
        0.0,
        1000.0,
        false,
        &[(sample_cheb_record(1, 3.0), None)],
    );
    let cycle_b = enc1_bank(
        4,
        3,
        1,
        0.0,
        1000.0,
        false,
        &[(sample_cheb_record(1, 4.0), None)],
    );
    let mut sections = vec![
        SectionSpec::new(
            -10,
            -5,
            0,
            jd_from_et(0.0),
            jd_from_et(500.0),
            NumericEncoding::ChebUniformFixed,
            1,
            a,
        ),
        SectionSpec::new(
            -5,
            0,
            0,
            jd_from_et(0.0),
            jd_from_et(500.0),
            NumericEncoding::ChebUniformFixed,
            1,
            b,
        ),
        SectionSpec::new(
            1,
            0,
            10,
            jd_from_et(0.0),
            jd_from_et(500.0),
            NumericEncoding::ChebUniformFixed,
            1,
            low,
        ),
        SectionSpec::new(
            1,
            0,
            20,
            jd_from_et(100.0),
            jd_from_et(400.0),
            NumericEncoding::ChebUniformFixed,
            1,
            high,
        ),
        SectionSpec::new(
            3,
            4,
            0,
            jd_from_et(0.0),
            jd_from_et(500.0),
            NumericEncoding::ChebUniformFixed,
            1,
            cycle_a,
        ),
        SectionSpec::new(
            4,
            3,
            0,
            jd_from_et(0.0),
            jd_from_et(500.0),
            NumericEncoding::ChebUniformFixed,
            1,
            cycle_b,
        ),
    ];
    let bytes = assemble(&mut sections);
    let ep = Ephemeris::from_bytes(&bytes).unwrap();

    // Negative IDs and reversed chain traversal.
    let forward = ep.state_km_et(Target(-10), Center(0), 0.0).unwrap();
    approx(forward.position.x, 3.5, 1e-12);
    approx(forward.position.y, 1.5 + 2.5, 1e-12);
    let reverse = ep.state_km_et(Target(0), Center(-10), 0.0).unwrap();
    approx(reverse.position.x, -3.5, 1e-12);
    approx(reverse.velocity.x, -forward.velocity.x, 1e-12);

    // Priority picks the high bank only inside its validity window.
    // Compare against direct expected sample values at x=0 for midpoints.
    let low_val = ep
        .state_km_et(Target(1), Center(0), 50.0)
        .unwrap()
        .position
        .x;
    let high_val = ep
        .state_km_et(Target(1), Center(0), 200.0)
        .unwrap()
        .position
        .x;
    assert!(
        (high_val - low_val).abs() > 1.0,
        "high priority bank must win"
    );
    // Outside high bank window the low bank is used again.
    let late = ep
        .state_km_et(Target(1), Center(0), 450.0)
        .unwrap()
        .position
        .x;
    approx(late, low_val, 1e-12);

    // Cycle with no path to an unrelated center returns MissingSegment.
    assert!(matches!(
        ep.state_km_et(Target(3), Center(9), 0.0),
        Err(EvalError::MissingSegment { .. })
    ));
    // Direct edge and reverse still work through the cycle.
    let direct = ep.state_km_et(Target(3), Center(4), 0.0).unwrap();
    let back = ep.state_km_et(Target(4), Center(3), 0.0).unwrap();
    approx(direct.position.x, 3.25, 1e-12);
    approx(back.position.x, 4.25, 1e-12);

    // Path inspection and edge listing.
    let path = ep.path_et(Target(-10), Center(0), 0.0).unwrap();
    assert_eq!(path.len(), 2);
    assert_eq!(path[0].target, -10);
    assert_eq!(path[1].target, -5);
    let edges = ep.paths();
    assert!(
        edges
            .iter()
            .any(|edge| edge.target == -10 && edge.center == -5)
    );
    assert_eq!(
        ep.coverage(Target(-10), Center(-5)),
        Some((jd_from_et(0.0), jd_from_et(500.0)))
    );
    assert_eq!(
        ep.coverage(Target(1), Center(0)),
        Some((jd_from_et(0.0), jd_from_et(500.0)))
    );

    // Batch atomicity: non-finite date leaves output untouched.
    let sentinel = state(99.0, 99.0, 99.0, 99.0, 99.0, 99.0);
    let mut out = [sentinel; 4];
    let ets = [0.0, f64::NAN, 10.0, 20.0];
    assert!(matches!(
        ep.state_km_et_batch(Target(-10), Center(0), &ets, &mut out),
        Err(EvalError::NonFiniteTime)
    ));
    assert_eq!(out, [sentinel; 4]);

    let ets = [0.0, 600.0, 10.0, 20.0];
    assert!(matches!(
        ep.state_km_et_batch(Target(-10), Center(0), &ets, &mut out),
        Err(EvalError::OutOfRange { .. })
    ));
    assert_eq!(out, [sentinel; 4]);

    let mut short = [sentinel; 2];
    assert!(matches!(
        ep.state_km_et_batch(Target(-10), Center(0), &[0.0, 1.0, 2.0], &mut short),
        Err(EvalError::LengthMismatch {
            expected: 3,
            found: 2
        })
    ));
    assert_eq!(short, [sentinel; 2]);

    // Batch works and equals scalar.
    let ets = [0.0, 50.0, 150.0, 200.0];
    let mut out = [sentinel; 4];
    ep.state_km_et_batch(Target(-10), Center(0), &ets, &mut out)
        .unwrap();
    for (index, &et) in ets.iter().enumerate() {
        let scalar = ep.state_km_et(Target(-10), Center(0), et).unwrap();
        approx(out[index].position.x, scalar.position.x, 1e-12);
        approx(out[index].position.y, scalar.position.y, 1e-12);
    }

    // states_many with mixed queries.
    let queries = [
        QueryEt::new(Target(-10), Center(0), 0.0),
        QueryEt::new(Target(1), Center(0), 50.0),
        QueryEt::new(Target(-10), Center(0), 100.0),
        QueryEt::new(Target(1), Center(0), 200.0),
    ];
    let mut many = [sentinel; 4];
    ep.states_many_km_et(&queries, &mut many).unwrap();
    approx(many[0].position.x, 3.5, 1e-12);
    approx(many[3].position.x, high_val, 1e-12);

    // Non-finite direct epoch.
    assert!(matches!(
        ep.state_km_et(Target(1), Center(0), f64::INFINITY),
        Err(EvalError::NonFiniteTime)
    ));
}

#[test]
fn frame_mismatch_and_checksum_modes() {
    let bank = enc1_bank(
        1,
        0,
        0,
        0.0,
        100.0,
        false,
        &[(sample_cheb_record(1, 1.0), None)],
    );
    let mut sections = vec![SectionSpec::new(
        1,
        0,
        0,
        jd_from_et(0.0),
        jd_from_et(100.0),
        NumericEncoding::ChebUniformFixed,
        1,
        bank,
    )];
    let bytes = assemble(&mut sections);
    // HeaderOnly parse succeeds structurally but does not verify the digest.
    let ep = Ephemeris::from_bytes_with_verify(&bytes, Verify::HeaderOnly).unwrap();
    assert!(!ep.payload_verified());
    ep.verify_payload().unwrap();
    assert!(ep.payload_verified());

    // Corrupt a checksum byte: Payload mode rejects; HeaderOnly succeeds.
    let mut bad = bytes.clone();
    bad[56] ^= 1;
    assert!(matches!(
        Ephemeris::from_bytes(&bad),
        Err(EvalError::Container(DataError::ChecksumMismatch { .. }))
    ));
    let ep = Ephemeris::from_bytes_with_verify(&bad, Verify::HeaderOnly).unwrap();
    assert!(matches!(
        ep.verify_payload(),
        Err(DataError::ChecksumMismatch { .. })
    ));

    // Non-canonical frame (NAIF ECLIPJ2000) is rejected if the parser accepts it.
    let bank = enc1_bank(
        1,
        0,
        0,
        0.0,
        100.0,
        false,
        &[(sample_cheb_record(1, 1.0), None)],
    );
    let mut sections = vec![SectionSpec::new(
        1,
        0,
        0,
        jd_from_et(0.0),
        jd_from_et(100.0),
        NumericEncoding::ChebUniformFixed,
        1,
        bank,
    )];
    sections[0].frame_scheme = 1;
    sections[0].frame_id = 17;
    let bytes = assemble(&mut sections);
    let result = Ephemeris::from_bytes(&bytes);
    assert!(result.is_err());
    if let Err(EvalError::UnsupportedFrame { .. }) = result {
        // Expected when the generic parser accepts NAIF frame ids.
    } else if let Err(EvalError::Container(_)) = result {
        // Generic parser may reject unknown frame scheme combinations first.
    } else {
        panic!("frame mismatch must be rejected");
    }
}

#[test]
fn metadata_and_stored_velocity_flags() {
    // Touch the constant references used by the test suite.
    let _ = NUMERIC_FLAG_STORED_VELOCITY;
    assert_eq!(NumericEncoding::ChebUniformFixed.id(), 1);
    assert_eq!(et_from_jd(JD_J2000_FOR_TEST), 0.0);
}

const JD_J2000_FOR_TEST: f64 = 2_451_545.0;

#[test]
fn tabular_hermite_workspace_cache_matches_fresh_evaluation() {
    let c = [0.0, 0.0, 0.0, 1.0]; // t^3
    let tags = [0.0, 1.0, 3.0, 7.0, 12.0, 20.0, 30.0, 45.0];
    let mut planes = vec![Vec::new(); 6];
    for &t in &tags {
        planes[0].push(polynomial(t, c));
        planes[1].push(t);
        planes[2].push(-t);
        planes[3].push(poly_derivative(t, c));
        planes[4].push(1.0);
        planes[5].push(-1.0);
    }
    let bank = tabular_bank(21, 0, 0, 0, 4, false, 0.0, 0.0, Some(&tags), &planes);
    let mut sections = vec![SectionSpec::new(
        21,
        0,
        0,
        jd_from_et(0.0),
        jd_from_et(45.0),
        NumericEncoding::Tabular,
        8,
        bank,
    )];
    let bytes = assemble(&mut sections);
    let ep = Ephemeris::from_bytes(&bytes).unwrap();
    let mut workspace = Workspace::new();
    // Revisit the same window several times (plan hit then Newton cache hit)
    // and cross window boundaries to exercise invalidation.
    for et in [2.0, 2.4, 2.9, 15.5, 15.7, 30.0, 44.0, 2.1, 15.5, 2.2] {
        let cached = ep
            .state_km_et_with(Target(21), Center(0), et, &mut workspace)
            .unwrap();
        let fresh = ep.state_km_et(Target(21), Center(0), et).unwrap();
        approx(cached.position.x, fresh.position.x, 1e-9);
        approx(cached.position.y, fresh.position.y, 1e-9);
        approx(cached.position.z, fresh.position.z, 1e-9);
        approx(cached.velocity.x, fresh.velocity.x, 1e-8);
        approx(cached.velocity.y, fresh.velocity.y, 1e-9);
        approx(cached.velocity.z, fresh.velocity.z, 1e-9);
        approx(cached.position.x, polynomial(et, c), 1e-6);
    }
}

#[test]
fn cheb_velocity_batch_and_workspace_are_bit_exact() {
    let k = 6usize;
    let records: Vec<[Vec<f64>; 3]> = (0..8)
        .map(|record| {
            let mut out = [Vec::new(), Vec::new(), Vec::new()];
            for component in 0..3 {
                for slot in 0..=k {
                    let value = if slot == k {
                        10.0 * record as f64 + component as f64
                    } else {
                        ((record * 7 + component * 5 + slot) as f64).sin() * 0.05
                            / (1.0 + slot as f64)
                    };
                    out[component].push(value);
                }
            }
            out
        })
        .collect();
    let bank = enc3_bank(90, 0, 0, 0.0, 100.0, 2.0, 4.0, false, &records);
    let mut sections = vec![SectionSpec::new(
        90,
        0,
        0,
        jd_from_et(0.0),
        jd_from_et(800.0),
        NumericEncoding::ChebVelocity,
        8,
        bank,
    )];
    let bytes = assemble(&mut sections);
    let ep = Ephemeris::from_bytes(&bytes).unwrap();
    let ets: Vec<f64> = (0..64)
        .map(|index| ((index * 37) % 790) as f64 + 0.375)
        .collect();
    let mut workspace = Workspace::new();
    let mut scalar_with = Vec::new();
    let mut scalar_fresh = Vec::new();
    for &et in &ets {
        scalar_with.push(
            ep.state_km_et_with(Target(90), Center(0), et, &mut workspace)
                .unwrap(),
        );
        scalar_fresh.push(ep.state_km_et(Target(90), Center(0), et).unwrap());
    }
    let bits = |state: &State<Cartesian>| {
        [
            state.position.x.to_bits(),
            state.position.y.to_bits(),
            state.position.z.to_bits(),
            state.velocity.x.to_bits(),
            state.velocity.y.to_bits(),
            state.velocity.z.to_bits(),
        ]
    };
    for index in 0..ets.len() {
        assert_eq!(bits(&scalar_with[index]), bits(&scalar_fresh[index]));
    }
    let mut batch = vec![state(0.0, 0.0, 0.0, 0.0, 0.0, 0.0); ets.len()];
    ep.state_km_et_batch_with(Target(90), Center(0), &ets, &mut batch, &mut workspace)
        .unwrap();
    for index in 0..ets.len() {
        assert_eq!(bits(&batch[index]), bits(&scalar_with[index]));
    }
    let queries: Vec<QueryEt> = ets
        .iter()
        .map(|&et| QueryEt::new(Target(90), Center(0), et))
        .collect();
    let mut many = vec![state(0.0, 0.0, 0.0, 0.0, 0.0, 0.0); ets.len()];
    ep.states_many_km_et(&queries, &mut many).unwrap();
    for index in 0..ets.len() {
        assert_eq!(bits(&many[index]), bits(&scalar_with[index]));
    }
}
