//! `vsop87 check6`: verify raw hashes, rebuild, compare byte-for-byte and
//! check every term against the raw parser.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::container4::{
    self, BANK_FLAG_LINEAR, BANK_FLAG_PER_TERM_PHI, BANK_FLAG_ZERO_S, BANK_MODE_LINEAR_PER_TERM,
    BankLayout, SCHEMA6_BANK_HEADER_LEN, SCHEMA6_BANK_VERSION, SectionView, TERM_SCHEMA,
    TIME_UNIT_MILLENNIUM,
};
use crate::sha256;
use crate::sums;
use crate::vsop87::Config;
use crate::vsop87::convert6::{self, MANIFEST_FILE, VariantOutput};

/// `check6` command.
pub fn run(config: &Config) -> Result<String, String> {
    // Rebuilds from raw data; `build_outputs` verifies the raw SHA-256 set.
    let output = convert6::build_outputs(&config.raw_dir)?;

    let expected_artifacts: BTreeSet<String> = output
        .variants
        .iter()
        .map(|variant| variant.file.clone())
        .chain(std::iter::once(MANIFEST_FILE.to_string()))
        .collect();
    let mut allowed = expected_artifacts.clone();
    allowed.insert("SHA256SUMS".to_string());
    verify_output_directory(&config.out_dir, &allowed)?;

    let mut total_bytes = 0_u64;
    let mut total_sections = 0_usize;
    for variant in &output.variants {
        let path = config.out_dir.join(&variant.file);
        let committed = fs::read(&path).map_err(|error| {
            format!(
                "{}: {error}\nrun `cargo xtask vsop87 convert6` to regenerate the data",
                path.display()
            )
        })?;
        check_container(variant, &committed)?;
        compare_bytes(&path, &variant.built.bytes, &committed)?;
        total_bytes += variant.built.bytes.len() as u64;
        total_sections += variant.built.sections.len();
    }

    let manifest_path = config.out_dir.join(MANIFEST_FILE);
    let committed_manifest = fs::read_to_string(&manifest_path)
        .map_err(|error| format!("{}: {error}", manifest_path.display()))?;
    compare_text(&manifest_path, &output.manifest, &committed_manifest)?;

    let sums_path = config.out_dir.join("SHA256SUMS");
    let committed_sums = fs::read_to_string(&sums_path)
        .map_err(|error| format!("{}: {error}", sums_path.display()))?;
    compare_text(&sums_path, &output.checksums, &committed_sums)?;

    let parsed_sums = sums::parse(&committed_sums, &sums_path)?;
    if parsed_sums.len() != expected_artifacts.len() {
        return Err(format!(
            "{}: expected {} checksum entries, found {}",
            sums_path.display(),
            expected_artifacts.len(),
            parsed_sums.len()
        ));
    }
    for variant in &output.variants {
        let digest = parsed_sums.get(&variant.file).ok_or_else(|| {
            format!(
                "{}: missing entry for {}",
                sums_path.display(),
                variant.file
            )
        })?;
        let actual = sha256::to_hex(&variant.built.file_sha256);
        if *digest != actual {
            return Err(format!(
                "{}: entry for {} is {digest}, expected {actual}",
                sums_path.display(),
                variant.file
            ));
        }
    }
    let manifest_digest = parsed_sums
        .get(MANIFEST_FILE)
        .ok_or_else(|| format!("{}: missing manifest entry", sums_path.display()))?;
    if *manifest_digest != sha256::to_hex(&output.manifest_sha256) {
        return Err(format!(
            "{}: manifest.toml digest mismatch",
            sums_path.display()
        ));
    }

    let report = format!(
        "check6 OK\n  raw files: {} SHA-256 verified\n  containers: {} files, {} sections, \
         {} terms, {} bytes reproduced byte-for-byte\n  term parity: raw A/B/C -> S/C/phi0/phi1 \
         and alpha, bit-for-bit\n  manifest.toml and SHA256SUMS match\n",
        output.raw_hashes.len(),
        output.variants.len(),
        total_sections,
        output.total_terms(),
        total_bytes,
    );
    Ok(report)
}

fn check_container(variant: &VariantOutput, bytes: &[u8]) -> Result<(), String> {
    let view = container4::parse(bytes)
        .map_err(|error| format!("{}: generated container is invalid: {error}", variant.file))?;
    if view.header.theory_id != variant.data.variant.theory_id {
        return Err(format!(
            "{}: theory_id is {}, expected {}",
            variant.file, view.header.theory_id, variant.data.variant.theory_id
        ));
    }
    if view.sections.len() != variant.built.sections.len() {
        return Err(format!(
            "{}: parsed {} sections, expected {}",
            variant.file,
            view.sections.len(),
            variant.built.sections.len()
        ));
    }
    if container4::detect_layout(bytes).map_err(|error| format!("{}: {error}", variant.file))?
        != BankLayout::LinearPerTerm
    {
        return Err(format!(
            "{}: container does not use the linear per-term layout",
            variant.file
        ));
    }

    for section in &view.sections {
        check_section(section, bytes, &variant.file)?;
    }
    check_parity(variant, &view)?;
    Ok(())
}

fn check_section(section: &SectionView, bytes: &[u8], file: &str) -> Result<(), String> {
    if section.term_schema != TERM_SCHEMA {
        return Err(format!(
            "{file}: unexpected term_schema {}",
            section.term_schema
        ));
    }
    if section.time_unit != TIME_UNIT_MILLENNIUM || section.bank_mode != BANK_MODE_LINEAR_PER_TERM {
        return Err(format!(
            "{file}: unexpected time_unit/bank_mode {}/{}",
            section.time_unit, section.bank_mode
        ));
    }
    if section.layout != BankLayout::LinearPerTerm {
        return Err(format!(
            "{file}: unexpected bank layout {:?}",
            section.layout
        ));
    }
    if section.kind != 2 {
        return Err(format!("{file}: unexpected kind {}", section.kind));
    }
    if section.series_id != 0 {
        return Err(format!(
            "{file}: unexpected series_id {}",
            section.series_id
        ));
    }
    if section.arg_count != 0
        || section.coef_count != 0
        || section.arg_set != 0
        || section.param_set != 0
        || section.cal_kind != 0
        || section.cal_count != 0
        || section.has_period != 0
    {
        return Err(format!("{file}: unexpected section extension values"));
    }
    let flags = section.bank.flags;
    if flags != BANK_FLAG_LINEAR | BANK_FLAG_PER_TERM_PHI | BANK_FLAG_ZERO_S {
        return Err(format!("{file}: unexpected bank flags {flags:#x}"));
    }
    if section.bank.idx != 0 || section.bank.args_offset != 0 || section.bank.arg_table_count != 0 {
        return Err(format!("{file}: per-term bank references a shared table"));
    }
    if section.bank.s != 0 {
        return Err(format!("{file}: zero S plane has a non-zero offset"));
    }
    if section.bank.c == 0 || section.bank.phi0 == 0 || section.bank.phi1 == 0 {
        return Err(format!("{file}: per-term planes are missing"));
    }
    if section.term_len < SCHEMA6_BANK_HEADER_LEN as u64 || section.term_len % 64 != 0 {
        return Err(format!(
            "{file}: unexpected bank length {}",
            section.term_len
        ));
    }
    // The bank header records the revision and its own length.
    let start = section.term_offset as usize;
    let end = start + section.term_len as usize;
    let bank = bytes
        .get(start..end)
        .ok_or_else(|| format!("{file}: bank is out of bounds"))?;
    if crate::container4::read_u16(bank, 144) != Some(SCHEMA6_BANK_VERSION) {
        return Err(format!("{file}: unexpected bank_version"));
    }
    if crate::container4::read_u64(bank, 136) != Some(section.term_len) {
        return Err(format!("{file}: bank_len does not match the section"));
    }
    Ok(())
}

fn check_parity(variant: &VariantOutput, view: &container4::ContainerView) -> Result<(), String> {
    let file = &variant.file;
    let mut seen = BTreeSet::new();
    for body in &variant.data.bodies {
        let body_id = body.body.body_id;
        for series in &body.series {
            let key = (body_id, series.coord, series.alpha);
            if !seen.insert(key) {
                return Err(format!("{file}: duplicate raw section {key:?}"));
            }
            let section = view
                .sections
                .iter()
                .find(|section| {
                    section.body_id == body_id
                        && section.coordinate == series.coord
                        && section.series_id == 0
                        && section.alpha == series.alpha
                })
                .ok_or_else(|| format!("{file}: missing section {key:?}"))?;
            if section.term_count != series.terms.len() as u64 {
                return Err(format!(
                    "{file}: section {key:?} has {} terms, raw has {}",
                    section.term_count,
                    series.terms.len()
                ));
            }
            let [phi0, phi1, s, c] = container4::read_planes(&variant.built.bytes, section);
            for (index, term) in series.terms.iter().enumerate() {
                if s[index].to_bits() != 0.0_f64.to_bits()
                    || c[index].to_bits() != term.a.to_bits()
                    || phi0[index].to_bits() != term.b.to_bits()
                    || phi1[index].to_bits() != term.c.to_bits()
                {
                    return Err(format!(
                        "{file}: term parity failure at {key:?} term {index}: \
                         expected S=0, C={}, phi0={}, phi1={}; got S={}, C={}, phi0={}, phi1={}",
                        term.a, term.b, term.c, s[index], c[index], phi0[index], phi1[index]
                    ));
                }
            }
        }
    }
    if seen.len() != view.sections.len() {
        return Err(format!(
            "{file}: {} raw sections but {} container sections",
            seen.len(),
            view.sections.len()
        ));
    }
    Ok(())
}

fn verify_output_directory(dir: &Path, expected: &BTreeSet<String>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|error| {
        format!(
            "{}: {error}\nrun `cargo xtask vsop87 convert6` to generate the data",
            dir.display()
        )
    })?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("{}: {error}", dir.display()))?;
        let file_type = entry
            .file_type()
            .map_err(|error| format!("{}: {error}", entry.path().display()))?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| format!("{}: non-UTF-8 file name", dir.display()))?;
        if file_type.is_dir() {
            return Err(format!(
                "{}: unexpected subdirectory '{name}'",
                dir.display()
            ));
        }
        if !file_type.is_file() {
            return Err(format!("{}: '{name}' is not a regular file", dir.display()));
        }
        if !expected.contains(&name) {
            return Err(format!("{}: unexpected file '{name}'", dir.display()));
        }
    }
    Ok(())
}

fn compare_bytes(path: &Path, expected: &[u8], actual: &[u8]) -> Result<(), String> {
    if expected == actual {
        return Ok(());
    }
    if expected.len() != actual.len() {
        return Err(format!(
            "{}: size differs: expected {} bytes, found {}",
            path.display(),
            expected.len(),
            actual.len()
        ));
    }
    let offset = expected
        .iter()
        .zip(actual)
        .position(|(left, right)| left != right)
        .unwrap_or(0);
    let start = offset.saturating_sub(8);
    let end = (offset + 8).min(expected.len());
    Err(format!(
        "{}: first difference at byte {offset}\n  expected {:02x?}\n  found    {:02x?}",
        path.display(),
        &expected[start..end],
        &actual[start..end]
    ))
}

fn compare_text(path: &Path, expected: &str, actual: &str) -> Result<(), String> {
    if expected == actual {
        return Ok(());
    }
    let expected_lines: Vec<&str> = expected.lines().collect();
    let actual_lines: Vec<&str> = actual.lines().collect();
    let limit = expected_lines.len().min(actual_lines.len());
    for index in 0..limit {
        if expected_lines[index] != actual_lines[index] {
            return Err(format!(
                "{}: first difference at line {}\n  expected: {}\n  found:    {}",
                path.display(),
                index + 1,
                expected_lines[index],
                actual_lines[index]
            ));
        }
    }
    Err(format!(
        "{}: line count differs: expected {}, found {}",
        path.display(),
        expected_lines.len(),
        actual_lines.len()
    ))
}
