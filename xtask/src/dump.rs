//! `dump`: print the header and section table of a `.octant` file.

use std::fs;
use std::path::Path;

use crate::container;

/// `dump` command.
pub fn run(path: &Path, terms_section: Option<usize>) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let view = container::parse(&bytes).map_err(|error| format!("{}: {error}", path.display()))?;

    let mut out = String::new();
    out.push_str(&format!("file: {}\n", path.display()));
    out.push_str(&format!("theory_id: {}\n", view.header.theory_id));
    out.push_str(&format!("total_len: {}\n", view.header.total_len));
    out.push_str(&format!("sections: {}\n", view.header.section_count));
    out.push_str(&format!(
        "payload_sha256: {}\n",
        crate::sha256::to_hex(&view.header.payload_sha256)
    ));
    out.push_str("idx body coord alpha terms offset len validity_start validity_end\n");
    for (index, section) in view.sections.iter().enumerate() {
        out.push_str(&format!(
            "{index:>3} {:>3} {:>5} {:>5} {:>5} {:>8} {:>8} {:.1} {:.1}\n",
            section.body_id,
            section.coordinate,
            section.alpha,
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
        let start = usize::try_from(section.term_offset)
            .map_err(|_| "term offset does not fit in usize".to_string())?;
        let count = usize::try_from(section.term_count)
            .map_err(|_| "term count does not fit in usize".to_string())?;
        out.push_str(&format!(
            "\nterms of section {index} (body {}, coord {}, alpha {}):\n",
            section.body_id, section.coordinate, section.alpha
        ));
        out.push_str("  index                A                B                C\n");
        for term in 0..count {
            let offset = start + term * container::TERM_LEN;
            let a = decode_f64(&bytes, offset)?;
            let b = decode_f64(&bytes, offset + 8)?;
            let c = decode_f64(&bytes, offset + 16)?;
            out.push_str(&format!(
                "  {term:>5} {a:>16.11e} {b:>16.11e} {c:>16.11e}\n"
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
