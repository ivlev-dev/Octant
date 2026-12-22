//! `elpmpp02 convert`: build fetch-only ELP/MPP02 v5 containers.

use std::fs;
use std::io::Write as _;
use std::path::Path;

use crate::container4::{
    self, BANK_MODE_MULTI_ARG, BankData, BuiltContainer, MultiArgBank, SectionInput, SectionSpec,
    TIME_UNIT_CENTURY,
};
use crate::elpmpp02::inputs::{self, RawInputs};
use crate::elpmpp02::manifest;
use crate::elpmpp02::model::{VALIDITY, Variant};
use crate::elpmpp02::parse::{self, Dataset, SectionTerms};
use crate::sha256;
use crate::sums;

/// Manifest file name.
pub const MANIFEST_FILE: &str = "manifest.toml";
/// Checksums file name.
pub const CHECKSUMS_FILE: &str = "SHA256SUMS";
/// Container theory id.
pub const THEORY_ID: u16 = 11;
/// Validity note.
pub const VALIDITY_NOTE: &str =
    "J2000 +/- 4000 Julian years (conservative project window; the notice publishes none)";

/// One converted variant.
pub struct VariantOutput {
    /// Calibration variant.
    pub variant: Variant,
    /// Built container.
    pub built: BuiltContainer,
    /// Output file name.
    pub file: String,
}

/// Everything produced by one `convert` run.
pub struct Output {
    /// Verified raw inputs.
    pub inputs: RawInputs,
    /// Parsed raw dataset.
    pub dataset: Dataset,
    /// Converted variants in request order.
    pub variants: Vec<VariantOutput>,
    /// Rendered manifest.
    pub manifest: String,
    /// SHA-256 of the manifest.
    pub manifest_sha256: [u8; 32],
    /// Rendered checksum file.
    pub checksums: String,
}

/// A parsed config for the commands.
#[derive(Clone, Debug)]
pub struct Config {
    /// Raw ELP/MPP02 directory.
    pub raw_dir: std::path::PathBuf,
    /// Output directory or file.
    pub out: std::path::PathBuf,
    /// Selected variants.
    pub variants: Vec<Variant>,
}

/// Parses, validates and builds the selected variants in memory.
pub fn build_outputs(raw_dir: &Path, variants: &[Variant]) -> Result<Output, String> {
    if variants.is_empty() {
        return Err("no variant selected".to_string());
    }
    let inputs = inputs::verify(raw_dir)?;
    let dataset = parse::parse_dataset(raw_dir)?;
    let mut outputs = Vec::with_capacity(variants.len());
    for &variant in variants {
        let sections = parse::build_sections(&dataset, variant);
        let built = build_container(&sections, variant)?;
        outputs.push(VariantOutput {
            variant,
            file: variant.file_name().to_string(),
            built,
        });
    }
    let manifest = manifest::render(&dataset, &outputs, &inputs);
    let manifest_sha256 = sha256::hash(manifest.as_bytes());
    let entries: Vec<(String, [u8; 32])> = outputs
        .iter()
        .map(|output| (output.file.clone(), output.built.file_sha256))
        .chain(std::iter::once((
            MANIFEST_FILE.to_string(),
            manifest_sha256,
        )))
        .collect();
    let checksums = sums::render(&entries);
    Ok(Output {
        inputs,
        dataset,
        variants: outputs,
        manifest,
        manifest_sha256,
        checksums,
    })
}

fn build_container(sections: &[SectionTerms], variant: Variant) -> Result<BuiltContainer, String> {
    let (validity_start, validity_end) = VALIDITY;
    let specs: Vec<SectionSpec> = sections
        .iter()
        .map(|section| {
            let mut arg_ids = [0_u8; 17];
            let count = usize::from(section.arg_count);
            for (index, id) in arg_ids[..count].iter_mut().enumerate() {
                *id = index as u8;
            }
            SectionSpec {
                body_id: 12,
                frame: 4,
                coordinate_system: 2,
                units: 4,
                time_scale: 1,
                kind: section.kind,
                alpha: section.alpha,
                coordinate: section.coordinate,
                validity_start,
                validity_end,
                series_id: section.series_id,
                time_unit: TIME_UNIT_CENTURY,
                bank_mode: BANK_MODE_MULTI_ARG,
                arg_count: section.arg_count,
                coef_count: 0,
                arg_set: 2,
                param_set: variant.param_set(),
                arg_ids,
                arg_max_power: 4,
                cal_kind: 0,
                cal_count: 0,
                cal_param_ids: [0; 8],
                has_period: false,
            }
        })
        .collect();
    let banks: Vec<MultiArgBank<'_>> = sections
        .iter()
        .map(|section| MultiArgBank {
            amplitudes: &section.amplitudes,
            phases: &section.phases,
            multipliers: &section.multipliers,
            coefficients: &[],
            cal_bias: None,
            cal_partials: None,
            periods: None,
            arg_count: section.arg_count,
            coef_count: 0,
            cal_count: 0,
        })
        .collect();
    let inputs: Vec<SectionInput<'_>> = specs
        .iter()
        .zip(&banks)
        .map(|(spec, bank)| SectionInput {
            spec,
            bank: BankData::MultiArg(*bank),
        })
        .collect();
    container4::build(THEORY_ID, "", &inputs)
}

/// `convert` command.
pub fn run(config: &Config) -> Result<String, String> {
    let output = build_outputs(&config.raw_dir, &config.variants)?;
    let out = &config.out;
    let file_mode = out
        .extension()
        .is_some_and(|extension| extension == "octant");
    if file_mode {
        if output.variants.len() != 1 {
            return Err("--out <file.octant> requires a single --variant".to_string());
        }
        if let Some(parent) = out.parent().filter(|parent| !parent.as_os_str().is_empty()) {
            fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
        }
        write_atomic(out, &output.variants[0].built.bytes)?;
    } else {
        fs::create_dir_all(out).map_err(|error| format!("{}: {error}", out.display()))?;
        for variant in &output.variants {
            write_atomic(&out.join(&variant.file), &variant.built.bytes)?;
        }
        write_atomic(&out.join(MANIFEST_FILE), output.manifest.as_bytes())?;
        write_atomic(&out.join(CHECKSUMS_FILE), output.checksums.as_bytes())?;
    }

    let mut report = String::new();
    report.push_str("ELP/MPP02 data: IMCCE/SYRTE; fetch-only, do not commit or redistribute\n");
    report.push_str("  layout: v5 multi-argument OCTBANK4 (term_schema 8, bank_version 4)\n");
    report.push_str(&format!(
        "  raw: {} files, {} bytes, every SHA-256 verified\n",
        inputs::SOURCES.len(),
        output.inputs.bytes
    ));
    for variant in &output.variants {
        report.push_str(&format!(
            "  {:<5} param_set {}  sections {:>2}  terms {:>5} (main {}, perturbations {})  {:>7} B  sha256 {}\n",
            variant.variant.name(),
            variant.variant.param_set(),
            variant.built.sections.len(),
            variant.built.term_count(),
            output.dataset.main_terms(),
            output.dataset.pert_terms(),
            variant.built.bytes.len(),
            variant.built.file_hash_hex(),
        ));
        report.push_str(&format!(
            "        payload sha256 {}  validity [{:.1}, {:.1}] ({VALIDITY_NOTE})\n",
            variant.built.payload_hash_hex(),
            VALIDITY.0,
            VALIDITY.1,
        ));
    }
    if file_mode {
        report.push_str(&format!(
            "  wrote {} ({} bytes)\n",
            out.display(),
            output.variants[0].built.bytes.len()
        ));
    } else {
        report.push_str(&format!(
            "  {}: {} ({} bytes)\n  {} written in {}\n",
            out.join(MANIFEST_FILE).display(),
            sha256::to_hex(&output.manifest_sha256),
            output.manifest.len(),
            CHECKSUMS_FILE,
            out.display()
        ));
    }
    Ok(report)
}

/// Writes `bytes` atomically using a temporary file in the same directory.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthetic_section_builds_a_valid_v5_container() {
        let section = SectionTerms {
            coordinate: 1,
            series_id: 1,
            alpha: 0,
            kind: 2,
            amplitudes: vec![1000.0],
            phases: vec![0.0],
            multipliers: vec![0, 0, 1, 0],
            arg_count: 4,
        };
        let built = build_container(&[section], Variant::Llr).expect("built");
        let view = container4::parse(&built.bytes).expect("parses");
        assert_eq!(view.header.theory_id, THEORY_ID);
        assert_eq!(view.header.format_version, 5);
        assert_eq!(view.sections.len(), 1);
        assert_eq!(view.sections[0].arg_set, 2);
        assert_eq!(view.sections[0].param_set, 2);
        assert_eq!(view.sections[0].arg_count, 4);
        assert_eq!(view.sections[0].alpha, 0);
        assert_eq!(view.sections[0].kind, 2);
        assert_eq!(view.sections[0].term_count, 1);
        assert_eq!(view.sections[0].validity_start, VALIDITY.0);
        assert_eq!(view.sections[0].validity_end, VALIDITY.1);
        let planes = container4::read_multi_arg(&built.bytes, &view.sections[0]);
        assert_eq!(planes.amplitudes, vec![1000.0]);
        assert_eq!(planes.multipliers, vec![0, 0, 1, 0]);
    }
}
