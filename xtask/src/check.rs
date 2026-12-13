//! `check`: verify raw hashes, reproducibly rebuild every container, compare
//! byte-for-byte, validate structure and checksum files.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::config::Config;
use crate::container;
use crate::convert;
use crate::manifest_out;
use crate::sha256;
use crate::sums;

/// `check` command.
pub fn run(config: &Config) -> Result<String, String> {
    // Verifies the raw set and its SHA256SUMS before parsing anything.
    let outputs = convert::build_outputs(&config.raw_dir)?;

    let manifest = manifest_out::render(&outputs);
    let manifest_sha256 = sha256::hash(manifest.as_bytes());
    let expected_sums = convert::render_sums(&outputs, manifest_sha256);

    let mut expected_artifacts: BTreeSet<String> = outputs
        .iter()
        .map(|output| output.data.variant.file.to_string())
        .collect();
    expected_artifacts.insert("manifest.toml".to_string());

    let mut allowed_files = expected_artifacts.clone();
    allowed_files.insert("SHA256SUMS".to_string());
    verify_output_directory(&config.out_dir, &allowed_files)?;

    let mut total_bytes = 0u64;
    for output in &outputs {
        let file = output.data.variant.file;
        let path = config.out_dir.join(file);
        let committed = fs::read(&path).map_err(|error| {
            format!(
                "{}: {error}\nrun `cargo xtask convert` to regenerate the data containers",
                path.display()
            )
        })?;

        compare_bytes(&path, &output.built.bytes, &committed)?;

        let view = container::parse(&output.built.bytes)
            .map_err(|error| format!("{file}: generated container is invalid: {error}"))?;
        if view.header.theory_id != output.data.variant.theory_id {
            return Err(format!(
                "{file}: theory_id is {}, expected {}",
                view.header.theory_id, output.data.variant.theory_id
            ));
        }
        if view.sections.len() != output.built.sections.len() {
            return Err(format!(
                "{file}: parsed {} sections, expected {}",
                view.sections.len(),
                output.built.sections.len()
            ));
        }
        total_bytes += output.built.bytes.len() as u64;
    }

    let manifest_path = config.out_dir.join("manifest.toml");
    let committed_manifest = fs::read_to_string(&manifest_path)
        .map_err(|error| format!("{}: {error}", manifest_path.display()))?;
    compare_text(&manifest_path, &manifest, &committed_manifest)?;

    let sums_path = config.out_dir.join("SHA256SUMS");
    let committed_sums = fs::read_to_string(&sums_path)
        .map_err(|error| format!("{}: {error}", sums_path.display()))?;
    compare_text(&sums_path, &expected_sums, &committed_sums)?;

    let parsed_sums = sums::parse(&committed_sums, &sums_path)?;
    if parsed_sums.len() != expected_artifacts.len() {
        return Err(format!(
            "{}: expected {} checksum entries, found {}",
            sums_path.display(),
            expected_artifacts.len(),
            parsed_sums.len()
        ));
    }
    for output in &outputs {
        let file = output.data.variant.file;
        let digest = parsed_sums
            .get(file)
            .ok_or_else(|| format!("{}: missing entry for {file}", sums_path.display()))?;
        let actual = sha256::to_hex(&output.built.file_sha256);
        if *digest != actual {
            return Err(format!(
                "{}: entry for {file} is {digest}, expected {actual}",
                sums_path.display()
            ));
        }
    }
    let manifest_digest = parsed_sums
        .get("manifest.toml")
        .ok_or_else(|| format!("{}: missing manifest entry", sums_path.display()))?;
    if *manifest_digest != sha256::to_hex(&manifest_sha256) {
        return Err(format!(
            "{}: manifest.toml digest mismatch",
            sums_path.display()
        ));
    }

    let mut report = String::new();
    report.push_str("check OK\n");
    report.push_str("  raw files: 45 SHA-256 verified\n");
    report.push_str(&format!(
        "  containers: {} files, {} sections, {} terms, {} bytes reproduced byte-for-byte\n",
        outputs.len(),
        outputs
            .iter()
            .map(|output| output.built.sections.len())
            .sum::<usize>(),
        outputs
            .iter()
            .map(|output| output.data.term_count())
            .sum::<usize>(),
        total_bytes
    ));
    for output in &outputs {
        report.push_str(&format!(
            "  {:<16} {:>9} bytes  {}\n",
            output.data.variant.file,
            output.built.bytes.len(),
            output.built.file_hash_hex(),
        ));
    }
    report.push_str("  manifest.toml and SHA256SUMS match\n");
    Ok(report)
}

fn verify_output_directory(dir: &Path, expected: &BTreeSet<String>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|error| {
        format!(
            "{}: {error}\nrun `cargo xtask convert` to regenerate the data containers",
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
