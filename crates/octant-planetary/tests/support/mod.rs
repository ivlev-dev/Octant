//! A tiny in-memory `.octant` v6 + `term_schema = 9` builder for the tests.
//!
//! The builder writes the canonical v6 bank: a 192-byte `OCTBANK5`
//! header (`bank_version = 5`), one body-level `(phi0, phi1)` table, `u16`
//! argument indices, an interleaved `[S_i, C_i]` pair plane when both
//! amplitudes are present, and logical zero flags when one plane is all zero.
//! That is exactly the layout `cargo xtask planetary convert` produces by
//! default. [`Layout::SoA`] and [`Layout::ExplicitZeros`] force separate `S`/`C`
//! planes to test the other accepted v6 layouts.
//!
//! The IMCCE containers are licence-restricted and live outside the repository,
//! so the structural, batch and boundary tests build their own containers with
//! a handful of terms. The reference-value tests read the real ones when
//! `OCTANT_PLANETARY_DIR` is present.

#![allow(dead_code)]

use octant_core::Frame;
use octant_data::ids::{
    CoordinateSystem, SeriesKind, TermSchema, TimeScale, Units, arg_set, param_set,
};
use octant_data::{
    ANALYTICAL_BANK_MAGIC, BANK_FLAG_INTERLEAVED_SC, BANK_FLAG_LINEAR, BANK_FLAG_SHARED_TABLE,
    BANK_FLAG_ZERO_C, BANK_FLAG_ZERO_S, CHUNK_SIZE, FORMAT_VERSION_V6, HEADER_FLAG_CHUNKED_SHA256,
    ROOT_DOMAIN, SCHEMA6_BANK_VERSION, sha256,
};

/// Analytical bank header length (192 bytes).
const BANK6_HEADER: usize = 192;
/// Bank flag: linear `S`/`C` terms.
const BANK_FLAG_LINEAR_SHARED: u64 = BANK_FLAG_LINEAR | BANK_FLAG_SHARED_TABLE;
/// Section `time_unit`: Julian millennium.
const TIME_UNIT_MILLENNIUM: u8 = 1;
/// Section `bank_mode`: linear shared.
const BANK_MODE_LINEAR_SHARED: u8 = 1;

/// Which v6 amplitude layout the builder writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Canonical xtask layout: interleaved pair plane when both `S` and `C`
    /// are nonzero, logical zero flags otherwise.
    Canonical,
    /// Separate `S`/`C` planes with logical zero flags for all-zero planes.
    SoA,
    /// Separate `S`/`C` planes with explicit stored zeros and no zero flags.
    ExplicitZeros,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConcreteLayout {
    Interleaved,
    SoA { zero_s: bool, zero_c: bool },
}

impl ConcreteLayout {
    fn of(terms: &[Term], layout: Layout) -> Self {
        let zero_s = terms.iter().all(|term| term.s == 0.0);
        let zero_c = terms.iter().all(|term| term.c == 0.0);
        match layout {
            Layout::Canonical if !zero_s && !zero_c => Self::Interleaved,
            Layout::Canonical | Layout::SoA => Self::SoA { zero_s, zero_c },
            Layout::ExplicitZeros => Self::SoA {
                zero_s: false,
                zero_c: false,
            },
        }
    }
}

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

/// Builds a canonical v6 container from sections.
#[must_use]
pub fn build(theory_id: u16, arg_set_id: u8, param_set_id: u8, sections: &[Section]) -> Vec<u8> {
    build_with(theory_id, arg_set_id, param_set_id, sections, |_| {})
}

/// Builds a canonical container, letting the caller patch each section record.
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
    build_with_layout(
        theory_id,
        arg_set_id,
        param_set_id,
        sections,
        Layout::Canonical,
        patch,
    )
}

/// Builds a container with an explicit v6 amplitude layout.
#[must_use]
pub fn build_with_layout(
    theory_id: u16,
    arg_set_id: u8,
    param_set_id: u8,
    sections: &[Section],
    layout: Layout,
    patch: impl Fn(&mut [u8]),
) -> Vec<u8> {
    const HEADER: usize = 128;
    const SECTION: usize = 128;

    // Per-body table plus the per-term index of every section.
    let mut tables: Vec<(u16, Vec<(f64, f64)>)> = Vec::new();
    let mut indices: Vec<Vec<u16>> = Vec::with_capacity(sections.len());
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
                Some(slot) => slot,
                None => {
                    table.push((term.phase0, term.phase1));
                    table.len() - 1
                }
            };
            index.push(u16::try_from(slot).expect("argument table fits u16"));
        }
        indices.push(index);
    }

    let layouts: Vec<ConcreteLayout> = sections
        .iter()
        .map(|section| ConcreteLayout::of(&section.terms, layout))
        .collect();
    let mut offsets: Vec<(usize, usize, u64, usize)> = Vec::with_capacity(sections.len());
    let mut body_args: Vec<(u16, u64, usize)> = Vec::new();
    let mut cursor = align(HEADER + SECTION * sections.len(), 64);
    for (index, section) in sections.iter().enumerate() {
        let owner = body_args.last().map(|entry| entry.0) != Some(section.body_id);
        let arguments = tables
            .iter()
            .find(|entry| entry.0 == section.body_id)
            .map_or(0, |entry| entry.1.len());
        let args_offset = if owner {
            let offset = (cursor + BANK6_HEADER) as u64;
            body_args.push((section.body_id, offset, arguments));
            offset
        } else {
            body_args.last().expect("a body owner exists").1
        };
        let length = bank_len_layout(
            section.terms.len(),
            owner.then_some(arguments),
            layouts[index],
        );
        offsets.push((cursor, length, args_offset, arguments));
        cursor += length;
    }
    let content_len = align(cursor, 64);
    let mut bytes = vec![0_u8; content_len];

    bytes[0..8].copy_from_slice(b"OCTANT\0\0");
    write_u16(&mut bytes, 8, FORMAT_VERSION_V6);
    write_u16(&mut bytes, 10, HEADER as u16);
    write_u32(&mut bytes, 12, 0x0102_0304);
    write_u16(&mut bytes, 20, theory_id);
    write_u64(&mut bytes, 24, content_len as u64);
    write_u64(&mut bytes, 32, HEADER as u64);
    write_u64(&mut bytes, 40, (SECTION * sections.len()) as u64);
    write_u32(&mut bytes, 48, sections.len() as u32);

    for (index, (section, &(offset, length, args_offset, arguments))) in
        sections.iter().zip(offsets.iter()).enumerate()
    {
        let table = HEADER + index * SECTION;
        let mut record = [0_u8; SECTION];
        write_u16(&mut record, 0, section.body_id);
        record[2] = 0; // frame_scheme: Octant legacy frame id
        record[3] = CoordinateSystem::Elements.id();
        write_u16(&mut record, 4, Units::AuRadElements.id());
        record[6] = TimeScale::Tdb.id();
        record[7] = SeriesKind::Sine.id();
        write_u16(&mut record, 8, TermSchema::UniversalV6.id());
        record[10] = octant_data::ids::BankKind::Analytical.id();
        record[11] = section.coordinate;
        write_u32(
            &mut record,
            12,
            u32::from(Frame::HeliocentricEclipticJ2000.id()),
        );
        write_f64(&mut record, 16, section.validity_start);
        write_f64(&mut record, 24, section.validity_end);
        write_u64(&mut record, 32, offset as u64);
        write_u64(&mut record, 40, length as u64);
        write_u64(&mut record, 48, section.terms.len() as u64);
        // target = 0, center = 0, series_id = 0.
        write_u16(&mut record, 68, u16::from(BANK_MODE_LINEAR_SHARED));
        record[70] = section.alpha;
        record[71] = TIME_UNIT_MILLENNIUM;
        // flags, arg_count, coef_count remain zero.
        record[82] = arg_set_id;
        record[83] = param_set_id;
        // arg_ids, arg_max_power, calibration and has_period remain zero.
        patch(&mut record);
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
            layouts[index],
        );
    }

    seal_v6(&mut bytes, content_len);
    bytes
}

/// Bank length for a canonical v6 shared bank with both planes present
/// (interleaved pair layout), including alignment and padding.
#[must_use]
pub fn bank_len6(count: usize, arguments: Option<usize>) -> usize {
    bank_len_layout(count, arguments, ConcreteLayout::Interleaved)
}

fn bank_len_layout(count: usize, arguments: Option<usize>, layout: ConcreteLayout) -> usize {
    let mut length = BANK6_HEADER;
    if let Some(arguments) = arguments {
        length += arguments * 16;
    }
    match layout {
        ConcreteLayout::Interleaved => {
            length = align(length, 64);
            length += count * 16;
        }
        ConcreteLayout::SoA { zero_s, zero_c } => {
            if !zero_s {
                length = align(length, 64);
                length += count * 8;
            }
            if !zero_c {
                length = align(length, 64);
                length += count * 8;
            }
        }
    }
    length = align(length, 64);
    length += count * 2;
    align(length, 64)
}

fn write_bank6(
    buffer: &mut [u8],
    terms: &[Term],
    table: Option<&[(f64, f64)]>,
    index: &[u16],
    args_offset: u64,
    arguments: usize,
    layout: ConcreteLayout,
) {
    let count = terms.len();
    let mut cursor = BANK6_HEADER;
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
        cursor += size;
        start
    };
    let (flags, sine_offset, cosine_offset) = match layout {
        ConcreteLayout::Interleaved => {
            let pair = plane(count * 16);
            for (slot, term) in terms.iter().enumerate() {
                write_f64(buffer, pair + slot * 16, term.s);
                write_f64(buffer, pair + slot * 16 + 8, term.c);
            }
            (BANK_FLAG_LINEAR_SHARED | BANK_FLAG_INTERLEAVED_SC, pair, 0)
        }
        ConcreteLayout::SoA { zero_s, zero_c } => {
            let mut flags = BANK_FLAG_LINEAR_SHARED;
            let sine = if zero_s {
                flags |= BANK_FLAG_ZERO_S;
                0
            } else {
                let start = plane(count * 8);
                for (slot, term) in terms.iter().enumerate() {
                    write_f64(buffer, start + slot * 8, term.s);
                }
                start
            };
            let cosine = if zero_c {
                flags |= BANK_FLAG_ZERO_C;
                0
            } else {
                let start = plane(count * 8);
                for (slot, term) in terms.iter().enumerate() {
                    write_f64(buffer, start + slot * 8, term.c);
                }
                start
            };
            (flags, sine, cosine)
        }
    };
    let idx = plane(count * 2);

    buffer[0..8].copy_from_slice(&ANALYTICAL_BANK_MAGIC);
    write_u64(buffer, 8, flags);
    write_u64(buffer, 16, count as u64);
    write_u64(buffer, 24, args_offset);
    write_u64(buffer, 32, arguments as u64);
    write_u64(buffer, 40, sine_offset as u64);
    write_u64(buffer, 48, cosine_offset as u64);
    write_u64(buffer, 56, idx as u64);
    write_u64(buffer, 136, buffer.len() as u64);
    write_u16(buffer, 144, SCHEMA6_BANK_VERSION);
    for (slot, &slot_index) in index.iter().enumerate() {
        write_u16(buffer, idx + slot * 2, slot_index);
    }
}

fn align(value: usize, alignment: usize) -> usize {
    value.div_ceil(alignment) * alignment
}

fn chunk_digests_v6(bytes: &[u8], chunk_table_offset: usize) -> Vec<[u8; 32]> {
    let mut digests = Vec::new();
    let mut start = 128usize;
    while start < chunk_table_offset {
        let end = (start + CHUNK_SIZE).min(chunk_table_offset);
        digests.push(sha256(&bytes[start..end]));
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
    sha256(&data)
}

fn seal_v6(bytes: &mut Vec<u8>, chunk_table_offset: usize) {
    let hashed_len = chunk_table_offset as u64 - 128u64;
    let digests = chunk_digests_v6(bytes, chunk_table_offset);
    let total_len = (chunk_table_offset + digests.len() * 32).div_ceil(64) * 64;
    bytes.resize(total_len, 0);
    for (index, digest) in digests.iter().enumerate() {
        let base = chunk_table_offset + index * 32;
        bytes[base..base + 32].copy_from_slice(digest);
    }
    let root = root_digest_v6(hashed_len, &digests);
    bytes[56..88].copy_from_slice(&root);
    write_u64(bytes, 24, total_len as u64);
    write_u64(bytes, 120, chunk_table_offset as u64);
    let flags = u32::from_le_bytes(bytes[16..20].try_into().expect("flags"));
    write_u32(bytes, 16, flags | HEADER_FLAG_CHUNKED_SHA256);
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

/// Builds a single-section VSOP2013 container with a chosen layout.
#[must_use]
pub fn single_body_layout(terms: Vec<Term>, layout: Layout) -> Vec<u8> {
    let (theory, arg_set_id, param_set_id) = vsop2013();
    let (start, end) = window();
    build_with_layout(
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
        layout,
        |_| {},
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
