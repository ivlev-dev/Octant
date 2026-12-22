//! Test-only builder for valid `OCTAUX1` + `OCTPCK1` v6 containers.

#![allow(dead_code)]

use octant_data::ids::{BankKind, TermSchema};
use octant_data::{
    AUX_BANK_HEADER_LEN, AUX_BANK_MAGIC, AUX_BANK_VERSION, AUX_KIND_PCK_ORIENTATION,
    AUX_SCHEMA_PCK_ORIENTATION_V1, CHUNK_SIZE, ENDIANNESS_MARKER, FORMAT_VERSION_V6,
    HEADER_FLAG_CHUNKED_SHA256, HEADER_LEN, MAGIC, PCK_ANGLE_CONVENTION_SPICE_313,
    PCK_ANGLE_UNIT_RAD, PCK_BASE_FRAME_SCHEME_NAIF, PCK_DESCRIPTOR_LEN, PCK_PAYLOAD_HEADER_LEN,
    PCK_PAYLOAD_MAGIC, PCK_PAYLOAD_VERSION, PCK_REPRESENTATION_CHEBYSHEV_EULER, PCK_TIME_SCALE_TDB,
    ROOT_DOMAIN, SECTION_LEN,
};

pub const JD_J2000: f64 = 2_451_545.0;
pub const BANK_OFFSET: usize = HEADER_LEN + SECTION_LEN;
pub const PCK_OFFSET: usize = BANK_OFFSET + AUX_BANK_HEADER_LEN;
pub const DESCRIPTORS_OFFSET: usize = PCK_OFFSET + PCK_PAYLOAD_HEADER_LEN;
pub const FIRST_RECORDS_OFFSET: usize = DESCRIPTORS_OFFSET + PCK_DESCRIPTOR_LEN;

pub fn jd_from_et(et: f64) -> f64 {
    JD_J2000 + et / 86_400.0
}

pub fn et_from_jd(jd: f64) -> f64 {
    (jd - JD_J2000) * 86_400.0
}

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

pub fn r64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().expect("u64"))
}

pub fn rf64(bytes: &[u8], offset: usize) -> f64 {
    f64::from_le_bytes(bytes[offset..offset + 8].try_into().expect("f64"))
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
    let chunk_table_offset = r64(bytes, 120) as usize;
    seal_v6(bytes, chunk_table_offset);
}

#[derive(Clone, Debug)]
pub struct SegmentSpec {
    pub body_id: i32,
    pub frame_class_id: i32,
    pub base_frame_id: i32,
    pub base_frame_scheme: u8,
    pub start_et: f64,
    pub interval_et: f64,
    pub record_count: u32,
    pub degree: u16,
    pub records: Vec<f64>,
}

impl SegmentSpec {
    pub fn new(
        body_id: i32,
        frame_class_id: i32,
        base_frame_id: i32,
        start_et: f64,
        interval_et: f64,
        record_count: u32,
        degree: u16,
    ) -> Self {
        let values_per_record = 3 * (usize::from(degree) + 1);
        let records = vec![0.0; record_count as usize * values_per_record];
        Self {
            body_id,
            frame_class_id,
            base_frame_id,
            base_frame_scheme: PCK_BASE_FRAME_SCHEME_NAIF,
            start_et,
            interval_et,
            record_count,
            degree,
            records,
        }
    }

    pub fn end_et(&self) -> f64 {
        self.start_et + self.interval_et * f64::from(self.record_count)
    }

    pub fn with_scheme(mut self, scheme: u8) -> Self {
        self.base_frame_scheme = scheme;
        self
    }

    pub fn with_records(mut self, records: Vec<f64>) -> Self {
        self.records = records;
        self
    }

    pub fn coefficient_index(&self, record: u32, angle: usize, k: usize) -> usize {
        let coefficients = usize::from(self.degree) + 1;
        (record as usize * 3 + angle) * coefficients + k
    }

    pub fn set(&mut self, record: u32, angle: usize, k: usize, value: f64) {
        let index = self.coefficient_index(record, angle, k);
        self.records[index] = value;
    }

    pub fn set_constant(&mut self, record: u32, angles: [f64; 3]) {
        for (angle, value) in angles.into_iter().enumerate() {
            self.set(record, angle, 0, value);
        }
    }
}

pub fn build_pck_payload(segments: &[SegmentSpec]) -> Vec<u8> {
    assert!(!segments.is_empty());
    let descriptors_off = PCK_PAYLOAD_HEADER_LEN;
    let descriptors_len = segments.len() * PCK_DESCRIPTOR_LEN;
    let records_off = descriptors_off + descriptors_len;
    let mut offsets = Vec::with_capacity(segments.len());
    let mut cursor = records_off;
    for segment in segments {
        let offset = align(cursor, 64);
        offsets.push(offset);
        let stride = 24 * (usize::from(segment.degree) + 1);
        cursor = offset + segment.record_count as usize * stride;
    }
    let data_len = cursor;
    let mut data = vec![0_u8; data_len];

    data[..8].copy_from_slice(&PCK_PAYLOAD_MAGIC);
    w16(&mut data, 8, PCK_PAYLOAD_VERSION);
    w16(&mut data, 10, PCK_PAYLOAD_HEADER_LEN as u16);
    w32(&mut data, 12, 0);
    w16(&mut data, 16, PCK_REPRESENTATION_CHEBYSHEV_EULER);
    w16(&mut data, 18, PCK_ANGLE_CONVENTION_SPICE_313);
    w16(&mut data, 20, PCK_TIME_SCALE_TDB);
    w16(&mut data, 22, PCK_ANGLE_UNIT_RAD);
    w32(&mut data, 24, segments.len() as u32);
    let total_records: u64 = segments
        .iter()
        .map(|segment| u64::from(segment.record_count))
        .sum();
    w32(&mut data, 28, total_records as u32);
    let min_start = segments
        .iter()
        .map(|segment| segment.start_et)
        .fold(f64::INFINITY, f64::min);
    let max_end = segments
        .iter()
        .map(SegmentSpec::end_et)
        .fold(f64::NEG_INFINITY, f64::max);
    wf64(&mut data, 32, min_start);
    wf64(&mut data, 40, max_end);
    w64(&mut data, 48, descriptors_off as u64);
    w64(&mut data, 56, descriptors_len as u64);
    w64(&mut data, 64, records_off as u64);
    w64(&mut data, 72, (data_len - records_off) as u64);

    for (index, segment) in segments.iter().enumerate() {
        let descriptor = descriptors_off + index * PCK_DESCRIPTOR_LEN;
        wi32(&mut data, descriptor, segment.body_id);
        wi32(&mut data, descriptor + 4, segment.frame_class_id);
        wi32(&mut data, descriptor + 8, segment.base_frame_id);
        data[descriptor + 12] = segment.base_frame_scheme;
        data[descriptor + 13] = 0;
        w16(&mut data, descriptor + 14, 0);
        wf64(&mut data, descriptor + 16, segment.start_et);
        wf64(&mut data, descriptor + 24, segment.end_et());
        wf64(&mut data, descriptor + 32, segment.interval_et);
        w64(&mut data, descriptor + 40, offsets[index] as u64);
        w32(&mut data, descriptor + 48, segment.record_count);
        w16(&mut data, descriptor + 52, segment.degree);
        w16(&mut data, descriptor + 54, 0);
        w64(&mut data, descriptor + 56, 0);

        let stride = 24 * (usize::from(segment.degree) + 1);
        let values_per_record = 3 * (usize::from(segment.degree) + 1);
        assert_eq!(
            segment.records.len(),
            segment.record_count as usize * values_per_record
        );
        for (record_index, chunk) in segment.records.chunks_exact(values_per_record).enumerate() {
            let base = offsets[index] + record_index * stride;
            for (value_index, value) in chunk.iter().enumerate() {
                wf64(&mut data, base + value_index * 8, *value);
            }
        }
    }
    data
}

pub fn build_aux_bank(payload: &[u8]) -> Vec<u8> {
    let data_off = AUX_BANK_HEADER_LEN;
    let mut out = vec![0_u8; data_off + payload.len()];
    out[data_off..].copy_from_slice(payload);
    let bank_len = align(out.len(), 64);
    out.resize(bank_len, 0);

    out[..8].copy_from_slice(&AUX_BANK_MAGIC);
    w16(&mut out, 8, AUX_BANK_VERSION);
    w16(&mut out, 10, AUX_BANK_HEADER_LEN as u16);
    w16(&mut out, 12, BankKind::AuxTable.id() as u16);
    w16(&mut out, 14, AUX_KIND_PCK_ORIENTATION);
    w16(&mut out, 16, AUX_SCHEMA_PCK_ORIENTATION_V1);
    w16(&mut out, 18, 0);
    let row_count = if payload.len() >= PCK_PAYLOAD_HEADER_LEN {
        r32(payload, 28)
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

pub fn reference_chebyshev(coeffs: &[f64], u: f64) -> (f64, f64) {
    let c0 = coeffs.first().copied().unwrap_or(0.0);
    let mut value = c0;
    let mut derivative = 0.0;
    if coeffs.len() > 1 {
        let mut t_prev = 1.0_f64;
        let mut t = u;
        let mut dt_prev = 0.0_f64;
        let mut dt = 1.0_f64;
        value += coeffs[1] * t;
        derivative += coeffs[1] * dt;
        for &coefficient in &coeffs[2..] {
            let t_next = 2.0 * u * t - t_prev;
            let dt_next = 2.0 * t + 2.0 * u * dt - dt_prev;
            value += coefficient * t_next;
            derivative += coefficient * dt_next;
            t_prev = t;
            t = t_next;
            dt_prev = dt;
            dt = dt_next;
        }
    }
    (value, derivative)
}

pub fn mat_mul(left: [[f64; 3]; 3], right: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = [[0.0_f64; 3]; 3];
    for row in 0..3 {
        for column in 0..3 {
            let mut sum = 0.0;
            for k in 0..3 {
                sum += left[row][k] * right[k][column];
            }
            out[row][column] = sum;
        }
    }
    out
}

pub fn reference_euler_matrix(phi: f64, theta: f64, psi: f64) -> [[f64; 3]; 3] {
    let (sp, cp) = phi.sin_cos();
    let (st, ct) = theta.sin_cos();
    let (ss, cs) = psi.sin_cos();
    let rz_phi = [[cp, sp, 0.0], [-sp, cp, 0.0], [0.0, 0.0, 1.0]];
    let rx_theta = [[1.0, 0.0, 0.0], [0.0, ct, st], [0.0, -st, ct]];
    let rz_psi = [[cs, ss, 0.0], [-ss, cs, 0.0], [0.0, 0.0, 1.0]];
    mat_mul(rz_psi, mat_mul(rx_theta, rz_phi))
}

pub fn reference_euler_rate(
    phi: f64,
    theta: f64,
    psi: f64,
    dphi: f64,
    dtheta: f64,
    dpsi: f64,
) -> [[f64; 3]; 3] {
    let (sp, cp) = phi.sin_cos();
    let (st, ct) = theta.sin_cos();
    let (ss, cs) = psi.sin_cos();
    let rz_phi = [[cp, sp, 0.0], [-sp, cp, 0.0], [0.0, 0.0, 1.0]];
    let rx_theta = [[1.0, 0.0, 0.0], [0.0, ct, st], [0.0, -st, ct]];
    let rz_psi = [[cs, ss, 0.0], [-ss, cs, 0.0], [0.0, 0.0, 1.0]];
    let drz_phi = [[-sp, cp, 0.0], [-cp, -sp, 0.0], [0.0, 0.0, 0.0]];
    let drx_theta = [[0.0, 0.0, 0.0], [0.0, -st, ct], [0.0, -ct, -st]];
    let drz_psi = [[-ss, cs, 0.0], [-cs, -ss, 0.0], [0.0, 0.0, 0.0]];
    let term_psi = mat_mul(mat_mul(drz_psi, rx_theta), rz_phi);
    let term_theta = mat_mul(mat_mul(rz_psi, drx_theta), rz_phi);
    let term_phi = mat_mul(mat_mul(rz_psi, rx_theta), drz_phi);
    let mut out = [[0.0_f64; 3]; 3];
    for row in 0..3 {
        for column in 0..3 {
            out[row][column] = term_psi[row][column] * dpsi
                + term_theta[row][column] * dtheta
                + term_phi[row][column] * dphi;
        }
    }
    out
}

pub fn max_abs_diff(left: [[f64; 3]; 3], right: [[f64; 3]; 3]) -> f64 {
    let mut value = 0.0_f64;
    for row in 0..3 {
        for column in 0..3 {
            let diff = (left[row][column] - right[row][column]).abs();
            if diff > value {
                value = diff;
            }
        }
    }
    value
}

pub fn build_container(segments: &[SegmentSpec]) -> Vec<u8> {
    let payload = build_pck_payload(segments);
    let bank = build_aux_bank(&payload);
    let coverage_start = rf64(&payload, 32);
    let coverage_end = rf64(&payload, 40);
    let validity = (
        JD_J2000 + coverage_start / 86_400.0,
        JD_J2000 + coverage_end / 86_400.0,
    );
    let row_count = r32(&payload, 28);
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

    let section = HEADER_LEN;
    w16(&mut bytes, section + 8, TermSchema::UniversalV6.id());
    bytes[section + 10] = BankKind::AuxTable.id();
    wf64(&mut bytes, section + 16, validity.0);
    wf64(&mut bytes, section + 24, validity.1);
    w64(&mut bytes, section + 32, BANK_OFFSET as u64);
    w64(&mut bytes, section + 40, bank_len as u64);
    w64(&mut bytes, section + 48, u64::from(row_count));
    w32(&mut bytes, section + 64, 4);
    w16(&mut bytes, section + 68, 3);

    bytes[BANK_OFFSET..BANK_OFFSET + bank_len].copy_from_slice(&bank);
    seal_v6(&mut bytes, chunk_table_offset);
    bytes
}
