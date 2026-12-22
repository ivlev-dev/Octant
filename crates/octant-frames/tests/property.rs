//! Deterministic property tests and analytic-derivative checks.

use core::f64::consts::{FRAC_PI_2, PI, TAU};

use octant_frames::{
    EarthOrientation, FrameError, GeodeticWgs84, Icrs, Itrs, ItrsMeters, Mat3, PnModel, Rot3,
    Transform, c2ixys, eors, era00, gast06, gcrs_to_cirs, gcrs_to_itrs, geodetic_to_itrs, gmst06,
    icrs_to_equator_of_date, itrs_to_geodetic, nut00b, obl06, obl06_rate_per_day, pnm, pom00,
    precession_bias, s06,
};
#[cfg(feature = "iau2000a")]
use octant_frames::{icrs_to_true_equator_of_date, nut00a, nut06a};
use octant_time::{Epoch, Tt, Ut1};

fn tt(d1: f64, d2: f64) -> Epoch<Tt> {
    Epoch::<Tt>::from_jd_parts(d1, d2).expect("finite TT epoch")
}

fn ut1(d1: f64, d2: f64) -> Epoch<Ut1> {
    Epoch::<Ut1>::from_jd_parts(d1, d2).expect("finite UT1 epoch")
}

fn max_abs_matrix_diff(a: Mat3, b: Mat3) -> f64 {
    let ar = a.rows();
    let br = b.rows();
    let mut max = 0.0_f64;
    for i in 0..3 {
        for j in 0..3 {
            let diff = (ar[i][j] - br[i][j]).abs();
            if diff > max {
                max = diff;
            }
        }
    }
    max
}

/// Deterministic xorshift64* generator (no external dependency).
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    fn symmetric(&mut self, scale: f64) -> f64 {
        (2.0 * self.next_f64() - 1.0) * scale
    }
}

#[test]
fn matrices_are_orthonormal_with_unit_determinant() {
    let dates = [
        2_400_000.5 + 51_544.5 - 36_525.0, // ~1900
        2_400_000.5 + 51_544.5,            // J2000
        2_400_000.5 + 53_736.0,
        2_400_000.5 + 51_544.5 + 36_525.0, // ~2100
    ];
    for (index, jd) in dates.into_iter().enumerate() {
        let epoch = tt(2_400_000.5, jd - 2_400_000.5);
        let epoch_ut1 = ut1(2_400_000.5, jd - 2_400_000.5);
        let models = [
            precession_bias(epoch).matrix,
            pnm(epoch, PnModel::Iau2006_2000B)
                .expect("MVP model")
                .matrix,
            icrs_to_equator_of_date(epoch)
                .expect("date transform")
                .matrix(),
        ];
        for (model_index, matrix) in models.into_iter().enumerate() {
            assert!(
                matrix.is_orthonormal(1e-13),
                "date {index} model {model_index} matrix not orthonormal"
            );
            assert!(
                (matrix.det() - 1.0).abs() < 1e-13,
                "date {index} model {model_index} determinant differs from 1"
            );
        }

        let orient = EarthOrientation {
            xp: 2.5e-7,
            yp: -1.8e-6,
            dx: 4.0e-10,
            dy: -3.0e-10,
        };
        let q = gcrs_to_cirs(epoch, PnModel::Iau2006_2000B, orient).expect("MVP model");
        assert!(q.matrix().is_orthonormal(1e-12));
        assert!((q.matrix().det() - 1.0).abs() < 1e-12);
        let t = gcrs_to_itrs(epoch, epoch_ut1, orient, PnModel::Iau2006_2000B).expect("MVP model");
        assert!(t.matrix().is_orthonormal(1e-12));
        assert!((t.matrix().det() - 1.0).abs() < 1e-12);
    }

    let w = pom00(2.0e-7, -1.5e-6, 1.0e-10);
    assert!(w.matrix.is_orthonormal(1e-15));
    assert!((w.matrix.det() - 1.0).abs() < 1e-15);
}

#[test]
fn obliquity_rate_matches_finite_difference() {
    let h = 1e-3;
    let epoch = tt(2_400_000.5, 51_544.5);
    let plus = tt(2_400_000.5, 51_544.5 + h);
    let minus = tt(2_400_000.5, 51_544.5 - h);
    let numeric = (obl06(plus) - obl06(minus)) / (2.0 * h);
    let analytic = obl06_rate_per_day(epoch);
    assert!(
        (numeric - analytic).abs() < 1e-13,
        "obl06 rate numeric={numeric:.3e} analytic={analytic:.3e}"
    );
}

#[test]
fn p03_and_nutation_rates_match_finite_difference() {
    let h = 1e-3;
    let dates = [
        2_451_545.0 - 36_525.0, // ~1900
        2_451_545.0,            // J2000
        2_451_545.0 + 18_262.0, // ~2050
        2_451_545.0 + 36_525.0, // ~2100
    ];
    for jd in dates {
        let epoch = tt(jd, 0.0);
        let plus = tt(jd, h);
        let minus = tt(jd, -h);

        let numeric = (pnm(plus, PnModel::Iau2006_2000B)
            .expect("MVP model")
            .matrix
            .rows()[0][1]
            - pnm(minus, PnModel::Iau2006_2000B)
                .expect("MVP model")
                .matrix
                .rows()[0][1])
            / (2.0 * h);
        let analytic = pnm(epoch, PnModel::Iau2006_2000B)
            .expect("MVP model")
            .rate
            .rows()[0][1];
        assert!(
            (numeric - analytic).abs() < 1e-10,
            "pnm rate at {jd}: numeric={numeric:.3e} analytic={analytic:.3e}"
        );

        let nut_p = nut00b(plus);
        let nut_m = nut00b(minus);
        let nut = nut00b(epoch);
        let numeric_dpsi = (nut_p.dpsi - nut_m.dpsi) / (2.0 * h);
        let numeric_deps = (nut_p.deps - nut_m.deps) / (2.0 * h);
        assert!(
            (numeric_dpsi - nut.dpsi_d).abs() < 1e-10,
            "nut dpsi rate at {jd}: numeric={numeric_dpsi:.3e} analytic={:.3e}",
            nut.dpsi_d
        );
        assert!(
            (numeric_deps - nut.deps_d).abs() < 1e-10,
            "nut deps rate at {jd}: numeric={numeric_deps:.3e} analytic={:.3e}",
            nut.deps_d
        );
    }
}

#[test]
fn q_and_itrs_rates_match_finite_difference() {
    let h = 1e-3;
    let orient = EarthOrientation {
        xp: 2.550_602_38e-7,
        yp: 1.860_359_247e-6,
        dx: 0.0,
        dy: 0.0,
    };
    let dates = [
        2_451_545.0 - 36_525.0, // ~1900
        2_451_545.0,            // J2000
        2_451_545.0 + 18_262.0, // ~2050
        2_451_545.0 + 36_525.0, // ~2100
    ];
    for jd in dates {
        let epoch = tt(jd, 0.0);
        let plus_tt = tt(jd, h);
        let minus_tt = tt(jd, -h);

        let q = gcrs_to_cirs(epoch, PnModel::Iau2006_2000B, orient).expect("MVP model");
        // The MVP analytic Qdot fixes sdot = 0 (documented approximation).
        // Compare it with a central difference of Q where s is likewise held
        // at its epoch value, while x and y vary through pnm.
        let epoch_rows = pnm(epoch, PnModel::Iau2006_2000B)
            .expect("MVP model")
            .matrix
            .rows();
        let s_epoch = s06(epoch, epoch_rows[2][0], epoch_rows[2][1]);
        let plus_rows = pnm(plus_tt, PnModel::Iau2006_2000B)
            .expect("MVP model")
            .matrix
            .rows();
        let minus_rows = pnm(minus_tt, PnModel::Iau2006_2000B)
            .expect("MVP model")
            .matrix
            .rows();
        let q_plus_rows = c2ixys(plus_rows[2][0], plus_rows[2][1], s_epoch)
            .expect("valid CIP")
            .matrix
            .rows();
        let q_minus_rows = c2ixys(minus_rows[2][0], minus_rows[2][1], s_epoch)
            .expect("valid CIP")
            .matrix
            .rows();
        let numeric_q_rate = Mat3::new([
            [
                (q_plus_rows[0][0] - q_minus_rows[0][0]) / (2.0 * h),
                (q_plus_rows[0][1] - q_minus_rows[0][1]) / (2.0 * h),
                (q_plus_rows[0][2] - q_minus_rows[0][2]) / (2.0 * h),
            ],
            [
                (q_plus_rows[1][0] - q_minus_rows[1][0]) / (2.0 * h),
                (q_plus_rows[1][1] - q_minus_rows[1][1]) / (2.0 * h),
                (q_plus_rows[1][2] - q_minus_rows[1][2]) / (2.0 * h),
            ],
            [
                (q_plus_rows[2][0] - q_minus_rows[2][0]) / (2.0 * h),
                (q_plus_rows[2][1] - q_minus_rows[2][1]) / (2.0 * h),
                (q_plus_rows[2][2] - q_minus_rows[2][2]) / (2.0 * h),
            ],
        ]);
        assert!(
            max_abs_matrix_diff(numeric_q_rate, q.rate()) < 1e-10,
            "q rate at {jd} diff={:.3e}",
            max_abs_matrix_diff(numeric_q_rate, q.rate())
        );

        let h_itrs = 1e-5;
        // Integer JD is J2000-noon-like (JD .0 = 12:00), so the two-part
        // epoch split preserves the 1e-5-day step around every grid date.
        let epoch_itrs = tt(jd, 0.0);
        let epoch_ut1 = ut1(jd, 0.0);
        let t_plus_tt = tt(jd, h_itrs);
        let t_minus_tt = tt(jd, -h_itrs);
        let t_plus_ut1 = ut1(jd, h_itrs);
        let t_minus_ut1 = ut1(jd, -h_itrs);
        let t =
            gcrs_to_itrs(epoch_itrs, epoch_ut1, orient, PnModel::Iau2006_2000B).expect("MVP model");
        let t_plus =
            gcrs_to_itrs(t_plus_tt, t_plus_ut1, orient, PnModel::Iau2006_2000B).expect("MVP model");
        let t_minus = gcrs_to_itrs(t_minus_tt, t_minus_ut1, orient, PnModel::Iau2006_2000B)
            .expect("MVP model");
        let t_rate = t.rate().rows();
        let t_plus_rows = t_plus.matrix().rows();
        let t_minus_rows = t_minus.matrix().rows();
        for i in 0..3 {
            for j in 0..3 {
                let numeric = (t_plus_rows[i][j] - t_minus_rows[i][j]) / (2.0 * h_itrs);
                assert!(
                    (numeric - t_rate[i][j]).abs() < 1e-7,
                    "itrs rate[{i}][{j}] at {jd}: numeric={numeric:.12e} analytic={:.12e}",
                    t_rate[i][j]
                );
            }
        }
    }
}

#[test]
fn rot3_composition_inverse_and_units() {
    let mut rng = Rng::new(0x0F3717_ABCD1234);
    for _ in 0..500 {
        let a = rng.symmetric(PI);
        let b = rng.symmetric(PI);
        let c = rng.symmetric(PI);
        let da = rng.symmetric(1e-3);
        let db = rng.symmetric(1e-3);
        let dc = rng.symmetric(1e-3);
        let r1 = Rot3::rx(a, da);
        let r2 = Rot3::ry(b, db);
        let r3 = Rot3::rz(c, dc);

        let m1 = Mat3::rx(a);
        let m2 = Mat3::ry(b);
        let m3 = Mat3::rz(c);
        assert!(m1.is_orthonormal(1e-15));
        assert!(m2.is_orthonormal(1e-15));
        assert!(m3.is_orthonormal(1e-15));
        assert!((m1.det() - 1.0).abs() < 1e-15);
        assert!((m2.det() - 1.0).abs() < 1e-15);
        assert!((m3.det() - 1.0).abs() < 1e-15);

        let composed = r1.then(r2).then(r3);
        let expected_matrix = m3.mul(m2.mul(m1));
        assert!(max_abs_matrix_diff(composed.matrix, expected_matrix) < 1e-14);

        let product = r1.then(r2);
        let inverse = product.inverse();
        let identity = product.then(inverse);
        assert!(max_abs_matrix_diff(identity.matrix, Mat3::IDENTITY) < 1e-14);
        assert!(max_abs_matrix_diff(identity.rate, Mat3::new([[0.0; 3]; 3])) < 1e-13);

        let p = [
            rng.symmetric(10.0),
            rng.symmetric(10.0),
            rng.symmetric(10.0),
        ];
        let v_sec = [rng.symmetric(0.1), rng.symmetric(0.1), rng.symmetric(0.1)];
        let v_day = [
            v_sec[0] * 86_400.0,
            v_sec[1] * 86_400.0,
            v_sec[2] * 86_400.0,
        ];
        let (p_day, v_out_day) = composed.apply_state_per_day(p, v_day);
        let (p_sec, v_out_sec) = composed.apply_state_per_second(p, v_sec);
        for k in 0..3 {
            assert!((p_day[k] - p_sec[k]).abs() < 1e-13);
            assert!((v_out_day[k] - v_out_sec[k] * 86_400.0).abs() < 1e-10);
        }
    }
}

#[test]
fn transformations_compose_and_invert() {
    let epoch = tt(2_400_000.5, 53_736.0);
    let ut1_epoch = ut1(2_400_000.5, 53_736.0);
    let orient = EarthOrientation::default();
    let forward =
        gcrs_to_itrs(epoch, ut1_epoch, orient, PnModel::Iau2006_2000B).expect("MVP model");
    let backward = forward.inverse();
    let identity = forward.then(&backward);
    assert!(max_abs_matrix_diff(identity.matrix(), Mat3::IDENTITY) < 1e-14);
    assert!(max_abs_matrix_diff(identity.rate(), Mat3::new([[0.0; 3]; 3])) < 1e-13);

    let identity_transform = Transform::<Icrs, Itrs>::identity();
    assert_eq!(identity_transform.matrix().rows(), Mat3::IDENTITY.rows());
    assert_eq!(identity_transform.rate().rows(), [[0.0; 3]; 3]);
    let p = [7.0e6, -1.0e6, 2.0e6];
    assert_eq!(identity_transform.apply_position(p), p);

    let composed =
        Transform::<Icrs, Itrs>::from_rot3(Rot3::rz(0.25, 1e-4))
            .then(&Transform::<Itrs, Itrs>::from_rot3(Rot3::rx(-0.1, -2e-4)));
    let expected = Rot3::rz(0.25, 1e-4).then(Rot3::rx(-0.1, -2e-4));
    assert!(max_abs_matrix_diff(composed.matrix(), expected.matrix) < 1e-14);
    assert!(max_abs_matrix_diff(composed.rate(), expected.rate) < 1e-14);
}

#[test]
fn dates_and_angles_stay_in_range() {
    let dates = [
        2_400_000.5 + 51_544.5 - 36_525.0,
        2_400_000.5 + 51_544.5,
        2_400_000.5 + 53_736.0,
        2_400_000.5 + 51_544.5 + 36_525.0,
    ];
    for jd in dates {
        let tt_epoch = tt(2_400_000.5, jd - 2_400_000.5);
        let ut1_epoch = ut1(2_400_000.5, jd - 2_400_000.5);
        let era = era00(ut1_epoch);
        let gmst = gmst06(ut1_epoch, tt_epoch);
        let gast = gast06(tt_epoch, ut1_epoch, PnModel::Iau2006_2000B).expect("MVP model");
        for (label, value) in [("era", era), ("gmst", gmst), ("gast", gast)] {
            assert!(
                (0.0..TAU).contains(&value),
                "{label}={value} outside [0, 2pi)"
            );
        }
    }
}

#[test]
fn wgs84_roundtrips_and_domain_checks() {
    let mut rng = Rng::new(0x5747_5338_345F_A5F1);
    let fixed = [
        GeodeticWgs84 {
            lon_rad: 0.0,
            lat_rad: 0.0,
            height_m: 0.0,
        },
        GeodeticWgs84 {
            lon_rad: 1.2,
            lat_rad: FRAC_PI_2,
            height_m: 10.0,
        },
        GeodeticWgs84 {
            lon_rad: -2.3,
            lat_rad: -FRAC_PI_2,
            height_m: -150.0,
        },
        GeodeticWgs84 {
            lon_rad: -2.1,
            lat_rad: 0.8,
            height_m: 1_234.5,
        },
        GeodeticWgs84 {
            lon_rad: 3.0,
            lat_rad: -1.1,
            height_m: -500.0,
        },
    ];
    for g in fixed {
        let itrs = geodetic_to_itrs(g).expect("valid geodetic point");
        let back = itrs_to_geodetic(itrs).expect("finite ITRS");
        assert!((back.lat_rad - g.lat_rad).abs() < 1e-12);
        assert!((back.height_m - g.height_m).abs() < 1e-6);
        if g.lat_rad.abs() < FRAC_PI_2 {
            assert!((back.lon_rad - g.lon_rad).abs() < 1e-12);
        }
    }

    for _ in 0..200 {
        let g = GeodeticWgs84 {
            lon_rad: rng.symmetric(PI),
            lat_rad: rng.symmetric(FRAC_PI_2 - 1e-6),
            height_m: rng.symmetric(2.0e4),
        };
        let itrs = geodetic_to_itrs(g).expect("valid random geodetic point");
        let back = itrs_to_geodetic(itrs).expect("finite random ITRS");
        assert!((back.lon_rad - g.lon_rad).abs() < 1e-12);
        assert!((back.lat_rad - g.lat_rad).abs() < 1e-12);
        assert!((back.height_m - g.height_m).abs() < 1e-5);
    }

    assert_eq!(
        geodetic_to_itrs(GeodeticWgs84 {
            lon_rad: 0.0,
            lat_rad: 2.0,
            height_m: 0.0,
        }),
        Err(FrameError::GeodeticDomain)
    );
    assert_eq!(
        geodetic_to_itrs(GeodeticWgs84 {
            lon_rad: f64::NAN,
            lat_rad: 0.0,
            height_m: 0.0,
        }),
        Err(FrameError::GeodeticDomain)
    );
    assert_eq!(
        itrs_to_geodetic(octant_frames::ItrsMeters {
            x_m: f64::INFINITY,
            y_m: 0.0,
            z_m: 0.0,
        }),
        Err(FrameError::GeodeticDomain)
    );
}

#[test]
fn orientation_validation() {
    let epoch = tt(2_400_000.5, 53_736.0);
    let ut1_epoch = ut1(2_400_000.5, 53_736.0);
    for orient in [
        EarthOrientation {
            xp: f64::NAN,
            ..EarthOrientation::default()
        },
        EarthOrientation {
            yp: f64::INFINITY,
            ..EarthOrientation::default()
        },
        EarthOrientation {
            dx: f64::NAN,
            ..EarthOrientation::default()
        },
        EarthOrientation {
            dy: f64::INFINITY,
            ..EarthOrientation::default()
        },
    ] {
        assert_eq!(
            gcrs_to_cirs(epoch, PnModel::Iau2006_2000B, orient),
            Err(FrameError::InvalidOrientation)
        );
        assert_eq!(
            gcrs_to_itrs(epoch, ut1_epoch, orient, PnModel::Iau2006_2000B),
            Err(FrameError::InvalidOrientation)
        );
    }
    let huge = EarthOrientation {
        dx: 2.0,
        ..EarthOrientation::default()
    };
    assert_eq!(
        gcrs_to_cirs(epoch, PnModel::Iau2006_2000B, huge),
        Err(FrameError::InvalidOrientation)
    );
}

#[test]
fn c2ixys_domain_validation() {
    // Valid CIP coordinates produce finite orthonormal rotations.
    for (x, y, s) in [(0.0, 0.0, 0.0), (0.3, -0.2, 0.1), (1.0, 0.0, 0.4)] {
        let rot = c2ixys(x, y, s).expect("valid CIP coordinates");
        assert!(rot.matrix.is_orthonormal(1e-14));
        assert!((rot.matrix.det() - 1.0).abs() < 1e-14);
        for row in rot.matrix.rows() {
            assert!(row.iter().all(|v| v.is_finite()));
        }
    }
    // The former silent NaN case and other out-of-domain inputs.
    assert_eq!(c2ixys(2.0, 0.0, 0.0), Err(FrameError::OutOfRange));
    assert_eq!(c2ixys(0.8, 0.8, 0.0), Err(FrameError::OutOfRange));
    assert_eq!(c2ixys(1e200, 0.0, 0.0), Err(FrameError::OutOfRange));
    assert_eq!(c2ixys(f64::NAN, 0.0, 0.0), Err(FrameError::NonFinite));
    assert_eq!(c2ixys(0.0, f64::INFINITY, 0.0), Err(FrameError::NonFinite));
    assert_eq!(c2ixys(0.0, 0.0, f64::NAN), Err(FrameError::NonFinite));
}

#[test]
fn is_orthonormal_rejects_bad_tolerance_and_nonfinite() {
    let identity = Mat3::IDENTITY;
    assert!(identity.is_orthonormal(1e-15));
    assert!(!identity.is_orthonormal(0.0));
    assert!(!identity.is_orthonormal(-1e-15));
    assert!(!identity.is_orthonormal(f64::NAN));
    assert!(!identity.is_orthonormal(f64::INFINITY));
    assert!(!identity.is_orthonormal(f64::NEG_INFINITY));

    let zero = Mat3::new([[0.0; 3]; 3]);
    assert!(!zero.is_orthonormal(1e-15));
    assert!(!zero.is_orthonormal(f64::INFINITY));
    let with_nan = Mat3::new([[1.0, 0.0, 0.0], [0.0, f64::NAN, 0.0], [0.0, 0.0, 1.0]]);
    assert!(!with_nan.is_orthonormal(1e-15));
    let with_inf = Mat3::new([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, f64::INFINITY]]);
    assert!(!with_inf.is_orthonormal(1e-15));
    assert!(!with_inf.is_orthonormal(1e300));
}

#[test]
fn eors_validation_and_singularity() {
    let epoch = tt(2_451_545.0, 0.0);
    let npb = pnm(epoch, PnModel::Iau2006_2000B).expect("MVP model");
    let rows = npb.matrix.rows();
    let s = s06(epoch, rows[2][0], rows[2][1]);
    let value = eors(npb.matrix, s).expect("valid NPB matrix");
    assert!(value.is_finite());

    // r[2][2] == -1 makes 1 + r[2][2] zero; previously 0/0 produced NaN.
    let singular = Mat3::new([[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]]);
    assert_eq!(eors(singular, 0.0), Err(FrameError::OutOfRange));
    let singular_x = Mat3::new([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]]);
    assert_eq!(eors(singular_x, 0.0), Err(FrameError::OutOfRange));
    let with_nan = Mat3::new([[f64::NAN, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
    assert_eq!(eors(with_nan, 0.0), Err(FrameError::NonFinite));
    assert_eq!(eors(Mat3::IDENTITY, f64::NAN), Err(FrameError::NonFinite));
    assert_eq!(
        eors(Mat3::IDENTITY, f64::INFINITY),
        Err(FrameError::NonFinite)
    );
}

#[test]
fn wgs84_extreme_inputs_are_rejected_or_finite() {
    let bad_geodetic = [
        GeodeticWgs84 {
            lon_rad: 0.0,
            lat_rad: f64::NAN,
            height_m: 0.0,
        },
        GeodeticWgs84 {
            lon_rad: f64::INFINITY,
            lat_rad: 0.0,
            height_m: 0.0,
        },
        GeodeticWgs84 {
            lon_rad: 0.0,
            lat_rad: FRAC_PI_2 + 1e-12,
            height_m: 0.0,
        },
        GeodeticWgs84 {
            lon_rad: 0.0,
            lat_rad: -FRAC_PI_2 - 1e-12,
            height_m: 0.0,
        },
        GeodeticWgs84 {
            lon_rad: 0.0,
            lat_rad: 0.0,
            height_m: f64::MAX,
        },
        GeodeticWgs84 {
            lon_rad: 0.0,
            lat_rad: 0.0,
            height_m: 1e200,
        },
        GeodeticWgs84 {
            lon_rad: 0.0,
            lat_rad: 0.0,
            height_m: 1e9 + 1.0,
        },
        GeodeticWgs84 {
            lon_rad: 0.0,
            lat_rad: 0.0,
            height_m: f64::NAN,
        },
    ];
    for g in bad_geodetic {
        assert_eq!(geodetic_to_itrs(g), Err(FrameError::GeodeticDomain));
    }

    let bad_itrs = [
        ItrsMeters {
            x_m: f64::MAX,
            y_m: 0.0,
            z_m: 0.0,
        },
        ItrsMeters {
            x_m: 0.0,
            y_m: f64::MAX,
            z_m: 0.0,
        },
        ItrsMeters {
            x_m: 0.0,
            y_m: 0.0,
            z_m: f64::MAX,
        },
        ItrsMeters {
            x_m: 1e200,
            y_m: 0.0,
            z_m: 0.0,
        },
        ItrsMeters {
            x_m: 1e308,
            y_m: 1e308,
            z_m: 0.0,
        },
        ItrsMeters {
            x_m: f64::NAN,
            y_m: 0.0,
            z_m: 0.0,
        },
        ItrsMeters {
            x_m: 0.0,
            y_m: f64::INFINITY,
            z_m: 0.0,
        },
        ItrsMeters {
            x_m: 0.0,
            y_m: 0.0,
            z_m: -f64::INFINITY,
        },
        ItrsMeters {
            x_m: 1e11,
            y_m: 0.0,
            z_m: 0.0,
        },
    ];
    for p in bad_itrs {
        assert_eq!(itrs_to_geodetic(p), Err(FrameError::GeodeticDomain));
    }

    // Poles, equator, huge finite longitude and tiny coordinates stay finite.
    let good = [
        GeodeticWgs84 {
            lon_rad: 0.0,
            lat_rad: FRAC_PI_2,
            height_m: 0.0,
        },
        GeodeticWgs84 {
            lon_rad: 0.0,
            lat_rad: -FRAC_PI_2,
            height_m: 1.0e6,
        },
        GeodeticWgs84 {
            lon_rad: 1.0e6,
            lat_rad: 0.5,
            height_m: -5.0e5,
        },
        GeodeticWgs84 {
            lon_rad: -1.0e200,
            lat_rad: -0.5,
            height_m: 100.0,
        },
        GeodeticWgs84 {
            lon_rad: 0.0,
            lat_rad: 0.0,
            height_m: 1.0e9,
        },
    ];
    for g in good {
        let itrs = geodetic_to_itrs(g).expect("finite geodetic");
        assert!(itrs.x_m.is_finite() && itrs.y_m.is_finite() && itrs.z_m.is_finite());
        let back = itrs_to_geodetic(itrs).expect("finite ITRS");
        assert!(back.lon_rad.is_finite() && back.lat_rad.is_finite() && back.height_m.is_finite());
    }

    for (x, y, z) in [
        (6_378_137.0, 0.0, 0.0),
        (0.0, 0.0, 6_356_752.314_245_179),
        (0.0, 0.0, -6_356_752.314_245_179),
        (1e-300, 1e-300, 0.0),
        (1.0e9, 1.0e9, 1.0e9),
    ] {
        let g = itrs_to_geodetic(ItrsMeters {
            x_m: x,
            y_m: y,
            z_m: z,
        })
        .expect("finite ITRS");
        assert!(g.lon_rad.is_finite() && g.lat_rad.is_finite() && g.height_m.is_finite());
        assert!(g.lat_rad.abs() <= FRAC_PI_2);
    }

    // Longitude reduction modulo 2*pi matches the corresponding angle.
    let base = geodetic_to_itrs(GeodeticWgs84 {
        lon_rad: 0.5,
        lat_rad: 0.25,
        height_m: 100.0,
    })
    .expect("valid");
    let wrapped = geodetic_to_itrs(GeodeticWgs84 {
        lon_rad: 0.5 + 1000.0 * TAU,
        lat_rad: 0.25,
        height_m: 100.0,
    })
    .expect("valid wrapped");
    // The 1000*TAU argument is rounded at ~1e-12 rad, i.e. ~1e-5 m at Earth radius.
    assert!((base.x_m - wrapped.x_m).abs() < 1e-4);
    assert!((base.y_m - wrapped.y_m).abs() < 1e-4);
    assert!((base.z_m - wrapped.z_m).abs() < 1e-9);
}

#[cfg(feature = "iau2000a")]
fn numeric_matrix_derivative(plus: Mat3, minus: Mat3, h: f64) -> Mat3 {
    let p = plus.rows();
    let m = minus.rows();
    let mut rows = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            rows[i][j] = (p[i][j] - m[i][j]) / (2.0 * h);
        }
    }
    Mat3::new(rows)
}

#[cfg(feature = "iau2000a")]
#[test]
fn pnm_2000a_rates_and_nutation_derivatives_match_finite_difference() {
    let h = 1e-3;
    let dates = [
        2_451_545.0 - 36_525.0, // ~1900
        2_451_545.0,            // J2000
        2_451_545.0 + 18_262.0, // ~2050
        2_451_545.0 + 36_525.0, // ~2100
    ];
    for jd in dates {
        let epoch = tt(jd, 0.0);
        let plus = tt(jd, h);
        let minus = tt(jd, -h);

        let base = pnm(epoch, PnModel::Iau2006_2000A).expect("2000A model");
        let forward = pnm(plus, PnModel::Iau2006_2000A).expect("2000A model");
        let backward = pnm(minus, PnModel::Iau2006_2000A).expect("2000A model");
        assert!(base.matrix.is_orthonormal(1e-13));
        assert!((base.matrix.det() - 1.0).abs() < 1e-13);
        let numeric = numeric_matrix_derivative(forward.matrix, backward.matrix, h);
        let diff = max_abs_matrix_diff(numeric, base.rate);
        assert!(
            diff < 1e-10,
            "pnm06a rate at {jd}: diff={diff:.3e} numeric={:?} analytic={:?}",
            numeric.rows(),
            base.rate.rows()
        );

        let nut_a = nut00a(epoch);
        let nut_a_plus = nut00a(plus);
        let nut_a_minus = nut00a(minus);
        let numeric_dpsi = (nut_a_plus.dpsi - nut_a_minus.dpsi) / (2.0 * h);
        let numeric_deps = (nut_a_plus.deps - nut_a_minus.deps) / (2.0 * h);
        assert!(
            (numeric_dpsi - nut_a.dpsi_d).abs() < 1e-10,
            "nut00a dpsi rate at {jd}: numeric={numeric_dpsi:.3e} analytic={:.3e}",
            nut_a.dpsi_d
        );
        assert!(
            (numeric_deps - nut_a.deps_d).abs() < 1e-10,
            "nut00a deps rate at {jd}: numeric={numeric_deps:.3e} analytic={:.3e}",
            nut_a.deps_d
        );

        let nut_06a = nut06a(epoch);
        let nut_06a_plus = nut06a(plus);
        let nut_06a_minus = nut06a(minus);
        let numeric_dpsi = (nut_06a_plus.dpsi - nut_06a_minus.dpsi) / (2.0 * h);
        let numeric_deps = (nut_06a_plus.deps - nut_06a_minus.deps) / (2.0 * h);
        assert!(
            (numeric_dpsi - nut_06a.dpsi_d).abs() < 1e-10,
            "nut06a dpsi rate at {jd}: numeric={numeric_dpsi:.3e} analytic={:.3e}",
            nut_06a.dpsi_d
        );
        assert!(
            (numeric_deps - nut_06a.deps_d).abs() < 1e-10,
            "nut06a deps rate at {jd}: numeric={numeric_deps:.3e} analytic={:.3e}",
            nut_06a.deps_d
        );

        let true_equator =
            icrs_to_true_equator_of_date(epoch, PnModel::Iau2006_2000A).expect("2000A model");
        assert!(max_abs_matrix_diff(true_equator.matrix(), base.matrix) < 1e-15);
    }
}

#[cfg(feature = "iau2000a")]
#[test]
fn q_and_itrs_rates_2000a_match_finite_difference() {
    let h = 1e-3;
    let orient = EarthOrientation {
        xp: 2.550_602_38e-7,
        yp: 1.860_359_247e-6,
        dx: 0.0,
        dy: 0.0,
    };
    let dates = [
        2_451_545.0 - 36_525.0, // ~1900
        2_451_545.0,            // J2000
        2_451_545.0 + 18_262.0, // ~2050
        2_451_545.0 + 36_525.0, // ~2100
    ];
    for jd in dates {
        let epoch = tt(jd, 0.0);
        let plus_tt = tt(jd, h);
        let minus_tt = tt(jd, -h);

        let q = gcrs_to_cirs(epoch, PnModel::Iau2006_2000A, orient).expect("2000A model");
        assert!(q.matrix().is_orthonormal(1e-12));
        assert!((q.matrix().det() - 1.0).abs() < 1e-12);
        let epoch_rows = pnm(epoch, PnModel::Iau2006_2000A)
            .expect("2000A model")
            .matrix
            .rows();
        let s_epoch = s06(epoch, epoch_rows[2][0], epoch_rows[2][1]);
        let plus_rows = pnm(plus_tt, PnModel::Iau2006_2000A)
            .expect("2000A model")
            .matrix
            .rows();
        let minus_rows = pnm(minus_tt, PnModel::Iau2006_2000A)
            .expect("2000A model")
            .matrix
            .rows();
        let q_plus = c2ixys(plus_rows[2][0], plus_rows[2][1], s_epoch)
            .expect("valid CIP")
            .matrix;
        let q_minus = c2ixys(minus_rows[2][0], minus_rows[2][1], s_epoch)
            .expect("valid CIP")
            .matrix;
        let numeric_q_rate = numeric_matrix_derivative(q_plus, q_minus, h);
        let diff = max_abs_matrix_diff(numeric_q_rate, q.rate());
        assert!(diff < 1e-10, "q rate 2000A at {jd}: diff={diff:.3e}");

        let h_itrs = 1e-5;
        let epoch_itrs = tt(jd, 0.0);
        let epoch_ut1 = ut1(jd, 0.0);
        let t = gcrs_to_itrs(epoch_itrs, epoch_ut1, orient, PnModel::Iau2006_2000A)
            .expect("2000A model");
        assert!(t.matrix().is_orthonormal(1e-12));
        assert!((t.matrix().det() - 1.0).abs() < 1e-12);
        let t_plus = gcrs_to_itrs(
            tt(jd, h_itrs),
            ut1(jd, h_itrs),
            orient,
            PnModel::Iau2006_2000A,
        )
        .expect("2000A model");
        let t_minus = gcrs_to_itrs(
            tt(jd, -h_itrs),
            ut1(jd, -h_itrs),
            orient,
            PnModel::Iau2006_2000A,
        )
        .expect("2000A model");
        let numeric_t_rate = numeric_matrix_derivative(t_plus.matrix(), t_minus.matrix(), h_itrs);
        let diff = max_abs_matrix_diff(numeric_t_rate, t.rate());
        assert!(diff < 1e-7, "itrs rate 2000A at {jd}: diff={diff:.3e}");

        let gst = gast06(epoch, epoch_ut1, PnModel::Iau2006_2000A).expect("2000A model");
        assert!((0.0..TAU).contains(&gst));
    }
}
