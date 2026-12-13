//! Conversion: raw VSOP87 → `.octant` + `manifest.toml` + `SHA256SUMS`.

use std::fs;
use std::io::Write;
use std::path::Path;

use crate::config::Config;
use crate::container;
use crate::inputs;
use crate::manifest_out::{self, VariantOutput};
use crate::parse;
use crate::sha256;
use crate::spec::{TOTAL_SECTIONS, TOTAL_TERMS, VARIANTS};
use crate::sums;

/// Builds all containers in memory after validating the raw inputs.
pub fn build_outputs(raw_dir: &Path) -> Result<Vec<VariantOutput>, String> {
    inputs::verify_raw_inputs(raw_dir)?;

    let mut outputs = Vec::with_capacity(VARIANTS.len());
    let mut sections = 0usize;
    let mut terms = 0usize;
    for variant in &VARIANTS {
        let data = parse::parse_variant(raw_dir, variant)?;
        sections += data.section_count();
        terms += data.term_count();
        let built = container::build(&data)?;
        outputs.push(VariantOutput { data, built });
    }

    if sections != TOTAL_SECTIONS {
        return Err(format!(
            "expected {TOTAL_SECTIONS} sections overall, built {sections}"
        ));
    }
    if terms != TOTAL_TERMS {
        return Err(format!(
            "expected {TOTAL_TERMS} terms overall, built {terms}"
        ));
    }
    Ok(outputs)
}

/// Renders the checksum file for all generated artifacts.
pub fn render_sums(outputs: &[VariantOutput], manifest_sha256: [u8; 32]) -> String {
    let mut entries: Vec<(String, [u8; 32])> = outputs
        .iter()
        .map(|output| {
            (
                output.data.variant.file.to_string(),
                output.built.file_sha256,
            )
        })
        .collect();
    entries.push(("manifest.toml".to_string(), manifest_sha256));
    sums::render(&entries)
}

/// `convert` command.
pub fn run(config: &Config) -> Result<String, String> {
    let outputs = build_outputs(&config.raw_dir)?;
    fs::create_dir_all(&config.out_dir)
        .map_err(|error| format!("{}: {error}", config.out_dir.display()))?;

    for output in &outputs {
        let path = config.out_dir.join(output.data.variant.file);
        write_atomic(&path, &output.built.bytes)?;
    }

    let manifest = manifest_out::render(&outputs);
    let manifest_path = config.out_dir.join("manifest.toml");
    write_atomic(&manifest_path, manifest.as_bytes())?;
    let manifest_sha256 = sha256::hash(manifest.as_bytes());

    let checksums = render_sums(&outputs, manifest_sha256);
    let sums_path = config.out_dir.join("SHA256SUMS");
    write_atomic(&sums_path, checksums.as_bytes())?;

    let mut report = String::new();
    report.push_str("converted VSOP87 data:\n");
    let mut total_len = 0u64;
    let mut total_terms = 0usize;
    for output in &outputs {
        total_len += output.built.bytes.len() as u64;
        total_terms += output.data.term_count();
        report.push_str(&format!(
            "  {:<16} sections {:>3}  terms {:>6}  {:>9} bytes  sha256 {}\n",
            output.data.variant.file,
            output.built.sections.len(),
            output.data.term_count(),
            output.built.bytes.len(),
            output.built.file_hash_hex(),
        ));
    }
    report.push_str(&format!(
        "  total: {} sections, {total_terms} terms, {total_len} bytes\n",
        outputs
            .iter()
            .map(|output| output.built.sections.len())
            .sum::<usize>()
    ));
    report.push_str(&format!(
        "  wrote {} and SHA256SUMS\n",
        manifest_path.display()
    ));
    Ok(report)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let temporary = path.with_extension(format!("tmp{}", std::process::id()));
    {
        let mut file = fs::File::create(&temporary)
            .map_err(|error| format!("{}: {error}", temporary.display()))?;
        file.write_all(bytes)
            .map_err(|error| format!("{}: {error}", temporary.display()))?;
        file.sync_all()
            .map_err(|error| format!("{}: {error}", temporary.display()))?;
    }
    fs::rename(&temporary, path).map_err(|error| {
        let _ = fs::remove_file(&temporary);
        format!("{}: {error}", path.display())
    })
}
