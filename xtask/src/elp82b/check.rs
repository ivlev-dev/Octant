//! `check`: raw hashes, byte-for-byte reproducibility and container validation.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::elp82b::calibration;
use crate::elp82b::container;
use crate::elp82b::convert::{self, CONTAINER_FILE, MANIFEST_FILE};
use crate::elp82b::parse::{Dataset, SeriesData};
use crate::elp82b::spec;
use crate::sha256;
use crate::sums;

/// `check` command.
pub fn run(config: &crate::elp82b::Config) -> Result<String, String> {
    let output = convert::build_outputs(&config.raw_dir)?;
    verify_calibration(&output.dataset)?;

    let expected: BTreeSet<String> = [
        CONTAINER_FILE.to_string(),
        MANIFEST_FILE.to_string(),
        "SHA256SUMS".to_string(),
    ]
    .into_iter()
    .collect();
    verify_output_directory(&config.out_dir, &expected)?;

    let container_path = config.out_dir.join(CONTAINER_FILE);
    let committed = fs::read(&container_path).map_err(|error| {
        format!(
            "{}: {error}\nrun `cargo xtask elp82b convert` to regenerate the data container",
            container_path.display()
        )
    })?;
    compare_bytes(&container_path, &output.built.bytes, &committed)?;

    let view = container::parse(&output.built.bytes)
        .map_err(|error| format!("{CONTAINER_FILE}: generated container is invalid: {error}"))?;
    if view.header.theory_id != spec::THEORY_ID {
        return Err(format!(
            "{CONTAINER_FILE}: theory_id is {}, expected {}",
            view.header.theory_id,
            spec::THEORY_ID
        ));
    }
    if view.sections.len() != spec::TOTAL_SECTIONS {
        return Err(format!(
            "{CONTAINER_FILE}: parsed {} sections, expected {}",
            view.sections.len(),
            spec::TOTAL_SECTIONS
        ));
    }
    let terms: u64 = view.sections.iter().map(|section| section.term_count).sum();
    if terms != spec::TOTAL_TERMS as u64 {
        return Err(format!(
            "{CONTAINER_FILE}: parsed {terms} terms, expected {}",
            spec::TOTAL_TERMS
        ));
    }
    // Decode every term to exercise the SoA layout, not just its bounds.
    for section in &view.sections {
        let decoded = container::read_terms(&output.built.bytes, section)
            .map_err(|error| format!("{CONTAINER_FILE}: series {}: {error}", section.series_id))?;
        if decoded.len() as u64 != section.term_count {
            return Err(format!(
                "{CONTAINER_FILE}: series {} decoded {} terms, expected {}",
                section.series_id,
                decoded.len(),
                section.term_count
            ));
        }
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
    if parsed_sums.len() != 2 {
        return Err(format!(
            "{}: expected 2 checksum entries, found {}",
            sums_path.display(),
            parsed_sums.len()
        ));
    }
    let container_digest = parsed_sums
        .get(CONTAINER_FILE)
        .ok_or_else(|| format!("{}: missing {CONTAINER_FILE} entry", sums_path.display()))?;
    if *container_digest != sha256::to_hex(&output.built.file_sha256) {
        return Err(format!(
            "{}: {CONTAINER_FILE} digest mismatch",
            sums_path.display()
        ));
    }
    let manifest_digest = parsed_sums
        .get(MANIFEST_FILE)
        .ok_or_else(|| format!("{}: missing {MANIFEST_FILE} entry", sums_path.display()))?;
    if *manifest_digest != sha256::to_hex(&output.manifest_sha256) {
        return Err(format!(
            "{}: {MANIFEST_FILE} digest mismatch",
            sums_path.display()
        ));
    }

    let mut report = String::new();
    report.push_str("check OK\n");
    report.push_str(&format!(
        "  raw files: {} SHA-256 verified\n",
        output.inputs.hashes.len()
    ));
    report.push_str(&format!(
        "  container: {CONTAINER_FILE}, {} sections, {} terms, {} bytes reproduced byte-for-byte\n",
        view.sections.len(),
        terms,
        output.built.bytes.len()
    ));
    report.push_str(&format!(
        "  sha256 {}  payload {}\n",
        output.built.file_hash_hex(),
        output.built.payload_hash_hex()
    ));
    report.push_str("  manifest.toml and SHA256SUMS match\n");
    Ok(report)
}

fn verify_calibration(dataset: &Dataset) -> Result<(), String> {
    let cases: [(&str, [i16; 4], bool, f64); 3] = [
        ("ELP1", [0, 0, 1, 0], false, 22_639.585_779_999_783),
        ("ELP1", [2, 0, -1, 0], false, 4_586.438_303_048_241),
        ("ELP3", [0, 0, 0, 0], true, 385_000.528_986_803_3),
    ];
    for (name, multipliers, distance, expected) in cases {
        let term = find_term(dataset, name, multipliers).ok_or_else(|| {
            format!("calibration check: term {multipliers:?} not found in {name}")
        })?;
        let coefs: [f64; 6] = term
            .coefs
            .as_slice()
            .try_into()
            .map_err(|_| format!("{name}: expected six derivative columns"))?;
        let partials: [f64; 5] = term
            .cal_partials
            .as_slice()
            .try_into()
            .map_err(|_| format!("{name}: expected five calibration partials"))?;
        let official = calibration::effective_amplitude(&coefs, term.amplitude, distance);
        let stored = calibration::from_partials(term.amplitude, &partials);
        if (official - expected).abs() > 1e-9 {
            return Err(format!(
                "{name} {multipliers:?}: official A_eff {official}, expected {expected}; \
                 the notice's Table G assigns B2 to DELG and B3 to DELE"
            ));
        }
        if (stored - official).abs() > 1e-9 {
            return Err(format!(
                "{name} {multipliers:?}: stored partials give {stored}, official {official}"
            ));
        }
    }
    Ok(())
}

fn find_term<'a>(
    dataset: &'a Dataset,
    name: &str,
    multipliers: [i16; 4],
) -> Option<&'a crate::elp82b::parse::Term> {
    let series: &SeriesData = dataset
        .series
        .iter()
        .find(|series| series.spec.name == name)?;
    series
        .terms
        .iter()
        .find(|term| term.multipliers == multipliers)
}

fn verify_output_directory(dir: &Path, expected: &BTreeSet<String>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|error| {
        format!(
            "{}: {error}\nrun `cargo xtask elp82b convert` to regenerate the data container",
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
