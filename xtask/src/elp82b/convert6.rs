//! `elp82b convert`: converter to schema-6 revision 3 (alias `convert6`).
//!
//! Layout (see `docs/container.md` §6.2 and §10):
//!
//! - ELP1–ELP3 (main problem) → multi-argument banks (`bank_mode = 3`,
//!   flags `MULTI_ARG | HAS_COEFS | HAS_CAL`): raw `A`, phase `B`,
//!   `i16` multipliers, the six `B1..B6` derivative columns, `cal.b` and the
//!   five calibration partials. No period plane (the main files have none).
//! - ELP4–ELP36 (perturbations) → linear per-term banks (`bank_mode = 2`,
//!   flags `LINEAR | PER_TERM_PHI`): `S = A`, `C = 0`,
//!   `phi0 = B + Σ m_j·c_j0`, `phi1 = Σ m_j·c_j1`, both in Julian centuries.
//!   The linear schema-6 bank cannot carry coefficients, calibration or a
//!   period; the published audit-only period is not stored. `check6`
//!   cross-checks `phi1` against it.
//!
//! All sections use `time_unit = 2` (Julian century), `arg_set = 1`,
//! `param_set = 1`, `units = 4` (arcsec + km) and the shared ELP validity
//! window. The output is deterministic: the same raw data produces the same
//! bytes.

use std::fs;
use std::io::Write as _;
use std::path::Path;

use crate::container6::{
    self, BANK_MODE_LINEAR_PER_TERM, BANK_MODE_MULTI_ARG, BankData, LinearTerm, MultiArgBank,
    SectionInput, SectionSpec, TIME_UNIT_CENTURY,
};
use crate::elp82b::args;
use crate::elp82b::calibration;
use crate::elp82b::inputs::{self, RawInputs};
use crate::elp82b::manifest6_out;
use crate::elp82b::parse::{self, Dataset, SeriesData};
use crate::elp82b::spec::{self, Group};
use crate::sha256;
use crate::sums;

/// Container file name.
pub const CONTAINER_FILE: &str = "elp82b.octant";
/// Manifest file name.
pub const MANIFEST_FILE: &str = "manifest.toml";

/// Calibration kind of the ELP82B main problem.
const CAL_KIND_ELP82B_MAIN: u8 = 1;

/// Everything needed to write or verify the schema-6 artifacts.
pub struct Output {
    /// Parsed raw dataset.
    pub dataset: Dataset,
    /// Verified raw inputs.
    pub inputs: RawInputs,
    /// Built container.
    pub built: container6::BuiltContainer,
    /// Parsed view of the built container.
    pub view: container6::ContainerView,
    /// Rendered manifest.
    pub manifest: String,
    /// SHA-256 of the manifest.
    pub manifest_sha256: [u8; 32],
    /// Rendered checksum file.
    pub checksums: String,
}

/// Owned columns of one multi-argument section.
struct MultiColumns {
    amplitudes: Vec<f64>,
    phases: Vec<f64>,
    multipliers: Vec<i16>,
    coefficients: Vec<f64>,
    cal_bias: Vec<f64>,
    cal_partials: Vec<f64>,
    arg_count: u8,
    coef_count: u8,
    cal_count: u8,
}

impl MultiColumns {
    fn bank(&self) -> MultiArgBank<'_> {
        MultiArgBank {
            amplitudes: &self.amplitudes,
            phases: &self.phases,
            multipliers: &self.multipliers,
            coefficients: &self.coefficients,
            cal_bias: Some(&self.cal_bias),
            cal_partials: Some(&self.cal_partials),
            periods: None,
            arg_count: self.arg_count,
            coef_count: self.coef_count,
            cal_count: self.cal_count,
        }
    }
}

/// Owned payload of one planned section.
enum Payload {
    Multi(MultiColumns),
    Linear(Vec<LinearTerm>),
}

/// One fully planned section.
struct Plan {
    spec: SectionSpec,
    payload: Payload,
}

/// Parses, validates and builds everything in memory.
pub fn build_outputs(raw_dir: &Path) -> Result<Output, String> {
    let inputs = inputs::verify_raw_inputs(raw_dir)?;
    let dataset = parse::parse_dataset(raw_dir)?;
    let built = build_container(&dataset)?;
    let view = container6::parse(&built.bytes)
        .map_err(|error| format!("{CONTAINER_FILE}: generated container is invalid: {error}"))?;
    let manifest = manifest6_out::render(&dataset, &built, &view, &inputs);
    let manifest_sha256 = sha256::hash(manifest.as_bytes());
    let checksums = sums::render(&[
        (CONTAINER_FILE.to_string(), built.file_sha256),
        (MANIFEST_FILE.to_string(), manifest_sha256),
    ]);
    Ok(Output {
        dataset,
        inputs,
        built,
        view,
        manifest,
        manifest_sha256,
        checksums,
    })
}

fn build_container(dataset: &Dataset) -> Result<container6::BuiltContainer, String> {
    if dataset.series.len() != spec::TOTAL_SECTIONS {
        return Err(format!(
            "expected {} sections, parsed {}",
            spec::TOTAL_SECTIONS,
            dataset.series.len()
        ));
    }
    let mut order: Vec<usize> = (0..dataset.series.len()).collect();
    order.sort_by_key(|&index| {
        let file = dataset.series[index].spec;
        (file.coord, file.number)
    });

    let mut plans = Vec::with_capacity(order.len());
    for &index in &order {
        plans.push(plan_series(&dataset.series[index])?);
    }
    let inputs: Vec<SectionInput<'_>> = plans
        .iter()
        .map(|plan| SectionInput {
            spec: &plan.spec,
            bank: match &plan.payload {
                Payload::Multi(columns) => BankData::MultiArg(columns.bank()),
                Payload::Linear(terms) => BankData::LinearPerTerm { terms },
            },
        })
        .collect();
    container6::build(spec::THEORY_ID, "", &inputs)
}

fn plan_series(series: &SeriesData) -> Result<Plan, String> {
    let file = series.spec;
    let count = series.terms.len();
    if count == 0 {
        return Err(format!("{}: series has no terms", file.name));
    }
    if count != file.expected_terms {
        return Err(format!(
            "{}: {} terms, expected {}",
            file.name, count, file.expected_terms
        ));
    }
    if file.arg_ids.len() > 17 {
        return Err(format!("{}: too many argument ids", file.name));
    }
    let (validity_start, validity_end) = spec::validity();
    let main = matches!(file.group, Group::Main);
    let mut spec = SectionSpec {
        body_id: spec::BODY_ID,
        frame: spec::FRAME_ID,
        coordinate_system: spec::COORDINATE_SYSTEM_ID,
        units: spec::UNITS_ID,
        time_scale: spec::TIME_SCALE_ID,
        kind: file.trig.kind_id(),
        alpha: file.t_power,
        coordinate: file.coord,
        validity_start,
        validity_end,
        series_id: u16::from(file.number),
        time_unit: TIME_UNIT_CENTURY,
        bank_mode: if main {
            BANK_MODE_MULTI_ARG
        } else {
            BANK_MODE_LINEAR_PER_TERM
        },
        arg_count: file.arg_ids.len() as u8,
        coef_count: file.coef_count,
        arg_set: spec::ARG_SET_ID,
        param_set: spec::PARAM_SET_ID,
        arg_ids: [0; 17],
        arg_max_power: file.arg_max_power,
        cal_kind: if main { CAL_KIND_ELP82B_MAIN } else { 0 },
        cal_count: file.cal_count,
        cal_param_ids: [0; 8],
        // The linear schema-6 bank cannot carry the audit-only period.
        has_period: false,
    };
    spec.arg_ids[..file.arg_ids.len()].copy_from_slice(file.arg_ids);
    if main {
        let used = usize::from(file.cal_count);
        spec.cal_param_ids[..used].copy_from_slice(&calibration::PARAM_IDS[..used]);
    }

    let payload = if main {
        Payload::Multi(multi_columns(series, &spec)?)
    } else {
        Payload::Linear(linear_terms(series, &spec)?)
    };
    Ok(Plan { spec, payload })
}

fn multi_columns(series: &SeriesData, spec: &SectionSpec) -> Result<MultiColumns, String> {
    let file = series.spec;
    let count = series.terms.len();
    let arg_count = usize::from(spec.arg_count);
    let coef_count = usize::from(spec.coef_count);
    let cal_count = usize::from(spec.cal_count);
    let mut columns = MultiColumns {
        amplitudes: Vec::with_capacity(count),
        phases: Vec::with_capacity(count),
        multipliers: vec![0; arg_count * count],
        coefficients: vec![0.0; coef_count * count],
        cal_bias: Vec::with_capacity(count),
        cal_partials: vec![0.0; cal_count * count],
        arg_count: spec.arg_count,
        coef_count: spec.coef_count,
        cal_count: spec.cal_count,
    };
    for (index, term) in series.terms.iter().enumerate() {
        if term.multipliers.len() != arg_count {
            return Err(format!(
                "{}: term {} has {} multipliers, expected {arg_count}",
                file.name,
                index + 1,
                term.multipliers.len()
            ));
        }
        if term.coefs.len() != coef_count {
            return Err(format!(
                "{}: term {} has {} coefficients, expected {coef_count}",
                file.name,
                index + 1,
                term.coefs.len()
            ));
        }
        if term.cal_partials.len() != cal_count {
            return Err(format!(
                "{}: term {} has {} calibration partials, expected {cal_count}",
                file.name,
                index + 1,
                term.cal_partials.len()
            ));
        }
        if term.period.is_some() {
            return Err(format!(
                "{}: main-problem term {} unexpectedly has a period",
                file.name,
                index + 1
            ));
        }
        columns.amplitudes.push(term.amplitude);
        columns.phases.push(term.phase);
        columns.cal_bias.push(term.cal_b);
        for argument in 0..arg_count {
            columns.multipliers[argument * count + index] = term.multipliers[argument];
        }
        for coefficient in 0..coef_count {
            columns.coefficients[coefficient * count + index] = term.coefs[coefficient];
        }
        for parameter in 0..cal_count {
            columns.cal_partials[parameter * count + index] = term.cal_partials[parameter];
        }
    }
    Ok(columns)
}

fn linear_terms(series: &SeriesData, spec: &SectionSpec) -> Result<Vec<LinearTerm>, String> {
    let file = series.spec;
    let arg_count = usize::from(spec.arg_count);
    let mut terms = Vec::with_capacity(series.terms.len());
    for (index, term) in series.terms.iter().enumerate() {
        if term.multipliers.len() != arg_count {
            return Err(format!(
                "{}: term {} has {} multipliers, expected {arg_count}",
                file.name,
                index + 1,
                term.multipliers.len()
            ));
        }
        if !term.coefs.is_empty() || !term.cal_partials.is_empty() || term.cal_b != 0.0 {
            return Err(format!(
                "{}: perturbation term {} unexpectedly carries calibration data",
                file.name,
                index + 1
            ));
        }
        let (phi0, phi1) = args::linear_phase(term.phase, &term.multipliers, file.arg_ids);
        terms.push(LinearTerm {
            s: term.amplitude,
            c: 0.0,
            phi0,
            phi1,
        });
    }
    Ok(terms)
}

/// Writes `bytes` atomically using a temporary file in the same directory.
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

/// `convert` command (also reachable as `convert6`).
pub fn run(config: &crate::elp82b::Config) -> Result<String, String> {
    let output = build_outputs(&config.raw_dir)?;
    fs::create_dir_all(&config.out_dir)
        .map_err(|error| format!("{}: {error}", config.out_dir.display()))?;
    let container_path = config.out_dir.join(CONTAINER_FILE);
    write_atomic(&container_path, &output.built.bytes)?;
    write_atomic(
        &config.out_dir.join(MANIFEST_FILE),
        output.manifest.as_bytes(),
    )?;
    write_atomic(
        &config.out_dir.join("SHA256SUMS"),
        output.checksums.as_bytes(),
    )?;

    let main_terms = output.dataset.group_terms(Group::Main);
    let mut report = String::new();
    report.push_str("converted ELP2000-82B to schema-6 revision 3:\n");
    report.push_str(&format!(
        "  layout: main multi-arg (bank_mode {BANK_MODE_MULTI_ARG}), \
         perturbations linear per-term (bank_mode {BANK_MODE_LINEAR_PER_TERM}), \
         term_schema {}  time_unit {TIME_UNIT_CENTURY}\n",
        container6::TERM_SCHEMA
    ));
    report.push_str(&format!(
        "  files: {}  sections: {}  terms: {} (main {}, perturbations {})\n",
        output.dataset.series.len(),
        output.view.sections.len(),
        output.dataset.term_count(),
        main_terms,
        output.dataset.term_count() - main_terms
    ));
    report.push_str(&format!(
        "  {}: {} bytes  sha256 {}\n",
        container_path.display(),
        output.built.bytes.len(),
        output.built.file_hash_hex()
    ));
    report.push_str(&format!(
        "  payload sha256 {}  manifest.toml and SHA256SUMS written\n",
        output.built.payload_hash_hex()
    ));
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw_dir() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../data/elp82b")
    }

    #[test]
    fn builds_all_sections_and_terms_deterministically() {
        let output = build_outputs(&raw_dir()).expect("build");
        assert_eq!(output.view.header.format_version, 3);
        assert_eq!(output.view.sections.len(), spec::TOTAL_SECTIONS);
        let terms: u64 = output
            .view
            .sections
            .iter()
            .map(|section| section.term_count)
            .sum();
        assert_eq!(terms, spec::TOTAL_TERMS as u64);

        let multi = output
            .view
            .sections
            .iter()
            .filter(|section| section.layout.is_multi_arg())
            .count();
        assert_eq!(multi, 3);
        assert_eq!(output.view.sections.len() - multi, 33);

        let again = build_outputs(&raw_dir()).expect("rebuild");
        assert_eq!(again.built.bytes, output.built.bytes);
        assert_eq!(again.manifest, output.manifest);
        assert_eq!(again.checksums, output.checksums);
    }

    #[test]
    fn main_problem_is_multi_arg_with_the_official_first_term() {
        let output = build_outputs(&raw_dir()).expect("build");
        let section = output
            .view
            .sections
            .iter()
            .find(|section| section.series_id == 1)
            .expect("ELP1 section");
        assert_eq!(section.layout, container6::BankLayout::MultiArg);
        assert_eq!(section.kind, 2);
        assert_eq!(section.term_count, 1_023);
        assert_eq!(section.coef_count, 6);
        assert_eq!(section.cal_count, 5);
        assert_eq!(section.cal_param_ids, [0, 1, 2, 3, 4, 0, 0, 0]);
        assert_eq!(
            section.bank.flags,
            container6::BANK_FLAG_MULTI_ARG
                | container6::BANK_FLAG_HAS_COEFS
                | container6::BANK_FLAG_HAS_CAL
                | container6::BANK_FLAG_ZERO_B
                | container6::BANK_FLAG_ZERO_CAL_B
        );
        assert_eq!(section.bank.b, 0);
        assert_eq!(section.bank.cal_b, 0);
        assert_ne!(section.bank.a, 0);
        assert_ne!(section.bank.m, 0);
        assert_ne!(section.bank.cal_partials, 0);

        let planes = container6::read_multi_arg(&output.built.bytes, section);
        assert_eq!(planes.amplitudes[0].to_bits(), (-411.602_87_f64).to_bits());
        assert_eq!(planes.phases[0].to_bits(), 0.0_f64.to_bits());
        // ELP1 record 1 is `0 0 0 2`: multiplier 2 on F.
        assert_eq!(planes.multiplier(0, 0, 1_023), 0);
        assert_eq!(planes.multiplier(0, 1, 1_023), 0);
        assert_eq!(planes.multiplier(0, 2, 1_023), 0);
        assert_eq!(planes.multiplier(0, 3, 1_023), 2);
        assert_eq!(
            planes.coefficients[1_023].to_bits(),
            (-18_433.81_f64).to_bits()
        );
        // partials are ordered DELNU, DELNP, DELG, DELE, DELEP; B2 feeds DELG.
        assert_eq!(
            planes.cal_partials[2 * 1_023].to_bits(),
            (-18_433.81_f64).to_bits()
        );
    }

    #[test]
    fn perturb_series_are_linear_per_term() {
        let output = build_outputs(&raw_dir()).expect("build");
        let section = output
            .view
            .sections
            .iter()
            .find(|section| section.series_id == 4)
            .expect("ELP4 section");
        assert_eq!(section.layout, container6::BankLayout::LinearPerTerm);
        assert_eq!(section.term_count, 347);
        assert_eq!(section.coef_count, 0);
        assert_eq!(section.cal_count, 0);
        assert_eq!(section.has_period, 0);
        assert_eq!(
            section.bank.flags,
            container6::BANK_FLAG_LINEAR
                | container6::BANK_FLAG_PER_TERM_PHI
                | container6::BANK_FLAG_ZERO_C
        );
        assert_eq!(section.bank.c, 0);
        assert_ne!(section.bank.s, 0);
        assert_eq!(section.bank.s % 64, 0);

        let [phi0, phi1, s, c] = container6::read_planes(&output.built.bytes, section);
        assert_eq!(s[0].to_bits(), 0.000_03_f64.to_bits());
        assert_eq!(c[0].to_bits(), 0.0_f64.to_bits());
        // ELP4 record 1 is native `0 0 0 0 1` = F, phase 270°.
        let expected = args::linear_phase(
            270.0_f64.to_radians(),
            &[0, 0, 0, 1, 0],
            spec::FILES[3].arg_ids,
        );
        assert_eq!(phi0[0].to_bits(), expected.0.to_bits());
        assert_eq!(phi1[0].to_bits(), expected.1.to_bits());
    }
}
