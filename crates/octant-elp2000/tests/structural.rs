//! Structural checks against the shipped `elp82b.octant`.
//!
//! These tests document the data contract the evaluator relies on: 36
//! v6 sections (128-byte header, `term_schema = 9`), 37 872 terms, one section per ELP file,
//! `arg_ids` in the canonical basis, the published validity window and the std
//! file loader.

use octant_core::JulianDate;
use octant_data::{DataError, DataStore, SCHEMA6_BANK_VERSION, TERM_SCHEMA_V6};
use octant_elp2000::{BODY_ID, Elp82b, FILE_NAME, FRAME, THEORY_ID};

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

fn load() -> Option<Vec<u8>> {
    match std::fs::read(data_path()) {
        Ok(bytes) => Some(bytes),
        Err(_) => {
            skip_or_fail(format!("{} is not present", data_path().display()));
            None
        }
    }
}

#[test]
fn official_structure() {
    let Some(bytes) = load() else {
        return;
    };
    let dataset = Elp82b::from_bytes(&bytes).expect("valid container");
    assert_eq!(dataset.series_count(), 36);
    assert_eq!(dataset.term_count(), 37_872);
    assert_eq!(dataset.linear_terms(), 35_227);
    assert_eq!(dataset.validity(), Some((990_545.0, 3_912_545.0)));
    assert_eq!(dataset.container().header().theory_id, THEORY_ID);
    assert_eq!(THEORY_ID, 10);
    assert_eq!(BODY_ID, 12);
    assert_eq!(FILE_NAME, "elp82b.octant");
    assert_eq!(FRAME.id(), 4);
}

#[test]
fn every_section_uses_the_v6_bank_schema() {
    let Some(bytes) = load() else {
        return;
    };
    let dataset = Elp82b::from_bytes(&bytes).expect("valid container");
    let container = dataset.container();
    assert_eq!(container.section_count(), 36);
    for section in container.sections() {
        assert_eq!(
            section.term_schema, TERM_SCHEMA_V6,
            "ELP{}",
            section.series_id
        );
        let bank = section.schema6_bank().expect("schema-6 bank");
        assert_eq!(
            bank.revision(),
            SCHEMA6_BANK_VERSION,
            "ELP{}",
            section.series_id
        );
        if section.series_id <= 3 {
            assert!(bank.is_multi_arg(), "ELP{}", section.series_id);
        } else {
            assert!(!bank.is_multi_arg(), "ELP{}", section.series_id);
        }
    }
}

#[test]
fn every_series_has_the_documented_shape() {
    let Some(bytes) = load() else {
        return;
    };
    let dataset = Elp82b::from_bytes(&bytes).expect("valid container");
    let mut main_terms = 0_usize;
    let mut linear_terms = 0_usize;
    for id in 1..=36 {
        let series = dataset.series(id).unwrap_or_else(|| panic!("ELP{id}"));
        assert!((1..=3).contains(&series.coordinate()), "ELP{id}");
        assert!(series.t_power() <= 2, "ELP{id}");
        assert!(!series.is_empty(), "ELP{id}");
        if id <= 3 {
            assert!(series.is_main(), "ELP{id}");
            assert_eq!(series.arg_max_power(), 4, "ELP{id}");
            assert_eq!(series.arg_names(), vec!["D", "lp", "l", "F"], "ELP{id}");
            assert_eq!(series.is_cosine(), id == 3, "ELP{id}");
            main_terms += series.len();
        } else {
            assert!(series.is_linear(), "ELP{id}");
            assert_eq!(series.arg_max_power(), 1, "ELP{id}");
            assert!(!series.is_cosine(), "ELP{id}");
            linear_terms += series.len();
        }
    }
    // Main problem is 2 645 terms; perturbations are the rest.
    assert_eq!(main_terms, 2_645);
    assert_eq!(linear_terms, 35_227);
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
        assert_eq!(series.cosine_amplitude(0), 0.0, "ELP{id}");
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
    // Flip the least significant bit of an amplitude value. The term stays
    // finite, so structural validation (including zero trailing padding)
    // passes and only the payload checksum can reject it.
    let container = octant_data::Container::parse(&bytes, octant_data::Verify::HeaderOnly)
        .expect("valid container");
    let term_offset = container.section(0).expect("section").term_offset as usize;
    let a_offset = u64::from_le_bytes(
        bytes[term_offset + 80..term_offset + 88]
            .try_into()
            .expect("a_off bytes"),
    ) as usize;
    bytes[term_offset + a_offset] ^= 0x01;
    assert!(matches!(
        Elp82b::from_bytes(&bytes),
        Err(DataError::ChecksumMismatch { .. })
    ));
}

/// Whether this build and CPU must select the 256-bit AVX2 kernel.
#[cfg(target_arch = "x86_64")]
fn avx2_is_primary() -> bool {
    cfg!(all(feature = "simd", not(feature = "force-scalar")))
        && std::arch::is_x86_feature_detected!("avx2")
        && std::arch::is_x86_feature_detected!("fma")
}

#[cfg(not(target_arch = "x86_64"))]
fn avx2_is_primary() -> bool {
    false
}

#[test]
fn selects_the_256_bit_avx2_kernel_when_available() {
    let Some(bytes) = load() else {
        return;
    };
    let dataset = Elp82b::from_bytes(&bytes).expect("valid container");
    if avx2_is_primary() {
        // AVX2+FMA is the primary path: 4 arguments per call, i.e. `__m256d`.
        assert_eq!(dataset.kernel_name(), "avx2");
        assert_eq!(dataset.kernel_width(), 4, "AVX2 must be four-wide");
    } else {
        // Portable or SSE fallback: never the AVX2 name, never 4 lanes.
        assert_ne!(dataset.kernel_name(), "avx2");
        assert!(dataset.kernel_width() <= 2);
    }
}

#[cfg(feature = "force-scalar")]
#[test]
fn force_scalar_selects_the_portable_kernel() {
    let Some(bytes) = load() else {
        return;
    };
    let dataset = Elp82b::from_bytes(&bytes).expect("valid container");
    // `force-scalar` must win even on an AVX2 machine; otherwise the feature is
    // silently ignored and CI never exercises the portable path.
    assert_eq!(dataset.kernel_name(), "scalar");
    assert_eq!(dataset.kernel_width(), 1);
}

#[cfg(all(feature = "std", feature = "mmap"))]
#[test]
fn file_loader_reads_the_bundled_name() {
    use octant_data::DataRoot;
    use octant_elp2000::File;

    let path = data_path();
    if !path.exists() {
        skip_or_fail(format!("{} is not present", path.display()));
        return;
    }
    let expected_len = std::fs::read(&path).expect("read container").len();
    let directory = path.parent().expect("container directory");
    let root = DataRoot::new(directory).expect("data root");
    let file = File::open(&root).expect("open elp82b.octant");
    assert_eq!(file.bytes().len(), expected_len);
    let dataset = file.dataset().expect("dataset");
    assert_eq!(dataset.term_count(), 37_872);
    // The second call reuses the verified checksum.
    assert_eq!(file.dataset().expect("cached").term_count(), 37_872);
}
