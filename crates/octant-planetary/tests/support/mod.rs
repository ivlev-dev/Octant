//! A tiny in-memory `.octant` v2 + `term_schema = 5` builder for the tests.
//!
//! The IMCCE containers are licence-restricted and live outside the repository,
//! so the structural, batch and boundary tests build their own containers with
//! a handful of terms. The reference-value tests read the real ones when
//! `OCTANT_PLANETARY_DIR` (or `/tmp/opencode/planetary-out`) is present.

#![allow(dead_code)]

use octant_core::Frame;
use octant_data::ids::{
    CoordinateSystem, SeriesKind, TermSchema, TimeScale, Units, arg_set, param_set,
};
use octant_data::sha256;

/// One term of a synthetic bank.
#[derive(Clone, Copy, Debug)]
pub struct Term {
    /// Constant phase (rad).
    pub phase0: f64,
    /// Phase rate (rad per Julian millennium).
    pub phase1: f64,
    /// Sine amplitude.
    pub s: f64,
    /// Cosine amplitude.
    pub c: f64,
}

/// One section of a synthetic container.
#[derive(Clone, Debug)]
pub struct Section {
    /// Body id.
    pub body_id: u16,
    /// Coordinate 1..=6.
    pub coordinate: u8,
    /// Time power.
    pub alpha: u8,
    /// Validity start (JD TDB).
    pub validity_start: f64,
    /// Validity end (JD TDB).
    pub validity_end: f64,
    /// Terms.
    pub terms: Vec<Term>,
}

/// Builds a container from sections.
#[must_use]
pub fn build(theory_id: u16, arg_set_id: u8, param_set_id: u8, sections: &[Section]) -> Vec<u8> {
    build_with(theory_id, arg_set_id, param_set_id, sections, |_| {})
}

/// Builds the same sections with `term_schema = 6` (shared argument table).
///
/// Every body gets one `(phi0, phi1)` table, stored inside the bank of its
/// first section; the remaining sections repeat the absolute table offset.
#[must_use]
pub fn build_schema6(
    theory_id: u16,
    arg_set_id: u8,
    param_set_id: u8,
    sections: &[Section],
) -> Vec<u8> {
    const HEADER: usize = 128;
    const SECTION: usize = 112;

    // Per-body table plus the per-term index of every section.
    let mut tables: Vec<(u16, Vec<(f64, f64)>)> = Vec::new();
    let mut indices: Vec<Vec<u32>> = Vec::with_capacity(sections.len());
    for section in sections {
        if tables.last().map(|entry| entry.0) != Some(section.body_id) {
            tables.push((section.body_id, Vec::new()));
        }
        let table = &mut tables.last_mut().expect("a table was just pushed").1;
        let mut index = Vec::with_capacity(section.terms.len());
        for term in &section.terms {
            let slot = match table.iter().position(|&(p0, p1)| {
                p0.to_bits() == term.phase0.to_bits() && p1.to_bits() == term.phase1.to_bits()
            }) {
                Some(slot) => slot as u32,
                None => {
                    table.push((term.phase0, term.phase1));
                    (table.len() - 1) as u32
                }
            };
            index.push(slot);
        }
        indices.push(index);
    }

    let mut offsets: Vec<(usize, usize, u64, usize)> = Vec::with_capacity(sections.len());
    let mut body_args: Vec<(u16, u64, usize)> = Vec::new();
    let mut cursor = align(HEADER + SECTION * sections.len(), 64);
    for section in sections {
        let owner = body_args.last().map(|entry| entry.0) != Some(section.body_id);
        let arguments = tables
            .iter()
            .find(|entry| entry.0 == section.body_id)
            .map_or(0, |entry| entry.1.len());
        let args_offset = if owner {
            let offset = (cursor + 128) as u64;
            body_args.push((section.body_id, offset, arguments));
            offset
        } else {
            body_args.last().expect("a body owner exists").1
        };
        let length = bank_len6(section.terms.len(), owner.then_some(arguments));
        offsets.push((cursor, length, args_offset, arguments));
        cursor += length;
    }
    let total = align(cursor, 8);
    let mut bytes = vec![0_u8; total];

    bytes[0..8].copy_from_slice(b"OCTANT\0\0");
    write_u16(&mut bytes, 8, 2);
    write_u16(&mut bytes, 10, HEADER as u16);
    write_u32(&mut bytes, 12, 0x0102_0304);
    write_u16(&mut bytes, 20, theory_id);
    write_u64(&mut bytes, 24, total as u64);
    write_u64(&mut bytes, 32, HEADER as u64);
    write_u64(&mut bytes, 40, (SECTION * sections.len()) as u64);
    write_u32(&mut bytes, 48, sections.len() as u32);

    for (index, (section, &(offset, length, args_offset, arguments))) in
        sections.iter().zip(offsets.iter()).enumerate()
    {
        let table = HEADER + index * SECTION;
        let mut record = [0_u8; SECTION];
        write_u16(&mut record, 0, section.body_id);
        record[2] = Frame::HeliocentricEclipticJ2000.id();
        record[3] = CoordinateSystem::Elements.id();
        write_u16(&mut record, 4, Units::AuRadElements.id());
        record[6] = TimeScale::Tdb.id();
        record[7] = SeriesKind::Sine.id();
        write_u16(&mut record, 8, TermSchema::SharedLinearPhase.id());
        record[10] = section.alpha;
        record[11] = section.coordinate;
        write_f64(&mut record, 16, section.validity_start);
        write_f64(&mut record, 24, section.validity_end);
        write_u64(&mut record, 32, offset as u64);
        write_u64(&mut record, 40, length as u64);
        write_u64(&mut record, 48, section.terms.len() as u64);
        record[66] = arg_set_id;
        record[67] = param_set_id;
        write_u16(&mut record, 97, 0);
        bytes[table..table + SECTION].copy_from_slice(&record);

        let owner = sections[..index]
            .iter()
            .all(|other| other.body_id != section.body_id);
        let table_slice = if owner {
            Some(
                tables
                    .iter()
                    .find(|entry| entry.0 == section.body_id)
                    .map(|entry| entry.1.as_slice())
                    .expect("table"),
            )
        } else {
            None
        };
        write_bank6(
            &mut bytes[offset..offset + length],
            &section.terms,
            table_slice,
            &indices[index],
            args_offset,
            arguments,
        );
    }

    let digest = sha256(&bytes[HEADER..]);
    bytes[56..88].copy_from_slice(&digest);
    bytes
}

/// Bank length for a schema-6 bank.
#[must_use]
pub fn bank_len6(count: usize, arguments: Option<usize>) -> usize {
    let mut length = 128;
    if let Some(arguments) = arguments {
        length += arguments * 16;
    }
    for size in [8_usize, 8, 4] {
        length = align(length, 64);
        length += count * size;
    }
    align(length, 64)
}

fn write_bank6(
    buffer: &mut [u8],
    terms: &[Term],
    table: Option<&[(f64, f64)]>,
    index: &[u32],
    args_offset: u64,
    arguments: usize,
) {
    let count = terms.len();
    let mut cursor = 128;
    if let Some(table) = table {
        for (slot, &(phase0, phase1)) in table.iter().enumerate() {
            write_f64(buffer, cursor + slot * 8, phase0);
            write_f64(buffer, cursor + arguments * 8 + slot * 8, phase1);
        }
        cursor += arguments * 16;
    }
    let mut plane = |size: usize| {
        cursor = align(cursor, 64);
        let start = cursor;
        cursor += count * size;
        start
    };
    let sine = plane(8);
    let cosine = plane(8);
    let idx = plane(4);

    buffer[0..8].copy_from_slice(b"OCTBANK3");
    write_u64(buffer, 8, count as u64);
    write_u64(buffer, 16, args_offset);
    write_u32(buffer, 24, arguments as u32);
    write_u64(buffer, 32, sine as u64);
    write_u64(buffer, 40, cosine as u64);
    write_u64(buffer, 48, idx as u64);
    write_u64(buffer, 64, buffer.len() as u64);
    for (slot, term) in terms.iter().enumerate() {
        write_f64(buffer, sine + slot * 8, term.s);
        write_f64(buffer, cosine + slot * 8, term.c);
        buffer[idx + slot * 4..idx + slot * 4 + 4].copy_from_slice(&index[slot].to_le_bytes());
    }
}

/// Builds a container, letting the caller patch each section record.
///
/// The hook runs after the standard fields are written, so a test can corrupt
/// one field to exercise a validation error.
#[must_use]
pub fn build_with(
    theory_id: u16,
    arg_set_id: u8,
    param_set_id: u8,
    sections: &[Section],
    patch: impl Fn(&mut [u8]),
) -> Vec<u8> {
    const HEADER: usize = 128;
    const SECTION: usize = 112;

    let mut offsets = Vec::with_capacity(sections.len());
    let mut cursor = align(HEADER + SECTION * sections.len(), 64);
    for section in sections {
        let length = bank_len(section.terms.len());
        offsets.push((cursor, length));
        cursor += length;
    }
    let total = align(cursor, 8);
    let mut bytes = vec![0_u8; total];

    bytes[0..8].copy_from_slice(b"OCTANT\0\0");
    write_u16(&mut bytes, 8, 2);
    write_u16(&mut bytes, 10, HEADER as u16);
    write_u32(&mut bytes, 12, 0x0102_0304);
    write_u16(&mut bytes, 20, theory_id);
    write_u64(&mut bytes, 24, total as u64);
    write_u64(&mut bytes, 32, HEADER as u64);
    write_u64(&mut bytes, 40, (SECTION * sections.len()) as u64);
    write_u32(&mut bytes, 48, sections.len() as u32);

    for (index, (section, &(offset, length))) in sections.iter().zip(offsets.iter()).enumerate() {
        let table = HEADER + index * SECTION;
        let mut record = [0_u8; SECTION];
        write_u16(&mut record, 0, section.body_id);
        record[2] = Frame::HeliocentricEclipticJ2000.id();
        record[3] = CoordinateSystem::Elements.id();
        write_u16(&mut record, 4, Units::AuRadElements.id());
        record[6] = TimeScale::Tdb.id();
        record[7] = SeriesKind::Sine.id();
        write_u16(&mut record, 8, TermSchema::LinearPhase.id());
        record[10] = section.alpha;
        record[11] = section.coordinate;
        write_f64(&mut record, 16, section.validity_start);
        write_f64(&mut record, 24, section.validity_end);
        write_u64(&mut record, 32, offset as u64);
        write_u64(&mut record, 40, length as u64);
        write_u64(&mut record, 48, section.terms.len() as u64);
        record[64] = 0; // arg_count
        record[65] = 0; // coef_count
        record[66] = arg_set_id;
        record[67] = param_set_id;
        record[85] = 0; // arg_max_power
        write_u16(&mut record, 97, 0);
        patch(&mut record);
        bytes[table..table + SECTION].copy_from_slice(&record);
        write_bank(&mut bytes[offset..offset + length], &section.terms);
    }

    let digest = sha256(&bytes[HEADER..]);
    bytes[56..88].copy_from_slice(&digest);
    bytes
}

/// Bank length for `count` terms.
#[must_use]
pub fn bank_len(count: usize) -> usize {
    let mut length = 128;
    for _ in 0..4 {
        length = align(length, 64);
        length += count * 8;
    }
    align(length, 64)
}

fn write_bank(buffer: &mut [u8], terms: &[Term]) {
    let count = terms.len();
    let mut cursor = 128;
    let mut plane = || {
        cursor = align(cursor, 64);
        let start = cursor;
        cursor += count * 8;
        start
    };
    let phase0 = plane();
    let phase1 = plane();
    let sine = plane();
    let cosine = plane();

    buffer[0..8].copy_from_slice(b"OCTBANK2");
    write_u64(buffer, 8, count as u64);
    write_u64(buffer, 16, phase0 as u64);
    write_u64(buffer, 24, phase1 as u64);
    write_u64(buffer, 32, sine as u64);
    write_u64(buffer, 40, cosine as u64);
    write_u64(buffer, 48, 0);
    write_u64(buffer, 56, 0);
    write_u64(buffer, 64, buffer.len() as u64);
    for (index, term) in terms.iter().enumerate() {
        write_f64(buffer, phase0 + index * 8, term.phase0);
        write_f64(buffer, phase1 + index * 8, term.phase1);
        write_f64(buffer, sine + index * 8, term.s);
        write_f64(buffer, cosine + index * 8, term.c);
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

/// `arg_set` and `param_set` expected for a theory id.
#[must_use]
pub fn sets_for(theory_id: u16) -> (u8, u8) {
    match theory_id {
        7 => (arg_set::VSOP2013, param_set::INPOP10A),
        6 => (arg_set::VSOP2010, param_set::DE405),
        9 => (arg_set::TOP2013, param_set::INPOP10A),
        8 => (arg_set::TOP2010, param_set::DE405),
        _ => (arg_set::VSOP2013, param_set::INPOP10A),
    }
}

/// Theory constants used by the synthetic containers.
pub fn vsop2013() -> (u16, u8, u8) {
    (7, arg_set::VSOP2013, param_set::INPOP10A)
}

/// A validity window wide enough for the synthetic tests.
pub fn window() -> (f64, f64) {
    // Calendar years -4000..+8000, matching the documented VSOP2013 interval.
    (260_045.0, 4_643_045.0)
}

/// Six coordinate sections that describe a circular orbit at `a = 1` au.
///
/// A bank that only carries the mean longitude would make `ELLXYZ` degenerate
/// (`a = 0`), so the batch and boundary tests need a full element set.
#[must_use]
pub fn orbit(body_id: u16, validity_start: f64, validity_end: f64) -> Vec<Section> {
    let constant = |coordinate: u8, value: f64| Section {
        body_id,
        coordinate,
        alpha: 0,
        validity_start,
        validity_end,
        terms: vec![Term {
            phase0: 0.0,
            phase1: 0.0,
            s: 0.0,
            c: value,
        }],
    };
    vec![
        constant(1, 1.0),
        constant(2, 0.5),
        constant(3, 0.0),
        constant(4, 0.0),
        constant(5, 0.0),
        constant(6, 0.0),
    ]
}

/// Builds a one-body, one-section VSOP2013 container with `terms`.
#[must_use]
pub fn single_body(terms: Vec<Term>) -> Vec<u8> {
    let (theory, arg_set_id, param_set_id) = vsop2013();
    let (start, end) = window();
    build(
        theory,
        arg_set_id,
        param_set_id,
        &[Section {
            body_id: 1,
            coordinate: 2,
            alpha: 0,
            validity_start: start,
            validity_end: end,
            terms,
        }],
    )
}

/// Builds a container with one section per body, using the sets and the
/// documented windows of `theory_id`.
///
/// Sections are emitted in body-id order, which the reader requires.
#[must_use]
pub fn all_bodies(theory_id: u16, bodies: &[u16]) -> Vec<u8> {
    let (arg_set_id, param_set_id) = sets_for(theory_id);
    // An unknown id still needs plausible windows; the parser rejects the
    // theory itself, which is what the structural test exercises.
    let theory =
        octant_planetary::Theory::from_id(theory_id).unwrap_or(octant_planetary::Theory::Vsop2013);
    let mut sorted: Vec<u16> = bodies.to_vec();
    sorted.sort_unstable();
    let mut sections = Vec::with_capacity(sorted.len() * 6);
    for &body_id in &sorted {
        let body = octant_planetary::Body::from_id(body_id).expect("known body");
        let (start, end) = theory.validity_jd(body);
        sections.extend(orbit(body_id, start, end));
    }
    build(theory_id, arg_set_id, param_set_id, &sections)
}
