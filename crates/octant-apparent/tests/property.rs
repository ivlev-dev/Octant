//! Deterministic property tests for `octant-apparent` (no external deps).

#![allow(clippy::excessive_precision)]

use octant_apparent::{
    ApparentBodyOptions, ApparentError, BarycentricState, Deflection, EarthSunState,
    GeometricState, LightTimeOptions, ObserverState, Site, Star, StarExt, StarPropagationOptions,
    ab, apparent_body, apparent_star, ldsun, pmpx, pmsafe,
};
use octant_frames::PnModel;
use octant_time::{EopSample, EopTable, Epoch, LeapTable, Tdb, Utc};

struct XorShift64(u64);

impl XorShift64 {
    fn new(seed: u64) -> Self {
        Self(if seed == 0 {
            0x9e37_79b9_7f4a_7c15
        } else {
            seed
        })
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// Uniform in [0, 1) with 53 random bits.
    fn unit(&mut self) -> f64 {
        let bits = self.next_u64() >> 11;
        bits as f64 / (1u64 << 53) as f64
    }

    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

fn normalize(a: [f64; 3]) -> [f64; 3] {
    let r = norm(a);
    [a[0] / r, a[1] / r, a[2] / r]
}

#[test]
fn ab_preserves_unit_length_and_is_deterministic() {
    let mut rng = XorShift64::new(0x1234_5678_9abc_def0);
    for _ in 0..200 {
        let pnat = normalize([
            rng.range(-1.0, 1.0),
            rng.range(-1.0, 1.0),
            rng.range(-1.0, 1.0),
        ]);
        let v = [
            rng.range(-2.0e-4, 2.0e-4),
            rng.range(-2.0e-4, 2.0e-4),
            rng.range(-2.0e-4, 2.0e-4),
        ];
        let s = rng.range(0.3, 40.0);
        let v2 = dot(v, v);
        let bm1 = (1.0 - v2).sqrt();
        let a = ab(pnat, v, s, bm1).expect("valid ab");
        let b = ab(pnat, v, s, bm1).expect("valid ab");
        assert_eq!(a[0].to_bits(), b[0].to_bits());
        assert_eq!(a[1].to_bits(), b[1].to_bits());
        assert_eq!(a[2].to_bits(), b[2].to_bits());
        assert!((norm(a) - 1.0).abs() < 1e-14);
        assert!(a.iter().all(|value| value.is_finite()));
    }
}

#[test]
fn deflection_ports_are_finite_and_deterministic() {
    let mut rng = XorShift64::new(0xdead_beef_cafe_f00d);
    for _ in 0..200 {
        let p = normalize([
            rng.range(-1.0, 1.0),
            rng.range(-1.0, 1.0),
            rng.range(-1.0, 1.0),
        ]);
        let e = normalize([
            rng.range(-1.0, 1.0),
            rng.range(-1.0, 1.0),
            rng.range(-1.0, 1.0),
        ]);
        let em = rng.range(0.05, 50.0);
        let a = ldsun(p, e, em).expect("valid ldsun");
        let b = ldsun(p, e, em).expect("valid ldsun");
        assert_eq!(a, b);
        assert!(a.iter().all(|value| value.is_finite()));
        assert!((norm(a) - 1.0).abs() < 1e-8);
        let _ = (p, e, em, rng.unit());
    }
}

#[test]
fn pmpx_produces_unit_direction_for_valid_catalog_data() {
    let mut rng = XorShift64::new(0x0f0f_0f0f_1234_4321);
    for _ in 0..200 {
        let rc = rng.range(0.0, core::f64::consts::TAU);
        let dec = rng.range(-1.4, 1.4);
        let pr = rng.range(-1e-5, 1e-5);
        let pd = rng.range(-1e-5, 1e-5);
        let px = rng.range(0.01, 1.0);
        let rv = rng.range(-100.0, 100.0);
        let pmt = rng.range(-30.0, 30.0);
        let pob = [
            rng.range(-1.2, 1.2),
            rng.range(-1.2, 1.2),
            rng.range(-1.2, 1.2),
        ];
        let p = pmpx(rc, dec, pr, pd, px, rv, pmt, pob).expect("valid pmpx");
        assert!(p.iter().all(|value| value.is_finite()));
        assert!((norm(p) - 1.0).abs() < 1e-14);
        let q = pmpx(rc, dec, pr, pd, px, rv, pmt, pob).expect("valid pmpx");
        assert_eq!(p, q);
    }
}

#[test]
fn propagation_roundtrip_for_small_proper_motion() {
    let ep1 = Epoch::<Tdb>::from_jd_parts(2_400_000.5, 51_544.5).expect("J2000");
    let ep2 = Epoch::<Tdb>::from_jd_parts(2_400_000.5, 51_544.5 + 365.25 * 3.0).expect("epoch");
    let opts = StarPropagationOptions::default();
    for (ra, dec, pmr, pmd) in [
        (0.5, 0.2, 1e-6, -2e-6),
        (4.0, -0.9, -3e-7, 5e-7),
        (2.0, 0.0, 2e-6, 1e-6),
    ] {
        let (forward, warnings) =
            pmsafe(ra, dec, pmr, pmd, 0.2, 5.0, ep1, ep2, opts).expect("forward");
        assert!(!warnings.contains(octant_apparent::StarWarnings::PARALLAX_OVERRIDDEN));
        let (back, _) = pmsafe(
            forward.ra_rad,
            forward.dec_rad,
            forward.pm_ra_rad_per_year,
            forward.pm_dec_rad_per_year,
            forward.parallax_arcsec,
            forward.radial_velocity_km_per_s,
            ep2,
            ep1,
            opts,
        )
        .expect("back");
        assert!((back.ra_rad - ra).abs() < 1e-13);
        assert!((back.dec_rad - dec).abs() < 1e-13);
        assert!((back.pm_ra_rad_per_year - pmr).abs() < 1e-15);
        assert!((back.pm_dec_rad_per_year - pmd).abs() < 1e-15);
    }
}

#[test]
fn state_constructors_accept_finite_and_reject_non_finite() {
    let mut rng = XorShift64::new(0xfeed_face_0123_4567);
    for _ in 0..200 {
        let p = [
            rng.range(-1e6, 1e6),
            rng.range(-1e6, 1e6),
            rng.range(-1e6, 1e6),
        ];
        let v = [
            rng.range(-1e3, 1e3),
            rng.range(-1e3, 1e3),
            rng.range(-1e3, 1e3),
        ];
        assert!(BarycentricState::new(p, v).is_ok());
        assert!(GeometricState::new(p, v).is_ok());
        let special = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY];
        for bad in special {
            let p_bad = [bad, 0.0, 0.0];
            assert_eq!(
                BarycentricState::new(p_bad, [0.0; 3]),
                Err(ApparentError::InvalidState)
            );
            assert_eq!(
                GeometricState::from_au_per_day([0.0; 3], p_bad),
                Err(ApparentError::InvalidState)
            );
        }
    }
}

fn fixture_observer() -> ObserverState {
    let leap = LeapTable::iers();
    let samples = [
        EopSample {
            mjd_utc: 56_384,
            ut1_minus_utc: 0.155,
            xp: 0.0,
            yp: 0.0,
            dx: 0.0,
            dy: 0.0,
        },
        EopSample {
            mjd_utc: 56_385,
            ut1_minus_utc: 0.155,
            xp: 0.0,
            yp: 0.0,
            dx: 0.0,
            dy: 0.0,
        },
    ];
    let eop = EopTable::new(&samples, "property").expect("valid EOP");
    let utc = Epoch::<Utc>::from_jd_parts(2_456_384.5, 0.969254051, &leap).expect("UTC");
    let site = Site::new(0.3, 0.8, 100.0).expect("site");
    ObserverState::from_utc(site, utc, &leap, &eop, PnModel::Iau2006_2000B, |_| {
        Ok(EarthSunState::new(
            BarycentricState::from_au_per_day([-1.0, 0.1, 0.05], [0.0, 0.017, 0.0]).expect("valid"),
            BarycentricState::from_au_per_day([0.0, 0.0, 0.0], [0.0; 3]).expect("valid"),
        )
        .expect("valid"))
    })
    .expect("observer")
}

#[test]
fn observer_and_apparent_star_are_finite_and_deterministic() {
    let observer = fixture_observer();
    assert!(observer.bm1() > 0.0 && observer.bm1() <= 1.0);
    assert!(observer.sun_distance_au() > 0.0);
    let mut rng = XorShift64::new(0xabcd_ef01_2345_6789);
    for _ in 0..50 {
        let ra = rng.range(0.0, core::f64::consts::TAU);
        let dec = rng.range(-1.4, 1.4);
        let star = Star::from_julian_year_tdb(
            ra,
            dec,
            rng.range(-1e-5, 1e-5),
            rng.range(-1e-5, 1e-5),
            rng.range(0.001, 1.0),
            rng.range(-200.0, 200.0),
            rng.range(1990.0, 2020.0),
        )
        .expect("valid star");
        let a = apparent_star(&star, &observer, PnModel::Iau2006_2000B).expect("apparent");
        let b = star
            .apparent(&observer, PnModel::Iau2006_2000B)
            .expect("apparent");
        assert_eq!(a, b);
        assert!(a.ra_cirs_rad.is_finite() && a.dec_cirs_rad.is_finite());
        assert!((0.0..core::f64::consts::TAU).contains(&a.ra_cirs_rad));
        assert!(a.dec_cirs_rad.abs() <= core::f64::consts::FRAC_PI_2 + 1e-15);
    }
}

#[test]
fn apparent_body_converges_for_random_targets() {
    let observer = fixture_observer();
    let mut rng = XorShift64::new(0x5555_aaaa_3333_cccc);
    for _ in 0..30 {
        let position = [
            rng.range(-20.0, 20.0),
            rng.range(-20.0, 20.0),
            rng.range(-5.0, 5.0),
        ];
        let state = BarycentricState::from_au_per_day(position, [0.0; 3]).expect("valid");
        let opts = ApparentBodyOptions {
            deflection: Deflection::Solar,
            light_time: LightTimeOptions::default(),
        };
        let a = apparent_body(&observer, PnModel::Iau2006_2000B, |_| Ok(state), opts)
            .expect("converged");
        let b = apparent_body(&observer, PnModel::Iau2006_2000B, |_| Ok(state), opts)
            .expect("converged");
        assert_eq!(a, b);
        assert!(a.ra_cirs_rad.is_finite() && a.dec_cirs_rad.is_finite());
        assert!(a.light_time_days.expect("tau").is_finite());
        assert!(a.t_emit_tdb.expect("t_emit").day().abs() < 100_000);
    }
}

#[test]
fn public_ports_do_not_panic_on_random_bit_patterns() {
    let mut rng = XorShift64::new(0x9999_1111_2222_3333);
    for _ in 0..300 {
        let values = [
            f64::from_bits(rng.next_u64()),
            f64::from_bits(rng.next_u64()),
            f64::from_bits(rng.next_u64()),
            f64::from_bits(rng.next_u64()),
            f64::from_bits(rng.next_u64()),
            f64::from_bits(rng.next_u64()),
        ];
        let p = [values[0], values[1], values[2]];
        let v = [values[3], values[4], values[5]];
        if let Ok(out) = ab(p, v, values[0], values[1]) {
            assert!(out.iter().all(|x| x.is_finite()));
        }
        if let Ok(out) = ldsun(p, v, values[2]) {
            assert!(out.iter().all(|x| x.is_finite()));
        }
        if let Ok(out) = pmpx(
            values[0], values[1], values[2], values[3], values[4], values[5], 1.0, p,
        ) {
            assert!(out.iter().all(|x| x.is_finite()));
        }
    }
}
