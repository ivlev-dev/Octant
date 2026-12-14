//! `planetary check`: raw hashes, reproducibility, layout and reference values.

use std::fs;

use crate::planetary::convert::{self, MANIFEST_FILE};
use crate::planetary::eval;
use crate::planetary::theory::Theory;
use crate::planetary::writer;
use crate::sha256;
use crate::sums;

/// Largest tolerated difference against the official `.ctl` values.
///
/// The reference files print ten decimals, so any value at or below
/// `5e-11` is indistinguishable from an exact match.
pub const CTL_TOLERANCE: f64 = 1e-9;
/// Largest tolerated difference against the long-range Chebyshev ephemerides.
pub const LONG_RANGE_TOLERANCE: f64 = 1e-8;
/// Informational threshold for the derived `LBR` comparison. Never a failure.
pub const LBR_NOTE_TOLERANCE: f64 = 1e-6;

/// `check` command.
///
/// `quick` skips the numerical reference checks (`.ctl` and long-range); the
/// raw hashes, the byte-for-byte rebuild, the layout and the manifest are
/// always verified.
pub fn run(
    config: &crate::planetary::Config,
    theories: &[&'static Theory],
    quick: bool,
) -> Result<String, String> {
    // The on-disk containers decide the layout: `check` must reproduce exactly
    // what `convert` wrote, including the optional provenance plane.
    let mut on_disk: Vec<Vec<u8>> = Vec::with_capacity(theories.len());
    for theory in theories {
        let path = config.out_dir.join(convert::container_name(theory));
        let bytes = std::fs::read(&path).map_err(|error| {
            format!(
                "{}: {error}\nrun `cargo xtask planetary convert` first",
                path.display()
            )
        })?;
        on_disk.push(bytes);
    }
    let with_args = detect_multipliers(&on_disk, theories)?;
    let layout = detect_layout(&on_disk, theories)?;

    let output = convert::build_outputs(&config.raw_dir, theories, with_args, layout)?;
    let mut report = String::new();
    report.push_str("planetary check\n");
    report.push_str(&format!(
        "  raw: {} files, {} bytes, every sha256 verified\n",
        crate::planetary::inputs::SOURCES.len(),
        output.inputs.bytes
    ));
    report.push_str(&format!(
        "  layout: {} (term_schema {}); {}\n",
        layout.name(),
        layout.schema(),
        if quick {
            "quick mode: numerical reference checks skipped"
        } else {
            "full mode: .ctl, long-range and LBR references"
        }
    ));
    report.push_str(&format!(
        "  multipliers: {}\n",
        if with_args {
            "with provenance"
        } else {
            "plain (none)"
        }
    ));

    let mut worst_all = 0.0_f64;
    let mut total_bytes = 0_u64;
    let mut total_terms = 0_u64;
    for (index, theory) in output.theories.iter().enumerate() {
        let path = config.out_dir.join(&theory.file);
        let committed = on_disk[index].clone();
        if committed != theory.built.bytes {
            let hint = if committed.len() != theory.built.bytes.len() {
                "\n(the container was probably built with a different --with-args setting)"
            } else {
                ""
            };
            return Err(format!(
                "{}: on-disk container differs from a fresh build ({} vs {} bytes){hint}",
                path.display(),
                committed.len(),
                theory.built.bytes.len()
            ));
        }
        total_bytes += committed.len() as u64;
        total_terms += theory.built.term_count();

        let view =
            writer::parse(&committed).map_err(|error| format!("{}: {error}", path.display()))?;
        if view.header.theory_id != theory.theory.theory_id {
            return Err(format!(
                "{}: theory_id {}, expected {}",
                path.display(),
                view.header.theory_id,
                theory.theory.theory_id
            ));
        }
        if view.sections.len() != theory.built.sections.len() {
            return Err(format!(
                "{}: {} sections, expected {}",
                path.display(),
                view.sections.len(),
                theory.built.sections.len()
            ));
        }
        let terms: u64 = view.sections.iter().map(|section| section.term_count).sum();
        if terms != theory.built.term_count() {
            return Err(format!(
                "{}: {terms} terms, expected {}",
                path.display(),
                theory.built.term_count()
            ));
        }
        if view.header.payload_sha256 != sha256::hash(&committed[writer::HEADER_LEN..]) {
            return Err(format!("{}: payload digest mismatch", path.display()));
        }
        if view.header.payload_sha256 != theory.built.payload_sha256 {
            return Err(format!(
                "{}: payload digest differs from the build",
                path.display()
            ));
        }

        // Every section of a body must carry the declared validity window.
        for &planet in theory.theory.planets {
            let body_id = crate::planetary::theory::body_from_planet(planet);
            let (start, end) = theory.theory.validity(planet);
            let mut seen = 0_usize;
            for section in view
                .sections
                .iter()
                .filter(|section| section.body_id == body_id)
            {
                if section.validity_start != start || section.validity_end != end {
                    return Err(format!(
                        "{}: body {body_id} validity [{}, {}], declared [{start}, {end}]",
                        path.display(),
                        section.validity_start,
                        section.validity_end
                    ));
                }
                seen += 1;
            }
            if seen == 0 {
                return Err(format!(
                    "{}: body {body_id} has no sections",
                    path.display()
                ));
            }
        }

        if quick {
            report.push_str(&format!(
                "  {:<9} sections {:>3}  terms {:>9}  {:>11} B  layout ok\n",
                theory.theory.name,
                view.sections.len(),
                terms,
                committed.len(),
            ));
            continue;
        }

        // Reference values.
        let ctl_path = config
            .raw_dir
            .join(format!("{}.ctl", theory.theory.name.to_uppercase()));
        let references = eval::parse_ctl(&ctl_path)?;
        let bodies = eval::load_bodies(&view, &committed, theory.theory);
        if bodies.len() != theory.theory.planets.len() {
            return Err(format!(
                "{}: {} bodies in the container, expected {}",
                path.display(),
                bodies.len(),
                theory.theory.planets.len()
            ));
        }
        let body_terms: usize = bodies.iter().map(eval::Body::term_count).sum();
        if body_terms as u64 != terms {
            return Err(format!(
                "{}: decoded {body_terms} terms from the banks, sections declare {terms}",
                path.display()
            ));
        }
        // The reference dates must be inside the declared windows: a shifted
        // window (the +2000-year regression) would otherwise still "pass"
        // because both sides use the same table.
        for reference in &references {
            let Some(planet) = crate::planetary::eval::planet_of(&reference.body) else {
                continue;
            };
            let (start, end) = theory.theory.validity(planet);
            if reference.jd < start || reference.jd > end {
                return Err(format!(
                    "{}: .ctl date {} ({}) is outside the declared window [{start}, {end}]",
                    path.display(),
                    reference.jd,
                    reference.body
                ));
            }
        }

        let comparisons = eval::compare(&bodies, &references, theory.theory);
        let mut worst = 0.0_f64;
        let mut records = 0_usize;
        for comparison in &comparisons {
            worst = worst.max(comparison.worst());
            records += comparison.records;
        }
        worst_all = worst_all.max(worst);
        report.push_str(&format!(
            "  {:<9} sections {:>3}  terms {:>9}  {:>11} B  ctl {:>4} records  worst {:.3e}  {}\n",
            theory.theory.name,
            view.sections.len(),
            terms,
            committed.len(),
            records,
            worst,
            if worst <= CTL_TOLERANCE { "ok" } else { "FAIL" },
        ));
        if worst > CTL_TOLERANCE {
            for comparison in &comparisons {
                report.push_str(&format!(
                    "    {}: elements {:.3e}  ecl {:.3e}/{:.3e}  equ {:.3e}/{:.3e}\n",
                    comparison.name,
                    comparison.elements,
                    comparison.ecliptic_position,
                    comparison.ecliptic_velocity,
                    comparison.equatorial_position,
                    comparison.equatorial_velocity,
                ));
            }
            return Err(format!(
                "{}: reference check failed ({worst:.3e} > {CTL_TOLERANCE:.0e})",
                theory.theory.name
            ));
        }
    }

    // Long-range check: the only independent test at large |t|.
    if !quick {
        if let Some(theory) = output
            .theories
            .iter()
            .find(|output| output.theory.name == "vsop2013")
        {
            let path = config.out_dir.join(&theory.file);
            let committed =
                fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            let view = writer::parse(&committed)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            let bodies = eval::load_bodies(&view, &committed, theory.theory);
            let vectors = eval::parse_long_range(&config.raw_dir.join("VSOP2013_ctl.txt"))?;
            let comparisons = eval::compare_long_range(&bodies, &vectors);
            let mut worst = 0.0_f64;
            for comparison in &comparisons {
                worst = worst.max(comparison.position);
                report.push_str(&format!(
                    "  long-range {:<8} {:>3} vectors  dpos {:.3e}  dvel {:.3e}\n",
                    comparison.name, comparison.vectors, comparison.position, comparison.velocity
                ));
            }
            if worst > LONG_RANGE_TOLERANCE {
                return Err(format!(
                    "long-range check failed ({worst:.3e} > {LONG_RANGE_TOLERANCE:.0e})"
                ));
            }
        }
    }

    // Informational: the derived LBR series of the TOP theories.
    if !quick {
        for (index, theory) in output.theories.iter().enumerate() {
            if !theory.theory.is_top() {
                continue;
            }
            let name = format!("{}LBR.ctl", theory.theory.name.to_uppercase());
            if !crate::planetary::inputs::optional_present(&output.inputs, &name) {
                report.push_str(&format!(
                    "  lbr {:<8} {name} not present, skipped\n",
                    theory.theory.name
                ));
                continue;
            }
            let committed = &on_disk[index];
            let view =
                writer::parse(committed).map_err(|error| format!("{}: {error}", theory.file))?;
            let bodies = eval::load_bodies(&view, committed, theory.theory);
            let references = eval::parse_lbr(&config.raw_dir.join(&name))?;
            let comparisons = eval::compare_lbr(&bodies, &references);
            let mut worst = 0.0_f64;
            for comparison in &comparisons {
                worst = worst.max(comparison.worst());
                report.push_str(&format!(
                    "  lbr {:<8} {:<8} {:>3} records  dL {:.3e}  dB {:.3e}  dR {:.3e}\n",
                    theory.theory.name,
                    comparison.name,
                    comparison.records,
                    comparison.longitude,
                    comparison.latitude,
                    comparison.radius
                ));
            }
            if worst > LBR_NOTE_TOLERANCE {
                report.push_str(&format!(
                    "  note: {} LBR agreement {worst:.3e} exceeds {LBR_NOTE_TOLERANCE:.0e} \
                     (informational only)\n",
                    theory.theory.name
                ));
            }
        }
    }

    // Manifest and checksum file.
    let manifest_path = config.out_dir.join(MANIFEST_FILE);
    let on_disk = fs::read_to_string(&manifest_path)
        .map_err(|error| format!("{}: {error}", manifest_path.display()))?;
    if on_disk != output.manifest {
        return Err(format!(
            "{}: manifest differs from a fresh render",
            manifest_path.display()
        ));
    }
    if sha256::hash(on_disk.as_bytes()) != output.manifest_sha256 {
        return Err(format!(
            "{}: manifest digest mismatch",
            manifest_path.display()
        ));
    }
    let sums_path = config.out_dir.join("SHA256SUMS");
    let on_disk = fs::read_to_string(&sums_path)
        .map_err(|error| format!("{}: {error}", sums_path.display()))?;
    if on_disk != output.checksums {
        return Err(format!(
            "{}: checksum file differs from a fresh render",
            sums_path.display()
        ));
    }
    let parsed = sums::parse(&on_disk, &sums_path)?;
    if parsed.len() != output.theories.len() + 1 {
        return Err(format!(
            "{}: {} entries, expected {}",
            sums_path.display(),
            parsed.len(),
            output.theories.len() + 1
        ));
    }
    for theory in &output.theories {
        let expected = sha256::to_hex(&theory.built.file_sha256);
        match parsed.get(&theory.file) {
            Some(digest) if *digest == expected => {}
            Some(digest) => {
                return Err(format!(
                    "{}: {} digest {digest}, expected {expected}",
                    sums_path.display(),
                    theory.file
                ));
            }
            None => {
                return Err(format!(
                    "{}: missing {} entry",
                    sums_path.display(),
                    theory.file
                ));
            }
        }
    }
    match parsed.get(MANIFEST_FILE) {
        Some(digest) if *digest == sha256::to_hex(&output.manifest_sha256) => {}
        _ => return Err(format!("{}: manifest digest mismatch", sums_path.display())),
    }

    report.push_str(&format!(
        "  total: {} containers, {} terms, {} bytes ({:.2} MiB)\n",
        output.theories.len(),
        total_terms,
        total_bytes,
        total_bytes as f64 / (1024.0 * 1024.0)
    ));
    if quick {
        report.push_str("  check ok (quick)\n");
    } else {
        report.push_str(&format!(
            "  worst reference difference {worst_all:.3e}\n  check ok\n"
        ));
    }
    Ok(report)
}

/// Reads the multiplier flag from every container and rejects a mixed set.
fn detect_multipliers(
    containers: &[Vec<u8>],
    theories: &[&'static Theory],
) -> Result<bool, String> {
    let mut detected: Option<bool> = None;
    for (bytes, theory) in containers.iter().zip(theories) {
        let with_args = writer::uses_multipliers(bytes);
        match detected {
            None => detected = Some(with_args),
            Some(previous) if previous != with_args => {
                return Err(format!(
                    "containers disagree on the multiplier plane ({} is {}); rebuild all \
                     theories with the same --with-args setting",
                    theory.name,
                    if with_args { "with" } else { "without" }
                ));
            }
            Some(_) => {}
        }
    }
    Ok(detected.unwrap_or(false))
}

/// Reads the term layout from every container and rejects a mixed set.
fn detect_layout(
    containers: &[Vec<u8>],
    theories: &[&'static Theory],
) -> Result<writer::Layout, String> {
    let mut detected: Option<writer::Layout> = None;
    for (bytes, theory) in containers.iter().zip(theories) {
        let layout =
            writer::detect_layout(bytes).map_err(|error| format!("{}: {error}", theory.name))?;
        match detected {
            None => detected = Some(layout),
            Some(previous) if previous != layout => {
                return Err(format!(
                    "containers disagree on the term layout ({} is {}); rebuild all \
                     theories with the same --schema5/--schema6 setting",
                    theory.name,
                    layout.name()
                ));
            }
            Some(_) => {}
        }
    }
    detected.ok_or_else(|| "no containers to check".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tolerances_are_sane() {
        const { assert!(CTL_TOLERANCE > 5.1e-11) };
        const { assert!(LONG_RANGE_TOLERANCE >= CTL_TOLERANCE) };
    }
}
