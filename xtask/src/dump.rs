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
        let bank = section.bank;
        let start = usize::try_from(section.term_offset)
            .map_err(|_| "term offset does not fit in usize".to_string())?;
        let end = start
            .checked_add(usize::try_from(section.term_len).map_err(|_| "bank too long")?)
            .ok_or_else(|| "bank range overflow".to_string())?;
        let bank_bytes = bytes
            .get(start..end)
            .ok_or_else(|| format!("truncated bank for section {index}"))?;
        let count = usize::try_from(section.term_count)
            .map_err(|_| "term count does not fit in usize".to_string())?;
        if bank.flags & container6::BANK_FLAG_LINEAR == 0 {
            return Err(format!("section {index} is not a linear bank"));
        }
        let plane = |offset: u64| -> Result<&[u8], String> {
            let at = usize::try_from(offset)
                .map_err(|_| "plane offset does not fit in usize".to_string())?;
            bank_bytes
                .get(at..at + count * 8)
                .ok_or_else(|| format!("truncated plane at bank offset {offset}"))
        };
        let sine = plane(bank.s)?;
        let cosine = plane(bank.c)?;
        let phase0 = plane(bank.phi0)?;
        let phase1 = plane(bank.phi1)?;
        out.push_str(&format!(
            "\nlinear terms of section {index} (body {}, coord {}, alpha {}):\n",
            section.body_id, section.coordinate, section.alpha
        ));
        out.push_str(
            "  index                S                C             phi0             phi1\n",
        );
        for term in 0..count {
            let at = term * 8;
            out.push_str(&format!(
                "  {term:>5} {:>16.11e} {:>16.11e} {:>16.11e} {:>16.11e}\n",
                decode_f64(sine, at)?,
                decode_f64(cosine, at)?,
                decode_f64(phase0, at)?,
                decode_f64(phase1, at)?,
            ));
        }
    }

    Ok(out)
}

fn decode_f64(bytes: &[u8], offset: usize) -> Result<f64, String> {
    let slice = bytes
        .get(offset..offset + 8)
        .ok_or_else(|| format!("truncated term at offset {offset}"))?;
    let mut array = [0u8; 8];
    array.copy_from_slice(slice);
    Ok(f64::from_le_bytes(array))
}
