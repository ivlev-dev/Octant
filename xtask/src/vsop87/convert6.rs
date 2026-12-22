//! `vsop87 convert6`: build the five schema-6 revision-3 containers.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write as _;
use std::path::Path;

use crate::container4::{self, BankData, LinearTerm, SectionInput, SectionSpec};
use crate::inputs;
use crate::parse::{self, VariantData};
use crate::sha256;
use crate::spec::{self, VARIANTS};
use crate::sums;
use crate::vsop87::Config;
use crate::vsop87::manifest_out;

/// Manifest file name.
pub const MANIFEST_FILE: &str = "manifest.toml";
/// `time_unit` of a VSOP87 schema-6 bank.
const TIME_UNIT: u8 = container4::TIME_UNIT_MILLENNIUM;
/// `bank_mode` of a VSOP87 schema-6 bank.
const BANK_MODE: u8 = container4::BANK_MODE_LINEAR_PER_TERM;

/// One converted variant.
pub struct VariantOutput {
    /// Parsed raw data.
    pub data: VariantData,
    /// Built container.
    pub built: container4::BuiltContainer,
    /// Container file name.
    pub file: String,
}

/// Everything produced by one `convert6` run.
pub struct Output {
    /// Raw SHA-256 map (`SHA256SUMS` contents).
    pub raw_hashes: BTreeMap<String, String>,
    /// Number of raw bytes.
    pub raw_bytes: u64,
    /// Per-variant outputs in [`VARIANTS`] order.
    pub variants: Vec<VariantOutput>,
    /// Rendered manifest.
    pub manifest: String,
    /// SHA-256 of the manifest.
    pub manifest_sha256: [u8; 32],
    /// Rendered checksum file.
    pub checksums: String,
}

impl Output {
    /// Total container bytes.
    #[must_use]
    pub fn total_bytes(&self) -> u64 {
        self.variants
            .iter()
            .map(|output| output.built.bytes.len() as u64)
            .sum()
    }

    /// Total terms.
    #[must_use]
    pub fn total_terms(&self) -> u64 {
        self.variants
            .iter()
            .map(|output| output.built.term_count())
            .sum()
    }
}

/// Parses, validates and builds everything in memory.
pub fn build_outputs(raw_dir: &Path) -> Result<Output, String> {
    inputs::verify_raw_inputs(raw_dir)?;
    let raw_hashes = read_raw_hashes(raw_dir)?;
    let raw_bytes = raw_size(raw_dir)?;

    let mut variants = Vec::with_capacity(VARIANTS.len());
    for variant in &VARIANTS {
        let data = parse::parse_variant(raw_dir, variant)?;
        let built = build_variant(&data)?;
        variants.push(VariantOutput {
            data,
            built,
            file: variant.file.to_string(),
        });
    }
    let manifest = manifest_out::render(&variants, &raw_hashes, raw_bytes);
    let manifest_sha256 = sha256::hash(manifest.as_bytes());
    let entries: Vec<(String, [u8; 32])> = variants
        .iter()
        .map(|output| (output.file.clone(), output.built.file_sha256))
        .chain(std::iter::once((
            MANIFEST_FILE.to_string(),
            manifest_sha256,
        )))
        .collect();
    let checksums = sums::render(&entries);
    Ok(Output {
        raw_hashes,
        raw_bytes,
        variants,
        manifest,
        manifest_sha256,
        checksums,
    })
}

fn build_variant(data: &VariantData) -> Result<container4::BuiltContainer, String> {
    let mut pending: Vec<(u16, u8, u8, &spec::BodySpec, Vec<LinearTerm>)> = Vec::new();
    for body in &data.bodies {
        for series in &body.series {
            let terms = series
                .terms
                .iter()
                .map(|term| LinearTerm {
                    // VSOP87 stores `A*cos(B + C*T) * T^alpha`, i.e. S = 0,
                    // C = A, phi0 = B and phi1 = C in the schema-6 frame.
                    s: 0.0,
                    c: term.a,
                    phi0: term.b,
                    phi1: term.c,
                })
                .collect();
            pending.push((
                body.body.body_id,
                series.coord,
                series.alpha,
                body.body,
                terms,
            ));
        }
    }
    pending.sort_by_key(|(body_id, coord, alpha, _, _)| (*body_id, *coord, *alpha));
    for pair in pending.windows(2) {
        let left = (pair[0].0, pair[0].1, pair[0].2);
        let right = (pair[1].0, pair[1].1, pair[1].2);
        if left == right {
            return Err(format!(
                "duplicate section for body {}, coordinate {}, alpha {}",
                left.0, left.1, left.2
            ));
        }
    }

    let mut specs = Vec::with_capacity(pending.len());
    for (body_id, coord, alpha, body, _) in &pending {
        let (start, end) = spec::validity(body);
        specs.push(SectionSpec {
            body_id: *body_id,
            frame: data.variant.frame_id,
            coordinate_system: data.variant.coord_id,
            units: container::UNITS_AU_RAD,
            time_scale: container::TIME_SCALE_TDB,
            kind: container::KIND_SCHEMA6_LINEAR,
            alpha: *alpha,
            coordinate: *coord,
            validity_start: start,
            validity_end: end,
            series_id: 0,
            time_unit: TIME_UNIT,
            bank_mode: BANK_MODE,
            arg_count: 0,
            coef_count: 0,
            arg_set: 0,
            param_set: 0,
            arg_ids: [0; 17],
            arg_max_power: 0,
            cal_kind: 0,
            cal_count: 0,
            cal_param_ids: [0; 8],
            has_period: false,
        });
    }

    let inputs: Vec<SectionInput<'_>> = pending
        .iter()
        .enumerate()
        .map(|(index, (_, _, _, _, terms))| SectionInput {
            spec: &specs[index],
            bank: BankData::LinearPerTerm { terms },
        })
        .collect();
    container4::build(data.variant.theory_id, "", &inputs)
}

mod container {
    //! Numeric ids used by the schema-6 writer.

    /// Units: AU and radians.
    pub const UNITS_AU_RAD: u16 = 1;
    /// Time scale: TDB.
    pub const TIME_SCALE_TDB: u8 = 1;
    /// `kind = 2`: `S*sin(F) + C*cos(F)` for a schema-6 linear bank.
    pub const KIND_SCHEMA6_LINEAR: u8 = 2;
}

fn read_raw_hashes(raw_dir: &Path) -> Result<BTreeMap<String, String>, String> {
    let path = raw_dir.join("SHA256SUMS");
    let text = fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    sums::parse(&text, &path)
}

fn raw_size(raw_dir: &Path) -> Result<u64, String> {
    let mut bytes = 0_u64;
    for name in spec::expected_raw_files()
        .into_iter()
        .chain(spec::RAW_DOC_FILES.iter().map(|name| (*name).to_string()))
    {
        let path = raw_dir.join(&name);
        bytes += fs::metadata(&path)
            .map_err(|error| format!("{}: {error}", path.display()))?
            .len();
    }
    for name in spec::RAW_EXTRA_FILES {
        let path = raw_dir.join(name);
        if let Ok(metadata) = fs::metadata(&path) {
            bytes += metadata.len();
        }
    }
    Ok(bytes)
}

/// `convert6` command.
pub fn run(config: &Config) -> Result<String, String> {
    let output = build_outputs(&config.raw_dir)?;
    fs::create_dir_all(&config.out_dir)
        .map_err(|error| format!("{}: {error}", config.out_dir.display()))?;
    for variant in &output.variants {
        write_atomic(&config.out_dir.join(&variant.file), &variant.built.bytes)?;
    }
    write_atomic(
        &config.out_dir.join(MANIFEST_FILE),
        output.manifest.as_bytes(),
    )?;
    write_atomic(
        &config.out_dir.join("SHA256SUMS"),
        output.checksums.as_bytes(),
    )?;

    let mut report = String::new();
    report.push_str("vsop87 octant v6 data (shipped containers):\n");
    report.push_str(&format!(
        "  layout: linear per-term, term_schema {}  bank_mode {BANK_MODE}  time_unit {TIME_UNIT}\n",
        container4::TERM_SCHEMA
    ));
    report.push_str(&format!(
        "  raw: {} files, {} bytes, SHA-256 verified\n",
        output.raw_hashes.len(),
        output.raw_bytes
    ));
    for variant in &output.variants {
        report.push_str(&format!(
            "  {:<16} sections {:>3}  terms {:>6}  {:>9} B  sha256 {}\n",
            variant.file,
            variant.built.sections.len(),
            variant.built.term_count(),
            variant.built.bytes.len(),
            variant.built.file_hash_hex(),
        ));
    }
    report.push_str(&format!(
        "  total: {} containers, {} terms, {} bytes\n",
        output.variants.len(),
        output.total_terms(),
        output.total_bytes()
    ));
    report.push_str(&format!(
        "  manifest.toml {} ({} bytes)\n  SHA256SUMS written\n  {} written\n",
        sha256::to_hex(&output.manifest_sha256),
        output.manifest.len(),
        config.out_dir.display(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::container4::{
        BANK_FLAG_LINEAR, BANK_FLAG_PER_TERM_PHI, BANK_FLAG_ZERO_S, BankLayout,
    };

    #[test]
    fn builds_rev3_containers_with_zero_s_and_manifest_fields() {
        let raw = Path::new(env!("CARGO_MANIFEST_DIR")).join("../data/vsop87");
        if !raw.exists() {
            eprintln!("skipping VSOP87 rebuild test: {} is missing", raw.display());
            return;
        }
        let output = build_outputs(&raw).expect("build");
        assert_eq!(output.variants.len(), 5);
        for variant in &output.variants {
            let view = container4::parse(&variant.built.bytes).expect("parse");
            assert_eq!(view.header.format_version, 6);
            for section in &view.sections {
                assert_eq!(section.layout, BankLayout::LinearPerTerm);
                assert_eq!(
                    section.bank.flags,
                    BANK_FLAG_LINEAR | BANK_FLAG_PER_TERM_PHI | BANK_FLAG_ZERO_S
                );
                assert_eq!(section.bank.s, 0);
                assert_ne!(section.bank.c, 0);
                assert_eq!(section.bank.c % 64, 0);
                assert_eq!(section.term_len % 64, 0);
            }
        }
        assert!(output.manifest.contains("format_version = 6\n"));
        assert!(output.manifest.contains("container = \"v6\"\n"));
        assert!(output.manifest.contains("term_schema = 9\n"));
        assert!(output.manifest.contains("bank_version = 5\n"));
        assert!(
            output
                .manifest
                .contains("term_layout = \"octant-v6-linear-per-term\"\n")
        );
    }
}
