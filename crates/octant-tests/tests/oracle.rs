//! Oracle test: every VSOP87 A–E record of the official `vsop87.chk`.
//!
//! The official file contains 500 epoch blocks: 420 for variants A–E and 80
//! version-0 blocks with elliptic elements. Version 0 is outside the v0.1
//! scope; it is counted but not evaluated.
//!
//! Tolerances (architecture, section 10.2):
//!
//! * position: `1e-8` AU (Cartesian) or rad (spherical angles);
//! * velocity: `5e-10` AU/day or rad/day.
//!
//! The observed maximum velocity error is 1.03e-10 (VSOP87B Mercury at
//! JD 2378495), caused by the converter's `sqrt(S²+K²)` amplitude convention
//! versus the printed `A` column used by `vsop87.chk`; see `oracle_raw.rs`.
//!
//! Spherical longitudes of B/D are not normalised by VSOP87 and may be far
//! outside `[0, 2π)`. Positional longitude is therefore compared modulo `2π`
//! through `atan2(sin Δ, cos Δ)`; the velocity (a derivative) is compared
//! directly.

use octant_core::JulianDate;
use octant_tests::{
    CHK_AE_BLOCK_COUNT, CHK_BLOCK_COUNT, CHK_EPOCH_COUNT, CHK_VERSION_ZERO_BLOCK_COUNT, ChkBody,
    ChkCoordinates, ChkFile, Variant, a, b, body_a, body_b, body_c, body_d, body_e, c, chk_bytes,
    d, e, load_bytes,
};

/// Maximum accepted position error, AU or rad.
const POSITION_TOLERANCE: f64 = 1e-8;
/// Maximum accepted velocity error, AU/day or rad/day.
const VELOCITY_TOLERANCE: f64 = 5e-10;

fn variant_index(variant: Variant) -> usize {
    Variant::ALL
        .iter()
        .position(|candidate| *candidate == variant)
        .expect("variant is part of ALL")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Quantity {
    Position,
    Velocity,
}

impl Quantity {
    fn label(self) -> &'static str {
        match self {
            Self::Position => "position",
            Self::Velocity => "velocity",
        }
    }
}

#[derive(Clone, Copy)]
struct Mismatch {
    variant: Variant,
    body: ChkBody,
    jd: f64,
    component: usize,
    expected: f64,
    actual: f64,
    diff: f64,
    quantity: Quantity,
    line: usize,
}

impl Mismatch {
    fn format(self, tolerance: f64) -> String {
        let component = match (self.quantity, self.component) {
            (Quantity::Position, 0) => "x/l",
            (Quantity::Position, 1) => "y/b",
            (Quantity::Position, 2) => "z/r",
            (Quantity::Velocity, 0) => "x'/l'",
            (Quantity::Velocity, 1) => "y'/b'",
            (Quantity::Velocity, 2) => "z'/r'",
            _ => unreachable!("three components"),
        };
        format!(
            "{} mismatch: variant={} body={} JD={} component={} \
             expected={:.17e} actual={:.17e} diff={:.3e} (tol={tolerance:.0e}) \
             (chk line {})",
            self.quantity.label(),
            self.variant.letter(),
            self.body.chk_name(),
            self.jd,
            component,
            self.expected,
            self.actual,
            self.diff,
            self.line,
        )
    }
}

#[derive(Default)]
struct MaxErrors {
    position: [f64; 5],
    velocity: [f64; 5],
    worst_position: [Option<Mismatch>; 5],
    worst_velocity: [Option<Mismatch>; 5],
    violations: Vec<Mismatch>,
}

impl MaxErrors {
    fn observe(&mut self, mismatch: Mismatch) {
        let index = variant_index(mismatch.variant);
        match mismatch.quantity {
            Quantity::Position => {
                if mismatch.diff > self.position[index] {
                    self.position[index] = mismatch.diff;
                    self.worst_position[index] = Some(mismatch);
                }
            }
            Quantity::Velocity => {
                if mismatch.diff > self.velocity[index] {
                    self.velocity[index] = mismatch.diff;
                    self.worst_velocity[index] = Some(mismatch);
                }
            }
        }
        let tolerance = match mismatch.quantity {
            Quantity::Position => POSITION_TOLERANCE,
            Quantity::Velocity => VELOCITY_TOLERANCE,
        };
        if mismatch.diff > tolerance {
            self.violations.push(mismatch);
        }
    }

    fn report(&self) {
        for variant in Variant::ALL {
            let index = variant_index(variant);
            eprintln!(
                "VSOP87{} max |dpos| = {:.6e}, max |dvel| = {:.6e} \
                 (tol {POSITION_TOLERANCE:.0e}/{VELOCITY_TOLERANCE:.0e})",
                variant.letter(),
                self.position[index],
                self.velocity[index],
            );
            if let Some(worst) = self.worst_position[index] {
                eprintln!("  worst position: {}", worst.format(POSITION_TOLERANCE));
            }
            if let Some(worst) = self.worst_velocity[index] {
                eprintln!("  worst velocity: {}", worst.format(VELOCITY_TOLERANCE));
            }
        }
        if !self.violations.is_empty() {
            eprintln!("{} tolerance violations:", self.violations.len());
            for mismatch in self.violations.iter().take(20) {
                let tolerance = match mismatch.quantity {
                    Quantity::Position => POSITION_TOLERANCE,
                    Quantity::Velocity => VELOCITY_TOLERANCE,
                };
                eprintln!("  VIOLATION: {}", mismatch.format(tolerance));
            }
            if self.violations.len() > 20 {
                eprintln!("  ... {} more", self.violations.len() - 20);
            }
        }
    }
}

/// Positional component error, wrapping the longitude of spherical records.
fn position_error(
    coordinates: ChkCoordinates,
    component: usize,
    expected: f64,
    actual: f64,
) -> f64 {
    let delta = actual - expected;
    if coordinates == ChkCoordinates::Spherical && component == 0 {
        delta.sin().atan2(delta.cos()).abs()
    } else {
        delta.abs()
    }
}

macro_rules! check_variant {
    ($chk:expr, $variant:expr, $module:ident, $map:path, $errors:expr $(, $prepared:ident)?) => {{
        let variant = $variant;
        let bytes = load_bytes(variant);
        let dataset = $module::Dataset::from_bytes(&bytes)
            .unwrap_or_else(|error| panic!("cannot parse {}: {error}", variant.file_name()));
        $(
            let $prepared = dataset.prepare();
            let dataset = &$prepared;
        )?

        for record in $chk.records_for(variant) {
            assert!(
                record.body.belongs_to(variant),
                "VSOP87{} contains body {:?} at line {}",
                variant.letter(),
                record.body,
                record.line
            );
            assert_eq!(
                record.coordinates,
                variant.coordinates(),
                "VSOP87{} line {} has the wrong coordinate kind",
                variant.letter(),
                record.line
            );

            let body = $map(record.body);
            let time = JulianDate::from_jd(record.jd).expect("oracle epoch is finite");
            let state = dataset.state(body, time).unwrap_or_else(|error| {
                panic!(
                    "VSOP87{} {:?} JD {} failed: {error}",
                    variant.letter(),
                    record.body,
                    record.jd
                )
            });
            let position = state.position.to_array();
            let velocity = state.velocity.to_array();

            for component in 0..3 {
                let diff = position_error(
                    record.coordinates,
                    component,
                    record.position[component],
                    position[component],
                );
                $errors.observe(Mismatch {
                    variant,
                    body: record.body,
                    jd: record.jd,
                    component,
                    expected: record.position[component],
                    actual: position[component],
                    diff,
                    quantity: Quantity::Position,
                    line: record.line,
                });
                let velocity_diff = (velocity[component] - record.velocity[component]).abs();
                $errors.observe(Mismatch {
                    variant,
                    body: record.body,
                    jd: record.jd,
                    component,
                    expected: record.velocity[component],
                    actual: velocity[component],
                    diff: velocity_diff,
                    quantity: Quantity::Velocity,
                    line: record.line,
                });
            }
        }
    }};
}

#[test]
fn check_file_covers_420_a_to_e_records_and_10_epochs() {
    let bytes = chk_bytes();

    // The official file has no final newline: it ends with the CP/M `0x1A`
    // marker. Make the parser contract explicit.
    assert_eq!(bytes.last().copied(), Some(octant_tests::SUB));

    let parsed = ChkFile::parse(&bytes).expect("vsop87.chk parses");
    assert_eq!(
        parsed.records().len(),
        CHK_AE_BLOCK_COUNT,
        "expected 420 VSOP87 A-E records"
    );
    assert_eq!(
        parsed.version_zero(),
        CHK_VERSION_ZERO_BLOCK_COUNT,
        "expected 80 version-0 records"
    );
    assert_eq!(
        parsed.records().len() + parsed.version_zero(),
        CHK_BLOCK_COUNT,
        "expected 500 epoch blocks in total"
    );

    let expected = [
        (Variant::A, 90),
        (Variant::B, 80),
        (Variant::C, 80),
        (Variant::D, 80),
        (Variant::E, 90),
    ];
    for (variant, count) in expected {
        assert_eq!(
            parsed.records_for(variant).count(),
            count,
            "record count for VSOP87{}",
            variant.letter()
        );
    }

    // Every body of every variant has exactly ten epochs.
    for variant in Variant::ALL {
        let mut epochs = Vec::new();
        for body in ChkBody::ALL {
            let selected: Vec<_> = parsed
                .records_for(variant)
                .filter(|record| record.body == body)
                .collect();
            if body.belongs_to(variant) {
                assert_eq!(
                    selected.len(),
                    CHK_EPOCH_COUNT,
                    "VSOP87{} {:?} epoch count",
                    variant.letter(),
                    body
                );
                epochs.extend(selected.iter().map(|record| record.jd));
            } else {
                assert!(
                    selected.is_empty(),
                    "VSOP87{} unexpectedly contains {:?}",
                    variant.letter(),
                    body
                );
            }
        }
        epochs.sort_by(f64::total_cmp);
        epochs.dedup();
        assert_eq!(
            epochs.len(),
            CHK_EPOCH_COUNT,
            "VSOP87{} uses {} distinct epochs instead of 10",
            variant.letter(),
            epochs.len()
        );
        assert_eq!(epochs.first().copied(), Some(2_122_820.0));
        assert_eq!(epochs.last().copied(), Some(2_451_545.0));
    }
}

#[test]
fn oracle_positions_and_velocities_match_all_420_records() {
    let parsed = ChkFile::parse(&chk_bytes()).expect("vsop87.chk parses");
    let mut errors = MaxErrors::default();

    check_variant!(parsed, Variant::A, a, body_a, errors);
    check_variant!(parsed, Variant::B, b, body_b, errors);
    check_variant!(parsed, Variant::C, c, body_c, errors);
    check_variant!(parsed, Variant::D, d, body_d, errors);
    check_variant!(parsed, Variant::E, e, body_e, errors);

    errors.report();
    assert_within_tolerances(&parsed, &errors);
}

/// The same 420 records through the opt-in SoA prepared dataset.
///
/// `Dataset::prepare` copies the terms once and then evaluates the columns in
/// place; the oracle must not notice the difference.
#[test]
#[cfg(feature = "prepared")]
fn prepared_oracle_positions_and_velocities_match_all_420_records() {
    let parsed = ChkFile::parse(&chk_bytes()).expect("vsop87.chk parses");
    let mut errors = MaxErrors::default();

    check_variant!(parsed, Variant::A, a, body_a, errors, prepared);
    check_variant!(parsed, Variant::B, b, body_b, errors, prepared);
    check_variant!(parsed, Variant::C, c, body_c, errors, prepared);
    check_variant!(parsed, Variant::D, d, body_d, errors, prepared);
    check_variant!(parsed, Variant::E, e, body_e, errors, prepared);

    errors.report();
    assert_within_tolerances(&parsed, &errors);
}

/// Checks the per-variant maxima against the oracle tolerances.
fn assert_within_tolerances(parsed: &ChkFile, errors: &MaxErrors) {
    for variant in Variant::ALL {
        let index = variant_index(variant);
        assert!(
            errors.position[index] <= POSITION_TOLERANCE,
            "VSOP87{} max position error {:.3e} exceeds {POSITION_TOLERANCE:.0e}",
            variant.letter(),
            errors.position[index]
        );
        assert!(
            errors.velocity[index] <= VELOCITY_TOLERANCE,
            "VSOP87{} max velocity error {:.3e} exceeds {VELOCITY_TOLERANCE:.0e}",
            variant.letter(),
            errors.velocity[index]
        );
    }
    assert!(
        errors.violations.is_empty(),
        "{} oracle component(s) exceed the configured tolerances",
        errors.violations.len()
    );

    // Guard against a silently trivial comparison (for example all-zero
    // expected values): every variant must have moved at least one component.
    let moving = parsed.records().iter().any(|record| {
        record.position.iter().any(|value| value.abs() > 1e-6)
            && record.velocity.iter().any(|value| value.abs() > 1e-9)
    });
    assert!(moving, "oracle records look empty");
}
