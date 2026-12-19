//! `dump`: print the v3 header, section table and (optionally) one term bank.

use std::fs;
use std::path::Path;

use crate::container4::{self, BankLayout, SectionView};

/// `dump` command.
pub fn run(path: &Path, terms_section: Option<usize>) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let view = container4::parse(&bytes).map_err(|error| format!("{}: {error}", path.display()))?;

    let mut out = String::new();
    out.push_str(&format!("file: {}\n", path.display()));
    out.push_str(&format!("format_version: {}\n", view.header.format_version));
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
    if let Some(first) = view.sections.first() {
        out.push_str(&format!(
            "term_schema: {}  layout: {:?}  arg_set: {}  param_set: {}\n",
            first.term_schema, first.layout, first.arg_set, first.param_set
        ));
    }
    out.push_str(
        "idx series file  coord kind t_power layout time_unit args max coef cal period terms offset len\n",
    );
    for (index, section) in view.sections.iter().enumerate() {
        let arg_ids: Vec<String> = section.arg_ids[..usize::from(section.arg_count)]
            .iter()
            .map(u8::to_string)
            .collect();
        out.push_str(&format!(
            "{index:>3} {:>6} {:<5} {:>5} {:>4} {:>7} {:>7} {:>9} [{}] {:>3} {:>4} {:>3} {:>6} {:>5} {:>8} {:>8}\n",
            section.series_id,
            series_name(u16::try_from(section.series_id).unwrap_or(u16::MAX)),
            section.coordinate,
            kind_name(section.kind),
            section.alpha,
            layout_name(section.layout),
            section.time_unit,
            arg_ids.join(","),
            section.arg_max_power,
            section.coef_count,
            section.cal_count,
            if section.has_period != 0 { "yes" } else { "no" },
            section.term_count,
            section.term_offset,
            section.term_len,
        ));
    }

    if let Some(index) = terms_section {
        let section = view
            .sections
            .get(index)
            .ok_or_else(|| format!("section index {index} is out of range"))?;
        out.push_str(&format!(
            "\nterms of section {index} (series {}, coordinate {}, t^{}, {:?}):\n",
            section.series_id, section.coordinate, section.alpha, section.layout
        ));
        if section.layout.is_multi_arg() {
            dump_multi(&mut out, &bytes, section);
        } else {
            dump_linear(&mut out, &bytes, section);
        }
    }

    Ok(out)
}

fn dump_multi(out: &mut String, bytes: &[u8], section: &SectionView) {
    let planes = container4::read_multi_arg(bytes, section);
    let count = section.bank.count as usize;
    let arg_count = usize::from(section.arg_count);
    let coef_count = usize::from(section.coef_count);
    let cal_count = usize::from(section.cal_count);
    out.push_str("  index multipliers A phase coefs cal_b cal_partials\n");
    for index in 0..count {
        let multipliers: Vec<String> = (0..arg_count)
            .map(|arg| planes.multiplier(index, arg, count).to_string())
            .collect();
        let coefs: Vec<String> = (0..coef_count)
            .map(|coef| format!("{:.6}", planes.coefficients[coef * count + index]))
            .collect();
        let partials: Vec<String> = (0..cal_count)
            .map(|parameter| format!("{:.6e}", planes.cal_partials[parameter * count + index]))
            .collect();
        let bias = planes.cal_bias.get(index).copied().unwrap_or(0.0);
        out.push_str(&format!(
            "  {index:>5} [{}] {:.9e} {:.9e} [{}] {:.9e} [{}]\n",
            multipliers.join(","),
            planes.amplitudes[index],
            planes.phases[index],
            coefs.join(","),
            bias,
            partials.join(","),
        ));
    }
}

fn dump_linear(out: &mut String, bytes: &[u8], section: &SectionView) {
    let [phi0, phi1, s, c] = container4::read_planes(bytes, section);
    out.push_str("  index S C phi0 phi1\n");
    for index in 0..s.len() {
        out.push_str(&format!(
            "  {index:>5} {:.9e} {:.9e} {:.9e} {:.9e}\n",
            s[index], c[index], phi0[index], phi1[index]
        ));
    }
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

fn layout_name(layout: BankLayout) -> &'static str {
    match layout {
        BankLayout::LinearShared => "v5-shared",
        BankLayout::LinearPerTerm => "v5-linear",
        BankLayout::MultiArg => "v5-multi",
        BankLayout::Numeric => "v5-numeric",
    }
}
