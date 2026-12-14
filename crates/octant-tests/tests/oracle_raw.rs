//! Why one oracle velocity has an error of 1.03e-10 instead of < 1e-10.
//!
//! The container converter stores `A = sqrt(S² + K²)` (bit-for-bit
//! deterministic, see `docs/container.md`), while the official `vsop87.chk`
//! was produced from the printed `A` column, which has only 11 decimals. For
//! VSOP87B Mercury at JD 2378495 (T = −0.2) the two amplitudes give velocities
//! that differ by about 6e-11 rad/day; the check file's 10-decimal print adds
//! its own rounding.
//!
//! This test recomputes the series directly from `data/vsop87/VSOP87B.mer`:
//!
//! * using `sqrt(S² + K²)`, it must match the container to < 1e-12 AU/day;
//! * using the printed `A`, it must match `vsop87.chk` to < 5e-11 rad/day;
//! * the difference between the two raw variants must be ≈ 6.4e-11.
//!
//! It is an independent, from-source confirmation that the evaluator and the
//! container are correct and that the single nominal-tolerance exceedance is
//! an oracle/converter rounding artifact, not a computation bug.

use octant_core::{DAYS_PER_JULIAN_MILLENNIUM, JD_J2000, JulianDate};
use octant_tests::{ChkBody, ChkFile, Variant, b, chk_bytes, raw_dir};

const FILE_NAME: &str = "VSOP87B.mer";
const VARIABLE: usize = 1; // L, the longitude component
const EPOCH_JD: f64 = 2_378_495.0;

fn field(line: &str, start: usize, end: usize) -> f64 {
    line[start..end].trim().parse().expect("raw numeric field")
}

fn read_header(line: &str) -> (usize, u32) {
    let variable_marker = line.find("VARIABLE").expect("VARIABLE header");
    let coordinate = line[variable_marker + "VARIABLE".len()..]
        .trim_start()
        .chars()
        .next()
        .expect("coordinate digit")
        .to_digit(10)
        .expect("coordinate digit") as usize;
    let alpha_marker = line.find("*T**").expect("T power header");
    let alpha = line[alpha_marker + "*T**".len()..]
        .trim_start()
        .chars()
        .next()
        .expect("alpha digit")
        .to_digit(10)
        .expect("alpha digit");
    (coordinate, alpha)
}

/// Recomputes the three position and velocity components of one raw file at
/// `t` Julian millennia.
fn raw_state(file_name: &str, t: f64, printed_amplitude: bool) -> ([f64; 3], [f64; 3]) {
    let path = raw_dir().join(file_name);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    let mut position = [0.0_f64; 3];
    let mut velocity = [0.0_f64; 3];
    let mut coordinate = 0_usize;
    let mut alpha = 0_u32;

    for line in text.lines() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.starts_with(" VSOP87") {
            (coordinate, alpha) = read_header(line);
            continue;
        }
        if line.trim().is_empty() {
            continue;
        }
        assert_eq!(line.len(), 132, "unexpected raw line length");
        let s = field(line, 46, 61);
        let k = field(line, 61, 79);
        let b = field(line, 97, 111);
        let c = field(line, 111, 131);
        let a = if printed_amplitude {
            field(line, 79, 97)
        } else {
            (s * s + k * k).sqrt()
        };
        let index = coordinate - 1;
        let argument = b + c * t;
        let sine = argument.sin();
        let cosine = argument.cos();
        let power = t.powi(alpha as i32);
        position[index] += a * cosine * power;
        let derivative = if alpha == 0 {
            -a * c * sine
        } else {
            f64::from(alpha) * t.powi(alpha as i32 - 1) * a * cosine - power * a * c * sine
        };
        velocity[index] += derivative / DAYS_PER_JULIAN_MILLENNIUM;
    }

    (position, velocity)
}

#[test]
fn raw_mercury_velocity_explains_the_single_tolerance_exceedance() {
    let t = (EPOCH_JD - JD_J2000) / DAYS_PER_JULIAN_MILLENNIUM;
    assert!((t + 0.2).abs() < 1e-15, "expected T = -0.2, got {t}");

    let (position_sqrt, velocity_sqrt) = raw_state(FILE_NAME, t, false);
    let (position_printed, velocity_printed) = raw_state(FILE_NAME, t, true);

    let bytes = octant_tests::load_bytes(Variant::B);
    let dataset = b::Dataset::from_bytes(&bytes).expect("VSOP87B container");
    let time = JulianDate::from_jd(EPOCH_JD).expect("finite epoch");
    let crate_state = dataset
        .state(b::Body::Mercury, time)
        .expect("in-range Mercury");
    let crate_velocity = crate_state.velocity.to_array();
    let crate_position = crate_state.position.to_array();

    let component = VARIABLE - 1;
    eprintln!(
        "raw sqrt A    : pos={:.17e} vel={:.17e}",
        position_sqrt[component], velocity_sqrt[component]
    );
    eprintln!(
        "raw printed A : pos={:.17e} vel={:.17e}",
        position_printed[component], velocity_printed[component]
    );
    eprintln!(
        "container     : pos={:.17e} vel={:.17e}",
        crate_position[component], crate_velocity[component]
    );

    // The converter uses sqrt(S² + K²): the container and the raw recomputation
    // agree far below the oracle tolerance.
    assert!(
        (crate_velocity[component] - velocity_sqrt[component]).abs() < 1e-12,
        "container velocity differs from the raw sqrt(S²+K²) series"
    );
    assert!(
        (crate_position[component] - position_sqrt[component]).abs() < 1e-9,
        "container position differs from the raw sqrt(S²+K²) series"
    );

    // The official check file used the printed A column; its 10-decimal print
    // explains the remaining sub-1e-10 difference.
    let chk = ChkFile::parse(&chk_bytes()).expect("vsop87.chk");
    let record = chk
        .records_for(Variant::B)
        .find(|record| record.body == ChkBody::Mercury && record.jd == EPOCH_JD)
        .expect("VSOP87B Mercury at JD 2378495");
    eprintln!(
        "vsop87.chk    : pos(l normalized)={:.17e} vel={:.17e}",
        record.position[0], record.velocity[0]
    );

    let printed_vs_chk = (velocity_printed[component] - record.velocity[0]).abs();
    assert!(
        printed_vs_chk < 5e-11,
        "printed-A velocity {:.17e} vs chk {:.17e}: diff {printed_vs_chk:.3e}",
        velocity_printed[component],
        record.velocity[0]
    );

    // The check file normalises the spherical longitude; the raw series does
    // not. Compare through wrap-around.
    let delta = position_sqrt[component] - record.position[0];
    let wrapped = delta.sin().atan2(delta.cos()).abs();
    assert!(
        wrapped < 5e-11,
        "normalised longitude mismatch {wrapped:.3e}"
    );

    let sqrt_vs_printed = (velocity_sqrt[component] - velocity_printed[component]).abs();
    eprintln!(
        "sqrt-vs-printed amplitude difference: {sqrt_vs_printed:.3e}; \
         sqrt-vs-chk: {:.3e}; printed-vs-chk: {printed_vs_chk:.3e}",
        (velocity_sqrt[component] - record.velocity[0]).abs()
    );
    assert!(
        sqrt_vs_printed > 5e-11,
        "the amplitude convention should explain a difference above print rounding"
    );

    // The container stores the raw terms as a schema-6 per-term linear bank.
    let container = dataset.container();
    let section = container
        .find(b::Body::Mercury.body_id(), 1, 0)
        .expect("Mercury L alpha=0");
    let bank = section.schema6_bank().expect("schema-6 bank");
    let octant_data::Schema6View::Linear(view) = bank.view() else {
        panic!("expected a linear bank");
    };
    assert!(view.has_per_term_phases());
    assert_eq!(view.len() as u64, section.term_count);
}
