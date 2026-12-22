//! Writer and reader for `.octant` v6 containers with planetary term banks.
//!
//! The container machinery (header, section table, schema-6 banks, checksums)
//! lives in [`crate::container4`]; this module maps the planetary theory data
//! onto it.

use crate::container4::{self, BankData, LinearTerm, SectionInput, SectionSpec};
use crate::planetary::parse::BodyData;
use crate::planetary::theory::{self, Theory};

pub use crate::container4::{
    BANK_MODE_LINEAR_SHARED, BankLayout, BuiltContainer, ContainerView, SectionView,
    TIME_UNIT_MILLENNIUM,
};

/// Stable-sort terms of every planetary shared-linear section by argument
/// table index (ascending). Section order and the shared `(phi0, phi1)` table
/// are deliberately left unchanged. Set to `false` to disable the rev3
/// canonical ordering if an accuracy gate ever fails.
const SORT_TERMS_BY_INDEX: bool = true;

/// Per-body argument tables of a schema-6 container.
struct BodyTables {
    /// `(body_id, argument table)` in first-appearance order.
    bodies: Vec<(u16, Vec<(f64, f64)>)>,
    /// Per-term argument index, one vector per planned section.
    indices: Vec<Vec<u16>>,
}

/// Deduplicates the `(phi0, phi1)` pairs of every body, in first-occurrence
/// order over the planned section sequence.
fn build_body_tables(
    planned: &[(u16, &crate::planetary::parse::Series)],
) -> Result<BodyTables, String> {
    use std::collections::HashMap;

    let mut bodies: Vec<(u16, Vec<(f64, f64)>)> = Vec::new();
    let mut raw_indices: Vec<Vec<u32>> = Vec::with_capacity(planned.len());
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
            let slot = match slots.get(&key) {
                Some(&slot) => slot,
                None => {
                    let slot = u32::try_from(table.len())
                        .map_err(|_| format!("body {body_id}: argument table exceeds u32"))?;
                    table.push((term.phi0, term.phi1));
                    slots.insert(key, slot);
                    slot
                }
            };
            index.push(slot);
        }
        raw_indices.push(index);
    }
    for (body_id, table) in &bodies {
        if table.len() > 65_536 {
            return Err(format!(
                "body {body_id}: argument table has {} entries, exceeds the u16 limit 65_536 (rev3)",
                table.len()
            ));
        }
    }
    let mut indices = Vec::with_capacity(raw_indices.len());
    for raw in raw_indices {
        let mut index = Vec::with_capacity(raw.len());
        for slot in raw {
            index.push(
                u16::try_from(slot).map_err(|_| {
                    "argument index exceeds the u16 limit 65_536 (rev3)".to_string()
                })?,
            );
        }
        indices.push(index);
    }
    Ok(BodyTables { bodies, indices })
}

/// Builds the container for one theory with the canonical revision-3 layout.
pub fn build(
    theory: &Theory,
    bodies: &[BodyData],
    metadata: &str,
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
    let tables = build_body_tables(&planned)?;

    // Bodies are validated in one pass so that every section of a body shares
    // the same validity window.
    let mut windows = Vec::with_capacity(theory.planets.len());
    for &planet in theory.planets {
        if bodies.iter().any(|body| body.planet == planet) {
            windows.push((theory::body_from_planet(planet), theory.validity(planet)));
        }
    }

    let mut specs = Vec::with_capacity(planned.len());
    let mut terms: Vec<Vec<LinearTerm>> = Vec::with_capacity(planned.len());
    let mut section_indices: Vec<Vec<u16>> = Vec::with_capacity(planned.len());
    for (index, (body_id, series)) in planned.iter().enumerate() {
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
            time_unit: TIME_UNIT_MILLENNIUM,
            bank_mode: BANK_MODE_LINEAR_SHARED,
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
        let mut pairs: Vec<(u16, LinearTerm)> = tables.indices[index]
            .iter()
            .copied()
            .zip(series.terms.iter().map(|term| LinearTerm {
                s: term.s,
                c: term.c,
                phi0: term.phi0,
                phi1: term.phi1,
            }))
            .collect();
        if SORT_TERMS_BY_INDEX {
            pairs.sort_by_key(|(slot, _)| *slot);
        }
        let mut section_terms = Vec::with_capacity(pairs.len());
        let mut indices = Vec::with_capacity(pairs.len());
        for (slot, term) in pairs {
            indices.push(slot);
            section_terms.push(term);
        }
        terms.push(section_terms);
        section_indices.push(indices);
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
                bank: BankData::LinearShared {
                    terms: &terms[index],
                    index: &section_indices[index],
                    table,
                },
            }
        })
        .collect();
    container4::build(theory.theory_id, metadata, &inputs)
}

/// Bank length for a schema-6 bank, including padding to 64 bytes.
///
/// `arguments` is `Some(n)` for the section that owns the body argument table
/// and `None` for every other section of that body.
#[cfg(test)]
#[must_use]
pub fn bank_len6(count: usize, arguments: Option<usize>) -> usize {
    container4::bank_len_linear(count, arguments)
}

/// Parses and structurally validates a container.
///
/// The checks mirror `octant-data`'s rev3 reader so that a container accepted
/// here is accepted by the library, plus the planetary constants.
pub fn parse(bytes: &[u8]) -> Result<ContainerView, String> {
    let view = container4::parse(bytes)?;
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
    if section.series_id != u32::from(theory::container::SERIES_ID) {
        return Err(format!("unexpected series_id {}", section.series_id));
    }
    Ok(())
}

/// Decodes the four planes of a bank as `[phi0, phi1, S, C]`.
#[must_use]
pub fn read_planes(bytes: &[u8], section: &SectionView) -> [Vec<f64>; 4] {
    container4::read_planes(bytes, section)
}

/// Resolves the term layout of an on-disk container.
///
/// Every section must agree; a container that mixes layouts is rejected
/// instead of guessing which one it is. Only the schema-6 revision-3 layouts
/// are accepted.
pub fn detect_layout(bytes: &[u8]) -> Result<BankLayout, String> {
    container4::detect_layout(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container4::{
        BANK_FLAG_INTERLEAVED_SC, BANK_FLAG_LINEAR, BANK_FLAG_SHARED_TABLE, BANK_FLAG_ZERO_C,
        BANK_FLAG_ZERO_S, SCHEMA6_BANK_VERSION,
    };
    use crate::container4::{HEADER_LEN, SCHEMA6_BANK_HEADER_LEN, read_u16, read_u64};
    use crate::planetary::parse::{Series, Term};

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

    fn reseal(bytes: &mut [u8]) {
        let chunk_table_offset = read_u64(bytes, 120).expect("chunk_table_offset") as usize;
        let content = &bytes[HEADER_LEN..chunk_table_offset];
        let digests = container4::chunk_digests(content);
        for (index, digest) in digests.iter().enumerate() {
            let base = chunk_table_offset + index * container4::CHUNK_DIGEST_LEN;
            bytes[base..base + container4::CHUNK_DIGEST_LEN].copy_from_slice(digest);
        }
        let root = container4::root_digest((chunk_table_offset - HEADER_LEN) as u64, &digests);
        bytes[56..88].copy_from_slice(&root);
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
        let chunk_table_offset = view.header.chunk_table_offset as usize;
        let digests = container4::chunk_digests(&built.bytes[HEADER_LEN..chunk_table_offset]);
        let expected = container4::root_digest((chunk_table_offset - HEADER_LEN) as u64, &digests);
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
        // Revision 3: 192-byte header, interleaved S/C (2*count f64) and u16
        // indices (count*2 bytes), every plane aligned to 64 bytes.
        assert_eq!(bank_len6(0, None), 192);
        assert_eq!(bank_len6(1, None), 320);
        assert_eq!(bank_len6(1, Some(1)), 384);
        for count in [0, 1, 7, 8, 9, 1000] {
            assert_eq!(bank_len6(count, None) % 64, 0);
            assert_eq!(bank_len6(count, Some(3)) % 64, 0);
        }
    }

    #[test]
    fn schema6_revision_3_section_and_bank_header() {
        let theory = &crate::planetary::theory::VSOP2013;
        let bodies = vec![body(1, vec![shaped_series(1, 0)])];
        let built = build(theory, &bodies, "{}").expect("build");
        let view = parse(&built.bytes).expect("parse");
        let section = &view.sections[0];
        assert_eq!(section.time_unit, TIME_UNIT_MILLENNIUM);
        assert_eq!(section.bank_mode, BANK_MODE_LINEAR_SHARED);
        assert_eq!(read_u16(&built.bytes, 8), Some(6));
        let bank = &built.bytes[section.term_offset as usize..][..section.term_len as usize];
        assert_eq!(&bank[0..8], b"OCTBANK5");
        assert_eq!(
            read_u64(bank, 8),
            Some(BANK_FLAG_LINEAR | BANK_FLAG_SHARED_TABLE | BANK_FLAG_INTERLEAVED_SC)
        );
        assert_eq!(read_u64(bank, 16), Some(section.term_count));
        assert_eq!(read_u64(bank, 136), Some(section.term_len));
        assert_eq!(read_u16(bank, 144), Some(SCHEMA6_BANK_VERSION));
        assert_eq!(read_u16(bank, 144), Some(5));
        for offset in [64_usize, 72, 80, 88, 96, 104, 112, 120, 128] {
            assert_eq!(read_u64(bank, offset), Some(0), "offset {offset}");
        }
        assert!(bank[146..192].iter().all(|&byte| byte == 0));
        // The table starts immediately after the 192-byte header.
        assert_eq!(
            section.bank.args_offset,
            section.term_offset + SCHEMA6_BANK_HEADER_LEN as u64
        );
        assert_eq!(section.bank.c, 0);
        assert_ne!(section.bank.s, 0);
        assert_eq!(section.bank.s % 64, 0);
        assert_eq!(section.bank.idx % 64, 0);
        assert_eq!(
            detect_layout(&built.bytes).expect("layout"),
            BankLayout::LinearShared
        );
    }

    #[test]
    fn schema6_round_trips_and_is_deterministic() {
        let theory = &crate::planetary::theory::VSOP2013;
        let bodies = vec![
            body(1, vec![shaped_series(1, 0), shaped_series(2, 0)]),
            body(4, vec![shaped_series(1, 0)]),
        ];
        let built = build(theory, &bodies, "{\"a\":1}\n").expect("build");
        let view = parse(&built.bytes).expect("parse");
        assert_eq!(view.sections.len(), 3);
        for section in &view.sections {
            assert_eq!(section.term_schema, BankLayout::LinearShared.schema());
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
        let again = build(theory, &bodies, "{\"a\":1}\n").expect("build");
        assert_eq!(built.bytes, again.bytes);
        assert_eq!(
            detect_layout(&built.bytes).expect("layout"),
            BankLayout::LinearShared
        );
    }

    #[test]
    fn schema6_rejects_an_out_of_range_index() {
        let theory = &crate::planetary::theory::VSOP2013;
        let bodies = vec![body(1, vec![shaped_series(1, 0)])];
        let mut built = build(theory, &bodies, "{}").expect("build");
        let view = parse(&built.bytes).expect("parse");
        let section = &view.sections[0];
        let at = section.term_offset as usize + section.bank.idx as usize;
        built.bytes[at..at + 2].copy_from_slice(&7_u16.to_le_bytes());
        reseal(&mut built.bytes);
        let error = parse(&built.bytes).expect_err("out-of-range index");
        assert!(error.contains("argument index"), "{error}");
    }

    #[test]
    fn corrupt_payload_is_detected() {
        let theory = &crate::planetary::theory::VSOP2013;
        let bodies = vec![body(1, vec![series(1, 0, 2)])];
        let mut built = build(theory, &bodies, "{}").expect("build");
        let table = read_u64(&built.bytes, 120).expect("chunk table offset") as usize;
        built.bytes[table] ^= 0xff;
        let error = parse(&built.bytes).expect_err("corrupted chunk table");
        assert!(error.contains("SHA-256"), "{error}");
    }
    #[test]
    fn stable_sorts_terms_by_index_and_keeps_the_table_order() {
        let theory = &crate::planetary::theory::VSOP2013;
        let terms = vec![
            Term {
                phi0: 10.0,
                phi1: 1.0,
                s: 1.0,
                c: 10.0,
            },
            Term {
                phi0: 20.0,
                phi1: 2.0,
                s: 2.0,
                c: 20.0,
            },
            Term {
                phi0: 10.0,
                phi1: 1.0,
                s: 3.0,
                c: 30.0,
            },
            Term {
                phi0: 30.0,
                phi1: 3.0,
                s: 4.0,
                c: 40.0,
            },
            Term {
                phi0: 20.0,
                phi1: 2.0,
                s: 5.0,
                c: 50.0,
            },
        ];
        let bodies = vec![body(
            1,
            vec![Series {
                coord: 1,
                alpha: 0,
                terms,
            }],
        )];
        let built = build(theory, &bodies, "{}").expect("build");
        let view = parse(&built.bytes).expect("parse");
        let section = &view.sections[0];
        let (table0, table1, indices) = crate::container4::read_shared(&built.bytes, section);
        assert_eq!(table0, vec![10.0, 20.0, 30.0]);
        assert_eq!(table1, vec![1.0, 2.0, 3.0]);
        assert_eq!(indices, vec![0, 0, 1, 1, 2]);
        let [phi0, phi1, s, c] = read_planes(&built.bytes, section);
        assert_eq!(phi0, vec![10.0, 10.0, 20.0, 20.0, 30.0]);
        assert_eq!(phi1, vec![1.0, 1.0, 2.0, 2.0, 3.0]);
        // Equal indices keep their relative order: s 1 before 3, 2 before 5.
        assert_eq!(s, vec![1.0, 3.0, 2.0, 5.0, 4.0]);
        assert_eq!(c, vec![10.0, 30.0, 20.0, 50.0, 40.0]);
        assert_ne!(section.bank.flags & BANK_FLAG_INTERLEAVED_SC, 0);
    }

    #[test]
    fn planetary_zero_s_and_zero_c_sections_use_flags() {
        let theory = &crate::planetary::theory::VSOP2013;
        let zero_s = Series {
            coord: 1,
            alpha: 0,
            terms: vec![Term {
                phi0: 1.0,
                phi1: 2.0,
                s: 0.0,
                c: 4.0,
            }],
        };
        let zero_c = Series {
            coord: 2,
            alpha: 0,
            terms: vec![Term {
                phi0: 3.0,
                phi1: 4.0,
                s: 5.0,
                c: -0.0,
            }],
        };
        let built = build(theory, &[body(1, vec![zero_s, zero_c])], "{}").expect("build");
        let view = parse(&built.bytes).expect("parse");
        let first = &view.sections[0];
        assert_eq!(
            first.bank.flags,
            BANK_FLAG_LINEAR | BANK_FLAG_SHARED_TABLE | BANK_FLAG_ZERO_S
        );
        assert_eq!(first.bank.s, 0);
        assert_ne!(first.bank.c, 0);
        let second = &view.sections[1];
        assert_eq!(
            second.bank.flags,
            BANK_FLAG_LINEAR | BANK_FLAG_SHARED_TABLE | BANK_FLAG_ZERO_C
        );
        assert_eq!(second.bank.c, 0);
        assert_ne!(second.bank.s, 0);
        let [_, _, s, c] = read_planes(&built.bytes, second);
        assert_eq!(s, vec![5.0]);
        assert_eq!(c, vec![0.0]);
    }

    #[test]
    fn argument_table_over_u16_limit_is_reported() {
        let theory = &crate::planetary::theory::VSOP2013;
        let terms: Vec<Term> = (0..=65_536)
            .map(|index| Term {
                phi0: index as f64,
                phi1: 0.0,
                s: index as f64 + 1.0,
                c: 1.0,
            })
            .collect();
        let bodies = vec![body(
            1,
            vec![Series {
                coord: 1,
                alpha: 0,
                terms,
            }],
        )];
        let error = build(theory, &bodies, "{}").expect_err("argument table overflow");
        assert_eq!(
            error,
            "body 1: argument table has 65537 entries, exceeds the u16 limit 65_536 (rev3)"
        );
    }
}
