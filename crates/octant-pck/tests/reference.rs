//! Reference orientation values from `docs/design/pck-aux.md` §1.5 and
//! optional env-gated evaluation of a real converted lunar container.

mod support;

use octant_frames::Rot3;
use octant_pck::{LunarOrientation, Pck, PckError};
use octant_time::{Epoch, Tdb};
use support::{
    SegmentSpec, build_container, mat_mul, max_abs_diff, reference_euler_matrix,
    reference_euler_rate,
};

const MOON_CLASS: i32 = 1_800_304;
const INTERVAL: f64 = 86_400.0;

struct ReferenceCase {
    phi: f64,
    theta: f64,
    psi: f64,
    dphi: f64,
    dtheta: f64,
    dpsi: f64,
    matrix: [[f64; 3]; 3],
}

const EPM2021: ReferenceCase = ReferenceCase {
    phi: -0.054_147_731_853_992_77,
    theta: 0.424_855_771_486_225_3,
    psi: 2_564.258_272_848_302_6,
    dphi: -1.168_396_092_099_425_4e-4,
    dtheta: 4.519_265_892_250_815e-5,
    dpsi: 0.230_099_870_625_867_45,
    matrix: [
        [
            0.784_045_221_206_121_1,
            0.558_235_580_743_829_5,
            0.271_378_200_110_922_8,
        ],
        [
            -0.620_302_695_983_025_8,
            0.720_396_146_658_214_8,
            0.310_248_218_747_804_84,
        ],
        [
            -0.022_308_215_079_531_176,
            -0.411_585_262_456_754_1,
            0.911_098_191_891_724_8,
        ],
    ],
};

const INPOP21A: ReferenceCase = ReferenceCase {
    phi: -0.054_147_737_920_634_45,
    theta: 0.424_855_766_287_769_55,
    psi: 0.718_667_464_068_955_8,
    dphi: -1.168_436_561_688_344e-4,
    dtheta: 4.518_951_357_329_388e-5,
    dpsi: 0.230_099_874_075_570_86,
    matrix: [
        [
            0.784_045_258_762_367_3,
            0.558_235_537_801_336_8,
            0.271_378_179_940_659_27,
        ],
        [
            -0.620_302_648_432_400_3,
            0.720_396_182_713_743_2,
            0.310_248_230_098_443_7,
        ],
        [
            -0.022_308_217_320_136_662,
            -0.411_585_257_592_056_2,
            0.911_098_194_034_473,
        ],
    ],
};

fn reference_container(case: &ReferenceCase) -> Vec<u8> {
    let mut segment = SegmentSpec::new(301, MOON_CLASS, 1, -0.5 * INTERVAL, INTERVAL, 1, 1);
    // A degree-1 record centred at ET = 0 evaluates to c0 at u = 0 and has
    // df/dET = c1 * (2 / interval), so rates per day equal c1 * 2.
    segment.set(0, 0, 0, case.phi);
    segment.set(0, 0, 1, 0.5 * case.dphi);
    segment.set(0, 1, 0, case.theta);
    segment.set(0, 1, 1, 0.5 * case.dtheta);
    segment.set(0, 2, 0, case.psi);
    segment.set(0, 2, 1, 0.5 * case.dpsi);
    build_container(&[segment])
}

fn check_reference(case: &ReferenceCase) -> ([f64; 3], Rot3) {
    let bytes = reference_container(case);
    let pck = Pck::from_bytes(&bytes).expect("reference container");
    let epoch = Epoch::<Tdb>::J2000;
    let orientation = pck
        .orientation(301, MOON_CLASS, epoch)
        .expect("reference orientation");
    assert_eq!(orientation.et, 0.0);
    for angle in 0..3 {
        assert!(
            (orientation.angles[angle] - [case.phi, case.theta, case.psi][angle]).abs() <= 1e-14
        );
        assert!(
            (orientation.angle_rates_per_day[angle] - [case.dphi, case.dtheta, case.dpsi][angle])
                .abs()
                <= 1e-12
        );
    }
    let matrix = orientation.rotation.matrix.rows();
    let expected = reference_euler_matrix(case.phi, case.theta, case.psi);
    assert!(max_abs_diff(matrix, expected) <= 1e-12);
    assert!(max_abs_diff(matrix, case.matrix) <= 1e-12);
    let expected_rate = reference_euler_rate(
        case.phi,
        case.theta,
        case.psi,
        case.dphi,
        case.dtheta,
        case.dpsi,
    );
    assert!(max_abs_diff(orientation.rotation.rate.rows(), expected_rate) <= 1e-10);
    assert!(orientation.rotation.matrix.is_orthonormal(1e-12));
    assert!((orientation.rotation.matrix.det() - 1.0).abs() <= 1e-12);

    let icrs = pck
        .rotation_from_icrs(301, MOON_CLASS, epoch)
        .expect("icrs rotation");
    let bias = octant_frames::icrs_to_equator_j2000().matrix();
    let expected_icrs = mat_mul(matrix, bias.rows());
    assert!(max_abs_diff(icrs.matrix.rows(), expected_icrs) <= 1e-12);
    let expected_icrs_rate = mat_mul(orientation.rotation.rate.rows(), bias.rows());
    assert!(max_abs_diff(icrs.rate.rows(), expected_icrs_rate) <= 1e-12);

    // The angle between EquatorJ2000 and ICRS rotations is the frame bias,
    // about 20 mas.
    let relative = mat_mul(icrs.matrix.rows(), transpose3(matrix));
    let trace = relative[0][0] + relative[1][1] + relative[2][2];
    let angle_rad = ((trace - 1.0) / 2.0).clamp(-1.0, 1.0).acos();
    let angle_mas = angle_rad / (core::f64::consts::PI / (180.0 * 3600.0 * 1000.0));
    assert!(
        (15.0..=25.0).contains(&angle_mas),
        "frame bias angle {angle_mas} mas is not ~20 mas"
    );
    (orientation.angles, orientation.rotation)
}

fn transpose3(matrix: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = [[0.0_f64; 3]; 3];
    for row in 0..3 {
        for column in 0..3 {
            out[row][column] = matrix[column][row];
        }
    }
    out
}

#[test]
fn epm2021_and_inpop21a_j2000_reference() {
    let (epm_angles, epm_rotation) = check_reference(&EPM2021);
    let (inpop_angles, inpop_rotation) = check_reference(&INPOP21A);
    assert!((epm_angles[0] - inpop_angles[0]).abs() < 1e-7);
    assert!((epm_angles[1] - inpop_angles[1]).abs() < 1e-7);
    let diff = max_abs_diff(epm_rotation.matrix.rows(), inpop_rotation.matrix.rows());
    assert!(diff <= 2e-7, "EPM/INPOP matrix difference {diff}");
}

#[test]
fn env_gated_converted_lunar_pck() {
    let Some(path) = std::env::var_os("OCTANT_LUNAR_PCK") else {
        println!("skip: OCTANT_LUNAR_PCK is not set");
        return;
    };
    if path.is_empty() {
        println!("skip: OCTANT_LUNAR_PCK is empty");
        return;
    }
    let bytes = std::fs::read(&path).expect("read OCTANT_LUNAR_PCK");
    let lunar = LunarOrientation::from_bytes(&bytes).expect("unique lunar frame");
    let frame = lunar.frame();
    assert_eq!(frame.body_id, 301);
    assert_eq!(frame.base_frame_id, 1);
    assert!(frame.coverage_jd_tdb.0 < frame.coverage_jd_tdb.1);

    let epoch = Epoch::<Tdb>::J2000;
    let orientation = lunar.orientation(epoch).expect("J2000 orientation");
    assert_eq!(orientation.et, 0.0);
    let matrix = orientation.rotation.matrix.rows();
    assert!(orientation.rotation.matrix.is_orthonormal(1e-12));
    assert!((orientation.rotation.matrix.det() - 1.0).abs() <= 1e-12);
    assert!(orientation.angles.iter().all(|value| value.is_finite()));
    assert!(
        orientation
            .angle_rates_per_day
            .iter()
            .all(|value| value.is_finite())
    );
    // EPM2021, INPOP21a and DE421 differ by less than 0.3 arcsec.
    let closest = max_abs_diff(matrix, EPM2021.matrix).min(max_abs_diff(matrix, INPOP21A.matrix));
    assert!(
        closest <= 2e-6,
        "J2000 matrix differs from EPM/INPOP references by {closest}"
    );

    let icrs = lunar.rotation_from_icrs(epoch).expect("J2000 icrs");
    let bias = octant_frames::icrs_to_equator_j2000().matrix();
    assert!(max_abs_diff(icrs.matrix.rows(), mat_mul(matrix, bias.rows())) <= 1e-12);
    assert!(max_abs_diff(icrs.matrix.rows(), orientation.rotation.matrix.rows()) > 1e-8);

    let start_et = (frame.coverage_jd_tdb.0 - 2_451_545.0) * 86_400.0;
    let end_et = (frame.coverage_jd_tdb.1 - 2_451_545.0) * 86_400.0;
    let before = Epoch::<Tdb>::from_j2000_seconds(start_et - 1.0).expect("before");
    let after = Epoch::<Tdb>::from_j2000_seconds(end_et + 1.0).expect("after");
    assert!(matches!(
        lunar.orientation(before),
        Err(PckError::OutOfRange { .. })
    ));
    assert!(matches!(
        lunar.orientation(after),
        Err(PckError::OutOfRange { .. })
    ));
    // Header-only parsing gives the same orientation.
    let header_only = Pck::from_bytes_with_verify(&bytes, octant_data::Verify::HeaderOnly)
        .expect("header-only parse");
    assert_eq!(
        header_only
            .orientation(301, frame.frame_class_id, epoch)
            .expect("header-only orientation"),
        orientation
    );
}
