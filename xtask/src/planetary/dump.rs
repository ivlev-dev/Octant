//! `planetary dump`: inspect a generated container.

use std::fs;
use std::path::Path;

use crate::planetary::theory;
use crate::planetary::writer;

/// `dump` command.
pub fn run(path: &Path, terms: Option<usize>) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let view = writer::parse(&bytes)?;
    let theory = theory::by_id(view.header.theory_id);
    let mut out = String::new();
    out.push_str(&format!("{}\n", path.display()));
    out.push_str(&format!(
        "format_version {}\ntheory_id      {}{}\n",
        view.header.format_version,
        view.header.theory_id,
        theory.map_or(String::new(), |theory| format!(" ({})", theory.name)),
    ));
    out.push_str(&format!("total_len      {}\n", view.header.total_len));
    out.push_str(&format!("sections       {}\n", view.header.section_count));
    out.push_str(&format!(
        "metadata       {} bytes at {}\n",
        view.header.metadata_len, view.header.metadata_offset
    ));
    let terms_total: u64 = view.sections.iter().map(|section| section.term_count).sum();
    out.push_str(&format!("terms          {terms_total}\n"));
    out.push_str(&format!(
        "payload sha256 {}\n",
        crate::sha256::to_hex(&view.header.payload_sha256)
    ));
    let with_args = writer::uses_multipliers(&bytes);
    let layout = writer::detect_layout(&bytes)?;
    out.push_str(&format!(
        "term_schema    {} ({})\n",
        layout.schema(),
        layout.name()
    ));
    if layout.is_schema6() {
        let bank = view.sections.first().map(|section| &section.bank);
        out.push_str(&format!(
            "bank_header    {} bytes, flags {:#x}, table {} entries\n",
            layout.bank_header_len(),
            bank.map_or(0, |bank| bank.flags),
            bank.map_or(0, |bank| bank.arg_table_count),
        ));
        if let Some(section) = view.sections.first() {
            out.push_str(&format!(
                "time_unit      {}  bank_mode {}\n",
                section.time_unit, section.bank_mode
            ));
        }
    }
    out.push_str(&format!(
        "multipliers    {}\n",
        if with_args {
            "present (17 x i32 per term)"
        } else {
            "absent"
        }
    ));

    out.push_str("\nidx  body name        coord alpha     terms      offset      length  args\n");
    for (index, section) in view.sections.iter().enumerate() {
        out.push_str(&format!(
            "{index:>3}  {:>4} {:<11} {:>5} {:>5} {:>9} {:>11} {:>11}  {}\n",
            section.body_id,
            theory::body_name(section.body_id),
            section.coordinate,
            section.alpha,
            section.term_count,
            section.term_offset,
            section.term_len,
            if section.bank.flags & 1 == 0 {
                "-"
            } else {
                "y"
            },
        ));
    }
    if let Some(index) = terms {
        let section = view
            .sections
            .get(index)
            .ok_or_else(|| format!("section {index} does not exist"))?;
        let [phi0, phi1, s, c] = writer::read_planes(&bytes, section);
        let multipliers = writer::read_multipliers(&bytes, section);
        out.push_str(&format!(
            "\nsection {index}: body {} coord {} alpha {}\n",
            theory::body_name(section.body_id),
            section.coordinate,
            section.alpha
        ));
        if section.term_schema == writer::Layout::Schema6.schema() {
            out.push_str(&format!(
                "  shared argument table: {} entries at {:#x}\n",
                section.bank.arg_table_count, section.bank.args_offset
            ));
        }
        out.push_str(
            "  #          phi0                 phi1                    S                    C\n",
        );
        for term in 0..phi0.len() {
            out.push_str(&format!(
                "  {:>4}  {:>20.15e} {:>20.15e} {:>20.15e} {:>20.15e}",
                term, phi0[term], phi1[term], s[term], c[term]
            ));
            if let Some(rows) = &multipliers {
                let non_zero: Vec<String> = rows[term]
                    .iter()
                    .enumerate()
                    .filter(|(_, value)| **value != 0)
                    .map(|(argument, value)| format!("{argument}:{value}"))
                    .collect();
                out.push_str(&format!("  [{}]", non_zero.join(" ")));
            }
            out.push('\n');
        }
    }
    Ok(out)
}
