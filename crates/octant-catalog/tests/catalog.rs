//! Contract, resolver, loader and property tests for `octant-catalog`.

mod support;

use std::panic::{AssertUnwindSafe, catch_unwind};

use octant_catalog::{BodyName, Catalog, Elements, Lookup, ResolveError, TargetId};
use octant_data::{DataError, Verify};

use support::{
    CatalogSpec, build_container, chiron_elements, eros_elements, find_bytes, main_spec, reseal,
};

fn main_catalog_bytes() -> Vec<u8> {
    build_container(&main_spec())
}

fn elements_from(raw: [f64; 8]) -> Elements {
    Elements {
        epoch_jd_tt: raw[0],
        semi_major_axis_au: raw[1],
        eccentricity: raw[2],
        inclination_rad: raw[3],
        ascending_node_rad: raw[4],
        arg_periapsis_rad: raw[5],
        mean_anomaly_rad: raw[6],
        mean_motion_rad_day: raw[7],
    }
}

#[test]
fn chiron_lookup_by_id_name_alias_and_packed() {
    let bytes = main_catalog_bytes();
    let catalog = Catalog::from_bytes(&bytes).expect("valid synthetic catalog");
    assert_eq!(catalog.len(), 20);
    assert!(!catalog.is_empty());
    assert_eq!(catalog.bank().entry_count(), 20);
    assert_eq!(catalog.raw_bank().len(), 20);
    assert_eq!(catalog.bytes().len(), bytes.len());
    assert_eq!(catalog.bank().key_count(), 23);
    assert_eq!(catalog.bank().id_count(), 16);

    let chiron = catalog.get(0).expect("Chiron entry");
    assert_eq!(chiron.index, 0);
    assert_eq!(chiron.spk_id, 20_002_060);
    assert_eq!(chiron.legacy_id, Some(2_002_060));
    assert_eq!(chiron.name, "2060 Chiron");
    assert_eq!(chiron.packed_designation, Some("j77u00b"));
    assert_eq!(chiron.orbit_class, 2);
    assert_eq!(chiron.condition_code, 0);
    let expected: Elements = elements_from(chiron_elements());
    assert_eq!(chiron.elements, Some(expected));

    for name in [
        "Chiron",
        "  chiron  ",
        "CHIRON",
        "2060 Chiron",
        "95P",
        "95P/Chiron",
        "2060",
        "1977 UB",
    ] {
        let body = catalog
            .resolve_name(BodyName(name))
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(body.index, 0, "{name}");
        assert_eq!(body.spk_id, 20_002_060, "{name}");
    }
    for lookup in [
        Lookup::Name(BodyName("Chiron")),
        Lookup::Id(TargetId::Naif(20_002_060)),
        Lookup::Id(TargetId::Legacy(2_002_060)),
        Lookup::Id(TargetId::Mpc(2_060)),
        Lookup::Packed("J77U00B"),
        Lookup::Packed("  j77u00b  "),
    ] {
        let body = catalog.resolve(lookup).expect("Chiron lookup");
        assert_eq!(body.index, 0);
    }
    assert_eq!(
        catalog
            .resolve_id(TargetId::Naif(20_002_060))
            .map(|b| b.index),
        Ok(0)
    );
    assert_eq!(
        catalog
            .resolve_id(TargetId::Legacy(2_002_060))
            .map(|b| b.index),
        Ok(0)
    );
    assert_eq!(
        catalog.resolve_id(TargetId::Mpc(2_060)).map(|b| b.index),
        Ok(0)
    );
    // Eros via the same paths.
    let eros = catalog
        .resolve_name(BodyName(" 433   EROS "))
        .expect("Eros");
    assert_eq!(eros.index, 1);
    assert_eq!(eros.name, "433 Eros");
    assert_eq!(eros.packed_designation, Some("j33e00s"));
    assert_eq!(eros.elements, Some(elements_from(eros_elements())));
    assert_eq!(
        catalog.resolve_id(TargetId::Mpc(433)).map(|b| b.index),
        Ok(1)
    );
    assert_eq!(
        catalog.resolve(Lookup::Packed("J33E00S")).map(|b| b.index),
        Ok(1)
    );
}

#[test]
fn missing_elements_name_legacy_and_non_ascii() {
    let bytes = main_catalog_bytes();
    let catalog = Catalog::from_bytes(&bytes).expect("valid synthetic catalog");

    let no_elements = catalog.get(2).expect("no-elements entry");
    assert_eq!(no_elements.name, "No Elements");
    assert_eq!(no_elements.legacy_id, None);
    assert_eq!(no_elements.condition_code, 255);
    assert_eq!(no_elements.elements, None);
    assert_eq!(no_elements.packed_designation, None);
    assert_eq!(no_elements.orbit_class, 1);
    assert_eq!(
        catalog
            .resolve_name(BodyName("  NO    ELEMENTS  "))
            .map(|b| b.index),
        Ok(2)
    );

    let nameless = catalog.get(3).expect("nameless entry");
    assert_eq!(nameless.name, "");
    assert_eq!(nameless.legacy_id, Some(2_000_002));
    assert!(nameless.elements.is_some());
    assert_eq!(nameless.packed_designation, None);
    assert_eq!(
        catalog.resolve_name(BodyName("Nameless")).map(|b| b.index),
        Ok(3)
    );

    let non_ascii = catalog.get(4).expect("non-ASCII entry");
    assert_eq!(non_ascii.name, "67P/Чурюмова-Герасименко");
    // ASCII case and surrounding spaces are normalized; non-ASCII bytes are
    // preserved verbatim.
    assert_eq!(
        catalog
            .resolve_name(BodyName("  67P/чу   "))
            .map(|b| b.index),
        Ok(4)
    );
    assert_eq!(
        catalog
            .resolve_name(BodyName("67p/чурюмова-герасименко"))
            .map(|b| b.index),
        Ok(4)
    );
    assert_eq!(
        catalog.resolve_name(BodyName("67p/ЧУ")),
        Err(ResolveError::NotFound)
    );
}

#[test]
fn priorities_and_ambiguity() {
    let bytes = main_catalog_bytes();
    let catalog = Catalog::from_bytes(&bytes).expect("valid synthetic catalog");

    // Highest-priority body among distinct bodies wins.
    let shared = catalog.resolve_name(BodyName("shared")).expect("shared");
    assert_eq!(shared.index, 6);
    assert_eq!(shared.name, "Shared High");

    // A body with several keys collapses to its own maximum priority.
    let multi = catalog.resolve_name(BodyName("multi")).expect("multi");
    assert_eq!(multi.index, 9);
    assert_eq!(multi.name, "Multi Low");

    // Equal maximum priority across bodies is ambiguous.
    assert_eq!(
        catalog.resolve_name(BodyName("tie")),
        Err(ResolveError::AmbiguousName { candidates: 2 })
    );
    assert_eq!(
        catalog.resolve(Lookup::Packed("JMTIE")),
        Err(ResolveError::AmbiguousName { candidates: 2 })
    );

    // Naif searches every id_kind; priority picks the unique body.
    assert_eq!(
        catalog
            .resolve_id(TargetId::Naif(8_000_001))
            .map(|b| b.index),
        Ok(12)
    );
    assert_eq!(
        catalog.resolve_id(TargetId::Naif(8_000_002)),
        Err(ResolveError::Ambiguous { candidates: 2 })
    );

    // Mpc and Legacy filter by id_kind; Naif considers the whole ID index.
    assert_eq!(
        catalog
            .resolve_id(TargetId::Naif(8_000_003))
            .map(|b| b.index),
        Ok(16)
    );
    assert_eq!(
        catalog
            .resolve_id(TargetId::Mpc(8_000_003))
            .map(|b| b.index),
        Ok(16)
    );
    assert_eq!(
        catalog.resolve_id(TargetId::Legacy(8_000_003)),
        Err(ResolveError::NotFound)
    );
    assert_eq!(
        catalog
            .resolve_id(TargetId::Naif(8_000_004))
            .map(|b| b.index),
        Ok(19)
    );
    assert_eq!(
        catalog.resolve_id(TargetId::Mpc(8_000_004)),
        Err(ResolveError::NotFound)
    );

    // Several ID entries of one body collapse by max priority across bodies.
    assert_eq!(
        catalog
            .resolve_id(TargetId::Naif(8_000_006))
            .map(|b| b.index),
        Ok(17)
    );
    assert_eq!(
        catalog
            .resolve_id(TargetId::Mpc(8_000_006))
            .map(|b| b.index),
        Ok(18)
    );
}

#[test]
fn packed_lookup_only_uses_packed_keys() {
    let bytes = main_catalog_bytes();
    let catalog = Catalog::from_bytes(&bytes).expect("valid synthetic catalog");

    // "chiron" is a Name key, not a PackedMpc key.
    assert_eq!(
        catalog.resolve(Lookup::Packed("chiron")),
        Err(ResolveError::NotFound)
    );
    assert_eq!(catalog.resolve_packed("J77U00B").map(|b| b.index), Ok(0));
    // A name lookup still finds packed keys because Name searches all kinds.
    assert_eq!(
        catalog.resolve_name(BodyName("J77U00B")).map(|b| b.index),
        Ok(0)
    );
}

#[test]
fn not_found_and_out_of_range() {
    let bytes = main_catalog_bytes();
    let catalog = Catalog::from_bytes(&bytes).expect("valid synthetic catalog");

    assert_eq!(
        catalog.resolve_name(BodyName("missing")),
        Err(ResolveError::NotFound)
    );
    assert_eq!(
        catalog.resolve_id(TargetId::Naif(123_456_789)),
        Err(ResolveError::NotFound)
    );
    assert_eq!(
        catalog.resolve_id(TargetId::Naif(0)),
        Err(ResolveError::NotFound)
    );
    assert_eq!(
        catalog.resolve_id(TargetId::Naif(-42)),
        Err(ResolveError::NotFound)
    );
    assert_eq!(
        catalog.resolve_id(TargetId::Mpc(u32::MAX)),
        Err(ResolveError::NotFound)
    );
    assert_eq!(
        catalog.resolve_id(TargetId::Mpc(0)),
        Err(ResolveError::NotFound)
    );
    assert_eq!(
        catalog.resolve(Lookup::Packed("no-such-packed")),
        Err(ResolveError::NotFound)
    );
    // Empty and whitespace-only queries normalize to an empty key.
    assert_eq!(
        catalog.resolve_name(BodyName("")),
        Err(ResolveError::NotFound)
    );
    assert_eq!(
        catalog.resolve_name(BodyName("   \t  ")),
        Err(ResolveError::NotFound)
    );
    let long = "a".repeat(20_000);
    assert_eq!(
        catalog.resolve_name(BodyName(&long)),
        Err(ResolveError::NotFound)
    );
    assert_eq!(catalog.get(20), None);
    assert_eq!(catalog.get(u32::MAX), None);
}

#[test]
fn catalog_without_elements_flag() {
    let mut spec = CatalogSpec::new(false);
    spec.entries.push(support::EntrySpec {
        spk_id: 20_000_900,
        legacy_id: 2_000_900,
        orbit_class: 1,
        condition_code: 0,
        name: "Plain Rock",
        elements: None,
    });
    spec.keys.push(support::KeySpec {
        key: "plain rock",
        key_kind: 0,
        priority: 100,
        body_index: 0,
    });
    spec.ids.push(support::IdSpec {
        id: 20_000_900,
        body_index: 0,
        id_kind: 0,
        priority: 100,
    });
    let bytes = build_container(&spec);
    let catalog = Catalog::from_bytes(&bytes).expect("valid no-elements catalog");
    assert_eq!(catalog.len(), 1);
    assert!(!catalog.is_empty());
    assert!(!catalog.bank().has_elements());
    let body = catalog.resolve_name(BodyName("Plain Rock")).expect("rock");
    assert_eq!(body.index, 0);
    assert_eq!(body.elements, None);
    assert_eq!(body.legacy_id, Some(2_000_900));
}

#[test]
fn from_store_and_header_only() {
    let bytes = main_catalog_bytes();
    let slice: &[u8] = &bytes;
    let catalog = Catalog::from_store(slice).expect("from_store slice");
    assert_eq!(catalog.len(), 20);
    assert_eq!(
        catalog.resolve_name(BodyName("Chiron")).map(|b| b.index),
        Ok(0)
    );
    let store = &bytes[..];
    let catalog =
        Catalog::from_store_with_verify(&store, Verify::HeaderOnly).expect("store verify");
    assert_eq!(catalog.len(), 20);
    let _ = &catalog;
}

#[test]
fn invalid_containers_never_panic() {
    assert!(Catalog::from_bytes(&[]).is_err());
    assert!(matches!(
        Catalog::from_bytes(&[]),
        Err(DataError::Truncated {
            needed: 128,
            available: 0
        })
    ));
    assert!(matches!(
        Catalog::from_bytes(&[0_u8; 1024]),
        Err(DataError::InvalidMagic)
    ));

    let valid = main_catalog_bytes();

    // Wrong format version (v5 is rejected, never parsed as v6).
    let mut v5 = valid.clone();
    v5[8..10].copy_from_slice(&5_u16.to_le_bytes());
    assert!(matches!(
        Catalog::from_bytes(&v5),
        Err(DataError::UnsupportedVersion {
            found: 5,
            supported: 6
        })
    ));

    // Every truncation must fail cleanly.
    for len in 0..valid.len() {
        let result = catch_unwind(AssertUnwindSafe(|| {
            let _ = Catalog::from_bytes(&valid[..len]);
        }));
        assert!(result.is_ok(), "panic on truncation to {len}");
        assert!(
            Catalog::from_bytes(&valid[..len]).is_err(),
            "truncation to {len} must be rejected"
        );
    }

    // Corrupt structure (bank magic).
    let mut bad_magic = valid.clone();
    let bank_offset = support::BANK_OFFSET;
    bad_magic[bank_offset] ^= 0xff;
    assert!(Catalog::from_bytes(&bad_magic).is_err());

    // Corrupt payload byte keeps the structure valid but fails Verify::Payload.
    let mut bad_sha = valid.clone();
    let name_pos = find_bytes(&bad_sha, b"2060 Chiron");
    bad_sha[name_pos] = b'X';
    assert!(matches!(
        Catalog::from_bytes(&bad_sha),
        Err(DataError::ChecksumMismatch { .. })
    ));
    assert!(
        Catalog::from_bytes_with_verify(&bad_sha, Verify::HeaderOnly).is_ok(),
        "HeaderOnly skips the checksum but validates structure"
    );
    // Re-sealing the modified payload makes it valid again.
    reseal(&mut bad_sha);
    let catalog = Catalog::from_bytes(&bad_sha).expect("resealed catalog");
    assert_eq!(
        catalog.resolve_name(BodyName("Chiron")).map(|b| b.index),
        Ok(0)
    );

    // Corrupt structural bytes across the payload never panic.
    let mut state = 0x1234_5678_9abc_def0_u64;
    for _ in 0..300 {
        let mut mutated = valid.clone();
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let index = (state as usize) % mutated.len();
        mutated[index] ^= (state >> 32) as u8;
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            if let Ok(catalog) = Catalog::from_bytes(&mutated) {
                let _ = catalog.resolve_name(BodyName("CHIRON"));
                let _ = catalog.resolve_id(TargetId::Naif(20_002_060));
                let _ = catalog.resolve(Lookup::Packed("j77u00b"));
                let _ = catalog.get(0);
            }
        }));
        assert!(outcome.is_ok(), "panic on mutated catalog at byte {index}");
    }

    // Random byte arrays of various lengths never panic.
    let mut state = 0x0fed_cba9_8765_4321_u64;
    for length in [0_usize, 1, 7, 63, 64, 127, 128, 129, 255, 256, 511, 1024] {
        let mut bytes = vec![0_u8; length];
        for byte in &mut bytes {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            *byte = (state >> 24) as u8;
        }
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let _ = Catalog::from_bytes(&bytes);
        }));
        assert!(outcome.is_ok(), "panic on random bytes length {length}");
    }
}

#[test]
fn property_random_queries_and_lookups_do_not_panic() {
    let bytes = main_catalog_bytes();
    let catalog = Catalog::from_bytes(&bytes).expect("valid synthetic catalog");
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let alphabet: &[char] = &[
        ' ', 'A', 'Z', 'a', 'z', '0', '9', '/', '-', 'Ч', 'у', 'Ж', 'ß', 'é', '\t',
    ];
    for _ in 0..5_000 {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let len = (state as usize) % 24;
        let mut query = String::new();
        for _ in 0..len {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let choice = alphabet[(state as usize) % alphabet.len()];
            query.push(choice);
        }
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let name = catalog.resolve_name(BodyName(&query));
            let packed = catalog.resolve_packed(&query);
            let lookup = catalog.resolve(Lookup::Name(BodyName(&query)));
            let id_value = (state as i32).wrapping_abs();
            let by_id = catalog.resolve_id(TargetId::Naif(id_value));
            let by_mpc = catalog.resolve_id(TargetId::Mpc(id_value as u32));
            let by_legacy = catalog.resolve_id(TargetId::Legacy(id_value));
            for body in [name, packed, lookup, by_id, by_mpc, by_legacy]
                .into_iter()
                .flatten()
            {
                assert!((body.index as usize) < catalog.len());
                assert!(body.spk_id > 0);
                if let Some(elements) = body.elements {
                    for value in [
                        elements.epoch_jd_tt,
                        elements.semi_major_axis_au,
                        elements.eccentricity,
                        elements.inclination_rad,
                        elements.ascending_node_rad,
                        elements.arg_periapsis_rad,
                        elements.mean_anomaly_rad,
                        elements.mean_motion_rad_day,
                    ] {
                        assert!(value.is_finite());
                    }
                }
            }
        }));
        assert!(outcome.is_ok(), "panic on query {query:?}");
    }
}

#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
mod std_file_loader {
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use octant_catalog::{BodyName, Catalog, File};
    use octant_data::{DataError, DataRoot, Verify};

    use super::{find_bytes, main_catalog_bytes};

    struct TempCatalog {
        dir: PathBuf,
        root: DataRoot,
        path: PathBuf,
        bad_path: PathBuf,
    }

    impl TempCatalog {
        fn new() -> Self {
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let unique = format!(
                "octant-catalog-test-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            );
            let dir = std::env::temp_dir().join(unique);
            fs::create_dir_all(&dir).expect("temp dir");
            let path = dir.join("small-bodies.octant");
            let bytes = main_catalog_bytes();
            fs::write(&path, &bytes).expect("write catalog");

            // Corrupted checksum in a file is rejected by the payload-verifying loader.
            let mut corrupted = bytes;
            let pos = find_bytes(&corrupted, b"2060 Chiron");
            corrupted[pos] = b'Z';
            let bad_path = dir.join("bad.octant");
            fs::write(&bad_path, &corrupted).expect("write corrupt catalog");

            let root = DataRoot::new(&dir).expect("data root");
            Self {
                dir,
                root,
                path,
                bad_path,
            }
        }
    }

    impl Drop for TempCatalog {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    fn assert_payload_catalog(file: &File) {
        assert_eq!(file.verify_mode(), Verify::Payload);
        assert!(!file.payload_verified());
        let catalog = file.catalog().expect("catalog");
        assert!(file.payload_verified());
        assert_eq!(catalog.len(), 20);
        assert_eq!(
            catalog.resolve_name(BodyName("Chiron")).map(|b| b.index),
            Ok(0)
        );
        let catalog = Catalog::from_file(file).expect("from_file");
        assert_eq!(catalog.len(), 20);
    }

    fn assert_corrupt_rejected(file: Result<File, octant_data::LoadError>) {
        let bad = file.expect("open corrupt catalog");
        assert!(matches!(
            bad.catalog(),
            Err(DataError::ChecksumMismatch { .. })
        ));
    }

    #[cfg(feature = "mmap")]
    #[test]
    fn mmap_file_loader_roundtrip() {
        let fixture = TempCatalog::new();

        // The bundled allowlisted name `small-bodies.octant` opens without any
        // explicit environment variable.
        let file = File::open(&fixture.root).expect("open bundled catalog");
        assert_payload_catalog(&file);

        let file = File::open_path(&fixture.root, &fixture.path).expect("open catalog");
        assert_payload_catalog(&file);

        let file =
            File::open_with_verify(&fixture.root, Verify::HeaderOnly).expect("open header only");
        assert!(!file.payload_verified());
        assert_eq!(file.catalog().expect("header only catalog").len(), 20);
        assert!(!file.payload_verified());
        file.verify_payload().expect("explicit payload verify");
        assert!(file.payload_verified());

        assert_corrupt_rejected(File::open_path(&fixture.root, &fixture.bad_path));
    }

    #[cfg(feature = "copy-fallback")]
    #[test]
    fn copy_fallback_file_loader_roundtrip() {
        let fixture = TempCatalog::new();

        let file = File::open_copy(&fixture.root).expect("open bundled catalog copy");
        assert_payload_catalog(&file);

        let file = File::open_path_copy(&fixture.root, &fixture.path).expect("open catalog copy");
        assert_payload_catalog(&file);

        assert_corrupt_rejected(File::open_path_copy(&fixture.root, &fixture.bad_path));
    }

    // `std::env::set_var` is unsafe in edition 2024, so the environment is
    // prepared by a child test process via `Command::env` instead of mutating
    // the shared test-process environment.
    #[cfg(any(feature = "mmap", feature = "copy-fallback"))]
    #[test]
    fn open_from_env_discovers_bundled_catalog() {
        if std::env::var_os("OCTANT_CATALOG_TEST_CHILD").is_some() {
            assert!(std::env::var_os("OCTANT_CATALOG_FILE").is_none());
            assert!(std::env::var_os("OCTANT_SMALL_BODIES_FILE").is_none());
            let dir = std::env::var_os("OCTANT_DATA_DIR").expect("child OCTANT_DATA_DIR");
            let canonical = fs::canonicalize(&dir).expect("canonicalize child dir");
            let file = File::open_from_env().expect("open_from_env bundled catalog");
            assert_eq!(file.root(), canonical.as_path());
            assert_payload_catalog(&file);
            return;
        }

        let fixture = TempCatalog::new();
        let executable = std::env::current_exe().expect("test executable");
        let output = std::process::Command::new(executable)
            .args([
                "--exact",
                "std_file_loader::open_from_env_discovers_bundled_catalog",
                "--nocapture",
            ])
            .env("OCTANT_CATALOG_TEST_CHILD", "1")
            .env("OCTANT_DATA_DIR", &fixture.dir)
            .env_remove("OCTANT_CATALOG_FILE")
            .env_remove("OCTANT_SMALL_BODIES_FILE")
            .env_remove("OCTANT_MAX_FILE_SIZE")
            .output()
            .expect("spawn child test");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success(),
            "child open_from_env test failed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
        );
        assert!(stdout.contains("1 passed"), "child ran no test:\n{stdout}");
    }
}
