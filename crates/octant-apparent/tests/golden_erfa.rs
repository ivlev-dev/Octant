//! Golden-vector tests against ERFA v2.0.1 (`t_erfa_c.c`).
//!
//! ERFA source: `liberfa/erfa`, tag `v2.0.1`, commit
//! `9915ba38c9365f8b0738269b8c2ac1fdd5f8dee3`; `src/t_erfa_c.c` SHA-256
//! `8a92d0099c48df31ca566bea881c19497dc295dba58dba7136cc2f8443c31f15`.
//! Values are copied verbatim from the referenced test functions.

#![allow(clippy::excessive_precision)]

use octant_apparent::{
    ApparentError, ProperMotionResult, StarWarnings, ab, ld, ldsun, pmpx, pmsafe, starpm, starpv,
};
use octant_time::{Epoch, Tdb};

fn jd_tdb(d1: f64, d2: f64) -> Epoch<Tdb> {
    Epoch::<Tdb>::from_jd_parts(d1, d2).expect("finite TDB epoch")
}

fn assert_close(actual: f64, expected: f64, tolerance: f64, label: &str) {
    let diff = (actual - expected).abs();
    assert!(
        diff <= tolerance,
        "{label}: actual={actual:.17e} expected={expected:.17e} diff={diff:.3e} tol={tolerance:.1e}"
    );
}

fn assert_vec3(actual: [f64; 3], expected: [f64; 3], tolerance: f64, label: &str) {
    for i in 0..3 {
        assert_close(actual[i], expected[i], tolerance, &format!("{label}[{i}]"));
    }
}

#[allow(clippy::too_many_arguments)]
fn assert_pm(
    actual: ProperMotionResult,
    expected: ProperMotionResult,
    ra_tol: f64,
    dec_tol: f64,
    pm_tol: f64,
    px_tol: f64,
    rv_tol: f64,
    label: &str,
) {
    assert_close(
        actual.ra_rad,
        expected.ra_rad,
        ra_tol,
        &format!("{label}.ra"),
    );
    assert_close(
        actual.dec_rad,
        expected.dec_rad,
        dec_tol,
        &format!("{label}.dec"),
    );
    assert_close(
        actual.pm_ra_rad_per_year,
        expected.pm_ra_rad_per_year,
        pm_tol,
        &format!("{label}.pmr"),
    );
    assert_close(
        actual.pm_dec_rad_per_year,
        expected.pm_dec_rad_per_year,
        pm_tol,
        &format!("{label}.pmd"),
    );
    assert_close(
        actual.parallax_arcsec,
        expected.parallax_arcsec,
        px_tol,
        &format!("{label}.px"),
    );
    assert_close(
        actual.radial_velocity_km_per_s,
        expected.radial_velocity_km_per_s,
        rv_tol,
        &format!("{label}.rv"),
    );
}

#[test]
fn golden_ab() {
    // t_erfa_c.c:t_ab.
    let pnat = [
        -0.76321968546737951,
        -0.60869453983060384,
        -0.21676408580639883,
    ];
    let v = [
        2.1044018893653786e-5,
        -8.9108923304429319e-5,
        -3.8633714797716569e-5,
    ];
    let s = 0.99980921395708788;
    let bm1 = 0.99999999506209258;
    let ppr = ab(pnat, v, s, bm1).expect("valid ab input");
    assert_vec3(
        ppr,
        [
            -0.7631631094219556269,
            -0.6087553082505590832,
            -0.2167926269368471279,
        ],
        1e-12,
        "ab",
    );
    assert!((dot(ppr, ppr) - 1.0).abs() < 1e-15);
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[test]
fn golden_ld() {
    // t_erfa_c.c:t_ld.
    let p = [-0.763276255, -0.608633767, -0.216735543];
    let e = [0.76700421, 0.605629598, 0.211937094];
    let p1 = ld(0.00028574, p, p, e, 8.91276983, 3e-10).expect("valid ld input");
    assert_vec3(
        p1,
        [
            -0.7632762548968159627,
            -0.6086337670823762701,
            -0.2167355431320546947,
        ],
        1e-12,
        "ld",
    );
}

#[test]
fn golden_ldsun() {
    // t_erfa_c.c:t_ldsun.
    let p = [-0.763276255, -0.608633767, -0.216735543];
    let e = [-0.973644023, -0.20925523, -0.0907169552];
    let p1 = ldsun(p, e, 0.999809214).expect("valid ldsun input");
    assert_vec3(
        p1,
        [
            -0.7632762580731413169,
            -0.6086337635262647900,
            -0.2167355419322321302,
        ],
        1e-12,
        "ldsun",
    );
}

#[test]
fn golden_pmpx() {
    // t_erfa_c.c:t_pmpx.
    let pco = pmpx(1.234, 0.789, 1e-5, -2e-5, 1e-2, 10.0, 8.75, [0.9, 0.4, 0.1])
        .expect("valid pmpx input");
    assert_vec3(
        pco,
        [
            0.2328137623960308438,
            0.6651097085397855328,
            0.7095257765896359837,
        ],
        1e-12,
        "pmpx",
    );
}

#[test]
fn golden_pmsafe() {
    // t_erfa_c.c:t_pmsafe.
    let (result, warnings) = pmsafe(
        1.234,
        0.789,
        1e-5,
        -2e-5,
        1e-2,
        10.0,
        jd_tdb(2_400_000.5, 48_348.562_5),
        jd_tdb(2_400_000.5, 51_544.5),
        Default::default(),
    )
    .expect("pmsafe succeeds");
    assert_eq!(warnings, StarWarnings::NONE);
    assert_pm(
        result,
        ProperMotionResult {
            ra_rad: 1.234087484501017061,
            dec_rad: 0.7888249982450468567,
            pm_ra_rad_per_year: 0.9996457663586073988e-5,
            pm_dec_rad_per_year: -0.2000040085106754565e-4,
            parallax_arcsec: 0.9999997295356830666e-2,
            radial_velocity_km_per_s: 10.38468380293920069,
        },
        1e-12,
        1e-12,
        1e-12,
        1e-12,
        1e-10,
        "pmsafe",
    );
}

#[test]
fn golden_starpm() {
    // t_erfa_c.c:t_starpm.
    let (result, warnings) = starpm(
        0.01686756,
        -1.093989828,
        -1.78323516e-5,
        2.336024047e-6,
        0.74723,
        -21.6,
        jd_tdb(2_400_000.5, 50_083.0),
        jd_tdb(2_400_000.5, 53_736.0),
    )
    .expect("starpm succeeds");
    assert_eq!(warnings, StarWarnings::NONE);
    assert_pm(
        result,
        ProperMotionResult {
            ra_rad: 0.01668919069414256149,
            dec_rad: -1.093966454217127897,
            pm_ra_rad_per_year: -0.1783662682153176524e-4,
            pm_dec_rad_per_year: 0.2338092915983989595e-5,
            parallax_arcsec: 0.7473533835317719243,
            radial_velocity_km_per_s: -21.59905170476417175,
        },
        1e-13,
        1e-13,
        1e-17,
        1e-13,
        1e-11,
        "starpm",
    );
}

#[test]
fn golden_starpv() {
    // t_erfa_c.c:t_starpv.
    let (pv, warnings) = starpv(
        0.01686756,
        -1.093989828,
        -1.78323516e-5,
        2.336024047e-6,
        0.74723,
        -21.6,
    )
    .expect("starpv succeeds");
    assert_eq!(warnings, StarWarnings::NONE);
    assert_close(
        pv.position_au[0],
        126668.5912743160601,
        1e-10,
        "starpv.p[0]",
    );
    assert_close(
        pv.position_au[1],
        2136.792716839935195,
        1e-12,
        "starpv.p[1]",
    );
    assert_close(
        pv.position_au[2],
        -245251.2339876830091,
        1e-10,
        "starpv.p[2]",
    );
    assert_close(
        pv.velocity_au_per_day[0],
        -0.4051854008955659551e-2,
        1e-13,
        "starpv.v[0]",
    );
    assert_close(
        pv.velocity_au_per_day[1],
        -0.6253919754414777970e-2,
        1e-15,
        "starpv.v[1]",
    );
    assert_close(
        pv.velocity_au_per_day[2],
        0.1189353714588109341e-1,
        1e-13,
        "starpv.v[2]",
    );
}

#[test]
fn golden_pvstar() {
    // t_erfa_c.c:t_pvstar.
    let result = octant_apparent::pvstar(
        [
            126668.5912743160601,
            2136.792716839935195,
            -245251.2339876830091,
        ],
        [
            -0.4051854035740712739e-2,
            -0.6253919754866173866e-2,
            0.1189353719774107189e-1,
        ],
    )
    .expect("pvstar succeeds");
    assert_close(result.ra_rad, 0.1686756e-1, 1e-12, "pvstar.ra");
    assert_close(result.dec_rad, -1.093989828, 1e-12, "pvstar.dec");
    assert_close(
        result.pm_ra_rad_per_year,
        -0.1783235160000472788e-4,
        1e-16,
        "pvstar.pmr",
    );
    assert_close(
        result.pm_dec_rad_per_year,
        0.2336024047000619347e-5,
        1e-16,
        "pvstar.pmd",
    );
    assert_close(result.parallax_arcsec, 0.74723, 1e-12, "pvstar.px");
    assert_close(
        result.radial_velocity_km_per_s,
        -21.60000010107306010,
        1e-11,
        "pvstar.rv",
    );
}

#[test]
fn golden_pvstar_roundtrip() {
    // Round-trip check through eraStarpv and eraPvstar.
    let (pv, _) = starpv(
        0.01686756,
        -1.093989828,
        -1.78323516e-5,
        2.336024047e-6,
        0.74723,
        -21.6,
    )
    .expect("starpv");
    let result = octant_apparent::pvstar(pv.position_au, pv.velocity_au_per_day).expect("pvstar");
    assert_close(result.ra_rad, 0.01686756, 1e-12, "pvstar.ra");
    assert_close(result.dec_rad, -1.093989828, 1e-12, "pvstar.dec");
    assert_close(result.parallax_arcsec, 0.74723, 1e-10, "pvstar.px");
    assert_close(result.radial_velocity_km_per_s, -21.6, 1e-9, "pvstar.rv");
}

#[test]
fn golden_large_proper_motion_and_warning_cases() {
    // Additional vectors produced with an out-of-tree harness linked against
    // ERFA v2.0.1 eraStarpm/eraPmsafe for large PM/parallax/RV.
    let ep1 = jd_tdb(2_400_000.5, 51_544.5);
    let ep2 = jd_tdb(2_400_000.5, 51_544.5 + 36_525.0);
    let (result, warnings) =
        starpm(2.0, 0.3, 9.0e-4, -8.0e-4, 0.5, 1000.0, ep1, ep2).expect("large starpm");
    assert_eq!(warnings, StarWarnings::NONE);
    assert_pm(
        result,
        ProperMotionResult {
            ra_rad: 2.0834663223504983,
            dec_rad: 0.22327626157368727,
            pm_ra_rad_per_year: 0.0007722917103152292,
            pm_dec_rad_per_year: -0.00073174190208248526,
            parallax_arcsec: 0.47298443759272463,
            radial_velocity_km_per_s: 1247.8872025059395,
        },
        1e-12,
        1e-12,
        1e-14,
        1e-12,
        1e-9,
        "large starpm",
    );
    let (safe, warnings) = pmsafe(
        2.0,
        0.3,
        9.0e-4,
        -8.0e-4,
        0.5,
        1000.0,
        ep1,
        ep2,
        Default::default(),
    )
    .expect("large pmsafe");
    assert_eq!(warnings, StarWarnings::NONE);
    assert_eq!(safe, result);

    // Zero parallax -> status 1 / PARALLAX_OVERRIDDEN.
    let (zero_px, warnings) = pmsafe(
        1.0,
        0.2,
        1.0e-5,
        -2.0e-5,
        0.0,
        5.0,
        ep1,
        ep2,
        Default::default(),
    )
    .expect("zero parallax");
    assert_eq!(warnings, StarWarnings::PARALLAX_OVERRIDDEN);
    assert_close(zero_px.ra_rad, 1.0009995907015803, 1e-12, "zeropx ra");
    assert_close(zero_px.dec_rad, 0.19799991373827069, 1e-12, "zeropx dec");
    assert_close(
        zero_px.pm_ra_rad_per_year,
        9.9918123796691669e-06,
        1e-15,
        "zeropx pmr",
    );
    assert_close(
        zero_px.pm_dec_rad_per_year,
        -2.0001688562390204e-05,
        1e-15,
        "zeropx pmd",
    );
    assert_close(
        zero_px.parallax_arcsec,
        0.0072607917638848937,
        1e-12,
        "zeropx px",
    );
    assert_close(
        zero_px.radial_velocity_km_per_s,
        11.679975545678424,
        1e-10,
        "zeropx rv",
    );

    // Excessive space velocity -> status 2 / VELOCITY_ZEROED.
    let (vmax, warnings) = pmsafe(
        1.0,
        0.2,
        1.0e-5,
        -2.0e-5,
        0.1,
        2.0e5,
        ep1,
        ep2,
        Default::default(),
    )
    .expect("vmax");
    assert_eq!(warnings, StarWarnings::VELOCITY_ZEROED);
    assert_close(vmax.ra_rad, 1.0, 1e-14, "vmax ra");
    assert_close(vmax.dec_rad, 0.2, 1e-14, "vmax dec");
    assert_eq!(vmax.pm_ra_rad_per_year, 0.0);
    assert_eq!(vmax.pm_dec_rad_per_year, 0.0);
    assert_eq!(vmax.radial_velocity_km_per_s, 0.0);
    assert_eq!(
        pmsafe(
            1.0,
            0.2,
            1.0e-5,
            -2.0e-5,
            0.1,
            2.0e5,
            ep1,
            ep2,
            octant_apparent::StarPropagationOptions {
                strict_parallax: false,
                strict_velocity: true,
            },
        ),
        Err(ApparentError::InvalidStar)
    );
}

#[test]
fn pmsafe_overrides_non_positive_parallax_with_warning_and_strict_error() {
    let ep1 = jd_tdb(2_400_000.5, 51_544.5);
    let ep2 = jd_tdb(2_400_000.5, 51_909.75);
    let (result, warnings) = pmsafe(
        1.234,
        0.789,
        1e-5,
        -2e-5,
        0.0,
        10.0,
        ep1,
        ep2,
        Default::default(),
    )
    .expect("pmsafe overrides parallax");
    assert!(warnings.contains(StarWarnings::PARALLAX_OVERRIDDEN));
    assert!(result.parallax_arcsec > 0.0);
    assert!(result.parallax_arcsec.is_finite());
    assert_eq!(
        pmsafe(
            1.234,
            0.789,
            1e-5,
            -2e-5,
            0.0,
            10.0,
            ep1,
            ep2,
            octant_apparent::StarPropagationOptions {
                strict_parallax: true,
                strict_velocity: false,
            },
        ),
        Err(ApparentError::InvalidStar)
    );
}

#[test]
fn domain_errors_are_typed_not_nan() {
    assert_eq!(
        ab([1.0, 0.0, 0.0], [0.0; 3], 1.0, f64::NAN),
        Err(ApparentError::NonFinite)
    );
    assert_eq!(
        ab([1.0, 0.0, 0.0], [0.0; 3], 0.0, 1.0),
        Err(ApparentError::OutOfRange)
    );
    assert_eq!(
        ab([1.0, 0.0, 0.0], [1.0, 0.0, 0.0], 1.0, 0.0),
        Err(ApparentError::OutOfRange)
    );
    assert_eq!(
        ld(
            1.0,
            [1.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            0.0,
            1e-6
        ),
        Err(ApparentError::OutOfRange)
    );
    assert_eq!(
        ldsun([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], f64::INFINITY),
        Err(ApparentError::NonFinite)
    );
    assert_eq!(
        pmpx(f64::NAN, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, [0.0; 3]),
        Err(ApparentError::NonFinite)
    );
    assert_eq!(
        pmpx(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, [f64::INFINITY, 0.0, 0.0]),
        Err(ApparentError::NonFinite)
    );
}
