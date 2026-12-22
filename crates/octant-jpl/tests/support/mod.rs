//! Test-only builder for valid numerical v6 containers.

#![allow(dead_code)]
#![allow(
    clippy::needless_range_loop,
    clippy::too_many_arguments,
    clippy::type_complexity
)]

use octant_data::ids::{BankKind, NumericEncoding, TermSchema, TimeUnit};
use octant_data::{
    CHUNK_SIZE, ENDIANNESS_MARKER, FORMAT_VERSION_V6, HEADER_FLAG_CHUNKED_SHA256, HEADER_LEN,
    MAGIC, NUMERIC_BANK_HEADER_LEN, NUMERIC_BANK_MAGIC, NUMERIC_BANK_VERSION,
    NUMERIC_DESCRIPTOR_LEN, NUMERIC_FLAG_DERIVED_VELOCITY, NUMERIC_FLAG_HAS_BLOCK_INDEX,
    NUMERIC_FLAG_NORMALIZED_KM, NUMERIC_FLAG_STORED_VELOCITY, NUMERIC_FLAG_UNIFORM_GRID,
    NUMERIC_FLAG_VELOCITY_ONLY, ROOT_DOMAIN, SECTION_LEN,
};

pub const JD_J2000: f64 = 2_451_545.0;

pub fn jd_from_et(et: f64) -> f64 {
    JD_J2000 + et / 86_400.0
}

pub fn et_from_jd(jd: f64) -> f64 {
    (jd - JD_J2000) * 86_400.0
}

pub fn align(value: usize, alignment: usize) -> usize {
    value.div_ceil(alignment) * alignment
}

fn chunk_digests_v6(bytes: &[u8], chunk_table_offset: usize) -> Vec<[u8; 32]> {
    let mut digests = Vec::new();
    let mut start = HEADER_LEN;
    while start < chunk_table_offset {
        let end = (start + CHUNK_SIZE).min(chunk_table_offset);
        digests.push(octant_data::sha256(&bytes[start..end]));
        start = end;
    }
    digests
}

fn root_digest_v6(hashed_len: u64, digests: &[[u8; 32]]) -> [u8; 32] {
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
    let digests = chunk_digests_v6(bytes, chunk_table_offset);
    let total_len = (chunk_table_offset + digests.len() * 32).div_ceil(64) * 64;
    bytes.resize(total_len, 0);
    for (index, digest) in digests.iter().enumerate() {
        let base = chunk_table_offset + index * 32;
        bytes[base..base + 32].copy_from_slice(digest);
    }
    let root = root_digest_v6(hashed_len, &digests);
    bytes[56..88].copy_from_slice(&root);
    w64(bytes, 24, total_len as u64);
    w64(bytes, 120, chunk_table_offset as u64);
    let flags = u32::from_le_bytes(bytes[16..20].try_into().expect("flags"));
    w32(bytes, 16, flags | HEADER_FLAG_CHUNKED_SHA256);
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
pub fn rf64(bytes: &[u8], offset: usize) -> f64 {
    f64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap())
}

#[derive(Clone, Copy)]
pub struct BankFields {
    pub encoding: NumericEncoding,
    pub flags: u32,
    pub target: i32,
    pub center: i32,
    pub priority: u32,
    pub record_count: u64,
    pub data_off: u64,
    pub data_len: u64,
    pub grid_init: f64,
    pub grid_step: f64,
    pub grid_inv: f64,
    pub pos_coeffs: u16,
    pub vel_coeffs: u16,
    pub component_count: u16,
    pub degree_or_window: u16,
    pub record_stride: u32,
    pub descriptor_stride: u32,
    pub descriptor_off: u64,
    pub time_tags_off: u64,
    pub index_off: u64,
    pub index_len: u64,
    pub aux_off: u64,
    pub gm: f64,
    pub dscale: f64,
    pub tscale: f64,
}

impl BankFields {
    pub fn new(encoding: NumericEncoding, flags: u32, target: i32, center: i32) -> Self {
        Self {
            encoding,
            flags,
            target,
            center,
            priority: 0,
            record_count: 0,
            data_off: 0,
            data_len: 0,
            grid_init: 0.0,
            grid_step: 0.0,
            grid_inv: 0.0,
            pos_coeffs: 0,
            vel_coeffs: 0,
            component_count: 0,
            degree_or_window: 0,
            record_stride: 0,
            descriptor_stride: 0,
            descriptor_off: 0,
            time_tags_off: 0,
            index_off: 0,
            index_len: 0,
            aux_off: 0,
            gm: 0.0,
            dscale: 1.0,
            tscale: 1.0,
        }
    }
}

pub struct BankBuilder {
    pub bytes: Vec<u8>,
}

impl BankBuilder {
    pub fn new(fields: &BankFields) -> Self {
        let mut bytes = vec![0_u8; NUMERIC_BANK_HEADER_LEN];
        bytes[..8].copy_from_slice(&NUMERIC_BANK_MAGIC);
        w16(&mut bytes, 8, NUMERIC_BANK_VERSION);
        w16(&mut bytes, 10, NUMERIC_BANK_HEADER_LEN as u16);
        w16(&mut bytes, 12, 2);
        w16(&mut bytes, 14, fields.encoding.id());
        w32(&mut bytes, 16, fields.flags);
        wi32(&mut bytes, 20, fields.target);
        wi32(&mut bytes, 24, fields.center);
        w32(&mut bytes, 28, fields.priority);
        w64(&mut bytes, 40, fields.record_count);
        w64(&mut bytes, 48, fields.data_off);
        w64(&mut bytes, 56, fields.data_len);
        wf64(&mut bytes, 64, fields.grid_init);
        wf64(&mut bytes, 72, fields.grid_step);
        wf64(&mut bytes, 80, fields.grid_inv);
        w16(&mut bytes, 88, fields.pos_coeffs);
        w16(&mut bytes, 90, fields.vel_coeffs);
        w16(&mut bytes, 92, fields.component_count);
        w16(&mut bytes, 94, fields.degree_or_window);
        w32(&mut bytes, 96, fields.record_stride);
        w32(&mut bytes, 100, fields.descriptor_stride);
        w64(&mut bytes, 104, fields.descriptor_off);
        w64(&mut bytes, 112, fields.time_tags_off);
        w64(&mut bytes, 120, fields.index_off);
        w64(&mut bytes, 128, fields.index_len);
        w64(&mut bytes, 136, fields.aux_off);
        wf64(&mut bytes, 144, fields.gm);
        wf64(&mut bytes, 152, fields.dscale);
        wf64(&mut bytes, 160, fields.tscale);
        Self { bytes }
    }

    pub fn resize(&mut self, len: usize) {
        if self.bytes.len() < len {
            self.bytes.resize(len, 0);
        }
    }

    pub fn set_f64(&mut self, offset: usize, value: f64) {
        self.resize(offset + 8);
        wf64(&mut self.bytes, offset, value);
    }

    pub fn set_u64(&mut self, offset: usize, value: u64) {
        self.resize(offset + 8);
        w64(&mut self.bytes, offset, value);
    }

    pub fn set_u32(&mut self, offset: usize, value: u32) {
        self.resize(offset + 4);
        w32(&mut self.bytes, offset, value);
    }

    pub fn set_u16(&mut self, offset: usize, value: u16) {
        self.resize(offset + 2);
        w16(&mut self.bytes, offset, value);
    }

    pub fn set_slice(&mut self, offset: usize, values: &[f64]) {
        self.resize(offset + values.len() * 8);
        for (index, value) in values.iter().enumerate() {
            wf64(&mut self.bytes, offset + index * 8, *value);
        }
    }

    pub fn finish(mut self) -> Vec<u8> {
        while self.bytes.len() % 64 != 0 {
            self.bytes.push(0);
        }
        let len = self.bytes.len() as u64;
        w64(&mut self.bytes, 32, len);
        self.bytes
    }
}

#[derive(Clone)]
pub struct SectionSpec {
    pub body_id: u16,
    pub target: i32,
    pub center: i32,
    pub series_id: u32,
    pub priority: u32,
    pub preferred: bool,
    pub start_jd: f64,
    pub end_jd: f64,
    pub encoding: NumericEncoding,
    pub record_count: u64,
    pub bank: Vec<u8>,
    pub frame_scheme: u8,
    pub frame_id: i32,
}

impl SectionSpec {
    pub fn new(
        target: i32,
        center: i32,
        series_id: u32,
        start_jd: f64,
        end_jd: f64,
        encoding: NumericEncoding,
        record_count: u64,
        bank: Vec<u8>,
    ) -> Self {
        let bucket = &bank[..];
        let priority = u32::from_le_bytes(bucket[28..32].try_into().unwrap());
        Self {
            body_id: 0,
            target,
            center,
            series_id,
            priority,
            preferred: false,
            start_jd,
            end_jd,
            encoding,
            record_count,
            bank,
            frame_scheme: 0,
            frame_id: 5,
        }
    }
}

pub fn assemble(sections: &mut [SectionSpec]) -> Vec<u8> {
    sections.sort_by_key(|section| {
        (
            section.body_id,
            section.target,
            section.center,
            section.frame_scheme,
            section.frame_id,
            1_u8,
            section.series_id,
            0_u8,
        )
    });
    let count = sections.len();
    let table_len = count * SECTION_LEN;
    let mut bytes = vec![0_u8; HEADER_LEN + table_len];
    let mut cursor = align(HEADER_LEN + table_len, 64);
    let mut offsets = Vec::with_capacity(count);
    for section in sections.iter() {
        cursor = align(cursor, 64);
        offsets.push(cursor);
        cursor += section.bank.len();
    }
    let content_len = align(cursor, 64);
    bytes.resize(content_len, 0);

    bytes[..8].copy_from_slice(&MAGIC);
    w16(&mut bytes, 8, FORMAT_VERSION_V6);
    w16(&mut bytes, 10, HEADER_LEN as u16);
    w32(&mut bytes, 12, ENDIANNESS_MARKER);
    w16(&mut bytes, 20, 12);
    w64(&mut bytes, 24, content_len as u64);
    w64(&mut bytes, 32, HEADER_LEN as u64);
    w64(&mut bytes, 40, table_len as u64);
    w32(&mut bytes, 48, count as u32);

    for (index, section) in sections.iter().enumerate() {
        let base = HEADER_LEN + index * SECTION_LEN;
        w16(&mut bytes, base, section.body_id);
        bytes[base + 2] = section.frame_scheme;
        bytes[base + 3] = 1; // XYZ
        w16(&mut bytes, base + 4, 3); // KmRad
        bytes[base + 6] = 1; // TDB
        bytes[base + 7] = section.encoding.series_kind().id();
        w16(&mut bytes, base + 8, TermSchema::UniversalV6.id());
        bytes[base + 10] = BankKind::Numerical.id();
        bytes[base + 11] = 1;
        wi32(&mut bytes, base + 12, section.frame_id);
        wf64(&mut bytes, base + 16, section.start_jd);
        wf64(&mut bytes, base + 24, section.end_jd);
        w64(&mut bytes, base + 32, offsets[index] as u64);
        w64(&mut bytes, base + 40, section.bank.len() as u64);
        w64(&mut bytes, base + 48, section.record_count);
        wi32(&mut bytes, base + 56, section.target);
        wi32(&mut bytes, base + 60, section.center);
        w32(&mut bytes, base + 64, section.series_id);
        w16(&mut bytes, base + 68, section.encoding.id());
        bytes[base + 71] = TimeUnit::TdbSecond.id();
        let mut flags = 0_u32;
        if section.body_id != 0 {
            flags |= 1;
        }
        if section.preferred {
            flags |= 2;
        }
        w32(&mut bytes, base + 72, flags);
        bytes[base + 100] = 0;
        if section.encoding == NumericEncoding::Elements {
            // marker only
            let _ = &section.bank;
        }
        bytes[offsets[index]..offsets[index] + section.bank.len()].copy_from_slice(&section.bank);
    }
    seal_v6(&mut bytes, content_len);
    bytes
}

// --------------------------------------------------------------- bank builders

pub fn enc1_bank(
    target: i32,
    center: i32,
    priority: u32,
    init: f64,
    step: f64,
    stored: bool,
    records: &[([Vec<f64>; 3], Option<[Vec<f64>; 3]>)],
) -> Vec<u8> {
    let kp = records[0].0[0].len();
    assert!(kp > 0 && kp <= 64);
    assert!(
        records
            .iter()
            .all(|record| record.0.iter().all(|c| c.len() == kp))
    );
    let payload = 3 * kp * 8 * if stored { 2 } else { 1 };
    let stride = align(payload, 64);
    let mut fields = BankFields::new(
        NumericEncoding::ChebUniformFixed,
        NUMERIC_FLAG_UNIFORM_GRID
            | if stored {
                NUMERIC_FLAG_STORED_VELOCITY
            } else {
                NUMERIC_FLAG_DERIVED_VELOCITY
            },
        target,
        center,
    );
    fields.priority = priority;
    fields.record_count = records.len() as u64;
    fields.data_off = 256;
    fields.data_len = (records.len() * stride) as u64;
    fields.grid_init = init;
    fields.grid_step = step;
    fields.grid_inv = 1.0 / step;
    fields.pos_coeffs = kp as u16;
    fields.vel_coeffs = if stored { kp as u16 } else { 0 };
    fields.component_count = 3;
    fields.degree_or_window = (kp - 1) as u16;
    fields.record_stride = stride as u32;
    let mut builder = BankBuilder::new(&fields);
    builder.resize(256 + records.len() * stride);
    for (index, (position, velocity)) in records.iter().enumerate() {
        let base = 256 + index * stride;
        for component in 0..3 {
            for k in 0..kp {
                builder.set_f64(base + (component * kp + k) * 8, position[component][k]);
            }
        }
        if stored {
            let velocity = velocity.as_ref().expect("stored velocity");
            let vel_base = 3 * kp * 8;
            for component in 0..3 {
                for k in 0..kp {
                    builder.set_f64(
                        base + vel_base + (component * kp + k) * 8,
                        velocity[component][k],
                    );
                }
            }
        }
    }
    builder.finish()
}

pub struct TableRecord {
    pub mid: f64,
    pub radius: f64,
    pub position: [Vec<f64>; 3],
    pub velocity: Option<[Vec<f64>; 3]>,
}

pub fn enc2_bank(
    target: i32,
    center: i32,
    priority: u32,
    records: &[TableRecord],
    use_index: bool,
) -> Vec<u8> {
    let n = records.len();
    let kp = records[0].position[0].len();
    let stored = records[0].velocity.is_some();
    let stride = align(3 * 2 * kp * 8, 64);
    let data_off = align(256 + n * NUMERIC_DESCRIPTOR_LEN, 64);
    let data_len = n * stride;
    let mut flags = 0_u32;
    if use_index {
        flags |= NUMERIC_FLAG_HAS_BLOCK_INDEX;
    }
    let mut fields = BankFields::new(NumericEncoding::ChebTable, flags, target, center);
    fields.priority = priority;
    fields.record_count = n as u64;
    // octant-data requires data_off/data_len to be zero for descriptor banks.
    fields.data_off = 0;
    fields.data_len = 0;
    fields.pos_coeffs = kp as u16;
    fields.vel_coeffs = if stored { kp as u16 } else { 0 };
    fields.component_count = 6;
    fields.degree_or_window = (kp - 1) as u16;
    fields.record_stride = 0;
    fields.descriptor_stride = NUMERIC_DESCRIPTOR_LEN as u32;
    fields.descriptor_off = 256;
    let index_off = align(data_off + data_len, 8);
    if use_index {
        let blocks = n.div_ceil(64);
        fields.index_off = index_off as u64;
        fields.index_len = (blocks * 8) as u64;
    }
    let mut builder = BankBuilder::new(&fields);
    for (index, record) in records.iter().enumerate() {
        let desc = 256 + index * NUMERIC_DESCRIPTOR_LEN;
        let coeff_off = data_off + index * stride;
        builder.set_f64(desc, record.mid);
        builder.set_f64(desc + 8, record.radius);
        builder.set_u64(desc + 16, coeff_off as u64);
        builder.set_u16(desc + 24, kp as u16);
        builder.set_u16(desc + 26, if stored { kp as u16 } else { 0 });
        builder.resize(desc + 32);
        builder.bytes[desc + 28] = u8::from(stored);
        for component in 0..3 {
            for k in 0..kp {
                builder.set_f64(
                    coeff_off + (component * kp + k) * 8,
                    record.position[component][k],
                );
            }
        }
        if let Some(velocity) = &record.velocity {
            let vel_base = 3 * kp * 8;
            for component in 0..3 {
                for k in 0..kp {
                    builder.set_f64(
                        coeff_off + vel_base + (component * kp + k) * 8,
                        velocity[component][k],
                    );
                }
            }
        }
    }
    if use_index {
        let blocks = n.div_ceil(64);
        for block in 0..blocks {
            let last = ((block + 1) * 64).min(n) - 1;
            let end = records[last].mid + records[last].radius;
            builder.set_f64(index_off + block * 8, end);
        }
    }
    builder.resize(index_off + fields.index_len as usize);
    builder.finish()
}

pub fn enc3_bank(
    target: i32,
    center: i32,
    priority: u32,
    init: f64,
    step: f64,
    dscale: f64,
    tscale: f64,
    normalized: bool,
    records: &[[Vec<f64>; 3]],
) -> Vec<u8> {
    let k = records[0][0].len() - 1;
    let per_component = k + 1;
    let stride = align(3 * per_component * 8, 64);
    let mut flags = NUMERIC_FLAG_UNIFORM_GRID | NUMERIC_FLAG_VELOCITY_ONLY;
    if normalized {
        flags |= NUMERIC_FLAG_NORMALIZED_KM;
    }
    let mut fields = BankFields::new(NumericEncoding::ChebVelocity, flags, target, center);
    fields.priority = priority;
    fields.record_count = records.len() as u64;
    fields.data_off = 256;
    fields.data_len = (records.len() * stride) as u64;
    fields.grid_init = init;
    fields.grid_step = step;
    fields.grid_inv = 1.0 / step;
    fields.pos_coeffs = k as u16;
    fields.component_count = 3;
    fields.degree_or_window = (k - 1) as u16;
    fields.record_stride = stride as u32;
    fields.dscale = dscale;
    fields.tscale = tscale;
    let mut builder = BankBuilder::new(&fields);
    builder.resize(256 + records.len() * stride);
    for (index, record) in records.iter().enumerate() {
        let base = 256 + index * stride;
        for component in 0..3 {
            for slot in 0..per_component {
                builder.set_f64(
                    base + (component * per_component + slot) * 8,
                    record[component][slot],
                );
            }
        }
    }
    builder.finish()
}

#[allow(clippy::too_many_arguments)]
pub fn tabular_bank(
    target: i32,
    center: i32,
    priority: u32,
    flags: u32,
    degree_or_window: u16,
    uniform: bool,
    init: f64,
    step: f64,
    tags: Option<&[f64]>,
    planes: &[Vec<f64>],
) -> Vec<u8> {
    let components = planes.len();
    let n = planes[0].len();
    assert!(planes.iter().all(|plane| plane.len() == n));
    let plane_size = align(n * 8, 64);
    let data_off = 256;
    let data_len = plane_size * components;
    let time_tags_off = data_off + data_len;
    let mut all_flags = flags;
    if uniform {
        all_flags |= NUMERIC_FLAG_UNIFORM_GRID;
    }
    let mut fields = BankFields::new(NumericEncoding::Tabular, all_flags, target, center);
    fields.priority = priority;
    fields.record_count = n as u64;
    fields.data_off = data_off as u64;
    fields.data_len = data_len as u64;
    fields.component_count = components as u16;
    fields.degree_or_window = degree_or_window;
    if uniform {
        fields.grid_init = init;
        fields.grid_step = step;
        fields.grid_inv = 1.0 / step;
    } else {
        fields.time_tags_off = time_tags_off as u64;
    }
    let mut builder = BankBuilder::new(&fields);
    builder.resize(data_off + data_len);
    for (component, plane) in planes.iter().enumerate() {
        let base = data_off + component * plane_size;
        for (index, value) in plane.iter().enumerate() {
            builder.set_f64(base + index * 8, *value);
        }
    }
    if !uniform {
        let tags = tags.expect("nonuniform tags");
        assert_eq!(tags.len(), n);
        for (index, tag) in tags.iter().enumerate() {
            builder.set_f64(time_tags_off + index * 8, *tag);
        }
    }
    builder.finish()
}

pub fn mda_bank(
    target: i32,
    center: i32,
    priority: u32,
    maxdim: usize,
    records: &[(f64, [f64; 3], [f64; 3], Vec<f64>)],
    final_epochs: &[f64],
) -> Vec<u8> {
    let dlsize = 4 * maxdim + 11;
    let stride = align(dlsize * 8, 64);
    let n = final_epochs.len();
    let data_off = 256;
    let data_len = n * stride;
    let time_tags_off = data_off + data_len;
    let mut fields = BankFields::new(NumericEncoding::Mda, 0, target, center);
    fields.priority = priority;
    fields.record_count = n as u64;
    fields.data_off = data_off as u64;
    fields.data_len = data_len as u64;
    fields.component_count = 6;
    fields.degree_or_window = dlsize as u16;
    fields.record_stride = stride as u32;
    fields.time_tags_off = time_tags_off as u64;
    let mut builder = BankBuilder::new(&fields);
    builder.resize(data_off + data_len);
    for (index, (tl, refpos, refvel, dt)) in records.iter().enumerate() {
        let base = data_off + index * stride;
        builder.set_f64(base, *tl);
        for j in 1..=maxdim {
            // Unit step sizes are harmless for the linear test records.
            builder.set_f64(base + j * 8, 1.0);
        }
        let ref_base = maxdim + 1;
        builder.set_f64(base + ref_base * 8, refpos[0]);
        builder.set_f64(base + (ref_base + 1) * 8, refvel[0]);
        builder.set_f64(base + (ref_base + 2) * 8, refpos[1]);
        builder.set_f64(base + (ref_base + 3) * 8, refvel[1]);
        builder.set_f64(base + (ref_base + 4) * 8, refpos[2]);
        builder.set_f64(base + (ref_base + 5) * 8, refvel[2]);
        let dt_base = maxdim + 7;
        for component in 0..3 {
            for j in 1..=maxdim {
                let value = dt.get(component * maxdim + j - 1).copied().unwrap_or(0.0);
                builder.set_f64(base + (dt_base + component * maxdim + j - 1) * 8, value);
            }
        }
        let kqmax1_base = 4 * maxdim + 7;
        builder.set_f64(base + kqmax1_base * 8, 2.0);
        builder.set_f64(base + (kqmax1_base + 1) * 8, 1.0);
        builder.set_f64(base + (kqmax1_base + 2) * 8, 1.0);
        builder.set_f64(base + (kqmax1_base + 3) * 8, 1.0);
    }
    for (index, epoch) in final_epochs.iter().enumerate() {
        builder.set_f64(time_tags_off + index * 8, *epoch);
    }
    builder.finish()
}

#[allow(clippy::too_many_arguments)]
pub fn kepler_bank(
    target: i32,
    center: i32,
    priority: u32,
    gm: f64,
    uniform: bool,
    init: f64,
    step: f64,
    states: &[[f64; 6]],
    tags: Option<&[f64]>,
) -> Vec<u8> {
    let n = states.len();
    let plane_size = align(n * 8, 64);
    let data_off = 256;
    let data_len = plane_size * 6;
    let time_tags_off = data_off + data_len;
    let flags = if uniform {
        NUMERIC_FLAG_UNIFORM_GRID
    } else {
        0
    };
    let mut fields = BankFields::new(NumericEncoding::Kepler, flags, target, center);
    fields.priority = priority;
    fields.record_count = n as u64;
    fields.data_off = data_off as u64;
    fields.data_len = data_len as u64;
    fields.component_count = 6;
    fields.gm = gm;
    if uniform {
        fields.grid_init = init;
        fields.grid_step = step;
        fields.grid_inv = 1.0 / step;
    } else {
        fields.time_tags_off = time_tags_off as u64;
    }
    let mut builder = BankBuilder::new(&fields);
    builder.resize(data_off + data_len);
    for (index, state) in states.iter().enumerate() {
        for component in 0..6 {
            builder.set_f64(
                data_off + component * plane_size + index * 8,
                state[component],
            );
        }
    }
    if !uniform {
        let tags = tags.expect("tags");
        for (index, tag) in tags.iter().enumerate() {
            builder.set_f64(time_tags_off + index * 8, *tag);
        }
    }
    builder.finish()
}

pub fn elements_bank(target: i32, center: i32, priority: u32, params: &[f64]) -> Vec<u8> {
    let mut fields = BankFields::new(NumericEncoding::Elements, 0, target, center);
    fields.priority = priority;
    fields.record_count = 1;
    fields.component_count = params.len() as u16;
    // octant-data requires degree_or_window == 0 for elements banks.
    fields.degree_or_window = 0;
    fields.aux_off = 256;
    let mut builder = BankBuilder::new(&fields);
    builder.set_slice(256, params);
    builder.finish()
}

// ----------------------------------------------------------- sample coefficients

pub fn sample_cheb_record(kp: usize, base: f64) -> [Vec<f64>; 3] {
    let mut out = [Vec::new(), Vec::new(), Vec::new()];
    for component in 0..3 {
        for k in 0..kp {
            out[component].push(base + (component as f64 + 1.0) * (k as f64 + 1.0) * 0.25);
        }
    }
    out
}
