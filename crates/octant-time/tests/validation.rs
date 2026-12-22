//! Validation, extreme-input and leap-second regression tests.

use octant_time::*;

fn entry(mjd: i64, offset: f64) -> LeapEntry {
    LeapEntry {
        mjd,
        ref_mjd: mjd,
        offset_at_ref: offset,
        rate_per_day: 0.0,
    }
}

fn valid_sample() -> EopSample {
    EopSample {
        mjd_utc: 57_754,
        ut1_minus_utc: 0.1,
        xp: 0.0,
        yp: 0.0,
        dx: 0.0,
        dy: 0.0,
    }
}

#[test]
fn eop_table_rejects_nonphysical_and_nonfinite_samples() {
    let base = valid_sample();
    assert!(EopTable::new(&[base], "ok").is_ok());

    let cases: [(EopSample, &str); 14] = [
        (
            EopSample {
                ut1_minus_utc: f64::NAN,
                ..base
            },
            "nan ut1",
        ),
        (
            EopSample {
                ut1_minus_utc: f64::INFINITY,
                ..base
            },
            "inf ut1",
        ),
        (
            EopSample {
                ut1_minus_utc: 2.000_001,
                ..base
            },
            "ut1 too large",
        ),
        (
            EopSample {
                ut1_minus_utc: -2.000_001,
                ..base
            },
            "ut1 too negative",
        ),
        (
            EopSample {
                xp: f64::NAN,
                ..base
            },
            "nan xp",
        ),
        (
            EopSample {
                xp: DAS2R * 1.000_001,
                ..base
            },
            "xp > 1 arcsec",
        ),
        (
            EopSample {
                yp: -DAS2R * 1.000_001,
                ..base
            },
            "yp > 1 arcsec",
        ),
        (
            EopSample {
                yp: f64::INFINITY,
                ..base
            },
            "inf yp",
        ),
        (
            EopSample {
                dx: 0.1 * DAS2R * 1.000_001,
                ..base
            },
            "dx > 100 mas",
        ),
        (
            EopSample {
                dy: -0.1 * DAS2R * 1.000_001,
                ..base
            },
            "dy > 100 mas",
        ),
        (
            EopSample {
                dy: f64::NAN,
                ..base
            },
            "nan dy",
        ),
        (
            EopSample {
                mjd_utc: i64::MIN,
                ..base
            },
            "mjd underflow",
        ),
        (
            EopSample {
                mjd_utc: 51_544 + MAX_DAY + 1,
                ..base
            },
            "mjd beyond range",
        ),
        (
            EopSample {
                mjd_utc: 57_754,
                ..base
            },
            "boundary accepted separately",
        ),
    ];
    for (sample, label) in cases {
        if label == "boundary accepted separately" {
            assert!(EopTable::new(&[sample], "boundary").is_ok());
        } else {
            assert_eq!(
                EopTable::new(&[sample], "bad").err(),
                Some(TimeError::InvalidTable),
                "{label}"
            );
        }
    }

    // Inclusive physical boundaries are accepted.
    let boundary = EopSample {
        ut1_minus_utc: -2.0,
        xp: DAS2R,
        yp: -DAS2R,
        dx: 0.1 * DAS2R,
        dy: -0.1 * DAS2R,
        ..base
    };
    let boundary_samples = [boundary];
    let table = EopTable::new(&boundary_samples, "boundary").unwrap();
    let leap = LeapTable::iers();
    let tai = Epoch::<Tai>::new(57_754 - 51_544, 37.0).unwrap();
    let eop = table.at(tai, &leap).unwrap();
    assert!(eop.ut1_minus_tai().is_finite());
    assert!(eop.orientation().xp == DAS2R);

    // Unordered samples.
    let later = EopSample {
        mjd_utc: 57_755,
        ..base
    };
    let earlier = EopSample {
        mjd_utc: 57_753,
        ..base
    };
    assert_eq!(
        EopTable::new(&[later, earlier], "unordered").err(),
        Some(TimeError::InvalidTable)
    );
}

#[test]
fn eop_and_leap_errors_are_typed_without_nan() {
    let leap = LeapTable::iers();
    let sample = valid_sample();
    let single = [sample];
    let table = EopTable::new(&single, "single").unwrap();
    let sample_tai = Epoch::<Tai>::new(57_754 - 51_544, 37.0).unwrap();
    let eop = table.at(sample_tai, &leap).unwrap();

    // `ut1_at` stays finite even at the edges of the supported range.
    for tai in [
        Epoch::<Tai>::new(MIN_DAY, 0.0).unwrap(),
        Epoch::<Tai>::new(MAX_DAY, 86_399.5).unwrap(),
    ] {
        let ut1 = eop.ut1_at(tai);
        assert!(ut1.seconds_of_day().is_finite());
        assert!((0.0..86_400.0).contains(&ut1.seconds_of_day()));
    }

    // Requests far outside the table coverage return `MissingEop`, not NaN.
    for tai in [
        Epoch::<Tai>::new(MIN_DAY, 0.0).unwrap(),
        Epoch::<Tai>::new(MAX_DAY, 0.0).unwrap(),
        Epoch::<Tai>::new(0, 0.0).unwrap(),
    ] {
        assert_eq!(table.at(tai, &leap), Err(TimeError::MissingEop));
    }

    // A table whose UTC dates are outside the supplied leap table propagates
    // the leap-table error instead of fabricating a value.
    let custom = [entry(57_754, 37.0)];
    let limited = LeapTable::new(&custom, "limited").unwrap();
    let old_sample = EopSample {
        mjd_utc: 51_544,
        ..sample
    };
    let old = [old_sample];
    let old_table = EopTable::new(&old, "old").unwrap();
    let old_tai = Epoch::<Tai>::new(0, 0.0).unwrap();
    assert_eq!(
        old_table.at(old_tai, &limited),
        Err(TimeError::LeapSecondUnknown)
    );

    // `Eop::new` validates caller-provided values too.
    let orientation = EarthOrientation::default();
    assert_eq!(Eop::new(f64::NAN, orientation), Err(TimeError::NonFinite));
    assert_eq!(Eop::new(1.0e9, orientation), Err(TimeError::OutOfRange));
    assert_eq!(
        Eop::new(
            0.0,
            EarthOrientation {
                xp: f64::NAN,
                ..EarthOrientation::default()
            }
        ),
        Err(TimeError::NonFinite)
    );
    assert_eq!(
        Eop::new(
            0.0,
            EarthOrientation {
                xp: 2.0 * DAS2R,
                ..EarthOrientation::default()
            }
        ),
        Err(TimeError::OutOfRange)
    );
    assert!(Eop::new(-37.0, orientation).is_ok());
}

#[test]
fn leap_table_rejects_nonphysical_tables() {
    let valid = entry(57_754, 37.0);
    assert!(LeapTable::new(&[valid], "ok").is_ok());

    let with = |mjd: i64, ref_mjd: i64, offset: f64, rate: f64| LeapEntry {
        mjd,
        ref_mjd,
        offset_at_ref: offset,
        rate_per_day: rate,
    };
    let bad_entries: [(LeapEntry, &str); 16] = [
        (with(57_754, 57_754, f64::NAN, 0.0), "nan offset"),
        (with(57_754, 57_754, 37.0, f64::NAN), "nan rate"),
        (with(57_754, 57_754, f64::INFINITY, 0.0), "inf offset"),
        (with(57_754, 57_754, 37.0, f64::NEG_INFINITY), "inf rate"),
        (with(57_754, 57_754, 1.0e308, 0.0), "huge offset"),
        (with(57_754, 57_754, 101.0, 0.0), "offset > 100"),
        (with(57_754, 57_754, -101.0, 0.0), "offset < -100"),
        (with(57_754, 57_754, 37.0, -86_400.0), "rate -86400"),
        (with(57_754, 57_754, 37.0, 2.0), "rate > 1"),
        (with(i64::MAX, 57_754, 37.0, 0.0), "mjd max"),
        (with(i64::MIN, 57_754, 37.0, 0.0), "mjd min"),
        (with(57_754, i64::MAX, 37.0, 0.0), "ref max"),
        (with(57_754, i64::MIN, 37.0, 0.0), "ref min"),
        (with(51_544 + MAX_DAY + 1, 57_754, 37.0, 0.0), "mjd too big"),
        (
            with(51_544 + MIN_DAY - 1, 57_754, 37.0, 0.0),
            "mjd too small",
        ),
        (with(57_754, 57_754, f64::NAN, 0.0), "nan"),
    ];
    for (entry, label) in bad_entries {
        assert_eq!(
            LeapTable::new(&[entry], "bad").err(),
            Some(TimeError::InvalidTable),
            "{label}"
        );
    }

    // Ordering, duplicates, non-unit steps and negative leap seconds.
    assert_eq!(
        LeapTable::new(&[entry(58_849, 38.0), entry(57_754, 37.0)], "order").err(),
        Some(TimeError::InvalidTable)
    );
    assert_eq!(
        LeapTable::new(&[entry(57_754, 37.0), entry(57_754, 38.0)], "dup").err(),
        Some(TimeError::InvalidTable)
    );
    assert_eq!(
        LeapTable::new(&[entry(57_754, 37.0), entry(58_849, 39.0)], "step2").err(),
        Some(TimeError::InvalidTable)
    );
    assert_eq!(
        LeapTable::new(&[entry(57_754, 37.0), entry(58_849, 37.0)], "step0").err(),
        Some(TimeError::InvalidTable)
    );
    assert_eq!(
        LeapTable::new(&[entry(57_754, 37.0), entry(58_849, 36.0)], "negative").err(),
        Some(TimeError::InvalidTable)
    );
    assert_eq!(
        LeapTable::new(&[entry(57_754, 37.0)], "").err(),
        Some(TimeError::InvalidTable)
    );
    assert_eq!(
        LeapTable::new(&[], "empty").err(),
        Some(TimeError::InvalidTable)
    );
}

#[test]
fn leap_conversions_check_finite_results_and_denominator() {
    let leap = LeapTable::iers();
    // Built-in table still represents 2016-12-31 23:59:60.
    let leap_day = ymd_to_mjd(Calendar::Gregorian, 2016, 12, 31).unwrap() - 51_544;
    let u = Epoch::<Utc>::new(leap_day, 86_400.5, &leap).unwrap();
    assert_eq!(u.day(), leap_day);
    assert_eq!(u.seconds_of_day(), 86_400.5);
    let tai = u.to_tai(&leap).unwrap();
    assert_eq!(tai.day(), leap_day + 1);
    assert!((tai.seconds_of_day() - 36.5).abs() < 1e-12);
    let back = tai.to_utc(&leap).unwrap();
    assert_eq!(back.day(), leap_day);
    assert!((back.seconds_of_day() - 86_400.5).abs() < 1e-9);

    // Drift entries with an extremely large `sec` must not yield Inf/NaN.
    let future_day = 57_754 - 51_544;
    let drift = [LeapEntry {
        mjd: 57_754,
        ref_mjd: 57_754,
        offset_at_ref: 37.0,
        rate_per_day: 0.5,
    }];
    let custom = LeapTable::new(&drift, "drift").unwrap();
    assert!(matches!(
        custom.tai_minus_utc(future_day, 1.0e308),
        Err(TimeError::OutOfRange)
    ));
    assert!(matches!(
        custom.tai_minus_utc(MAX_DAY, 0.0),
        Err(TimeError::OutOfRange)
    ));
    // TAI -> UTC on an uncovered extreme era returns an error, not NaN.
    let ancient = Epoch::<Tai>::new(MIN_DAY, 0.0).unwrap();
    assert!(matches!(
        ancient.to_utc(&leap),
        Err(TimeError::LeapSecondUnknown)
    ));
    let future = Epoch::<Tai>::new(MAX_DAY, 86_399.0).unwrap();
    let converted = future.to_utc(&leap);
    if let Ok(value) = converted {
        assert!(value.seconds_of_day().is_finite());
    }
}

#[test]
fn epoch_constructors_reject_extreme_values_without_panicking() {
    for nonfinite in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(Epoch::<Tai>::new(0, nonfinite), Err(TimeError::NonFinite));
        assert_eq!(
            Epoch::<Tai>::from_j2000_seconds(nonfinite),
            Err(TimeError::NonFinite)
        );
        assert_eq!(Epoch::<Tai>::from_mjd(nonfinite), Err(TimeError::NonFinite));
        assert_eq!(
            Epoch::<Tai>::from_jd_parts(nonfinite, 0.0),
            Err(TimeError::NonFinite)
        );
        assert_eq!(
            Epoch::<Tai>::from_jd_parts(0.0, nonfinite),
            Err(TimeError::NonFinite)
        );
        assert_eq!(
            TimeDelta::from_seconds(nonfinite),
            Err(TimeError::NonFinite)
        );
    }

    for huge in [1.0e30_f64, 1.0e308, -1.0e30, -1.0e308, f64::MAX, f64::MIN] {
        assert!(Epoch::<Tai>::new(0, huge).is_err(), "new({huge})");
        assert!(
            Epoch::<Tai>::from_j2000_seconds(huge).is_err(),
            "j2000({huge})"
        );
        assert!(Epoch::<Tai>::from_mjd(huge).is_err(), "mjd({huge})");
        assert!(Epoch::<Tai>::from_jd_parts(huge, 0.0).is_err());
        assert!(Epoch::<Tai>::from_jd_parts(0.0, huge).is_err());
        assert!(Epoch::<Tai>::from_jd_parts(2_451_545.0, huge).is_err());
        assert!(TimeDelta::from_seconds(huge).is_err());
        assert!(Epoch::<Utc>::new(0, huge, &LeapTable::iers()).is_err());
    }

    assert_eq!(Epoch::<Tai>::new(i64::MAX, 0.0), Err(TimeError::OutOfRange));
    assert_eq!(Epoch::<Tai>::new(i64::MIN, 0.0), Err(TimeError::OutOfRange));
    assert_eq!(Epoch::<Tai>::new(MIN_DAY, -1.0), Err(TimeError::OutOfRange));
    assert_eq!(
        Epoch::<Tai>::new(MAX_DAY, 86_400.0),
        Err(TimeError::OutOfRange)
    );
    assert_eq!(
        Epoch::<Tai>::from_jd_parts(1.0e30, 0.0),
        Err(TimeError::OutOfRange)
    );
    assert_eq!(Epoch::<Tai>::from_mjd(1.0e30), Err(TimeError::OutOfRange));
}

#[test]
fn utc_jd_parts_are_not_invertible_inside_a_leap_second() {
    let leap = LeapTable::iers();
    let leap_day = ymd_to_mjd(Calendar::Gregorian, 2016, 12, 31).unwrap() - 51_544;
    let leap_second = Epoch::<Utc>::parse_utc_iso8601("2016-12-31T23:59:60.5Z", &leap).unwrap();
    assert_eq!(leap_second.day(), leap_day);
    assert_eq!(leap_second.seconds_of_day(), 86_400.5);

    let (d1, d2) = leap_second.jd_parts();
    let recovered = Epoch::<Utc>::from_jd_parts(d1, d2, &leap).unwrap();
    // The nominal JD carries 86400.5 s into the next UTC day.
    assert_eq!(recovered.day(), leap_day + 1);
    assert!((recovered.seconds_of_day() - 0.5).abs() < 1e-9);
    let next = Epoch::<Utc>::parse_utc_iso8601("2017-01-01T00:00:00.5Z", &leap).unwrap();
    assert_eq!(recovered.day(), next.day());
    assert!((recovered.seconds_of_day() - next.seconds_of_day()).abs() < 1e-9);
    assert_ne!(
        (recovered.day(), recovered.seconds_of_day()),
        (leap_second.day(), leap_second.seconds_of_day())
    );
}
