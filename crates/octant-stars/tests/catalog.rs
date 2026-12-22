//! Synthetic star catalog tests: parsing, lookup, iteration, conversion and
//! rejection of malformed containers.

mod support;

use std::panic::{AssertUnwindSafe, catch_unwind};

use octant_data::{DataError, Verify};
use octant_stars::{CatalogEpoch, Star, StarCatalog, StarError};
use octant_time::{Epoch, Tdb};
use support::{
    BANK_OFFSET, GAIA_2016_DAY, GAIA_2016_SEC, HIP_1991_25_DAY, HIP_1991_25_SEC, PAYLOAD_OFFSET,
    SECTION_OFFSET, STAR_CATALOG_GAIA, STAR_CATALOG_HIPPARCOS, STAR_FLAG_HAS_NAME,
    STAR_FLAG_HAS_RV, StarSpec, build_container, cohort_sample, layout, reseal, w16, w32, w64,
    wf64, wi32,
};

const TAU: f64 = core::f64::consts::TAU;

fn payload_field(column: usize, index: usize, size: usize) -> usize {
    PAYLOAD_OFFSET + layout(1).starts[column] + index * size
}

#[test]
fn parses_and_iterates_full_catalog() {
    let records = cohort_sample();
    let bytes = build_container(&records);
    let catalog = StarCatalog::from_bytes(&bytes).expect("valid catalog");
    assert_eq!(catalog.len(), 4);
    assert!(!catalog.is_empty());
    assert_eq!(catalog.bytes(), bytes.as_slice());
    assert_eq!(catalog.bank().len(), 4);
    assert_eq!(catalog.raw_bank().len(), 4);

    let header_only =
        StarCatalog::from_bytes_with_verify(&bytes, Verify::HeaderOnly).expect("header only");
    assert_eq!(header_only.len(), 4);
    let from_store = StarCatalog::from_store(&bytes[..]).expect("from store");
    assert_eq!(from_store.len(), 4);
    let from_store_header = StarCatalog::from_store_with_verify(&bytes[..], Verify::HeaderOnly)
        .expect("from store hdr");
    assert_eq!(from_store_header.len(), 4);

    let entries: Vec<_> = catalog.iter().collect();
    assert_eq!(entries.len(), 4);
    for (index, entry) in entries.iter().enumerate() {
        assert_eq!(entry.index() as usize, index);
        assert_eq!(entry.source_id(), records[index].source_id);
        assert_eq!(entry.flags(), records[index].flags);
        assert_eq!(entry.name(), records[index].name);
        assert_eq!(
            entry.has_name(),
            records[index].flags & STAR_FLAG_HAS_NAME != 0
        );
        assert_eq!(entry.has_rv(), records[index].flags & STAR_FLAG_HAS_RV != 0);
        assert_eq!(entry.catalog_kind(), (records[index].flags >> 2) & 0b11);
        let star = entry.star();
        assert_eq!(star.ra_rad(), records[index].ra_rad);
        assert_eq!(star.dec_rad(), records[index].dec_rad);
        assert_eq!(
            star.pm_ra_cosdec_rad_per_year(),
            records[index].pm_ra_cosdec_rad_per_year
        );
        assert_eq!(
            star.pm_dec_rad_per_year(),
            records[index].pm_dec_rad_per_year
        );
        assert_eq!(star.parallax_arcsec(), records[index].parallax_arcsec);
        assert_eq!(
            star.radial_velocity_km_per_s(),
            records[index].radial_velocity_km_per_s
        );
        assert_eq!(catalog.entry(index), Some(*entry));
        assert_eq!(catalog.get(index), Some(star));
    }

    // Iterator is exact-sized and fused.
    let mut iter = catalog.iter();
    assert_eq!(iter.len(), 4);
    assert_eq!(iter.size_hint(), (4, Some(4)));
    let first = iter.next().expect("first");
    assert_eq!(first.source_id(), 32_349);
    assert_eq!(iter.len(), 3);
    assert_eq!(iter.by_ref().count(), 3);
    assert!(iter.next().is_none());
    assert!(iter.next().is_none());

    // Out-of-bounds access.
    assert!(catalog.entry(4).is_none());
    assert!(catalog.get(4).is_none());
    assert!(catalog.entry(usize::MAX).is_none());
}

#[test]
fn catalog_metadata_flags_and_epochs_convert_to_star() {
    let bytes = build_container(&cohort_sample());
    let catalog = StarCatalog::from_bytes(&bytes).expect("valid");

    let sirius = catalog.find_by_id(32_349).expect("Sirius");
    assert_eq!(sirius.index(), 0);
    assert_eq!(sirius.name(), "HIP 32349");
    assert!(sirius.has_name());
    assert!(!sirius.has_rv());
    assert_eq!(sirius.catalog_kind(), 1);
    assert_eq!(
        sirius.flags() & STAR_CATALOG_HIPPARCOS,
        STAR_CATALOG_HIPPARCOS
    );

    let vega = catalog.find_by_id(91_262).expect("Vega");
    assert_eq!(vega.index(), 1);
    assert_eq!(vega.name(), "HIP 91262");
    assert_eq!(vega.catalog_kind(), 1);

    let other = catalog.find_by_id(1_000_000).expect("other");
    assert_eq!(other.index(), 2);
    assert_eq!(other.name(), "");
    assert!(!other.has_name());
    assert!(!other.has_rv());
    assert_eq!(other.catalog_kind(), 0);
    assert_eq!(other.star().reference_epoch(), Epoch::<Tdb>::J2000);

    let gaia = catalog
        .find_by_id(2_947_050_466_531_873_024)
        .expect("Gaia Sirius");
    assert_eq!(gaia.index(), 3);
    assert_eq!(gaia.name(), "");
    assert!(!gaia.has_name());
    assert!(gaia.has_rv());
    assert_eq!(gaia.catalog_kind(), 2);
    assert_eq!(gaia.flags() & STAR_CATALOG_GAIA, STAR_CATALOG_GAIA);
    assert_eq!(gaia.star().radial_velocity_km_per_s(), 12.5);

    // Split epochs convert exactly to Epoch<Tdb> and match CatalogEpoch.
    let expected_hip =
        Epoch::<Tdb>::from_parts(i64::from(HIP_1991_25_DAY), HIP_1991_25_SEC).expect("HIP epoch");
    assert_eq!(
        expected_hip,
        CatalogEpoch::J1991_25
            .to_epoch_tdb()
            .expect("catalog epoch")
    );
    assert_eq!(sirius.star().reference_epoch(), expected_hip);
    assert_eq!(vega.star().reference_epoch(), expected_hip);
    let expected_gaia =
        Epoch::<Tdb>::from_parts(i64::from(GAIA_2016_DAY), GAIA_2016_SEC).expect("Gaia epoch");
    assert_eq!(
        expected_gaia,
        CatalogEpoch::J2016.to_epoch_tdb().expect("catalog epoch")
    );
    assert_eq!(gaia.star().reference_epoch(), expected_gaia);
    assert_eq!(
        catalog.resolve_id(2_947_050_466_531_873_024),
        Some(gaia.star())
    );

    let (min, max) = catalog.epoch_bounds().expect("bounds");
    assert_eq!(min, expected_hip);
    assert_eq!(max, expected_gaia);

    // Converted values match a direct Star::new call.
    let direct = Star::new(
        1.767_818_535_9,
        -0.291_699_374_8,
        -2.647_131_180_226_177_3e-6,
        -5.929_610_689_546_401e-6,
        0.379_21,
        0.0,
        expected_hip,
    )
    .expect("direct star");
    assert_eq!(sirius.star(), direct);
}

#[test]
fn binary_search_boundaries_and_missing_ids() {
    let bytes = build_container(&cohort_sample());
    let catalog = StarCatalog::from_bytes(&bytes).expect("valid");
    assert!(catalog.find_by_id(0).is_none());
    assert!(catalog.find_by_id(1).is_none());
    assert!(catalog.find_by_id(32_348).is_none());
    assert!(catalog.find_by_id(32_349).is_some());
    assert!(catalog.find_by_id(32_350).is_none());
    assert!(catalog.find_by_id(91_262).is_some());
    assert!(catalog.find_by_id(1_000_000).is_some());
    assert!(catalog.find_by_id(1_000_001).is_none());
    assert!(catalog.find_by_id(2_947_050_466_531_873_023).is_none());
    assert!(catalog.find_by_id(2_947_050_466_531_873_024).is_some());
    assert!(catalog.find_by_id(u64::MAX).is_none());
    assert!(catalog.resolve_id(32_349).is_some());
    assert!(catalog.resolve_id(32_350).is_none());
}

#[test]
fn single_star_without_names_or_rv() {
    let records = [StarSpec::new(5, 0.0, 0.0).with_epoch(HIP_1991_25_DAY, HIP_1991_25_SEC)];
    let bytes = build_container(&records);
    let catalog = StarCatalog::from_bytes(&bytes).expect("single star");
    assert_eq!(catalog.len(), 1);
    let entry = catalog.entry(0).expect("entry");
    assert_eq!(entry.source_id(), 5);
    assert_eq!(entry.name(), "");
    assert!(!entry.has_name());
    assert!(!entry.has_rv());
    assert_eq!(entry.catalog_kind(), 0);
    let (min, max) = catalog.epoch_bounds().expect("bounds");
    assert_eq!(min, max);
}

#[test]
fn rejects_malformed_and_invalid_containers() {
    fn assert_rejected(bytes: &[u8]) {
        let result = catch_unwind(AssertUnwindSafe(|| {
            StarCatalog::from_bytes(bytes).map(|_| ())
        }));
        assert!(result.is_ok(), "parser panicked");
        assert!(result.expect("no panic").is_err(), "accepted invalid bytes");
    }

    assert_rejected(&[]);
    let valid = build_container(&cohort_sample());
    for length in [0, 1, 64, 127, 128, 255, 256, 383, 384, 500] {
        if length < valid.len() {
            assert_rejected(&valid[..length]);
        }
    }

    // Unsorted and duplicate source IDs.
    let unsorted = build_container(&[
        StarSpec::new(91_262, 1.0, 0.0),
        StarSpec::new(32_349, 2.0, 0.0),
    ]);
    assert_rejected(&unsorted);
    let duplicate = build_container(&[
        StarSpec::new(32_349, 1.0, 0.0),
        StarSpec::new(32_349, 2.0, 0.0),
    ]);
    assert_rejected(&duplicate);

    // Empty payload/container produced by the builder.
    let empty = build_container(&[]);
    assert_rejected(&empty);

    // Header and payload mutations (resealed so the checksum is valid).
    let base_records = [StarSpec::new(32_349, 1.0, 0.2)
        .with_parallax(0.1)
        .with_epoch(HIP_1991_25_DAY, HIP_1991_25_SEC)
        .with_flags(STAR_CATALOG_HIPPARCOS)
        .with_name("HIP 32349")];
    let base = build_container(&base_records);
    let mut cases: Vec<(&str, Vec<u8>)> = Vec::new();

    let mut push_mutation = |name: &'static str, mutate: &dyn Fn(&mut Vec<u8>)| {
        let mut bytes = base.clone();
        mutate(&mut bytes);
        reseal(&mut bytes);
        cases.push((name, bytes));
    };

    push_mutation("container magic", &|bytes| bytes[0] ^= 1);
    push_mutation("header version", &|bytes| w16(bytes, 8, 5));
    push_mutation("section series_id", &|bytes| {
        w32(bytes, SECTION_OFFSET + 64, 4)
    });
    push_mutation("section bank_mode", &|bytes| {
        w16(bytes, SECTION_OFFSET + 68, 3)
    });
    push_mutation("section validity", &|bytes| {
        wf64(bytes, SECTION_OFFSET + 16, 1.0);
    });
    push_mutation("aux magic", &|bytes| bytes[BANK_OFFSET] ^= 1);
    push_mutation("aux version", &|bytes| w16(bytes, BANK_OFFSET + 8, 2));
    push_mutation("aux kind", &|bytes| w16(bytes, BANK_OFFSET + 14, 99));
    push_mutation("aux schema", &|bytes| w16(bytes, BANK_OFFSET + 16, 2));
    push_mutation("aux flags", &|bytes| w16(bytes, BANK_OFFSET + 18, 1));
    push_mutation("aux required features", &|bytes| {
        w64(bytes, BANK_OFFSET + 80, 1);
    });
    push_mutation("aux data_len", &|bytes| {
        w64(bytes, BANK_OFFSET + 40, 12);
    });
    push_mutation("payload magic", &|bytes| bytes[PAYLOAD_OFFSET] ^= 1);
    push_mutation("payload version", &|bytes| {
        w16(bytes, PAYLOAD_OFFSET + 8, 2)
    });
    push_mutation("payload header_len", &|bytes| {
        w16(bytes, PAYLOAD_OFFSET + 10, 64)
    });
    push_mutation("payload flags", &|bytes| w32(bytes, PAYLOAD_OFFSET + 12, 1));
    push_mutation("payload representation", &|bytes| {
        w16(bytes, PAYLOAD_OFFSET + 16, 2)
    });
    push_mutation("payload frame", &|bytes| w16(bytes, PAYLOAD_OFFSET + 18, 2));
    push_mutation("payload time_scale", &|bytes| {
        w16(bytes, PAYLOAD_OFFSET + 20, 2)
    });
    push_mutation("payload epoch_encoding", &|bytes| {
        w16(bytes, PAYLOAD_OFFSET + 22, 2)
    });
    push_mutation("payload reserved0", &|bytes| {
        w32(bytes, PAYLOAD_OFFSET + 28, 1)
    });
    push_mutation("payload reserved tail", &|bytes| {
        bytes[PAYLOAD_OFFSET + 120] = 1;
    });
    push_mutation("payload entry_count zero", &|bytes| {
        w32(bytes, PAYLOAD_OFFSET + 24, 0);
    });
    push_mutation("payload entry_count too large", &|bytes| {
        w32(bytes, PAYLOAD_OFFSET + 24, 10_000_001);
    });
    push_mutation("payload astrometry_off", &|bytes| {
        w64(bytes, PAYLOAD_OFFSET + 32, 64);
    });
    push_mutation("payload astrometry_len", &|bytes| {
        w64(bytes, PAYLOAD_OFFSET + 40, 0);
    });
    push_mutation("payload name_pool_off", &|bytes| {
        w64(bytes, PAYLOAD_OFFSET + 48, 0);
    });
    push_mutation("payload name_pool_len", &|bytes| {
        w64(bytes, PAYLOAD_OFFSET + 56, 0);
    });
    push_mutation("payload epoch order", &|bytes| {
        wi32(bytes, PAYLOAD_OFFSET + 64, 1);
        wi32(bytes, PAYLOAD_OFFSET + 68, 0);
    });
    push_mutation("payload epoch min nonfinite", &|bytes| {
        wf64(bytes, PAYLOAD_OFFSET + 72, f64::NAN);
    });
    push_mutation("payload epoch max nonfinite", &|bytes| {
        wf64(bytes, PAYLOAD_OFFSET + 80, f64::INFINITY);
    });
    push_mutation("payload epoch min range", &|bytes| {
        wi32(bytes, PAYLOAD_OFFSET + 64, i32::MIN);
    });

    // Columns of the single record.
    let column_field = |column: usize, size: usize| payload_field(column, 0, size);
    push_mutation("source_id zero", &|bytes| {
        w64(bytes, column_field(0, 8), 0);
    });
    push_mutation("ra negative", &|bytes| {
        wf64(bytes, column_field(1, 8), -0.1);
    });
    push_mutation("ra out of range", &|bytes| {
        wf64(bytes, column_field(1, 8), TAU);
    });
    push_mutation("ra nonfinite", &|bytes| {
        wf64(bytes, column_field(1, 8), f64::NAN);
    });
    push_mutation("dec out of range", &|bytes| {
        wf64(bytes, column_field(2, 8), 2.0);
    });
    push_mutation("dec nonfinite", &|bytes| {
        wf64(bytes, column_field(2, 8), f64::NAN);
    });
    push_mutation("pm_ra out of range", &|bytes| {
        wf64(bytes, column_field(3, 8), 1.0e-3 + 1.0e-9);
    });
    push_mutation("pm_ra nonfinite", &|bytes| {
        wf64(bytes, column_field(3, 8), f64::NAN);
    });
    push_mutation("pm_dec out of range", &|bytes| {
        wf64(bytes, column_field(4, 8), -1.0e-3 - 1.0e-9);
    });
    push_mutation("pm_dec nonfinite", &|bytes| {
        wf64(bytes, column_field(4, 8), f64::INFINITY);
    });
    push_mutation("parallax out of range", &|bytes| {
        wf64(bytes, column_field(5, 8), 1.0e4 + 1.0);
    });
    push_mutation("parallax nonfinite", &|bytes| {
        wf64(bytes, column_field(5, 8), f64::NAN);
    });
    push_mutation("rv without flag", &|bytes| {
        wf64(bytes, column_field(6, 8), 1.0);
    });
    push_mutation("rv nonfinite", &|bytes| {
        wf64(bytes, column_field(6, 8), f64::NAN);
    });
    push_mutation("epoch day out of range", &|bytes| {
        wi32(bytes, column_field(7, 4), 2_921_940);
    });
    push_mutation("epoch sec negative", &|bytes| {
        wf64(bytes, column_field(8, 8), -1.0);
    });
    push_mutation("epoch sec too large", &|bytes| {
        wf64(bytes, column_field(8, 8), 86_400.0);
    });
    push_mutation("epoch sec nonfinite", &|bytes| {
        wf64(bytes, column_field(8, 8), f64::NAN);
    });
    push_mutation("unknown flags bit", &|bytes| {
        bytes[column_field(9, 1)] |= 0x10;
    });
    push_mutation("catalog kind 3", &|bytes| {
        bytes[column_field(9, 1)] |= 0x0c;
    });
    push_mutation("name without flag", &|bytes| {
        let flags = bytes[column_field(9, 1)];
        bytes[column_field(9, 1)] = flags & !STAR_FLAG_HAS_NAME;
    });
    push_mutation("name offset", &|bytes| {
        w32(bytes, column_field(10, 4), 1);
    });
    push_mutation("name length zero", &|bytes| {
        w16(bytes, column_field(11, 2), 0);
    });
    push_mutation("name length too large", &|bytes| {
        w16(bytes, column_field(11, 2), 257);
    });
    push_mutation("reserved u16", &|bytes| {
        w16(bytes, column_field(12, 2), 1);
    });
    push_mutation("padding between columns", &|bytes| {
        let padding = PAYLOAD_OFFSET + layout(1).starts[9] + 1;
        bytes[padding] = 1;
    });
    push_mutation("padding at block end", &|bytes| {
        let layout = layout(1);
        let end = layout.starts[12] + 2;
        bytes[PAYLOAD_OFFSET + end] = 1;
    });
    push_mutation("name control character", &|bytes| {
        let name_start = PAYLOAD_OFFSET + layout(1).name_pool_off;
        bytes[name_start] = 0;
    });
    push_mutation("name invalid utf8", &|bytes| {
        let name_start = PAYLOAD_OFFSET + layout(1).name_pool_off;
        bytes[name_start] = 0xff;
    });
    push_mutation("name pool length mismatch", &|bytes| {
        w64(bytes, PAYLOAD_OFFSET + 56, 8);
    });

    for (name, bytes) in &cases {
        let result = catch_unwind(AssertUnwindSafe(|| {
            StarCatalog::from_bytes_with_verify(bytes, Verify::HeaderOnly).map(|_| ())
        }));
        assert!(result.is_ok(), "{name}: parser panicked");
        assert!(
            result.expect("no panic").is_err(),
            "{name}: accepted invalid container"
        );
    }

    // Non-finite epoch header field has a typed field code.
    let mut nan_header = base.clone();
    wf64(&mut nan_header, PAYLOAD_OFFSET + 72, f64::NAN);
    reseal(&mut nan_header);
    assert!(matches!(
        StarCatalog::from_bytes(&nan_header),
        Err(DataError::NonFiniteAuxValue {
            aux_kind: 4,
            row: 0,
            field: 7
        })
    ));
}

#[test]
fn payload_checksum_is_enforced_by_default() {
    let records = [StarSpec::new(32_349, 1.0, 0.2)];
    let mut bytes = build_container(&records);
    // Change RA to another valid value without resealing: structure stays
    // valid, checksum must fail.
    let ra_offset = payload_field(1, 0, 8);
    wf64(&mut bytes, ra_offset, 2.0);

    assert!(matches!(
        StarCatalog::from_bytes(&bytes),
        Err(DataError::ChecksumMismatch { .. })
    ));
    let header_only =
        StarCatalog::from_bytes_with_verify(&bytes, Verify::HeaderOnly).expect("structural valid");
    assert_eq!(header_only.get(0).expect("star").ra_rad(), 2.0);
    assert!(matches!(
        StarCatalog::from_bytes_with_verify(&bytes, Verify::Payload),
        Err(DataError::ChecksumMismatch { .. })
    ));
}

#[test]
fn star_error_wraps_data_errors() {
    let error: StarError = DataError::InvalidMagic.into();
    assert_eq!(error, StarError::Container(DataError::InvalidMagic));
    assert!(error.to_string().contains("magic"));
    let _ = core::error::Error::source(&error);
}
