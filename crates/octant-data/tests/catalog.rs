//! Contract, validation and property tests for `OCTCAT1` catalog banks.

use std::panic::{AssertUnwindSafe, catch_unwind};

use octant_data::ids::{BankKind, CatalogIdKind, CatalogKeyKind, OrbitClass, TermSchema};
use octant_data::{
    CATALOG_CONDITION_UNKNOWN, CATALOG_ELEMENTS_FRAME_ID_ECLIPJ2000,
    CATALOG_ELEMENTS_FRAME_SCHEME_NAIF, CATALOG_ELEMENTS_TIME_SCALE_TT, CATALOG_FLAG_HAS_ELEMENTS,
    CATALOG_SCHEMA, CATALOG_SERVICE_ID, CHUNK_SIZE, Container, DataError, ENDIANNESS_MARKER,
    EXTENSION_ENTRY_HEADER_LEN, EXTENSION_FLAG_CRITICAL, EXTENSION_HEADER_LEN, EXTENSION_MAGIC,
    EXTENSION_VERSION, FORMAT_VERSION_V5, FORMAT_VERSION_V6, HEADER_FLAG_CHUNKED_SHA256,
    HEADER_LEN, MAGIC, MAX_CATALOG_INDEX_ENTRIES, ROOT_DOMAIN, SECTION_LEN, TermView, Verify,
};

const BANK_OFFSET: usize = HEADER_LEN + SECTION_LEN;
const BASE_ENTRY_LEN_SINGLE: usize = 20;

#[derive(Clone)]
struct EntrySpec {
    spk_id: i32,
    legacy_id: i32,
    orbit_class: u8,
    condition_code: u8,
    name: &'static str,
    elements: Option<[f64; 8]>,
}

#[derive(Clone)]
struct KeySpec {
    key: &'static str,
    key_kind: u8,
    priority: u8,
    body_index: u32,
}

#[derive(Clone)]
struct IdSpec {
    id: i32,
    body_index: u32,
    id_kind: u8,
    priority: u8,
}

#[derive(Clone)]
struct CatalogSpec {
    has_elements: bool,
    entries: Vec<EntrySpec>,
    keys: Vec<KeySpec>,
    ids: Vec<IdSpec>,
    extension: Option<Vec<u8>>,
    tail_pad: usize,
}

impl CatalogSpec {
    fn new(has_elements: bool) -> Self {
        Self {
            has_elements,
            entries: Vec::new(),
            keys: Vec::new(),
            ids: Vec::new(),
            extension: None,
            tail_pad: 0,
        }
    }
}

fn chiron_elements() -> [f64; 8] {
    [
        2451545.0,
        13.70,
        0.381,
        0.118,
        209.3_f64.to_radians(),
        339.5_f64.to_radians(),
        40.0_f64.to_radians(),
        0.004_8,
    ]
}

fn minimal_spec(has_elements: bool) -> CatalogSpec {
    let mut spec = CatalogSpec::new(has_elements);
    spec.entries.push(EntrySpec {
        spk_id: 20_002_060,
        legacy_id: 2_002_060,
        orbit_class: OrbitClass::Comet.id(),
        condition_code: 0,
        name: "2060 Chiron",
        elements: has_elements.then(chiron_elements),
    });
    spec.keys = vec![
        KeySpec {
            key: "chiron",
            key_kind: CatalogKeyKind::Name.id(),
            priority: 100,
            body_index: 0,
        },
        KeySpec {
            key: "95p",
            key_kind: CatalogKeyKind::Alias.id(),
            priority: 80,
            body_index: 0,
        },
        KeySpec {
            key: "1977 ub",
            key_kind: CatalogKeyKind::Designation.id(),
            priority: 70,
            body_index: 0,
        },
    ];
    spec.ids = vec![
        IdSpec {
            id: 20_002_060,
            body_index: 0,
            id_kind: CatalogIdKind::PrimarySpk.id(),
            priority: 100,
        },
        IdSpec {
            id: 2_002_060,
            body_index: 0,
            id_kind: CatalogIdKind::LegacySpk.id(),
            priority: 90,
        },
    ];
    spec
}

fn chiron_catalog_spec() -> CatalogSpec {
    let mut spec = CatalogSpec::new(true);
    spec.entries = vec![
        EntrySpec {
            spk_id: 20_002_060,
            legacy_id: 2_002_060,
            orbit_class: OrbitClass::Comet.id(),
            condition_code: 0,
            name: "2060 Chiron",
            elements: Some(chiron_elements()),
        },
        EntrySpec {
            spk_id: 20_000_433,
            legacy_id: 2_000_433,
            orbit_class: OrbitClass::Asteroid.id(),
            condition_code: 1,
            name: "433 Eros",
            elements: Some([
                2451545.0,
                1.458,
                0.223,
                0.177,
                304.3_f64.to_radians(),
                178.9_f64.to_radians(),
                96.0_f64.to_radians(),
                0.559_9,
            ]),
        },
    ];
    spec.keys = vec![
        KeySpec {
            key: "chiron",
            key_kind: CatalogKeyKind::Name.id(),
            priority: 100,
            body_index: 0,
        },
        KeySpec {
            key: "95p",
            key_kind: CatalogKeyKind::Alias.id(),
            priority: 80,
            body_index: 0,
        },
        KeySpec {
            key: "95p/chiron",
            key_kind: CatalogKeyKind::Alias.id(),
            priority: 85,
            body_index: 0,
        },
        KeySpec {
            key: "1977 ub",
            key_kind: CatalogKeyKind::Designation.id(),
            priority: 70,
            body_index: 0,
        },
        KeySpec {
            key: "2060",
            key_kind: CatalogKeyKind::Alias.id(),
            priority: 60,
            body_index: 0,
        },
        KeySpec {
            key: "433 eros",
            key_kind: CatalogKeyKind::Name.id(),
            priority: 100,
            body_index: 1,
        },
    ];
    spec.ids = vec![
        IdSpec {
            id: 20_002_060,
            body_index: 0,
            id_kind: CatalogIdKind::PrimarySpk.id(),
            priority: 100,
        },
        IdSpec {
            id: 2_002_060,
            body_index: 0,
            id_kind: CatalogIdKind::LegacySpk.id(),
            priority: 90,
        },
        IdSpec {
            id: 2060,
            body_index: 0,
            id_kind: CatalogIdKind::Mpc.id(),
            priority: 80,
        },
        IdSpec {
            id: 20_000_433,
            body_index: 1,
            id_kind: CatalogIdKind::PrimarySpk.id(),
            priority: 100,
        },
        IdSpec {
            id: 2_000_433,
            body_index: 1,
            id_kind: CatalogIdKind::LegacySpk.id(),
            priority: 90,
        },
    ];
    spec
}

fn w16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn w32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn wi32(bytes: &mut [u8], offset: usize, value: i32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn w64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn wf64(bytes: &mut [u8], offset: usize, value: f64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn r32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().expect("u32"))
}

fn r64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().expect("u64"))
}

fn align(value: usize, alignment: usize) -> usize {
    value.div_ceil(alignment) * alignment
}

fn build_bank(spec: &CatalogSpec) -> Vec<u8> {
    let entry_count = spec.entries.len();
    assert!(
        entry_count > 0,
        "synthetic catalogs have at least one entry"
    );

    let mut pool = Vec::new();
    let mut name_spans = Vec::with_capacity(entry_count);
    for entry in &spec.entries {
        if entry.name.is_empty() {
            name_spans.push((0_u32, 0_u16));
        } else {
            let start = pool.len();
            pool.extend_from_slice(entry.name.as_bytes());
            name_spans.push((start as u32, entry.name.len() as u16));
        }
    }

    let mut key_builds: Vec<(KeySpec, u32, u16)> = spec
        .keys
        .iter()
        .map(|key| {
            let start = pool.len();
            pool.extend_from_slice(key.key.as_bytes());
            (key.clone(), start as u32, key.key.len() as u16)
        })
        .collect();
    key_builds.sort_by(|a, b| {
        a.0.key
            .as_bytes()
            .cmp(b.0.key.as_bytes())
            .then(a.0.body_index.cmp(&b.0.body_index))
            .then(a.0.key_kind.cmp(&b.0.key_kind))
    });

    let mut id_builds = spec.ids.clone();
    id_builds.sort_by(|a, b| {
        a.id.cmp(&b.id)
            .then(a.body_index.cmp(&b.body_index))
            .then(a.id_kind.cmp(&b.id_kind))
    });

    // Build the packed SoA base columns (20 bytes per entry).
    let mut entry_block = vec![0_u8; entry_count * 20];
    let n = entry_count;
    for (index, entry) in spec.entries.iter().enumerate() {
        let (name_off, name_len) = name_spans[index];
        let flags = if entry.name.is_empty() { 0 } else { 1 << 1 }
            | if entry.elements.is_some() { 1 } else { 0 };
        entry_block[index * 4..index * 4 + 4].copy_from_slice(&entry.spk_id.to_le_bytes());
        entry_block[n * 4 + index * 4..n * 4 + index * 4 + 4]
            .copy_from_slice(&entry.legacy_id.to_le_bytes());
        entry_block[n * 8 + index] = entry.orbit_class;
        entry_block[n * 9 + index] = entry.condition_code;
        entry_block[n * 10 + index] = flags;
        entry_block[n * 11 + index] = 0;
        entry_block[n * 12 + index * 4..n * 12 + index * 4 + 4]
            .copy_from_slice(&name_off.to_le_bytes());
        entry_block[n * 16 + index * 2..n * 16 + index * 2 + 2]
            .copy_from_slice(&name_len.to_le_bytes());
        entry_block[n * 18 + index * 2..n * 18 + index * 2 + 2]
            .copy_from_slice(&0_u16.to_le_bytes());
    }
    let aligned_base = align(entry_block.len(), 8);
    entry_block.resize(aligned_base, 0);
    if spec.has_elements {
        for column in 0..8 {
            for entry in &spec.entries {
                let value = entry.elements.map_or(0.0, |elements| elements[column]);
                entry_block.extend_from_slice(&value.to_le_bytes());
            }
        }
    }
    let entry_len = entry_block.len();

    let mut bank = vec![0_u8; BANK_OFFSET];
    let entry_off = bank.len();
    bank.extend_from_slice(&entry_block);

    let (key_index_off, key_index_len) = if key_builds.is_empty() {
        (0_u64, 0_u64)
    } else {
        let off = align(bank.len(), 8);
        bank.resize(off, 0);
        for (key, key_off, key_len) in &key_builds {
            bank.extend_from_slice(&key_off.to_le_bytes());
            bank.extend_from_slice(&key_len.to_le_bytes());
            bank.push(key.key_kind);
            bank.push(key.priority);
            bank.extend_from_slice(&key.body_index.to_le_bytes());
            bank.extend_from_slice(&0_u32.to_le_bytes());
        }
        (off as u64, (key_builds.len() * 16) as u64)
    };

    let (id_index_off, id_index_len) = if id_builds.is_empty() {
        (0_u64, 0_u64)
    } else {
        let off = align(bank.len(), 8);
        bank.resize(off, 0);
        for id in &id_builds {
            bank.extend_from_slice(&id.id.to_le_bytes());
            bank.extend_from_slice(&id.body_index.to_le_bytes());
            bank.push(id.id_kind);
            bank.push(id.priority);
            bank.extend_from_slice(&0_u16.to_le_bytes());
            // `#[repr(C)] CatalogIdEntry` occupies 16 bytes; the trailing
            // 4 bytes are zero padding.
            bank.extend_from_slice(&0_u32.to_le_bytes());
        }
        (off as u64, (id_builds.len() * 16) as u64)
    };

    let (string_off, string_len) = if pool.is_empty() {
        (0_u64, 0_u64)
    } else {
        let off = align(bank.len(), 8);
        bank.resize(off, 0);
        bank.extend_from_slice(&pool);
        (off as u64, pool.len() as u64)
    };

    let (ext_off, ext_len) = if let Some(extension) = &spec.extension {
        let off = align(bank.len(), 8);
        bank.resize(off, 0);
        bank.extend_from_slice(extension);
        (off as u64, extension.len() as u64)
    } else {
        (0_u64, 0_u64)
    };

    let required_len = align(bank.len() + spec.tail_pad, 64);
    bank.resize(required_len, 0);

    bank[..8].copy_from_slice(&octant_data::CATALOG_BANK_MAGIC);
    w16(&mut bank, 8, octant_data::CATALOG_BANK_VERSION);
    w16(&mut bank, 10, 256);
    w16(&mut bank, 12, 3);
    w16(&mut bank, 14, CATALOG_SCHEMA);
    w32(
        &mut bank,
        16,
        if spec.has_elements {
            CATALOG_FLAG_HAS_ELEMENTS
        } else {
            0
        },
    );
    w32(&mut bank, 20, entry_count as u32);
    w32(&mut bank, 24, key_builds.len() as u32);
    w32(&mut bank, 28, id_builds.len() as u32);
    let bank_len = bank.len() as u64;
    w64(&mut bank, 32, bank_len);
    w64(&mut bank, 40, entry_off as u64);
    w64(&mut bank, 48, entry_len as u64);
    w64(&mut bank, 56, key_index_off);
    w64(&mut bank, 64, key_index_len);
    w64(&mut bank, 72, id_index_off);
    w64(&mut bank, 80, id_index_len);
    w64(&mut bank, 88, string_off);
    w64(&mut bank, 96, string_len);
    bank[104] = CATALOG_ELEMENTS_FRAME_SCHEME_NAIF;
    bank[105] = CATALOG_ELEMENTS_TIME_SCALE_TT;
    w16(&mut bank, 106, 0);
    wi32(&mut bank, 108, CATALOG_ELEMENTS_FRAME_ID_ECLIPJ2000);
    w32(&mut bank, 112, 0);
    w32(&mut bank, 116, 0);
    w64(&mut bank, 120, ext_off);
    w64(&mut bank, 128, ext_len);
    w64(&mut bank, 136, 0);
    // validate helper offsets are what the test expects
    assert_eq!(r64(&bank, 32), bank.len() as u64);
    bank
}

fn chunk_digests(bytes: &[u8], chunk_table_offset: usize) -> Vec<[u8; 32]> {
    let mut digests = Vec::new();
    let mut start = HEADER_LEN;
    while start < chunk_table_offset {
        let end = (start + CHUNK_SIZE).min(chunk_table_offset);
        digests.push(octant_data::sha256(&bytes[start..end]));
        start = end;
    }
    digests
}

fn root_digest(hashed_len: u64, digests: &[[u8; 32]]) -> [u8; 32] {
    let mut data = Vec::new();
    data.extend_from_slice(ROOT_DOMAIN);
    data.extend_from_slice(&(CHUNK_SIZE as u64).to_le_bytes());
    data.extend_from_slice(&hashed_len.to_le_bytes());
    data.extend_from_slice(&(digests.len() as u64).to_le_bytes());
    for digest in digests {
        data.extend_from_slice(digest);
    }
    octant_data::sha256(&data)
}

fn seal_v6(bytes: &mut Vec<u8>, chunk_table_offset: usize) {
    let hashed_len = chunk_table_offset as u64 - HEADER_LEN as u64;
    let digests = chunk_digests(bytes, chunk_table_offset);
    let total_len = align(chunk_table_offset + digests.len() * 32, 64);
    bytes.resize(total_len, 0);
    for (index, digest) in digests.iter().enumerate() {
        let base = chunk_table_offset + index * 32;
        bytes[base..base + 32].copy_from_slice(digest);
    }
    let root = root_digest(hashed_len, &digests);
    bytes[56..88].copy_from_slice(&root);
    w64(bytes, 24, total_len as u64);
    w64(bytes, 120, chunk_table_offset as u64);
    let flags = r32(bytes, 16);
    w32(bytes, 16, flags | HEADER_FLAG_CHUNKED_SHA256);
}

fn reseal(bytes: &mut Vec<u8>) {
    let chunk_table_offset = r64(bytes, 120) as usize;
    seal_v6(bytes, chunk_table_offset);
}

fn build_container(spec: &CatalogSpec) -> Vec<u8> {
    let bank = build_bank(spec);
    let table_len = SECTION_LEN;
    let bank_offset = align(HEADER_LEN + table_len, 64);
    let content_len = align(bank_offset + bank.len(), 64);
    let mut bytes = vec![0_u8; content_len];
    bytes[..8].copy_from_slice(&MAGIC);
    w16(&mut bytes, 8, FORMAT_VERSION_V6);
    w16(&mut bytes, 10, HEADER_LEN as u16);
    w32(&mut bytes, 12, ENDIANNESS_MARKER);
    w32(&mut bytes, 16, 0);
    w64(&mut bytes, 24, content_len as u64);
    w64(&mut bytes, 32, HEADER_LEN as u64);
    w64(&mut bytes, 40, table_len as u64);
    w32(&mut bytes, 48, 1);

    let base = HEADER_LEN;
    // Service section fields are all zero.
    w16(&mut bytes, base + 8, TermSchema::UniversalV6.id());
    bytes[base + 10] = BankKind::Catalog.id();
    wf64(&mut bytes, base + 16, 0.0);
    wf64(&mut bytes, base + 24, 0.0);
    w64(&mut bytes, base + 32, bank_offset as u64);
    w64(&mut bytes, base + 40, bank.len() as u64);
    w64(&mut bytes, base + 48, spec.entries.len() as u64);
    w32(&mut bytes, base + 64, CATALOG_SERVICE_ID);
    w16(&mut bytes, base + 68, CATALOG_SCHEMA);
    bytes[bank_offset..bank_offset + bank.len()].copy_from_slice(&bank);
    seal_v6(&mut bytes, content_len);
    bytes
}

fn tlv_with_entries(entries: &[(u16, u16, &[u8])]) -> Vec<u8> {
    let mut out = vec![0_u8; EXTENSION_HEADER_LEN];
    out[..EXTENSION_MAGIC.len()].copy_from_slice(&EXTENSION_MAGIC);
    w16(&mut out, 8, EXTENSION_VERSION);
    w16(&mut out, 10, entries.len() as u16);
    w32(&mut out, 12, 0);
    for &(tag, flags, value) in entries {
        let header_start = out.len();
        out.extend_from_slice(&[0_u8; EXTENSION_ENTRY_HEADER_LEN]);
        w16(&mut out, header_start, tag);
        w16(&mut out, header_start + 2, flags);
        w32(&mut out, header_start + 4, value.len() as u32);
        out.extend_from_slice(value);
        let padded = align(out.len(), 8);
        out.resize(padded, 0);
    }
    out
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> usize {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
        .expect("needle present")
}

#[test]
fn valid_catalog_with_elements_and_chiron() {
    let bytes = build_container(&chiron_catalog_spec());
    let container = Container::parse(&bytes, Verify::Payload).expect("valid catalog container");
    assert_eq!(container.section_count(), 1);
    let section = container.section(0).expect("catalog section");
    assert_eq!(section.bank_kind, BankKind::Catalog.id());
    assert_eq!(section.series_id, CATALOG_SERVICE_ID);
    assert_eq!(section.bank_mode_id(), CATALOG_SCHEMA);
    assert_eq!(section.term_count, 2);
    assert_eq!(section.validity_start, 0.0);
    assert_eq!(section.validity_end, 0.0);

    let bank = container.catalog_bank(0).expect("catalog bank");
    assert_eq!(section.catalog_bank().expect("section catalog"), bank);
    assert!(matches!(section.terms_view(), Ok(TermView::Catalog(_))));
    assert_eq!(bank.len(), 2);
    assert!(!bank.is_empty());
    assert_eq!(bank.entry_count(), 2);
    assert_eq!(bank.key_count(), 6);
    assert_eq!(bank.id_count(), 5);
    assert!(bank.has_elements());
    assert_eq!(bank.flags(), CATALOG_FLAG_HAS_ELEMENTS);
    assert_eq!(
        bank.elements_frame_scheme(),
        CATALOG_ELEMENTS_FRAME_SCHEME_NAIF
    );
    assert_eq!(bank.elements_time_scale(), CATALOG_ELEMENTS_TIME_SCALE_TT);
    assert_eq!(
        bank.elements_frame_id(),
        CATALOG_ELEMENTS_FRAME_ID_ECLIPJ2000
    );
    assert!(bank.entry(bank.len()).is_none());
    assert!(bank.key(bank.key_count()).is_none());
    assert!(bank.id(bank.id_count()).is_none());

    let chiron = bank.entry(0).expect("Chiron entry");
    assert_eq!(chiron, bank.entry_by_index(0).expect("entry alias"));
    assert_eq!(chiron.index, 0);
    assert_eq!(chiron.spk_id, 20_002_060);
    assert_eq!(chiron.legacy_id, 2_002_060);
    assert_eq!(chiron.orbit_class, OrbitClass::Comet.id());
    assert_eq!(chiron.condition_code, 0);
    assert_eq!(chiron.flags, 3);
    assert_eq!(chiron.name, "2060 Chiron");
    let elements = chiron.elements.expect("Chiron elements");
    assert_eq!(elements.epoch_jd_tt, 2451545.0);
    assert_eq!(elements.semi_major_axis_au, 13.70);
    assert_eq!(elements.eccentricity, 0.381);
    assert_eq!(bank.elements(0), Some(elements));

    let eros = bank.entry(1).expect("Eros entry");
    assert_eq!(eros.spk_id, 20_000_433);
    assert_eq!(eros.name, "433 Eros");

    // Keys are sorted by normalized key; raw views match decoded views.
    let mut previous: Option<&str> = None;
    let mut found_aliases = 0;
    for index in 0..bank.key_count() {
        let key = bank.key(index).expect("key");
        if let Some(prev) = previous {
            assert!(prev < key.key, "keys must be strictly sorted");
        }
        previous = Some(key.key);
        assert_eq!(bank.raw_key_entry(index), Some(key.entry));
        assert_eq!(bank.key_str(&key.entry), Some(key.key));
        assert_eq!(bank.raw_key_bytes(index), Some(key.key.as_bytes()));
        if key.entry.body_index == 0 {
            found_aliases += 1;
        }
    }
    assert_eq!(found_aliases, 5);
    let keys: Vec<&str> = (0..bank.key_count())
        .map(|index| bank.key(index).expect("key").key)
        .collect();
    assert_eq!(
        keys,
        vec!["1977 ub", "2060", "433 eros", "95p", "95p/chiron", "chiron"]
    );
    assert!(keys.contains(&"95p/chiron"));
    assert!(keys.contains(&"1977 ub"));
    assert!(keys.contains(&"chiron"));

    let ids: Vec<octant_data::CatalogId> = (0..bank.id_count())
        .map(|index| bank.raw_id_entry(index).expect("id"))
        .collect();
    assert_eq!(ids[0].id, 2060);
    assert_eq!(ids[0].id_kind, CatalogIdKind::Mpc.id());
    assert_eq!(ids[ids.len() - 1].id, 20_002_060);
    assert_eq!(ids[ids.len() - 1].body_index, 0);
}

#[test]
fn valid_catalog_without_elements_and_empty_indexes() {
    let mut spec = CatalogSpec::new(false);
    spec.entries.push(EntrySpec {
        spk_id: 20_002_060,
        legacy_id: 0,
        orbit_class: OrbitClass::Centaur.id(),
        condition_code: CATALOG_CONDITION_UNKNOWN,
        name: "",
        elements: None,
    });
    let bank = build_bank(&spec);
    let parsed = octant_data::CatalogBank::parse(&bank).expect("valid empty-index catalog");
    assert!(!parsed.has_elements());
    assert_eq!(parsed.key_count(), 0);
    assert_eq!(parsed.id_count(), 0);
    let entry = parsed.entry(0).expect("entry");
    assert_eq!(entry.legacy_id, 0);
    assert_eq!(entry.condition_code, CATALOG_CONDITION_UNKNOWN);
    assert_eq!(entry.flags, 0);
    assert_eq!(entry.name, "");
    assert_eq!(entry.elements, None);
    assert!(parsed.string_pool().is_empty());

    // Empty string pool and zero index counts must also be accepted through a
    // container, with both offsets zero.
    let container = build_container(&spec);
    Container::parse(&container, Verify::Payload).expect("valid container");

    // A catalog without element columns rejects an entry marking elements valid.
    let mut bad = build_bank(&minimal_spec(false));
    bad[BANK_OFFSET + 10] |= 1;
    assert_eq!(
        octant_data::CatalogBank::parse(&bad).unwrap_err(),
        DataError::CorruptSection
    );
}

#[test]
fn alternate_index_counts_and_non_ascii_keys() {
    let mut spec = minimal_spec(true);
    spec.keys.push(KeySpec {
        key: "αβ",
        key_kind: CatalogKeyKind::Alias.id(),
        priority: 10,
        body_index: 0,
    });
    let bank = build_bank(&spec);
    let parsed = octant_data::CatalogBank::parse(&bank).expect("non-ASCII key preserved");
    let keys: Vec<&str> = (0..parsed.key_count())
        .map(|index| parsed.key(index).expect("key").key)
        .collect();
    assert!(keys.contains(&"αβ"));
    // Sorted by raw UTF-8 bytes, after ASCII keys.
    assert_eq!(keys.last(), Some(&"αβ"));
}

#[test]
fn key_index_validation_rejects_bad_keys_and_ordering() {
    let base = build_bank(&minimal_spec(true));
    let key_off = r64(&base, 56) as usize;

    // Unsorted key index: swap the first two 16-byte records.
    let mut bank = base.clone();
    let first: [u8; 16] = bank[key_off..key_off + 16].try_into().expect("record");
    let second: [u8; 16] = bank[key_off + 16..key_off + 32].try_into().expect("record");
    bank[key_off..key_off + 16].copy_from_slice(&second);
    bank[key_off + 16..key_off + 32].copy_from_slice(&first);
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::InvalidIndex
    );

    // Duplicate key tuple: copy the first record over the second.
    let mut bank = base.clone();
    let first: [u8; 16] = bank[key_off..key_off + 16].try_into().expect("record");
    bank[key_off + 16..key_off + 32].copy_from_slice(&first);
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::InvalidIndex
    );

    // key_kind out of range.
    let mut bank = base.clone();
    bank[key_off + 6] = 4;
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );

    // Reserved field non-zero.
    let mut bank = base.clone();
    w32(&mut bank, key_off + 12, 1);
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );

    // body_index out of bounds.
    let mut bank = base.clone();
    w32(&mut bank, key_off + 8, 1);
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );

    // Empty key length.
    let mut bank = base.clone();
    w16(&mut bank, key_off + 4, 0);
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );

    // Key bounds out of string pool.
    let mut bank = base.clone();
    w16(&mut bank, key_off + 4, u16::MAX);
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );

    // Non-normalized keys: uppercase, leading space, trailing space, double space.
    for (needle, replacement) in [
        (&b"chiron"[..], &b"Chiron"[..]),
        (&b"chiron"[..], &b" chiro"[..]),
        (&b"chiron"[..], &b"chiro "[..]),
        (&b"1977 ub"[..], &b"1977  b"[..]),
    ] {
        let mut bank = base.clone();
        let at = find_bytes(&bank, needle);
        bank[at..at + needle.len()].copy_from_slice(replacement);
        assert_eq!(
            octant_data::CatalogBank::parse(&bank).unwrap_err(),
            DataError::CorruptSection,
            "non-normalized key must be rejected"
        );
    }

    // Invalid UTF-8 in the string pool.
    let mut bank = base.clone();
    let at = find_bytes(&bank, b"chiron");
    bank[at] = 0xff;
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );

    // NUL/control bytes in the string pool.
    let mut bank = base.clone();
    let at = find_bytes(&bank, b"chiron");
    bank[at] = 0;
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );
}

#[test]
fn id_index_validation_rejects_bad_ids_and_ordering() {
    let base = build_bank(&minimal_spec(true));
    let id_off = r64(&base, 72) as usize;

    // Unsorted id index.
    let mut bank = base.clone();
    let first: [u8; 16] = bank[id_off..id_off + 16].try_into().expect("record");
    let second: [u8; 16] = bank[id_off + 16..id_off + 32].try_into().expect("record");
    bank[id_off..id_off + 16].copy_from_slice(&second);
    bank[id_off + 16..id_off + 32].copy_from_slice(&first);
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::InvalidIndex
    );

    // Record padding (bytes 12..16) must be zero.
    let mut bank = base.clone();
    bank[id_off + 12] = 1;
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );

    // Duplicate id tuple.
    let mut bank = base.clone();
    let first: [u8; 16] = bank[id_off..id_off + 16].try_into().expect("record");
    bank[id_off + 16..id_off + 32].copy_from_slice(&first);
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::InvalidIndex
    );

    // id == 0.
    let mut bank = base.clone();
    wi32(&mut bank, id_off, 0);
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );

    // id_kind out of range.
    let mut bank = base.clone();
    bank[id_off + 8] = 4;
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );

    // Reserved field non-zero.
    let mut bank = base.clone();
    w16(&mut bank, id_off + 10, 1);
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );

    // body_index out of bounds.
    let mut bank = base.clone();
    w32(&mut bank, id_off + 4, 5);
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );

    // Primary SPK id disagrees with entry 0 spk_id. The first record is the
    // sorted legacy id (2_002_060); the second is the primary (20_002_060).
    let mut sorted = base.clone();
    wi32(&mut sorted, id_off + 16, 2_002_061);
    assert_eq!(
        octant_data::CatalogBank::parse(&sorted).unwrap_err(),
        DataError::CorruptSection
    );

    // Legacy id kind requires a non-zero entry legacy id and matching value.
    let mut spec = minimal_spec(true);
    spec.entries[0].legacy_id = 0;
    spec.ids
        .retain(|id| id.id_kind != CatalogIdKind::LegacySpk.id());
    let bank = build_bank(&spec);
    let id_off = r64(&bank, 72) as usize;
    // Add a legacy id entry is not possible without a legacy field; instead
    // mutate the primary record's kind to legacy and id to the SPK value.
    let mut bad = bank.clone();
    bad[id_off + 8] = CatalogIdKind::LegacySpk.id();
    assert_eq!(
        octant_data::CatalogBank::parse(&bad).unwrap_err(),
        DataError::CorruptSection
    );
}

#[test]
fn entry_validation_rejects_bad_fields() {
    let base = build_bank(&minimal_spec(true));
    let base_off = BANK_OFFSET;

    let mut bank = base.clone();
    wi32(&mut bank, base_off, 0);
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );

    for spk in [-1_i32, 0] {
        let mut bank = base.clone();
        wi32(&mut bank, base_off, spk);
        assert_eq!(
            octant_data::CatalogBank::parse(&bank).unwrap_err(),
            DataError::CorruptSection
        );
    }

    let mut bank = base.clone();
    wi32(&mut bank, base_off + 4, -1);
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );

    let mut bank = base.clone();
    bank[base_off + 8] = 6;
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );

    for code in [10_u8, 100, 254] {
        let mut bank = base.clone();
        bank[base_off + 9] = code;
        assert_eq!(
            octant_data::CatalogBank::parse(&bank).unwrap_err(),
            DataError::CorruptSection
        );
    }

    // Unknown entry flag bits.
    let mut bank = base.clone();
    bank[base_off + 10] |= 0x04;
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );

    // Reserved u8 column non-zero.
    let mut bank = base.clone();
    bank[base_off + 11] = 1;
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );

    // Reserved u16 column non-zero.
    let mut bank = base.clone();
    w16(&mut bank, base_off + 18, 1);
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );

    // Name out of pool bounds.
    let mut bank = base.clone();
    w32(&mut bank, base_off + 12, u32::MAX);
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );

    let mut bank = base.clone();
    w16(&mut bank, base_off + 16, u16::MAX);
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );

    // Name length exceeds the 4 KiB per-string limit.
    let mut bank = base.clone();
    w16(&mut bank, base_off + 16, 4097);
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );

    // Name flag disagrees with name length.
    let mut bank = base.clone();
    bank[base_off + 10] &= !(1 << 1);
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );

    let mut bank = base.clone();
    w16(&mut bank, base_off + 16, 0);
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );

    // Invalid UTF-8 inside the display name.
    let mut bank = base.clone();
    let at = find_bytes(&bank, b"2060 Chiron");
    bank[at] = 0xff;
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );
}

#[test]
fn elements_validation_rejects_non_finite_and_negative_eccentricity() {
    let base = build_bank(&minimal_spec(true));
    let base_off = BANK_OFFSET;
    let elements_off = base_off + align(BASE_ENTRY_LEN_SINGLE, 8);

    for column in 0..8 {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut bank = base.clone();
            wf64(&mut bank, elements_off + column * 8, bad);
            assert_eq!(
                octant_data::CatalogBank::parse(&bank).unwrap_err(),
                DataError::CorruptSection,
                "column {column} bad value {bad}"
            );
        }
    }

    let mut bank = base.clone();
    wf64(&mut bank, elements_off + 2 * 8, -0.001);
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );

    // -0.0 is non-negative and finite.
    let mut bank = base.clone();
    wf64(&mut bank, elements_off + 2 * 8, -0.0);
    octant_data::CatalogBank::parse(&bank).expect("negative zero is >= 0.0");
}

#[test]
fn header_layout_alignment_and_padding_are_strictly_validated() {
    let base = build_bank(&minimal_spec(true));
    let key_off = r64(&base, 56);
    let key_len = r64(&base, 64);
    let id_off = r64(&base, 72);
    let id_len = r64(&base, 80);
    let string_len = r64(&base, 96);
    let entry_len = r64(&base, 48);

    type MutationCase = (&'static str, Box<dyn Fn(&mut [u8])>, DataError);
    let cases: Vec<MutationCase> = vec![
        (
            "magic",
            Box::new(|b| b[0] = b'X'),
            DataError::CorruptSection,
        ),
        (
            "version",
            Box::new(|b| w16(b, 8, 2)),
            DataError::UnsupportedBankVersion { found: 2 },
        ),
        (
            "header_len",
            Box::new(|b| w16(b, 10, 128)),
            DataError::CorruptSection,
        ),
        (
            "bank_kind",
            Box::new(|b| w16(b, 12, 4)),
            DataError::CorruptSection,
        ),
        (
            "schema",
            Box::new(|b| w16(b, 14, 2)),
            DataError::BadBankMode { found: 2 },
        ),
        (
            "flags",
            Box::new(|b| w32(b, 16, 2)),
            DataError::BadBankFlags { found: 2 },
        ),
        (
            "entry_count_zero",
            Box::new(|b| w32(b, 20, 0)),
            DataError::CorruptSection,
        ),
        (
            "entry_count_limit",
            Box::new(|b| w32(b, 20, u32::MAX)),
            DataError::CorruptSection,
        ),
        (
            "key_count_limit",
            Box::new(|b| w32(b, 24, MAX_CATALOG_INDEX_ENTRIES + 1)),
            DataError::CorruptSection,
        ),
        (
            "bank_len",
            Box::new(|b| {
                let len = r64(b, 32);
                w64(b, 32, len + 64);
            }),
            DataError::CorruptSection,
        ),
        (
            "entry_off_unaligned",
            Box::new(|b| {
                let off = r64(b, 40);
                w64(b, 40, off + 4);
            }),
            DataError::Unaligned,
        ),
        (
            "entry_off_before_header",
            Box::new(|b| w64(b, 40, 192)),
            DataError::CorruptSection,
        ),
        (
            "entry_len_wrong",
            Box::new(|b| {
                let len = r64(b, 48);
                w64(b, 48, len + 8);
            }),
            DataError::CorruptSection,
        ),
        (
            "key_off_unaligned",
            Box::new(|b| {
                let off = r64(b, 56);
                w64(b, 56, off + 4);
            }),
            DataError::Unaligned,
        ),
        (
            "key_len_wrong",
            Box::new(move |b| w64(b, 64, key_len + 16)),
            DataError::CorruptSection,
        ),
        (
            "id_off_unaligned",
            Box::new(|b| {
                let off = r64(b, 72);
                w64(b, 72, off + 4);
            }),
            DataError::Unaligned,
        ),
        (
            "id_len_wrong",
            Box::new(move |b| w64(b, 80, id_len + 16)),
            DataError::CorruptSection,
        ),
        (
            "string_off_unaligned",
            Box::new(|b| {
                let off = r64(b, 88);
                w64(b, 88, off + 4);
            }),
            DataError::Unaligned,
        ),
        (
            "string_len_wrong",
            Box::new(move |b| w64(b, 96, string_len + 1)),
            DataError::CorruptSection,
        ),
        (
            "key_overlaps_entry",
            Box::new(|b| w64(b, 56, BANK_OFFSET as u64)),
            DataError::CorruptSection,
        ),
        (
            "id_overlaps_key",
            Box::new(move |b| w64(b, 72, key_off)),
            DataError::CorruptSection,
        ),
        (
            "string_overlaps_id",
            Box::new(move |b| w64(b, 88, id_off)),
            DataError::CorruptSection,
        ),
        (
            "bad_frame_scheme",
            Box::new(|b| b[104] = 0),
            DataError::CorruptSection,
        ),
        (
            "bad_time_scale",
            Box::new(|b| b[105] = 1),
            DataError::CorruptSection,
        ),
        (
            "bad_reserved_106",
            Box::new(|b| w16(b, 106, 1)),
            DataError::CorruptSection,
        ),
        (
            "bad_frame_id",
            Box::new(|b| wi32(b, 108, 1)),
            DataError::CorruptSection,
        ),
        (
            "bad_reserved_112",
            Box::new(|b| w32(b, 112, 1)),
            DataError::CorruptSection,
        ),
        (
            "bad_reserved_116",
            Box::new(|b| w32(b, 116, 1)),
            DataError::CorruptSection,
        ),
        (
            "bad_reserved_tail",
            Box::new(|b| b[255] = 1),
            DataError::CorruptSection,
        ),
        (
            "nonzero_tail_padding",
            Box::new(move |b| {
                let last = b.len() - 1;
                b[last] = 1;
            }),
            DataError::CorruptSection,
        ),
        (
            "nonzero_column_tail_padding",
            Box::new(move |b| {
                // N = 1: packed base is 20 bytes, aligned to 24 bytes.
                let pad = BANK_OFFSET + BASE_ENTRY_LEN_SINGLE;
                let _ = entry_len;
                b[pad] = 1;
            }),
            DataError::CorruptSection,
        ),
    ];

    for (name, mutate, expected) in cases {
        let mut bank = base.clone();
        mutate(&mut bank);
        assert_eq!(
            octant_data::CatalogBank::parse(&bank).unwrap_err(),
            expected,
            "{name}"
        );
    }

    // Zero counts require zero offsets and zero lengths.
    let mut spec = minimal_spec(false);
    spec.keys.clear();
    let keyless = build_bank(&spec);
    let mut bank = keyless.clone();
    w64(&mut bank, 56, 256);
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );
    let mut bank = keyless;
    w64(&mut bank, 64, 16);
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::CorruptSection
    );
}

#[test]
fn section_contract_checks_catalog_service_fields() {
    let base = build_container(&minimal_spec(true));
    let resealed = |bytes: &mut Vec<u8>| {
        reseal(bytes);
    };

    for (offset, value, expected) in [
        (0_usize, 1_u8, DataError::InvalidSection),
        (2, 1, DataError::InvalidSection),
        (3, 1, DataError::InvalidSection),
        (6, 1, DataError::InvalidSection),
        (7, 1, DataError::InvalidSection),
        (11, 1, DataError::InvalidSection),
        (70, 1, DataError::InvalidSection),
        (71, 1, DataError::InvalidSection),
        (76, 1, DataError::CorruptSection),
        (80, 1, DataError::CorruptSection),
        (112, 1, DataError::CorruptSection),
    ] {
        let mut bytes = base.clone();
        bytes[HEADER_LEN + offset] = value;
        resealed(&mut bytes);
        assert_eq!(
            Container::parse(&bytes, Verify::Payload).unwrap_err(),
            expected,
            "section offset {offset}"
        );
    }

    let mut bytes = base.clone();
    wi32(&mut bytes, HEADER_LEN, 1);
    resealed(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::InvalidSection
    );

    let mut bytes = base.clone();
    w32(&mut bytes, HEADER_LEN + 64, CATALOG_SERVICE_ID + 1);
    resealed(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::InvalidSection,
        "catalog must use service_id 1"
    );

    let mut bytes = base.clone();
    w16(&mut bytes, HEADER_LEN + 68, 2);
    resealed(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::BadBankMode { found: 2 }
    );

    let mut bytes = base.clone();
    w64(&mut bytes, HEADER_LEN + 48, 2);
    resealed(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::CorruptSection,
        "section.term_count must equal bank entry_count"
    );

    let mut bytes = base.clone();
    wf64(&mut bytes, HEADER_LEN + 16, f64::NAN);
    resealed(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::InvalidSection
    );

    let mut bytes = base.clone();
    w64(&mut bytes, HEADER_LEN + 32, BANK_OFFSET as u64 + 4);
    resealed(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::Unaligned
    );

    let mut bytes = base.clone();
    w16(&mut bytes, HEADER_LEN + 8, 8);
    resealed(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::UnsupportedTermSchema { found: 8 }
    );

    // Changing a catalog section to bank_kind = 4 makes its OCTCAT1 bank fail
    // OCTAUX1 header validation.
    let mut bytes = base.clone();
    bytes[HEADER_LEN + 10] = BankKind::AuxTable.id();
    w16(&mut bytes, HEADER_LEN + 68, 1);
    resealed(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::Payload).unwrap_err(),
        DataError::CorruptAuxBank
    );

    // Out-of-range section index for the catalog accessor.
    let container = Container::parse(&base, Verify::Payload).expect("valid catalog");
    assert_eq!(
        container.catalog_bank(1).unwrap_err(),
        DataError::InvalidSection
    );
}

#[test]
fn extension_and_features_are_validated() {
    let mut spec = minimal_spec(true);
    let extension = tlv_with_entries(&[(1, 0, b"provenance"), (2, 0, b"")]);
    spec.extension = Some(extension.clone());
    let bank = build_bank(&spec);
    octant_data::CatalogBank::parse(&bank).expect("valid optional extension");

    let mut bad = bank.clone();
    let ext_off = r64(&bad, 120) as usize;
    bad[ext_off] = b'X';
    assert_eq!(
        octant_data::CatalogBank::parse(&bad).unwrap_err(),
        DataError::CorruptExtension
    );

    let mut spec = minimal_spec(true);
    spec.extension = Some(tlv_with_entries(&[(7, EXTENSION_FLAG_CRITICAL, b"v")]));
    let bank = build_bank(&spec);
    assert_eq!(
        octant_data::CatalogBank::parse(&bank).unwrap_err(),
        DataError::UnsupportedExtensionTag { tag: 7 }
    );

    let mut spec = minimal_spec(true);
    spec.extension = Some(tlv_with_entries(&[(1, 0, b"abc")]));
    let bank = build_bank(&spec);
    let mut bad = bank.clone();
    let ext_off = r64(&bad, 120) as usize;
    // Non-zero padding after a 3-byte value.
    bad[ext_off + EXTENSION_HEADER_LEN + EXTENSION_ENTRY_HEADER_LEN + 3] = 1;
    assert_eq!(
        octant_data::CatalogBank::parse(&bad).unwrap_err(),
        DataError::CorruptExtension
    );

    let base = build_bank(&minimal_spec(true));
    for feature in [1_u64, 1 << 40, u64::MAX] {
        let mut bad = base.clone();
        w64(&mut bad, 136, feature);
        assert_eq!(
            octant_data::CatalogBank::parse(&bad).unwrap_err(),
            DataError::UnsupportedFeature {
                feature: feature & !octant_data::SUPPORTED_BANK_FEATURES_V6,
            }
        );
    }

    // Extension overlapping the entry block is rejected.
    let mut bad = base.clone();
    let extension = tlv_with_entries(&[(1, 0, b"abc")]);
    let ext_off = align(bad.len() + 64, 8);
    bad.resize(ext_off + extension.len() + 64, 0);
    // Keep the header bank_len consistent by extending to a 64-byte multiple.
    let bank_len = align(bad.len(), 64);
    bad.resize(bank_len, 0);
    w64(&mut bad, 32, bank_len as u64);
    w64(&mut bad, 120, BANK_OFFSET as u64);
    w64(&mut bad, 128, extension.len() as u64);
    bad[BANK_OFFSET..BANK_OFFSET + extension.len()].copy_from_slice(&extension);
    let error = octant_data::CatalogBank::parse(&bad).unwrap_err();
    assert!(
        matches!(
            error,
            DataError::CorruptExtension | DataError::CorruptSection
        ),
        "unexpected error: {error:?}"
    );
}

#[test]
fn verify_payload_chunked_sha_and_versions() {
    let bytes = build_container(&minimal_spec(true));
    let mut mutated = bytes.clone();
    let name_at = find_bytes(&mutated, b"2060 Chiron");
    mutated[name_at] = b'D';
    let header_only = Container::parse(&mutated, Verify::HeaderOnly).expect("header-only valid");
    assert!(matches!(
        header_only.verify_payload(),
        Err(DataError::ChecksumMismatch { .. })
    ));
    assert!(matches!(
        Container::parse(&mutated, Verify::Payload),
        Err(DataError::ChecksumMismatch { .. })
    ));

    // A payload larger than one 4 MiB chunk exercises chunked SHA verification.
    let mut spec = minimal_spec(true);
    spec.tail_pad = CHUNK_SIZE;
    let large = build_container(&spec);
    assert!(large.len() > CHUNK_SIZE + HEADER_LEN);
    assert!(r64(&large, 120) as usize > HEADER_LEN + CHUNK_SIZE);
    let container = Container::parse(&large, Verify::Payload).expect("valid chunked payload");
    container.verify_payload().expect("chunked digest matches");

    let mut corrupted = large.clone();
    let name_at = find_bytes(&corrupted, b"2060 Chiron");
    corrupted[name_at] = b'D';
    assert!(matches!(
        Container::parse(&corrupted, Verify::Payload),
        Err(DataError::ChecksumMismatch { .. })
    ));
    let header_only =
        Container::parse(&corrupted, Verify::HeaderOnly).expect("structurally valid header-only");
    assert!(matches!(
        header_only.verify_payload(),
        Err(DataError::ChecksumMismatch { .. })
    ));

    // A non-zero byte in the bank's trailing zero tail is a structural error
    // that has priority over the checksum mismatch in Verify::Payload.
    let mut broken = large.clone();
    let bank_len = r64(&broken, HEADER_LEN + 40) as usize;
    let bank_last = BANK_OFFSET + bank_len - 1;
    broken[bank_last] = 1;
    assert_eq!(
        Container::parse(&broken, Verify::Payload).unwrap_err(),
        DataError::CorruptSection
    );

    // Legacy container version is rejected before any catalog parsing.
    for version in [FORMAT_VERSION_V5, 4, 7] {
        let mut old = bytes.clone();
        w16(&mut old, 8, version);
        assert_eq!(
            Container::parse(&old, Verify::Payload).unwrap_err(),
            DataError::UnsupportedVersion {
                found: version,
                supported: FORMAT_VERSION_V6,
            }
        );
    }

    // Catalog bank revision is rejected with a typed error.
    let bank = build_bank(&minimal_spec(true));
    let mut bad = bank.clone();
    w16(&mut bad, 8, 2);
    assert_eq!(
        octant_data::CatalogBank::parse(&bad).unwrap_err(),
        DataError::UnsupportedBankVersion { found: 2 }
    );
}

#[test]
fn parser_never_panics_on_truncated_random_and_mutated_input() {
    let bank = build_bank(&minimal_spec(true));
    let container = build_container(&minimal_spec(true));

    for end in 0..=bank.len() {
        let result = catch_unwind(AssertUnwindSafe(|| {
            let _ = octant_data::CatalogBank::parse(&bank[..end]);
        }));
        assert!(result.is_ok(), "panic parsing bank prefix {end}");
    }
    for end in 0..=container.len() {
        let result = catch_unwind(AssertUnwindSafe(|| {
            let _ = Container::parse(&container[..end], Verify::HeaderOnly);
            let _ = Container::parse(&container[..end], Verify::Payload);
        }));
        assert!(result.is_ok(), "panic parsing container prefix {end}");
    }

    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };

    for len in [0_usize, 1, 16, 128, 255, 256, 257, 512, 1024, 4096] {
        for _ in 0..32 {
            let mut bytes = vec![0_u8; len];
            for byte in &mut bytes {
                *byte = next() as u8;
            }
            let result = catch_unwind(AssertUnwindSafe(|| {
                let _ = octant_data::CatalogBank::parse(&bytes);
                let _ = Container::parse(&bytes, Verify::HeaderOnly);
            }));
            assert!(result.is_ok(), "panic on random bytes len {len}");
        }
    }

    for case in 0..256 {
        let mut mutated = bank.clone();
        let index = (next() as usize) % mutated.len();
        mutated[index] ^= 1 << (next() % 8);
        let result = catch_unwind(AssertUnwindSafe(|| {
            let _ = octant_data::CatalogBank::parse(&mutated);
        }));
        assert!(result.is_ok(), "panic on bank mutation {case}");

        let mut mutated = container.clone();
        let index = (next() as usize) % mutated.len();
        mutated[index] ^= 1 << (next() % 8);
        let result = catch_unwind(AssertUnwindSafe(|| {
            let _ = Container::parse(&mutated, Verify::HeaderOnly);
            let _ = Container::parse(&mutated, Verify::Payload);
        }));
        assert!(result.is_ok(), "panic on container mutation {case}");
    }
}
