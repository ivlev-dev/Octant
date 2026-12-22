//! Contract, validation, mutation and property tests for the `OCTAUX1` star
//! catalog schema 1 (`aux_kind = 4`, `aux_schema = 1`, payload `OCTSTR1`).
//!
//! All fixtures are synthetic; no real Hipparcos or Gaia data is embedded.

use std::panic::{AssertUnwindSafe, catch_unwind};

use octant_data::ids::{BankKind, TermSchema};
use octant_data::{
    AUX_BANK_HEADER_LEN, AUX_BANK_MAGIC, AUX_BANK_VERSION, AUX_FIELD_STAR_DEC,
    AUX_FIELD_STAR_EPOCH_MAX_SEC, AUX_FIELD_STAR_EPOCH_MIN_SEC, AUX_FIELD_STAR_EPOCH_SEC,
    AUX_FIELD_STAR_PARALLAX, AUX_FIELD_STAR_PM_DEC, AUX_FIELD_STAR_PM_RA, AUX_FIELD_STAR_RA,
    AUX_FIELD_STAR_RV, AUX_KIND_EOP, AUX_KIND_LEAP, AUX_KIND_PCK_ORIENTATION,
    AUX_KIND_STAR_CATALOG, AUX_SCHEMA_STAR_CATALOG_V1, AuxBank, AuxKind, CHUNK_SIZE, Container,
    DataError, ENDIANNESS_MARKER, EXTENSION_ENTRY_HEADER_LEN, EXTENSION_FLAG_CRITICAL,
    EXTENSION_HEADER_LEN, EXTENSION_MAGIC, EXTENSION_VERSION, FORMAT_VERSION_V6,
    HEADER_FLAG_CHUNKED_SHA256, HEADER_LEN, MAGIC, MAX_ABS_PARALLAX_ARCSEC,
    MAX_ABS_PM_RAD_PER_YEAR, MAX_ABS_RV_KM_PER_S, MAX_STAR_ENTRIES, MAX_STAR_EPOCH_DAY,
    MAX_STAR_NAME_LEN, MAX_STAR_NAME_POOL_BYTES, MIN_STAR_EPOCH_DAY, ROOT_DOMAIN, SECTION_LEN,
    STAR_CATALOG_GAIA, STAR_CATALOG_HIPPARCOS, STAR_CATALOG_MASK, STAR_CATALOG_OTHER,
    STAR_CATALOG_SHIFT, STAR_FLAG_HAS_NAME, STAR_FLAG_HAS_RV, STAR_FLAGS_KNOWN,
    STAR_PAYLOAD_HEADER_LEN, STAR_PAYLOAD_MAGIC, STAR_PAYLOAD_VERSION, StarCatalogBank, StarEpoch,
    StarRecord, Verify,
};

const BANK_OFFSET: usize = HEADER_LEN + SECTION_LEN;
const BANK_HEADER_LEN: usize = AUX_BANK_HEADER_LEN;
const PAYLOAD_OFFSET: usize = BANK_OFFSET + BANK_HEADER_LEN;
const COLUMN_SIZES: [usize; 13] = [8, 8, 8, 8, 8, 8, 8, 4, 8, 1, 4, 2, 2];
const COL_SOURCE_ID: usize = 0;
const COL_RA: usize = 1;
const COL_DEC: usize = 2;
const COL_PM_RA: usize = 3;
const COL_PM_DEC: usize = 4;
const COL_PARALLAX: usize = 5;
const COL_RV: usize = 6;
const COL_EPOCH_DAY: usize = 7;
const COL_EPOCH_SEC: usize = 8;
const COL_FLAGS: usize = 9;
const COL_NAME_OFF: usize = 10;
const COL_NAME_LEN: usize = 11;
const COL_RESERVED: usize = 12;

// ---------------------------------------------------------------------------
// Byte helpers
// ---------------------------------------------------------------------------

fn write_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn write_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn write_i32(bytes: &mut [u8], offset: usize, value: i32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn write_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn write_f64(bytes: &mut [u8], offset: usize, value: f64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().expect("u16"))
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().expect("u32"))
}

fn read_i32(bytes: &[u8], offset: usize) -> i32 {
    i32::from_le_bytes(bytes[offset..offset + 4].try_into().expect("i32"))
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().expect("u64"))
}

fn read_f64(bytes: &[u8], offset: usize) -> f64 {
    f64::from_le_bytes(bytes[offset..offset + 8].try_into().expect("f64"))
}

fn align(value: usize, alignment: usize) -> usize {
    value.div_ceil(alignment) * alignment
}

fn layout(count: usize) -> ([usize; 13], usize) {
    let mut columns = [0_usize; 13];
    let mut cursor = STAR_PAYLOAD_HEADER_LEN;
    for (column, size) in COLUMN_SIZES.iter().copied().enumerate() {
        columns[column] = cursor;
        let end = cursor + size * count;
        if column == 12 {
            return (columns, align(end, 64) - STAR_PAYLOAD_HEADER_LEN);
        }
        cursor = align(end, 8);
    }
    unreachable!()
}

fn column_offset(columns: &[usize; 13], column: usize, index: usize) -> usize {
    columns[column] + index * COLUMN_SIZES[column]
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
    write_u64(bytes, 24, total_len as u64);
    write_u64(bytes, 120, chunk_table_offset as u64);
    let flags = read_u32(bytes, 16);
    write_u32(bytes, 16, flags | HEADER_FLAG_CHUNKED_SHA256);
}

fn reseal(bytes: &mut Vec<u8>) {
    let chunk_table_offset = read_u64(bytes, 120) as usize;
    seal_v6(bytes, chunk_table_offset);
}

fn tlv_with_entries(entries: &[(u16, u16, &[u8])]) -> Vec<u8> {
    let mut out = vec![0_u8; EXTENSION_HEADER_LEN];
    out[..EXTENSION_MAGIC.len()].copy_from_slice(&EXTENSION_MAGIC);
    write_u16(&mut out, 8, EXTENSION_VERSION);
    write_u16(&mut out, 10, entries.len() as u16);
    write_u32(&mut out, 12, 0);
    for &(tag, flags, value) in entries {
        let start = out.len();
        out.extend_from_slice(&[0_u8; EXTENSION_ENTRY_HEADER_LEN]);
        write_u16(&mut out, start, tag);
        write_u16(&mut out, start + 2, flags);
        write_u32(&mut out, start + 4, value.len() as u32);
        out.extend_from_slice(value);
        let padded = align(out.len(), 8);
        out.resize(padded, 0);
    }
    out
}

// ---------------------------------------------------------------------------
// Synthetic star catalog builders
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct StarSpec {
    source_id: u64,
    ra_rad: f64,
    dec_rad: f64,
    pm_ra_cosdec_rad_per_year: f64,
    pm_dec_rad_per_year: f64,
    parallax_arcsec: f64,
    radial_velocity_km_per_s: f64,
    epoch: StarEpoch,
    flags: u8,
    name: Option<String>,
}

fn spec(source_id: u64) -> StarSpec {
    StarSpec {
        source_id,
        ra_rad: 1.0,
        dec_rad: 0.5,
        pm_ra_cosdec_rad_per_year: 1.0e-6,
        pm_dec_rad_per_year: -2.0e-6,
        parallax_arcsec: 0.1,
        radial_velocity_km_per_s: 0.0,
        epoch: StarEpoch {
            day: 0,
            sec: 43_200.0,
        },
        flags: STAR_CATALOG_OTHER,
        name: None,
    }
}

fn with_name(mut star: StarSpec, name: &str) -> StarSpec {
    star.flags |= STAR_FLAG_HAS_NAME;
    star.name = Some(name.to_owned());
    star
}

fn with_rv(mut star: StarSpec, rv: f64) -> StarSpec {
    star.flags |= STAR_FLAG_HAS_RV;
    star.radial_velocity_km_per_s = rv;
    star
}

fn build_payload(stars: &[StarSpec]) -> Vec<u8> {
    let (columns, astrometry_len) = layout(stars.len());
    let mut pool = Vec::new();
    let mut names = Vec::with_capacity(stars.len());
    for star in stars {
        if star.flags & STAR_FLAG_HAS_NAME != 0 {
            let bytes = star.name.as_deref().unwrap_or("").as_bytes();
            names.push((
                pool.len() as u32,
                u16::try_from(bytes.len()).expect("name len"),
            ));
            pool.extend_from_slice(bytes);
        } else {
            names.push((0_u32, 0_u16));
        }
    }
    let has_pool = !pool.is_empty();
    let pool_off = STAR_PAYLOAD_HEADER_LEN + astrometry_len;
    let payload_len = pool_off + pool.len();
    let mut payload = vec![0_u8; payload_len];

    payload[..8].copy_from_slice(&STAR_PAYLOAD_MAGIC);
    write_u16(&mut payload, 8, STAR_PAYLOAD_VERSION);
    write_u16(&mut payload, 10, STAR_PAYLOAD_HEADER_LEN as u16);
    write_u32(&mut payload, 12, 0);
    write_u16(&mut payload, 16, 1);
    write_u16(&mut payload, 18, 1);
    write_u16(&mut payload, 20, 1);
    write_u16(&mut payload, 22, 1);
    write_u32(
        &mut payload,
        24,
        u32::try_from(stars.len()).expect("entry count"),
    );
    write_u32(&mut payload, 28, 0);
    write_u64(&mut payload, 32, STAR_PAYLOAD_HEADER_LEN as u64);
    write_u64(&mut payload, 40, astrometry_len as u64);
    write_u64(&mut payload, 48, if has_pool { pool_off as u64 } else { 0 });
    write_u64(&mut payload, 56, pool.len() as u64);

    let (mut min, mut max) = if let Some(first) = stars.first() {
        (first.epoch, first.epoch)
    } else {
        (
            StarEpoch {
                day: 0,
                sec: 43_200.0,
            },
            StarEpoch {
                day: 0,
                sec: 43_200.0,
            },
        )
    };
    for star in stars.iter().skip(1) {
        if star.epoch.day < min.day || (star.epoch.day == min.day && star.epoch.sec < min.sec) {
            min = star.epoch;
        }
        if star.epoch.day > max.day || (star.epoch.day == max.day && star.epoch.sec > max.sec) {
            max = star.epoch;
        }
    }
    write_i32(&mut payload, 64, min.day);
    write_i32(&mut payload, 68, max.day);
    write_f64(&mut payload, 72, min.sec);
    write_f64(&mut payload, 80, max.sec);

    for (index, star) in stars.iter().enumerate() {
        let offset = |column: usize| column_offset(&columns, column, index);
        write_u64(&mut payload, offset(COL_SOURCE_ID), star.source_id);
        write_f64(&mut payload, offset(COL_RA), star.ra_rad);
        write_f64(&mut payload, offset(COL_DEC), star.dec_rad);
        write_f64(
            &mut payload,
            offset(COL_PM_RA),
            star.pm_ra_cosdec_rad_per_year,
        );
        write_f64(&mut payload, offset(COL_PM_DEC), star.pm_dec_rad_per_year);
        write_f64(&mut payload, offset(COL_PARALLAX), star.parallax_arcsec);
        write_f64(&mut payload, offset(COL_RV), star.radial_velocity_km_per_s);
        write_i32(&mut payload, offset(COL_EPOCH_DAY), star.epoch.day);
        write_f64(&mut payload, offset(COL_EPOCH_SEC), star.epoch.sec);
        payload[offset(COL_FLAGS)] = star.flags;
        write_u32(&mut payload, offset(COL_NAME_OFF), names[index].0);
        write_u16(&mut payload, offset(COL_NAME_LEN), names[index].1);
        write_u16(&mut payload, offset(COL_RESERVED), 0);
    }
    if has_pool {
        payload[pool_off..].copy_from_slice(&pool);
    }
    payload
}

fn j1991_25() -> StarEpoch {
    StarEpoch {
        day: -3196,
        sec: 48_600.0,
    }
}

fn j2000() -> StarEpoch {
    StarEpoch {
        day: 0,
        sec: 43_200.0,
    }
}

fn j2016() -> StarEpoch {
    StarEpoch {
        day: 5844,
        sec: 43_200.0,
    }
}

fn sirius_hip() -> StarSpec {
    StarSpec {
        source_id: 32_349,
        ra_rad: 1.767_818_535_9,
        dec_rad: -0.291_699_374_8,
        pm_ra_cosdec_rad_per_year: -5.460_1 * 0.001 * core::f64::consts::PI / 648_000.0,
        pm_dec_rad_per_year: -1.223_07 * 0.001 * core::f64::consts::PI / 648_000.0,
        parallax_arcsec: 0.379_21,
        radial_velocity_km_per_s: 0.0,
        epoch: j1991_25(),
        flags: STAR_CATALOG_HIPPARCOS | STAR_FLAG_HAS_NAME,
        name: Some("HIP 32349".to_owned()),
    }
}

fn vega_hip() -> StarSpec {
    StarSpec {
        source_id: 91_262,
        ra_rad: 4.873_554_572_8,
        dec_rad: 0.676_890_926_2,
        pm_ra_cosdec_rad_per_year: 200.94 * 0.001 * core::f64::consts::PI / 648_000.0,
        pm_dec_rad_per_year: 286.23 * 0.001 * core::f64::consts::PI / 648_000.0,
        parallax_arcsec: 0.130_23,
        radial_velocity_km_per_s: 0.0,
        epoch: j1991_25(),
        flags: STAR_CATALOG_HIPPARCOS | STAR_FLAG_HAS_NAME,
        name: Some("HIP 91262".to_owned()),
    }
}

fn sirius_gaia() -> StarSpec {
    StarSpec {
        source_id: 2_947_050_466_531_873_024,
        ra_rad: 1.767_785_103_575_835_8,
        dec_rad: -0.291_835_326_582_916_8,
        pm_ra_cosdec_rad_per_year: -461.570_505_530_133 * 0.001 * core::f64::consts::PI / 648_000.0,
        pm_dec_rad_per_year: -914.519_620_901_666_6 * 0.001 * core::f64::consts::PI / 648_000.0,
        parallax_arcsec: 0.374_489_588_528_761,
        radial_velocity_km_per_s: -5.5,
        epoch: j2016(),
        flags: STAR_CATALOG_GAIA | STAR_FLAG_HAS_RV,
        name: None,
    }
}

fn valid_payload() -> Vec<u8> {
    let mut vega = vega_hip();
    vega.epoch = j2000();
    build_payload(&[sirius_hip(), vega, sirius_gaia()])
}

fn payload_validity(payload: &[u8]) -> (f64, f64) {
    let min = StarEpoch {
        day: read_i32(payload, 64),
        sec: read_f64(payload, 72),
    };
    let max = StarEpoch {
        day: read_i32(payload, 68),
        sec: read_f64(payload, 80),
    };
    (min.jd_tdb(), max.jd_tdb())
}

#[allow(clippy::too_many_arguments)]
fn build_bank(
    payload: &[u8],
    kind: u16,
    schema: u16,
    flags: u16,
    extension: Option<&[u8]>,
    required_features: u64,
    aux_index: Option<&[u8]>,
    row_count_override: Option<u32>,
) -> Vec<u8> {
    let data_off = BANK_HEADER_LEN;
    let mut out = vec![0_u8; data_off + payload.len()];
    out[data_off..].copy_from_slice(payload);
    let (index_off, index_len) = if let Some(index) = aux_index {
        let offset = align(out.len(), 8);
        out.resize(offset, 0);
        out.extend_from_slice(index);
        (offset as u64, index.len() as u64)
    } else {
        (0, 0)
    };
    let (ext_off, ext_len) = if let Some(extension) = extension {
        let offset = align(out.len(), 8);
        out.resize(offset, 0);
        out.extend_from_slice(extension);
        (offset as u64, extension.len() as u64)
    } else {
        (0, 0)
    };
    let bank_len = align(out.len(), 64);
    out.resize(bank_len, 0);

    out[..8].copy_from_slice(&AUX_BANK_MAGIC);
    write_u16(&mut out, 8, AUX_BANK_VERSION);
    write_u16(&mut out, 10, BANK_HEADER_LEN as u16);
    write_u16(&mut out, 12, u16::from(BankKind::AuxTable.id()));
    write_u16(&mut out, 14, kind);
    write_u16(&mut out, 16, schema);
    write_u16(&mut out, 18, flags);
    let row_count = row_count_override.unwrap_or_else(|| {
        if payload.len() >= STAR_PAYLOAD_HEADER_LEN {
            read_u32(payload, 24)
        } else {
            0
        }
    });
    write_u32(&mut out, 20, row_count);
    write_u64(&mut out, 24, bank_len as u64);
    write_u64(&mut out, 32, data_off as u64);
    write_u64(&mut out, 40, payload.len() as u64);
    write_u64(&mut out, 48, index_off);
    write_u64(&mut out, 56, index_len);
    write_u64(&mut out, 64, ext_off);
    write_u64(&mut out, 72, ext_len);
    write_u64(&mut out, 80, required_features);
    out
}

fn star_bank(payload: &[u8]) -> Vec<u8> {
    build_bank(
        payload,
        AUX_KIND_STAR_CATALOG,
        AUX_SCHEMA_STAR_CATALOG_V1,
        0,
        None,
        0,
        None,
        None,
    )
}

fn build_container(bank: &[u8], validity: (f64, f64)) -> Vec<u8> {
    let kind = read_u16(bank, 14);
    let row_count = read_u32(bank, 20);
    let series_id = AuxKind::from_id(kind).map(AuxKind::service_id).unwrap_or(5);
    let bank_len = bank.len();
    let chunk_table_offset = align(BANK_OFFSET + bank_len, 64);
    let mut bytes = vec![0_u8; chunk_table_offset];

    bytes[..8].copy_from_slice(&MAGIC);
    write_u16(&mut bytes, 8, FORMAT_VERSION_V6);
    write_u16(&mut bytes, 10, HEADER_LEN as u16);
    write_u32(&mut bytes, 12, ENDIANNESS_MARKER);
    write_u32(&mut bytes, 16, HEADER_FLAG_CHUNKED_SHA256);
    write_u16(&mut bytes, 20, 1);
    write_u64(&mut bytes, 32, HEADER_LEN as u64);
    write_u64(&mut bytes, 40, SECTION_LEN as u64);
    write_u32(&mut bytes, 48, 1);

    let section = HEADER_LEN;
    write_u16(&mut bytes, section + 8, TermSchema::UniversalV6.id());
    bytes[section + 10] = BankKind::AuxTable.id();
    write_f64(&mut bytes, section + 16, validity.0);
    write_f64(&mut bytes, section + 24, validity.1);
    write_u64(&mut bytes, section + 32, BANK_OFFSET as u64);
    write_u64(&mut bytes, section + 40, bank_len as u64);
    write_u64(&mut bytes, section + 48, u64::from(row_count));
    write_u32(&mut bytes, section + 64, series_id);
    write_u16(&mut bytes, section + 68, kind);

    bytes[BANK_OFFSET..BANK_OFFSET + bank_len].copy_from_slice(bank);
    seal_v6(&mut bytes, chunk_table_offset);
    bytes
}

fn star_container(payload: &[u8]) -> Vec<u8> {
    let bank = star_bank(payload);
    let validity = payload_validity(payload);
    build_container(&bank, validity)
}

fn parse_and_assert_corrupt(payload: &[u8]) -> DataError {
    StarCatalogBank::parse(payload).unwrap_err()
}

fn expect_payload_container_err(seed: &[u8], edit: impl FnOnce(&mut [u8]), expected: DataError) {
    let mut bytes = seed.to_vec();
    edit(&mut bytes[PAYLOAD_OFFSET..]);
    reseal(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        expected
    );
}

fn expect_bank_container_err(seed: &[u8], edit: impl FnOnce(&mut [u8]), expected: DataError) {
    let mut bytes = seed.to_vec();
    edit(&mut bytes[BANK_OFFSET..]);
    reseal(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        expected
    );
}

fn expect_section_err(seed: &[u8], edit: impl FnOnce(&mut [u8]), expected: DataError) {
    let mut bytes = seed.to_vec();
    edit(&mut bytes[HEADER_LEN..]);
    reseal(&mut bytes);
    assert_eq!(
        Container::parse(&bytes, Verify::HeaderOnly).unwrap_err(),
        expected
    );
}

fn payload_field_err(seed: &[u8], edit: impl FnOnce(&mut [u8]), expected: DataError) {
    let mut payload = seed.to_vec();
    edit(&mut payload);
    assert_eq!(StarCatalogBank::parse(&payload).unwrap_err(), expected);
}

// ---------------------------------------------------------------------------
// Valid fixtures and API
// ---------------------------------------------------------------------------

#[test]
fn constants_and_epoch_conversions() {
    assert_eq!(AUX_SCHEMA_STAR_CATALOG_V1, 1);
    assert_eq!(STAR_PAYLOAD_MAGIC, *b"OCTSTR1\0");
    assert_eq!(STAR_PAYLOAD_VERSION, 1);
    assert_eq!(STAR_PAYLOAD_HEADER_LEN, 128);
    assert_eq!(MAX_STAR_ENTRIES, 10_000_000);
    assert_eq!(MAX_STAR_NAME_LEN, 256);
    assert_eq!(MAX_STAR_NAME_POOL_BYTES, 64 * 1024 * 1024);
    assert_eq!(MIN_STAR_EPOCH_DAY, -2_483_283);
    assert_eq!(MAX_STAR_EPOCH_DAY, 2_921_939);
    assert_eq!(MAX_ABS_PM_RAD_PER_YEAR, 1.0e-3);
    assert_eq!(MAX_ABS_PARALLAX_ARCSEC, 1.0e4);
    assert_eq!(MAX_ABS_RV_KM_PER_S, 1.0e5);
    assert_eq!(STAR_FLAG_HAS_RV, 0x01);
    assert_eq!(STAR_FLAG_HAS_NAME, 0x02);
    assert_eq!(STAR_CATALOG_SHIFT, 2);
    assert_eq!(STAR_CATALOG_MASK, 0x0C);
    assert_eq!(STAR_CATALOG_OTHER, 0);
    assert_eq!(STAR_CATALOG_HIPPARCOS, 0x04);
    assert_eq!(STAR_CATALOG_GAIA, 0x08);
    assert_eq!(STAR_FLAGS_KNOWN, 0x0F);
    assert_eq!(AUX_FIELD_STAR_RA, 0);
    assert_eq!(AUX_FIELD_STAR_DEC, 1);
    assert_eq!(AUX_FIELD_STAR_PM_RA, 2);
    assert_eq!(AUX_FIELD_STAR_PM_DEC, 3);
    assert_eq!(AUX_FIELD_STAR_PARALLAX, 4);
    assert_eq!(AUX_FIELD_STAR_RV, 5);
    assert_eq!(AUX_FIELD_STAR_EPOCH_SEC, 6);
    assert_eq!(AUX_FIELD_STAR_EPOCH_MIN_SEC, 7);
    assert_eq!(AUX_FIELD_STAR_EPOCH_MAX_SEC, 8);
    assert_eq!(AUX_KIND_STAR_CATALOG, 4);
    assert_eq!(AuxKind::StarCatalog.id(), 4);
    assert_eq!(AuxKind::StarCatalog.service_id(), 5);

    assert_eq!(j2000().jd_tdb(), 2_451_545.0);
    assert_eq!(j1991_25().jd_tdb(), 2_448_349.062_5);
    assert_eq!(j2016().jd_tdb(), 2_457_389.0);
    assert_eq!(
        StarEpoch {
            day: 6392,
            sec: 32_400.0
        }
        .jd_tdb(),
        2_457_936.875
    );
}

#[test]
fn valid_catalog_roundtrip_and_public_api() {
    let payload = valid_payload();
    let (columns, astrometry_len) = layout(3);
    assert_eq!(read_u64(&payload, 40) as usize, astrometry_len);
    assert_eq!(read_u64(&payload, 32), 128);
    let pool_off = read_u64(&payload, 48) as usize;
    let pool_len = read_u64(&payload, 56) as usize;
    assert_eq!(pool_off, 128 + astrometry_len);
    assert_eq!(pool_len, "HIP 32349HIP 91262".len());

    let bank = StarCatalogBank::parse(&payload).expect("valid payload");
    assert_eq!(bank.len(), 3);
    assert_eq!(bank.entry_count(), 3);
    assert!(!bank.is_empty());
    assert_eq!(bank.raw_bytes(), payload.as_slice());
    assert_eq!(bank.name_pool(), b"HIP 32349HIP 91262");
    let (min, max) = bank.epoch_bounds();
    assert_eq!(min, j1991_25());
    assert_eq!(max, j2016());
    assert_eq!(min.jd_tdb(), 2_448_349.062_5);
    assert_eq!(max.jd_tdb(), 2_457_389.0);

    let expected_ids = [32_349_u64, 91_262, 2_947_050_466_531_873_024];
    for (index, expected) in expected_ids.iter().copied().enumerate() {
        assert_eq!(bank.source_id(index), Some(expected));
        assert_eq!(bank.find_index(expected), Some(index));
    }
    assert_eq!(bank.source_id(3), None);
    assert_eq!(bank.get(3), None);
    assert_eq!(bank.find_index(0), None);
    assert_eq!(bank.find_index(u64::MAX), None);
    assert_eq!(bank.find_by_source_id(0), None);
    assert_eq!(bank.find_by_source_id(u64::MAX), None);

    let sirius = bank.get(0).expect("record 0");
    assert_eq!(sirius.index, 0);
    assert_eq!(sirius.source_id, 32_349);
    assert_eq!(sirius.ra_rad, sirius_hip().ra_rad);
    assert_eq!(sirius.dec_rad, sirius_hip().dec_rad);
    assert_eq!(
        sirius.pm_ra_cosdec_rad_per_year,
        sirius_hip().pm_ra_cosdec_rad_per_year
    );
    assert_eq!(sirius.pm_dec_rad_per_year, sirius_hip().pm_dec_rad_per_year);
    assert_eq!(sirius.parallax_arcsec, 0.379_21);
    assert_eq!(sirius.radial_velocity_km_per_s, 0.0);
    assert_eq!(sirius.ref_epoch, j1991_25());
    assert_eq!(sirius.flags, STAR_CATALOG_HIPPARCOS | STAR_FLAG_HAS_NAME);
    assert_eq!(sirius.name, "HIP 32349");
    assert!(!sirius.has_rv());
    assert!(sirius.has_name());
    assert_eq!(sirius.catalog_kind(), 1);

    let vega = bank.find_by_source_id(91_262).expect("Vega");
    assert_eq!(vega.index, 1);
    assert_eq!(vega.name, "HIP 91262");
    assert_eq!(vega.ref_epoch, j2000());
    assert_eq!(vega.catalog_kind(), 1);

    let gaia = bank
        .find_by_source_id(2_947_050_466_531_873_024)
        .expect("Gaia");
    assert_eq!(gaia.index, 2);
    assert_eq!(gaia.name, "");
    assert!(!gaia.has_name());
    assert!(gaia.has_rv());
    assert_eq!(gaia.radial_velocity_km_per_s, -5.5);
    assert_eq!(gaia.ref_epoch, j2016());
    assert_eq!(gaia.catalog_kind(), 2);

    let collected: Vec<StarRecord<'_>> = bank.iter().collect();
    assert_eq!(collected.len(), 3);
    assert_eq!(bank.iter().len(), 3);
    assert_eq!(bank.iter().size_hint(), (3, Some(3)));
    for (index, record) in collected.iter().enumerate() {
        assert_eq!(Some(*record), bank.get(index));
    }
    assert_eq!(collected[0].index, 0);
    assert_eq!(collected[1].index, 1);
    assert_eq!(collected[2].index, 2);

    // Layout offsets are consistent with the 13-column SoA definition.
    assert_eq!(columns[0], 128);

    let container = star_container(&payload);
    for verify in [Verify::HeaderOnly, Verify::Payload] {
        let parsed = Container::parse(&container, verify).expect("valid container");
        assert_eq!(parsed.section_count(), 1);
        let section = parsed.section(0).expect("section");
        assert_eq!(section.body_id, 0);
        assert_eq!(section.series_id, 5);
        assert_eq!(section.bank_kind, BankKind::AuxTable.id());
        assert_eq!(section.bank_mode_id(), AUX_KIND_STAR_CATALOG);
        assert_eq!(section.term_count, 3);
        assert_eq!(section.term_len, read_u64(&container, BANK_OFFSET + 24));
        assert_eq!(section.validity_start.to_bits(), (min.jd_tdb()).to_bits());
        assert_eq!(section.validity_end.to_bits(), (max.jd_tdb()).to_bits());

        let aux = section.aux_bank().expect("aux bank");
        assert_eq!(aux.kind(), AUX_KIND_STAR_CATALOG);
        assert_eq!(aux.aux_kind(), Some(AuxKind::StarCatalog));
        assert_eq!(aux.schema(), AUX_SCHEMA_STAR_CATALOG_V1);
        assert_eq!(aux.flags(), 0);
        assert_eq!(aux.row_count(), 3);
        assert_eq!(aux.data(), payload.as_slice());
        assert_eq!(aux.star_catalog().expect("aux star"), bank);
        assert_eq!(parsed.aux_bank(0).expect("by index"), aux);
        assert_eq!(AuxBank::from_section(&section).expect("from section"), aux);
        assert_eq!(section.star_catalog().expect("section star"), bank);
        assert_eq!(parsed.star_catalog().expect("container star"), bank);
        assert!(parsed.service(5).is_some());
        assert_eq!(parsed.services().count(), 1);

        assert_eq!(
            section.pck_bank().unwrap_err(),
            DataError::UnsupportedAuxSchema {
                aux_kind: AUX_KIND_STAR_CATALOG,
                found: AUX_SCHEMA_STAR_CATALOG_V1,
            }
        );
        assert_eq!(
            aux.pck_orientation().unwrap_err(),
            DataError::UnsupportedAuxSchema {
                aux_kind: AUX_KIND_STAR_CATALOG,
                found: AUX_SCHEMA_STAR_CATALOG_V1,
            }
        );
    }
    let parsed = Container::parse(&container, Verify::Payload).expect("container");
    assert_eq!(parsed.aux_bank(1).unwrap_err(), DataError::InvalidSection);
}

#[test]
fn valid_boundary_values_and_empty_name_pool() {
    let below_tau = f64::from_bits(core::f64::consts::TAU.to_bits() - 1);
    let sec_below_day = f64::from_bits(86_400.0_f64.to_bits() - 1);
    let mut first = spec(1);
    first.ra_rad = 0.0;
    first.dec_rad = core::f64::consts::FRAC_PI_2;
    first.pm_ra_cosdec_rad_per_year = MAX_ABS_PM_RAD_PER_YEAR;
    first.pm_dec_rad_per_year = -MAX_ABS_PM_RAD_PER_YEAR;
    first.parallax_arcsec = MAX_ABS_PARALLAX_ARCSEC;
    first = with_rv(first, MAX_ABS_RV_KM_PER_S);
    first.epoch = StarEpoch {
        day: MIN_STAR_EPOCH_DAY,
        sec: 0.0,
    };

    let mut second = spec(2);
    second.ra_rad = below_tau;
    second.dec_rad = -core::f64::consts::FRAC_PI_2;
    second.pm_ra_cosdec_rad_per_year = -MAX_ABS_PM_RAD_PER_YEAR;
    second.pm_dec_rad_per_year = MAX_ABS_PM_RAD_PER_YEAR;
    second.parallax_arcsec = -MAX_ABS_PARALLAX_ARCSEC;
    second = with_rv(second, -MAX_ABS_RV_KM_PER_S);
    second.epoch = StarEpoch {
        day: MAX_STAR_EPOCH_DAY,
        sec: sec_below_day,
    };

    let mut third = spec(3);
    third.ra_rad = -0.0;
    third.radial_velocity_km_per_s = -0.0;
    third.epoch = StarEpoch { day: 0, sec: -0.0 };

    let payload = build_payload(&[first.clone(), second.clone(), third.clone()]);
    assert_eq!(read_u64(&payload, 48), 0);
    assert_eq!(read_u64(&payload, 56), 0);
    let bank = StarCatalogBank::parse(&payload).expect("boundary payload");
    assert_eq!(bank.name_pool(), b"");
    assert_eq!(bank.len(), 3);
    let record0 = bank.get(0).expect("record 0");
    assert_eq!(record0.ra_rad, 0.0);
    assert_eq!(record0.dec_rad, core::f64::consts::FRAC_PI_2);
    assert_eq!(record0.radial_velocity_km_per_s, MAX_ABS_RV_KM_PER_S);
    assert!(record0.has_rv());
    let record1 = bank.get(1).expect("record 1");
    assert_eq!(record1.ra_rad, below_tau);
    assert!(record1.ra_rad < core::f64::consts::TAU);
    assert_eq!(record1.dec_rad, -core::f64::consts::FRAC_PI_2);
    assert_eq!(record1.radial_velocity_km_per_s, -MAX_ABS_RV_KM_PER_S);
    let record2 = bank.get(2).expect("record 2");
    assert_eq!(record2.radial_velocity_km_per_s, 0.0);
    assert!(record2.radial_velocity_km_per_s.is_sign_negative());
    assert!(!record2.has_rv());
    assert_eq!(bank.epoch_bounds().0.day, MIN_STAR_EPOCH_DAY);
    assert_eq!(bank.epoch_bounds().1.day, MAX_STAR_EPOCH_DAY);
    assert_eq!(bank.epoch_bounds().1.sec, sec_below_day);

    let container = star_container(&payload);
    assert!(
        Container::parse(&container, Verify::Payload)
            .expect("boundary container")
            .star_catalog()
            .is_ok()
    );
}

#[test]
fn valid_names_utf8_whitespace_and_max_length() {
    let long_name = "a".repeat(MAX_STAR_NAME_LEN);
    let mut first = with_name(spec(10), "HIP 32349");
    first.flags |= STAR_CATALOG_HIPPARCOS;
    let mut second = with_name(spec(20), "Вега ♥");
    second.flags |= STAR_CATALOG_GAIA;
    let third = with_name(spec(30), &long_name);
    let payload = build_payload(&[first, second, third]);
    let bank = StarCatalogBank::parse(&payload).expect("unicode/name payload");
    assert_eq!(bank.get(0).expect("0").name, "HIP 32349");
    assert_eq!(bank.get(1).expect("1").name, "Вега ♥");
    assert_eq!(bank.get(2).expect("2").name, long_name);
    assert_eq!(
        bank.name_pool(),
        format!("HIP 32349Вега ♥{long_name}").as_bytes()
    );
    let mut container = star_container(&payload);
    assert!(Container::parse(&container, Verify::Payload).is_ok());
    // Resealing a valid payload keeps payload verification green.
    reseal(&mut container);
    assert!(Container::parse(&container, Verify::Payload).is_ok());
}

#[test]
fn optional_extension_is_accepted_and_validated() {
    let payload = valid_payload();
    let extension = tlv_with_entries(&[(1, 0, b"abc")]);
    let bank = build_bank(
        &payload,
        AUX_KIND_STAR_CATALOG,
        AUX_SCHEMA_STAR_CATALOG_V1,
        0,
        Some(&extension),
        0,
        None,
        None,
    );
    let validity = payload_validity(&payload);
    let container = build_container(&bank, validity);
    for verify in [Verify::HeaderOnly, Verify::Payload] {
        let parsed = Container::parse(&container, verify).expect("valid extension");
        let aux = parsed.aux_bank(0).expect("aux");
        assert_eq!(aux.extension(), Some(extension.as_slice()));
        assert!(aux.star_catalog().is_ok());
    }

    let critical = tlv_with_entries(&[(7, EXTENSION_FLAG_CRITICAL, b"x")]);
    let bank = build_bank(
        &payload,
        AUX_KIND_STAR_CATALOG,
        AUX_SCHEMA_STAR_CATALOG_V1,
        0,
        Some(&critical),
        0,
        None,
        None,
    );
    let container = build_container(&bank, validity);
    assert_eq!(
        Container::parse(&container, Verify::HeaderOnly).unwrap_err(),
        DataError::UnsupportedExtensionTag { tag: 7 }
    );

    let mut wrong_magic = extension.clone();
    wrong_magic[0] = b'X';
    let mut bad_reserved = extension.clone();
    write_u32(&mut bad_reserved, 12, 1);
    let mut bad_version = extension.clone();
    write_u16(&mut bad_version, 8, 2);
    let mut bad_padding = extension.clone();
    bad_padding[EXTENSION_HEADER_LEN + EXTENSION_ENTRY_HEADER_LEN + 3] = 1;
    for (bad, expected) in [
        (wrong_magic, DataError::CorruptExtension),
        (bad_reserved, DataError::CorruptExtension),
        (bad_version, DataError::UnsupportedBankVersion { found: 2 }),
        (bad_padding, DataError::CorruptExtension),
    ] {
        let bank = build_bank(
            &payload,
            AUX_KIND_STAR_CATALOG,
            AUX_SCHEMA_STAR_CATALOG_V1,
            0,
            Some(&bad),
            0,
            None,
            None,
        );
        let container = build_container(&bank, validity);
        assert_eq!(
            Container::parse(&container, Verify::HeaderOnly).unwrap_err(),
            expected
        );
    }
}

// ---------------------------------------------------------------------------
// Payload header and layout validation
// ---------------------------------------------------------------------------

#[test]
fn payload_header_fields_and_lengths_are_validated() {
    let payload = valid_payload();
    assert_eq!(parse_and_assert_corrupt(&[]), DataError::CorruptAuxBank);
    assert_eq!(
        parse_and_assert_corrupt(&payload[..STAR_PAYLOAD_HEADER_LEN - 1]),
        DataError::CorruptAuxBank
    );
    assert_eq!(
        parse_and_assert_corrupt(&payload[..payload.len() - 1]),
        DataError::CorruptAuxBank
    );
    let mut extra = payload.clone();
    extra.push(0);
    assert_eq!(parse_and_assert_corrupt(&extra), DataError::CorruptAuxBank);

    let mut bad_magic = payload.clone();
    bad_magic[..8].copy_from_slice(b"OCTSTR0\0");
    let mut bad_version = payload.clone();
    write_u16(&mut bad_version, 8, 2);
    let mut bad_header_len = payload.clone();
    write_u16(&mut bad_header_len, 10, 127);
    let mut bad_flags = payload.clone();
    write_u32(&mut bad_flags, 12, 1);
    let mut bad_rep = payload.clone();
    write_u16(&mut bad_rep, 16, 2);
    let mut bad_frame = payload.clone();
    write_u16(&mut bad_frame, 18, 2);
    let mut bad_scale = payload.clone();
    write_u16(&mut bad_scale, 20, 2);
    let mut bad_epoch_encoding = payload.clone();
    write_u16(&mut bad_epoch_encoding, 22, 2);
    let mut reserved0 = payload.clone();
    write_u32(&mut reserved0, 28, 1);
    let mut bad_astro_off = payload.clone();
    write_u64(&mut bad_astro_off, 32, 136);
    let mut bad_astro_off_low = payload.clone();
    write_u64(&mut bad_astro_off_low, 32, 120);

    for bad in [
        bad_magic,
        bad_version,
        bad_header_len,
        bad_flags,
        bad_rep,
        bad_frame,
        bad_scale,
        bad_epoch_encoding,
        reserved0,
        bad_astro_off,
        bad_astro_off_low,
    ] {
        assert_eq!(parse_and_assert_corrupt(&bad), DataError::CorruptAuxBank);
    }

    let astrometry_len = read_u64(&payload, 40);
    for value in [
        astrometry_len.wrapping_add(8),
        astrometry_len.wrapping_sub(64),
        0,
        u64::MAX,
    ] {
        let mut bad = payload.clone();
        write_u64(&mut bad, 40, value);
        assert_eq!(
            parse_and_assert_corrupt(&bad),
            DataError::CorruptAuxBank,
            "astrometry_len {value}"
        );
    }

    for value in [0_u32, MAX_STAR_ENTRIES + 1, u32::MAX] {
        let mut bad = payload.clone();
        write_u32(&mut bad, 24, value);
        assert_eq!(
            parse_and_assert_corrupt(&bad),
            DataError::CorruptAuxBank,
            "entry_count {value}"
        );
    }

    for offset in 88..STAR_PAYLOAD_HEADER_LEN {
        let mut bad = payload.clone();
        bad[offset] = 1;
        assert_eq!(
            parse_and_assert_corrupt(&bad),
            DataError::CorruptAuxBank,
            "reserved header byte {offset}"
        );
    }

    // Entry counts are checked before any layout arithmetic over a short slice.
    let mut huge_count = payload[..STAR_PAYLOAD_HEADER_LEN].to_vec();
    huge_count[..8].copy_from_slice(&STAR_PAYLOAD_MAGIC);
    write_u16(&mut huge_count, 8, 1);
    write_u16(&mut huge_count, 10, 128);
    write_u16(&mut huge_count, 16, 1);
    write_u16(&mut huge_count, 18, 1);
    write_u16(&mut huge_count, 20, 1);
    write_u16(&mut huge_count, 22, 1);
    write_u32(&mut huge_count, 24, MAX_STAR_ENTRIES);
    write_u64(&mut huge_count, 32, 128);
    assert_eq!(
        parse_and_assert_corrupt(&huge_count),
        DataError::CorruptAuxBank
    );

    let container = star_container(&payload);
    expect_payload_container_err(
        &container,
        |bytes| bytes[8..10].copy_from_slice(&2_u16.to_le_bytes()),
        DataError::CorruptAuxBank,
    );
    expect_payload_container_err(
        &container,
        |bytes| bytes[..8].copy_from_slice(b"OCTSTR0\0"),
        DataError::CorruptAuxBank,
    );
}

#[test]
fn payload_name_pool_header_and_size_are_validated() {
    type Mutation = Box<dyn Fn(&mut Vec<u8>)>;
    let payload = valid_payload();
    let pool_off = read_u64(&payload, 48);
    let pool_len = read_u64(&payload, 56);
    assert_ne!(pool_off, 0);
    assert_ne!(pool_len, 0);

    let cases: Vec<(&str, Mutation)> = vec![
        (
            "pool_off zero",
            Box::new(|bytes: &mut Vec<u8>| write_u64(bytes, 48, 0)),
        ),
        (
            "pool_len zero",
            Box::new(|bytes: &mut Vec<u8>| write_u64(bytes, 56, 0)),
        ),
        (
            "pool_off not after astrometry",
            Box::new(move |bytes: &mut Vec<u8>| write_u64(bytes, 48, pool_off + 8)),
        ),
        (
            "pool_off inside header",
            Box::new(|bytes: &mut Vec<u8>| write_u64(bytes, 48, 8)),
        ),
        (
            "pool_len above 64 MiB",
            Box::new(|bytes: &mut Vec<u8>| {
                write_u64(bytes, 56, (MAX_STAR_NAME_POOL_BYTES as u64) + 1);
            }),
        ),
        (
            "pool_len huge",
            Box::new(|bytes: &mut Vec<u8>| write_u64(bytes, 56, 1_u64 << 40)),
        ),
    ];
    for (name, edit) in cases {
        let mut bad = payload.clone();
        edit(&mut bad);
        assert_eq!(
            parse_and_assert_corrupt(&bad),
            DataError::CorruptAuxBank,
            "{name}"
        );
    }

    let mut truncated = payload.clone();
    truncated.truncate(payload.len() - 1);
    assert_eq!(
        parse_and_assert_corrupt(&truncated),
        DataError::CorruptAuxBank
    );
    let mut appended = payload.clone();
    appended.push(0);
    assert_eq!(
        parse_and_assert_corrupt(&appended),
        DataError::CorruptAuxBank
    );

    // A consistent header/pool length with unused pool bytes is rejected.
    let no_names = build_payload(&[spec(1), spec(2)]);
    assert_eq!(read_u64(&no_names, 48), 0);
    assert_eq!(read_u64(&no_names, 56), 0);
    let astrometry_len = read_u64(&no_names, 40);
    let mut unused_pool = no_names.clone();
    write_u64(
        &mut unused_pool,
        48,
        STAR_PAYLOAD_HEADER_LEN as u64 + astrometry_len,
    );
    write_u64(&mut unused_pool, 56, 8);
    unused_pool.extend_from_slice(&[0_u8; 8]);
    assert_eq!(
        parse_and_assert_corrupt(&unused_pool),
        DataError::CorruptAuxBank
    );
}

#[test]
fn astrometry_padding_bytes_must_be_zero() {
    let payload = valid_payload();
    let (columns, astrometry_len) = layout(3);
    let pool_off = read_u64(&payload, 48) as usize;
    assert_eq!(pool_off, STAR_PAYLOAD_HEADER_LEN + astrometry_len);
    let mut gaps = Vec::new();
    for column in 0..13 {
        let end = columns[column] + COLUMN_SIZES[column] * 3;
        let next = if column < 12 {
            columns[column + 1]
        } else {
            pool_off
        };
        for (offset, byte) in payload.iter().enumerate().take(next).skip(end) {
            gaps.push(offset);
            assert_eq!(*byte, 0, "builder gap not zero at {offset}");
        }
    }
    assert!(!gaps.is_empty());
    for gap in gaps {
        let mut bad = payload.clone();
        bad[gap] = 1;
        assert_eq!(
            parse_and_assert_corrupt(&bad),
            DataError::CorruptAuxBank,
            "non-zero padding at {gap}"
        );
    }
    let container = star_container(&payload);
    let (_, astrometry_len) = layout(3);
    let sample_gap = layout(3).0[COL_EPOCH_DAY] + COLUMN_SIZES[7] * 3;
    assert!(sample_gap < STAR_PAYLOAD_HEADER_LEN + astrometry_len);
    expect_payload_container_err(
        &container,
        move |bytes| bytes[sample_gap] = 1,
        DataError::CorruptAuxBank,
    );
}

// ---------------------------------------------------------------------------
// Records: epochs, ordering, finiteness, ranges, flags, names
// ---------------------------------------------------------------------------

#[test]
fn epoch_header_record_and_section_validity_are_validated() {
    let payload = valid_payload();
    let min_day = read_i32(&payload, 64);
    let max_day = read_i32(&payload, 68);
    let min_sec = read_f64(&payload, 72);
    let max_sec = read_f64(&payload, 80);

    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        payload_field_err(
            &payload,
            |bytes| write_f64(bytes, 72, value),
            DataError::NonFiniteAuxValue {
                aux_kind: 4,
                row: 0,
                field: AUX_FIELD_STAR_EPOCH_MIN_SEC,
            },
        );
        payload_field_err(
            &payload,
            |bytes| write_f64(bytes, 80, value),
            DataError::NonFiniteAuxValue {
                aux_kind: 4,
                row: 0,
                field: AUX_FIELD_STAR_EPOCH_MAX_SEC,
            },
        );
    }

    for day in [MIN_STAR_EPOCH_DAY - 1, MAX_STAR_EPOCH_DAY + 1] {
        payload_field_err(
            &payload,
            move |bytes| write_i32(bytes, 64, day),
            DataError::CorruptAuxBank,
        );
        payload_field_err(
            &payload,
            move |bytes| write_i32(bytes, 68, day),
            DataError::CorruptAuxBank,
        );
    }
    for sec in [-1.0e-9, 86_400.0, 100_000.0] {
        payload_field_err(
            &payload,
            move |bytes| write_f64(bytes, 72, sec),
            DataError::CorruptAuxBank,
        );
        payload_field_err(
            &payload,
            move |bytes| write_f64(bytes, 80, sec),
            DataError::CorruptAuxBank,
        );
    }
    // Inverted bounds.
    payload_field_err(
        &payload,
        |bytes| {
            write_i32(bytes, 64, max_day);
            write_f64(bytes, 72, max_sec);
            write_i32(bytes, 68, min_day);
            write_f64(bytes, 80, min_sec);
        },
        DataError::CorruptAuxBank,
    );
    // Header bounds disagree with the record extrema.
    payload_field_err(
        &payload,
        |bytes| write_i32(bytes, 64, min_day + 1),
        DataError::CorruptAuxBank,
    );
    payload_field_err(
        &payload,
        |bytes| write_i32(bytes, 68, max_day - 1),
        DataError::CorruptAuxBank,
    );
    payload_field_err(
        &payload,
        |bytes| write_f64(bytes, 72, min_sec + 1.0),
        DataError::CorruptAuxBank,
    );
    payload_field_err(
        &payload,
        |bytes| write_f64(bytes, 80, max_sec - 1.0),
        DataError::CorruptAuxBank,
    );

    let (columns, _) = layout(3);
    // Row 1 epoch day outside the range.
    for day in [MIN_STAR_EPOCH_DAY - 1, MAX_STAR_EPOCH_DAY + 1] {
        payload_field_err(
            &payload,
            move |bytes| {
                let offset = column_offset(&columns, COL_EPOCH_DAY, 1);
                write_i32(bytes, offset, day);
            },
            DataError::CorruptAuxBank,
        );
    }
    // Row 1 epoch seconds: non-finite maps to field 6, out-of-range corrupt.
    for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        payload_field_err(
            &payload,
            move |bytes| {
                let offset = column_offset(&columns, COL_EPOCH_SEC, 1);
                write_f64(bytes, offset, value);
            },
            DataError::NonFiniteAuxValue {
                aux_kind: 4,
                row: 1,
                field: AUX_FIELD_STAR_EPOCH_SEC,
            },
        );
    }
    for value in [-1.0e-9, 86_400.0, 86_401.0] {
        payload_field_err(
            &payload,
            move |bytes| {
                let offset = column_offset(&columns, COL_EPOCH_SEC, 1);
                write_f64(bytes, offset, value);
            },
            DataError::CorruptAuxBank,
        );
    }

    // `-0.0` in header bounds equals numeric zero for records at sec 0.
    let zero_epoch_payload = build_payload(&[StarSpec {
        epoch: StarEpoch { day: 0, sec: 0.0 },
        ..spec(1)
    }]);
    let mut minus_zero = zero_epoch_payload.clone();
    write_f64(&mut minus_zero, 72, -0.0);
    write_f64(&mut minus_zero, 80, -0.0);
    let bank = StarCatalogBank::parse(&minus_zero).expect("-0.0 epoch bounds");
    assert_eq!(bank.get(0).expect("record").ref_epoch.sec, 0.0);
    assert!(bank.epoch_bounds().0.sec.is_sign_negative());

    // Section validity must match the catalog epoch bounds within 1e-8 days.
    let container = star_container(&payload);
    let (start, end) = payload_validity(&payload);
    let bank = star_bank(&payload);
    let near = build_container(&bank, (start + 1.0e-9, end - 1.0e-9));
    assert!(Container::parse(&near, Verify::HeaderOnly).is_ok());
    for validity in [
        (start + 1.0e-4, end),
        (start, end + 1.0e-4),
        (start - 1.0, end),
        (start, end - 1.0),
    ] {
        let invalid = build_container(&bank, validity);
        assert_eq!(
            Container::parse(&invalid, Verify::HeaderOnly).unwrap_err(),
            DataError::CorruptAuxBank
        );
    }
    for validity in [(start, start - 1.0e-3), (end + 1.0e-3, end)] {
        let invalid = build_container(&bank, validity);
        assert_eq!(
            Container::parse(&invalid, Verify::HeaderOnly).unwrap_err(),
            DataError::InvalidSection
        );
    }
    expect_section_err(
        &container,
        |section| {
            let start = read_f64(section, 16);
            write_f64(section, 16, start + 1.0e-4);
        },
        DataError::CorruptAuxBank,
    );
}

#[test]
fn source_id_ordering_and_duplicates_are_validated() {
    let payload = valid_payload();
    let (columns, _) = layout(3);
    let row = |index: usize, bytes: &[u8]| -> u64 {
        read_u64(bytes, column_offset(&columns, COL_SOURCE_ID, index))
    };
    let id0 = row(0, &payload);
    let id1 = row(1, &payload);
    assert!(id0 > 0 && id0 < id1 && id1 < row(2, &payload));

    for (index, value) in [
        (0_usize, 0_u64),
        (1, id0),
        (1, id0 - 1),
        (2, 0),
        (2, id1),
        (2, id1 - 1),
    ] {
        payload_field_err(
            &payload,
            move |bytes| {
                let offset = column_offset(&columns, COL_SOURCE_ID, index);
                write_u64(bytes, offset, value);
            },
            DataError::CorruptAuxBank,
        );
    }
    // Swapped adjacent records violate strict ordering.
    payload_field_err(
        &payload,
        |bytes| {
            let off0 = column_offset(&columns, COL_SOURCE_ID, 0);
            let off1 = column_offset(&columns, COL_SOURCE_ID, 1);
            write_u64(bytes, off0, id1);
            write_u64(bytes, off1, id0);
        },
        DataError::CorruptAuxBank,
    );
}

#[test]
fn non_finite_record_fields_report_row_and_field_code() {
    let payload = valid_payload();
    let (columns, _) = layout(3);
    let fields = [
        (COL_RA, AUX_FIELD_STAR_RA),
        (COL_DEC, AUX_FIELD_STAR_DEC),
        (COL_PM_RA, AUX_FIELD_STAR_PM_RA),
        (COL_PM_DEC, AUX_FIELD_STAR_PM_DEC),
        (COL_PARALLAX, AUX_FIELD_STAR_PARALLAX),
        (COL_RV, AUX_FIELD_STAR_RV),
        (COL_EPOCH_SEC, AUX_FIELD_STAR_EPOCH_SEC),
    ];
    for (column, field) in fields {
        for (row_index, row) in [(0_usize, 0_u32), (1, 1), (2, 2)] {
            for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
                payload_field_err(
                    &payload,
                    move |bytes| {
                        let offset = column_offset(&columns, column, row_index);
                        write_f64(bytes, offset, value);
                    },
                    DataError::NonFiniteAuxValue {
                        aux_kind: 4,
                        row,
                        field,
                    },
                );
            }
        }
    }

    // The first non-finite field in row/field order wins.
    payload_field_err(
        &payload,
        |bytes| {
            let dec = column_offset(&columns, COL_DEC, 0);
            let ra = column_offset(&columns, COL_RA, 1);
            write_f64(bytes, dec, f64::NAN);
            write_f64(bytes, ra, f64::NAN);
        },
        DataError::NonFiniteAuxValue {
            aux_kind: 4,
            row: 0,
            field: AUX_FIELD_STAR_DEC,
        },
    );

    let container = star_container(&payload);
    let ra0 = column_offset(&columns, COL_RA, 0);
    expect_payload_container_err(
        &container,
        move |bytes| write_f64(bytes, ra0, f64::NAN),
        DataError::NonFiniteAuxValue {
            aux_kind: 4,
            row: 0,
            field: AUX_FIELD_STAR_RA,
        },
    );
}

#[test]
fn astrometric_domains_are_validated() {
    let payload = valid_payload();
    let (columns, _) = layout(3);
    let mut cases: Vec<(usize, usize, f64)> = vec![
        (0, COL_RA, -1.0e-9),
        (0, COL_RA, core::f64::consts::TAU),
        (0, COL_RA, core::f64::consts::TAU + 1.0e-9),
        (0, COL_DEC, core::f64::consts::FRAC_PI_2 + 1.0e-9),
        (0, COL_DEC, -core::f64::consts::FRAC_PI_2 - 1.0e-9),
        (0, COL_PM_RA, MAX_ABS_PM_RAD_PER_YEAR + 1.0e-12),
        (0, COL_PM_RA, -MAX_ABS_PM_RAD_PER_YEAR - 1.0e-12),
        (0, COL_PM_DEC, MAX_ABS_PM_RAD_PER_YEAR + 1.0e-12),
        (0, COL_PM_DEC, -MAX_ABS_PM_RAD_PER_YEAR - 1.0e-12),
        (0, COL_PARALLAX, MAX_ABS_PARALLAX_ARCSEC + 1.0),
        (0, COL_PARALLAX, -MAX_ABS_PARALLAX_ARCSEC - 1.0),
        (2, COL_RV, MAX_ABS_RV_KM_PER_S + 1.0),
        (2, COL_RV, -MAX_ABS_RV_KM_PER_S - 1.0),
    ];
    // Keep the list sorted by intentionally using it directly.
    cases.dedup();
    for (row_index, column, value) in cases {
        payload_field_err(
            &payload,
            move |bytes| {
                let offset = column_offset(&columns, column, row_index);
                write_f64(bytes, offset, value);
            },
            DataError::CorruptAuxBank,
        );
    }
    let container = star_container(&payload);
    let ra1 = column_offset(&columns, COL_RA, 1);
    expect_payload_container_err(
        &container,
        move |bytes| write_f64(bytes, ra1, core::f64::consts::TAU),
        DataError::CorruptAuxBank,
    );
}

#[test]
fn flags_catalog_kind_rv_and_reserved_are_validated() {
    let payload = valid_payload();
    let (columns, _) = layout(3);

    for value in [0x10_u8, 0x80, 0xF6] {
        payload_field_err(
            &payload,
            move |bytes| {
                let offset = column_offset(&columns, COL_FLAGS, 0);
                bytes[offset] = value;
            },
            DataError::CorruptAuxBank,
        );
    }
    // Catalog kind 3 is reserved and forbidden.
    payload_field_err(
        &payload,
        |bytes| {
            let offset = column_offset(&columns, COL_FLAGS, 0);
            bytes[offset] = (bytes[offset] & !STAR_CATALOG_MASK) | (3 << STAR_CATALOG_SHIFT);
        },
        DataError::CorruptAuxBank,
    );

    // HAS_RV clear requires rv == 0.0; nonzero is rejected, -0.0 is equal.
    payload_field_err(
        &payload,
        |bytes| {
            let offset = column_offset(&columns, COL_RV, 0);
            write_f64(bytes, offset, 1.0);
        },
        DataError::CorruptAuxBank,
    );
    let mut minus_zero_rv = payload.clone();
    write_f64(&mut minus_zero_rv, column_offset(&columns, COL_RV, 0), -0.0);
    let parsed = StarCatalogBank::parse(&minus_zero_rv).expect("-0.0 rv without flag");
    assert!(
        parsed
            .get(0)
            .expect("record")
            .radial_velocity_km_per_s
            .is_sign_negative()
    );

    // HAS_NAME clear requires name_off = name_len = 0.
    payload_field_err(
        &payload,
        |bytes| {
            let offset = column_offset(&columns, COL_NAME_LEN, 2);
            write_u16(bytes, offset, 1);
        },
        DataError::CorruptAuxBank,
    );
    payload_field_err(
        &payload,
        |bytes| {
            let offset = column_offset(&columns, COL_NAME_OFF, 2);
            write_u32(bytes, offset, 5);
        },
        DataError::CorruptAuxBank,
    );

    for reserved in [1_u16, u16::MAX] {
        payload_field_err(
            &payload,
            move |bytes| {
                let offset = column_offset(&columns, COL_RESERVED, 1);
                write_u16(bytes, offset, reserved);
            },
            DataError::CorruptAuxBank,
        );
    }
}

#[test]
fn name_pool_canonical_packing_and_content_are_validated() {
    type Mutation = Box<dyn Fn(&mut Vec<u8>)>;
    let payload = valid_payload();
    let (columns, _) = layout(3);
    let pool_off = read_u64(&payload, 48) as usize;
    let pool_len = read_u64(&payload, 56) as usize;
    assert_eq!(
        read_u32(&payload, column_offset(&columns, COL_NAME_OFF, 0)),
        0
    );
    assert_eq!(
        read_u32(&payload, column_offset(&columns, COL_NAME_OFF, 1)) as usize,
        "HIP 32349".len()
    );
    assert_eq!(
        read_u16(&payload, column_offset(&columns, COL_NAME_LEN, 1)) as usize,
        "HIP 91262".len()
    );

    let second_off = read_u32(&payload, column_offset(&columns, COL_NAME_OFF, 1));
    let second_len = read_u16(&payload, column_offset(&columns, COL_NAME_LEN, 1));
    let name_len = second_len as usize;
    let cases: Vec<(&str, Mutation)> = vec![
        (
            "second name offset gap",
            Box::new(move |bytes: &mut Vec<u8>| {
                let offset = column_offset(&columns, COL_NAME_OFF, 1);
                write_u32(bytes, offset, second_off + 1);
            }),
        ),
        (
            "second name overlaps first",
            Box::new(move |bytes: &mut Vec<u8>| {
                let offset = column_offset(&columns, COL_NAME_OFF, 1);
                write_u32(bytes, offset, 0);
            }),
        ),
        (
            "second name beyond pool",
            Box::new(move |bytes: &mut Vec<u8>| {
                let offset = column_offset(&columns, COL_NAME_OFF, 1);
                write_u32(bytes, offset, pool_len as u32);
            }),
        ),
        (
            "first name off max",
            Box::new(move |bytes: &mut Vec<u8>| {
                let offset = column_offset(&columns, COL_NAME_OFF, 0);
                write_u32(bytes, offset, u32::MAX);
            }),
        ),
        (
            "first name length mismatch",
            Box::new(move |bytes: &mut Vec<u8>| {
                let offset = column_offset(&columns, COL_NAME_LEN, 0);
                let current = read_u16(bytes, offset);
                write_u16(bytes, offset, current + 1);
            }),
        ),
        (
            "first name length zero",
            Box::new(move |bytes: &mut Vec<u8>| {
                let offset = column_offset(&columns, COL_NAME_LEN, 0);
                write_u16(bytes, offset, 0);
            }),
        ),
        (
            "first name length too long",
            Box::new(move |bytes: &mut Vec<u8>| {
                let offset = column_offset(&columns, COL_NAME_LEN, 0);
                write_u16(bytes, offset, (MAX_STAR_NAME_LEN + 1) as u16);
            }),
        ),
        (
            "pool length shorter than names",
            Box::new(move |bytes: &mut Vec<u8>| {
                let offset = column_offset(&columns, COL_NAME_LEN, 1);
                write_u16(bytes, offset, (name_len + 1) as u16);
            }),
        ),
        (
            "invalid utf8 in pool",
            Box::new(move |bytes: &mut Vec<u8>| {
                bytes[pool_off] = 0xFF;
            }),
        ),
        (
            "control byte in pool",
            Box::new(move |bytes: &mut Vec<u8>| {
                bytes[pool_off] = b'\n';
            }),
        ),
        (
            "NUL byte in pool",
            Box::new(move |bytes: &mut Vec<u8>| {
                bytes[pool_off + 1] = 0;
            }),
        ),
    ];
    for (name, edit) in cases {
        let mut bad = payload.clone();
        edit(&mut bad);
        assert_eq!(
            parse_and_assert_corrupt(&bad),
            DataError::CorruptAuxBank,
            "{name}"
        );
    }

    for control_name in [
        "bad\nname",
        "bad\0name",
        "bad\u{007f}name",
        "bad\u{0085}name",
    ] {
        let bad = build_payload(&[with_name(spec(1), control_name)]);
        assert_eq!(
            parse_and_assert_corrupt(&bad),
            DataError::CorruptAuxBank,
            "control name {control_name:?}"
        );
    }

    // Empty UTF-8 name is forbidden when HAS_NAME is set.
    let empty_name = build_payload(&[with_name(spec(1), "")]);
    assert_eq!(
        parse_and_assert_corrupt(&empty_name),
        DataError::CorruptAuxBank
    );
}

// ---------------------------------------------------------------------------
// OCTAUX1 envelope, section and container integration
// ---------------------------------------------------------------------------

#[test]
fn octaux1_envelope_and_schema_versions_are_validated() {
    let payload = valid_payload();
    let validity = payload_validity(&payload);

    // Unknown auxiliary kind.
    let bank = build_bank(&payload, 99, 1, 0, None, 0, None, None);
    let container = build_container(&bank, validity);
    assert_eq!(
        Container::parse(&container, Verify::HeaderOnly).unwrap_err(),
        DataError::UnsupportedAuxKind { found: 99 }
    );

    // Header aux_kind differs from section bank_mode.
    let bank = star_bank(&payload);
    let container = build_container(&bank, validity);
    expect_bank_container_err(
        &container,
        |bank| write_u16(bank, 14, AUX_KIND_PCK_ORIENTATION),
        DataError::CorruptAuxBank,
    );
    expect_section_err(
        &container,
        |section| write_u16(section, 68, AUX_KIND_PCK_ORIENTATION),
        DataError::CorruptAuxBank,
    );

    // Unsupported schemas for star, EOP and leap kinds.
    for (kind, schema) in [
        (AUX_KIND_STAR_CATALOG, 0_u16),
        (AUX_KIND_STAR_CATALOG, 2),
        (AUX_KIND_STAR_CATALOG, 99),
        (AUX_KIND_EOP, 1),
        (AUX_KIND_LEAP, 1),
    ] {
        let bank = build_bank(&payload, kind, schema, 0, None, 0, None, None);
        let container = build_container(&bank, validity);
        assert_eq!(
            Container::parse(&container, Verify::HeaderOnly).unwrap_err(),
            DataError::UnsupportedAuxSchema {
                aux_kind: kind,
                found: schema,
            },
            "kind={kind} schema={schema}"
        );
    }

    // PCK schema 1 with a star payload fails payload validation.
    let bank = build_bank(
        &payload,
        AUX_KIND_PCK_ORIENTATION,
        AUX_SCHEMA_STAR_CATALOG_V1,
        0,
        None,
        0,
        None,
        None,
    );
    let container = build_container(&bank, validity);
    assert_eq!(
        Container::parse(&container, Verify::HeaderOnly).unwrap_err(),
        DataError::CorruptAuxBank
    );

    // Bank version, header length, kind, reserved bytes, flags, features.
    let bank = star_bank(&payload);
    let container = build_container(&bank, validity);
    expect_bank_container_err(
        &container,
        |bank| write_u16(bank, 8, 2),
        DataError::UnsupportedBankVersion { found: 2 },
    );
    expect_bank_container_err(
        &container,
        |bank| write_u16(bank, 10, 127),
        DataError::CorruptAuxBank,
    );
    expect_bank_container_err(
        &container,
        |bank| write_u16(bank, 12, 3),
        DataError::CorruptAuxBank,
    );
    expect_bank_container_err(&container, |bank| bank[88] = 1, DataError::CorruptAuxBank);
    expect_bank_container_err(&container, |bank| bank[127] = 1, DataError::CorruptAuxBank);
    expect_bank_container_err(
        &container,
        |bank| write_u16(bank, 18, 1),
        DataError::BadBankFlags { found: 1 },
    );
    expect_bank_container_err(
        &container,
        |bank| write_u16(bank, 18, 0x8000),
        DataError::BadBankFlags { found: 0x8000 },
    );
    expect_bank_container_err(
        &container,
        |bank| write_u64(bank, 80, 1 << 40),
        DataError::UnsupportedFeature { feature: 1 << 40 },
    );
    expect_bank_container_err(
        &container,
        |bank| write_u64(bank, 80, u64::MAX),
        DataError::UnsupportedFeature { feature: u64::MAX },
    );

    // Wrong series_id / zero bank_mode / term_count mismatch.
    expect_section_err(
        &container,
        |section| write_u32(section, 64, 4),
        DataError::InvalidSection,
    );
    expect_section_err(
        &container,
        |section| write_u32(section, 64, 0),
        DataError::InvalidSection,
    );
    expect_section_err(
        &container,
        |section| write_u16(section, 68, 0),
        DataError::BadBankMode { found: 0 },
    );
    expect_section_err(
        &container,
        |section| write_u64(section, 48, 2),
        DataError::CorruptAuxBank,
    );

    // Row count mismatch against the payload entry count and section terms.
    expect_bank_container_err(
        &container,
        |bank| write_u32(bank, 20, 4),
        DataError::CorruptAuxBank,
    );
    let bank = build_bank(
        &payload,
        AUX_KIND_STAR_CATALOG,
        1,
        0,
        None,
        0,
        None,
        Some(4),
    );
    let container = build_container(&bank, validity);
    assert_eq!(
        Container::parse(&container, Verify::HeaderOnly).unwrap_err(),
        DataError::CorruptAuxBank
    );
}

#[test]
fn octaux1_regions_lengths_and_aux_index_are_validated() {
    let payload = valid_payload();
    let validity = payload_validity(&payload);
    let bank = star_bank(&payload);
    let container = build_container(&bank, validity);

    // Wrong bank_len.
    for value in [0_u64, bank.len() as u64 - 64, bank.len() as u64 + 64] {
        expect_bank_container_err(
            &container,
            move |bytes| write_u64(bytes, 24, value),
            DataError::CorruptAuxBank,
        );
    }
    // Wrong data_off.
    for value in [0_u64, 120, 129, 128 + 8] {
        expect_bank_container_err(
            &container,
            move |bytes| write_u64(bytes, 32, value),
            DataError::CorruptAuxBank,
        );
    }
    // Wrong data_len.
    for value in [
        0_u64,
        payload.len() as u64 - 1,
        payload.len() as u64 + 1,
        1_u64 << 40,
    ] {
        expect_bank_container_err(
            &container,
            move |bytes| write_u64(bytes, 40, value),
            DataError::CorruptAuxBank,
        );
    }

    // Extra zero byte inside the declared data region is trailing payload.
    let mut payload_extra = payload.clone();
    payload_extra.push(0);
    let bank_extra = star_bank(&payload_extra);
    let container_extra = build_container(&bank_extra, validity);
    assert_eq!(
        Container::parse(&container_extra, Verify::HeaderOnly).unwrap_err(),
        DataError::CorruptAuxBank
    );

    // Nonzero byte in the OCTAUX1 bank padding after the payload region.
    let bank_len = read_u64(&bank, 24) as usize;
    let data_end = BANK_HEADER_LEN + payload.len();
    assert!(data_end < bank_len);
    expect_bank_container_err(
        &container,
        move |bytes| bytes[data_end] = 1,
        DataError::CorruptAuxBank,
    );

    // Nonzero aux_index region is forbidden in schema 1.
    let bank_with_index = build_bank(
        &payload,
        AUX_KIND_STAR_CATALOG,
        AUX_SCHEMA_STAR_CATALOG_V1,
        0,
        None,
        0,
        Some(&[1_u8; 8]),
        None,
    );
    let container_with_index = build_container(&bank_with_index, validity);
    assert_eq!(
        Container::parse(&container_with_index, Verify::HeaderOnly).unwrap_err(),
        DataError::CorruptAuxBank
    );
    // Offset/length pair must be both zero or both nonzero.
    expect_bank_container_err(
        &container,
        |bank| write_u64(bank, 48, 8),
        DataError::CorruptAuxBank,
    );
    expect_bank_container_err(
        &container,
        |bank| write_u64(bank, 56, 8),
        DataError::CorruptAuxBank,
    );

    // Extension overlapping the data region is rejected.
    let extension = tlv_with_entries(&[(1, 0, b"abc")]);
    let bank_ext = build_bank(
        &payload,
        AUX_KIND_STAR_CATALOG,
        AUX_SCHEMA_STAR_CATALOG_V1,
        0,
        Some(&extension),
        0,
        None,
        None,
    );
    let container_ext = build_container(&bank_ext, validity);
    expect_bank_container_err(
        &container_ext,
        |bank| write_u64(bank, 64, 128),
        DataError::CorruptAuxBank,
    );
}

#[test]
fn old_magic_and_revisions_are_rejected() {
    let payload = valid_payload();
    let container = star_container(&payload);

    let mut bad_magic = payload.clone();
    bad_magic[..8].copy_from_slice(b"OCTSTR0\0");
    assert_eq!(
        StarCatalogBank::parse(&bad_magic).unwrap_err(),
        DataError::CorruptAuxBank
    );
    expect_payload_container_err(
        &container,
        |bytes| bytes[..8].copy_from_slice(b"OCTSTR0\0"),
        DataError::CorruptAuxBank,
    );

    let mut bad_version = payload.clone();
    write_u16(&mut bad_version, 8, 2);
    assert_eq!(
        StarCatalogBank::parse(&bad_version).unwrap_err(),
        DataError::CorruptAuxBank
    );

    expect_bank_container_err(
        &container,
        |bank| bank[..8].copy_from_slice(b"OCTAUX0\0"),
        DataError::CorruptAuxBank,
    );
    expect_bank_container_err(
        &container,
        |bank| write_u16(bank, 8, 2),
        DataError::UnsupportedBankVersion { found: 2 },
    );
}

// ---------------------------------------------------------------------------
// Integrity, truncation, mutations and random input
// ---------------------------------------------------------------------------

#[test]
fn verify_modes_detect_payload_and_digest_tampering() {
    let payload = valid_payload();
    let container = star_container(&payload);
    assert!(Container::parse(&container, Verify::HeaderOnly).is_ok());
    assert!(Container::parse(&container, Verify::Payload).is_ok());

    // Change a name byte (still valid UTF-8) without resealing: structural
    // validation succeeds, payload verification reports ChecksumMismatch.
    let pool_off = read_u64(&payload, 48) as usize;
    let mut tampered = container.clone();
    tampered[PAYLOAD_OFFSET + pool_off] = b'I';
    let header_only =
        Container::parse(&tampered, Verify::HeaderOnly).expect("structure still valid");
    assert!(header_only.star_catalog().is_ok());
    assert!(matches!(
        Container::parse(&tampered, Verify::Payload),
        Err(DataError::ChecksumMismatch { expected, actual }) if expected != actual
    ));
    assert!(matches!(
        header_only.verify_payload(),
        Err(DataError::ChecksumMismatch { .. })
    ));

    // Resealing the same change makes payload verification pass again.
    let mut resealed = tampered.clone();
    reseal(&mut resealed);
    let parsed =
        Container::parse(&resealed, Verify::Payload).expect("valid resealed star container");
    assert_eq!(
        parsed
            .star_catalog()
            .expect("star catalog")
            .get(0)
            .expect("record")
            .name,
        "IIP 32349"
    );

    // Tampered chunk digest and root digest are both detected.
    let mut chunk_tampered = container.clone();
    let chunk_table_offset = read_u64(&chunk_tampered, 120) as usize;
    chunk_tampered[chunk_table_offset] ^= 1;
    assert!(matches!(
        Container::parse(&chunk_tampered, Verify::Payload),
        Err(DataError::ChecksumMismatch { .. })
    ));

    let mut root_tampered = container.clone();
    root_tampered[56] ^= 1;
    assert!(matches!(
        Container::parse(&root_tampered, Verify::Payload),
        Err(DataError::ChecksumMismatch { .. })
    ));
}

fn walk_star_bank(bank: &StarCatalogBank<'_>) {
    let _ = bank.len();
    let _ = bank.entry_count();
    let _ = bank.is_empty();
    let _ = bank.epoch_bounds();
    let _ = bank.raw_bytes();
    let _ = bank.name_pool();
    let _ = bank.find_index(0);
    let _ = bank.find_index(u64::MAX);
    let _ = bank.find_by_source_id(0);
    let _ = bank.find_by_source_id(u64::MAX);
    for index in 0..=bank.len() {
        let _ = bank.get(index);
        let _ = bank.source_id(index);
        if let Some(record) = bank.get(index) {
            let _ = record.index;
            let _ = record.source_id;
            let _ = record.ra_rad;
            let _ = record.dec_rad;
            let _ = record.pm_ra_cosdec_rad_per_year;
            let _ = record.pm_dec_rad_per_year;
            let _ = record.parallax_arcsec;
            let _ = record.radial_velocity_km_per_s;
            let _ = record.ref_epoch.jd_tdb();
            let _ = record.flags;
            let _ = record.name;
            let _ = record.has_rv();
            let _ = record.has_name();
            let _ = record.catalog_kind();
            let _ = bank.find_by_source_id(record.source_id);
        }
    }
    for record in bank.iter() {
        let _ = record.source_id;
    }
    assert_eq!(bank.iter().count(), bank.len());
}

fn walk_if_valid(bytes: &[u8], verify: Verify) {
    if let Ok(container) = Container::parse(bytes, verify) {
        let _ = container.star_catalog();
        for section in container.sections() {
            let _ = section.aux_bank();
            let _ = section.star_catalog();
            let _ = section.pck_bank();
            let _ = section.terms_view();
        }
        for section in container.services() {
            if let Ok(aux) = section.aux_bank() {
                let _ = aux.kind();
                let _ = aux.aux_kind();
                let _ = aux.schema();
                let _ = aux.data();
                let _ = aux.aux_index();
                let _ = aux.extension();
                if let Ok(bank) = aux.star_catalog() {
                    walk_star_bank(&bank);
                }
                if let Ok(pck) = aux.pck_orientation() {
                    let _ = pck.total_records();
                    let _ = pck.coverage_et();
                }
            }
            if let Ok(bank) = section.star_catalog() {
                walk_star_bank(&bank);
            }
        }
    }
}

#[test]
fn truncations_and_mutations_never_panic() {
    let payload = valid_payload();
    let container = star_container(&payload);

    for end in 0..=container.len() {
        let result = catch_unwind(AssertUnwindSafe(|| {
            walk_if_valid(&container[..end], Verify::HeaderOnly);
            walk_if_valid(&container[..end], Verify::Payload);
        }));
        assert!(result.is_ok(), "panic at container prefix {end}");
    }
    for end in 0..=payload.len() {
        let result = catch_unwind(AssertUnwindSafe(|| {
            if let Ok(bank) = StarCatalogBank::parse(&payload[..end]) {
                walk_star_bank(&bank);
            }
        }));
        assert!(result.is_ok(), "panic at payload prefix {end}");
    }

    let seeds = [
        container.clone(),
        star_container(&build_payload(&[
            with_name(spec(1), "HIP 1"),
            with_rv(spec(2), 3.5),
        ])),
    ];
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    for seed in &seeds {
        for case in 0..256 {
            let mut bytes = seed.clone();
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let index = (state as usize) % bytes.len();
            bytes[index] ^= 1 << ((state >> 8) % 8);
            let result = catch_unwind(AssertUnwindSafe(|| {
                walk_if_valid(&bytes, Verify::HeaderOnly);
                walk_if_valid(&bytes, Verify::Payload);
            }));
            assert!(result.is_ok(), "panic in container mutation case {case}");
        }
    }
    for case in 0..256 {
        let mut bytes = payload.clone();
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let index = (state as usize) % bytes.len();
        bytes[index] ^= 1 << ((state >> 8) % 8);
        let result = catch_unwind(AssertUnwindSafe(|| {
            if let Ok(bank) = StarCatalogBank::parse(&bytes) {
                walk_star_bank(&bank);
            }
        }));
        assert!(result.is_ok(), "panic in payload mutation case {case}");
    }

    for len in 0..=512_usize {
        let mut bytes = vec![0_u8; len];
        for byte in &mut bytes {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            *byte = (state >> 24) as u8;
        }
        let result = catch_unwind(AssertUnwindSafe(|| {
            if let Ok(bank) = StarCatalogBank::parse(&bytes) {
                walk_star_bank(&bank);
            }
            walk_if_valid(&bytes, Verify::HeaderOnly);
            walk_if_valid(&bytes, Verify::Payload);
        }));
        assert!(result.is_ok(), "panic on arbitrary bytes of length {len}");
    }

    // Deterministic typed errors: parsing the same mutated bytes twice agrees.
    let mut mutated = payload.clone();
    mutated[100] ^= 0x40;
    let first = StarCatalogBank::parse(&mutated).unwrap_err();
    let second = StarCatalogBank::parse(&mutated).unwrap_err();
    assert_eq!(first, second);
}

#[test]
fn services_and_typed_accessors_are_available_through_aux_bank() {
    let payload = valid_payload();
    let container = star_container(&payload);
    let parsed = Container::parse(&container, Verify::Payload).expect("valid container");
    let section = parsed.section(0).expect("section");
    assert_eq!(
        section.terms_view().expect("terms view"),
        octant_data::TermView::Aux(section.aux_bank().expect("aux"))
    );
    let bank = section.star_catalog().expect("star");
    assert_eq!(bank.len(), 3);
    // `StarCatalogBank` is `Copy`/`Eq`-comparable.
    let copy = bank;
    assert_eq!(bank, copy);
    assert_eq!(bank.epoch_bounds(), (j1991_25(), j2016()));
}
