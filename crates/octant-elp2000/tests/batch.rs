//! Batch evaluation: equality with the scalar path, length checks, parallel path.

use octant_core::{JulianDate, Tdb};
use octant_elp2000::{Elp82b, EvalError, LunarState, PARALLEL_MIN_DATES};

mod support;

fn data_path() -> std::path::PathBuf {
    support::data_path()
}

fn require_data() -> bool {
    std::env::var("OCTANT_REQUIRE_DATA").is_ok_and(|value| !value.is_empty() && value != "0")
}

fn skip_or_fail(message: impl AsRef<str>) {
    let message = message.as_ref();
    assert!(
        !require_data(),
        "required test data is missing: {message} (OCTANT_REQUIRE_DATA=1)"
    );
    eprintln!("skipping: {message}");
}

fn dataset() -> Option<Elp82b<'static>> {
    let bytes = match std::fs::read(data_path()) {
        Ok(bytes) => bytes,
        Err(_) => {
            skip_or_fail(format!("{} is not present", data_path().display()));
            return None;
        }
    };
    let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
    Some(Elp82b::from_bytes(bytes).expect("valid container"))
}

fn empty() -> LunarState {
    LunarState {
        longitude_arcsec: 0.0,
        latitude_arcsec: 0.0,
        distance_km: 0.0,
        longitude_rate_arcsec_per_day: 0.0,
        latitude_rate_arcsec_per_day: 0.0,
        distance_rate_km_per_day: 0.0,
    }
}

#[test]
fn batch_equals_scalar() {
    let Some(dataset) = dataset() else {
        return;
    };
    let times: Vec<f64> = (0..512)
        .map(|index| 2_451_545.0 - 12_000.0 + f64::from(index) * 47.3)
        .collect();
    let dates: Vec<JulianDate<Tdb>> = times
        .iter()
        .map(|&jd| JulianDate::from_jd(jd).expect("finite"))
        .collect();
    let mut batch = vec![empty(); dates.len()];
    dataset.state_batch(&dates, &mut batch).expect("batch");

    for (&time, batch) in dates.iter().zip(&batch) {
        let scalar = dataset.state(time).expect("scalar");
        assert_eq!(batch.distance_km, scalar.distance_km);
        assert_eq!(batch.longitude_arcsec, scalar.longitude_arcsec);
        assert_eq!(batch.latitude_arcsec, scalar.latitude_arcsec);
        assert_eq!(
            batch.distance_rate_km_per_day,
            scalar.distance_rate_km_per_day
        );
    }
}

#[test]
fn batch_rejects_a_length_mismatch_without_writing() {
    let Some(dataset) = dataset() else {
        return;
    };
    let dates = [
        JulianDate::<Tdb>::J2000,
        JulianDate::<Tdb>::from_jd(2_451_546.0).expect("finite"),
    ];
    let mut out = vec![empty(); 3];
    match dataset.state_batch(&dates, &mut out) {
        Err(EvalError::LengthMismatch { expected, found }) => {
            assert_eq!((expected, found), (2, 3));
        }
        other => panic!("expected LengthMismatch, got {other:?}"),
    }
    // Nothing was written.
    assert!(out.iter().all(|state| state.distance_km == 0.0));
}

#[test]
fn batch_rejects_out_of_range_before_writing() {
    let Some(dataset) = dataset() else {
        return;
    };
    let (start, _) = dataset.validity().expect("Moon validity window");
    let dates = [
        JulianDate::<Tdb>::J2000,
        JulianDate::<Tdb>::from_jd(start - 1.0).expect("finite"),
    ];
    let mut out = vec![empty(); 2];
    assert!(matches!(
        dataset.state_batch(&dates, &mut out),
        Err(EvalError::OutOfRange { .. })
    ));
    assert!(out.iter().all(|state| state.distance_km == 0.0));
}

#[test]
fn long_batch_covers_the_parallel_path() {
    let Some(dataset) = dataset() else {
        return;
    };
    // Twice the parallel threshold, so the rayon path runs under `parallel`.
    let count = PARALLEL_MIN_DATES * 2;
    let dates: Vec<JulianDate<Tdb>> = (0..count)
        .map(|index| {
            let jd = 2_400_000.0 + f64::from(index as u32) * 13.7;
            JulianDate::from_jd(jd).expect("finite")
        })
        .collect();
    let mut batch = vec![empty(); count];
    dataset.state_batch(&dates, &mut batch).expect("batch");
    for (index, (&time, batch)) in dates.iter().zip(&batch).enumerate() {
        if index % 97 != 0 {
            continue; // spot check, the full pass is covered by `batch_equals_scalar`
        }
        let scalar = dataset.state(time).expect("scalar");
        assert_eq!(batch.distance_km, scalar.distance_km);
    }
}

#[test]
fn empty_batch_is_valid() {
    let Some(dataset) = dataset() else {
        return;
    };
    let mut out: Vec<LunarState> = Vec::new();
    dataset.state_batch(&[], &mut out).expect("empty batch");
}
