//! Structural tests for numerical `OCTNUM4` banks (encodings 1..7) and v4
//! numerical sections.

use std::panic::{AssertUnwindSafe, catch_unwind};

use octant_data::ids::{BankKind, NumericEncoding, SeriesKind, TermSchema, TimeUnit};
use octant_data::{
    CHUNK_SIZE, Container, DataError, ENDIANNESS_MARKER, EXTENSION_FLAG_CRITICAL, EXTENSION_MAGIC,
    EXTENSION_VERSION, FORMAT_VERSION_V6, HEADER_FLAG_CHUNKED_SHA256, HEADER_LEN, MAGIC,
    NUMERIC_BANK_HEADER_LEN, NUMERIC_BANK_MAGIC, NUMERIC_BANK_VERSION, NUMERIC_DESCRIPTOR_LEN,
    NUMERIC_FLAG_DERIVED_VELOCITY, NUMERIC_FLAG_HAS_BLOCK_INDEX, NUMERIC_FLAG_LAGRANGE,
    NUMERIC_FLAG_LAGRANGE18, NUMERIC_FLAG_NORMALIZED_KM, NUMERIC_FLAG_SPLIT_HERMITE,
    NUMERIC_FLAG_STORED_VELOCITY, NUMERIC_FLAG_UNIFORM_GRID, NUMERIC_FLAG_VELOCITY_ONLY,
    ROOT_DOMAIN, SECTION_LEN, TermView, Verify,
};

const SECTION_BASE: usize = HEADER_LEN;
const BANK_BASE: usize = HEADER_LEN + SECTION_LEN;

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

fn seal_v5(bytes: &mut Vec<u8>, chunk_table_offset: usize) {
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
    let flags = u32::from_le_bytes(bytes[16..20].try_into().expect("flags"));
    w32(bytes, 16, flags | HEADER_FLAG_CHUNKED_SHA256);
}

fn align(value: usize, alignment: usize) -> usize {
    value.div_ceil(alignment) * alignment
}
fn pad64(out: &mut Vec<u8>) {
    let target = align(out.len(), 64);
    out.resize(target, 0);
}

#[derive(Clone, Copy)]
struct BankFields {
    encoding: NumericEncoding,
    flags: u32,
    target: i32,
    center: i32,
    priority: u32,
    record_count: u64,
    data_off: u64,
    data_len: u64,
    grid_init: f64,
    grid_step: f64,
    grid_inv: f64,
    pos_coeffs: u16,
    vel_coeffs: u16,
    component_count: u16,
    degree_or_window: u16,
    record_stride: u32,
    descriptor_stride: u32,
    descriptor_off: u64,
    time_tags_off: u64,
    index_off: u64,
    index_len: u64,
    aux_off: u64,
    gm: f64,
    dscale: f64,
    tscale: f64,
}

fn defaults(encoding: NumericEncoding, flags: u32, target: i32, center: i32) -> BankFields {
    BankFields {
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
        dscale: 0.0,
        tscale: 0.0,
    }
}

fn write_bank(fields: &BankFields) -> Vec<u8> {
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
    w64(&mut bytes, 32, 0); // filled by caller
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
    bytes
}

fn container_from_bank(bank: &[u8], fields: &BankFields) -> Vec<u8> {
    let content_len = align(BANK_BASE + bank.len(), 64);
    let mut bytes = vec![0_u8; content_len];
    bytes[..8].copy_from_slice(&MAGIC);
    w16(&mut bytes, 8, FORMAT_VERSION_V6);
    w32(&mut bytes, 16, HEADER_FLAG_CHUNKED_SHA256);
    w16(&mut bytes, 10, HEADER_LEN as u16);
    w32(&mut bytes, 12, ENDIANNESS_MARKER);
    w16(&mut bytes, 20, 12);
    w64(&mut bytes, 24, content_len as u64);
    w64(&mut bytes, 32, HEADER_LEN as u64);
    w64(&mut bytes, 40, SECTION_LEN as u64);
    w32(&mut bytes, 48, 1);

    let base = SECTION_BASE;
    w16(&mut bytes, base, 0); // generic NAIF target body id
    bytes[base + 2] = 0; // Octant frame scheme
    bytes[base + 3] = 1; // XYZ
    w16(&mut bytes, base + 4, 3); // KmRad
    bytes[base + 6] = 1; // TDB
    bytes[base + 7] = fields.encoding.series_kind().id();
    w16(&mut bytes, base + 8, TermSchema::UniversalV6.id());
    bytes[base + 10] = BankKind::Numerical.id();
    bytes[base + 11] = 1;
    wi32(&mut bytes, base + 12, 5); // ICRF/J2000
    wf64(&mut bytes, base + 16, 2_451_545.0);
    wf64(&mut bytes, base + 24, 2_451_545.0 + 2_000_000.0 / 86_400.0);
    w64(&mut bytes, base + 32, BANK_BASE as u64);
    w64(&mut bytes, base + 40, bank.len() as u64);
    w64(&mut bytes, base + 48, fields.record_count);
    wi32(&mut bytes, base + 56, fields.target);
    wi32(&mut bytes, base + 60, fields.center);
    w16(&mut bytes, base + 68, fields.encoding.id());
    bytes[base + 71] = TimeUnit::TdbSecond.id();

    let mut bank = bank.to_vec();
    let bank_len = bank.len() as u64;
    w64(&mut bank, 32, bank_len);
    bytes[BANK_BASE..BANK_BASE + bank.len()].copy_from_slice(&bank);
    seal_v5(&mut bytes, content_len);
    bytes
}

fn parse_ok(bytes: &[u8]) -> Container<'_> {
    Container::parse(bytes, Verify::Payload).expect("valid numeric container")
}

fn build_enc1(stored: bool, target: i32, center: i32) -> Vec<u8> {
    let payload = 3 * 3 * 8 * if stored { 2 } else { 1 };
    build_enc1_with_stride(stored, target, center, align(payload, 64))
}

fn build_enc1_with_stride(stored: bool, target: i32, center: i32, stride: usize) -> Vec<u8> {
    let kp = 3_u16;
    let record_count = 2_usize;
    let payload = 3 * usize::from(kp) * 8 * if stored { 2 } else { 1 };
    assert!(stride >= payload && stride % 8 == 0);
    let mut bank = write_bank(&{
        let mut f = defaults(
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
        f.record_count = record_count as u64;
        f.data_off = 256;
        f.data_len = (record_count * stride) as u64;
        f.grid_init = 1000.0;
        f.grid_step = 100.0;
        f.grid_inv = 0.01;
        f.pos_coeffs = kp;
        f.vel_coeffs = if stored { kp } else { 0 };
        f.component_count = 3;
        f.record_stride = stride as u32;
        f.gm = 1.0;
        f
    });
    bank.resize(256 + record_count * stride, 0);
    for record in 0..record_count {
        let base = 256 + record * stride;
        for component in 0..3 {
            for k in 0..usize::from(kp) {
                let value = (record * 100 + component * 10 + k) as f64;
                wf64(
                    &mut bank,
                    base + (component * usize::from(kp) + k) * 8,
                    value,
                );
                if stored {
                    let vel_base = 3 * usize::from(kp) * 8;
                    wf64(
                        &mut bank,
                        base + vel_base + (component * usize::from(kp) + k) * 8,
                        value * 0.5,
                    );
                }
            }
        }
    }
    pad64(&mut bank);
    let fields = BankFields {
        flags: if stored {
            NUMERIC_FLAG_UNIFORM_GRID | NUMERIC_FLAG_STORED_VELOCITY
        } else {
            NUMERIC_FLAG_UNIFORM_GRID | NUMERIC_FLAG_DERIVED_VELOCITY
        },
        ..defaults(NumericEncoding::ChebUniformFixed, 0, target, center)
    };
    let _ = fields;
    let spec_flags = if stored {
        NUMERIC_FLAG_UNIFORM_GRID | NUMERIC_FLAG_STORED_VELOCITY
    } else {
        NUMERIC_FLAG_UNIFORM_GRID | NUMERIC_FLAG_DERIVED_VELOCITY
    };
    let full = BankFields {
        encoding: NumericEncoding::ChebUniformFixed,
        flags: spec_flags,
        target,
        center,
        priority: 0,
        record_count: record_count as u64,
        data_off: 256,
        data_len: (record_count * stride) as u64,
        grid_init: 1000.0,
        grid_step: 100.0,
        grid_inv: 0.01,
        pos_coeffs: kp,
        vel_coeffs: if stored { kp } else { 0 },
        component_count: 3,
        degree_or_window: 0,
        record_stride: stride as u32,
        descriptor_stride: 0,
        descriptor_off: 0,
        time_tags_off: 0,
        index_off: 0,
        index_len: 0,
        aux_off: 0,
        gm: 1.0,
        dscale: 0.0,
        tscale: 0.0,
    };
    container_from_bank(&bank, &full)
}

fn build_enc2(index: bool) -> Vec<u8> {
    let record_count = 2_usize;
    let pos_count = 3_usize;
    let desc_off = 256_usize;
    let desc_len = record_count * NUMERIC_DESCRIPTOR_LEN;
    let mut bank = vec![0_u8; desc_off + desc_len];
    let mut coeff_cursor = align(bank.len(), 64);
    let mut coeff_offsets = Vec::new();
    for i in 0..record_count {
        coeff_cursor = align(coeff_cursor, 64);
        bank.resize(coeff_cursor, 0);
        let stored = i == 1;
        let count = pos_count * if stored { 6 } else { 3 };
        coeff_offsets.push((coeff_cursor, stored));
        bank.resize(coeff_cursor + count * 8, 0);
        for j in 0..count {
            wf64(&mut bank, coeff_cursor + j * 8, (i * 10 + j) as f64);
        }
        coeff_cursor += count * 8;
    }
    pad64(&mut bank);
    let index_off = if index {
        let off = align(bank.len(), 64);
        bank.resize(off + 8, 0);
        wf64(&mut bank, off, 300.0);
        off
    } else {
        0
    };
    pad64(&mut bank);
    for (i, &(coeff_off, stored)) in coeff_offsets.iter().enumerate() {
        let base = desc_off + i * NUMERIC_DESCRIPTOR_LEN;
        let midpoint = if i == 0 { 0.0 } else { 200.0 };
        wf64(&mut bank, base, midpoint);
        wf64(&mut bank, base + 8, 100.0);
        w64(&mut bank, base + 16, coeff_off as u64);
        w16(&mut bank, base + 24, pos_count as u16);
        w16(
            &mut bank,
            base + 26,
            if stored { pos_count as u16 } else { 0 },
        );
        bank[base + 28] = u8::from(stored);
    }
    let flags = if index {
        NUMERIC_FLAG_HAS_BLOCK_INDEX
    } else {
        0
    };
    let full = BankFields {
        encoding: NumericEncoding::ChebTable,
        flags,
        target: 399,
        center: 0,
        priority: 7,
        record_count: record_count as u64,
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
        descriptor_stride: NUMERIC_DESCRIPTOR_LEN as u32,
        descriptor_off: desc_off as u64,
        time_tags_off: 0,
        index_off: index_off as u64,
        index_len: u64::from(index) * 8,
        aux_off: 0,
        gm: 0.0,
        dscale: 0.0,
        tscale: 0.0,
    };
    let bank_header = write_bank(&full);
    let mut full_bank = bank_header;
    full_bank.extend_from_slice(&bank[256..]);
    container_from_bank(&full_bank, &full)
}

fn build_enc3(normalized: bool) -> Vec<u8> {
    let payload = 3 * (3 + 1) * 8;
    build_enc3_with_stride(normalized, align(payload, 64))
}

fn build_enc3_with_stride(normalized: bool, stride: usize) -> Vec<u8> {
    let k = 3_usize;
    let record_count = 2_usize;
    let payload = 3 * (k + 1) * 8;
    assert!(stride >= payload && stride % 8 == 0);
    let mut bank = vec![0_u8; 256 + record_count * stride];
    for record in 0..record_count {
        let base = 256 + record * stride;
        for component in 0..3 {
            for j in 0..=k {
                let value = (record * 100 + component * 10 + j) as f64;
                wf64(&mut bank, base + (component * (k + 1) + j) * 8, value);
            }
        }
    }
    pad64(&mut bank);
    let full = BankFields {
        encoding: NumericEncoding::ChebVelocity,
        flags: NUMERIC_FLAG_UNIFORM_GRID
            | NUMERIC_FLAG_VELOCITY_ONLY
            | if normalized {
                NUMERIC_FLAG_NORMALIZED_KM
            } else {
                0
            },
        target: -82,
        center: 0,
        priority: 0,
        record_count: record_count as u64,
        data_off: 256,
        data_len: (record_count * stride) as u64,
        grid_init: 0.0,
        grid_step: 50.0,
        grid_inv: 0.02,
        pos_coeffs: k as u16,
        vel_coeffs: 0,
        component_count: 3,
        degree_or_window: 0,
        record_stride: stride as u32,
        descriptor_stride: 0,
        descriptor_off: 0,
        time_tags_off: 0,
        index_off: 0,
        index_len: 0,
        aux_off: 0,
        gm: 0.0,
        dscale: if normalized { 0.0 } else { 1.0 },
        tscale: if normalized { 0.0 } else { 1.0 },
    };
    let mut full_bank = write_bank(&full);
    full_bank.extend_from_slice(&bank[256..]);
    container_from_bank(&full_bank, &full)
}

fn build_tabular_variant(
    flags: u32,
    components: u16,
    degree: u16,
    record_count: usize,
    uniform: bool,
    with_index: bool,
) -> Vec<u8> {
    let mut bank = vec![0_u8; 256];
    let mut time_tags_off = 0_usize;
    if !uniform {
        time_tags_off = bank.len();
        bank.resize(time_tags_off, 0);
        for i in 0..record_count {
            bank.extend_from_slice(&(i as f64 * 25.0).to_le_bytes());
        }
    }
    pad64(&mut bank);
    let data_off = bank.len();
    let plane_size = align(record_count * 8, 64);
    let data_len = usize::from(components) * plane_size;
    bank.resize(data_off + data_len, 0);
    for c in 0..usize::from(components) {
        for i in 0..record_count {
            wf64(
                &mut bank,
                data_off + c * plane_size + i * 8,
                (c * 100 + i) as f64,
            );
        }
    }
    let mut index_off = 0_usize;
    let mut index_len = 0_u64;
    if with_index {
        pad64(&mut bank);
        index_off = bank.len();
        bank.resize(index_off + 8, 0);
        index_len = 8;
        let last = record_count - 1;
        let expected = if uniform {
            last as f64 * 10.0
        } else {
            last as f64 * 25.0
        };
        wf64(&mut bank, index_off, expected);
    }
    pad64(&mut bank);
    let full = BankFields {
        encoding: NumericEncoding::Tabular,
        flags: flags
            | if uniform {
                NUMERIC_FLAG_UNIFORM_GRID
            } else {
                0
            }
            | if with_index {
                NUMERIC_FLAG_HAS_BLOCK_INDEX
            } else {
                0
            },
        target: 301,
        center: 399,
        priority: 2,
        record_count: record_count as u64,
        data_off: data_off as u64,
        data_len: data_len as u64,
        grid_init: 0.0,
        grid_step: if uniform { 10.0 } else { 0.0 },
        grid_inv: if uniform { 0.1 } else { 0.0 },
        pos_coeffs: 0,
        vel_coeffs: 0,
        component_count: components,
        degree_or_window: degree,
        record_stride: 0,
        descriptor_stride: 0,
        descriptor_off: 0,
        time_tags_off: time_tags_off as u64,
        index_off: index_off as u64,
        index_len,
        aux_off: 0,
        gm: 0.0,
        dscale: 0.0,
        tscale: 0.0,
    };
    let mut full_bank = write_bank(&full);
    full_bank.extend_from_slice(&bank[256..]);
    container_from_bank(&full_bank, &full)
}

fn build_enc5() -> Vec<u8> {
    build_enc5_with_stride(71 * 8)
}

fn build_enc5_with_stride(stride: usize) -> Vec<u8> {
    let dlsize = 71_usize;
    let maxdim = 15_usize;
    let record_count = 2_usize;
    let payload = dlsize * 8;
    assert!(stride >= payload && stride % 8 == 0);
    let tags_off = align(256 + record_count * stride, 64);
    let mut bank = vec![0_u8; 256 + record_count * stride];
    for record in 0..record_count {
        let base = 256 + record * stride;
        for j in 0..dlsize {
            wf64(&mut bank, base + j * 8, (record * 10 + j) as f64);
        }
        wf64(&mut bank, base + (4 * maxdim + 7) * 8, 2.0);
        wf64(&mut bank, base + (4 * maxdim + 8) * 8, 1.0);
        wf64(&mut bank, base + (4 * maxdim + 9) * 8, 1.0);
        wf64(&mut bank, base + (4 * maxdim + 10) * 8, 1.0);
    }
    bank.resize(tags_off, 0);
    bank.extend_from_slice(&1_000_000.0_f64.to_le_bytes());
    bank.extend_from_slice(&2_000_000.0_f64.to_le_bytes());
    pad64(&mut bank);
    let full = BankFields {
        encoding: NumericEncoding::Mda,
        flags: 0,
        target: 1,
        center: 0,
        priority: 0,
        record_count: record_count as u64,
        data_off: 256,
        data_len: (record_count * stride) as u64,
        grid_init: 0.0,
        grid_step: 0.0,
        grid_inv: 0.0,
        pos_coeffs: 0,
        vel_coeffs: 0,
        component_count: 6,
        degree_or_window: dlsize as u16,
        record_stride: stride as u32,
        descriptor_stride: 0,
        descriptor_off: 0,
        time_tags_off: tags_off as u64,
        index_off: 0,
        index_len: 0,
        aux_off: 0,
        gm: 0.0,
        dscale: 0.0,
        tscale: 0.0,
    };
    let mut full_bank = write_bank(&full);
    full_bank.extend_from_slice(&bank[256..]);
    container_from_bank(&full_bank, &full)
}

fn build_enc6(uniform: bool) -> Vec<u8> {
    let record_count = 3_usize;
    let plane_size = align(record_count * 8, 64);
    let data_off = 256_usize;
    let components = 6_usize;
    let data_len = components * plane_size;
    let tags_off = if uniform { 0 } else { data_off + data_len };
    let mut bank = vec![0_u8; data_off + data_len];
    for c in 0..components {
        for i in 0..record_count {
            wf64(
                &mut bank,
                data_off + c * plane_size + i * 8,
                (c * 10 + i) as f64,
            );
        }
    }
    if !uniform {
        bank.resize(tags_off, 0);
        for i in 0..record_count {
            bank.extend_from_slice(&(i as f64 * 100.0).to_le_bytes());
        }
    }
    pad64(&mut bank);
    let full = BankFields {
        encoding: NumericEncoding::Kepler,
        flags: if uniform {
            NUMERIC_FLAG_UNIFORM_GRID
        } else {
            0
        },
        target: 5,
        center: 0,
        priority: 0,
        record_count: record_count as u64,
        data_off: data_off as u64,
        data_len: data_len as u64,
        grid_init: 0.0,
        grid_step: if uniform { 100.0 } else { 0.0 },
        grid_inv: if uniform { 0.01 } else { 0.0 },
        pos_coeffs: 0,
        vel_coeffs: 0,
        component_count: 6,
        degree_or_window: 0,
        record_stride: 0,
        descriptor_stride: 0,
        descriptor_off: 0,
        time_tags_off: tags_off as u64,
        index_off: 0,
        index_len: 0,
        aux_off: 0,
        gm: 398_600.0,
        dscale: 0.0,
        tscale: 0.0,
    };
    let mut full_bank = write_bank(&full);
    full_bank.extend_from_slice(&bank[256..]);
    container_from_bank(&full_bank, &full)
}

fn build_enc7(count: u16) -> Vec<u8> {
    let aux_off = 256_usize;
    let aux_len = usize::from(count) * 8;
    let mut bank = vec![0_u8; aux_off + aux_len];
    for i in 0..usize::from(count) {
        wf64(&mut bank, aux_off + i * 8, (i + 1) as f64 * 0.1);
    }
    pad64(&mut bank);
    let full = BankFields {
        encoding: NumericEncoding::Elements,
        flags: 0,
        target: 15,
        center: 10,
        priority: 0,
        record_count: 1,
        data_off: 0,
        data_len: 0,
        grid_init: 0.0,
        grid_step: 0.0,
        grid_inv: 0.0,
        pos_coeffs: 0,
        vel_coeffs: 0,
        component_count: count,
        degree_or_window: 0,
        record_stride: 0,
        descriptor_stride: 0,
        descriptor_off: 0,
        time_tags_off: 0,
        index_off: 0,
        index_len: 0,
        aux_off: aux_off as u64,
        gm: 0.0,
        dscale: 0.0,
        tscale: 0.0,
    };
    let mut full_bank = write_bank(&full);
    full_bank.extend_from_slice(&bank[256..]);
    container_from_bank(&full_bank, &full)
}

fn expect_err(bytes: &[u8]) -> DataError {
    Container::parse(bytes, Verify::HeaderOnly).expect_err("expected rejection")
}

#[test]
fn encoding1_uniform_fixed_valid_views_and_rejections() {
    for stored in [false, true] {
        let bytes = build_enc1(stored, -82, 0);
        let container = parse_ok(&bytes);
        let section = container.section(0).expect("section");
        assert_eq!(section.target, -82);
        assert_eq!(section.center, 0);
        assert_eq!(
            section.numeric_encoding(),
            Some(NumericEncoding::ChebUniformFixed)
        );
        let bank = section.numeric_bank().expect("numeric bank");
        assert!(matches!(
            section.terms_view().expect("view"),
            TermView::Numeric(_)
        ));
        assert_eq!(bank.revision(), NUMERIC_BANK_VERSION);
        assert_eq!(bank.target(), -82);
        assert_eq!(bank.center(), 0);
        assert_eq!(bank.record_count(), 2);
        assert_eq!(bank.pos_coeffs(), 3);
        let record = bank.uniform_record(0).expect("record");
        assert_eq!(record.position_coefficients(), 3);
        assert_eq!(record.has_stored_velocity(), stored);
        assert_eq!(record.position().len(), 9);
        assert_eq!(record.position().get(0), Some(0.0));
        if stored {
            assert_eq!(record.velocity().expect("velocity").len(), 9);
        } else {
            assert!(record.velocity().is_none());
        }
        assert!(bank.uniform_record(2).is_none());
        assert_eq!(bank.uniform_record_index(1000.0), Some(0));
        assert_eq!(bank.uniform_record_index(1050.0), Some(0));
        assert_eq!(bank.uniform_record_index(1100.0), Some(1));
        assert_eq!(bank.uniform_record_index(1199.999), Some(1));
        assert_eq!(bank.uniform_record_index(1200.0), None);
        assert_eq!(bank.uniform_record_index(999.0), None);
        assert_eq!(bank.uniform_record_index(f64::NAN), None);
    }

    let mut base = build_enc1(true, 1, 0);
    // Corrupt payload magic.
    base[BANK_BASE] = b'X';
    assert_eq!(expect_err(&base), DataError::CorruptSection);
    let mut bytes = build_enc1(true, 1, 0);
    w16(&mut bytes, BANK_BASE + 8, 4);
    assert_eq!(
        expect_err(&bytes),
        DataError::UnsupportedBankVersion { found: 4 }
    );
    let mut bytes = build_enc1(true, 1, 0);
    w16(&mut bytes, BANK_BASE + 14, 99);
    assert_eq!(
        expect_err(&bytes),
        DataError::UnsupportedNumericEncoding { found: 99 }
    );
    let mut bytes = build_enc1(true, 1, 0);
    w32(&mut bytes, BANK_BASE + 16, 1 << 20);
    assert!(matches!(expect_err(&bytes), DataError::BadBankFlags { .. }));
    let mut bytes = build_enc1(true, 1, 0);
    wi32(&mut bytes, BANK_BASE + 24, 1); // center == target
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = build_enc1(true, 1, 0);
    // Non-zero reserved header word.
    bytes[BANK_BASE + 200] = 1;
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = build_enc1(true, 1, 0);
    // Non-finite coefficient.
    wf64(&mut bytes, BANK_BASE + 256, f64::NAN);
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    // Non-zero record tail padding on the derived-velocity variant.
    let mut bytes = build_enc1(false, 1, 0);
    bytes[BANK_BASE + 256 + 80] = 1;
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
}

#[test]
fn compact_fixed_strides_and_legacy_padding() {
    // Compact fixed strides are exactly the record payload (a multiple of 8):
    // encoding 1 (derived 72 B, stored 144 B), encoding 3 (96 B) and
    // encoding 5 MDA (71 * 8 B records with 64-aligned time tags after a gap).
    for stored in [false, true] {
        let payload = 3 * 3 * 8 * if stored { 2 } else { 1 };
        let bytes = build_enc1_with_stride(stored, -82, 0, payload);
        let container = Container::parse(&bytes, Verify::Payload).expect("compact enc1");
        let bank = container
            .section(0)
            .expect("section")
            .numeric_bank()
            .expect("bank");
        assert_eq!(bank.record_stride() as usize, payload);
        let record = bank.uniform_record(1).expect("record 1");
        assert_eq!(record.position().get(0), Some(100.0));
        if stored {
            assert_eq!(record.velocity().expect("velocity").get(0), Some(50.0));
        }
        // Legacy 64-byte-padded stride with a zero tail stays accepted.
        let padded = align(payload, 64);
        let legacy = build_enc1_with_stride(stored, -82, 0, padded);
        let container = Container::parse(&legacy, Verify::Payload).expect("padded enc1");
        let bank = container
            .section(0)
            .expect("section")
            .numeric_bank()
            .expect("bank");
        assert_eq!(bank.record_stride() as usize, padded);
        assert_eq!(
            bank.uniform_record(1).expect("record").position().get(0),
            Some(100.0)
        );
        // Legacy non-zero tail is rejected.
        let mut bad_tail = legacy.clone();
        bad_tail[BANK_BASE + 256 + payload] = 1;
        assert_eq!(expect_err(&bad_tail), DataError::CorruptSection);
        // Non-multiple-of-8 stride is rejected.
        let mut bad_align = build_enc1_with_stride(stored, -82, 0, payload);
        w32(&mut bad_align, BANK_BASE + 96, (payload + 1) as u32);
        assert_eq!(expect_err(&bad_align), DataError::CorruptSection);
        // Stride shorter than the payload is rejected.
        let mut short = build_enc1_with_stride(stored, -82, 0, payload);
        w32(&mut short, BANK_BASE + 96, (payload - 8) as u32);
        assert_eq!(expect_err(&short), DataError::CorruptSection);
    }

    let payload3 = 3 * 4 * 8;
    let bytes3 = build_enc3_with_stride(false, payload3);
    let container = Container::parse(&bytes3, Verify::Payload).expect("compact enc3");
    let bank = container
        .section(0)
        .expect("section")
        .numeric_bank()
        .expect("bank");
    assert_eq!(bank.record_stride() as usize, payload3);
    assert_eq!(bank.velocity_record(1).expect("record").get(0), Some(100.0));
    let legacy3 = build_enc3_with_stride(false, align(payload3, 64));
    let container = Container::parse(&legacy3, Verify::Payload).expect("padded enc3");
    assert_eq!(
        container
            .section(0)
            .expect("section")
            .numeric_bank()
            .expect("bank")
            .record_stride() as usize,
        align(payload3, 64)
    );
    let mut bad_tail3 = legacy3.clone();
    bad_tail3[BANK_BASE + 256 + payload3] = 1;
    assert_eq!(expect_err(&bad_tail3), DataError::CorruptSection);
    let mut bad_align3 = build_enc3_with_stride(false, payload3);
    w32(&mut bad_align3, BANK_BASE + 96, (payload3 + 4) as u32);
    assert_eq!(expect_err(&bad_align3), DataError::CorruptSection);
    let mut short3 = build_enc3_with_stride(false, payload3);
    w32(&mut short3, BANK_BASE + 96, (payload3 - 8) as u32);
    assert_eq!(expect_err(&short3), DataError::CorruptSection);

    let payload5 = 71 * 8;
    let bytes5 = build_enc5_with_stride(payload5);
    let container = Container::parse(&bytes5, Verify::Payload).expect("compact MDA");
    let bank = container
        .section(0)
        .expect("section")
        .numeric_bank()
        .expect("bank");
    assert_eq!(bank.record_stride() as usize, payload5);
    assert_eq!(bank.mda_record(1).expect("record").get(2), Some(12.0));
    assert_eq!(bank.time_tags().expect("tags").get(1), Some(2_000_000.0));
    let legacy5 = build_enc5_with_stride(align(payload5, 64));
    let container = Container::parse(&legacy5, Verify::Payload).expect("padded MDA");
    assert_eq!(
        container
            .section(0)
            .expect("section")
            .numeric_bank()
            .expect("bank")
            .record_stride() as usize,
        align(payload5, 64)
    );
    let mut bad_tail5 = legacy5.clone();
    bad_tail5[BANK_BASE + 256 + payload5] = 1;
    assert_eq!(expect_err(&bad_tail5), DataError::CorruptSection);
    let mut bad_align5 = build_enc5_with_stride(payload5);
    w32(&mut bad_align5, BANK_BASE + 96, (payload5 + 2) as u32);
    assert_eq!(expect_err(&bad_align5), DataError::CorruptSection);
    let mut short5 = build_enc5_with_stride(payload5);
    w32(&mut short5, BANK_BASE + 96, 0);
    assert_eq!(expect_err(&short5), DataError::CorruptSection);
}

#[test]
fn encoding2_table_valid_views_and_rejections() {
    for with_index in [false, true] {
        let bytes = build_enc2(with_index);
        let container = parse_ok(&bytes);
        let bank = container
            .section(0)
            .expect("section")
            .numeric_bank()
            .expect("bank");
        assert_eq!(bank.encoding(), NumericEncoding::ChebTable);
        assert_eq!(bank.priority(), 7);
        assert_eq!(bank.descriptor_stride(), 32);
        let first = bank.table_record(0).expect("record0");
        assert_eq!(first.midpoint_sec(), 0.0);
        assert_eq!(first.radius_sec(), 100.0);
        assert!(!first.has_stored_velocity());
        assert_eq!(first.position_coefficients(), 3);
        assert_eq!(first.velocity(), None);
        let second = bank.table_record(1).expect("record1");
        assert!(second.has_stored_velocity());
        assert_eq!(second.velocity_coefficients(), 3);
        assert_eq!(second.position().len(), 9);
        assert_eq!(second.velocity().expect("velocity").len(), 9);
        assert_eq!(
            bank.find_table_record(-100.0)
                .expect("start")
                .midpoint_sec(),
            0.0
        );
        assert_eq!(
            bank.find_table_record(100.0)
                .expect("boundary")
                .midpoint_sec(),
            0.0
        );
        assert_eq!(
            bank.find_table_record(101.0)
                .expect("second")
                .midpoint_sec(),
            200.0
        );
        assert!(bank.find_table_record(301.0).is_none());
        assert!(bank.find_table_record(f64::NAN).is_none());
        if with_index {
            let index = bank.block_index().expect("block index");
            assert_eq!(index.len(), 1);
            assert_eq!(index.get(0), Some(300.0));
        } else {
            assert!(bank.block_index().is_none());
        }
    }

    let base = build_enc2(false);
    let desc = BANK_BASE + 256;
    let mut bytes = base.clone();
    wf64(&mut bytes, desc + 8, 0.0); // radius zero
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    wf64(&mut bytes, desc + 8, f64::NAN);
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    // Second descriptor starts before first ends.
    wf64(&mut bytes, desc + 32, 150.0);
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    w16(&mut bytes, desc + 24, 0); // pos_count zero
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    w16(&mut bytes, desc + 24, 65);
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    w16(&mut bytes, desc + 26, 2); // vel_count not 0 and not pos_count
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    bytes[desc + 28] = 2; // unknown descriptor flag bit
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    bytes[desc + 30] = 1; // descriptor reserved
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    let coeff_off = u64::from_le_bytes(bytes[desc + 16..desc + 24].try_into().expect("coff"));
    w64(&mut bytes, desc + 16, coeff_off + 8); // unaligned coeff offset
    assert_eq!(expect_err(&bytes), DataError::Unaligned);
    let mut bytes = base.clone();
    // Coeff payload to overlap descriptor table.
    w64(&mut bytes, desc + 16, 256);
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    // Nonzero gap between coefficient planes.
    let second_coeff = u64::from_le_bytes(
        bytes[desc + 32 + 16..desc + 32 + 24]
            .try_into()
            .expect("coff2"),
    ) as usize;
    bytes[BANK_BASE + second_coeff - 1] = 1;
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    // Non-finite coeff.
    wf64(&mut bytes, BANK_BASE + coeff_off as usize, f64::INFINITY);
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);

    let indexed = build_enc2(true);
    let mut bytes = indexed.clone();
    let index_off = u64::from_le_bytes(
        bytes[BANK_BASE + 120..BANK_BASE + 128]
            .try_into()
            .expect("index off"),
    ) as usize;
    wf64(&mut bytes, BANK_BASE + index_off, 123.0);
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = indexed;
    w64(&mut bytes, BANK_BASE + 120, 0);
    w64(&mut bytes, BANK_BASE + 128, 0);
    assert_eq!(expect_err(&bytes), DataError::CorruptSection); // flag still set
}

#[test]
fn encoding3_velocity_valid_and_rejections() {
    for normalized in [false, true] {
        let bytes = build_enc3(normalized);
        let container = parse_ok(&bytes);
        let bank = container
            .section(0)
            .expect("section")
            .numeric_bank()
            .expect("bank");
        assert_eq!(bank.encoding(), NumericEncoding::ChebVelocity);
        assert_eq!(bank.flags() & NUMERIC_FLAG_NORMALIZED_KM != 0, normalized);
        assert_eq!(bank.pos_coeffs(), 3);
        let record = bank.velocity_record(0).expect("record");
        assert_eq!(record.len(), 12); // 3 * (k + 1)
        assert_eq!(record.get(0), Some(0.0));
        assert!(bank.velocity_record(2).is_none());
    }
    let mut bytes = build_enc3(false);
    w32(&mut bytes, BANK_BASE + 16, NUMERIC_FLAG_UNIFORM_GRID);
    assert!(matches!(expect_err(&bytes), DataError::BadBankFlags { .. }));
    let mut bytes = build_enc3(false);
    wf64(&mut bytes, BANK_BASE + 152, 0.0); // non-normalized needs positive dscale
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = build_enc3(false);
    w16(&mut bytes, BANK_BASE + 88, 65);
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = build_enc3(false);
    wf64(&mut bytes, BANK_BASE + 72, 0.0);
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
}

#[test]
fn encoding4_tabular_variants_and_rejections() {
    // Uniform Lagrange with block index.
    let bytes = build_tabular_variant(NUMERIC_FLAG_LAGRANGE, 6, 2, 4, true, true);
    let container = parse_ok(&bytes);
    let bank = container
        .section(0)
        .expect("section")
        .numeric_bank()
        .expect("bank");
    assert_eq!(bank.encoding(), NumericEncoding::Tabular);
    let planes = bank.state_planes().expect("planes");
    assert_eq!(planes.len(), 4);
    assert_eq!(planes.component_count(), 6);
    assert_eq!(planes.plane_size(), 64);
    assert_eq!(planes.get(0, 0), Some(0.0));
    assert_eq!(planes.get(5, 3), Some(503.0));
    assert!(planes.plane(6).is_none());
    let index = bank.block_index().expect("index");
    assert_eq!(index.get(0), Some(30.0));

    // Nonuniform Lagrange without block index.
    let bytes = build_tabular_variant(NUMERIC_FLAG_LAGRANGE, 6, 2, 4, false, false);
    let container = parse_ok(&bytes);
    let bank = container
        .section(0)
        .expect("section")
        .numeric_bank()
        .expect("bank");
    assert_eq!(bank.time_tags().expect("tags").get(3), Some(75.0));

    // Type 18 subtype 1: nonuniform Lagrange with SPKR18 window semantics.
    let bytes = build_tabular_variant(
        NUMERIC_FLAG_LAGRANGE | NUMERIC_FLAG_LAGRANGE18,
        6,
        2,
        4,
        false,
        false,
    );
    let container = parse_ok(&bytes);
    let bank = container
        .section(0)
        .expect("section")
        .numeric_bank()
        .expect("bank");
    assert_eq!(
        bank.flags() & (NUMERIC_FLAG_LAGRANGE | NUMERIC_FLAG_LAGRANGE18),
        NUMERIC_FLAG_LAGRANGE | NUMERIC_FLAG_LAGRANGE18
    );

    // Plain Hermite (no LAGRANGE/SPLIT flags, window 2).
    let bytes = build_tabular_variant(0, 6, 2, 3, true, false);
    let container = parse_ok(&bytes);
    let bank = container
        .section(0)
        .expect("section")
        .numeric_bank()
        .expect("bank");
    assert_eq!(bank.degree_or_window(), 2);

    // Split Hermite with 12 components.
    let bytes = build_tabular_variant(NUMERIC_FLAG_SPLIT_HERMITE, 12, 2, 3, true, false);
    let container = parse_ok(&bytes);
    let bank = container
        .section(0)
        .expect("section")
        .numeric_bank()
        .expect("bank");
    assert_eq!(bank.component_count(), 12);

    let base = build_tabular_variant(NUMERIC_FLAG_LAGRANGE, 6, 2, 4, true, true);
    let mut bytes = base.clone();
    w16(&mut bytes, BANK_BASE + 92, 7); // bad component count
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    w16(&mut bytes, BANK_BASE + 94, 0); // degree zero
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    w16(&mut bytes, BANK_BASE + 94, 4); // record_count 4 < window 5
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    w32(
        &mut bytes,
        BANK_BASE + 16,
        NUMERIC_FLAG_LAGRANGE
            | NUMERIC_FLAG_SPLIT_HERMITE
            | NUMERIC_FLAG_UNIFORM_GRID
            | NUMERIC_FLAG_HAS_BLOCK_INDEX,
    );
    assert!(matches!(expect_err(&bytes), DataError::BadBankFlags { .. }));
    // LAGRANGE18 also applies to plain Hermite (type 19 subtype 2).
    let bytes = build_tabular_variant(NUMERIC_FLAG_LAGRANGE18, 6, 2, 4, false, false);
    let container = parse_ok(&bytes);
    let bank = container
        .section(0)
        .expect("section")
        .numeric_bank()
        .expect("bank");
    assert_eq!(
        bank.flags() & NUMERIC_FLAG_LAGRANGE18,
        NUMERIC_FLAG_LAGRANGE18
    );
    // LAGRANGE18 conflicts with uniform grids, split Hermite and 12 components.
    let bytes = build_tabular_variant(
        NUMERIC_FLAG_LAGRANGE | NUMERIC_FLAG_LAGRANGE18,
        6,
        2,
        4,
        true,
        false,
    );
    assert!(matches!(expect_err(&bytes), DataError::BadBankFlags { .. }));
    let bytes = build_tabular_variant(
        NUMERIC_FLAG_SPLIT_HERMITE | NUMERIC_FLAG_LAGRANGE18,
        12,
        2,
        4,
        false,
        false,
    );
    assert!(matches!(expect_err(&bytes), DataError::BadBankFlags { .. }));
    let bytes = build_tabular_variant(
        NUMERIC_FLAG_LAGRANGE | NUMERIC_FLAG_LAGRANGE18,
        12,
        2,
        4,
        false,
        false,
    );
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    // Non-zero padding inside first plane (plane_size 64, payload n*8 = 32).
    bytes[BANK_BASE + 256 + 32] = 1;
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    wf64(&mut bytes, BANK_BASE + 256, f64::NAN);
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = build_tabular_variant(NUMERIC_FLAG_LAGRANGE, 6, 2, 4, false, false);
    let tags_off = u64::from_le_bytes(
        bytes[BANK_BASE + 112..BANK_BASE + 120]
            .try_into()
            .expect("tags off"),
    ) as usize;
    wf64(&mut bytes, BANK_BASE + tags_off + 8, 0.0); // duplicate tag
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = build_tabular_variant(NUMERIC_FLAG_LAGRANGE, 6, 2, 4, true, true);
    let index_off = u64::from_le_bytes(
        bytes[BANK_BASE + 120..BANK_BASE + 128]
            .try_into()
            .expect("index off"),
    ) as usize;
    wf64(&mut bytes, BANK_BASE + index_off, 999.0);
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
}

#[test]
fn encoding5_mda_valid_and_rejections() {
    let bytes = build_enc5();
    let container = parse_ok(&bytes);
    let bank = container
        .section(0)
        .expect("section")
        .numeric_bank()
        .expect("bank");
    assert_eq!(bank.encoding(), NumericEncoding::Mda);
    assert_eq!(bank.degree_or_window(), 71);
    let record = bank.mda_record(1).expect("record");
    assert_eq!(record.len(), 71);
    assert_eq!(record.get(0), Some(10.0));
    assert_eq!(bank.time_tags().expect("tags").get(1), Some(2_000_000.0));

    let mut bytes = build_enc5();
    w32(&mut bytes, BANK_BASE + 16, 1);
    assert!(matches!(expect_err(&bytes), DataError::BadBankFlags { .. }));
    let mut bytes = build_enc5();
    w16(&mut bytes, BANK_BASE + 94, 0);
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = build_enc5();
    let tags_off = u64::from_le_bytes(
        bytes[BANK_BASE + 112..BANK_BASE + 120]
            .try_into()
            .expect("tags off"),
    ) as usize;
    wf64(&mut bytes, BANK_BASE + tags_off + 8, 5.0); // descending tags
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = build_enc5_with_stride(align(71 * 8, 64));
    bytes[BANK_BASE + 256 + 71 * 8] = 1; // non-zero record tail
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = build_enc5();
    wf64(&mut bytes, BANK_BASE + 256, f64::NAN);
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
}

#[test]
fn encoding6_kepler_valid_and_rejections() {
    for uniform in [true, false] {
        let bytes = build_enc6(uniform);
        let container = parse_ok(&bytes);
        let bank = container
            .section(0)
            .expect("section")
            .numeric_bank()
            .expect("bank");
        assert_eq!(bank.encoding(), NumericEncoding::Kepler);
        assert_eq!(bank.gm_km3_s2(), 398_600.0);
        let planes = bank.state_planes().expect("planes");
        assert_eq!(planes.component_count(), 6);
        assert_eq!(planes.len(), 3);
        assert_eq!(planes.get(2, 1), Some(21.0));
        assert_eq!(bank.time_tags().is_some(), !uniform);
        if !uniform {
            assert_eq!(bank.time_tags().expect("tags").get(2), Some(200.0));
        }
    }
    let base = build_enc6(true);
    let mut bytes = base.clone();
    wf64(&mut bytes, BANK_BASE + 144, 0.0);
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    wf64(&mut bytes, BANK_BASE + 144, f64::NAN);
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    w16(&mut bytes, BANK_BASE + 92, 5);
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    w32(&mut bytes, BANK_BASE + 16, NUMERIC_FLAG_STORED_VELOCITY);
    assert!(matches!(expect_err(&bytes), DataError::BadBankFlags { .. }));
    let mut bytes = base;
    bytes[BANK_BASE + 256 + 24] = 1;
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
}

#[test]
fn encoding7_elements_valid_and_rejections() {
    for count in [12_u16, 17] {
        let bytes = build_enc7(count);
        let container = parse_ok(&bytes);
        let bank = container
            .section(0)
            .expect("section")
            .numeric_bank()
            .expect("bank");
        assert_eq!(bank.encoding(), NumericEncoding::Elements);
        assert_eq!(bank.record_count(), 1);
        assert_eq!(bank.component_count(), count);
        let elements = bank.elements().expect("elements");
        assert_eq!(elements.len(), usize::from(count));
        assert_eq!(elements.get(0), Some(0.1));
    }
    let base = build_enc7(17);
    let mut bytes = base.clone();
    w16(&mut bytes, BANK_BASE + 92, 13);
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    w64(&mut bytes, BANK_BASE + 40, 2); // record_count must be 1
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    w64(&mut bytes, BANK_BASE + 136, 0); // missing aux
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    wf64(&mut bytes, BANK_BASE + 256, f64::NAN);
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    w32(&mut bytes, BANK_BASE + 16, 1);
    assert!(matches!(expect_err(&bytes), DataError::BadBankFlags { .. }));
    let mut bytes = base;
    w64(&mut bytes, BANK_BASE + 136, 260); // unaligned aux offset
    assert_eq!(expect_err(&bytes), DataError::Unaligned);
}

#[test]
fn numeric_section_contract_rejections() {
    let base = build_enc1(false, 5, 0);
    let s = SECTION_BASE;
    let mut bytes = base.clone();
    wi32(&mut bytes, s + 56, 6); // section target disagrees with bank
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    wi32(&mut bytes, s + 60, 5); // target == center
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    bytes[s + 11] = 2; // numeric coordinate must be 1
    assert_eq!(expect_err(&bytes), DataError::InvalidSection);
    let mut bytes = base.clone();
    bytes[s + 3] = 2; // numeric coordinate system must be XYZ
    assert_eq!(expect_err(&bytes), DataError::InvalidSection);
    let mut bytes = base.clone();
    bytes[s + 70] = 1; // numeric alpha must be 0
    assert_eq!(expect_err(&bytes), DataError::InvalidSection);
    let mut bytes = base.clone();
    bytes[s + 71] = TimeUnit::Millennium.id();
    assert_eq!(expect_err(&bytes), DataError::BadTimeUnit { found: 1 });
    let mut bytes = base.clone();
    bytes[s + 7] = SeriesKind::Tabular.id(); // kind must match encoding
    assert_eq!(
        expect_err(&bytes),
        DataError::UnsupportedSeriesKind { found: 5 }
    );
    let mut bytes = base.clone();
    w16(&mut bytes, s + 68, 2); // bank_mode must equal encoding
    assert_eq!(expect_err(&bytes), DataError::BadBankMode { found: 2 });
    let mut bytes = base.clone();
    bytes[s + 80] = 1; // analytical extension arg_count must be zero
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    bytes[s + 76] = 1; // reserved section word
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    bytes[s + 2] = 9; // unknown frame scheme
    assert_eq!(
        expect_err(&bytes),
        DataError::UnsupportedFrameScheme { found: 9 }
    );
    let mut bytes = base.clone();
    w16(&mut bytes, s, 13); // body id outside 0..=12
    assert_eq!(expect_err(&bytes), DataError::InvalidSection);
    let mut bytes = base.clone();
    w16(&mut bytes, s, 0);
    w32(&mut bytes, s + 72, 1); // body_id alias requires non-zero body id
    assert_eq!(expect_err(&bytes), DataError::InvalidSection);
    let mut bytes = base.clone();
    wf64(&mut bytes, s + 16, f64::NAN);
    assert_eq!(expect_err(&bytes), DataError::InvalidSection);
    let mut bytes = base.clone();
    w64(&mut bytes, s + 48, 99); // term_count must equal bank record_count
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    let mut bytes = base.clone();
    w64(&mut bytes, s + 32, BANK_BASE as u64 + 8); // unaligned bank offset
    w64(&mut bytes, s + 40, 448); // keep the slice in bounds so alignment is checked
    assert_eq!(expect_err(&bytes), DataError::Unaligned);
    let mut bytes = base;
    w64(&mut bytes, s + 40, 120); // bank length not multiple of 64
    assert_eq!(expect_err(&bytes), DataError::CorruptSection);
}

#[test]
fn numeric_sections_allow_negative_ids_overlap_and_frames() {
    // Two numeric sections of the same body/target with overlapping validity,
    // different frames and different series_id must be accepted; NaN/negative
    // target identifiers are allowed and sorted lexicographically as i32.
    let first = build_enc1(false, -82, 0);
    let second = build_enc1(false, -82, 0);
    let bank_len = u64::from_le_bytes(
        second[BANK_BASE + 32..BANK_BASE + 40]
            .try_into()
            .expect("len"),
    ) as usize;
    let bank = second[BANK_BASE..BANK_BASE + bank_len].to_vec();
    let table_len = 2 * SECTION_LEN;
    let first_off = align(HEADER_LEN + table_len, 64);
    let second_off = align(first_off + bank.len(), 64);
    let content_len = align(second_off + bank.len(), 64);
    let mut bytes = vec![0_u8; content_len];
    bytes[..8].copy_from_slice(&MAGIC);
    w16(&mut bytes, 8, FORMAT_VERSION_V6);
    w16(&mut bytes, 10, HEADER_LEN as u16);
    w32(&mut bytes, 12, ENDIANNESS_MARKER);
    w32(&mut bytes, 16, HEADER_FLAG_CHUNKED_SHA256);
    w64(&mut bytes, 24, content_len as u64);
    w64(&mut bytes, 32, HEADER_LEN as u64);
    w64(&mut bytes, 40, table_len as u64);
    w32(&mut bytes, 48, 2);
    for (index, (offset, series, frame_scheme, frame_id, validity)) in [
        (first_off, 0_u32, 0_u8, 5_i32, (2_451_545.0, 2_452_000.0)),
        (second_off, 1_u32, 1, 17, (2_451_500.0, 2_451_900.0)),
    ]
    .into_iter()
    .enumerate()
    {
        let base = HEADER_LEN + index * SECTION_LEN;
        let src = &first[SECTION_BASE..SECTION_BASE + SECTION_LEN];
        bytes[base..base + SECTION_LEN].copy_from_slice(src);
        bytes[base + 2] = frame_scheme;
        wi32(&mut bytes, base + 12, frame_id);
        wf64(&mut bytes, base + 16, validity.0);
        wf64(&mut bytes, base + 24, validity.1);
        w64(&mut bytes, base + 32, offset as u64);
        w64(&mut bytes, base + 40, bank.len() as u64);
        w32(&mut bytes, base + 64, series);
        bytes[offset..offset + bank.len()].copy_from_slice(&bank);
    }
    seal_v5(&mut bytes, content_len);
    let container =
        Container::parse(&bytes, Verify::Payload).expect("valid overlapping numeric sections");
    assert_eq!(container.section_count(), 2);
    let sections: Vec<_> = container.sections().collect();
    assert_eq!(sections[0].series_id, 0);
    assert_eq!(sections[1].series_id, 1);
    assert_eq!(sections[1].frame_id, 17);
    assert_eq!(container.sections_for_pair(-82, 0).count(), 2);
    assert_eq!(
        container
            .find_key((0_u16, -82, 0, 0, 5, 1, 0, 0))
            .map(|s| s.series_id),
        Some(0)
    );
}

#[test]
fn parallel_numeric_chunks_validate_and_report_corruption() {
    // Two large numeric sections (>2 MiB total, >1 MiB bank each): with the
    // `parallel` feature and >1 worker the numeric bank validation splits each
    // section into chunks (the container has fewer sections than twice the
    // worker count). The chunked path must accept valid banks and keep the
    // deterministic CorruptSection error for non-finite coefficients and
    // non-zero record padding.
    let kp = 3_u16;
    let record_count = 20_000_usize;
    let payload_len = 3 * usize::from(kp) * 8;
    let stride = align(payload_len, 64);
    let bank_len = 256 + record_count * stride;
    assert!(bank_len > 1024 * 1024);
    let mut bank = write_bank(&{
        let mut f = defaults(
            NumericEncoding::ChebUniformFixed,
            NUMERIC_FLAG_UNIFORM_GRID | NUMERIC_FLAG_DERIVED_VELOCITY,
            5,
            0,
        );
        f.record_count = record_count as u64;
        f.data_off = 256;
        f.data_len = (record_count * stride) as u64;
        f.grid_init = 1000.0;
        f.grid_step = 100.0;
        f.grid_inv = 0.01;
        f.pos_coeffs = kp;
        f.vel_coeffs = 0;
        f.component_count = 3;
        f.record_stride = stride as u32;
        f.gm = 1.0;
        f
    });
    bank.resize(bank_len, 0);
    w64(&mut bank, 32, bank_len as u64);
    for record in 0..record_count {
        let base = 256 + record * stride;
        for index in 0..(3 * usize::from(kp)) {
            wf64(&mut bank, base + index * 8, (record + index) as f64 * 0.5);
        }
    }

    let table_len = 2 * SECTION_LEN;
    let first_off = align(HEADER_LEN + table_len, 64);
    let second_off = align(first_off + bank.len(), 64);
    let content_len = align(second_off + bank.len(), 64);
    assert!(content_len >= 2 * 1024 * 1024);
    let mut bytes = vec![0_u8; content_len];
    bytes[..8].copy_from_slice(&MAGIC);
    w16(&mut bytes, 8, FORMAT_VERSION_V6);
    w16(&mut bytes, 10, HEADER_LEN as u16);
    w32(&mut bytes, 12, ENDIANNESS_MARKER);
    w32(&mut bytes, 16, HEADER_FLAG_CHUNKED_SHA256);
    w16(&mut bytes, 20, 12);
    w64(&mut bytes, 24, content_len as u64);
    w64(&mut bytes, 32, HEADER_LEN as u64);
    w64(&mut bytes, 40, table_len as u64);
    w32(&mut bytes, 48, 2);
    let template = build_enc1(false, 5, 0);
    let section_src = &template[SECTION_BASE..SECTION_BASE + SECTION_LEN];
    for (index, offset) in [first_off, second_off].into_iter().enumerate() {
        let base = HEADER_LEN + index * SECTION_LEN;
        bytes[base..base + SECTION_LEN].copy_from_slice(section_src);
        w64(&mut bytes, base + 32, offset as u64);
        w64(&mut bytes, base + 40, bank.len() as u64);
        w64(&mut bytes, base + 48, record_count as u64);
        w32(&mut bytes, base + 64, index as u32);
        bytes[offset..offset + bank.len()].copy_from_slice(&bank);
    }
    seal_v5(&mut bytes, content_len);

    let header = Container::parse(&bytes, Verify::HeaderOnly).expect("large header");
    assert_eq!(header.section_count(), 2);
    let parsed_payload = Container::parse(&bytes, Verify::Payload).expect("large payload");
    assert_eq!(parsed_payload.section_count(), 2);

    let mut bad_coeff = bytes.clone();
    let middle = first_off + 256 + (record_count / 2) * stride + 8;
    bad_coeff[middle..middle + 8].copy_from_slice(&f64::NAN.to_le_bytes());
    assert!(matches!(
        Container::parse(&bad_coeff, Verify::HeaderOnly),
        Err(DataError::CorruptSection)
    ));

    let mut bad_padding = bytes.clone();
    let tail = first_off + 256 + (record_count - 1) * stride + payload_len;
    bad_padding[tail] = 1;
    assert!(matches!(
        Container::parse(&bad_padding, Verify::HeaderOnly),
        Err(DataError::CorruptSection)
    ));

    let mut bad_both = bad_padding.clone();
    let second_middle = second_off + 256 + 128 * stride + 16;
    bad_both[second_middle..second_middle + 8].copy_from_slice(&f64::INFINITY.to_le_bytes());
    assert!(matches!(
        Container::parse(&bad_both, Verify::HeaderOnly),
        Err(DataError::CorruptSection)
    ));
}

fn parse_and_walk(bytes: &[u8], verify: Verify) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        if let Ok(container) = Container::parse(bytes, verify) {
            for section in container.sections() {
                let _ = section.key();
                if let Some(bank) = section.numeric_bank() {
                    let _ = bank.encoding();
                    let _ = bank.time_tags();
                    let _ = bank.block_index();
                    let _ = bank.aux_params();
                    let _ = bank.state_planes();
                    let _ = bank.elements();
                    for index in 0..=bank.record_count() {
                        let _ = bank.record_epoch(index);
                        let _ = bank.uniform_record(index);
                        let _ = bank.table_record(index);
                        let _ = bank.velocity_record(index);
                        let _ = bank.mda_record(index);
                    }
                    let _ = bank.find_table_record(0.0);
                    let _ = bank.uniform_record_index(0.0);
                }
            }
        }
    }))
    .is_ok()
}

#[test]
fn numeric_prefixes_and_mutations_never_panic() {
    let seeds = [
        build_enc1(true, -82, 0),
        build_enc2(true),
        build_enc3(false),
        build_tabular_variant(NUMERIC_FLAG_LAGRANGE, 6, 2, 4, false, true),
        build_enc5(),
        build_enc6(true),
        build_enc7(17),
    ];
    for seed in &seeds {
        for end in 0..=seed.len() {
            assert!(
                parse_and_walk(&seed[..end], Verify::HeaderOnly),
                "panic at prefix {end}"
            );
        }
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        for case in 0..96 {
            let mut bytes = seed.clone();
            let operations = 1 + (state as usize % 5);
            for _ in 0..operations {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                if bytes.is_empty() {
                    break;
                }
                let index = state as usize % bytes.len();
                match state % 4 {
                    0 => bytes[index] ^= 1 << (state % 8),
                    1 => bytes[index] = state as u8,
                    2 => {
                        let cut = state as usize % (bytes.len() + 1);
                        bytes.truncate(cut);
                    }
                    _ => {
                        let delta = state as usize % 8;
                        if index + delta < bytes.len() {
                            bytes[index + delta] = 0xff;
                        }
                    }
                }
            }
            assert!(
                parse_and_walk(&bytes, Verify::HeaderOnly),
                "panic for seed mutation case {case}"
            );
            assert!(
                parse_and_walk(&bytes, Verify::Payload),
                "payload panic for seed mutation case {case}"
            );
        }
    }
}

fn tlv_block(entries: &[(u16, u16, &[u8])]) -> Vec<u8> {
    let mut out = vec![0_u8; 16];
    out[..EXTENSION_MAGIC.len()].copy_from_slice(&EXTENSION_MAGIC);
    w16(&mut out, 8, EXTENSION_VERSION);
    w16(&mut out, 10, entries.len() as u16);
    for &(tag, flags, value) in entries {
        let header_start = out.len();
        out.extend_from_slice(&[0_u8; 8]);
        w16(&mut out, header_start, tag);
        w16(&mut out, header_start + 2, flags);
        w32(&mut out, header_start + 4, value.len() as u32);
        out.extend_from_slice(value);
        let padded = align(out.len(), 8);
        out.resize(padded, 0);
    }
    out
}

fn with_numeric_extension(container: &[u8], extension: &[u8]) -> Vec<u8> {
    let mut bytes = container.to_vec();
    let old_bank_len = u64::from_le_bytes(
        bytes[BANK_BASE + 32..BANK_BASE + 40]
            .try_into()
            .expect("bank len"),
    ) as usize;
    let new_bank_len = align(old_bank_len + extension.len(), 64);
    bytes.truncate(BANK_BASE + old_bank_len);
    bytes.resize(BANK_BASE + new_bank_len, 0);
    bytes[BANK_BASE + old_bank_len..BANK_BASE + old_bank_len + extension.len()]
        .copy_from_slice(extension);
    w64(&mut bytes, BANK_BASE + 32, new_bank_len as u64);
    w64(&mut bytes, SECTION_BASE + 40, new_bank_len as u64);
    w64(&mut bytes, BANK_BASE + 168, old_bank_len as u64);
    w64(&mut bytes, BANK_BASE + 176, extension.len() as u64);
    let content_len = BANK_BASE + new_bank_len;
    seal_v5(&mut bytes, content_len);
    bytes
}

fn reseal_numeric(bytes: &mut Vec<u8>) {
    let chunk_table_offset =
        u64::from_le_bytes(bytes[120..128].try_into().expect("chunk table offset"));
    seal_v5(bytes, chunk_table_offset as usize);
}

#[test]
fn octnum5_extension_and_feature_fields() {
    let valid_extension = tlv_block(&[(1, 0, b"source"), (2, 0, b"")]);
    let bytes = with_numeric_extension(&build_enc5(), &valid_extension);
    let container = parse_ok(&bytes);
    let bank = container
        .section(0)
        .expect("section")
        .numeric_bank()
        .expect("bank");
    assert_eq!(bank.encoding(), NumericEncoding::Mda);
    assert_eq!(bank.mda_record(0).expect("record").get(0), Some(0.0));
    assert_eq!(bank.mda_record(1).expect("record").get(0), Some(10.0));

    let critical = tlv_block(&[(9, EXTENSION_FLAG_CRITICAL, b"x")]);
    let bytes = with_numeric_extension(&build_enc5(), &critical);
    assert_eq!(
        expect_err(&bytes),
        DataError::UnsupportedExtensionTag { tag: 9 }
    );

    let mut bad_padding = valid_extension.clone();
    let value_end = 16 + 8 + 6;
    bad_padding[value_end] = 1;
    let bytes = with_numeric_extension(&build_enc5(), &bad_padding);
    assert_eq!(expect_err(&bytes), DataError::CorruptExtension);

    let mut wrong_version = valid_extension.clone();
    w16(&mut wrong_version, 8, 3);
    let bytes = with_numeric_extension(&build_enc5(), &wrong_version);
    assert_eq!(
        expect_err(&bytes),
        DataError::UnsupportedBankVersion { found: 3 }
    );

    // Required features and reserved tail bytes.
    let base = build_enc5();
    for feature in [1_u64, 1 << 33, u64::MAX] {
        let mut bytes = base.clone();
        w64(&mut bytes, BANK_BASE + 184, feature);
        reseal_numeric(&mut bytes);
        assert_eq!(
            expect_err(&bytes),
            DataError::UnsupportedFeature { feature }
        );
    }
    for offset in [192_usize, 200, 255] {
        let mut bytes = base.clone();
        bytes[BANK_BASE + offset] = 1;
        reseal_numeric(&mut bytes);
        assert_eq!(expect_err(&bytes), DataError::CorruptSection);
    }

    // Extension fields must be paired, aligned, inside the bank and valid TLV.
    for (ext_off, ext_len) in [
        (0_u64, 8_u64),
        (
            u64::from_le_bytes(
                base[BANK_BASE + 32..BANK_BASE + 40]
                    .try_into()
                    .expect("len"),
            ),
            0,
        ),
        (256, extension_len(&valid_extension)),
        (257, extension_len(&valid_extension)),
        (
            u64::from_le_bytes(
                base[BANK_BASE + 32..BANK_BASE + 40]
                    .try_into()
                    .expect("len"),
            ),
            16,
        ),
        (1 << 40, 16),
    ] {
        let mut bytes = base.clone();
        w64(&mut bytes, BANK_BASE + 168, ext_off);
        w64(&mut bytes, BANK_BASE + 176, ext_len);
        reseal_numeric(&mut bytes);
        assert_eq!(
            expect_err(&bytes),
            DataError::CorruptExtension,
            "ext_off={ext_off}, ext_len={ext_len}"
        );
    }

    // Old OCTNUM4 magic/version inside a v6 container is rejected typed.
    let mut old_magic = base.clone();
    old_magic[BANK_BASE..BANK_BASE + 8].copy_from_slice(b"OCTNUM4\0");
    reseal_numeric(&mut old_magic);
    assert_eq!(expect_err(&old_magic), DataError::CorruptSection);

    let mut old_version = base;
    w16(&mut old_version, BANK_BASE + 8, 4);
    reseal_numeric(&mut old_version);
    assert_eq!(
        expect_err(&old_version),
        DataError::UnsupportedBankVersion { found: 4 }
    );
}

fn extension_len(extension: &[u8]) -> u64 {
    extension.len() as u64
}
