//! Structural and API checks on the converted fetch-only containers.

use octant_core::{Frame, JulianDate, Tdb};
use octant_data::{DataError, DataStore, SCHEMA6_BANK_VERSION, TERM_SCHEMA_V6, Verify};
use octant_elpmpp02::{BODY_ID, Elpmpp02, FRAME, THEORY_ID, Variant};

mod support;

fn load(variant: Variant) -> Option<Vec<u8>> {
    let Some(path) = support::data_path(variant) else {
        support::skip_or_fail(format!("{} container is not present", variant.file_name()));
        return None;
    };
    match std::fs::read(&path) {
        Ok(bytes) => Some(bytes),
        Err(_) => {
            support::skip_or_fail(format!("{} is not readable", path.display()));
            None
        }
    }
}

#[test]
fn llr_container_shape() {
    let Some(bytes) = load(Variant::Llr) else {
        return;
    };
    let dataset = Elpmpp02::from_bytes(&bytes).expect("valid LLR container");
    assert_eq!(dataset.variant(), Variant::Llr);
    assert_eq!(dataset.variant_name(), "llr");
    assert_eq!(dataset.container().header().theory_id, THEORY_ID);
    assert_eq!(THEORY_ID, 11);
    assert_eq!(BODY_ID, 12);
    assert_eq!(FRAME, Frame::GeocentricEclipticJ2000);
    assert_eq!(dataset.series_count(), 14);
    assert_eq!(dataset.term_count(), 35_901);
    assert_eq!(dataset.main_terms(), 2_645);
    assert_eq!(dataset.perturbation_terms(), 33_256);
    assert_eq!(dataset.validity(), Some((990_545.0, 3_912_545.0)));
    assert_ne!(dataset.kernel_name(), "reference");
    let container = dataset.container();
    assert_eq!(container.section_count(), 14);
    for section in container.sections() {
        assert_eq!(section.term_schema, TERM_SCHEMA_V6);
        assert_eq!(section.arg_set, 2);
        assert_eq!(section.param_set, 2);
        assert_eq!(section.units, 4);
        assert_eq!(section.frame, 4);
        assert_eq!(
            section.time_unit(),
            Some(octant_data::ids::TimeUnit::Century)
        );
        assert_eq!(section.arg_max_power, 4);
        let bank = section.schema6_bank().expect("v6 analytical bank");
        assert_eq!(bank.revision(), SCHEMA6_BANK_VERSION);
        let octant_data::Schema6View::MultiArg(view) = bank.view() else {
            panic!("multi-argument bank expected");
        };
        if section.series_id == 1 {
            assert_eq!(section.arg_count, 4);
            assert_eq!(&section.arg_ids[..4], &[0, 1, 2, 3]);
            assert!(view.phase_plane().is_zero());
            assert_eq!(section.kind == 3, section.coordinate == 3);
        } else {
            assert_eq!(section.arg_count, 13);
            assert_eq!(
                &section.arg_ids[..13],
                &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]
            );
            assert_eq!(section.kind, 2);
            assert_eq!(section.alpha, u8::try_from(section.series_id - 2).unwrap());
            assert!(!view.phase_plane().is_zero());
        }
    }
}

#[test]
fn de405_container_shape() {
    let Some(bytes) = load(Variant::De405) else {
        return;
    };
    let dataset = Elpmpp02::from_bytes(&bytes).expect("valid DE405 container");
    assert_eq!(dataset.variant(), Variant::De405);
    assert_eq!(dataset.variant_name(), "de405");
    assert_eq!(dataset.series_count(), 14);
    assert_eq!(dataset.term_count(), 35_901);
    for section in dataset.container().sections() {
        assert_eq!(section.param_set, 3);
        assert_eq!(section.arg_set, 2);
    }
}

#[test]
fn from_store_and_header_only() {
    let Some(bytes) = load(Variant::Llr) else {
        return;
    };
    let direct = Elpmpp02::from_bytes(&bytes).expect("from_bytes");
    let store = bytes.as_slice();
    let via_store = Elpmpp02::from_store(&store).expect("from_store");
    let header = Elpmpp02::from_bytes_with_verify(&bytes, Verify::HeaderOnly).expect("header");
    let time = JulianDate::<Tdb>::J2000;
    let expected = direct.state_cartesian(time).expect("state").position();
    assert_eq!(
        via_store.state_cartesian(time).expect("state").position(),
        expected
    );
    assert_eq!(
        header.state_cartesian(time).expect("state").position(),
        expected
    );
    let _ = DataStore::as_bytes(&store);
}

#[test]
fn corrupt_payload_fails_checksum() {
    let Some(mut bytes) = load(Variant::Llr) else {
        return;
    };
    let container =
        octant_data::Container::parse(&bytes, Verify::HeaderOnly).expect("valid container");
    let term_offset = container.section(0).expect("section").term_offset as usize;
    let a_offset = u64::from_le_bytes(
        bytes[term_offset + 80..term_offset + 88]
            .try_into()
            .expect("a_off"),
    ) as usize;
    bytes[term_offset + a_offset] ^= 0x01;
    assert!(matches!(
        Elpmpp02::from_bytes(&bytes),
        Err(DataError::ChecksumMismatch { .. })
    ));
    assert!(Elpmpp02::from_bytes_with_verify(&bytes, Verify::HeaderOnly).is_ok());
}

#[test]
fn truncated_is_rejected() {
    let Some(bytes) = load(Variant::Llr) else {
        return;
    };
    let truncated = &bytes[..bytes.len() - 16];
    assert!(matches!(
        Elpmpp02::from_bytes(truncated),
        Err(DataError::Truncated { .. })
    ));
}
