//! Calendar, normalization, time-delta and ISO 8601 tests.

use octant_time::*;

fn fmt(datetime: CivilDateTime, digits: u8) -> String {
    let mut buf = [0u8; 64];
    let len = datetime
        .format_iso8601(digits, &mut buf)
        .expect("format fits");
    String::from_utf8(buf[..len].to_vec()).expect("ASCII")
}

fn fmt_uniform<S: UniformScale>(epoch: Epoch<S>, cal: Calendar, digits: u8) -> String {
    let mut buf = [0u8; 64];
    let len = epoch
        .format_iso8601(cal, digits, &mut buf)
        .expect("format fits");
    String::from_utf8(buf[..len].to_vec()).expect("ASCII")
}

fn fmt_utc(epoch: Epoch<Utc>, leap: &LeapTable<'_>, digits: u8) -> String {
    let mut buf = [0u8; 64];
    let len = epoch
        .format_utc_iso8601(leap, digits, &mut buf)
        .expect("format fits");
    String::from_utf8(buf[..len].to_vec()).expect("ASCII")
}

#[test]
fn calendar_known_dates_and_leap_years() {
    assert!(!is_leap_year(Calendar::Gregorian, 1900));
    assert!(is_leap_year(Calendar::Gregorian, 2000));
    assert!(!is_leap_year(Calendar::Gregorian, 2100));
    assert!(is_leap_year(Calendar::Julian, 1900));
    assert!(is_leap_year(Calendar::Julian, 1500));
    assert!(is_leap_year(Calendar::Gregorian, 0));

    assert_eq!(ymd_to_mjd(Calendar::Gregorian, 1858, 11, 17).unwrap(), 0);
    assert_eq!(ymd_to_mjd(Calendar::Gregorian, 1970, 1, 1).unwrap(), 40_587);
    assert_eq!(ymd_to_mjd(Calendar::Gregorian, 2000, 1, 1).unwrap(), 51_544);
    assert_eq!(ymd_to_mjd(Calendar::Gregorian, 1972, 1, 1).unwrap(), 41_317);
    assert_eq!(ymd_to_mjd(Calendar::Gregorian, 1977, 1, 1).unwrap(), 43_144);
    assert_eq!(ymd_to_mjd(Calendar::Gregorian, 2017, 1, 1).unwrap(), 57_754);

    // Historical reform dates are adjacent in the two calendars.
    let gregorian_reform = ymd_to_mjd(Calendar::Gregorian, 1582, 10, 15).unwrap();
    let julian_reform = ymd_to_mjd(Calendar::Julian, 1582, 10, 4).unwrap();
    assert_eq!(gregorian_reform, -100_840);
    assert_eq!(julian_reform, -100_841);
    assert_eq!(gregorian_reform, julian_reform + 1);
    assert_eq!(GREGORIAN_REFORM_MJD, gregorian_reform);

    assert_eq!(
        mjd_to_ymd(Calendar::Gregorian, 51_544).unwrap(),
        CivilDate {
            year: 2000,
            month: 1,
            day: 1
        }
    );
    assert_eq!(
        mjd_to_ymd(Calendar::Gregorian, -100_840).unwrap(),
        CivilDate {
            year: 1582,
            month: 10,
            day: 15
        }
    );
    assert_eq!(
        mjd_to_ymd(Calendar::Julian, -100_841).unwrap(),
        CivilDate {
            year: 1582,
            month: 10,
            day: 4
        }
    );

    assert_eq!(days_in_month(Calendar::Gregorian, 1900, 2).unwrap(), 28);
    assert_eq!(days_in_month(Calendar::Gregorian, 2000, 2).unwrap(), 29);
    assert_eq!(days_in_month(Calendar::Gregorian, 2100, 2).unwrap(), 28);
    assert_eq!(days_in_month(Calendar::Julian, 1900, 2).unwrap(), 29);
    assert_eq!(days_in_month(Calendar::Gregorian, 2000, 12).unwrap(), 31);
    assert_eq!(days_in_month(Calendar::Gregorian, 2000, 4).unwrap(), 30);

    assert_eq!(
        ymd_to_mjd(Calendar::Gregorian, 1900, 2, 29),
        Err(TimeError::InvalidCalendarDate)
    );
    assert_eq!(
        ymd_to_mjd(Calendar::Gregorian, 2100, 2, 29),
        Err(TimeError::InvalidCalendarDate)
    );
    assert!(ymd_to_mjd(Calendar::Julian, 1900, 2, 29).is_ok());
    assert_eq!(
        ymd_to_mjd(Calendar::Gregorian, 2000, 0, 1),
        Err(TimeError::InvalidCalendarDate)
    );
    assert_eq!(
        ymd_to_mjd(Calendar::Gregorian, 2000, 13, 1),
        Err(TimeError::InvalidCalendarDate)
    );
    assert_eq!(
        ymd_to_mjd(Calendar::Gregorian, 2000, 1, 0),
        Err(TimeError::InvalidCalendarDate)
    );
    assert_eq!(
        ymd_to_mjd(Calendar::Gregorian, 2000, 1, 32),
        Err(TimeError::InvalidCalendarDate)
    );
    assert_eq!(
        ymd_to_mjd(Calendar::Gregorian, -4800, 1, 1),
        Err(TimeError::OutOfRange)
    );
    assert_eq!(
        ymd_to_mjd(Calendar::Gregorian, 10_000, 1, 1),
        Err(TimeError::OutOfRange)
    );
    assert_eq!(
        mjd_to_ymd(Calendar::Gregorian, -2_431_740),
        Err(TimeError::OutOfRange)
    );
    assert_eq!(
        mjd_to_ymd(Calendar::Gregorian, 2_973_484),
        Err(TimeError::OutOfRange)
    );
    assert_eq!(
        mjd_to_ymd(Calendar::Gregorian, -2_431_739).unwrap(),
        CivilDate {
            year: -4799,
            month: 1,
            day: 1
        }
    );
    assert_eq!(
        mjd_to_ymd(Calendar::Gregorian, 2_973_483).unwrap(),
        CivilDate {
            year: 9999,
            month: 12,
            day: 31
        }
    );
    assert_eq!(
        days_in_month(Calendar::Gregorian, 2000, 13),
        Err(TimeError::InvalidCalendarDate)
    );
    assert_eq!(
        days_in_month(Calendar::Gregorian, 10_000, 1),
        Err(TimeError::OutOfRange)
    );
}

#[test]
fn calendar_roundtrip_grid() {
    for cal in [Calendar::Gregorian, Calendar::Julian] {
        // Dense grid across the supported range (prime stride).
        let mut mjd = -2_431_739_i64;
        while mjd <= 2_973_483 {
            let date = mjd_to_ymd(cal, mjd).unwrap();
            let back = ymd_to_mjd(cal, date.year, date.month, date.day).unwrap();
            assert_eq!(back, mjd, "{cal:?} MJD {mjd} -> {date:?}");
            mjd += 997;
        }
        for (year, month, day) in [
            (-4799, 1, 1),
            (-4799, 12, 31),
            (-1, 2, 29),
            (0, 2, 29),
            (1, 1, 1),
            (1582, 10, 4),
            (1900, 2, 28),
            (2000, 2, 29),
            (9999, 12, 31),
        ] {
            if let Ok(mjd) = ymd_to_mjd(cal, year, month, day) {
                let date = mjd_to_ymd(cal, mjd).unwrap();
                assert_eq!((date.year, date.month, date.day), (year, month, day));
            }
        }
    }
}

#[test]
fn epoch_normalization_and_constructors() {
    let e = Epoch::<Tai>::new(0, -1.0).unwrap();
    assert_eq!((e.day(), e.seconds_of_day()), (-1, 86_399.0));
    let e = Epoch::<Tai>::new(0, 86_400.0).unwrap();
    assert_eq!((e.day(), e.seconds_of_day()), (1, 0.0));
    let e = Epoch::<Tai>::new(0, -0.0).unwrap();
    assert_eq!(e.seconds_of_day().to_bits(), 0_f64.to_bits());
    assert_eq!(Epoch::<Tai>::new(0, f64::NAN), Err(TimeError::NonFinite));
    assert_eq!(
        Epoch::<Tai>::new(0, f64::INFINITY),
        Err(TimeError::NonFinite)
    );
    assert_eq!(
        Epoch::<Tai>::new(MAX_DAY + 1, 0.0),
        Err(TimeError::OutOfRange)
    );
    assert_eq!(
        Epoch::<Tai>::new(MAX_DAY, 86_400.0),
        Err(TimeError::OutOfRange)
    );
    assert_eq!(Epoch::<Tai>::new(MIN_DAY, -0.1), Err(TimeError::OutOfRange));
    assert!(Epoch::<Tai>::new(MAX_DAY, 86_399.0).is_ok());

    assert_eq!(
        Epoch::<Tt>::from_j2000_seconds(0.0).unwrap(),
        Epoch::<Tt>::J2000
    );
    let origin = Epoch::<Tt>::from_j2000_seconds(-43_200.0).unwrap();
    assert_eq!((origin.day(), origin.seconds_of_day()), (0, 0.0));
    let mjd = Epoch::<Ut1>::from_mjd(51_544.5).unwrap();
    assert_eq!((mjd.day(), mjd.seconds_of_day()), (0, 43_200.0));
    let mjd = Epoch::<Ut1>::from_mjd(51_544.0).unwrap();
    assert_eq!((mjd.day(), mjd.seconds_of_day()), (0, 0.0));
    assert_eq!(Epoch::<Ut1>::from_mjd(f64::NAN), Err(TimeError::NonFinite));
    assert_eq!(Epoch::<Ut1>::from_mjd(1.0e30), Err(TimeError::OutOfRange));

    let j2000 = Epoch::<Tt>::from_jd_parts(2_451_545.0, 0.0).unwrap();
    assert_eq!(j2000, Epoch::<Tt>::J2000);
    assert_eq!(j2000.julian_centuries(), 0.0);
    assert_eq!(j2000.julian_millennia(), 0.0);
    assert_eq!(j2000.to_jd_f64(), 2_451_545.0);
    let (d1, d2) = j2000.jd_parts();
    assert_eq!((d1, d2), (2_451_544.5, 0.5));
    assert_eq!(
        Epoch::<Tt>::from_jd_parts(2_451_545.0, f64::NAN),
        Err(TimeError::NonFinite)
    );
    assert_eq!(
        Epoch::<Tt>::from_jd_parts(2_451_545.0, f64::INFINITY),
        Err(TimeError::NonFinite)
    );
    assert_eq!(
        Epoch::<Tt>::from_jd_parts(1.0e30, 0.0),
        Err(TimeError::OutOfRange)
    );

    // Arbitrary ERFA-style splitting gives the same two-part epoch.
    let split_a = Epoch::<Tt>::from_jd_parts(2_400_000.5, 53_736.0).unwrap();
    let split_b = Epoch::<Tt>::from_jd_parts(2_451_544.5, 2_192.0).unwrap();
    assert_eq!(split_a, split_b);
    assert_eq!((split_a.day(), split_a.seconds_of_day()), (2192, 0.0));

    let split = Epoch::<Tt>::from_jd_parts(2_400_000.5, 50_123.999_9).unwrap();
    assert_eq!(split.day(), -1421);
    assert!((split.seconds_of_day() - 86_391.36).abs() < 1e-6);

    let split = Epoch::<Tt>::from_jd_parts(2_451_545.0, -1_421.3).unwrap();
    assert_eq!(split.day(), -1421);
    assert!((split.seconds_of_day() - 17_280.0).abs() < 1e-6);

    let century = Epoch::<Tt>::new(36_525, 43_200.0).unwrap();
    assert_eq!(century.julian_centuries(), 1.0);
    assert_eq!(century.julian_millennia(), 0.1);

    // Ordering is only between epochs of the same scale.
    let a = Epoch::<Tt>::new(0, 1.0).unwrap();
    let b = Epoch::<Tt>::new(0, 2.0).unwrap();
    let c = Epoch::<Tt>::new(1, 0.0).unwrap();
    assert!(a < b && b < c && a < c);
    assert_eq!(a, a);
    assert_eq!(a.scale_name(), "TT");
}

#[test]
fn time_delta_arithmetic_and_difference() {
    assert_eq!(TimeDelta::ZERO.to_seconds(), 0.0);
    assert_eq!(TimeDelta::from_seconds(f64::NAN), Err(TimeError::NonFinite));
    assert_eq!(
        TimeDelta::from_seconds(f64::INFINITY),
        Err(TimeError::NonFinite)
    );
    assert_eq!(TimeDelta::from_seconds(1.0e30), Err(TimeError::OutOfRange));

    let quarter = TimeDelta::from_seconds(0.25).unwrap();
    let neg_quarter = TimeDelta::from_seconds(-0.25).unwrap();
    assert_eq!(quarter.neg(), neg_quarter);
    assert_eq!(neg_quarter.neg(), quarter);
    assert_eq!(quarter.to_seconds(), 0.25);
    assert_eq!(neg_quarter.to_seconds(), -0.25);
    assert!((neg_quarter.checked_add(quarter).unwrap().to_seconds()).abs() < 1e-16);

    let a = TimeDelta::from_seconds(123.75).unwrap();
    let b = TimeDelta::from_seconds(-0.5).unwrap();
    let sum = a.checked_add(b).unwrap();
    assert_eq!(sum.to_seconds(), 123.25);
    let diff = a.checked_sub(b).unwrap();
    assert_eq!(diff.to_seconds(), 124.25);
    assert_eq!(
        TimeDelta::from_seconds(1.0e20).unwrap_err(),
        TimeError::OutOfRange
    );

    let e0 = Epoch::<Tt>::new(100, 10.5).unwrap();
    let dt = TimeDelta::from_seconds(90_000.25).unwrap();
    let e1 = e0.checked_add(dt).unwrap();
    let back = e1.checked_sub(dt).unwrap();
    assert_eq!(back, e0);
    assert!((e1.difference(e0).unwrap().to_seconds() - 90_000.25).abs() < 1e-9);
    assert!((e0.difference(e1).unwrap().to_seconds() + 90_000.25).abs() < 1e-9);
    assert_eq!(
        Epoch::<Tt>::new(MAX_DAY, 86_000.0)
            .unwrap()
            .checked_add(TimeDelta::from_seconds(1000.0).unwrap()),
        Err(TimeError::OutOfRange)
    );
}

#[test]
fn iso8601_parse_and_format() {
    let (dt, has_z) = parse_iso8601("2000-01-01T12:00:00Z").unwrap();
    assert!(has_z);
    assert_eq!(
        dt,
        CivilDateTime {
            date: CivilDate {
                year: 2000,
                month: 1,
                day: 1
            },
            hour: 12,
            minute: 0,
            second: 0.0
        }
    );
    let (dt, has_z) = parse_iso8601("2000-01-01 12:00:00.123456789").unwrap();
    assert!(!has_z);
    assert!((dt.second - 0.123_456_789).abs() < 1e-15);
    let (dt, has_z) = parse_iso8601("-0001-12-31T23:59:59.5").unwrap();
    assert!(!has_z);
    assert_eq!(dt.date.year, -1);
    assert!((dt.second - 59.5).abs() < 1e-15);
    assert_eq!(fmt(dt, 1), "-0001-12-31T23:59:59.5");
    assert_eq!(dt.to_string(), "-0001-12-31T23:59:59.5");
    let (dt, _) = parse_iso8601("0000-02-29T00:00:00").unwrap();
    assert_eq!(dt.date.year, 0);

    assert_eq!(
        parse_iso8601("1900-02-29T00:00:00"),
        Err(TimeError::InvalidCalendarDate)
    );
    assert_eq!(
        parse_iso8601("2000-13-01T00:00:00"),
        Err(TimeError::InvalidCalendarDate)
    );
    assert_eq!(
        parse_iso8601("2000-00-01T00:00:00"),
        Err(TimeError::InvalidCalendarDate)
    );
    assert_eq!(
        parse_iso8601("2000-01-32T00:00:00"),
        Err(TimeError::InvalidCalendarDate)
    );
    assert_eq!(
        parse_iso8601("2000-01-01T24:00:00"),
        Err(TimeError::InvalidTime)
    );
    assert_eq!(
        parse_iso8601("2000-01-01T23:60:00"),
        Err(TimeError::InvalidTime)
    );
    assert_eq!(
        parse_iso8601("2000-01-01T23:59:61"),
        Err(TimeError::InvalidTime)
    );
    assert_eq!(
        parse_iso8601("2000-01-01T00:00:00+03:00"),
        Err(TimeError::InvalidFormat)
    );
    assert_eq!(
        parse_iso8601("2000-01-01T00:00:00.Z"),
        Err(TimeError::InvalidFormat)
    );
    assert_eq!(
        parse_iso8601("2000-01-01T00:00:00.1234567890"),
        Err(TimeError::InvalidFormat)
    );
    assert_eq!(
        parse_iso8601("2000-01-01t00:00:00z"),
        Err(TimeError::InvalidFormat)
    );
    assert_eq!(
        parse_iso8601("2000-W01-1T00:00:00"),
        Err(TimeError::InvalidFormat)
    );
    assert_eq!(
        parse_iso8601("2000-01-01T00:00:00 trailing"),
        Err(TimeError::InvalidFormat)
    );
    assert_eq!(parse_iso8601(""), Err(TimeError::InvalidFormat));
    // Generic parser admits a syntactic second 60; UTC validation rejects it.
    let (leap_syntax, _) = parse_iso8601("2016-12-31T23:59:60.5").unwrap();
    assert!((leap_syntax.second - 60.5).abs() < 1e-15);

    let leap = LeapTable::iers();
    let u = Epoch::<Utc>::parse_utc_iso8601("2016-12-31T23:59:60.5Z", &leap).unwrap();
    assert_eq!(fmt_utc(u, &leap, 1), "2016-12-31T23:59:60.5Z");
    assert_eq!(fmt_utc(u, &leap, 3), "2016-12-31T23:59:60.500Z");
    assert_eq!(fmt_utc(u, &leap, 0), "2017-01-01T00:00:00Z");
    let u = Epoch::<Utc>::parse_utc_iso8601("2016-12-31T23:59:60.4Z", &leap).unwrap();
    assert_eq!(fmt_utc(u, &leap, 0), "2016-12-31T23:59:60Z");

    let ordinary = Epoch::<Utc>::parse_utc_iso8601("2016-12-30T23:59:59.6Z", &leap).unwrap();
    assert_eq!(fmt_utc(ordinary, &leap, 0), "2016-12-31T00:00:00Z");
    let ordinary = Epoch::<Utc>::parse_utc_iso8601("2016-12-31T12:34:56.789Z", &leap).unwrap();
    assert_eq!(fmt_utc(ordinary, &leap, 3), "2016-12-31T12:34:56.789Z");
    assert_eq!(fmt_utc(ordinary, &leap, 6), "2016-12-31T12:34:56.789000Z");
    assert_eq!(fmt_utc(ordinary, &leap, 2), "2016-12-31T12:34:56.79Z");

    // Buffer size and frac-digits range checks.
    let mut tiny = [0u8; 10];
    assert_eq!(
        ordinary.format_utc_iso8601(&leap, 3, &mut tiny),
        Err(TimeError::OutOfRange)
    );
    let mut buf = [0u8; 64];
    assert_eq!(
        ordinary.format_utc_iso8601(&leap, 10, &mut buf),
        Err(TimeError::OutOfRange)
    );

    // CivilDateTime formatting into a buffer and Display.
    let datetime = CivilDateTime {
        date: CivilDate {
            year: 2000,
            month: 1,
            day: 1,
        },
        hour: 12,
        minute: 0,
        second: 0.5,
    };
    assert_eq!(fmt(datetime, 3), "2000-01-01T12:00:00.500");
    assert_eq!(datetime.to_string(), "2000-01-01T12:00:00.5");
    let rounded = CivilDateTime {
        date: CivilDate {
            year: 1999,
            month: 12,
            day: 31,
        },
        hour: 23,
        minute: 59,
        second: 59.9999,
    };
    assert_eq!(fmt(rounded, 0), "2000-01-01T00:00:00");

    // Uniform scale Display/format.
    let j2000 = Epoch::<Tt>::from_jd_parts(2_451_545.0, 0.0).unwrap();
    assert_eq!(
        fmt_uniform(j2000, Calendar::Gregorian, 0),
        "2000-01-01T12:00:00"
    );
    assert_eq!(
        fmt_uniform(j2000, Calendar::Gregorian, 3),
        "2000-01-01T12:00:00.000"
    );
    let civil = j2000.to_civil(Calendar::Gregorian).unwrap();
    assert_eq!((civil.date.year, civil.hour, civil.minute), (2000, 12, 0));
    assert_eq!(
        Epoch::<Tt>::from_civil(Calendar::Gregorian, civil).unwrap(),
        j2000
    );
    let julian = Epoch::<Tt>::from_civil(
        Calendar::Julian,
        CivilDateTime {
            date: CivilDate {
                year: 1582,
                month: 10,
                day: 4,
            },
            hour: 0,
            minute: 0,
            second: 0.0,
        },
    )
    .unwrap();
    assert_eq!(
        fmt_uniform(julian, Calendar::Julian, 0),
        "1582-10-04T00:00:00"
    );
    assert_eq!(
        fmt_uniform(julian, Calendar::Gregorian, 0),
        "1582-10-14T00:00:00"
    );

    // UTC civil conversion around a leap second.
    let leap_day = Epoch::<Utc>::parse_utc_iso8601("2016-12-31T23:59:60.25", &leap).unwrap();
    let civil = leap_day.to_civil(Calendar::Gregorian, &leap).unwrap();
    assert_eq!((civil.hour, civil.minute), (23, 59));
    assert!((civil.second - 60.25).abs() < 1e-12);
    assert_eq!(
        Epoch::<Utc>::from_civil(Calendar::Gregorian, civil, &leap).unwrap(),
        leap_day
    );
    let invalid = CivilDateTime {
        date: CivilDate {
            year: 2016,
            month: 12,
            day: 31,
        },
        hour: 12,
        minute: 0,
        second: 60.0,
    };
    assert_eq!(
        Epoch::<Utc>::from_civil(Calendar::Gregorian, invalid, &leap),
        Err(TimeError::InvalidTime)
    );
    let invalid_uniform = CivilDateTime {
        date: CivilDate {
            year: 2000,
            month: 1,
            day: 1,
        },
        hour: 0,
        minute: 0,
        second: 60.0,
    };
    assert_eq!(
        Epoch::<Tt>::from_civil(Calendar::Gregorian, invalid_uniform),
        Err(TimeError::InvalidTime)
    );
    assert_eq!(
        Epoch::<Utc>::from_jd_parts(2_453_750.5, 0.892_100_694, &leap)
            .unwrap()
            .day(),
        2206
    );
    assert_eq!(Epoch::<Utc>::from_mjd(57_754.0, &leap).unwrap().day(), 6210);
    assert_eq!(
        Epoch::<Utc>::new(6209, 86_400.0, &leap)
            .unwrap()
            .seconds_of_day(),
        86_400.0
    );
    assert_eq!(
        Epoch::<Utc>::new(6208, 86_400.0, &leap),
        Err(TimeError::NotLeapSecond)
    );
    assert_eq!(
        Epoch::<Utc>::new(6210, 86_400.0, &leap),
        Err(TimeError::LeapSecondUnknown)
    );
    assert_eq!(
        Epoch::<Utc>::new(6209, 86_401.001, &leap),
        Err(TimeError::OutOfRange)
    );
    assert_eq!(
        Epoch::<Utc>::new(6209, -1.0, &leap),
        Err(TimeError::OutOfRange)
    );
    assert_eq!(
        Epoch::<Utc>::new(6209, f64::NAN, &leap),
        Err(TimeError::NonFinite)
    );
}
