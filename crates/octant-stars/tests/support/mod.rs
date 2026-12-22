//! Test-only builder for synthetic `OCTAUX1` + `OCTSTR1` v6 star catalog
//! containers.
//!
//! The builder encodes the layout from `docs/design/star-catalog.md` directly
//! from public format constants; it never uses real catalog data and does not
//! depend on internal `octant-data` helpers.

#![allow(dead_code)]

use octant_data::ids::{BankKind, TermSchema};
use octant_data::{
    AUX_BANK_HEADER_LEN, AUX_BANK_MAGIC, AUX_BANK_VERSION, AUX_KIND_STAR_CATALOG, CHUNK_SIZE,
    ENDIANNESS_MARKER, FORMAT_VERSION_V6, HEADER_FLAG_CHUNKED_SHA256, HEADER_LEN, MAGIC,
    ROOT_DOMAIN, SECTION_LEN,
};

pub const AUX_SCHEMA_STAR_CATALOG_V1: u16 = 1;
pub const STAR_PAYLOAD_MAGIC: [u8; 8] = *b"OCTSTR1\0";
pub const STAR_PAYLOAD_VERSION: u16 = 1;
pub const STAR_PAYLOAD_HEADER_LEN: usize = 128;

pub const STAR_FLAG_HAS_RV: u8 = 1 << 0;
pub const STAR_FLAG_HAS_NAME: u8 = 1 << 1;
pub const STAR_CATALOG_SHIFT: u8 = 2;
pub const STAR_CATALOG_MASK: u8 = 0b11 << 2;
pub const STAR_CATALOG_OTHER: u8 = 0;
pub const STAR_CATALOG_HIPPARCOS: u8 = 1 << 2;
pub const STAR_CATALOG_GAIA: u8 = 2 << 2;

pub const JD_J2000_SPLIT_DAY: i32 = 0;
pub const JD_J2000_SPLIT_SEC: f64 = 43_200.0;
pub const HIP_1991_25_DAY: i32 = -3_196;
pub const HIP_1991_25_SEC: f64 = 48_600.0;
pub const GAIA_2016_DAY: i32 = 5_844;
pub const GAIA_2016_SEC: f64 = 43_200.0;
pub const GAIA_2017_5_DAY: i32 = 6_392;
pub const GAIA_2017_5_SEC: f64 = 32_400.0;

pub const BANK_OFFSET: usize = HEADER_LEN + SECTION_LEN;
pub const STAR_BANK_HEADER_LEN: usize = AUX_BANK_HEADER_LEN;
pub const PAYLOAD_OFFSET: usize = BANK_OFFSET + STAR_BANK_HEADER_LEN;
pub const SECTION_OFFSET: usize = HEADER_LEN;

const COLUMN_SIZES: [usize; 13] = [8, 8, 8, 8, 8, 8, 8, 4, 8, 1, 4, 2, 2];

pub fn align(value: usize, alignment: usize) -> usize {
    value.div_ceil(alignment) * alignment
}

pub fn w16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

pub fn w32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

pub fn wi32(bytes: &mut [u8], offset: usize, value: i32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

pub fn w64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

pub fn wf64(bytes: &mut [u8], offset: usize, value: f64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

pub fn r16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes(bytes[offset..offset + 2].try_into().expect("u16"))
}

pub fn r32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().expect("u32"))
}

pub fn ri32(bytes: &[u8], offset: usize) -> i32 {
    i32::from_le_bytes(bytes[offset..offset + 4].try_into().expect("i32"))
}

pub fn r64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().expect("u64"))
}

pub fn rf64(bytes: &[u8], offset: usize) -> f64 {
    f64::from_le_bytes(bytes[offset..offset + 8].try_into().expect("f64"))
}

/// Payload-relative SoA layout for `n` entries.
#[derive(Clone, Debug)]
pub struct Layout {
    pub starts: [usize; 13],
    pub astrometry_len: usize,
    pub name_pool_off: usize,
}

impl Layout {
    pub fn column_offset(&self, column: usize) -> usize {
        PAYLOAD_OFFSET + self.starts[column]
    }

    pub fn name_pool_offset(&self) -> usize {
        PAYLOAD_OFFSET + self.name_pool_off
    }
}

pub fn layout(n: usize) -> Layout {
    let mut starts = [0_usize; 13];
    let mut cursor = STAR_PAYLOAD_HEADER_LEN;
    for index in 0..12 {
        starts[index] = cursor;
        cursor = align(cursor + COLUMN_SIZES[index] * n, 8);
    }
    starts[12] = cursor;
    let end = cursor + COLUMN_SIZES[12] * n;
    let astrometry_len = align(end, 64) - STAR_PAYLOAD_HEADER_LEN;
    Layout {
        starts,
        astrometry_len,
        name_pool_off: STAR_PAYLOAD_HEADER_LEN + astrometry_len,
    }
}

/// A synthetic star catalog record before serialization.
#[derive(Clone, Debug)]
pub struct StarSpec {
    pub source_id: u64,
    pub ra_rad: f64,
    pub dec_rad: f64,
    pub pm_ra_cosdec_rad_per_year: f64,
    pub pm_dec_rad_per_year: f64,
    pub parallax_arcsec: f64,
    pub radial_velocity_km_per_s: f64,
    pub epoch_day: i32,
    pub epoch_sec: f64,
    pub flags: u8,
    pub name: String,
}

impl StarSpec {
    pub fn new(source_id: u64, ra_rad: f64, dec_rad: f64) -> Self {
        Self {
            source_id,
            ra_rad,
            dec_rad,
            pm_ra_cosdec_rad_per_year: 0.0,
            pm_dec_rad_per_year: 0.0,
            parallax_arcsec: 0.0,
            radial_velocity_km_per_s: 0.0,
            epoch_day: JD_J2000_SPLIT_DAY,
            epoch_sec: JD_J2000_SPLIT_SEC,
            flags: STAR_CATALOG_OTHER,
            name: String::new(),
        }
    }

    pub fn with_motion(mut self, pm_ra: f64, pm_dec: f64) -> Self {
        self.pm_ra_cosdec_rad_per_year = pm_ra;
        self.pm_dec_rad_per_year = pm_dec;
        self
    }

    pub fn with_parallax(mut self, parallax_arcsec: f64) -> Self {
        self.parallax_arcsec = parallax_arcsec;
        self
    }

    pub fn with_rv(mut self, rv: f64) -> Self {
        self.radial_velocity_km_per_s = rv;
        self.flags |= STAR_FLAG_HAS_RV;
        self
    }

    pub fn with_epoch(mut self, day: i32, sec: f64) -> Self {
        self.epoch_day = day;
        self.epoch_sec = sec;
        self
    }

    pub fn with_flags(mut self, flags: u8) -> Self {
        self.flags = flags;
        self
    }

    pub fn with_name(mut self, name: &str) -> Self {
        self.name = name.to_owned();
        self.flags |= STAR_FLAG_HAS_NAME;
        self
    }
}

fn epoch_bounds(records: &[StarSpec]) -> ((i32, f64), (i32, f64)) {
    if records.is_empty() {
        return (
            (JD_J2000_SPLIT_DAY, JD_J2000_SPLIT_SEC),
            (JD_J2000_SPLIT_DAY, JD_J2000_SPLIT_SEC),
        );
    }
    let mut min = (records[0].epoch_day, records[0].epoch_sec);
    let mut max = min;
    for record in records.iter().skip(1) {
        let value = (record.epoch_day, record.epoch_sec);
        if value.0 < min.0 || (value.0 == min.0 && value.1 < min.1) {
            min = value;
        }
        if value.0 > max.0 || (value.0 == max.0 && value.1 > max.1) {
            max = value;
        }
    }
    (min, max)
}

/// Builds a complete `OCTSTR1` payload from synthetic records.
pub fn build_star_payload(records: &[StarSpec]) -> Vec<u8> {
    let n = records.len();
    let l = layout(n);

    let mut pool = Vec::new();
    let mut name_offsets = Vec::with_capacity(n);
    let mut name_lengths = Vec::with_capacity(n);
    let mut any_name = false;
    for record in records {
        if record.flags & STAR_FLAG_HAS_NAME != 0 {
            any_name = true;
            name_offsets.push(u32::try_from(pool.len()).expect("pool offset"));
            name_lengths.push(u16::try_from(record.name.len()).expect("name length"));
            pool.extend_from_slice(record.name.as_bytes());
        } else {
            name_offsets.push(0);
            name_lengths.push(0);
        }
    }

    let data_len = if any_name {
        l.name_pool_off + pool.len()
    } else {
        STAR_PAYLOAD_HEADER_LEN + l.astrometry_len
    };
    let mut data = vec![0_u8; data_len];

    data[..8].copy_from_slice(&STAR_PAYLOAD_MAGIC);
    w16(&mut data, 8, STAR_PAYLOAD_VERSION);
    w16(&mut data, 10, STAR_PAYLOAD_HEADER_LEN as u16);
    w32(&mut data, 12, 0);
    w16(&mut data, 16, 1);
    w16(&mut data, 18, 1);
    w16(&mut data, 20, 1);
    w16(&mut data, 22, 1);
    w32(&mut data, 24, u32::try_from(n).expect("entry count"));
    w32(&mut data, 28, 0);
    w64(&mut data, 32, STAR_PAYLOAD_HEADER_LEN as u64);
    w64(&mut data, 40, l.astrometry_len as u64);
    if any_name {
        w64(&mut data, 48, l.name_pool_off as u64);
        w64(&mut data, 56, pool.len() as u64);
    } else {
        w64(&mut data, 48, 0);
        w64(&mut data, 56, 0);
    }
    let ((min_day, min_sec), (max_day, max_sec)) = epoch_bounds(records);
    wi32(&mut data, 64, min_day);
    wi32(&mut data, 68, max_day);
    wf64(&mut data, 72, min_sec);
    wf64(&mut data, 80, max_sec);

    for (index, record) in records.iter().enumerate() {
        let at = |column: usize, size: usize| l.starts[column] + index * size;
        w64(&mut data, at(0, 8), record.source_id);
        wf64(&mut data, at(1, 8), record.ra_rad);
        wf64(&mut data, at(2, 8), record.dec_rad);
        wf64(&mut data, at(3, 8), record.pm_ra_cosdec_rad_per_year);
        wf64(&mut data, at(4, 8), record.pm_dec_rad_per_year);
        wf64(&mut data, at(5, 8), record.parallax_arcsec);
        wf64(&mut data, at(6, 8), record.radial_velocity_km_per_s);
        wi32(&mut data, at(7, 4), record.epoch_day);
        wf64(&mut data, at(8, 8), record.epoch_sec);
        data[at(9, 1)] = record.flags;
        w32(&mut data, at(10, 4), name_offsets[index]);
        w16(&mut data, at(11, 2), name_lengths[index]);
        w16(&mut data, at(12, 2), 0);
    }

    if any_name {
        data[l.name_pool_off..l.name_pool_off + pool.len()].copy_from_slice(&pool);
    }
    data
}

pub fn build_aux_bank(payload: &[u8]) -> Vec<u8> {
    let data_off = STAR_BANK_HEADER_LEN;
    let mut out = vec![0_u8; data_off + payload.len()];
    out[data_off..].copy_from_slice(payload);
    let bank_len = align(out.len(), 64);
    out.resize(bank_len, 0);

    out[..8].copy_from_slice(&AUX_BANK_MAGIC);
    w16(&mut out, 8, AUX_BANK_VERSION);
    w16(&mut out, 10, STAR_BANK_HEADER_LEN as u16);
    w16(&mut out, 12, BankKind::AuxTable.id() as u16);
    w16(&mut out, 14, AUX_KIND_STAR_CATALOG);
    w16(&mut out, 16, AUX_SCHEMA_STAR_CATALOG_V1);
    w16(&mut out, 18, 0);
    let row_count = if payload.len() >= STAR_PAYLOAD_HEADER_LEN {
        r32(payload, 24)
    } else {
        0
    };
    w32(&mut out, 20, row_count);
    w64(&mut out, 24, bank_len as u64);
    w64(&mut out, 32, data_off as u64);
    w64(&mut out, 40, payload.len() as u64);
    w64(&mut out, 48, 0);
    w64(&mut out, 56, 0);
    w64(&mut out, 64, 0);
    w64(&mut out, 72, 0);
    w64(&mut out, 80, 0);
    out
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

pub fn reseal(bytes: &mut Vec<u8>) {
    if bytes.len() < HEADER_LEN {
        return;
    }
    let Ok(chunk_table_offset) = usize::try_from(r64(bytes, 120)) else {
        return;
    };
    if chunk_table_offset < HEADER_LEN || chunk_table_offset > bytes.len() {
        return;
    }
    seal_v6(bytes, chunk_table_offset);
}

/// Builds a complete v6 container with one star catalog service section.
pub fn build_container(records: &[StarSpec]) -> Vec<u8> {
    let payload = build_star_payload(records);
    let bank = build_aux_bank(&payload);
    let min_day = ri32(&payload, 64);
    let max_day = ri32(&payload, 68);
    let min_sec = rf64(&payload, 72);
    let max_sec = rf64(&payload, 80);
    let jd = |day: i32, sec: f64| 2_451_544.5 + f64::from(day) + sec / 86_400.0;
    let validity = (jd(min_day, min_sec), jd(max_day, max_sec));
    let row_count = r32(&payload, 24);
    let bank_len = bank.len();
    let chunk_table_offset = align(BANK_OFFSET + bank_len, 64);
    let mut bytes = vec![0_u8; chunk_table_offset];

    bytes[..8].copy_from_slice(&MAGIC);
    w16(&mut bytes, 8, FORMAT_VERSION_V6);
    w16(&mut bytes, 10, HEADER_LEN as u16);
    w32(&mut bytes, 12, ENDIANNESS_MARKER);
    w32(&mut bytes, 16, HEADER_FLAG_CHUNKED_SHA256);
    w16(&mut bytes, 20, 1);
    w64(&mut bytes, 32, HEADER_LEN as u64);
    w64(&mut bytes, 40, SECTION_LEN as u64);
    w32(&mut bytes, 48, 1);

    let section = SECTION_OFFSET;
    w16(&mut bytes, section + 8, TermSchema::UniversalV6.id());
    bytes[section + 10] = BankKind::AuxTable.id();
    wf64(&mut bytes, section + 16, validity.0);
    wf64(&mut bytes, section + 24, validity.1);
    w64(&mut bytes, section + 32, BANK_OFFSET as u64);
    w64(&mut bytes, section + 40, bank_len as u64);
    w64(&mut bytes, section + 48, u64::from(row_count));
    w32(&mut bytes, section + 64, 5);
    w16(&mut bytes, section + 68, AUX_KIND_STAR_CATALOG);

    bytes[BANK_OFFSET..BANK_OFFSET + bank_len].copy_from_slice(&bank);
    seal_v6(&mut bytes, chunk_table_offset);
    bytes
}

pub fn cohort_sample() -> Vec<StarSpec> {
    vec![
        StarSpec::new(32_349, 1.767_818_535_9, -0.291_699_374_8)
            .with_motion(-2.647_131_180_226_177_3e-6, -5.929_610_689_546_401e-6)
            .with_parallax(0.379_21)
            .with_epoch(HIP_1991_25_DAY, HIP_1991_25_SEC)
            .with_flags(STAR_CATALOG_HIPPARCOS)
            .with_name("HIP 32349"),
        StarSpec::new(91_262, 4.873_554_572_8, 0.676_890_926_2)
            .with_motion(9.741_846_108_215_017e-7, 1.387_682_199_439_825e-6)
            .with_parallax(0.130_23)
            .with_epoch(HIP_1991_25_DAY, HIP_1991_25_SEC)
            .with_flags(STAR_CATALOG_HIPPARCOS)
            .with_name("HIP 91262"),
        StarSpec::new(
            1_000_000,
            core::f64::consts::TAU - 1.0e-6,
            -core::f64::consts::FRAC_PI_2 + 1.0e-6,
        )
        .with_epoch(JD_J2000_SPLIT_DAY, JD_J2000_SPLIT_SEC)
        .with_flags(STAR_CATALOG_OTHER),
        StarSpec::new(
            2_947_050_466_531_873_024,
            1.767_785_103_575_835_8,
            -0.291_835_326_582_916_8,
        )
        .with_motion(-2.237_756_958_776_532e-6, -4.433_716_238_562_344e-6)
        .with_parallax(0.374_489_588_528_761)
        .with_epoch(GAIA_2016_DAY, GAIA_2016_SEC)
        .with_flags(STAR_CATALOG_GAIA)
        .with_rv(12.5),
    ]
}
