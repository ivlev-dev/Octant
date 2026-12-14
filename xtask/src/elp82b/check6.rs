//! `elp82b check6`: verify the schema-6 revision-2 staging container.
//!
//! The check performs, in order:
//!
//! 1. raw SHA-256 verification (`inputs::verify_raw_inputs`);
//! 2. an independent rebuild and a byte-for-byte comparison with `--out`;
//! 3. structural parsing through `container6::parse`;
//! 4. per-section layout/flag/extension checks;
//! 5. term parity against the raw parser and against the schema-3 converter
//!    built in memory (the evaluator's current format);
//! 6. `manifest.toml`/`SHA256SUMS` comparison and digests.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::container6::{
    self, BANK_FLAG_HAS_CAL, BANK_FLAG_HAS_COEFS, BANK_FLAG_LINEAR, BANK_FLAG_MULTI_ARG,
    BANK_FLAG_PER_TERM_PHI, BANK_MODE_LINEAR_PER_TERM, BANK_MODE_MULTI_ARG, BankLayout,
    SectionView, TERM_SCHEMA, TIME_UNIT_CENTURY,
};
use crate::elp82b::args;
use crate::elp82b::container as schema3;
use crate::elp82b::convert6::{self, CONTAINER_FILE, MANIFEST_FILE, Output};
use crate::elp82b::parse::{Dataset, SeriesData};
use crate::elp82b::spec::{self, Group};
use crate::sha256;
use crate::sums;

/// Periods longer than this are audit-only: near-cancelling argument
/// combinations make the published three-decimal period itself inaccurate, so
/// it cannot bound the phase rate.
const PERIOD_AUDIT_MAX_YEARS: f64 = 30.0;
/// Published period rounding: the raw files print three decimals.
const PERIOD_ROUNDING_YEARS: f64 = 5.0e-4;
/// Relative tolerance of the period audit for short-period terms.
const PERIOD_RELATIVE_TOLERANCE: f64 = 2.0e-2;

/// `check6` command.
pub fn run(config: &crate::elp82b::Config) -> Result<String, String> {
    let output = convert6::build_outputs(&config.raw_dir)?;
    let rebuilt = convert6::build_outputs(&config.raw_dir)?;
    if rebuilt.built.bytes != output.built.bytes {
        return Err("schema-6 conversion is not deterministic".to_string());
    }

    verify_output_directory(
        &config.out_dir,
        &expected_artifacts()
            .into_iter()
            .chain(std::iter::once("SHA256SUMS".to_string()))
            .collect(),
    )?;

    let path = config.out_dir.join(CONTAINER_FILE);
    let committed = fs::read(&path).map_err(|error| {
        format!(
            "{}: {error}\nrun `cargo xtask elp82b convert6 --out <dir>` to regenerate the data",
            path.display()
        )
    })?;
    compare_bytes(&path, &output.built.bytes, &committed)?;

    let manifest_path = config.out_dir.join(MANIFEST_FILE);
    let committed_manifest = fs::read_to_string(&manifest_path)
        .map_err(|error| format!("{}: {error}", manifest_path.display()))?;
    compare_text(&manifest_path, &output.manifest, &committed_manifest)?;

    let sums_path = config.out_dir.join("SHA256SUMS");
    let committed_sums = fs::read_to_string(&sums_path)
        .map_err(|error| format!("{}: {error}", sums_path.display()))?;
    compare_text(&sums_path, &output.checksums, &committed_sums)?;
    let parsed_sums = sums::parse(&committed_sums, &sums_path)?;
    check_sums(&parsed_sums, &output, &sums_path)?;

    let view = &output.view;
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

    let schema3_output = schema3::build(&output.dataset, spec::validity())?;
    let schema3_view = schema3::parse(&schema3_output.bytes)?;
    let (max_period_deviation, max_period_absolute, audited_periods) =
        check_sections(&output, &schema3_output, &schema3_view)?;

    let mut main_terms = 0_u64;
    let mut perturbation_terms = 0_u64;
    let mut multi_sections = 0_usize;
    let mut linear_sections = 0_usize;
    for section in &view.sections {
        let series = series_for(&output.dataset, section.series_id)?;
        if matches!(series.spec.group, Group::Main) {
            main_terms += section.term_count;
            multi_sections += 1;
        } else {
            perturbation_terms += section.term_count;
            linear_sections += 1;
        }
    }

    let report = format!(
        "check6 OK\n\
         \x20 raw files: {} SHA-256 verified\n\
         \x20 container: {CONTAINER_FILE}, {} bytes, {} sections ({} multi-arg, {} linear), \
         {} terms (main {}, perturbations {})\n\
         \x20 layouts: main multi-arg (bank_mode {BANK_MODE_MULTI_ARG}), perturbations linear \
         per-term (bank_mode {BANK_MODE_LINEAR_PER_TERM}), time_unit {TIME_UNIT_CENTURY}\n\
         \x20 sha256 {}  payload {}\n\
         \x20 term parity: raw parser and schema-3 converter, bit-for-bit; period audit of \
         {audited_periods} short-period terms, max deviation {:.4}% / {max_period_absolute:.6} \
         years (longer periods are audit-only)\n\
         \x20 deterministic rebuild and manifest.toml/SHA256SUMS match\n",
        output.inputs.hashes.len(),
        output.built.bytes.len(),
        view.sections.len(),
        multi_sections,
        linear_sections,
        terms,
        main_terms,
        perturbation_terms,
        output.built.file_hash_hex(),
        output.built.payload_hash_hex(),
        max_period_deviation * 100.0,
    );
    Ok(report)
}

fn expected_artifacts() -> BTreeSet<String> {
    [CONTAINER_FILE.to_string(), MANIFEST_FILE.to_string()]
        .into_iter()
        .collect()
}

fn check_sums(
    parsed: &std::collections::BTreeMap<String, String>,
    output: &Output,
    path: &Path,
) -> Result<(), String> {
    if parsed.len() != 2 {
        return Err(format!(
            "{}: expected 2 checksum entries, found {}",
            path.display(),
            parsed.len()
        ));
    }
    let container = parsed
        .get(CONTAINER_FILE)
        .ok_or_else(|| format!("{}: missing {CONTAINER_FILE}", path.display()))?;
    if *container != sha256::to_hex(&output.built.file_sha256) {
        return Err(format!(
            "{}: {CONTAINER_FILE} digest mismatch",
            path.display()
        ));
    }
    let manifest = parsed
        .get(MANIFEST_FILE)
        .ok_or_else(|| format!("{}: missing {MANIFEST_FILE}", path.display()))?;
    if *manifest != sha256::to_hex(&output.manifest_sha256) {
        return Err(format!(
            "{}: {MANIFEST_FILE} digest mismatch",
            path.display()
        ));
    }
    Ok(())
}

fn series_for(dataset: &Dataset, series_id: u16) -> Result<&SeriesData, String> {
    dataset
        .series
        .iter()
        .find(|series| u16::from(series.spec.number) == series_id)
        .ok_or_else(|| format!("container section has unknown series_id {series_id}"))
}

fn check_sections(
    output: &Output,
    schema3_output: &schema3::BuiltContainer,
    schema3_view: &schema3::ContainerView,
) -> Result<(f64, f64, usize), String> {
    let mut max_period_deviation = 0.0_f64;
    let mut max_period_absolute = 0.0_f64;
    let mut audited_periods = 0_usize;
    let mut seen = BTreeSet::new();
    for section in &output.view.sections {
        let series = series_for(&output.dataset, section.series_id)?;
        if !seen.insert(section.series_id) {
            return Err(format!(
                "{CONTAINER_FILE}: duplicate series_id {}",
                section.series_id
            ));
        }
        check_section_shape(section, series)?;
        let schema3_section = schema3_view
            .sections
            .iter()
            .find(|candidate| candidate.series_id == section.series_id)
            .ok_or_else(|| format!("schema-3 container lost series {}", series.spec.name))?;
        if schema3_section.term_count != section.term_count {
            return Err(format!(
                "{}: {} terms in rev2, {} in schema 3",
                series.spec.name, section.term_count, schema3_section.term_count
            ));
        }
        let schema3_terms = schema3::read_terms(&schema3_output.bytes, schema3_section)
            .map_err(|error| format!("{}: schema-3 decode failed: {error}", series.spec.name))?;
        let count = schema3_terms.len();
        if count != series.terms.len() {
            return Err(format!(
                "{}: decoded {} schema-3 terms, raw has {}",
                series.spec.name,
                count,
                series.terms.len()
            ));
        }
        if matches!(series.spec.group, Group::Main) {
            check_multi_parity(output, section, series, &schema3_terms)?;
        } else {
            let (deviation, absolute, audited) =
                check_linear_parity(output, section, series, &schema3_terms)?;
            max_period_deviation = max_period_deviation.max(deviation);
            max_period_absolute = max_period_absolute.max(absolute);
            audited_periods += audited;
        }
    }
    if seen.len() != output.dataset.series.len() {
        return Err(format!(
            "{CONTAINER_FILE}: {} sections but {} raw series",
            seen.len(),
            output.dataset.series.len()
        ));
    }
    Ok((max_period_deviation, max_period_absolute, audited_periods))
}

fn check_section_shape(section: &SectionView, series: &SeriesData) -> Result<(), String> {
    let file = series.spec;
    let main = matches!(file.group, Group::Main);
    let name = file.name;
    if section.term_schema != TERM_SCHEMA {
        return Err(format!(
            "{name}: unexpected term_schema {}",
            section.term_schema
        ));
    }
    if section.body_id != spec::BODY_ID
        || section.coordinate_system != spec::COORDINATE_SYSTEM_ID
        || section.units != spec::UNITS_ID
        || section.frame != spec::FRAME_ID
        || section.time_scale != spec::TIME_SCALE_ID
        || section.coordinate != file.coord
        || section.alpha != file.t_power
        || section.kind != file.trig.kind_id()
        || section.series_id != u16::from(file.number)
    {
        return Err(format!(
            "{name}: section header does not match the raw spec"
        ));
    }
    if section.time_unit != TIME_UNIT_CENTURY {
        return Err(format!(
            "{name}: time_unit is {}, expected 2",
            section.time_unit
        ));
    }
    let used = usize::from(section.arg_count);
    if section.arg_count != file.arg_ids.len() as u8
        || section.arg_ids[..used] != *file.arg_ids
        || section.arg_max_power != file.arg_max_power
        || section.arg_set != spec::ARG_SET_ID
        || section.param_set != spec::PARAM_SET_ID
        || section.has_period != 0
    {
        return Err(format!(
            "{name}: section extension does not match the raw spec"
        ));
    }
    if section.term_count == 0 || section.term_len == 0 || section.term_len % 64 != 0 {
        return Err(format!(
            "{name}: unexpected bank length {}",
            section.term_len
        ));
    }
    if main {
        if section.layout != BankLayout::Rev2MultiArg
            || section.bank_mode != BANK_MODE_MULTI_ARG
            || section.coef_count != file.coef_count
            || section.cal_kind != 1
            || section.cal_count != file.cal_count
            || section.cal_param_ids[..usize::from(section.cal_count)] != [0, 1, 2, 3, 4]
        {
            return Err(format!(
                "{name}: multi-argument extension does not match the raw spec"
            ));
        }
        let expected = BANK_FLAG_MULTI_ARG | BANK_FLAG_HAS_COEFS | BANK_FLAG_HAS_CAL;
        if section.bank.flags != expected {
            return Err(format!(
                "{name}: bank flags are {:#x}, expected {expected:#x}",
                section.bank.flags
            ));
        }
        for offset in [
            section.bank.a,
            section.bank.b,
            section.bank.m,
            section.bank.coefs,
            section.bank.cal_b,
            section.bank.cal_partials,
        ] {
            if offset < container6::SCHEMA6_BANK_HEADER_LEN as u64 || offset % 64 != 0 {
                return Err(format!(
                    "{name}: multi-argument plane offset {offset} is invalid"
                ));
            }
        }
        if section.bank.period != 0
            || section.bank.s != 0
            || section.bank.c != 0
            || section.bank.idx != 0
            || section.bank.phi0 != 0
            || section.bank.phi1 != 0
        {
            return Err(format!("{name}: multi-argument bank carries linear planes"));
        }
    } else {
        if section.layout != BankLayout::Rev2LinearPerTerm
            || section.bank_mode != BANK_MODE_LINEAR_PER_TERM
            || section.coef_count != 0
            || section.cal_kind != 0
            || section.cal_count != 0
            || section.cal_param_ids != [0; 8]
        {
            return Err(format!(
                "{name}: linear extension does not match the raw spec"
            ));
        }
        let expected = BANK_FLAG_LINEAR | BANK_FLAG_PER_TERM_PHI;
        if section.bank.flags != expected {
            return Err(format!(
                "{name}: bank flags are {:#x}, expected {expected:#x}",
                section.bank.flags
            ));
        }
        if section.bank.idx != 0
            || section.bank.args_offset != 0
            || section.bank.arg_table_count != 0
            || section.bank.a != 0
            || section.bank.b != 0
            || section.bank.m != 0
            || section.bank.coefs != 0
            || section.bank.cal_b != 0
            || section.bank.cal_partials != 0
            || section.bank.period != 0
        {
            return Err(format!("{name}: linear bank carries unexpected planes"));
        }
    }
    Ok(())
}

fn check_multi_parity(
    output: &Output,
    section: &SectionView,
    series: &SeriesData,
    schema3_terms: &[schema3::TermView],
) -> Result<(), String> {
    let name = series.spec.name;
    let count = series.terms.len();
    let arg_count = usize::from(section.arg_count);
    let coef_count = usize::from(section.coef_count);
    let cal_count = usize::from(section.cal_count);
    let planes = container6::read_multi_arg(&output.built.bytes, section);
    if planes.amplitudes.len() != count
        || planes.phases.len() != count
        || planes.multipliers.len() != arg_count * count
        || planes.coefficients.len() != coef_count * count
        || planes.cal_bias.len() != count
        || planes.cal_partials.len() != cal_count * count
        || !planes.periods.is_empty()
    {
        return Err(format!(
            "{name}: multi-argument plane sizes do not match the raw terms"
        ));
    }
    for (index, (term, schema3_term)) in series.terms.iter().zip(schema3_terms).enumerate() {
        if planes.amplitude(index).to_bits() != term.amplitude.to_bits()
            || planes.amplitude(index).to_bits() != schema3_term.amplitude.to_bits()
        {
            return Err(format!("{name}: amplitude mismatch at term {}", index + 1));
        }
        if planes.phases[index].to_bits() != term.phase.to_bits()
            || planes.phases[index].to_bits() != schema3_term.phase.to_bits()
        {
            return Err(format!("{name}: phase mismatch at term {}", index + 1));
        }
        if planes.cal_bias[index].to_bits() != term.cal_b.to_bits()
            || planes.cal_bias[index].to_bits() != schema3_term.cal_b.to_bits()
        {
            return Err(format!("{name}: cal.b mismatch at term {}", index + 1));
        }
        for argument in 0..arg_count {
            let expected = term.multipliers[argument];
            if planes.multiplier(index, argument, count) != expected
                || schema3_term.multipliers[argument] != expected
            {
                return Err(format!(
                    "{name}: multiplier {argument} mismatch at term {}",
                    index + 1
                ));
            }
        }
        for coefficient in 0..coef_count {
            let expected = term.coefs[coefficient];
            let at = coefficient * count + index;
            if planes.coefficients[at].to_bits() != expected.to_bits()
                || schema3_term.coefs[coefficient].to_bits() != expected.to_bits()
            {
                return Err(format!(
                    "{name}: coefficient {coefficient} mismatch at term {}",
                    index + 1
                ));
            }
        }
        for parameter in 0..cal_count {
            let expected = term.cal_partials[parameter];
            let at = parameter * count + index;
            if planes.cal_partials[at].to_bits() != expected.to_bits()
                || schema3_term.cal_partials[parameter].to_bits() != expected.to_bits()
            {
                return Err(format!(
                    "{name}: calibration partial {parameter} mismatch at term {}",
                    index + 1
                ));
            }
        }
        if schema3_term.period.is_some() {
            return Err(format!(
                "{name}: schema-3 main term {} has a period",
                index + 1
            ));
        }
    }
    Ok(())
}

fn check_linear_parity(
    output: &Output,
    section: &SectionView,
    series: &SeriesData,
    schema3_terms: &[schema3::TermView],
) -> Result<(f64, f64, usize), String> {
    let name = series.spec.name;
    let count = series.terms.len();
    let [phi0, phi1, s, c] = container6::read_planes(&output.built.bytes, section);
    if phi0.len() != count || phi1.len() != count || s.len() != count || c.len() != count {
        return Err(format!(
            "{name}: linear plane sizes do not match the raw terms"
        ));
    }
    let mut max_deviation = 0.0_f64;
    let mut max_absolute = 0.0_f64;
    let mut audited = 0_usize;
    for (index, (term, schema3_term)) in series.terms.iter().zip(schema3_terms).enumerate() {
        if s[index].to_bits() != term.amplitude.to_bits()
            || s[index].to_bits() != schema3_term.amplitude.to_bits()
        {
            return Err(format!(
                "{name}: S/amplitude mismatch at term {}",
                index + 1
            ));
        }
        if c[index].to_bits() != 0.0_f64.to_bits() {
            return Err(format!("{name}: C is not zero at term {}", index + 1));
        }
        let (expected0, expected1) =
            args::linear_phase(term.phase, &term.multipliers, series.spec.arg_ids);
        if phi0[index].to_bits() != expected0.to_bits()
            || phi1[index].to_bits() != expected1.to_bits()
        {
            return Err(format!(
                "{name}: linear phase mismatch at term {} (multipliers {:?})",
                index + 1,
                term.multipliers
            ));
        }
        let (schema0, schema1) = args::linear_phase(
            schema3_term.phase,
            &schema3_term.multipliers,
            series.spec.arg_ids,
        );
        if schema0.to_bits() != phi0[index].to_bits() || schema1.to_bits() != phi1[index].to_bits()
        {
            return Err(format!(
                "{name}: schema-3 phase mismatch at term {}",
                index + 1
            ));
        }
        let published = schema3_term
            .period
            .ok_or_else(|| format!("{name}: schema-3 term {} has no period", index + 1))?;
        // A constant term (all multipliers zero) has a zero phase rate; the raw
        // files mark it with the sentinel period 99999.999.
        if phi1[index] == 0.0 {
            if published < 99_999.0 {
                return Err(format!(
                    "{name}: term {} has a zero phase rate but published period {published}",
                    index + 1
                ));
            }
            continue;
        }
        if published > PERIOD_AUDIT_MAX_YEARS {
            continue;
        }
        let implied = args::period_years(phi1[index])
            .ok_or_else(|| format!("{name}: term {} has a non-finite phase rate", index + 1))?;
        let deviation = (implied - published).abs();
        let relative = deviation / published.max(1e-12);
        max_deviation = max_deviation.max(relative);
        max_absolute = max_absolute.max(deviation);
        audited += 1;
        let allowed = PERIOD_ROUNDING_YEARS + PERIOD_RELATIVE_TOLERANCE * published;
        if deviation > allowed {
            return Err(format!(
                "{name}: term {} (multipliers {:?}) implies a {implied:.6} year period, \
                 published {published:.6} ({deviation:.6} years off, allowed {allowed:.6})",
                index + 1,
                term.multipliers,
            ));
        }
    }
    Ok((max_deviation, max_absolute, audited))
}

fn verify_output_directory(dir: &Path, expected: &BTreeSet<String>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|error| {
        format!(
            "{}: {error}\nrun `cargo xtask elp82b convert6 --out <dir>` to generate the data",
            dir.display()
        )
    })?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("{}: {error}", dir.display()))?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| format!("{}: non-UTF-8 file name", dir.display()))?;
        if !expected.contains(&name) {
            return Err(format!("{}: unexpected file '{name}'", dir.display()));
        }
        if !entry
            .file_type()
            .map_err(|error| format!("{}: {error}", entry.path().display()))?
            .is_file()
        {
            return Err(format!("{}: '{name}' is not a regular file", dir.display()));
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
