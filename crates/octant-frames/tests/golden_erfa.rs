//! Golden-vector tests against ERFA v2.0.1 (`t_erfa_c.c`) and documented
//! ERFA compositions.
//!
//! Values are copied from section 5.1 of `docs/design/time-frames.md`
//! (ERFA v2.0.1, tag `v2.0.1`, commit
//! `9915ba38c9365f8b0738269b8c2ac1fdd5f8dee3`). Composite values were
//! produced once with an out-of-tree harness linking ERFA v2.0.1.

// The golden vectors are quoted verbatim from ERFA and the design table;
// keeping their exact decimal spelling matters more than shortening them.
#![allow(clippy::excessive_precision)]

use octant_frames::{
    EarthOrientation, GeodeticWgs84, ItrsMeters, Mat3, Nutation, PnModel, c2ixys,
    ecliptic_j2000_to_equator_j2000, ecliptic_j2000_to_icrs, equator_j2000_to_ecliptic_j2000,
    era00, fw2m, gast06, gcrs_to_cirs, gcrs_to_itrs, geodetic_to_itrs, gmst06,
    icrs_to_ecliptic_j2000, icrs_to_equator_j2000, itrs_to_gcrs, itrs_to_geodetic, nut00b, obl06,
    observer_gcrs, pfw06, pnm, pom00, precession_bias, s06, sp00,
};
#[cfg(not(feature = "iau2000a"))]
use octant_frames::{FrameError, icrs_to_true_equator_of_date};
#[cfg(feature = "iau2000a")]
use octant_frames::{nut00a, nut06a};
use octant_time::{Epoch, Tt, Ut1};

fn tt(date1: f64, date2: f64) -> Epoch<Tt> {
    Epoch::<Tt>::from_jd_parts(date1, date2).expect("finite TT epoch")
}

fn ut1(date1: f64, date2: f64) -> Epoch<Ut1> {
    Epoch::<Ut1>::from_jd_parts(date1, date2).expect("finite UT1 epoch")
}

fn assert_close(actual: f64, expected: f64, tolerance: f64, label: &str) {
    assert!(
        (actual - expected).abs() <= tolerance,
        "{label}: actual={actual:.17e} expected={expected:.17e} diff={:.3e} tol={tolerance:.1e}",
        (actual - expected).abs()
    );
}

fn assert_matrix(
    actual: Mat3,
    expected: [[f64; 3]; 3],
    diagonal_tolerance: f64,
    off_diagonal_tolerance: f64,
    label: &str,
) {
    let rows = actual.rows();
    for (i, row) in rows.iter().enumerate() {
        for (j, &value) in row.iter().enumerate() {
            let tolerance = if i == j {
                diagonal_tolerance
            } else {
                off_diagonal_tolerance
            };
            assert_close(
                value,
                expected[i][j],
                tolerance,
                &format!("{label}[{i}][{j}]"),
            );
        }
    }
}

#[test]
fn golden_era00() {
    // t_erfa_c:t_era00, UT1 = (2400000.5, 54388.0).
    let value = era00(ut1(2_400_000.5, 54_388.0));
    assert_close(value, 0.402_283_724_002_815_8, 1e-12, "era00");
}

#[test]
fn golden_gmst06_and_gast06() {
    // t_erfa_c:t_gmst06 and ERFA composition Pfw06+Nut00b+S06+Eors.
    let tt_epoch = tt(2_400_000.5, 53_736.0);
    let ut1_epoch = ut1(2_400_000.5, 53_736.0);
    assert_close(
        gmst06(ut1_epoch, tt_epoch),
        1.754_174_971_870_091_2,
        1e-12,
        "gmst06",
    );
    let gast = gast06(tt_epoch, ut1_epoch, PnModel::Iau2006_2000B).expect("MVP model");
    assert_close(gast, 1.754_166_136_170_092_6, 2e-12, "gast06");
    assert!((0.0..core::f64::consts::TAU).contains(&gast));
}

#[test]
fn golden_obl06() {
    // t_erfa_c:t_obl06, TT = (2400000.5, 54388.0).
    assert_close(
        obl06(tt(2_400_000.5, 54_388.0)),
        0.409_074_922_938_725_8,
        1e-14,
        "obl06",
    );
}

#[test]
fn golden_pfw06() {
    // t_erfa_c:t_pfw06, TT = (2400000.5, 50123.9999).
    let fw = pfw06(tt(2_400_000.5, 50_123.999_9));
    assert_close(fw.gamb, -0.224_338_767_099_799_57e-5, 1e-14, "pfw06 gamb");
    assert_close(fw.phib, 0.409_101_460_239_131_3, 1e-12, "pfw06 phib");
    assert_close(fw.psib, -0.950_195_417_801_303_2e-3, 1e-12, "pfw06 psib");
    assert_close(fw.epsa, 0.409_101_431_658_736_75, 1e-12, "pfw06 epsa");
}

#[test]
fn golden_nut00b() {
    // t_erfa_c:t_nut00b, TT = (2400000.5, 53736.0).
    let nut = nut00b(tt(2_400_000.5, 53_736.0));
    assert_close(nut.dpsi, -0.963_255_229_114_836_3e-5, 1e-13, "nut00b dpsi");
    assert_close(nut.deps, 0.406_319_710_662_115_94e-4, 1e-13, "nut00b deps");
}

#[test]
fn golden_pmat06() {
    // t_erfa_c:t_pmat06, TT = (2400000.5, 50123.9999).
    let matrix = precession_bias(tt(2_400_000.5, 50_123.999_9)).matrix;
    assert_matrix(
        matrix,
        [
            [
                0.999_999_550_517_600_7,
                0.869_540_461_734_820_8e-3,
                0.377_973_520_186_558_9e-3,
            ],
            [
                -0.869_540_472_377_203_1e-3,
                0.999_999_621_949_602_7,
                -0.136_175_249_708_027_0e-6,
            ],
            [
                -0.377_973_495_703_408_95e-3,
                -0.192_488_084_789_445_7e-6,
                0.999_999_928_567_997_2,
            ],
        ],
        1e-12,
        1e-14,
        "pmat06",
    );
}

#[test]
fn golden_pnm_p03_2000b() {
    // ERFA v2.0.1 composition: Pfw06 + Nut00b + Fw2m, TT = (2400000.5,
    // 50123.9999). This is intentionally not eraPnm00b (which uses Bp00).
    let epoch = tt(2_400_000.5, 50_123.999_9);
    let npb = pnm(epoch, PnModel::Iau2006_2000B).expect("MVP model");
    let rows = npb.matrix.rows();
    let x = rows[2][0];
    let y = rows[2][1];
    assert_close(x, -0.363_934_493_185_265_9e-3, 1e-12, "pnm x");
    assert_close(y, -0.416_329_421_080_163_8e-4, 1e-12, "pnm y");
    assert_close(
        s06(epoch, x, y),
        -0.370_670_415_308_218_14e-8,
        1e-15,
        "pnm s06",
    );
    assert_matrix(
        npb.matrix,
        [
            [
                0.999_999_583_277_709_3,
                0.837_239_996_953_919_96e-3,
                0.363_969_222_708_964_18e-3,
            ],
            [
                -0.837_255_093_892_387_9e-3,
                0.999_999_648_647_881_1,
                4.132_822_424_463_000_7e-5,
            ],
            [
                -0.363_934_493_185_265_9e-3,
                -4.163_294_210_801_638e-5,
                0.999_999_932_909_189_2,
            ],
        ],
        1e-12,
        1e-12,
        "pnm",
    );
}

#[test]
fn golden_pom00() {
    // t_erfa_c:t_pom00.
    let xp = 2.550_602_38e-7;
    let yp = 1.860_359_247e-6;
    let sp = -0.136_717_458_072_889_146_0e-10;
    let matrix = pom00(xp, yp, sp).matrix;
    let rows = matrix.rows();
    assert_close(rows[0][0], 0.999_999_999_999_967_5, 1e-12, "pom00[0][0]");
    assert_close(
        rows[0][1],
        -0.136_717_458_072_884_7e-10,
        1e-16,
        "pom00[0][1]",
    );
    assert_close(rows[0][2], 0.255_060_237_999_997_2e-6, 1e-16, "pom00[0][2]");
    assert_close(rows[1][1], 0.999_999_999_998_269_5, 1e-12, "pom00[1][1]");
    assert_close(
        rows[1][2],
        -0.186_035_924_699_886_6e-5,
        1e-16,
        "pom00[1][2]",
    );
    assert_close(rows[2][2], 0.999_999_999_998_237, 1e-12, "pom00[2][2]");
    assert!(matrix.is_orthonormal(1e-15));
    assert_close(matrix.det(), 1.0, 1e-15, "pom00 det");
}

#[test]
fn golden_c2ixys_composition() {
    // ERFA v2.0.1 composition: Pfw06 + Nut00b + Fw2m + Bpn2xy + S06 +
    // C2ixys at TT = (2400000.5, 53736.0).
    let epoch = tt(2_400_000.5, 53_736.0);
    let npb = pnm(epoch, PnModel::Iau2006_2000B).expect("MVP model");
    let rows = npb.matrix.rows();
    let x = rows[2][0];
    let y = rows[2][1];
    let s = s06(epoch, x, y);
    let q = c2ixys(x, y, s).expect("valid CIP coordinates");
    assert_matrix(
        q.matrix,
        [
            [
                0.999_999_832_304_094_1,
                5.581_121_259_590_205e-10,
                -0.579_130_195_722_643_6e-3,
            ],
            [
                -2.384_226_624_463_359_2e-8,
                0.999_999_999_191_763_3,
                -4.020_538_089_656_819e-5,
            ],
            [
                0.579_130_195_232_130_2e-3,
                4.020_538_796_206_674e-5,
                0.999_999_831_495_857_7,
            ],
        ],
        1e-12,
        1e-12,
        "c2ixys",
    );
    assert_eq!(q.rate.rows(), [[0.0; 3]; 3]);
}

#[test]
fn golden_gcrs_to_itrs() {
    // ERFA v2.0.1 composition: Pfw06 + Nut00b + Fw2m + Bpn2xy + S06 +
    // C2ixys + Era00 + Sp00 + Pom00 + C2tcio at TT = UT1 =
    // (2400000.5, 53736.0).
    let epoch_tt = tt(2_400_000.5, 53_736.0);
    let epoch_ut1 = ut1(2_400_000.5, 53_736.0);
    let orient = EarthOrientation {
        xp: 2.550_602_38e-7,
        yp: 1.860_359_247e-6,
        dx: 0.0,
        dy: 0.0,
    };
    let transform =
        gcrs_to_itrs(epoch_tt, epoch_ut1, orient, PnModel::Iau2006_2000B).expect("MVP model");
    assert_matrix(
        transform.matrix(),
        [
            [
                -0.181_033_212_830_393_64,
                0.983_476_980_693_876,
                6.555_579_761_382_982e-5,
            ],
            [
                -0.983_476_813_414_040_8,
                -0.181_033_220_364_911_7,
                0.574_979_367_456_946_7e-3,
            ],
            [
                0.577_346_749_423_454_8e-3,
                3.961_775_526_385_343_5e-5,
                0.999_999_832_550_568_1,
            ],
        ],
        2e-12,
        2e-12,
        "gcrs_to_itrs",
    );

    let inverse =
        itrs_to_gcrs(epoch_tt, epoch_ut1, orient, PnModel::Iau2006_2000B).expect("MVP model");
    let identity = transform.then(&inverse).matrix();
    assert_matrix(
        identity,
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        1e-14,
        1e-14,
        "gcrs_to_itrs inverse",
    );
}

#[test]
fn golden_geodetic_wgs84() {
    // t_erfa_c:t_gc2gd / t_gd2gc with WGS84.
    let itrs = ItrsMeters {
        x_m: 2.0e6,
        y_m: 3.0e6,
        z_m: 5.244e6,
    };
    let geodetic = itrs_to_geodetic(itrs).expect("valid WGS84 position");
    assert_close(geodetic.lon_rad, 0.982_793_723_247_329, 1e-14, "gc2gd lon");
    assert_close(
        geodetic.lat_rad,
        0.971_601_848_190_754_6,
        1e-14,
        "gc2gd lat",
    );
    assert_close(
        geodetic.height_m,
        331.417_246_142_605_99,
        1e-8,
        "gc2gd height",
    );

    let back = geodetic_to_itrs(GeodeticWgs84 {
        lon_rad: 0.982_793_723_247_329,
        lat_rad: 0.971_601_848_190_754_6,
        height_m: 331.417_246_142_605_99,
    })
    .expect("valid geodetic coordinates");
    assert_close(back.x_m, 2.0e6, 1e-6, "gd2gc x");
    assert_close(back.y_m, 3.0e6, 1e-6, "gd2gc y");
    assert_close(back.z_m, 5.244e6, 1e-6, "gd2gc z");
}

#[test]
fn golden_fw2m_matches_precession_bias() {
    let epoch = tt(2_400_000.5, 50_123.999_9);
    let fw = pfw06(epoch);
    let from_fw = fw2m(&fw, &Nutation::ZERO);
    let from_pmat = precession_bias(epoch);
    assert_matrix(
        from_fw.matrix,
        from_pmat.matrix.rows(),
        1e-15,
        1e-15,
        "fw2m vs precession_bias",
    );
}

#[test]
fn golden_sp00_sign() {
    // Independent decimal evaluation of ERA's definition
    // s' = -47e-6 * t * (pi / 648000) rad, t = (JD_TT - 2451545) / 36525.
    // Past J2000 (t < 0) gives positive s', future dates negative s'.
    assert_close(
        sp00(tt(2_400_000.5, 50_123.999_9)),
        8.861_837_228_576_849e-12,
        1e-20,
        "sp00 past",
    );
    assert_close(
        sp00(tt(2_460_000.5, 0.0)),
        -5.274_991_862_812_293e-11,
        1e-20,
        "sp00 future",
    );
    // ERFA t_erfa_c:t_sp00 date: TT = (2400000.5, 53736.0), t = 0.06.
    assert_close(
        sp00(tt(2_400_000.5, 53_736.0)),
        -1.367_174_580_728_891_5e-11,
        1e-20,
        "sp00 53736",
    );
    assert!(sp00(tt(2_400_000.5, 50_123.999_9)) > 0.0);
    assert!(sp00(tt(2_460_000.5, 0.0)) < 0.0);
}

#[cfg(not(feature = "iau2000a"))]
#[test]
fn golden_model_2000a_is_unavailable() {
    let epoch = tt(2_400_000.5, 53_736.0);
    let epoch_ut1 = ut1(2_400_000.5, 53_736.0);
    assert_eq!(
        pnm(epoch, PnModel::Iau2006_2000A),
        Err(FrameError::ModelUnavailable)
    );
    assert_eq!(
        gast06(epoch, epoch_ut1, PnModel::Iau2006_2000A),
        Err(FrameError::ModelUnavailable)
    );
    assert_eq!(
        gcrs_to_itrs(
            epoch,
            epoch_ut1,
            EarthOrientation::default(),
            PnModel::Iau2006_2000A
        ),
        Err(FrameError::ModelUnavailable)
    );
    assert_eq!(
        gcrs_to_cirs(epoch, PnModel::Iau2006_2000A, EarthOrientation::default()),
        Err(FrameError::ModelUnavailable)
    );
    assert_eq!(
        icrs_to_true_equator_of_date(epoch, PnModel::Iau2006_2000A),
        Err(FrameError::ModelUnavailable)
    );
    assert_eq!(
        observer_gcrs(
            GeodeticWgs84 {
                lon_rad: 0.0,
                lat_rad: 0.0,
                height_m: 0.0,
            },
            epoch,
            epoch_ut1,
            EarthOrientation::default(),
            PnModel::Iau2006_2000A
        ),
        Err(FrameError::ModelUnavailable)
    );
}

#[test]
fn golden_ecliptic_rotation_is_inverse_pair() {
    // EPS0_J2000 = 84381.406" = 0.4090926006005829 rad (IAU 2006).
    // Independent geometry: Rx(+eps) with externally computed sin/cos.
    const SIN_EPS0: f64 = 0.397_776_969_112_606;
    const COS_EPS0: f64 = 0.917_482_143_065_241_8;
    let equator_to_ecliptic = equator_j2000_to_ecliptic_j2000();
    assert_matrix(
        equator_to_ecliptic.matrix(),
        [
            [1.0, 0.0, 0.0],
            [0.0, COS_EPS0, SIN_EPS0],
            [0.0, -SIN_EPS0, COS_EPS0],
        ],
        1e-15,
        1e-15,
        "Rx(EPS0)",
    );
    let mapped = equator_to_ecliptic.apply_position([0.0, 0.0, 1.0]);
    assert_close(mapped[0], 0.0, 1e-15, "Rx eps z->x");
    assert_close(mapped[1], SIN_EPS0, 1e-15, "Rx eps z->sin");
    assert_close(mapped[2], COS_EPS0, 1e-15, "Rx eps z->cos");

    // ICRS -> ecliptic is Rx(eps) * B with B = ICRS -> equator J2000,
    // and the reverse functions are the explicit transposes (not just a call
    // to the same inverse helper).
    let forward = icrs_to_ecliptic_j2000();
    let expected = equator_to_ecliptic
        .matrix()
        .mul(icrs_to_equator_j2000().matrix());
    assert_matrix(forward.matrix(), expected.rows(), 1e-15, 1e-15, "Rx*B");
    assert_matrix(
        ecliptic_j2000_to_equator_j2000().matrix(),
        equator_to_ecliptic.matrix().transpose().rows(),
        1e-15,
        1e-15,
        "ecliptic/equator transpose",
    );
    assert_matrix(
        ecliptic_j2000_to_icrs().matrix(),
        forward.matrix().transpose().rows(),
        1e-15,
        1e-15,
        "ecliptic/icrs transpose",
    );
    let identity = forward.then(&ecliptic_j2000_to_icrs()).matrix();
    assert_matrix(
        identity,
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        1e-15,
        1e-15,
        "ecliptic roundtrip",
    );
}

#[test]
fn golden_observer_gcrs_equator() {
    // Fixed observer at the WGS84 equator: the GCRS velocity is dominated by
    // Earth rotation, ~465.1 m/s (independent two-sided derivative of the
    // position returned by observer_gcrs also checks the reported velocity).
    let site = GeodeticWgs84 {
        lon_rad: 0.0,
        lat_rad: 0.0,
        height_m: 0.0,
    };
    let tt0 = tt(2_451_545.0, 0.0);
    let ut1_0 = ut1(2_451_545.0, 0.0);
    let orient = EarthOrientation::default();
    let model = PnModel::Iau2006_2000B;
    let obs = observer_gcrs(site, tt0, ut1_0, orient, model).expect("MVP model");
    assert!(obs.position_m.iter().all(|v| v.is_finite()));
    assert!(obs.velocity_m_per_s.iter().all(|v| v.is_finite()));

    let speed = (obs.velocity_m_per_s[0] * obs.velocity_m_per_s[0]
        + obs.velocity_m_per_s[1] * obs.velocity_m_per_s[1]
        + obs.velocity_m_per_s[2] * obs.velocity_m_per_s[2])
        .sqrt();
    let expected_speed =
        6_378_137.0 * (core::f64::consts::TAU * 1.002_737_811_911_354_6) / 86_400.0;
    assert!(
        (speed - expected_speed).abs() < 1e-3,
        "equator speed {speed} m/s vs {expected_speed} m/s"
    );
    assert!(
        speed > 464.0 && speed < 466.0,
        "equator speed {speed} m/s unexpected"
    );
    let radius = (obs.position_m[0] * obs.position_m[0]
        + obs.position_m[1] * obs.position_m[1]
        + obs.position_m[2] * obs.position_m[2])
        .sqrt();
    assert!((radius - 6_378_137.0).abs() < 1e-6, "radius {radius} m");

    // Independent numerical derivative in seconds of the GCRS position.
    let h_days = 1.0e-4;
    let plus = observer_gcrs(
        site,
        tt(2_451_545.0, h_days),
        ut1(2_451_545.0, h_days),
        orient,
        model,
    )
    .expect("MVP model");
    let minus = observer_gcrs(
        site,
        tt(2_451_545.0, -h_days),
        ut1(2_451_545.0, -h_days),
        orient,
        model,
    )
    .expect("MVP model");
    let denom = 2.0 * h_days * 86_400.0;
    for k in 0..3 {
        let numeric = (plus.position_m[k] - minus.position_m[k]) / denom;
        assert!(
            (numeric - obs.velocity_m_per_s[k]).abs() < 1e-3,
            "observer velocity[{k}] numeric={numeric:.9} analytic={:.9}",
            obs.velocity_m_per_s[k]
        );
    }
}

#[test]
fn golden_cirs_rotation_is_orthonormal() {
    let epoch = tt(2_400_000.5, 53_736.0);
    let transform = gcrs_to_cirs(epoch, PnModel::Iau2006_2000B, EarthOrientation::default())
        .expect("MVP model");
    let matrix = transform.matrix();
    assert!(matrix.is_orthonormal(1e-14));
    assert_close(matrix.det(), 1.0, 1e-14, "c2i det");
}

#[cfg(feature = "iau2000a")]
#[test]
fn golden_nut00a_and_nut06a_erfa_vectors() {
    // t_erfa_c:t_nut00a, TT = (2400000.5, 53736.0).
    let epoch = tt(2_400_000.5, 53_736.0);
    let nut_a = nut00a(epoch);
    assert_close(
        nut_a.dpsi,
        -0.963_090_910_711_551_8e-5,
        1e-13,
        "nut00a dpsi",
    );
    assert_close(nut_a.deps, 0.406_323_917_400_167_9e-4, 1e-13, "nut00a deps");

    // t_erfa_c:t_nut06a, TT = (2400000.5, 53736.0).
    let nut_06a = nut06a(epoch);
    assert_close(
        nut_06a.dpsi,
        -0.963_091_202_582_030_9e-5,
        1e-13,
        "nut06a dpsi",
    );
    assert_close(nut_06a.deps, 0.406_323_849_688_725e-4, 1e-13, "nut06a deps");
}

#[cfg(feature = "iau2000a")]
#[test]
fn golden_pnm06a_erfa_vector() {
    // t_erfa_c:t_pnm06a, TT = (2400000.5, 50123.9999).
    let npb = pnm(tt(2_400_000.5, 50_123.999_9), PnModel::Iau2006_2000A)
        .expect("2000A feature is enabled");
    assert_matrix(
        npb.matrix,
        [
            [
                0.999_999_583_279_420_5,
                0.837_238_277_263_096_2e-3,
                0.363_968_477_114_062_3e-3,
            ],
            [
                -0.837_253_374_474_368_4e-3,
                0.999_999_648_649_286_2,
                4.132_905_944_611_019_5e-5,
            ],
            [
                -0.363_933_746_962_946_5e-3,
                -4.163_377_605_910_664e-5,
                0.999_999_932_909_426,
            ],
        ],
        1e-12,
        1e-14,
        "pnm06a",
    );
}

#[cfg(feature = "iau2000a")]
#[test]
fn golden_c2i06a_xys06a_and_gst06a_erfa_vectors() {
    // t_erfa_c:t_c2i06a / t_xys06a, TT = (2400000.5, 53736.0).
    let epoch = tt(2_400_000.5, 53_736.0);
    let npb = pnm(epoch, PnModel::Iau2006_2000A).expect("2000A feature is enabled");
    let rows = npb.matrix.rows();
    let x = rows[2][0];
    let y = rows[2][1];
    let s = s06(epoch, x, y);
    assert_close(x, 0.579_130_848_283_529_3e-3, 1e-14, "xys06a x");
    assert_close(y, 0.402_058_009_945_402e-4, 1e-15, "xys06a y");
    assert_close(s, -0.122_003_229_416_457_99e-7, 1e-18, "xys06a s");

    let q = gcrs_to_cirs(epoch, PnModel::Iau2006_2000A, EarthOrientation::default())
        .expect("valid CIP coordinates");
    assert_matrix(
        q.matrix(),
        [
            [
                0.999_999_832_303_715_9,
                5.581_121_329_587_614e-10,
                -0.579_130_848_774_052_9e-3,
            ],
            [
                -2.384_253_169_452_306_6e-8,
                0.999_999_999_191_746_8,
                -4.020_579_392_895_682_6e-5,
            ],
            [
                0.579_130_848_283_529_3e-3,
                4.020_580_099_454_020_3e-5,
                0.999_999_831_495_462_9,
            ],
        ],
        1e-12,
        1e-12,
        "c2i06a",
    );

    // t_erfa_c:t_gst06a, UT1 = TT = (2400000.5, 53736.0).
    let epoch_ut1 = ut1(2_400_000.5, 53_736.0);
    let gst = gast06(epoch, epoch_ut1, PnModel::Iau2006_2000A).expect("2000A feature is enabled");
    assert_close(gst, 1.754_166_137_675_019_2, 1e-12, "gast06a");
    assert!((0.0..core::f64::consts::TAU).contains(&gst));
}

#[cfg(feature = "iau2000a")]
#[test]
fn golden_2000a_multiple_dates_erfa_harness() {
    // ERFA v2.0.1 harness (out-of-tree): eraNut00a, eraNut06a, eraPnm06a,
    // eraC2i06a and eraGst06a compiled from tag v2.0.1, commit
    // 9915ba38c9365f8b0738269b8c2ac1fdd5f8dee3. Each row is
    // (date1, date2, nut00a dpsi, nut00a deps, nut06a dpsi, nut06a deps,
    //  eraGst06a).
    let rows = [
        (
            2_400_000.5,
            50_123.999_9,
            3.520_755_592_667_903e-5,
            -4.145_324_979_670_886_2e-5,
            3.520_757_626_665_954e-5,
            -4.145_325_427_433_736_9e-5,
            2.448_946_420_340_903_7,
        ),
        (
            2_400_000.5,
            53_736.0,
            -9.630_909_107_116_424e-6,
            4.063_239_174_001_664_6e-5,
            -9.630_912_025_821_214e-6,
            4.063_238_496_887_236e-5,
            1.754_166_137_675_015_5,
        ),
        (
            2_415_020.5,
            0.0,
            8.452_064_896_299_1e-5,
            -1.110_296_065_847_368_2e-5,
            8.452_092_340_677_673e-5,
            -1.110_299_149_541_447_4e-5,
            1.748_615_664_357_335_6,
        ),
        (
            2_451_545.0,
            0.0,
            -6.754_422_426_417_298e-5,
            -2.797_083_119_237_413_7e-5,
            -6.754_425_598_969_512e-5,
            -2.797_083_119_237_413_7e-5,
            4.894_899_322_716_232,
        ),
        (
            2_469_807.5,
            0.0,
            7.355_346_965_280_617e-5,
            -2.583_921_583_470_474_4e-5,
            7.355_340_205_716_755e-5,
            -2.583_917_995_178_571_6e-5,
            1.760_157_109_751_844_7,
        ),
        (
            2_488_070.5,
            0.0,
            1.573_589_816_057_606_8e-5,
            4.169_525_607_629_228e-5,
            1.573_586_184_624_559_6e-5,
            4.169_514_027_030_278e-5,
            1.775_429_842_386_805_3,
        ),
    ];
    for (date1, date2, a_psi, a_eps, a6_psi, a6_eps, gst_expected) in rows {
        let epoch_tt = tt(date1, date2);
        let epoch_ut1 = ut1(date1, date2);
        let a = nut00a(epoch_tt);
        let a6 = nut06a(epoch_tt);
        assert_close(a.dpsi, a_psi, 1e-13, "nut00a dpsi");
        assert_close(a.deps, a_eps, 1e-13, "nut00a deps");
        assert_close(a6.dpsi, a6_psi, 1e-13, "nut06a dpsi");
        assert_close(a6.deps, a6_eps, 1e-13, "nut06a deps");
        let gst = gast06(epoch_tt, epoch_ut1, PnModel::Iau2006_2000A).expect("2000A model");
        assert_close(gst, gst_expected, 1e-12, "gst06a");
    }

    // Matrix goldens at the same harness dates. Values in the order returned
    // by eraPnm06a and eraC2i06a.
    let matrix_rows: [([f64; 2], [[f64; 3]; 3]); 6] = [
        (
            [2_400_000.5, 50_123.999_9],
            [
                [
                    0.999_999_583_279_420_5,
                    0.837_238_277_263_095_3e-3,
                    0.363_968_477_114_062e-3,
                ],
                [
                    -0.837_253_374_474_367_6e-3,
                    0.999_999_648_649_286_1,
                    4.132_905_944_614_906_3e-5,
                ],
                [
                    -0.363_933_746_962_946_1e-3,
                    -4.163_377_605_925_778e-5,
                    0.999_999_932_909_426,
                ],
            ],
        ),
        (
            [2_400_000.5, 53_736.0],
            [
                [
                    0.999_998_944_048_067,
                    -1.332_881_418_091_915_4e-3,
                    -0.579_076_744_761_204e-3,
                ],
                [
                    1.332_857_911_250_988_5e-3,
                    0.999_999_110_904_914_1,
                    -4.097_767_128_552_476_4e-5,
                ],
                [
                    0.579_130_848_283_529_1e-3,
                    4.020_580_099_467_485_6e-5,
                    0.999_999_831_495_462_9,
                ],
            ],
        ),
        (
            [2_415_020.5, 0.0],
            [
                [
                    0.999_705_011_098_78,
                    0.022_273_532_494_777_9,
                    0.009_684_035_016_074_562,
                ],
                [
                    -0.022_273_639_304_269_954,
                    0.999_751_907_032_437,
                    -9.683_568_018_814_537e-5,
                ],
                [
                    -0.009_683_789_347_758_761,
                    -1.188_915_882_207_042_3e-4,
                    0.999_953_103_944_709_2,
                ],
            ],
        ),
        (
            [2_451_545.0, 0.0],
            [
                [
                    0.999_999_997_721_102_9,
                    6.189_986_411_237_772e-5,
                    2.694_811_359_642_464e-5,
                ],
                [
                    -6.190_061_874_003_901e-5,
                    0.999_999_997_692_071_3,
                    2.800_305_312_367_079_6e-5,
                ],
                [
                    -2.694_638_014_904_722e-5,
                    -2.800_472_116_476_493_4e-5,
                    0.999_999_999_244_814_1,
                ],
            ],
        ),
        (
            [2_469_807.5, 0.0],
            [
                [
                    0.999_924_784_899_527_5,
                    -0.011_249_154_648_494_084,
                    -0.004_886_825_485_713_241,
                ],
                [
                    0.011_249_281_372_820_162,
                    0.999_936_724_831_215,
                    -1.555_067_511_815_888_5e-6,
                ],
                [
                    0.004_886_533_764_200_739,
                    -5.341_832_436_145_388_4e-5,
                    0.999_988_059_395_838,
                ],
            ],
        ),
        (
            [2_488_070.5, 0.0],
            [
                [
                    0.999_702_291_803_211_8,
                    -0.022_379_724_970_582_028,
                    -0.009_719_859_754_499_972,
                ],
                [
                    0.022_379_321_045_176_547,
                    0.999_749_540_329_772_9,
                    -1.503_328_463_772_768_4e-4,
                ],
                [
                    0.009_720_789_729_387_174,
                    -6.723_577_090_339_55e-5,
                    0.999_952_749_746_901,
                ],
            ],
        ),
    ];
    for (date, expected) in matrix_rows {
        let epoch = tt(date[0], date[1]);
        let npb = pnm(epoch, PnModel::Iau2006_2000A).expect("2000A model");
        assert_matrix(npb.matrix, expected, 2e-12, 2e-12, "pnm06a harness");
    }

    let c2i_rows: [([f64; 2], [[f64; 3]; 3]); 6] = [
        (
            [2_400_000.5, 50_123.999_9],
            [
                [
                    0.999_999_933_776_111_6,
                    -3.869_128_128_997_090_2e-9,
                    0.000_363_933_747_117_275_9,
                ],
                [
                    -1.128_280_824_325_145_2e-8,
                    0.999_999_999_133_314_3,
                    4.163_377_471_021_358_2e-5,
                ],
                [
                    -0.000_363_933_746_962_946_2,
                    -4.163_377_605_925_781_7e-5,
                    0.999_999_932_909_426,
                ],
            ],
        ),
        (
            [2_400_000.5, 53_736.0],
            [
                [
                    0.999_999_832_303_716,
                    5.581_121_398_368_083e-10,
                    -0.000_579_130_848_774_052_9,
                ],
                [
                    -2.384_253_169_895_878e-8,
                    0.999_999_999_191_746_8,
                    -4.020_579_392_909_148_1e-5,
                ],
                [
                    0.000_579_130_848_283_529_2,
                    4.020_580_099_467_486_3e-5,
                    0.999_999_831_495_462_9,
                ],
            ],
        ),
        (
            [2_415_020.5, 0.0],
            [
                [
                    0.999_953_111_012_318_1,
                    -3.420_942_496_744_350_2e-7,
                    0.009_683_789_375_529_17,
                ],
                [
                    -8.092_428_920_476_735e-7,
                    0.999_999_992_932_336_6,
                    0.000_118_889_326_283_137_87,
                ],
                [
                    -0.009_683_789_347_758_761,
                    -0.000_118_891_588_220_702_49,
                    0.999_953_103_944_709_3,
                ],
            ],
        ),
        (
            [2_451_545.0, 0.0],
            [
                [
                    0.999_999_999_636_946_2,
                    9.756_652_263_881_449e-9,
                    2.694_638_043_284_609e-5,
                ],
                [
                    -1.051_127_823_670_228_2e-8,
                    0.999_999_999_607_867_7,
                    2.800_472_089_169_125_3e-5,
                ],
                [
                    -2.694_638_014_904_722e-5,
                    -2.800_472_116_476_493_1e-5,
                    0.999_999_999_244_814_1,
                ],
            ],
        ),
        (
            [2_469_807.5, 0.0],
            [
                [
                    0.999_988_060_822_585_8,
                    2.467_937_524_654_184_6e-8,
                    -0.004_886_533_769_854_325,
                ],
                [
                    2.363_513_653_610_982_4e-7,
                    0.999_999_998_573_241_1,
                    5.341_780_718_720_258e-5,
                ],
                [
                    0.004_886_533_764_200_738,
                    -5.341_832_436_145_388_4e-5,
                    0.999_988_059_395_838,
                ],
            ],
        ),
        (
            [2_488_070.5, 0.0],
            [
                [
                    0.999_952_752_007_280_4,
                    3.319_489_441_161_102_6e-7,
                    -0.009_720_789_729_040_99,
                ],
                [
                    3.216_515_317_774_893e-7,
                    0.999_999_997_739_620_5,
                    6.723_582_095_406_802e-5,
                ],
                [
                    0.009_720_789_729_387_176,
                    -6.723_577_090_339_551e-5,
                    0.999_952_749_746_900_9,
                ],
            ],
        ),
    ];
    for (date, expected) in c2i_rows {
        let epoch = tt(date[0], date[1]);
        let q = gcrs_to_cirs(epoch, PnModel::Iau2006_2000A, EarthOrientation::default())
            .expect("2000A model");
        assert_matrix(q.matrix(), expected, 2e-12, 2e-12, "c2i06a harness");
    }
}
