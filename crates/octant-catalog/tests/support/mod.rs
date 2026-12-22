//! Test-only builder for valid synthetic `OCTCAT1` v6 containers.

#![allow(dead_code)]

use octant_data::ids::{BankKind, CatalogIdKind, CatalogKeyKind, OrbitClass, TermSchema};
use octant_data::{
    CATALOG_ELEMENTS_FRAME_ID_ECLIPJ2000, CATALOG_ELEMENTS_FRAME_SCHEME_NAIF,
    CATALOG_ELEMENTS_TIME_SCALE_TT, CATALOG_FLAG_HAS_ELEMENTS, CATALOG_SCHEMA, CATALOG_SERVICE_ID,
    CHUNK_SIZE, ENDIANNESS_MARKER, FORMAT_VERSION_V6, HEADER_FLAG_CHUNKED_SHA256, HEADER_LEN,
    MAGIC, ROOT_DOMAIN, SECTION_LEN,
};

pub const BANK_OFFSET: usize = HEADER_LEN + SECTION_LEN;

#[derive(Clone)]
pub struct EntrySpec {
    pub spk_id: i32,
    pub legacy_id: i32,
    pub orbit_class: u8,
    pub condition_code: u8,
    pub name: &'static str,
    pub elements: Option<[f64; 8]>,
}

#[derive(Clone)]
pub struct KeySpec {
    pub key: &'static str,
    pub key_kind: u8,
    pub priority: u8,
    pub body_index: u32,
}

#[derive(Clone)]
pub struct IdSpec {
    pub id: i32,
    pub body_index: u32,
    pub id_kind: u8,
    pub priority: u8,
}

#[derive(Clone)]
pub struct CatalogSpec {
    pub has_elements: bool,
    pub entries: Vec<EntrySpec>,
    pub keys: Vec<KeySpec>,
    pub ids: Vec<IdSpec>,
}

impl CatalogSpec {
    pub fn new(has_elements: bool) -> Self {
        Self {
            has_elements,
            entries: Vec::new(),
            keys: Vec::new(),
            ids: Vec::new(),
        }
    }
}

pub fn chiron_elements() -> [f64; 8] {
    [
        2_451_545.0,
        13.70,
        0.381,
        0.118,
        209.3_f64.to_radians(),
        339.5_f64.to_radians(),
        40.0_f64.to_radians(),
        0.004_8,
    ]
}

pub fn eros_elements() -> [f64; 8] {
    [
        2_451_545.0,
        1.458,
        0.223,
        0.177,
        304.3_f64.to_radians(),
        178.9_f64.to_radians(),
        96.0_f64.to_radians(),
        0.559_9,
    ]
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
    assert!(entry_count > 0, "synthetic catalogs need an entry");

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

    let required_len = align(bank.len(), 64);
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
    w64(&mut bank, 120, 0);
    w64(&mut bank, 128, 0);
    w64(&mut bank, 136, 0);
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

pub fn build_container(spec: &CatalogSpec) -> Vec<u8> {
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

pub fn find_bytes(haystack: &[u8], needle: &[u8]) -> usize {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
        .expect("needle present")
}

pub fn reseal(bytes: &mut Vec<u8>) {
    let chunk_table_offset = r64(bytes, 120) as usize;
    seal_v6(bytes, chunk_table_offset);
}

/// Comprehensive synthetic catalog used by the resolver contract tests.
pub fn main_spec() -> CatalogSpec {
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
            elements: Some(eros_elements()),
        },
        EntrySpec {
            spk_id: 20_000_001,
            legacy_id: 0,
            orbit_class: OrbitClass::Asteroid.id(),
            condition_code: 255,
            name: "No Elements",
            elements: None,
        },
        EntrySpec {
            spk_id: 20_000_002,
            legacy_id: 2_000_002,
            orbit_class: OrbitClass::Centaur.id(),
            condition_code: 255,
            name: "",
            elements: Some(eros_elements()),
        },
        EntrySpec {
            spk_id: 20_000_067,
            legacy_id: 2_000_067,
            orbit_class: OrbitClass::Comet.id(),
            condition_code: 0,
            name: "67P/Чурюмова-Герасименко",
            elements: Some(chiron_elements()),
        },
        EntrySpec {
            spk_id: 20_000_100,
            legacy_id: 2_000_100,
            orbit_class: OrbitClass::Asteroid.id(),
            condition_code: 255,
            name: "Shared Low",
            elements: None,
        },
        EntrySpec {
            spk_id: 20_000_101,
            legacy_id: 2_000_101,
            orbit_class: OrbitClass::Asteroid.id(),
            condition_code: 255,
            name: "Shared High",
            elements: None,
        },
        EntrySpec {
            spk_id: 20_000_102,
            legacy_id: 2_000_102,
            orbit_class: OrbitClass::Asteroid.id(),
            condition_code: 255,
            name: "Tie A",
            elements: None,
        },
        EntrySpec {
            spk_id: 20_000_103,
            legacy_id: 2_000_103,
            orbit_class: OrbitClass::Asteroid.id(),
            condition_code: 255,
            name: "Tie B",
            elements: None,
        },
        EntrySpec {
            spk_id: 20_000_104,
            legacy_id: 2_000_104,
            orbit_class: OrbitClass::Asteroid.id(),
            condition_code: 255,
            name: "Multi Low",
            elements: None,
        },
        EntrySpec {
            spk_id: 20_000_105,
            legacy_id: 2_000_105,
            orbit_class: OrbitClass::Asteroid.id(),
            condition_code: 255,
            name: "Multi High",
            elements: None,
        },
        EntrySpec {
            spk_id: 20_000_200,
            legacy_id: 2_000_200,
            orbit_class: OrbitClass::Other.id(),
            condition_code: 255,
            name: "Id Base",
            elements: None,
        },
        EntrySpec {
            spk_id: 20_000_300,
            legacy_id: 2_000_300,
            orbit_class: OrbitClass::Other.id(),
            condition_code: 255,
            name: "Id Dup High",
            elements: None,
        },
        EntrySpec {
            spk_id: 20_000_301,
            legacy_id: 2_000_301,
            orbit_class: OrbitClass::Other.id(),
            condition_code: 255,
            name: "Id Dup Low",
            elements: None,
        },
        EntrySpec {
            spk_id: 20_000_302,
            legacy_id: 2_000_302,
            orbit_class: OrbitClass::Other.id(),
            condition_code: 255,
            name: "Id Tie A",
            elements: None,
        },
        EntrySpec {
            spk_id: 20_000_303,
            legacy_id: 2_000_303,
            orbit_class: OrbitClass::Other.id(),
            condition_code: 255,
            name: "Id Tie B",
            elements: None,
        },
        EntrySpec {
            spk_id: 20_000_304,
            legacy_id: 2_000_304,
            orbit_class: OrbitClass::Other.id(),
            condition_code: 255,
            name: "Mpc Only",
            elements: None,
        },
        EntrySpec {
            spk_id: 8_000_006,
            legacy_id: 0,
            orbit_class: OrbitClass::Other.id(),
            condition_code: 255,
            name: "Same Id Multi",
            elements: None,
        },
        EntrySpec {
            spk_id: 20_000_305,
            legacy_id: 2_000_305,
            orbit_class: OrbitClass::Other.id(),
            condition_code: 255,
            name: "Same Id Low",
            elements: None,
        },
        EntrySpec {
            spk_id: 20_000_306,
            legacy_id: 2_000_306,
            orbit_class: OrbitClass::Other.id(),
            condition_code: 255,
            name: "Other Only",
            elements: None,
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
            key: "2060",
            key_kind: CatalogKeyKind::Alias.id(),
            priority: 60,
            body_index: 0,
        },
        KeySpec {
            key: "1977 ub",
            key_kind: CatalogKeyKind::Designation.id(),
            priority: 70,
            body_index: 0,
        },
        KeySpec {
            key: "j77u00b",
            key_kind: CatalogKeyKind::PackedMpc.id(),
            priority: 75,
            body_index: 0,
        },
        KeySpec {
            key: "2060 chiron",
            key_kind: CatalogKeyKind::Name.id(),
            priority: 90,
            body_index: 0,
        },
        KeySpec {
            key: "433 eros",
            key_kind: CatalogKeyKind::Name.id(),
            priority: 100,
            body_index: 1,
        },
        KeySpec {
            key: "433",
            key_kind: CatalogKeyKind::Alias.id(),
            priority: 60,
            body_index: 1,
        },
        KeySpec {
            key: "j33e00s",
            key_kind: CatalogKeyKind::PackedMpc.id(),
            priority: 75,
            body_index: 1,
        },
        KeySpec {
            key: "no elements",
            key_kind: CatalogKeyKind::Name.id(),
            priority: 100,
            body_index: 2,
        },
        KeySpec {
            key: "nameless",
            key_kind: CatalogKeyKind::Alias.id(),
            priority: 80,
            body_index: 3,
        },
        KeySpec {
            key: "67p/чу",
            key_kind: CatalogKeyKind::Alias.id(),
            priority: 90,
            body_index: 4,
        },
        KeySpec {
            key: "67p/чурюмова-герасименко",
            key_kind: CatalogKeyKind::Name.id(),
            priority: 100,
            body_index: 4,
        },
        KeySpec {
            key: "shared",
            key_kind: CatalogKeyKind::Name.id(),
            priority: 40,
            body_index: 5,
        },
        KeySpec {
            key: "shared",
            key_kind: CatalogKeyKind::Name.id(),
            priority: 90,
            body_index: 6,
        },
        KeySpec {
            key: "tie",
            key_kind: CatalogKeyKind::Name.id(),
            priority: 50,
            body_index: 7,
        },
        KeySpec {
            key: "tie",
            key_kind: CatalogKeyKind::Name.id(),
            priority: 50,
            body_index: 8,
        },
        KeySpec {
            key: "multi",
            key_kind: CatalogKeyKind::Name.id(),
            priority: 40,
            body_index: 9,
        },
        KeySpec {
            key: "multi",
            key_kind: CatalogKeyKind::Alias.id(),
            priority: 95,
            body_index: 9,
        },
        KeySpec {
            key: "multi",
            key_kind: CatalogKeyKind::Name.id(),
            priority: 70,
            body_index: 10,
        },
        KeySpec {
            key: "jmtie",
            key_kind: CatalogKeyKind::PackedMpc.id(),
            priority: 50,
            body_index: 12,
        },
        KeySpec {
            key: "jmtie",
            key_kind: CatalogKeyKind::PackedMpc.id(),
            priority: 50,
            body_index: 13,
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
            id: 2_060,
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
        IdSpec {
            id: 433,
            body_index: 1,
            id_kind: CatalogIdKind::Mpc.id(),
            priority: 80,
        },
        IdSpec {
            id: 20_000_001,
            body_index: 2,
            id_kind: CatalogIdKind::PrimarySpk.id(),
            priority: 100,
        },
        IdSpec {
            id: 8_000_001,
            body_index: 12,
            id_kind: CatalogIdKind::Other.id(),
            priority: 80,
        },
        IdSpec {
            id: 8_000_001,
            body_index: 13,
            id_kind: CatalogIdKind::Other.id(),
            priority: 40,
        },
        IdSpec {
            id: 8_000_002,
            body_index: 14,
            id_kind: CatalogIdKind::Other.id(),
            priority: 50,
        },
        IdSpec {
            id: 8_000_002,
            body_index: 15,
            id_kind: CatalogIdKind::Other.id(),
            priority: 50,
        },
        IdSpec {
            id: 8_000_003,
            body_index: 16,
            id_kind: CatalogIdKind::Mpc.id(),
            priority: 80,
        },
        IdSpec {
            id: 8_000_004,
            body_index: 19,
            id_kind: CatalogIdKind::Other.id(),
            priority: 60,
        },
        IdSpec {
            id: 8_000_006,
            body_index: 17,
            id_kind: CatalogIdKind::PrimarySpk.id(),
            priority: 100,
        },
        IdSpec {
            id: 8_000_006,
            body_index: 17,
            id_kind: CatalogIdKind::Other.id(),
            priority: 20,
        },
        IdSpec {
            id: 8_000_006,
            body_index: 18,
            id_kind: CatalogIdKind::Mpc.id(),
            priority: 70,
        },
    ];
    spec
}
