//! Deterministic property-style tests without external dependencies.

use octant_time::*;

struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / ((1u64 << 53) as f64)
    }

    fn range_i64(&mut self, low: i64, high: i64) -> i64 {
        let span = (high - low + 1) as u64;
        low + (self.next_u64() % span) as i64
    }

    fn range_usize(&mut self, low: usize, high: usize) -> usize {
        let span = (high - low + 1) as u64;
        low + (self.next_u64() % span) as usize
    }
}

fn epoch_seconds_diff<S: UniformScale>(a: Epoch<S>, b: Epoch<S>) -> f64 {
    a.difference(b).unwrap().to_seconds().abs()
}

#[test]
fn calendar_roundtrip_property() {
    let mut rng = Rng(0x1234_5678_9abc_def1);
    for _ in 0..10_000 {
        let cal = if rng.next_u64() & 1 == 0 {
            Calendar::Gregorian
        } else {
            Calendar::Julian
        };
        let year = rng.range_i64(i64::from(MIN_YEAR), i64::from(MAX_YEAR)) as i32;
        let month = rng.range_i64(1, 12) as u8;
        let days = days_in_month(cal, year, month).unwrap();
        let day = rng.range_i64(1, i64::from(days)) as u8;
        let mjd = ymd_to_mjd(cal, year, month, day).unwrap();
        let date = mjd_to_ymd(cal, mjd).unwrap();
        assert_eq!((date.year, date.month, date.day), (year, month, day));
    }
}

#[test]
fn epoch_normalization_property() {
    let mut rng = Rng(0x0f1e_2d3c_4b5a_6978);
    for i in 0..10_000 {
        let day = rng.range_i64(MIN_DAY, MAX_DAY);
        let sec = if i % 3 == 0 {
            (rng.unit() * 4.0 - 2.0) * 86_400.0
        } else {
            rng.unit() * 86_400.0
        };
        let epoch = Epoch::<Tai>::new(day, sec).unwrap();
        assert!(epoch.seconds_of_day() >= 0.0 && epoch.seconds_of_day() < 86_400.0);
        assert!(!(epoch.seconds_of_day() == 0.0 && epoch.seconds_of_day().is_sign_negative()));
        let back = Epoch::<Tai>::from_jd_parts(epoch.jd_parts().0, epoch.jd_parts().1).unwrap();
        assert!(epoch_seconds_diff(back, epoch) < 1e-8);
        let mjd = (51_544 + day) as f64 + sec / 86_400.0;
        let via_mjd = Epoch::<Tai>::from_mjd(mjd).unwrap();
        assert!(epoch_seconds_diff(via_mjd, epoch) < 1e-4);
    }
    // Rejections.
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(Epoch::<Tai>::new(0, bad), Err(TimeError::NonFinite));
        assert_eq!(Epoch::<Tai>::from_mjd(bad), Err(TimeError::NonFinite));
        assert_eq!(
            Epoch::<Tai>::from_j2000_seconds(bad),
            Err(TimeError::NonFinite)
        );
        assert_eq!(
            Epoch::<Tai>::from_jd_parts(0.0, bad),
            Err(TimeError::NonFinite)
        );
    }
}

#[test]
fn epoch_arithmetic_property() {
    let mut rng = Rng(0xaaaa_bbbb_cccc_dddd);
    for _ in 0..10_000 {
        let day = rng.range_i64(-1_000_000, 1_000_000);
        let sec_a = rng.unit() * 86_400.0;
        let sec_b = rng.unit() * 86_400.0;
        let a = Epoch::<Tt>::new(day, sec_a).unwrap();
        let b = Epoch::<Tt>::new(day, sec_b).unwrap();
        let d_ab = a.difference(b).unwrap();
        let d_ba = b.difference(a).unwrap();
        assert!((d_ab.to_seconds() + d_ba.to_seconds()).abs() < 1e-9);
        assert!(epoch_seconds_diff(b.checked_add(d_ab).unwrap(), a) < 1e-9);

        let dt = TimeDelta::from_seconds((rng.unit() * 2.0 - 1.0) * 10_000_000.0).unwrap();
        let moved = a.checked_add(dt).unwrap();
        let moved_sec = moved.difference(a).unwrap().to_seconds();
        assert!((moved_sec - dt.to_seconds()).abs() < 1e-6);
        let back = moved.checked_sub(dt).unwrap();
        assert!(epoch_seconds_diff(back, a) < 1e-6);

        let sum = dt.checked_add(dt.neg()).unwrap();
        assert!(sum.to_seconds().abs() < 1e-15);
    }
}

#[test]
fn scale_conversion_roundtrip_property() {
    let mut rng = Rng(0x5555_1234_9876_fedc);
    let start = ymd_to_mjd(Calendar::Gregorian, 1800, 1, 1).unwrap() - 51_544;
    let end = ymd_to_mjd(Calendar::Gregorian, 2200, 1, 1).unwrap() - 51_544;
    for _ in 0..1_500 {
        let day = rng.range_i64(start, end);
        let sec = rng.unit() * 86_400.0;
        let tt = Epoch::<Tt>::new(day, sec).unwrap();

        let tai = tt.to_tai();
        assert!(epoch_seconds_diff(tai.to_tt(), tt) < 1e-9);

        let tcg = tt.to_tcg();
        assert!(epoch_seconds_diff(tcg.to_tt(), tt) < 1e-9);

        let tdb = tt.to_tdb();
        assert!(epoch_seconds_diff(tdb.to_tt(), tt) < 1e-9);
        assert!(epoch_seconds_diff(tdb.to_tt().to_tdb(), tdb) < 1e-9);

        let tcb = tdb.to_tcb();
        assert!(epoch_seconds_diff(tcb.to_tdb(), tdb) < 1e-9);

        // Full chain TAI -> TT -> TDB -> TCB -> TDB -> TT -> TAI.
        let chain = tai.to_tt().to_tdb().to_tcb().to_tdb().to_tt().to_tai();
        assert!(epoch_seconds_diff(chain, tai) < 1e-9);
    }
}

#[test]
fn utc_inversion_property() {
    let leap = LeapTable::iers();
    let mut rng = Rng(0x7777_3333_1111_9999);
    let start = ymd_to_mjd(Calendar::Gregorian, 1960, 1, 2).unwrap() - 51_544;
    let end = ymd_to_mjd(Calendar::Gregorian, 2050, 1, 1).unwrap() - 51_544;
    for _ in 0..3_000 {
        let day = rng.range_i64(start, end);
        let max_sec = if leap.is_leap_day(day) {
            86_401.0
        } else {
            86_400.0
        };
        let sec = rng.unit() * max_sec;
        let utc = Epoch::<Utc>::new(day, sec, &leap).unwrap();
        let tai = utc.to_tai(&leap).unwrap();
        let back = tai.to_utc(&leap).unwrap();
        assert_eq!(back.day(), utc.day());
        assert!(
            (back.seconds_of_day() - utc.seconds_of_day()).abs() < 1e-8,
            "day {day} sec {sec}"
        );
    }
}

#[test]
fn eop_inverse_property() {
    let leap = LeapTable::iers();
    let base_mjd = ymd_to_mjd(Calendar::Gregorian, 2005, 3, 1).unwrap();
    let mut rng = Rng(0x1357_2468_ace0_bdf1);
    for _ in 0..300 {
        let mut samples = [EopSample {
            mjd_utc: 0,
            ut1_minus_utc: 0.0,
            xp: 0.0,
            yp: 0.0,
            dx: 0.0,
            dy: 0.0,
        }; 4];
        for (step, sample) in samples.iter_mut().enumerate() {
            let mjd = base_mjd + step as i64;
            *sample = EopSample {
                mjd_utc: mjd,
                ut1_minus_utc: (rng.unit() * 2.0 - 1.0) * 0.9,
                xp: (rng.unit() * 2.0 - 1.0) * 1e-6,
                yp: (rng.unit() * 2.0 - 1.0) * 1e-6,
                dx: (rng.unit() * 2.0 - 1.0) * 1e-8,
                dy: (rng.unit() * 2.0 - 1.0) * 1e-8,
            };
        }
        let table = EopTable::new(&samples, "property").unwrap();
        let first_day = samples[0].mjd_utc - 51_544;
        let delta = leap.tai_minus_utc(first_day, 0.0).unwrap();
        let first_tai = Epoch::<Tai>::new(first_day, delta).unwrap();
        let span = 3.0 * 86_400.0;
        let offset = rng.unit() * span;
        let tai = first_tai
            .checked_add(TimeDelta::from_seconds(offset).unwrap())
            .unwrap();
        let ut1 = table.tai_to_ut1(tai, &leap).unwrap();
        let back = table.ut1_to_tai(ut1, &leap).unwrap();
        assert!(epoch_seconds_diff(back, tai) < 1e-8);
        let eop = table.at(tai, &leap).unwrap();
        let ut1_again = eop.ut1_at(tai);
        assert!(epoch_seconds_diff(ut1_again, ut1) < 1e-12);

        // Linear interpolation: the midpoint value is the mean of endpoints.
        let segment = rng.range_usize(0, 2);
        let day_a = samples[segment].mjd_utc - 51_544;
        let day_b = samples[segment + 1].mjd_utc - 51_544;
        let t_a = Epoch::<Tai>::new(day_a, leap.tai_minus_utc(day_a, 0.0).unwrap()).unwrap();
        let t_b = Epoch::<Tai>::new(day_b, leap.tai_minus_utc(day_b, 0.0).unwrap()).unwrap();
        let midpoint = t_a
            .checked_add(
                TimeDelta::from_seconds(t_b.difference(t_a).unwrap().to_seconds() * 0.5).unwrap(),
            )
            .unwrap();
        let eop_a = table.at(t_a, &leap).unwrap();
        let eop_b = table.at(t_b, &leap).unwrap();
        let eop_m = table.at(midpoint, &leap).unwrap();
        let mean = |a: f64, b: f64| 0.5 * (a + b);
        assert!(
            (eop_m.ut1_minus_tai() - mean(eop_a.ut1_minus_tai(), eop_b.ut1_minus_tai())).abs()
                < 1e-9
        );
        assert!(
            (eop_m.orientation().xp - mean(eop_a.orientation().xp, eop_b.orientation().xp)).abs()
                < 1e-12
        );
        assert!(
            (eop_m.orientation().yp - mean(eop_a.orientation().yp, eop_b.orientation().yp)).abs()
                < 1e-12
        );
    }
}

#[test]
fn iso_roundtrip_property() {
    let mut rng = Rng(0x2468_ace0_1357_bdf1);
    for _ in 0..5_000 {
        let year = rng.range_i64(i64::from(MIN_YEAR), i64::from(MAX_YEAR)) as i32;
        let month = rng.range_i64(1, 12) as u8;
        let day = rng.range_i64(
            1,
            i64::from(days_in_month(Calendar::Gregorian, year, month).unwrap()),
        ) as u8;
        let hour = rng.range_i64(0, 23) as u8;
        let minute = rng.range_i64(0, 59) as u8;
        let digits = rng.range_usize(0, 6) as u32;
        let scale = 10_u64.pow(digits);
        let frac = rng.next_u64() % scale;
        let second = 59.0 + frac as f64 / scale as f64;
        let tail_zero = second >= 60.0 && digits > 0;
        let _ = tail_zero;
        let second = if second >= 60.0 {
            59.0 + (scale - 1) as f64 / scale as f64
        } else {
            second
        };
        let datetime = CivilDateTime {
            date: CivilDate { year, month, day },
            hour,
            minute,
            second,
        };
        let mut buf = [0u8; 64];
        let len = datetime
            .format_iso8601(digits as u8, &mut buf)
            .expect("buffer fits");
        let text = core::str::from_utf8(&buf[..len]).unwrap();
        let (parsed, has_z) = parse_iso8601(text).unwrap();
        assert!(!has_z);
        assert_eq!(parsed.date, datetime.date, "text {text}");
        assert_eq!((parsed.hour, parsed.minute), (hour, minute));
        assert!((parsed.second - second).abs() < 1e-9, "text {text}");

        let epoch = Epoch::<Tt>::from_civil(Calendar::Gregorian, datetime).unwrap();
        let mut buf2 = [0u8; 64];
        let len2 = epoch
            .format_iso8601(Calendar::Gregorian, digits as u8, &mut buf2)
            .expect("buffer fits");
        assert_eq!(&buf[..len], &buf2[..len2]);
    }
}

#[test]
fn julian_date_bridge_property() {
    let mut rng = Rng(0xdead_0000_beef_1111);
    let start = ymd_to_mjd(Calendar::Gregorian, 1900, 1, 1).unwrap() - 51_544;
    let end = ymd_to_mjd(Calendar::Gregorian, 2100, 1, 1).unwrap() - 51_544;
    for _ in 0..2_000 {
        let day = rng.range_i64(start, end);
        let sec = rng.unit() * 86_400.0;
        let epoch = Epoch::<Tdb>::new(day, sec).unwrap();
        let jd = epoch.to_julian_date().unwrap();
        assert_eq!(jd.to_jd(), epoch.to_jd_f64());
        let back = Epoch::<Tdb>::from_julian_date(jd).unwrap();
        let err = epoch_seconds_diff(back, epoch);
        assert!(err < 5e-5, "single-f64 JD error {err} s");
    }
}
