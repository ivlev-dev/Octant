//! Writer and reader for `.octant` v2 containers with planetary term banks.
//!
//! The container machinery (header, section table, schema-6 banks, checksums)
//! lives in [`crate::container6`]; this module maps the planetary theory data
//! onto it and keeps the historical layout selector.

use crate::container6::{self, BankData, BankRevision, LinearTerm, SectionInput, SectionSpec};
use crate::planetary::parse::BodyData;
use crate::planetary::theory::{self, Theory};

pub use crate::container6::{
    BANK_MODE_LINEAR_SHARED, BuiltContainer, ContainerView, HEADER_LEN, SCHEMA6_BANK_HEADER_LEN,
    SHARED_BANK_HEADER_LEN, SectionView, TIME_UNIT_MILLENNIUM,
};

/// Term layout of a container bank.
///
/// Schema 6 revision 2 is the only layout the converter writes; revision 1 is
/// read so that a legacy container can still be inspected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Schema 6 revision 2 (canonical): 192-byte `OCTBANK3` bank with
    /// `bank_version = 2`, one shared `phi0`/`phi1` table per body plus
    /// per-term `S`, `C` and a `u32` argument index (20 bytes per term plus
    /// 16 bytes per distinct argument).
    Schema6,
    /// Schema 6 revision 1 (legacy): 128-byte `OCTBANK3` bank with no
    /// `bank_version`; read only, `convert` never writes it.
    Schema6Rev1,
}

impl Layout {
    /// Container `term_schema` identifier.
    #[must_use]
    pub const fn schema(self) -> u16 {
        theory::container::TERM_SCHEMA_SHARED
    }

    /// Resolves a `term_schema` identifier.
    ///
    /// Schema 6 resolves to the canonical revision 2; use [`detect_layout`] on
    /// a container to tell revision 2 from the legacy revision 1.
    #[allow(dead_code)]
    #[must_use]
    pub const fn from_schema(schema: u16) -> Option<Self> {
        match schema {
            value if value == theory::container::TERM_SCHEMA_SHARED => Some(Self::Schema6),
            _ => None,
        }
    }

    /// True for the legacy schema-6 revision 1.
    #[must_use]
    pub const fn is_rev1(self) -> bool {
        matches!(self, Self::Schema6Rev1)
    }

    /// Schema-6 bank header length of this layout.
    #[must_use]
    pub const fn bank_header_len(self) -> usize {
        if self.is_rev1() {
            SHARED_BANK_HEADER_LEN
        } else {
            SCHEMA6_BANK_HEADER_LEN
        }
    }

    /// CLI/`dump` name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Schema6 => "schema6 rev2",
            Self::Schema6Rev1 => "schema6 rev1",
        }
    }

    const fn revision(self) -> BankRevision {
        match self {
            Self::Schema6 => BankRevision::Rev2,
            Self::Schema6Rev1 => BankRevision::Rev1,
        }
    }
}

/// Builds the container for one theory with the canonical revision-2 layout.
#[cfg(test)]
pub fn build(
    theory: &Theory,
    bodies: &[BodyData],
    metadata: &str,
) -> Result<BuiltContainer, String> {
    build_with(theory, bodies, metadata, Layout::Schema6)
}

/// Per-body argument tables of a schema-6 container.
struct BodyTables {
    /// `(body_id, argument table)` in first-appearance order.
    bodies: Vec<(u16, Vec<(f64, f64)>)>,
    /// Per-term argument index, one vector per planned section.
    indices: Vec<Vec<u32>>,
}

/// Deduplicates the `(phi0, phi1)` pairs of every body, in first-occurrence
/// order over the planned section sequence.
fn build_body_tables(planned: &[(u16, &crate::planetary::parse::Series)]) -> BodyTables {
    use std::collections::HashMap;

    let mut bodies: Vec<(u16, Vec<(f64, f64)>)> = Vec::new();
    let mut indices: Vec<Vec<u32>> = Vec::with_capacity(planned.len());
    let mut slots: HashMap<(u64, u64), u32> = HashMap::new();
    for (body_id, series) in planned {
        if bodies.last().map(|entry| entry.0) != Some(*body_id) {
            slots.clear();
            bodies.push((*body_id, Vec::new()));
        }
        let table = &mut bodies.last_mut().expect("a body was just pushed").1;
        let mut index = Vec::with_capacity(series.terms.len());
        for term in &series.terms {
            let key = (term.phi0.to_bits(), term.phi1.to_bits());
            let slot = *slots.entry(key).or_insert_with(|| {
                let slot = u32::try_from(table.len()).expect("argument table exceeds u32");
                table.push((term.phi0, term.phi1));
                slot
            });
            index.push(slot);
        }
        indices.push(index);
    }
    BodyTables { bodies, indices }
}

/// Builds the container for one theory with an explicit term layout.
pub fn build_with(
    theory: &Theory,
    bodies: &[BodyData],
    metadata: &str,
    layout: Layout,
) -> Result<BuiltContainer, String> {
    let mut planned: Vec<(u16, &crate::planetary::parse::Series)> = Vec::new();
    for body in bodies {
        let body_id = theory::body_from_planet(body.planet);
        if body_id == 0 {
            return Err(format!("planet {} has no body id", body.planet));
        }
        for series in &body.series {
            // The official TOP2010 file really contains 18 empty series
            // (`0 term(s)`); the reference Fortran skips them (`nt.eq.0`).
            if series.terms.is_empty() {
                continue;
            }
            planned.push((body_id, series));
        }
    }
    if planned.is_empty() {
        return Err(format!("{}: nothing to write", theory.name));
    }
    planned.sort_by_key(|(body_id, series)| (*body_id, series.coord, series.alpha));
    for pair in planned.windows(2) {
        let left = (pair[0].0, pair[0].1.coord, pair[0].1.alpha);
        let right = (pair[1].0, pair[1].1.coord, pair[1].1.alpha);
        if left == right {
            return Err(format!(
                "duplicate section for body {}, coordinate {}, alpha {}",
                left.0, left.1, left.2
            ));
        }
    }
    let tables = build_body_tables(&planned);

    // Bodies are validated in one pass so that every section of a body shares
    // the same validity window.
    let mut windows = Vec::with_capacity(theory.planets.len());
    for &planet in theory.planets {
        if bodies.iter().any(|body| body.planet == planet) {
            windows.push((theory::body_from_planet(planet), theory.validity(planet)));
        }
    }

    let revision = layout.revision();
    let mut specs = Vec::with_capacity(planned.len());
    let mut terms: Vec<Vec<LinearTerm>> = Vec::with_capacity(planned.len());
    for (body_id, series) in &planned {
        let (start, end) = windows
            .iter()
            .find(|(id, _)| id == body_id)
            .map(|(_, window)| *window)
            .ok_or_else(|| format!("no validity window for body {body_id}"))?;
        specs.push(SectionSpec {
            body_id: *body_id,
            frame: theory::container::FRAME,
            coordinate_system: theory::container::COORDINATE_SYSTEM,
            units: theory::container::UNITS,
            time_scale: theory::container::TIME_SCALE,
            kind: theory::container::KIND,
            alpha: series.alpha,
            coordinate: series.coord,
            validity_start: start,
            validity_end: end,
            series_id: theory::container::SERIES_ID,
            time_unit: if layout.is_rev1() {
                0
            } else {
                TIME_UNIT_MILLENNIUM
            },
            bank_mode: if layout.is_rev1() {
                0
            } else {
                BANK_MODE_LINEAR_SHARED
            },
            arg_count: theory.arg_count,
            coef_count: 0,
            arg_set: theory.arg_set,
            param_set: theory.param_set,
            arg_ids: theory.arg_ids,
            arg_max_power: theory::container::ARG_MAX_POWER,
            cal_kind: 0,
            cal_count: 0,
            cal_param_ids: [0; 8],
            has_period: false,
        });
        terms.push(
            series
                .terms
                .iter()
                .map(|term| LinearTerm {
                    s: term.s,
                    c: term.c,
                    phi0: term.phi0,
                    phi1: term.phi1,
                })
                .collect(),
        );
    }

    let inputs: Vec<SectionInput<'_>> = planned
        .iter()
        .enumerate()
        .map(|(index, (body_id, _))| {
            let owner = planned[..index].iter().all(|(id, _)| id != body_id);
            let table = if owner {
                tables
                    .bodies
                    .iter()
                    .find(|entry| entry.0 == *body_id)
                    .map(|entry| entry.1.as_slice())
            } else {
                None
            };
            SectionInput {
                spec: &specs[index],
                revision,
                bank: BankData::LinearShared {
                    terms: &terms[index],
                    index: &tables.indices[index],
                    table,
                },
            }
        })
        .collect();
    container6::build(theory.theory_id, metadata, &inputs)
}

/// Bank length for a schema-6 bank, including padding to 64 bytes.
///
/// `arguments` is `Some(n)` for the section that owns the body argument table
/// and `None` for every other section of that body.
#[cfg(test)]
#[must_use]
pub fn bank_len6(count: usize, arguments: Option<usize>, layout: Layout) -> usize {
    container6::bank_len_linear(count, arguments, layout.revision())
}

/// Parses and structurally validates a container.
///
/// The checks mirror `octant-data`'s v2 reader so that a container accepted
/// here is accepted by the library, plus the planetary constants.
pub fn parse(bytes: &[u8]) -> Result<ContainerView, String> {
    let view = container6::parse(bytes)?;
    for (index, section) in view.sections.iter().enumerate() {
        validate_section(section).map_err(|error| format!("section {index}: {error}"))?;
    }
    Ok(view)
}

fn validate_section(section: &SectionView) -> Result<(), String> {
    if section.frame != theory::container::FRAME {
        return Err(format!("unexpected frame {}", section.frame));
    }
    if section.coordinate_system != theory::container::COORDINATE_SYSTEM {
        return Err(format!(
            "unexpected coordinate_system {}",
            section.coordinate_system
        ));
    }
    if section.units != theory::container::UNITS {
        return Err(format!("unexpected units {}", section.units));
    }
    if section.time_scale != theory::container::TIME_SCALE {
        return Err(format!("unexpected time_scale {}", section.time_scale));
    }
    if section.kind != theory::container::KIND {
        return Err(format!("unexpected kind {}", section.kind));
    }
    if section.series_id != theory::container::SERIES_ID {
        return Err(format!("unexpected series_id {}", section.series_id));
    }
    if section.layout.is_rev1() && (section.time_unit != 0 || section.bank_mode != 0) {
        return Err("schema-6 revision 1 banks must not set time_unit/bank_mode".to_string());
    }
    Ok(())
}

/// Decodes the four planes of a bank as `[phi0, phi1, S, C]`.
#[must_use]
pub fn read_planes(bytes: &[u8], section: &SectionView) -> [Vec<f64>; 4] {
    container6::read_planes(bytes, section)
}

/// Resolves the term layout of an on-disk container.
///
/// Every section must agree; a container that mixes schema-6 revisions or
/// layouts is rejected instead of guessing which one it is.
pub fn detect_layout(bytes: &[u8]) -> Result<Layout, String> {
    let layout = container6::detect_layout(bytes)?;
    Ok(if layout.is_rev1() {
        Layout::Schema6Rev1
    } else {
        Layout::Schema6
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container6::{BANK_FLAG_LINEAR, BANK_FLAG_SHARED_TABLE, SCHEMA6_BANK_VERSION};
    use crate::container6::{read_u16, read_u64};
    use crate::planetary::parse::{Series, Term};
    use crate::sha256;

    fn term() -> Term {
        Term {
            phi0: 1.0,
            phi1: 2.0,
            s: 3.0,
            c: 4.0,
        }
    }

    fn body(planet: u16, series: Vec<Series>) -> BodyData {
        BodyData { planet, series }
    }

    fn series(coord: u8, alpha: u8, count: usize) -> Series {
        Series {
            coord,
            alpha,
            terms: vec![term(); count],
        }
    }

    #[test]
    fn empty_series_are_skipped() {
        let theory = &crate::planetary::theory::TOP2010;
        let bodies = vec![
            body(5, vec![series(1, 0, 3), series(2, 0, 0)]),
            body(6, vec![series(1, 0, 2)]),
        ];
        let built = build(theory, &bodies, "{}").expect("build");
        assert_eq!(built.sections.len(), 2);
        assert_eq!(built.term_count(), 5);
        assert!(parse(&built.bytes).is_ok());
    }

    #[test]
    fn high_alpha_is_preserved() {
        let theory = &crate::planetary::theory::VSOP2013;
        let bodies = vec![body(5, vec![series(1, 20, 4)])];
        let built = build(theory, &bodies, "{}").expect("build");
        let view = parse(&built.bytes).expect("parse");
        assert_eq!(view.sections[0].alpha, 20);
        assert_eq!(view.sections[0].body_id, 5);
        assert_eq!(view.sections[0].arg_set, 3);
    }

    #[test]
    fn container_round_trips() {
        let theory = &crate::planetary::theory::VSOP2013;
        let bodies = vec![
            body(1, vec![series(1, 0, 2), series(2, 0, 1)]),
            body(9, vec![series(3, 0, 1)]),
        ];
        let built = build(theory, &bodies, "{\"a\":1}\n").expect("build");
        let view = parse(&built.bytes).expect("parse");
        assert_eq!(view.header.theory_id, theory.theory_id);
        assert_eq!(view.sections.len(), 3);
        let expected = sha256::hash(&built.bytes[HEADER_LEN..]);
        assert_eq!(view.header.payload_sha256, expected);
        // Determinism.
        let again = build(theory, &bodies, "{\"a\":1}\n").expect("build");
        assert_eq!(built.bytes, again.bytes);
    }

    #[test]
    fn section_extension_matches_the_theory() {
        for theory in crate::planetary::theory::ALL {
            let planet = theory.planets[0];
            let bodies = vec![body(planet, vec![series(1, 0, 3)])];
            let built = build(theory, &bodies, "{}").expect("build");
            let view = parse(&built.bytes).expect("parse");
            let section = &view.sections[0];
            assert_eq!(section.arg_set, theory.arg_set, "{}", theory.name);
            assert_eq!(section.param_set, theory.param_set, "{}", theory.name);
            assert_eq!(section.arg_count, theory.arg_count, "{}", theory.name);
            let used = usize::from(theory.arg_count);
            assert_eq!(&section.arg_ids[..used], &theory.arg_ids[..used]);
            assert!(section.arg_ids[used..].iter().all(|&id| id == 0));
            assert_eq!(section.arg_max_power, 1);
            assert_eq!(section.coordinate_system, 3);
            assert_eq!(section.units, 2);
            assert_eq!(section.kind, 2);
            assert_eq!(section.term_schema, theory::container::TERM_SCHEMA_SHARED);
            assert_eq!(section.series_id, 0);
        }
    }

    #[test]
    fn duplicate_sections_are_rejected() {
        let theory = &crate::planetary::theory::VSOP2013;
        let bodies = vec![body(1, vec![series(1, 0, 1), series(1, 0, 2)])];
        assert!(build(theory, &bodies, "{}").is_err());
    }

    fn shaped_series(coord: u8, alpha: u8) -> Series {
        let terms = vec![
            Term {
                phi0: 0.0,
                phi1: 0.0,
                s: 0.0,
                c: 4.0,
            },
            Term {
                phi0: 1.0,
                phi1: 2.0,
                s: 3.0,
                c: 4.0,
            },
            Term {
                phi0: 1.0,
                phi1: 2.0,
                s: -3.0,
                c: 0.5,
            },
            Term {
                phi0: -1.0,
                phi1: 0.5,
                s: 0.25,
                c: 0.75,
            },
        ];
        Series {
            coord,
            alpha,
            terms,
        }
    }

    #[test]
    fn schema6_bank_lengths_are_stable() {
        // Revision 1 (legacy): 128-byte header.
        assert_eq!(bank_len6(0, None, Layout::Schema6Rev1), 128);
        assert_eq!(bank_len6(1, None, Layout::Schema6Rev1), 320);
        assert_eq!(bank_len6(1, Some(1), Layout::Schema6Rev1), 384);
        // Revision 2: 192-byte header, everything else identical.
        for count in [0, 1, 7, 8, 9, 1000] {
            for layout in [Layout::Schema6Rev1, Layout::Schema6] {
                assert_eq!(bank_len6(count, None, layout) % 64, 0);
                assert_eq!(bank_len6(count, Some(3), layout) % 64, 0);
            }
            assert_eq!(
                bank_len6(count, None, Layout::Schema6),
                bank_len6(count, None, Layout::Schema6Rev1) + 64
            );
        }
    }

    #[test]
    fn schema6_revision_2_section_and_bank_header() {
        let theory = &crate::planetary::theory::VSOP2013;
        let bodies = vec![body(1, vec![shaped_series(1, 0)])];
        let built = build_with(theory, &bodies, "{}", Layout::Schema6).expect("build");
        let view = parse(&built.bytes).expect("parse");
        let section = &view.sections[0];
        assert_eq!(section.time_unit, TIME_UNIT_MILLENNIUM);
        assert_eq!(section.bank_mode, BANK_MODE_LINEAR_SHARED);
        let bank = &built.bytes[section.term_offset as usize..][..section.term_len as usize];
        assert_eq!(&bank[0..8], b"OCTBANK3");
        assert_eq!(
            read_u64(bank, 8),
            Some(BANK_FLAG_LINEAR | BANK_FLAG_SHARED_TABLE)
        );
        assert_eq!(read_u64(bank, 16), Some(section.term_count));
        assert_eq!(read_u64(bank, 136), Some(section.term_len));
        assert_eq!(read_u16(bank, 144), Some(SCHEMA6_BANK_VERSION));
        for offset in [64_usize, 72, 80, 88, 96, 104, 112, 120, 128] {
            assert_eq!(read_u64(bank, offset), Some(0), "offset {offset}");
        }
        // The table starts immediately after the 192-byte header.
        assert_eq!(
            section.bank.args_offset,
            section.term_offset + SCHEMA6_BANK_HEADER_LEN as u64
        );
        assert_eq!(
            detect_layout(&built.bytes).expect("layout"),
            Layout::Schema6
        );
    }

    #[test]
    fn schema6_round_trips_and_is_deterministic() {
        let theory = &crate::planetary::theory::VSOP2013;
        let bodies = vec![
            body(1, vec![shaped_series(1, 0), shaped_series(2, 0)]),
            body(4, vec![shaped_series(1, 0)]),
        ];
        for layout in [Layout::Schema6, Layout::Schema6Rev1] {
            let built = build_with(theory, &bodies, "{\"a\":1}\n", layout).expect("build");
            let view = parse(&built.bytes).expect("parse");
            assert_eq!(view.sections.len(), 3);
            for section in &view.sections {
                assert_eq!(section.term_schema, Layout::Schema6.schema());
                assert_eq!(section.term_size, 0);
                assert_eq!(section.bank.arg_table_count, 3, "four terms, three args");
            }
            // One table per body: the second section points at the first one.
            assert_eq!(
                view.sections[0].bank.args_offset,
                view.sections[1].bank.args_offset
            );
            assert_ne!(
                view.sections[0].bank.args_offset,
                view.sections[2].bank.args_offset
            );
            // The expanded planes are exactly the input terms.
            let [phi0, phi1, s, c] = read_planes(&built.bytes, &view.sections[0]);
            let expected = shaped_series(1, 0).terms;
            for (index, term) in expected.iter().enumerate() {
                assert_eq!(phi0[index].to_bits(), term.phi0.to_bits());
                assert_eq!(phi1[index].to_bits(), term.phi1.to_bits());
                assert_eq!(s[index].to_bits(), term.s.to_bits());
                assert_eq!(c[index].to_bits(), term.c.to_bits());
            }
            // Determinism.
            let again = build_with(theory, &bodies, "{\"a\":1}\n", layout).expect("build");
            assert_eq!(built.bytes, again.bytes);
            assert_eq!(detect_layout(&built.bytes).expect("layout"), layout);
        }
    }

    #[test]
    fn schema6_rejects_an_out_of_range_index() {
        let theory = &crate::planetary::theory::VSOP2013;
        let bodies = vec![body(1, vec![shaped_series(1, 0)])];
        let mut built = build_with(theory, &bodies, "{}", Layout::Schema6).expect("build");
        let view = parse(&built.bytes).expect("parse");
        let section = &view.sections[0];
        let at = section.term_offset as usize + section.bank.idx as usize;
        built.bytes[at..at + 4].copy_from_slice(&7_u32.to_le_bytes());
        assert!(parse(&built.bytes).is_err());
    }

    #[test]
    fn corrupt_payload_is_detected() {
        let theory = &crate::planetary::theory::VSOP2013;
        let bodies = vec![body(1, vec![series(1, 0, 2)])];
        let mut built = build(theory, &bodies, "{}").expect("build");
        let last = built.bytes.len() - 1;
        built.bytes[last] ^= 0xff;
        let error = parse(&built.bytes).expect_err("corrupted payload");
        assert!(error.contains("payload SHA-256"), "{error}");
    }
}
