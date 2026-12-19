//! `dump`: print the v5 header, section table and terms/records of a `.octant`.

use std::fs;
use std::path::Path;

use crate::container4;

fn read_f64(bytes: &[u8], offset: usize) -> f64 {
    f64::from_le_bytes(
        bytes
            .get(offset..offset + 8)
            .and_then(|slice| slice.try_into().ok())
            .unwrap_or([0; 8]),
    )
}

/// `dump` command.
pub fn run(path: &Path, terms_section: Option<usize>) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let view = container4::parse(&bytes).map_err(|error| format!("{}: {error}", path.display()))?;

    let mut out = String::new();
    out.push_str(&format!("file: {}\n", path.display()));
    out.push_str(&format!("format_version: {}\n", view.header.format_version));
    out.push_str(&format!("flags: {:#x}\n", view.header.flags));
    out.push_str(&format!("theory_id: {}\n", view.header.theory_id));
    out.push_str(&format!("total_len: {}\n", view.header.total_len));
    out.push_str(&format!("sections: {}\n", view.header.section_count));
    out.push_str(&format!(
        "payload_root_sha256: {}\n",
        crate::sha256::to_hex(&view.header.payload_sha256)
    ));
    out.push_str(&format!(
        "chunk_table_offset: {} chunks: {}\n",
        view.header.chunk_table_offset, view.header.chunk_count
    ));
    out.push_str(&format!(
        "metadata: offset={} len={}\n",
        view.header.metadata_offset, view.header.metadata_len
    ));
    out.push_str(&format!(
        "index: offset={} len={}\n",
        view.header.index_offset, view.header.index_len
    ));
    out.push_str(
        "idx body target center series kind bankmode schema terms offset len validity_start validity_end\n",
    );
    for (index, section) in view.sections.iter().enumerate() {
        out.push_str(&format!(
            "{index:>3} {:>3} {:>6} {:>6} {:>6} {:>4} {:>8} {:>6} {:>8} {:>8} {:>8} {:.1} {:.1}\n",
            section.body_id,
            section.target,
            section.center,
            section.series_id,
            section.kind,
            section.bank_mode,
            section.term_schema,
            section.term_count,
            section.term_offset,
            section.term_len,
            section.validity_start,
            section.validity_end,
        ));
    }

    if let Some(index) = terms_section {
        let section = view
            .sections
            .get(index)
            .ok_or_else(|| format!("section index {index} is out of range"))?;
        if section.term_schema != container4::TERM_SCHEMA {
            return Err(format!(
                "section {index} has term_schema {}; only schema 8 is dumped",
                section.term_schema
            ));
        }
        if let Some(numeric) = section.numeric {
            let start = section.term_offset as usize;
            let bank = &bytes[start..start + section.term_len as usize];
            out.push_str(&format!(
                "\nnumeric bank of section {index} (encoding {}, flags {:#x}, target {}, center {}, records {}, priority {}):\n",
                numeric.encoding,
                numeric.flags,
                numeric.target,
                numeric.center,
                numeric.record_count,
                numeric.priority,
            ));
            out.push_str(&format!(
                "  grid init={} step={} inv_step={}\n",
                numeric.grid_init_sec, numeric.grid_step_sec, numeric.grid_inv_step_sec
            ));
            out.push_str(&format!(
                "  pos_coeffs={} vel_coeffs={} components={} degree_or_window={}\n",
                numeric.pos_coeffs,
                numeric.vel_coeffs,
                numeric.component_count,
                numeric.degree_or_window
            ));
            out.push_str(&format!(
                "  bank_len={} data_off={} data_len={} record_stride={} descriptor_off={} descriptor_stride={} time_tags_off={} index_off={} index_len={} aux_off={} gm={} dscale={} tscale={}\n",
                numeric.bank_len,
                numeric.data_off,
                numeric.data_len,
                numeric.record_stride,
                numeric.descriptor_off,
                numeric.descriptor_stride,
                numeric.time_tags_off,
                numeric.index_off,
                numeric.index_len,
                numeric.aux_off,
                numeric.gm_km3_s2,
                numeric.dscale,
                numeric.tscale,
            ));
            match numeric.encoding {
                1 | 3 => {
                    let stride = numeric.record_stride as usize;
                    let count = numeric.record_count as usize;
                    let output_count = count.min(8);
                    for record in 0..output_count {
                        let base = numeric.data_off as usize + record * stride;
                        let values: Vec<f64> = (0..stride / 8)
                            .map(|slot| read_f64(bank, base + slot * 8))
                            .collect();
                        out.push_str(&format!("  record {record}: {values:?}\n"));
                    }
                    if count > output_count {
                        out.push_str(&format!("  ... {} more records\n", count - output_count));
                    }
                }
                2 => {
                    let count = numeric.record_count as usize;
                    for record in 0..count {
                        let off = numeric.descriptor_off as usize + record * 32;
                        let mid = read_f64(bank, off);
                        let radius = read_f64(bank, off + 8);
                        let coeff_off = container4::read_u64(bank, off + 16).unwrap_or(0);
                        let pos = container4::read_u16(bank, off + 24).unwrap_or(0);
                        let vel = container4::read_u16(bank, off + 26).unwrap_or(0);
                        let flags = bank.get(off + 28).copied().unwrap_or(0);
                        out.push_str(&format!(
                            "  packet {record}: mid={mid} radius={radius} coeff_off={coeff_off} pos={pos} vel={vel} flags={flags}\n"
                        ));
                    }
                }
                4 => {
                    let components = numeric.component_count as usize;
                    let count = numeric.record_count as usize;
                    let plane_size = count
                        .checked_mul(8)
                        .map(|bytes| bytes.div_ceil(64) * 64)
                        .unwrap_or(0);
                    for component in 0..components {
                        let base = numeric.data_off as usize + component * plane_size;
                        let mut first = Vec::new();
                        for record in 0..count.min(4) {
                            first.push(read_f64(bank, base + record * 8));
                        }
                        out.push_str(&format!(
                            "  plane {component}: {} values, first {:?}\n",
                            count, first
                        ));
                    }
                    if numeric.time_tags_off != 0 {
                        let base = numeric.time_tags_off as usize;
                        for record in 0..count.min(8) {
                            out.push_str(&format!(
                                "  epoch {record}: {}\n",
                                read_f64(bank, base + record * 8)
                            ));
                        }
                    }
                }
                5 => {
                    let base = numeric.time_tags_off as usize;
                    for record in 0..(numeric.record_count as usize).min(8) {
                        out.push_str(&format!(
                            "  final epoch {record}: {}\n",
                            read_f64(bank, base + record * 8)
                        ));
                    }
                }
                6 => {
                    let count = numeric.record_count as usize;
                    let plane_size = count
                        .checked_mul(8)
                        .map(|bytes| bytes.div_ceil(64) * 64)
                        .unwrap_or(0);
                    for record in 0..count.min(8) {
                        let mut state = [0.0_f64; 6];
                        for (component, slot) in state.iter_mut().enumerate() {
                            *slot = read_f64(
                                bank,
                                numeric.data_off as usize + component * plane_size + record * 8,
                            );
                        }
                        out.push_str(&format!("  state {record}: {state:?}\n"));
                    }
                }
                7 => {
                    let count = numeric.degree_or_window as usize;
                    let base = numeric.aux_off as usize;
                    let params: Vec<f64> = (0..count)
                        .map(|index| read_f64(bank, base + index * 8))
                        .collect();
                    out.push_str(&format!("  params: {params:?}\n"));
                }
                _ => {}
            }
            return Ok(out);
        }
        if section.layout.is_multi_arg() {
            let planes = container4::read_multi_arg(&bytes, section);
            let count = planes.amplitudes.len();
            let arg_count = usize::from(section.arg_count);
            out.push_str(&format!(
                "\nmulti-argument terms of section {index} (body {}, coord {}, alpha {}):\n",
                section.body_id, section.coordinate, section.alpha
            ));
            out.push_str("  index                A                B");
            for argument in 0..arg_count {
                out.push_str(&format!("  m{argument:>2}"));
            }
            out.push_str("            cal.b");
            if !planes.periods.is_empty() {
                out.push_str("           period");
            }
            out.push('\n');
            for term in 0..count {
                out.push_str(&format!(
                    "  {term:>5} {:>16.11e} {:>16.11e}",
                    planes.amplitudes[term], planes.phases[term]
                ));
                for argument in 0..arg_count {
                    out.push_str(&format!(" {:>4}", planes.multiplier(term, argument, count)));
                }
                let bias = planes.cal_bias.get(term).copied().unwrap_or(0.0);
                out.push_str(&format!(" {:>16.11e}", bias));
                if let Some(&period) = planes.periods.get(term) {
                    out.push_str(&format!(" {:>16.11e}", period));
                }
                out.push('\n');
            }
            return Ok(out);
        }
        let [phi0, phi1, s, c] = container4::read_planes(&bytes, section);
        let count = s.len();
        out.push_str(&format!(
            "\nlinear terms of section {index} (body {}, coord {}, alpha {}):\n",
            section.body_id, section.coordinate, section.alpha
        ));
        out.push_str(
            "  index                S                C             phi0             phi1\n",
        );
        for term in 0..count {
            out.push_str(&format!(
                "  {term:>5} {:>16.11e} {:>16.11e} {:>16.11e} {:>16.11e}\n",
                s[term], c[term], phi0[term], phi1[term],
            ));
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container4::{
        BankData, LinearTerm, SectionInput, SectionSpec, TIME_UNIT_MILLENNIUM, build,
    };

    #[test]
    fn dumps_v4_linear_terms_with_zero_s() {
        let terms = [LinearTerm {
            s: 0.0,
            c: 1.25,
            phi0: 0.5,
            phi1: 2.0,
        }];
        let spec = SectionSpec {
            body_id: 1,
            frame: 1,
            coordinate_system: 1,
            units: 1,
            time_scale: 1,
            kind: 2,
            alpha: 0,
            coordinate: 1,
            validity_start: 2_400_000.0,
            validity_end: 2_500_000.0,
            series_id: 0,
            time_unit: TIME_UNIT_MILLENNIUM,
            bank_mode: container4::BANK_MODE_LINEAR_PER_TERM,
            arg_count: 0,
            coef_count: 0,
            arg_set: 0,
            param_set: 0,
            arg_ids: [0; 17],
            arg_max_power: 0,
            cal_kind: 0,
            cal_count: 0,
            cal_param_ids: [0; 8],
            has_period: false,
        };
        let input = SectionInput {
            spec: &spec,
            bank: BankData::LinearPerTerm { terms: &terms },
        };
        let built = build(1, "", &[input]).expect("build");
        let path =
            std::env::temp_dir().join(format!("octant-dump-v4-{}.octant", std::process::id()));
        std::fs::write(&path, &built.bytes).expect("write fixture");
        let output = run(&path, Some(0)).expect("dump");
        let _ = std::fs::remove_file(&path);
        assert!(output.contains("format_version: 5\n"));
        assert!(output.contains("linear terms of section 0"));
        assert!(output.contains("0.00000000000e0"));
        assert!(output.contains("1.25000000000e0"));
    }
}
