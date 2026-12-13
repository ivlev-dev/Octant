//! Conversion of the 36 ELP2000-82B series into `elp82b.octant`.

use std::fs;
use std::io::Write as _;
use std::path::Path;

use crate::elp82b::container::{self, BuiltContainer};
use crate::elp82b::inputs::{self, RawInputs};
use crate::elp82b::manifest_out;
use crate::elp82b::parse::{self, Dataset};
use crate::elp82b::spec;
use crate::sha256;
use crate::sums;

/// Container file name.
pub const CONTAINER_FILE: &str = "elp82b.octant";
/// Manifest file name.
pub const MANIFEST_FILE: &str = "manifest.toml";

/// Everything needed to write or verify the generated artifacts.
pub struct Output {
    /// Parsed raw dataset.
    pub dataset: Dataset,
    /// Verified raw inputs.
    pub inputs: RawInputs,
    /// Built container.
    pub built: BuiltContainer,
    /// Rendered manifest.
    pub manifest: String,
    /// SHA-256 of the manifest.
    pub manifest_sha256: [u8; 32],
    /// Rendered checksum file.
    pub checksums: String,
}

/// Parses, validates and builds everything in memory.
pub fn build_outputs(raw_dir: &Path) -> Result<Output, String> {
    let inputs = inputs::verify_raw_inputs(raw_dir)?;
    let dataset = parse::parse_dataset(raw_dir)?;
    let validity = spec::validity();
    let built = container::build(&dataset, validity)?;
    let manifest = manifest_out::render(&dataset, &built, &inputs, validity);
    let manifest_sha256 = sha256::hash(manifest.as_bytes());
    let checksums = sums::render(&[
        (CONTAINER_FILE.to_string(), built.file_sha256),
        (MANIFEST_FILE.to_string(), manifest_sha256),
    ]);
    Ok(Output {
        dataset,
        inputs,
        built,
        manifest,
        manifest_sha256,
        checksums,
    })
}

/// `convert` command.
pub fn run(config: &crate::elp82b::Config) -> Result<String, String> {
    let output = build_outputs(&config.raw_dir)?;
    fs::create_dir_all(&config.out_dir)
        .map_err(|error| format!("{}: {error}", config.out_dir.display()))?;

    let container_path = config.out_dir.join(CONTAINER_FILE);
    write_atomic(&container_path, &output.built.bytes)?;
    let manifest_path = config.out_dir.join(MANIFEST_FILE);
    write_atomic(&manifest_path, output.manifest.as_bytes())?;
    let sums_path = config.out_dir.join("SHA256SUMS");
    write_atomic(&sums_path, output.checksums.as_bytes())?;

    let mut report = String::new();
    report.push_str("converted ELP2000-82B:\n");
    report.push_str(&format!(
        "  files: {}  sections: {}  terms: {}\n",
        output.dataset.series.len(),
        output.dataset.section_count(),
        output.dataset.term_count()
    ));
    report.push_str(&format!(
        "  main {}  earth-figure {}  planetary {}  tidal {}  moon-figure {}  relativity {}  solar-ecc {}",
        output.dataset.group_terms(spec::Group::Main),
        output.dataset.group_terms(spec::Group::EarthFigure),
        output.dataset.group_terms(spec::Group::Planetary1)
            + output.dataset.group_terms(spec::Group::Planetary2),
        output.dataset.group_terms(spec::Group::Tidal),
        output.dataset.group_terms(spec::Group::MoonFigure),
        output.dataset.group_terms(spec::Group::Relativity),
        output.dataset.group_terms(spec::Group::SolarEccentricity),
    ));
    report.push('\n');
    report.push_str(&format!(
        "  {}: {} bytes  sha256 {}\n",
        container_path.display(),
        output.built.bytes.len(),
        output.built.file_hash_hex()
    ));
    report.push_str(&format!(
        "  {} and SHA256SUMS written\n",
        manifest_path.display()
    ));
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
