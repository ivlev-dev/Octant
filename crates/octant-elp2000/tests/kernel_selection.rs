//! Kernel selection from the stored argument bound.
//!
//! The shipped container keeps every phase far below `octant_series::LIMIT`,
//! so it must keep the polynomial/SIMD kernel. A synthetic container with a
//! large stored `phi0` or a large validity window must select the platform
//! reference kernel instead of the range-limited reduction. The expected value
//! is checked against the platform `sin`, and extrapolation beyond a small
//! validity window must switch to the same kernel at run time.

use octant_core::{JD_J2000, JulianDate, Tdb};
use octant_data::ids::{
    BankMode, SeriesKind, TermSchema, TimeUnit, arg_set, argument_id, body_id, calibration_kind,
    calibration_param_id, param_set, theory_id,
};
use octant_data::{
    BANK_FLAG_HAS_CAL, BANK_FLAG_HAS_COEFS, BANK_FLAG_LINEAR, BANK_FLAG_MULTI_ARG,
    BANK_FLAG_PER_TERM_PHI, ENDIANNESS_MARKER, FORMAT_VERSION_V2, HEADER_LEN, MAGIC,
    SCHEMA6_BANK_HEADER_LEN, SCHEMA6_BANK_VERSION, SECTION_LEN_V2, SHARED_BANK_MAGIC, sha256,
};
use octant_elp2000::{Elp82b, FRAME};

const ARG_COUNT: usize = 17;
const TAU_ARCSEC: f64 = 1_296_000.0;
const HALF_TAU_ARCSEC: f64 = TAU_ARCSEC / 2.0;

fn write_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn write_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn write_f64(bytes: &mut [u8], offset: usize, value: f64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn align64(value: usize) -> usize {
    value.div_ceil(64) * 64
}

fn push_f64(out: &mut Vec<u8>, values: &[f64]) -> u64 {
    let start = align64(out.len());
    out.resize(start, 0);
    for value in values {
        out.extend_from_slice(&value.to_le_bytes());
    }
    start as u64
}

fn push_i16(out: &mut Vec<u8>, values: &[i16]) -> u64 {
    let start = align64(out.len());
    out.resize(start, 0);
    for value in values {
        out.extend_from_slice(&value.to_le_bytes());
    }
    start as u64
}

fn finish_bank(mut out: Vec<u8>, count: u64, flags: u64) -> Vec<u8> {
    let bank_len = align64(out.len());
    out.resize(bank_len, 0);
    out[..8].copy_from_slice(&SHARED_BANK_MAGIC);
    write_u64(&mut out, 8, flags);
    write_u64(&mut out, 16, count);
    write_u64(&mut out, 136, bank_len as u64);
    write_u16(&mut out, 144, SCHEMA6_BANK_VERSION);
    out
}

/// One-term linear per-term bank: `S*sin(phi0 + phi1*t) + C*cos(...)`.
fn linear_bank(phi0: f64, phi1: f64, s: f64, c: f64) -> Vec<u8> {
    let mut out = vec![0_u8; SCHEMA6_BANK_HEADER_LEN];
    let s_offset = push_f64(&mut out, &[s]);
    let c_offset = push_f64(&mut out, &[c]);
    let phi0_offset = push_f64(&mut out, &[phi0]);
    let phi1_offset = push_f64(&mut out, &[phi1]);
    write_u64(&mut out, 40, s_offset);
    write_u64(&mut out, 48, c_offset);
    write_u64(&mut out, 64, phi0_offset);
    write_u64(&mut out, 72, phi1_offset);
    finish_bank(out, 1, BANK_FLAG_LINEAR | BANK_FLAG_PER_TERM_PHI)
}

/// One-term multi-argument bank with the ELP82B coefficient/calibration planes.
fn multi_arg_bank() -> Vec<u8> {
    let mut out = vec![0_u8; SCHEMA6_BANK_HEADER_LEN];
    let a_offset = push_f64(&mut out, &[0.0]);
    let b_offset = push_f64(&mut out, &[0.0]);
    let m_offset = push_i16(&mut out, &[0; 4]);
    let coef_offset = push_f64(&mut out, &[0.0; 6]);
    let cal_b_offset = push_f64(&mut out, &[0.0]);
    let partials_offset = push_f64(&mut out, &[0.0; 5]);
    write_u64(&mut out, 80, a_offset);
    write_u64(&mut out, 88, b_offset);
    write_u64(&mut out, 96, m_offset);
    write_u64(&mut out, 104, coef_offset);
    write_u64(&mut out, 112, cal_b_offset);
    write_u64(&mut out, 120, partials_offset);
    finish_bank(
        out,
        1,
        BANK_FLAG_MULTI_ARG | BANK_FLAG_HAS_COEFS | BANK_FLAG_HAS_CAL,
    )
}

#[derive(Clone)]
struct SectionSpec {
    series_id: u16,
    coordinate: u8,
    kind: u8,
    arg_count: u8,
    arg_max_power: u8,
    arg_ids: [u8; ARG_COUNT],
    coef_count: u8,
    cal_kind: u8,
    cal_count: u8,
    cal_param_ids: [u8; 8],
    has_period: bool,
    bank_mode: u8,
    payload: Vec<u8>,
}

fn arg_ids(ids: &[u8]) -> [u8; ARG_COUNT] {
    let mut out = [0_u8; ARG_COUNT];
    out[..ids.len()].copy_from_slice(ids);
    out
}

fn main_section(series_id: u16, coordinate: u8, kind: u8) -> SectionSpec {
    SectionSpec {
        series_id,
        coordinate,
        kind,
        arg_count: 4,
        arg_max_power: 4,
        arg_ids: arg_ids(&[
            argument_id::D,
            argument_id::LP,
            argument_id::L,
            argument_id::F,
        ]),
        coef_count: 6,
        cal_kind: calibration_kind::ELP82B_MAIN,
        cal_count: 5,
        cal_param_ids: [
            calibration_param_id::DELNU,
            calibration_param_id::DELNP,
            calibration_param_id::DELG,
            calibration_param_id::DELE,
            calibration_param_id::DELEP,
            0,
            0,
            0,
        ],
        has_period: false,
        bank_mode: BankMode::MultiArg.id(),
        payload: multi_arg_bank(),
    }
}

fn linear_section(
    series_id: u16,
    coordinate: u8,
    phi0: f64,
    phi1: f64,
    amplitude: f64,
) -> SectionSpec {
    SectionSpec {
        series_id,
        coordinate,
        kind: SeriesKind::Sine.id(),
        arg_count: 1,
        arg_max_power: 1,
        arg_ids: arg_ids(&[argument_id::D]),
        coef_count: 0,
        cal_kind: calibration_kind::NONE,
        cal_count: 0,
        cal_param_ids: [0; 8],
        has_period: false,
        bank_mode: BankMode::LinearPerTerm.id(),
        payload: linear_bank(phi0, phi1, amplitude, 0.0),
    }
}

#[derive(Clone, Copy)]
struct DatasetSpec {
    validity: (f64, f64),
    target_phi0: f64,
    target_phi1: f64,
    target_amplitude: f64,
}

fn build(spec: DatasetSpec) -> Vec<u8> {
    let mut sections = vec![
        main_section(1, 1, SeriesKind::Sine.id()),
        main_section(2, 2, SeriesKind::Sine.id()),
        main_section(3, 3, SeriesKind::MultiArgCosine.id()),
        linear_section(
            4,
            1,
            spec.target_phi0,
            spec.target_phi1,
            spec.target_amplitude,
        ),
        // A nonzero distance term keeps the spherical conversion well-defined.
        linear_section(5, 3, core::f64::consts::FRAC_PI_2, 0.0, 100_000.0),
    ];
    for series_id in 6..=36 {
        sections.push(linear_section(series_id, 2, 0.0, 0.0, 0.0));
    }
    sections.sort_by_key(|section| (body_id::MOON, section.coordinate, section.series_id, 0_u8));

    let table_len = SECTION_LEN_V2 * sections.len();
    let mut cursor = HEADER_LEN + table_len;
    let mut offsets = Vec::with_capacity(sections.len());
    for section in &sections {
        cursor = align64(cursor);
        offsets.push(cursor);
        cursor += section.payload.len();
    }
    let total_len = align64(cursor);
    let mut bytes = vec![0_u8; total_len];

    bytes[..8].copy_from_slice(&MAGIC);
    write_u16(&mut bytes, 8, FORMAT_VERSION_V2);
    write_u16(&mut bytes, 10, HEADER_LEN as u16);
    bytes[12..16].copy_from_slice(&ENDIANNESS_MARKER.to_le_bytes());
    write_u16(&mut bytes, 20, theory_id::ELP2000_82B);
    write_u64(&mut bytes, 24, total_len as u64);
    write_u64(&mut bytes, 32, HEADER_LEN as u64);
    write_u64(&mut bytes, 40, table_len as u64);
    bytes[48..52].copy_from_slice(&(sections.len() as u32).to_le_bytes());

    for (index, section) in sections.iter().enumerate() {
        let base = HEADER_LEN + index * SECTION_LEN_V2;
        write_u16(&mut bytes, base, body_id::MOON);
        bytes[base + 2] = FRAME.id();
        bytes[base + 3] = 2; // LBR
        write_u16(&mut bytes, base + 4, 4); // arcsec + km
        bytes[base + 6] = 1; // TDB
        bytes[base + 7] = section.kind;
        write_u16(&mut bytes, base + 8, TermSchema::Schema6.id());
        bytes[base + 10] = 0;
        bytes[base + 11] = section.coordinate;
        write_u16(&mut bytes, base + 12, 0);
        write_f64(&mut bytes, base + 16, spec.validity.0);
        write_f64(&mut bytes, base + 24, spec.validity.1);
        write_u64(&mut bytes, base + 32, offsets[index] as u64);
        write_u64(&mut bytes, base + 40, section.payload.len() as u64);
        write_u64(&mut bytes, base + 48, 1);

        bytes[base + 64] = section.arg_count;
        bytes[base + 65] = section.coef_count;
        bytes[base + 66] = arg_set::ELP2000_82B;
        bytes[base + 67] = param_set::ELP82B_DE200;
        bytes[base + 68..base + 85].copy_from_slice(&section.arg_ids);
        bytes[base + 85] = section.arg_max_power;
        bytes[base + 86] = section.cal_kind;
        bytes[base + 87] = section.cal_count;
        bytes[base + 88] = u8::from(section.has_period);
        bytes[base + 89..base + 97].copy_from_slice(&section.cal_param_ids);
        write_u16(&mut bytes, base + 97, section.series_id);
        bytes[base + 99] = TimeUnit::Century.id();
        bytes[base + 100] = section.bank_mode;

        bytes[offsets[index]..offsets[index] + section.payload.len()]
            .copy_from_slice(&section.payload);
    }

    let digest = sha256(&bytes[HEADER_LEN..]);
    bytes[56..88].copy_from_slice(&digest);
    bytes
}

fn parse(spec: DatasetSpec) -> Elp82b<'static> {
    let bytes: &'static [u8] = Box::leak(build(spec).into_boxed_slice());
    Elp82b::from_bytes(bytes).expect("synthetic ELP container")
}

fn wrap_arcsec(delta: f64) -> f64 {
    (delta + HALF_TAU_ARCSEC).rem_euclid(TAU_ARCSEC) - HALF_TAU_ARCSEC
}

fn assert_target_matches(spec: DatasetSpec, expected_phase: f64) {
    let target = parse(spec);
    let baseline = parse(DatasetSpec {
        target_amplitude: 0.0,
        ..spec
    });
    assert_eq!(target.kernel_name(), "reference");
    assert_eq!(target.kernel_width(), 1);

    let time = JulianDate::<Tdb>::J2000;
    let target_state = target.state(time).expect("in range");
    let baseline_state = baseline.state(time).expect("in range");
    let delta = wrap_arcsec(target_state.longitude_arcsec - baseline_state.longitude_arcsec);
    let expected = spec.target_amplitude * expected_phase.sin();
    assert!(
        (delta - expected).abs() < 1e-8,
        "target contribution {delta} arcsec, expected {expected} for phase {expected_phase}"
    );
    assert!(target_state.distance_km.is_finite());
}

#[test]
fn a_large_stored_phase_selects_the_reference_kernel() {
    let phi0 = 3.0e8 + 0.25;
    assert!(phi0 > octant_series::LIMIT);
    assert_target_matches(
        DatasetSpec {
            validity: (JD_J2000 - 36_525.0, JD_J2000 + 36_525.0),
            target_phi0: phi0,
            target_phi1: 0.0,
            target_amplitude: 1.0,
        },
        phi0,
    );
}

#[test]
fn a_large_validity_window_selects_the_reference_kernel() {
    let phi0 = 0.3;
    let validity = (
        JD_J2000 - 36_525.0 * 100_000.0,
        JD_J2000 + 36_525.0 * 100_000.0,
    );
    let spec = DatasetSpec {
        validity,
        target_phi0: phi0,
        // The stored rate makes the validity window alone exceed the limit.
        target_phi1: 1.0e6,
        target_amplitude: 1.0,
    };
    let dataset = parse(spec);
    assert_eq!(dataset.kernel_name(), "reference");
    assert_target_matches(spec, phi0);
}

#[test]
fn extrapolation_switches_to_the_reference_kernel_at_run_time() {
    let small = DatasetSpec {
        validity: (JD_J2000 - 36_525.0, JD_J2000 + 36_525.0),
        target_phi0: 0.3,
        target_phi1: 2.0e6,
        target_amplitude: 1.0,
    };
    let large = DatasetSpec {
        validity: (
            JD_J2000 - 36_525.0 * 100_000.0,
            JD_J2000 + 36_525.0 * 100_000.0,
        ),
        ..small
    };

    let small_dataset = parse(small);
    let large_dataset = parse(large);
    // The stored window alone does not force the fallback for `small`.
    assert_ne!(small_dataset.kernel_name(), "reference");
    assert_eq!(large_dataset.kernel_name(), "reference");

    // JD J2000 + 100 Julian centuries is far outside the small window and
    // gives a phase of ~2e8 rad, well beyond `octant_series::LIMIT`.
    let jd = JD_J2000 + 100.0 * 36_525.0;
    let time = JulianDate::<Tdb>::from_jd(jd).expect("finite date");
    let extrapolated = small_dataset.extrapolate().state_cartesian(time);
    let reference = large_dataset.state_cartesian(time).expect("in range");
    for (got, want) in extrapolated.position().iter().zip(reference.position()) {
        assert!(got.is_finite());
        assert!(
            (got - want).abs() < 1e-9,
            "extrapolated position {got} differs from the reference {want}"
        );
    }
    for (got, want) in extrapolated.velocity().iter().zip(reference.velocity()) {
        assert!(got.is_finite());
        assert!(
            (got - want).abs() < 1e-9,
            "extrapolated velocity {got} differs from the reference {want}"
        );
    }
}
