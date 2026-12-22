use octant_time::__math::{atan, atan2, cos, fmod, sin, sin_cos, sqrt};

fn ordered(bits: u64) -> i64 {
    if bits & (1 << 63) != 0 {
        -((bits & !(1 << 63)) as i64)
    } else {
        bits as i64
    }
}

fn ulp_diff(a: f64, b: f64) -> u64 {
    if a == b {
        return 0;
    }
    if a.is_nan() && b.is_nan() {
        return 0;
    }
    ordered(a.to_bits()).abs_diff(ordered(b.to_bits()))
}

fn lcg(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *state
}

#[test]
fn sin_cos_accuracy_and_range() {
    let mut max_sin = 0_u64;
    let mut max_cos = 0_u64;
    let mut state = 0x1234_5678_9abc_def0_u64;
    // Sample the working range of dtdb terms and a spread of moderate angles.
    for i in 0..20_000 {
        let x = if i < 10_000 {
            let v = (lcg(&mut state) >> 11) as f64 / ((1u64 << 53) as f64);
            (v * 2.0 - 1.0) * 10_000.0
        } else {
            let v = (lcg(&mut state) >> 11) as f64 / ((1u64 << 53) as f64);
            (v * 2.0 - 1.0) * 1.0e7
        };
        let (s, c) = sin_cos(x);
        let rs = x.sin();
        let rc = x.cos();
        max_sin = max_sin.max(ulp_diff(s, rs));
        max_cos = max_cos.max(ulp_diff(c, rc));
        assert_eq!(sin(x), s);
        assert_eq!(cos(x), c);
    }
    assert!(max_sin <= 4, "max sin ulp {max_sin}");
    assert!(max_cos <= 4, "max cos ulp {max_cos}");
    for &x in &[-1.0e7_f64, -1.0e8, 1.0e8, 6.0e9, -6.0e9] {
        let (s, c) = sin_cos(x);
        assert!(ulp_diff(s, x.sin()) <= 16, "sin at {x}: {} {}", s, x.sin());
        assert!(ulp_diff(c, x.cos()) <= 16, "cos at {x}: {} {}", c, x.cos());
    }
    assert!(sin(f64::NAN).is_nan());
    assert!(sin(f64::INFINITY).is_nan());
    assert_eq!(sin(0.0), 0.0);
    assert!(sin(-0.0).is_sign_negative());
    assert_eq!(cos(0.0), 1.0);
}

#[test]
fn sqrt_accuracy_and_special_cases() {
    let mut state = 0xdead_beef_cafe_babe_u64;
    let mut max_ulp = 0_u64;
    for _ in 0..20_000 {
        let bits = (lcg(&mut state) >> 11) | (1 << 52);
        let x = f64::from_bits(bits);
        max_ulp = max_ulp.max(ulp_diff(sqrt(x), x.sqrt()));
    }
    for &x in &[
        1.0,
        2.0,
        0.5,
        1.0e-300,
        1.0e300,
        f64::MIN_POSITIVE,
        f64::from_bits(1),
        f64::from_bits(0x000f_ffff_ffff_ffff),
    ] {
        max_ulp = max_ulp.max(ulp_diff(sqrt(x), x.sqrt()));
    }
    assert!(max_ulp <= 4, "max sqrt ulp {max_ulp}");
    assert_eq!(sqrt(0.0), 0.0);
    assert!(sqrt(-0.0).is_sign_negative());
    assert_eq!(sqrt(f64::INFINITY), f64::INFINITY);
    assert!(sqrt(-1.0).is_nan());
    assert!(sqrt(f64::NAN).is_nan());
}

#[test]
fn atan2_accuracy_and_quadrants() {
    let mut state = 0x0bad_f00d_1357_9bdf_u64;
    let mut max_ulp = 0_u64;
    for i in 0..30_000 {
        let a = ((lcg(&mut state) >> 11) as f64 / ((1u64 << 53) as f64) * 2.0 - 1.0)
            * 10.0_f64.powi((i % 9) - 4);
        let b = ((lcg(&mut state) >> 11) as f64 / ((1u64 << 53) as f64) * 2.0 - 1.0)
            * 10.0_f64.powi(((i / 3) % 9) - 4);
        if a == 0.0 && b == 0.0 {
            continue;
        }
        let got = atan2(a, b);
        let want = a.atan2(b);
        max_ulp = max_ulp.max(ulp_diff(got, want));
    }
    assert!(max_ulp <= 10, "max atan2 ulp {max_ulp}");
    assert_eq!(atan2(0.0, 1.0), 0.0);
    assert!((atan2(0.0, -1.0) - core::f64::consts::PI).abs() < 1e-16);
    assert!((atan2(-0.0, -1.0) + core::f64::consts::PI).abs() < 1e-16);
    assert!((atan2(1.0, 0.0) - core::f64::consts::FRAC_PI_2).abs() < 1e-16);
    assert!((atan2(-1.0, 0.0) + core::f64::consts::FRAC_PI_2).abs() < 1e-16);
    assert!((atan2(1.0, 1.0) - core::f64::consts::FRAC_PI_4).abs() < 1e-16);
    assert!((atan2(f64::INFINITY, -f64::INFINITY) - 0.75 * core::f64::consts::PI).abs() < 1e-16);
    assert!(atan2(f64::NAN, 1.0).is_nan());
    assert!(atan2(1.0, f64::NAN).is_nan());
}

#[test]
fn atan_and_fmod_basics() {
    let mut state = 0xfeed_face_0000_1111_u64;
    let mut max_ulp = 0_u64;
    for _ in 0..10_000 {
        let x = ((lcg(&mut state) >> 11) as f64 / ((1u64 << 53) as f64) * 2.0 - 1.0) * 1.0e4;
        max_ulp = max_ulp.max(ulp_diff(atan(x), x.atan()));
    }
    assert!(max_ulp <= 10, "max atan ulp {max_ulp}");
    assert!((fmod(7.5, 2.0) - 1.5).abs() < 1e-15);
    assert!((fmod(-7.5, 2.0) + 1.5).abs() < 1e-15);
    assert_eq!(fmod(1.0, f64::INFINITY), 1.0);
    assert!(fmod(f64::INFINITY, 2.0).is_nan());
    assert!(fmod(1.0, 0.0).is_nan());
}

#[test]
fn known_golden_math_values() {
    let pi = core::f64::consts::PI;
    assert!(ulp_diff(sin(pi / 6.0), 0.5) <= 2);
    assert!(ulp_diff(cos(pi / 3.0), 0.5) <= 2);
    assert!(ulp_diff(sin(0.409_074_922_938_725_8), 0.397_760_750_111_369_24) <= 4);
    assert!(ulp_diff(cos(-0.950_195_417_801_303_2), 0.581_524_122_488_712_3) <= 4);
    assert!(ulp_diff(sqrt(2.0), core::f64::consts::SQRT_2) <= 2);
    assert!(ulp_diff(atan2(1.0, 2.0), 0.463_647_609_000_806_1) <= 4);
}

#[test]
fn sin_cos_large_arguments_are_finite_and_accurate() {
    // Reference values computed with Python 3 `math.sin`/`math.cos`
    // (glibc argument reduction); finite inputs must stay finite.
    let large = [
        (
            1.0e17_f64,
            -0.464_530_104_835_372_7,
            -0.885_557_328_297_630_7,
        ),
        (1.0e20, -0.645_251_285_265_780_8, 0.763_970_404_441_728_3),
        (1.0e100, -0.380_637_731_005_028_7, 0.924_724_238_751_933_8),
        (1.0e308, 0.453_396_490_501_649_1, -0.891_308_937_687_033_5),
        (
            f64::MAX,
            0.004_961_954_789_184_062,
            -0.999_987_689_426_559_9,
        ),
        (-1.0e20, 0.645_251_285_265_780_8, 0.763_970_404_441_728_3),
        (-1.0e308, -0.453_396_490_501_649_1, -0.891_308_937_687_033_5),
        (1.0e300, -0.817_881_912_115_908_5, -0.575_386_111_957_549_1),
        (1.0e16, 0.779_688_006_606_978_8, -0.626_168_198_133_086_2),
        (
            9_223_372_036_854_775_808.0,
            0.999_930_376_673_442_2,
            0.011_800_076_512_800_236,
        ),
        (
            123_456_789.123_456_79,
            0.999_850_930_907_210_3,
            0.017_266_034_981_575_237,
        ),
    ];
    for (x, want_sin, want_cos) in large {
        let (sin_value, cos_value) = sin_cos(x);
        assert!(sin_value.is_finite(), "sin({x}) not finite");
        assert!(cos_value.is_finite(), "cos({x}) not finite");
        assert!(sin_value.abs() <= 1.0 + 1e-15);
        assert!(cos_value.abs() <= 1.0 + 1e-15);
        assert!(
            ulp_diff(sin_value, want_sin) <= 8,
            "sin({x}) = {sin_value}, want {want_sin}"
        );
        assert!(
            ulp_diff(cos_value, want_cos) <= 8,
            "cos({x}) = {cos_value}, want {want_cos}"
        );
    }

    // Threshold boundary and a broad finite sweep: always finite and bounded.
    for x in [
        6.7e9_f64 + 1.0,
        1.0e10,
        1.0e12,
        1.0e15,
        -1.0e15,
        1.0e50,
        -1.0e50,
        1.0e250,
        -1.0e250,
        -f64::MAX,
        f64::MIN_POSITIVE,
        -f64::MIN_POSITIVE,
        f64::from_bits(1),
        -f64::from_bits(1),
    ] {
        let (s, c) = sin_cos(x);
        assert!(s.is_finite() && c.is_finite(), "non-finite at {x}");
        assert!(s.abs() <= 1.0 + 1e-15);
        assert!(c.abs() <= 1.0 + 1e-15);
    }
    // Subnormals reduce exactly to themselves.
    let tiny = f64::from_bits(1);
    assert_eq!(sin(tiny), tiny);
    assert_eq!(cos(tiny), 1.0);
    assert_eq!(sin(-tiny), -tiny);
    assert_eq!(cos(-tiny), 1.0);

    // Non-finite inputs are documented to return NaN.
    for x in [f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
        let (s, c) = sin_cos(x);
        assert!(s.is_nan() && c.is_nan(), "expected NaN pair at {x}");
        assert!(sin(x).is_nan());
        assert!(cos(x).is_nan());
    }
}

#[test]
fn fmod_exact_ieee_and_large_arguments() {
    // Reference values computed with Python 3 `math.fmod`.
    let cases = [
        (1.0e20_f64, 7.0_f64, 2.0_f64),
        (-1.0e20, 7.0, -2.0),
        (1.0e100, 3.0, 1.0),
        (1.0e308, 1.0e-308, 3.498_445_546_245_627e-309),
        (1.0e308, 1.0e308, 0.0),
        (
            f64::MAX,
            8.988_465_674_311_58e307,
            8.988_465_674_311_578e307,
        ),
        (5.0e-324, 5.0e-324, 0.0),
        (1.0e-320, 3.0e-321, 1.003e-321),
        (12_345_678_901_234_567_000.0, 97.0, 57.0),
        (1.0e17, 0.1, 0.048_884_876_874_217_61),
        (9_007_199_254_740_992.0, 3.0, 2.0),
    ];
    for (x, y, want) in cases {
        let got = fmod(x, y);
        assert_eq!(got.to_bits(), want.to_bits(), "fmod({x}, {y}) = {got}");
        assert_eq!(got.is_sign_negative(), want.is_sign_negative());
    }

    // Signs and zeros.
    assert!(fmod(-1.0, 2.0).is_sign_negative());
    assert_eq!(fmod(-1.0, 2.0), -1.0);
    let z = fmod(-4.0, 2.0);
    assert!(z == 0.0 && z.is_sign_negative());
    let z = fmod(4.0, 2.0);
    assert!(z == 0.0 && z.is_sign_positive());
    let nz = fmod(-0.0, 3.0);
    assert!(nz == 0.0 && nz.is_sign_negative());
    let nz = fmod(-0.0, 0.0);
    assert!(nz.is_nan());
    assert_eq!(fmod(1.0, f64::INFINITY), 1.0);
    assert_eq!(fmod(-1.0, f64::INFINITY), -1.0);
    assert_eq!(fmod(1.0, f64::NEG_INFINITY), 1.0);
    assert!(fmod(f64::INFINITY, 2.0).is_nan());
    assert!(fmod(f64::NEG_INFINITY, 2.0).is_nan());
    assert!(fmod(1.0, 0.0).is_nan());
    assert!(fmod(0.0, 0.0).is_nan());
    assert!(fmod(f64::NAN, 2.0).is_nan());
    assert!(fmod(2.0, f64::NAN).is_nan());

    // Bit-exact against the host `%` (IEEE remainder) across random finite
    // pairs, including subnormals and huge exponent differences.
    let mut state = 0x3141_5926_5358_9793_u64;
    for _ in 0..5_000 {
        let bx = lcg(&mut state);
        let by = lcg(&mut state);
        let x = f64::from_bits(bx);
        let y = f64::from_bits(by);
        if !x.is_finite() || !y.is_finite() || y == 0.0 {
            continue;
        }
        let got = fmod(x, y);
        let want = x % y;
        if want.is_nan() {
            assert!(got.is_nan(), "x={x:e} y={y:e}");
        } else {
            assert_eq!(
                got.to_bits(),
                want.to_bits(),
                "x={x:e} y={y:e} got={got:e} want={want:e}"
            );
        }
    }
}
