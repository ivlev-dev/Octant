//! Structural checks against the shipped `elp82b.octant`.
//!
//! These tests document the data contract the evaluator relies on: 36 series,
//! 37 872 terms, one section per ELP file, `arg_ids` in the canonical basis, the
//! published validity window and the std file loader.

use octant_core::JulianDate;
use octant_data::{DataError, DataStore};
use octant_elp2000::{BODY_ID, Elp82b, FILE_NAME, FRAME, THEORY_ID};

const DATA: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../data/elp82b/octant/elp82b.octant"
);

fn load() -> Option<Vec<u8>> {
    std::fs::read(DATA).ok()
}

#[test]
fn official_structure() {
    let Some(bytes) = load() else {
        eprintln!("skipping: {DATA} is not present");
        return;
    };
    let dataset = Elp82b::from_bytes(&bytes).expect("valid container");
    assert_eq!(dataset.series_count(), 36);
    assert_eq!(dataset.term_count(), 37_872);
    assert_eq!(dataset.validity(), (990_545.0, 3_912_545.0));
    assert_eq!(dataset.container().header().theory_id, THEORY_ID);
    assert_eq!(THEORY_ID, 10);
    assert_eq!(BODY_ID, 12);
    assert_eq!(FILE_NAME, "elp82b.octant");
    assert_eq!(FRAME.id(), 4);
}

#[test]
fn every_series_has_the_documented_shape() {
    let Some(bytes) = load() else {
        return;
    };
    let dataset = Elp82b::from_bytes(&bytes).expect("valid container");
    let mut counts = [0_usize; 5];
    for id in 1..=36 {
        let series = dataset.series(id).unwrap_or_else(|| panic!("ELP{id}"));
        counts[usize::from(series.arg_max_power())] += series.len();
        assert!((1..=3).contains(&series.coordinate()), "ELP{id}");
        assert!(series.t_power() <= 2, "ELP{id}");
        assert!(!series.is_empty(), "ELP{id}");
        // Main problem: degree 4, four Delaunay arguments. Perturbations:
        // degree 1, a named subset of the 13-argument basis.
        if series.arg_max_power() == 4 {
            assert_eq!(series.arg_names(), vec!["D", "lp", "l", "F"], "ELP{id}");
        } else {
            assert_eq!(series.arg_max_power(), 1, "ELP{id}");
        }
    }
    // Main problem is 2 645 terms; perturbations are the rest.
    assert_eq!(counts[4], 2_645);
    assert_eq!(counts[1], 35_227);
    assert_eq!(counts[0] + counts[2] + counts[3], 0);
}

#[test]
fn calibration_series_are_the_main_problem() {
    let Some(bytes) = load() else {
        return;
    };
    let dataset = Elp82b::from_bytes(&bytes).expect("valid container");
    for id in 1..=3 {
        let series = dataset.series(id).expect("main series");
        assert_eq!(series.coefficients(0).len(), 6, "ELP{id} B1..B6");
        // The calibrated amplitude differs from the raw one.
        assert!((series.effective_amplitude(0) - series.amplitude(0)).abs() > 0.0);
    }
    for id in 4..=36 {
        let series = dataset.series(id).expect("perturbation series");
        assert!(series.coefficients(0).is_empty(), "ELP{id}");
        assert_eq!(
            series.effective_amplitude(0),
            series.amplitude(0),
            "ELP{id}"
        );
    }
}

#[test]
fn from_store_matches_from_bytes() {
    let Some(bytes) = load() else {
        return;
    };
    let direct = Elp82b::from_bytes(&bytes).expect("from_bytes");
    let store = bytes.as_slice();
    let via_store = Elp82b::from_store(&store).expect("from_store");
    assert_eq!(direct.term_count(), via_store.term_count());
    let time = JulianDate::<octant_core::Tdb>::J2000;
    assert_eq!(
        direct.state_cartesian(time).expect("state").position(),
        via_store.state_cartesian(time).expect("state").position()
    );
    let _ = DataStore::as_bytes(&store);
}

#[test]
fn truncated_payload_is_rejected() {
    let Some(bytes) = load() else {
        return;
    };
    let truncated = &bytes[..bytes.len() - 8];
    assert!(matches!(
        Elp82b::from_bytes(truncated),
        Err(DataError::Truncated { .. })
    ));
}

#[test]
fn corrupt_payload_fails_the_checksum() {
    let Some(mut bytes) = load() else {
        return;
    };
    // Flip a bit inside the term payload; the header checksum must catch it.
    let last = bytes.len() - 16;
    bytes[last] ^= 0x01;
    assert!(matches!(
        Elp82b::from_bytes(&bytes),
        Err(DataError::ChecksumMismatch { .. })
    ));
}

#[cfg(all(feature = "std", feature = "mmap"))]
#[test]
fn file_loader_reads_the_bundled_name() {
    use octant_data::DataRoot;
    use octant_elp2000::File;

    let directory = concat!(env!("CARGO_MANIFEST_DIR"), "/../../data/elp82b/octant");
    if !std::path::Path::new(directory).join(FILE_NAME).exists() {
        return;
    }
    let root = DataRoot::new(directory).expect("data root");
    let file = File::open(&root).expect("open elp82b.octant");
    assert_eq!(file.bytes().len(), 1_931_936);
    let dataset = file.dataset().expect("dataset");
    assert_eq!(dataset.term_count(), 37_872);
    // The second call reuses the verified checksum.
    assert_eq!(file.dataset().expect("cached").term_count(), 37_872);
}
