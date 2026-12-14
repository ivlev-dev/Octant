//! Official notice check values (Table H) and the calibration golden set.
//!
//! Table H lists rectangular J2000 coordinates of the full series at five
//! epochs. It is the only printed end-to-end oracle of the theory and can only
//! be reproduced when the data are read in the documented argument order, the
//! calibration partials carry the notice's semantics, and the frame rotation is
//! right. The reference Fortran reproduces it to `4.899e-6` km (the notice
//! prints five decimals), so `1e-5` km is the tightest meaningful bound.

use octant_core::{JulianDate, Tdb};
use octant_elp2000::Elp82b;

const DATA: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../data/elp82b/octant/elp82b.octant"
);

/// Official Table H (km, J2000 mean ecliptic/equinox).
const TABLE_H: [(f64, [f64; 3]); 5] = [
    (
        2_469_000.5,
        [-361_602.985_36, 44_996.995_10, -30_696.653_16],
    ),
    (
        2_449_000.5,
        [-363_132.342_48, 35_863.653_78, -33_196.004_09],
    ),
    (
        2_429_000.5,
        [-371_577.581_61, 75_271.143_15, -32_227.946_18],
    ),
    (
        2_409_000.5,
        [-373_896.158_93, 127_406.791_29, -30_037.792_25],
    ),
    (
        2_389_000.5,
        [-346_331.773_61, 206_365.403_64, -28_502.117_32],
    ),
];

fn require_data() -> bool {
    std::env::var("OCTANT_REQUIRE_DATA").is_ok_and(|value| !value.is_empty() && value != "0")
}

fn skip_or_fail(message: impl AsRef<str>) {
    let message = message.as_ref();
    assert!(
        !require_data(),
        "required test data is missing: {message} (OCTANT_REQUIRE_DATA=1)"
    );
    eprintln!("skipping: {message}");
}

fn dataset() -> Option<Elp82b<'static>> {
    let bytes = match std::fs::read(DATA) {
        Ok(bytes) => bytes,
        Err(_) => {
            skip_or_fail(format!("{DATA} is not present"));
            return None;
        }
    };
    let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
    Some(Elp82b::from_bytes(bytes).expect("valid container"))
}

#[test]
fn matches_table_h_within_ten_metres() {
    let Some(dataset) = dataset() else {
        return;
    };
    assert_eq!(dataset.term_count(), 37_872);

    let mut worst = 0.0_f64;
    for (jd, expected) in TABLE_H {
        let date = JulianDate::<Tdb>::from_jd(jd).expect("finite date");
        let position = dataset.state_cartesian(date).expect("in range").position();
        for component in 0..3 {
            worst = worst.max((position[component] - expected[component]).abs());
        }
    }
    println!("Table H max |delta| = {worst:.3e} km");
    assert!(worst < 1.0e-5, "Table H mismatch: {worst:e} km");
}

#[test]
fn calibration_golden_values() {
    let Some(dataset) = dataset() else {
        return;
    };
    // `A_eff` printed by the instrumented official Fortran (ELP82B_1): the
    // ELP3 distance scale `-2A*delnu/3` applies to every distance term.
    let cases = [
        (1_u16, [0_i16, 0, 1, 0], 22_639.585_779_999_783),
        (3, [0, 0, 0, 0], 385_000.528_986_803_3),
        (3, [0, 0, 1, 0], -20_905.355_043_243_28),
    ];
    for (series_id, multipliers, expected) in cases {
        let series = dataset.series(series_id).expect("series");
        let index = series
            .find_term(&multipliers)
            .unwrap_or_else(|| panic!("ELP{series_id} {multipliers:?}"));
        let effective = series.effective_amplitude(index);
        assert!(
            (effective - expected).abs() < 1e-9,
            "ELP{series_id} {multipliers:?}: {effective} vs {expected}"
        );
    }
}

#[test]
fn calibration_changes_the_moon_by_arcseconds() {
    // The equation-of-centre amplitude is 22 639.55" raw and 22 639.58578"
    // calibrated; using `A` instead of `A_eff` moves the position by hundreds
    // of kilometres. This guards against dropping the calibration entirely.
    let Some(dataset) = dataset() else {
        return;
    };
    let series = dataset.series(1).expect("ELP1");
    let index = series.find_term(&[0, 0, 1, 0]).expect("equation of centre");
    let delta = series.effective_amplitude(index) - series.amplitude(index);
    assert!(
        (delta - 0.035_779_999_783).abs() < 1e-6,
        "unexpected calibration delta {delta}"
    );
}
