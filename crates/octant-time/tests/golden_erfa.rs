//! Golden-vector checks against ERFA v2.0.1 and the design specification.

use octant_core::{JulianDate, Tdb as CoreTdb};
use octant_time::*;

fn tt(d1: f64, d2: f64) -> Epoch<Tt> {
    Epoch::<Tt>::from_jd_parts(d1, d2).expect("finite TT epoch")
}
fn tai(d1: f64, d2: f64) -> Epoch<Tai> {
    Epoch::<Tai>::from_jd_parts(d1, d2).expect("finite TAI epoch")
}
fn tcg(d1: f64, d2: f64) -> Epoch<Tcg> {
    Epoch::<Tcg>::from_jd_parts(d1, d2).expect("finite TCG epoch")
}
fn tcb(d1: f64, d2: f64) -> Epoch<Tcb> {
    Epoch::<Tcb>::from_jd_parts(d1, d2).expect("finite TCB epoch")
}
fn tdb(d1: f64, d2: f64) -> Epoch<Tdb> {
    Epoch::<Tdb>::from_jd_parts(d1, d2).expect("finite TDB epoch")
}
fn utc(d1: f64, d2: f64, leap: &LeapTable<'_>) -> Epoch<Utc> {
    Epoch::<Utc>::from_jd_parts(d1, d2, leap).expect("valid UTC epoch")
}

fn epoch_diff_seconds<S: UniformScale>(actual: Epoch<S>, expected: Epoch<S>) -> f64 {
    actual
        .difference(expected)
        .expect("representable difference")
        .to_seconds()
        .abs()
}

#[test]
fn tai_tt_golden() {
    // ERFA v2.0.1 t_erfa_c: t_taitt / t_tttai.
    let to_tt = tai(2_453_750.5, 0.892_482_639).to_tt();
    assert!(epoch_diff_seconds(to_tt, tt(2_453_750.5, 0.892_855_139)) < 1e-9);

    let to_tai = tt(2_453_750.5, 0.892_482_639).to_tai();
    assert!(epoch_diff_seconds(to_tai, tai(2_453_750.5, 0.892_110_139)) < 1e-9);

    // Exact offset and roundtrip across a day boundary.
    let x = Epoch::<Tai>::new(0, 86_399.5).expect("valid");
    let y = x.to_tt();
    assert_eq!(y.day(), 1);
    assert!((y.seconds_of_day() - 31.684).abs() < 1e-9);
    assert!(epoch_diff_seconds(y.to_tai(), x) == 0.0);
}

#[test]
fn tcg_tt_golden() {
    // ERFA v2.0.1 t_erfa_c: t_tttcg / t_tcgtt.
    let to_tcg = tt(2_453_750.5, 0.892_482_639).to_tcg();
    assert!(epoch_diff_seconds(to_tcg, tcg(2_453_750.5, 0.892_490_031_250_858_7)) < 1e-9);

    let to_tt = tcg(2_453_750.5, 0.892_862_531).to_tt();
    assert!(epoch_diff_seconds(to_tt, tt(2_453_750.5, 0.892_855_138_748_881_7)) < 1e-9);

    // Reference epoch: 1977-01-01 00:00:32.184 TT maps to the same label TCG.
    let reference_tt = tt(2_443_144.5, 32.184 / 86_400.0);
    let reference_tcg = reference_tt.to_tcg();
    assert!(epoch_diff_seconds(reference_tcg, tcg(2_443_144.5, 32.184 / 86_400.0)) < 1e-9);
}

#[test]
fn tdb_tcb_golden() {
    // ERFA v2.0.1 t_erfa_c: t_tcbtdb / t_tdbtcb.
    let to_tdb = tcb(2_453_750.5, 0.893_019_599).to_tdb();
    assert!(epoch_diff_seconds(to_tdb, tdb(2_453_750.5, 0.892_855_136_274_634_3)) < 1e-9);

    let to_tcb = tdb(2_453_750.5, 0.892_855_137).to_tcb();
    assert!(epoch_diff_seconds(to_tcb, tcb(2_453_750.5, 0.893_019_599_725_365_7)) < 1e-9);

    // TCB roundtrip through TDB.
    let reference = tdb(2_453_750.5, 0.892_855_137);
    assert!(epoch_diff_seconds(reference.to_tcb().to_tdb(), reference) < 1e-9);
}

#[test]
fn dtdb_geocentric_golden() {
    // ERFA v2.0.1 eraDtdb harness, geocentric (u = v = 0):
    // TT (2400000.5, 53736.0) -> -5.5412841609843899e-5 s.
    let epoch = tt(2_400_000.5, 53_736.0);
    let delta = tdb_minus_tt_geocentric(epoch);
    assert!((delta - (-5.541_284_160_984_39e-5)).abs() < 1e-13);

    let converted = epoch.to_tdb();
    let back = converted.to_tt();
    assert!(epoch_diff_seconds(back, epoch) < 1e-11);
}

#[test]
fn tdb_tt_roundtrip_and_monotonicity_grid() {
    // The Fairhead-Bretagnon model has an amplitude below 2 ms around
    // 1950-2050; roundtrips stay well under the 1 ns requirement.
    for year in [1800_i32, 1900, 1950, 2000, 2050, 2100, 2200] {
        let mjd = ymd_to_mjd(Calendar::Gregorian, year, 1, 1).expect("valid year") + 123;
        let day = mjd - 51_544;
        for &sec in &[0.0, 12345.678, 86399.9] {
            let t = Epoch::<Tt>::new(day, sec).expect("valid TT");
            let dt = tdb_minus_tt_geocentric(t);
            assert!(dt.abs() < 0.002, "TDB-TT amplitude {dt} in {year}");
            let back = t.to_tdb().to_tt();
            let err = epoch_diff_seconds(back, t);
            assert!(err < 1e-9, "roundtrip error {err} s in {year}");
            assert!(back.day() == day || (sec + dt).abs() > 86_390.0);
        }
    }

    // Monotonicity of TT -> TDB and TDB -> TT on one-second steps.
    let base = Epoch::<Tt>::new(2206, 40_000.0).expect("valid");
    let mut previous = base.to_tdb();
    for i in 1..=600_i64 {
        let next_tt = base
            .checked_add(TimeDelta::from_seconds(i as f64).expect("finite"))
            .expect("range");
        let next = next_tt.to_tdb();
        assert!(next > previous, "TT->TDB must be monotonic");
        assert!(epoch_diff_seconds(next, previous) - 1.0 < 1e-7);
        previous = next;
    }
    let mut previous_tt = base
        .checked_add(TimeDelta::from_seconds(100_000.0).expect("finite"))
        .expect("range")
        .to_tdb()
        .to_tt();
    for i in 1..=600_i64 {
        let x = base
            .checked_add(TimeDelta::from_seconds(100_000.0 + i as f64).expect("finite"))
            .expect("range")
            .to_tdb()
            .to_tt();
        assert!(x > previous_tt, "TDB->TT must be monotonic");
        previous_tt = x;
    }
}

const BUILTIN_IERS: LeapTable<'static> = LeapTable::iers();

#[test]
fn leap_table_builtin_offsets() {
    let leap = BUILTIN_IERS;
    assert_eq!(leap.id(), "IERS-Bulletin-C-2017");

    let day_of = |y: i32, m: u8, d: u8| ymd_to_mjd(Calendar::Gregorian, y, m, d).unwrap() - 51_544;
    let offset = |y: i32, m: u8, d: u8| leap.tai_minus_utc(day_of(y, m, d), 0.0).unwrap();

    assert!((offset(1972, 1, 1) - 10.0).abs() < 1e-12);
    assert!((offset(1972, 7, 1) - 11.0).abs() < 1e-12);
    assert!((offset(1999, 1, 1) - 32.0).abs() < 1e-12);
    assert!((offset(2006, 1, 1) - 33.0).abs() < 1e-12);
    assert!((offset(2017, 1, 1) - 37.0).abs() < 1e-12);
    assert!((offset(2024, 6, 1) - 37.0).abs() < 1e-12);

    // ERFA v2.0.1 eraDat drift-era values.
    assert!((offset(1960, 1, 1) - 0.943_482).abs() < 1e-12);
    assert!((offset(1966, 1, 1) - 4.313_17).abs() < 1e-12);
    assert!((offset(1968, 2, 1) - 6.185_682).abs() < 1e-12);

    let day_1960 = day_of(1960, 1, 1);
    assert_eq!(
        leap.tai_minus_utc(day_1960 - 1, 0.0),
        Err(TimeError::LeapSecondUnknown)
    );
    assert_eq!(
        leap.rate_per_day(day_1960 - 1),
        Err(TimeError::LeapSecondUnknown)
    );
    assert!(leap.rate_per_day(day_1960).unwrap() > 0.0);
    assert_eq!(leap.rate_per_day(day_of(1972, 1, 1)).unwrap(), 0.0);

    // 2016-12-31 is a leap day, 2017-01-01 and 2016-12-30 are not.
    let leap_day = day_of(2016, 12, 31);
    assert!(leap.is_leap_day(leap_day));
    assert_eq!(leap.day_length(leap_day), 86_401.0);
    assert!(!leap.is_leap_day(leap_day + 1));
    assert_eq!(leap.day_length(leap_day + 1), 86_400.0);
    assert!(!leap.is_leap_day(leap_day - 1));
}

#[test]
fn utc_tai_golden_and_leap_second_bundle() {
    let leap = LeapTable::iers();

    // ERFA v2.0.1 t_erfa_c: t_utctai / t_taiutc.
    let u = utc(2_453_750.5, 0.892_100_694, &leap);
    let expected_tai = tai(2_453_750.5, 0.892_482_638_444_444_4);
    assert!(epoch_diff_seconds(u.to_tai(&leap).unwrap(), expected_tai) < 1e-9);
    let expected_utc = utc(2_453_750.5, 0.892_100_694_555_555_6, &leap);
    let back = tai(2_453_750.5, 0.892_482_639).to_utc(&leap).unwrap();
    assert_eq!(back.day(), expected_utc.day());
    assert!((back.seconds_of_day() - expected_utc.seconds_of_day()).abs() < 1e-9);

    // 2016-12-31 23:59:59 -> TAI 2017-01-01 00:00:35.
    let u59 = Epoch::<Utc>::parse_utc_iso8601("2016-12-31T23:59:59Z", &leap).unwrap();
    let t59 = u59.to_tai(&leap).unwrap();
    assert_eq!((t59.day(), t59.seconds_of_day()), (6210, 35.0));

    let u60 = Epoch::<Utc>::parse_utc_iso8601("2016-12-31T23:59:60.0", &leap).unwrap();
    let t60 = u60.to_tai(&leap).unwrap();
    assert_eq!((t60.day(), t60.seconds_of_day()), (6210, 36.0));

    let u605 = Epoch::<Utc>::parse_utc_iso8601("2016-12-31T23:59:60.5", &leap).unwrap();
    let t605 = u605.to_tai(&leap).unwrap();
    assert_eq!((t605.day(), t605.seconds_of_day()), (6210, 36.5));

    let u0 = Epoch::<Utc>::parse_utc_iso8601("2017-01-01T00:00:00Z", &leap).unwrap();
    let t0 = u0.to_tai(&leap).unwrap();
    assert_eq!((t0.day(), t0.seconds_of_day()), (6210, 37.0));

    // Reverse conversions preserve the leap second.
    for (t, expected) in [
        (t59, ("2016-12-31", 23u8, 59u8, 59.0)),
        (t60, ("2016-12-31", 23, 59, 60.0)),
        (t605, ("2016-12-31", 23, 59, 60.5)),
        (t0, ("2017-01-01", 0, 0, 0.0)),
    ] {
        let civil = t
            .to_utc(&leap)
            .unwrap()
            .to_civil(Calendar::Gregorian, &leap)
            .unwrap();
        assert_eq!(
            (civil.date.year, civil.date.month, civil.date.day),
            if expected.0 == "2016-12-31" {
                (2016, 12, 31)
            } else {
                (2017, 1, 1)
            }
        );
        assert_eq!((civil.hour, civil.minute), (expected.1, expected.2));
        assert!((civil.second - expected.3).abs() < 1e-9);
    }

    // Non-leap ordinary day and unconfirmed future day errors.
    assert_eq!(
        Epoch::<Utc>::parse_utc_iso8601("2016-12-30T23:59:60", &leap),
        Err(TimeError::NotLeapSecond)
    );
    assert_eq!(
        Epoch::<Utc>::parse_utc_iso8601("2017-01-01T23:59:60", &leap),
        Err(TimeError::LeapSecondUnknown)
    );
    assert_eq!(
        Epoch::<Utc>::parse_utc_iso8601("2020-06-30T23:59:60.5Z", &leap),
        Err(TimeError::LeapSecondUnknown)
    );
    assert_eq!(
        Epoch::<Utc>::parse_utc_iso8601("1959-12-31T23:59:59Z", &leap),
        Err(TimeError::LeapSecondUnknown)
    );

    // `sec == 86401` on a leap day carries to the next UTC day.
    let leap_day = ymd_to_mjd(Calendar::Gregorian, 2016, 12, 31).unwrap() - 51_544;
    let carried = Epoch::<Utc>::new(leap_day, 86_401.0, &leap).unwrap();
    assert_eq!(
        (carried.day(), carried.seconds_of_day()),
        (leap_day + 1, 0.0)
    );

    // Adding SI seconds crosses 23:59:59 -> 23:59:60 -> 00:00:00.
    let one = TimeDelta::from_seconds(1.0).unwrap();
    let step1 = u59.checked_add_utc(one, &leap).unwrap();
    assert_eq!((step1.day(), step1.seconds_of_day()), (leap_day, 86_400.0));
    let step2 = step1.checked_add_utc(one, &leap).unwrap();
    assert_eq!((step2.day(), step2.seconds_of_day()), (leap_day + 1, 0.0));
    let diff = step2.difference_utc(u59, &leap).unwrap();
    assert!((diff.to_seconds() - 2.0).abs() < 1e-12);
}

#[test]
fn utc_drift_era_conversion() {
    let leap = LeapTable::iers();
    let day = ymd_to_mjd(Calendar::Gregorian, 1966, 1, 1).unwrap() - 51_544;
    let u = Epoch::<Utc>::new(day, 0.0, &leap).unwrap();
    let t = u.to_tai(&leap).unwrap();
    let expected = leap.tai_minus_utc(day, 0.0).unwrap();
    assert_eq!(t.day(), day);
    assert!((t.seconds_of_day() - expected).abs() < 1e-12);
    let back = t.to_utc(&leap).unwrap();
    assert_eq!(back.day(), day);
    assert!(back.seconds_of_day().abs() < 1e-9);
}

#[test]
fn custom_leap_table_validation_and_future_leap() {
    let entry = |mjd, offset| LeapEntry {
        mjd,
        ref_mjd: mjd,
        offset_at_ref: offset,
        rate_per_day: 0.0,
    };
    assert_eq!(
        LeapTable::new(&[], "x").err(),
        Some(TimeError::InvalidTable)
    );
    assert_eq!(
        LeapTable::new(&[entry(57_754, 37.0)], "").err(),
        Some(TimeError::InvalidTable)
    );
    assert_eq!(
        LeapTable::new(&[entry(57_754, 37.0), entry(57_754, 38.0)], "dup").err(),
        Some(TimeError::InvalidTable)
    );
    let nan_entry = LeapEntry {
        mjd: 57_754,
        ref_mjd: 57_754,
        offset_at_ref: f64::NAN,
        rate_per_day: 0.0,
    };
    assert_eq!(
        LeapTable::new(&[nan_entry], "nan").err(),
        Some(TimeError::InvalidTable)
    );

    // A caller-supplied future leap second at the end of 2019.
    let mjd_2020 = ymd_to_mjd(Calendar::Gregorian, 2020, 1, 1).unwrap();
    let entries = [entry(57_754, 37.0), entry(mjd_2020, 38.0)];
    let custom = LeapTable::new(&entries, "test-future-2020").unwrap();
    let leap_day = mjd_2020 - 51_544 - 1;
    assert!(custom.is_leap_day(leap_day));
    let u = Epoch::<Utc>::parse_utc_iso8601("2019-12-31T23:59:60.25Z", &custom).unwrap();
    let t = u.to_tai(&custom).unwrap();
    // TAI - UTC on the leap day is 37, so 23:59:60.25 -> next day 37.25.
    assert_eq!((t.day(), t.seconds_of_day()), (leap_day + 1, 37.25));
}

#[test]
fn eop_interpolation_and_leap_continuity() {
    let leap = LeapTable::iers();
    let mjd_2016 = ymd_to_mjd(Calendar::Gregorian, 2016, 12, 31).unwrap();
    let mjd_2017 = ymd_to_mjd(Calendar::Gregorian, 2017, 1, 1).unwrap();
    let samples = [
        EopSample {
            mjd_utc: mjd_2016,
            ut1_minus_utc: -0.4,
            xp: 1.0e-7,
            yp: 2.0e-7,
            dx: 3.0e-9,
            dy: 4.0e-9,
        },
        EopSample {
            mjd_utc: mjd_2017,
            ut1_minus_utc: 0.6,
            xp: 1.2e-7,
            yp: 2.4e-7,
            dx: 3.6e-9,
            dy: 4.8e-9,
        },
    ];
    let table = EopTable::new(&samples, "synthetic-2016-2017").unwrap();
    assert_eq!(table.id(), "synthetic-2016-2017");

    // Sample TAI instants: (6209, 36) and (6210, 37), 86401 s apart.
    let first_tai = Epoch::<Tai>::new(6209, 36.0).unwrap(); // 2016-12-31 00:00:36 TAI
    let last_tai = Epoch::<Tai>::new(6210, 37.0).unwrap(); // 2017-01-01 00:00:37 TAI
    let e0 = table.at(first_tai, &leap).unwrap();
    let e1 = table.at(last_tai, &leap).unwrap();
    assert!((e0.ut1_minus_tai() + 36.4).abs() < 1e-12);
    assert!((e1.ut1_minus_tai() + 36.4).abs() < 1e-12);
    assert!((e0.orientation().xp - 1.0e-7).abs() < 1e-15);
    assert!((e1.orientation().xp - 1.2e-7).abs() < 1e-15);

    // Strict coverage.
    let before = first_tai
        .checked_sub(TimeDelta::from_seconds(1e-3).unwrap())
        .unwrap();
    let after = last_tai
        .checked_add(TimeDelta::from_seconds(1e-3).unwrap())
        .unwrap();
    assert_eq!(table.at(before, &leap), Err(TimeError::MissingEop));
    assert_eq!(table.at(after, &leap), Err(TimeError::MissingEop));
    assert_eq!(table.tai_to_ut1(after, &leap), Err(TimeError::MissingEop));

    // Continuity across the leap second: UT1 increases by exactly the TAI
    // interval because UT1-TAI is constant here.
    let u_before = Epoch::<Utc>::parse_utc_iso8601("2016-12-31T23:59:59.5", &leap).unwrap();
    let u_after = Epoch::<Utc>::parse_utc_iso8601("2016-12-31T23:59:60.5", &leap).unwrap();
    let ut1_before = table
        .tai_to_ut1(u_before.to_tai(&leap).unwrap(), &leap)
        .unwrap();
    let ut1_after = table
        .tai_to_ut1(u_after.to_tai(&leap).unwrap(), &leap)
        .unwrap();
    assert!((ut1_after.difference(ut1_before).unwrap().to_seconds() - 1.0).abs() < 1e-9);

    // Roundtrip TAI <-> UT1 inside the table interval.
    for offset in [0.0, 1.0, 43_200.0, 86_399.0, 86_400.5] {
        let t = first_tai
            .checked_add(TimeDelta::from_seconds(offset).unwrap())
            .unwrap();
        let ut1 = table.tai_to_ut1(t, &leap).unwrap();
        let back = table.ut1_to_tai(ut1, &leap).unwrap();
        let err = epoch_diff_seconds(back, t);
        assert!(err < 1e-9, "UT1->TAI inverse error {err} s at +{offset}");
        assert!(table.at(t, &leap).unwrap().ut1_minus_tai() + 36.4 < 1e-12);
    }

    // UTC -> UT1 -> UTC via TAI.
    let utc0 = Epoch::<Utc>::parse_utc_iso8601("2016-12-31T12:00:00Z", &leap).unwrap();
    let ut1 = utc0.to_ut1(&leap, &table).unwrap();
    let utc1 = ut1.to_utc(&leap, &table).unwrap();
    assert_eq!(utc1.day(), utc0.day());
    assert!((utc1.seconds_of_day() - utc0.seconds_of_day()).abs() < 1e-9);
}

#[test]
fn eop_table_validation_and_single_sample() {
    let sample = EopSample {
        mjd_utc: 57_754,
        ut1_minus_utc: 0.1,
        xp: 0.0,
        yp: 0.0,
        dx: 0.0,
        dy: 0.0,
    };
    assert_eq!(EopTable::new(&[], "x").err(), Some(TimeError::InvalidTable));
    assert_eq!(
        EopTable::new(&[sample], "").err(),
        Some(TimeError::InvalidTable)
    );
    let mut nan = sample;
    nan.ut1_minus_utc = f64::NAN;
    assert_eq!(
        EopTable::new(&[nan], "nan").err(),
        Some(TimeError::InvalidTable)
    );
    let mut second = sample;
    second.mjd_utc = 57_754;
    assert_eq!(
        EopTable::new(&[sample, second], "dup").err(),
        Some(TimeError::InvalidTable)
    );

    let leap = LeapTable::iers();
    let single = [sample];
    let table = EopTable::new(&single, "single").unwrap();
    // 2017-01-01 00:00:37 TAI is the single sample instant.
    let sample_tai = Epoch::<Tai>::new(6210, 37.0).unwrap();
    let eop = table.at(sample_tai, &leap).unwrap();
    assert!((eop.ut1_minus_tai() - (0.1 - 37.0)).abs() < 1e-12);
    let nearby = sample_tai
        .checked_add(TimeDelta::from_seconds(0.1).unwrap())
        .unwrap();
    assert_eq!(table.at(nearby, &leap), Err(TimeError::MissingEop));
}

#[test]
fn julian_date_bridge() {
    let j2000 = Epoch::<Tdb>::J2000.to_julian_date().unwrap();
    assert_eq!(j2000, JulianDate::<CoreTdb>::J2000);
    assert_eq!(j2000.to_jd(), 2_451_545.0);

    let restored = Epoch::<Tdb>::from_julian_date(j2000).unwrap();
    assert_eq!(restored, Epoch::<Tdb>::J2000);

    // A general epoch loses only the single-f64 JD rounding (~40 us).
    let epoch = tdb(2_453_750.5, 0.892_855_136_274_634_3);
    let jd = epoch.to_julian_date().unwrap();
    let back = Epoch::<Tdb>::from_julian_date(jd).unwrap();
    let err = epoch_diff_seconds(back, epoch);
    assert!(err < 5e-5, "single-f64 JD roundtrip error {err} s");

    let nan_jd = JulianDate::<CoreTdb>::from_jd_unchecked(f64::NAN);
    assert_eq!(
        Epoch::<Tdb>::from_julian_date(nan_jd),
        Err(TimeError::NonFinite)
    );
    let inf_jd = JulianDate::<CoreTdb>::from_jd_unchecked(f64::INFINITY);
    assert_eq!(
        Epoch::<Tdb>::from_julian_date(inf_jd),
        Err(TimeError::NonFinite)
    );
}
