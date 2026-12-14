//! `planetary convert`: build the four planetary containers.

use std::fs;
use std::io::Write as _;
use std::path::Path;

use crate::planetary::inputs::{self, RawInputs};
use crate::planetary::manifest_out;
use crate::planetary::parse::{self, Dataset};
use crate::planetary::theory::Theory;
use crate::planetary::writer::{self, BuiltContainer};
use crate::sha256;
use crate::sums;

/// Manifest file name.
pub const MANIFEST_FILE: &str = "manifest.toml";

/// One converted theory.
pub struct TheoryOutput {
    /// Theory description.
    pub theory: &'static Theory,
    /// Parsed dataset.
    pub dataset: Dataset,
    /// Built container.
    pub built: BuiltContainer,
    /// Container file name (`vsop2013.octant`).
    pub file: String,
    /// Term layout written into the container.
    pub layout: writer::Layout,
}

/// Everything produced by one `convert` run.
pub struct Output {
    /// Verified raw inputs.
    pub inputs: RawInputs,
    /// Per-theory outputs in [`crate::planetary::theory::ALL`] order.
    pub theories: Vec<TheoryOutput>,
    /// Rendered manifest.
    pub manifest: String,
    /// SHA-256 of the manifest.
    pub manifest_sha256: [u8; 32],
    /// Rendered container checksum file.
    pub checksums: String,
}

impl Output {
    /// Total container bytes.
    #[must_use]
    pub fn total_bytes(&self) -> u64 {
        self.theories
            .iter()
            .map(|output| output.built.bytes.len() as u64)
            .sum()
    }

    /// Total terms.
    #[must_use]
    pub fn total_terms(&self) -> u64 {
        self.theories
            .iter()
            .map(|output| output.built.term_count())
            .sum()
    }
}

/// Container file name of a theory.
#[must_use]
pub fn container_name(theory: &Theory) -> String {
    format!("{}.octant", theory.name)
}

/// Parses, validates and builds everything in memory.
pub fn build_outputs(
    raw_dir: &Path,
    theories: &[&'static Theory],
    with_args: bool,
    layout: writer::Layout,
) -> Result<Output, String> {
    let inputs = inputs::verify(raw_dir)?;
    let mut outputs = Vec::with_capacity(theories.len());
    for &theory in theories {
        let dataset = parse::parse_dataset(raw_dir, theory, with_args)?;
        let metadata = manifest_out::metadata(&dataset, &inputs, theory, layout);
        let built = writer::build_with(theory, &dataset.bodies, &metadata, layout)?;
        outputs.push(TheoryOutput {
            theory,
            dataset,
            built,
            file: container_name(theory),
            layout,
        });
    }
    let manifest = manifest_out::render(&outputs, &inputs);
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
        theories: outputs,
        manifest,
        manifest_sha256,
        checksums,
    })
}

/// `convert` command.
pub fn run(
    config: &crate::planetary::Config,
    theories: &[&'static Theory],
) -> Result<String, String> {
    let output = build_outputs(&config.raw_dir, theories, config.with_args, config.layout)?;
    fs::create_dir_all(&config.out_dir)
        .map_err(|error| format!("{}: {error}", config.out_dir.display()))?;
    for theory in &output.theories {
        let path = config.out_dir.join(&theory.file);
        write_atomic(&path, &theory.built.bytes)?;
    }
    let manifest_path = config.out_dir.join(MANIFEST_FILE);
    write_atomic(&manifest_path, output.manifest.as_bytes())?;
    let sums_path = config.out_dir.join("SHA256SUMS");
    write_atomic(&sums_path, output.checksums.as_bytes())?;

    let mut report = String::new();
    report.push_str("planetary data: licensed by IMCCE; these files must not be committed\n");
    report.push_str(&format!(
        "  layout: {} (term_schema {})\n",
        config.layout.name(),
        config.layout.schema()
    ));
    report.push_str(&format!(
        "  raw: {} files, {} bytes\n",
        inputs::SOURCES.len(),
        output.inputs.bytes
    ));
    for theory in &output.theories {
        let dataset = &theory.dataset;
        report.push_str(&format!(
            "  {:<9} id {:>2}  sections {:>3}  terms {:>9}  {:>11} B  {:.2} MiB  sha256 {}\n",
            theory.theory.name,
            theory.theory.theory_id,
            theory.built.sections.len(),
            theory.built.term_count(),
            theory.built.bytes.len(),
            theory.built.bytes.len() as f64 / (1024.0 * 1024.0),
            theory.built.file_hash_hex(),
        ));
        report.push_str(&format!(
            "            max alpha {}  max |multiplier| {}  empty series {}  parsed {} terms\n",
            dataset.stats.max_alpha,
            dataset.stats.max_multiplier,
            dataset.stats.empty_series,
            dataset.stats.terms,
        ));
        for summary in theory.built.summaries() {
            let coordinates = match (summary.coordinates.first(), summary.coordinates.last()) {
                (Some(first), Some(last)) => format!("{first}-{last}"),
                _ => "?".to_string(),
            };
            report.push_str(&format!(
                "              {:<8} coord {:<3} a<={:<2} {:>9} terms  JD {:.1}..{:.1}\n",
                crate::planetary::theory::body_name(summary.body_id),
                coordinates,
                summary.max_alpha,
                summary.terms,
                summary.validity_start,
                summary.validity_end,
            ));
        }
    }
    report.push_str(&format!(
        "  total: {} containers, {} terms, {} bytes ({:.2} MiB)\n",
        output.theories.len(),
        output.total_terms(),
        output.total_bytes(),
        output.total_bytes() as f64 / (1024.0 * 1024.0),
    ));
    report.push_str(&format!(
        "  {}: {} ({} bytes)\n",
        manifest_path.display(),
        sha256::to_hex(&output.manifest_sha256),
        output.manifest.len()
    ));
    report.push_str(&format!(
        "  {} written\n  {} written\n",
        sums_path.display(),
        config.out_dir.display()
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
