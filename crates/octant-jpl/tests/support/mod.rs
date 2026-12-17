//! Test builder for minimal valid schema-7 containers.

#![allow(dead_code)]

use octant_data::{Verify, sha256};

pub const JD_J2000: f64 = 2_451_545.0;

pub fn et_to_jd(seconds: f64) -> f64 {
    JD_J2000 + seconds / 86_400.0
}

pub fn jd_to_et(jd: f64) -> f64 {
    (jd - JD_J2000) * 86_400.0
}

#[derive(Clone, Debug)]
pub struct TestRecord {
    pub midpoint: f64,
    pub radius: f64,
    pub position: [Vec<f64>; 3],
    pub velocity: Option<[Vec<f64>; 3]>,
}

impl TestRecord {
    pub fn position(midpoint: f64, radius: f64, position: [Vec<f64>; 3]) -> Self {
        Self {
            midpoint,
            radius,
            position,
            velocity: None,
        }
    }

    pub fn position_velocity(
        midpoint: f64,
        radius: f64,
        position: [Vec<f64>; 3],
        velocity: [Vec<f64>; 3],
    ) -> Self {
        Self {
            midpoint,
            radius,
            position,
            velocity: Some(velocity),
        }
    }
}

#[derive(Clone, Debug)]
pub struct TestGroup {
    pub body_id: u16,
    pub series_id: u16,
    pub target: i32,
    pub center: i32,
    pub records: Vec<TestRecord>,
}

impl TestGroup {
    pub fn new(
        body_id: u16,
        series_id: u16,
        target: i32,
        center: i32,
        records: Vec<TestRecord>,
    ) -> Self {
        Self {
            body_id,
            series_id,
            target,
            center,
            records,
        }
    }
}

fn align(value: usize, alignment: usize) -> usize {
    value.div_ceil(alignment) * alignment
}

fn write_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn write_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn write_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn write_f64(bytes: &mut [u8], offset: usize, value: f64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

/// Builds a valid schema-7 container with no metadata.
///
/// Groups must already be in strictly increasing `(body_id, 1, series_id, 0)`
/// order; records within a group must be sorted and non-overlapping.
pub fn build_container(groups: &[TestGroup]) -> Vec<u8> {
    let table_len = groups.len() * 112;
    let table_end = 128 + table_len;
    let mut out = vec![0_u8; table_end];
    let mut sections = Vec::new();

    for group in groups {
        let bank_offset = align(out.len(), 64);
        out.resize(bank_offset, 0);
        let records_rel = 192_usize;
        let records_len = group.records.len() * 64;
        let descriptors_start = bank_offset + records_rel;
        out.resize(descriptors_start + records_len, 0);
        for (index, record) in group.records.iter().enumerate() {
            let pos_offset = align(out.len(), 64);
            out.resize(pos_offset, 0);
            for component in &record.position {
                for value in component {
                    out.extend_from_slice(&value.to_le_bytes());
                }
            }
            let pos_rel = pos_offset - bank_offset;
            let (vel_rel, vel_count) = match &record.velocity {
                Some(velocity) => {
                    let vel_offset = align(out.len(), 64);
                    out.resize(vel_offset, 0);
                    for component in velocity {
                        for value in component {
                            out.extend_from_slice(&value.to_le_bytes());
                        }
                    }
                    (vel_offset - bank_offset, record.position[0].len())
                }
                None => (0, 0),
            };
            let descriptor = descriptors_start + index * 64;
            write_f64(&mut out, descriptor, record.midpoint);
            write_f64(&mut out, descriptor + 8, record.radius);
            write_u64(&mut out, descriptor + 16, pos_rel as u64);
            write_u64(&mut out, descriptor + 24, vel_rel as u64);
            write_u32(&mut out, descriptor + 32, record.position[0].len() as u32);
            write_u32(&mut out, descriptor + 36, vel_count as u32);
        }
        let bank_end = align(out.len(), 64);
        out.resize(bank_end, 0);
        let bank_len = bank_end - bank_offset;
        let bank = &mut out[bank_offset..bank_end];
        bank[..8].copy_from_slice(b"OCTCHEB1");
        write_u16(bank, 8, 1);
        write_u16(bank, 10, 192);
        write_u32(bank, 12, 0);
        bank[16..20].copy_from_slice(&group.target.to_le_bytes());
        bank[20..24].copy_from_slice(&group.center.to_le_bytes());
        write_u64(bank, 24, group.records.len() as u64);
        write_u64(bank, 32, records_rel as u64);
        write_u64(bank, 40, records_len as u64);
        write_u64(bank, 48, bank_len as u64);

        let first = &group.records[0];
        let last = &group.records[group.records.len() - 1];
        sections.push((
            group,
            bank_offset,
            bank_len,
            et_to_jd(first.midpoint - first.radius),
            et_to_jd(last.midpoint + last.radius),
        ));
    }

    let total_len = align(out.len(), 8);
    out.resize(total_len, 0);
    for (index, (group, bank_offset, bank_len, start, end)) in sections.iter().enumerate() {
        let base = 128 + index * 112;
        write_u16(&mut out, base, group.body_id);
        out[base + 2] = 5;
        out[base + 3] = 1;
        write_u16(&mut out, base + 4, 3);
        out[base + 6] = 1;
        out[base + 7] = 4;
        write_u16(&mut out, base + 8, 7);
        out[base + 10] = 0;
        out[base + 11] = 1;
        write_u16(&mut out, base + 12, 0);
        write_f64(&mut out, base + 16, *start);
        write_f64(&mut out, base + 24, *end);
        write_u64(&mut out, base + 32, *bank_offset as u64);
        write_u64(&mut out, base + 40, *bank_len as u64);
        write_u64(&mut out, base + 48, group.records.len() as u64);
        write_u16(&mut out, base + 97, group.series_id);
        out[base + 99] = 3;
        out[base + 100] = 4;
    }

    let payload = sha256(&out[128..]);
    out[..8].copy_from_slice(b"OCTANT\0\0");
    write_u16(&mut out, 8, 3);
    write_u16(&mut out, 10, 128);
    write_u32(&mut out, 12, 0x0102_0304);
    write_u32(&mut out, 16, 0);
    write_u16(&mut out, 20, 12);
    write_u64(&mut out, 24, total_len as u64);
    write_u64(&mut out, 32, 128);
    write_u64(&mut out, 40, table_len as u64);
    write_u32(&mut out, 48, groups.len() as u32);
    out[56..88].copy_from_slice(&payload);
    out
}

pub fn assert_valid(bytes: &[u8]) {
    octant_data::Container::parse(bytes, Verify::Payload).expect("valid fixture container");
}
