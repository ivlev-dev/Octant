//! `dump`: print the v2 header, section table and (optionally) one term bank.

use std::fs;
use std::path::Path;

use crate::elp82b::container;

/// `dump` command.
pub fn run(path: &Path, terms_section: Option<usize>) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let view = container::parse(&bytes).map_err(|error| format!("{}: {error}", path.display()))?;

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
    if let Some(first) = view.sections.first() {
        out.push_str(&format!(
            "term_schema: {}  term_size: {}  arg_set: {}  param_set: {}\n",
            first.term_schema, first.term_size, first.arg_set, first.param_set
        ));
    }
    out.push_str(
        "idx series file  coord kind t_power args max coef cal period terms offset len bank c_off ck cal_params\n",
    );
    for (index, section) in view.sections.iter().enumerate() {
        let arg_ids: Vec<String> = section.arg_ids[..usize::from(section.arg_count)]
            .iter()
            .map(u8::to_string)
            .collect();
        let cal_params: Vec<String> = section.cal_param_ids[..usize::from(section.cal_count)]
            .iter()
            .map(u8::to_string)
            .collect();
        out.push_str(&format!(
            "{index:>3} {:>6} {:<5} {:>5} {:>4} {:>7} [{}] {:>3} {:>4} {:>3} {:>6} {:>5} {:>8} {:>8} {:>6} {:>5} {:>2} [{}]\n",
            section.series_id,
            series_name(section.series_id),
            section.coordinate,
            kind_name(section.kind),
            section.alpha,
            arg_ids.join(","),
            section.arg_max_power,
            section.coef_count,
            section.cal_count,
            section.has_period,
            section.term_count,
            section.term_offset,
            section.term_len,
            section.bank.len,
            section.bank.c_off,
            section.cal_kind,
            cal_params.join(","),
        ));
    }

    if let Some(index) = terms_section {
        let section = view
            .sections
            .get(index)
            .ok_or_else(|| format!("section index {index} is out of range"))?;
        let terms = container::read_terms(&bytes, section)?;
        out.push_str(&format!(
            "\nterms of section {index} (series {}, coordinate {}, t^{}):\n",
            section.series_id, section.coordinate, section.alpha
        ));
        out.push_str("  index multipliers A phase coefs cal_b cal_partials period\n");
        for (term_index, term) in terms.iter().enumerate() {
            let multipliers: Vec<String> = term.multipliers.iter().map(i16::to_string).collect();
            let coefs: Vec<String> = term
                .coefs
                .iter()
                .map(|value| format!("{value:.6}"))
                .collect();
            let partials: Vec<String> = term
                .cal_partials
                .iter()
                .map(|value| format!("{value:.6e}"))
                .collect();
            let period = term
                .period
                .map_or_else(|| "-".to_string(), |value| format!("{value:.3}"));
            out.push_str(&format!(
                "  {term_index:>5} [{}] {:.9e} {:.9e} [{}] {:.9e} [{}] {period}\n",
                multipliers.join(","),
                term.amplitude,
                term.phase,
                coefs.join(","),
                term.cal_b,
                partials.join(","),
            ));
        }
    }

    Ok(out)
}

fn series_name(series_id: u16) -> &'static str {
    crate::elp82b::spec::file(series_id as u8).map_or("?", |file| file.name)
}

fn kind_name(kind: u8) -> &'static str {
    match kind {
        crate::elp82b::spec::KIND_COSINE => "cos",
        _ => "sin",
    }
}
