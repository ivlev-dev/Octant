//! `elpmpp02 check`: raw hashes, reproducibility, layout and Table 8 controls.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::container4::{
    self, BANK_FLAG_ZERO_A, BANK_FLAG_ZERO_B, BANK_MODE_MULTI_ARG, TIME_UNIT_CENTURY,
};
use crate::elpmpp02::convert::{self, CHECKSUMS_FILE, MANIFEST_FILE};
use crate::elpmpp02::model::{VALIDITY, Variant};
use crate::elpmpp02::reference::{self, TOLERANCE_KM, TOLERANCE_KM_PER_DAY};
use crate::sha256;
use crate::sums;

/// `check` command.
pub fn run(config: &convert::Config) -> Result<String, String> {
    let output = convert::build_outputs(&config.raw_dir, &config.variants)?;
    let rebuilt = convert::build_outputs(&config.raw_dir, &config.variants)?;
    for (left, right) in output.variants.iter().zip(&rebuilt.variants) {
        if left.built.bytes != right.built.bytes {
            return Err("v5 conversion is not deterministic".to_string());
        }
    }
    if output.manifest != rebuilt.manifest || output.checksums != rebuilt.checksums {
        return Err("manifest or checksum rendering is not deterministic".to_string());
    }

    let out_dir = if config.out.extension().is_some_and(|ext| ext == "octant") {
        config
            .out
            .parent()
            .ok_or_else(|| "output file has no parent directory".to_string())?
    } else {
        config.out.as_path()
    };

    let manifest_path = out_dir.join(MANIFEST_FILE);
    let manifest_text = fs::read_to_string(&manifest_path)
        .map_err(|error| format!("{}: {error}", manifest_path.display()))?;
    if manifest_text != output.manifest {
        return Err(format!(
            "{}: manifest differs from a fresh build",
            manifest_path.display()
        ));
    }
    let sums_path = out_dir.join(CHECKSUMS_FILE);
    let sums_text = fs::read_to_string(&sums_path)
        .map_err(|error| format!("{}: {error}", sums_path.display()))?;
    if sums_text != output.checksums {
        return Err(format!(
            "{}: checksum file differs from a fresh build",
            sums_path.display()
        ));
    }
    let parsed_sums = sums::parse(&sums_text, &sums_path)?;
    let expected_names: BTreeSet<String> = output
        .variants
        .iter()
        .map(|variant| variant.file.clone())
        .chain(std::iter::once(MANIFEST_FILE.to_string()))
        .collect();
    let actual_names: BTreeSet<String> = parsed_sums.keys().cloned().collect();
    if actual_names != expected_names {
        return Err(format!(
            "{}: entries {:?} do not match expected {:?}",
            sums_path.display(),
            actual_names,
            expected_names
        ));
    }

    let mut report = String::new();
    report.push_str("elpmpp02 check\n");
    report.push_str(&format!(
        "  raw: {} files, {} bytes, every SHA-256 verified\n",
        crate::elpmpp02::inputs::SOURCES.len(),
        output.inputs.bytes
    ));

    for variant in &output.variants {
        let path = out_dir.join(&variant.file);
        let on_disk = fs::read(&path).map_err(|error| {
            format!(
                "{}: {error}\nrun `cargo xtask elpmpp02 convert` first",
                path.display()
            )
        })?;
        if on_disk != variant.built.bytes {
            return Err(format!(
                "{}: on-disk container differs from a fresh build ({} vs {} bytes)",
                path.display(),
                on_disk.len(),
                variant.built.bytes.len()
            ));
        }
        let digest = sha256::to_hex(&sha256::hash(&on_disk));
        if parsed_sums.get(&variant.file) != Some(&digest) {
            return Err(format!(
                "{}: SHA256SUMS entry does not match the container",
                sums_path.display()
            ));
        }
        let manifest_digest = sha256::to_hex(&output.manifest_sha256);
        if parsed_sums.get(MANIFEST_FILE) != Some(&manifest_digest) {
            return Err(format!(
                "{}: manifest entry does not match",
                sums_path.display()
            ));
        }

        let view =
            container4::parse(&on_disk).map_err(|error| format!("{}: {error}", path.display()))?;
        if view.header.theory_id != convert::THEORY_ID {
            return Err(format!(
                "{}: theory_id {}, expected {}",
                path.display(),
                view.header.theory_id,
                convert::THEORY_ID
            ));
        }
        if view.header.format_version != container4::FORMAT_VERSION {
            return Err(format!("{}: wrong format_version", path.display()));
        }
        if view.sections.len() != variant.built.sections.len() {
            return Err(format!(
                "{}: {} sections, expected {}",
                path.display(),
                view.sections.len(),
                variant.built.sections.len()
            ));
        }
        let terms: u64 = view.sections.iter().map(|section| section.term_count).sum();
        if terms != variant.built.term_count() {
            return Err(format!(
                "{}: {terms} terms, expected {}",
                path.display(),
                variant.built.term_count()
            ));
        }
        for section in &view.sections {
            if section.body_id != 12
                || section.frame != 4
                || section.frame_scheme != 0
                || section.coordinate_system != 2
                || section.units != 4
                || section.time_scale != 1
                || section.arg_set != 2
                || section.param_set != variant.variant.param_set()
                || section.time_unit != TIME_UNIT_CENTURY
                || section.bank_mode != BANK_MODE_MULTI_ARG
                || section.arg_max_power != 4
                || section.coef_count != 0
                || section.cal_kind != 0
                || section.cal_count != 0
                || section.has_period != 0
                || section.validity_start != VALIDITY.0
                || section.validity_end != VALIDITY.1
            {
                return Err(format!(
                    "{}: unexpected section metadata (coord {}, series {}, alpha {})",
                    path.display(),
                    section.coordinate,
                    section.series_id,
                    section.alpha
                ));
            }
            if section.term_len % 64 != 0 || section.term_offset % 64 != 0 {
                return Err(format!("{}: misaligned bank", path.display()));
            }
        }

        // Term parity against the raw parser, bit-for-bit.
        let sections = crate::elpmpp02::parse::build_sections(&output.dataset, variant.variant);
        if sections.len() != view.sections.len() {
            return Err(format!(
                "{}: raw section count {} != container {}",
                path.display(),
                sections.len(),
                view.sections.len()
            ));
        }
        for (raw, section) in sections.iter().zip(&view.sections) {
            let planes = container4::read_multi_arg(&on_disk, section);
            if section.coordinate != raw.coordinate
                || section.series_id != u32::from(raw.series_id)
                || section.alpha != raw.alpha
                || section.kind != raw.kind
                || section.arg_count != raw.arg_count
                || section.arg_ids[..usize::from(raw.arg_count)]
                    != (0..raw.arg_count).collect::<Vec<_>>()[..]
            {
                return Err(format!(
                    "{}: raw section (coord {}, series {}) does not match container",
                    path.display(),
                    raw.coordinate,
                    raw.series_id
                ));
            }
            let count = raw.amplitudes.len();
            if planes.amplitudes.len() != count
                || planes.phases.len() != count
                || planes.multipliers.len() != count * usize::from(raw.arg_count)
            {
                return Err(format!(
                    "{}: plane lengths differ for coord {}, series {}",
                    path.display(),
                    raw.coordinate,
                    raw.series_id
                ));
            }
            for index in 0..count {
                if planes.amplitudes[index].to_bits() != raw.amplitudes[index].to_bits()
                    || planes.phases[index].to_bits() != raw.phases[index].to_bits()
                {
                    return Err(format!(
                        "{}: term {index} differs for coord {}, series {}",
                        path.display(),
                        raw.coordinate,
                        raw.series_id
                    ));
                }
                for arg in 0..usize::from(raw.arg_count) {
                    if planes.multiplier(index, arg, count) != raw.multipliers[arg * count + index]
                    {
                        return Err(format!(
                            "{}: multiplier ({arg},{index}) differs",
                            path.display()
                        ));
                    }
                }
            }
            if raw.series_id == 1 {
                if section.bank.flags & BANK_FLAG_ZERO_B == 0
                    || section.bank.flags & BANK_FLAG_ZERO_A != 0
                {
                    return Err(format!(
                        "{}: main section flags {:#x} unexpected",
                        path.display(),
                        section.bank.flags
                    ));
                }
            } else if section.bank.flags & (BANK_FLAG_ZERO_A | BANK_FLAG_ZERO_B) != 0 {
                return Err(format!(
                    "{}: perturbation section has zero plane flag {:#x}",
                    path.display(),
                    section.bank.flags
                ));
            }
        }

        let (worst_km, worst_km_day) = reference::check_controls(&output.dataset, variant.variant)?;
        if worst_km > TOLERANCE_KM || worst_km_day > TOLERANCE_KM_PER_DAY {
            return Err(format!(
                "{}: Table 8 mismatch: {worst_km:.6} km, {worst_km_day:.6} km/day (tol {TOLERANCE_KM}/{TOLERANCE_KM_PER_DAY})",
                variant.variant.name()
            ));
        }
        report.push_str(&format!(
            "  {:<5} param_set {}  sections {:>2}  terms {:>5}  {:>7} B  sha256 {}\n",
            variant.variant.name(),
            variant.variant.param_set(),
            view.sections.len(),
            terms,
            on_disk.len(),
            digest,
        ));
        report.push_str(&format!(
            "        Table 8 controls: worst {worst_km:.3e} km, {worst_km_day:.3e} km/day (ok)\n"
        ));
    }
    report.push_str("  manifest.toml and SHA256SUMS match; rebuild is byte-for-byte identical\n");
    Ok(report)
}

/// Returns a human-readable list of variants present in `dir`.
pub fn detect_variants(dir: &Path) -> Result<Vec<Variant>, String> {
    let mut variants = Vec::new();
    for variant in Variant::ALL {
        if dir.join(variant.file_name()).is_file() {
            variants.push(variant);
        }
    }
    if variants.is_empty() {
        return Err(format!(
            "{}: no elpmpp02-*.octant container found",
            dir.display()
        ));
    }
    Ok(variants)
}
