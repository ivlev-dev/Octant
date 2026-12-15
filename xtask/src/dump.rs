//! `dump`: print the header, section table and schema-6 terms of a `.octant` file.

use std::fs;
use std::path::Path;

use crate::container6;

/// `dump` command.
pub fn run(path: &Path, terms_section: Option<usize>) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let view = container6::parse(&bytes).map_err(|error| format!("{}: {error}", path.display()))?;

    let mut out = String::new();
    out.push_str(&format!("file: {}\n", path.display()));
    out.push_str(&format!("format_version: {}\n", view.header.format_version));
    out.push_str(&format!("theory_id: {}\n", view.header.theory_id));
    out.push_str(&format!("total_len: {}\n", view.header.total_len));
    out.push_str(&format!("sections: {}\n", view.header.section_count));
    out.push_str(&format!(
        "payload_sha256: {}\n",
        crate::sha256::to_hex(&view.header.payload_sha256)
    ));
    out.push_str("idx body coord alpha schema terms offset len validity_start validity_end\n");
    for (index, section) in view.sections.iter().enumerate() {
        out.push_str(&format!(
            "{index:>3} {:>3} {:>5} {:>5} {:>6} {:>5} {:>8} {:>8} {:.1} {:.1}\n",
            section.body_id,
            section.coordinate,
            section.alpha,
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
        if section.term_schema != container6::TERM_SCHEMA {
            return Err(format!(
                "section {index} has term_schema {}; only schema 6 is dumped",
                section.term_schema
            ));
        }
        if section.layout.is_multi_arg() {
            let planes = container6::read_multi_arg(&bytes, section);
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
        let [phi0, phi1, s, c] = container6::read_planes(&bytes, section);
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
    use crate::container6::{
        BankData, LinearTerm, SectionInput, SectionSpec, TIME_UNIT_MILLENNIUM, build,
    };

    #[test]
    fn dumps_rev3_linear_terms_with_zero_s() {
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
            bank_mode: container6::BANK_MODE_LINEAR_PER_TERM,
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
            std::env::temp_dir().join(format!("octant-dump-rev3-{}.octant", std::process::id()));
        std::fs::write(&path, &built.bytes).expect("write fixture");
        let output = run(&path, Some(0)).expect("dump");
        let _ = std::fs::remove_file(&path);
        assert!(output.contains("format_version: 3\n"));
        assert!(output.contains("linear terms of section 0"));
        assert!(output.contains("0.00000000000e0"));
        assert!(output.contains("1.25000000000e0"));
    }
}
