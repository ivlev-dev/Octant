//! Comparison against the official ELP2000-82B Fortran reference.
//!
//! The fixtures are **not committed**: the Fortran sources and the generated
//! grid are kept outside the repository. The test looks for a directory
//! containing
//!
//! * `grid.txt`      — first line `N`, then `N` TDB Julian dates, one per line;
//! * `grid_ref2.txt` — `X Y Z ierr` in km, one line per date, produced by
//!   `ELP82B_2` with `prec = 0`.
//!
//! in `$ELP82B_REFERENCE_DIR`, `/tmp/elp82b-reference` (the example output of
//! `scripts/elp82b-reference.sh`), `/tmp/opencode/fortran` or
//! `crates/octant-elp2000/tests/reference`, in that order, and skips when
//! neither file is present.
//!
//! `docs/elp2000.md` documents how to regenerate the grid; the measured spreads
//! are recorded there and printed by this test.
//!
//! # Tolerances
//!
//! * whole grid (`J2000 +/- 4000` years): `2e-5` km;
//! * 1800–2200: `3e-6` km;
//! * per-date median: `1e-6` km.
//!
//! They are association noise, not formula error: the two official reference
//! programs (`ELP82B_1` re-reading the files and `ELP82B_2` with precomputed
//! phases) differ from each other by `1.36e-6` km on this grid.

use std::path::{Path, PathBuf};

use octant_core::{JulianDate, Tdb};
use octant_elp2000::Elp82b;

const DATA: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../data/elp82b/octant/elp82b.octant"
);

fn require_data() -> bool {
    std::env::var("OCTANT_REQUIRE_DATA").is_ok_and(|value| !value.is_empty() && value != "0")
}

fn skip_or_fail(message: impl AsRef<str>) {
    let message = message.as_ref();
    assert!(
        !require_data(),
        "required test data is missing: {message} (OCTANT_REQUIRE_DATA=1)"
    );
    eprintln!("skipping: {message}");
}

fn reference_directory() -> Option<PathBuf> {
    if let Some(value) = std::env::var_os("ELP82B_REFERENCE_DIR") {
        let candidate = PathBuf::from(value);
        if candidate.join("grid.txt").exists() {
            return Some(candidate);
        }
    }
    let candidates = [
        PathBuf::from("/tmp/elp82b-reference"),
        PathBuf::from("/tmp/opencode/fortran"),
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/reference"),
    ];
    candidates.into_iter().find(|directory| {
        directory.join("grid.txt").exists() && directory.join("grid_ref2.txt").exists()
    })
}

fn read_dates(path: &Path) -> Vec<f64> {
    std::fs::read_to_string(path)
        .expect("grid.txt")
        .split_whitespace()
        .skip(1)
        .map(|value| value.parse::<f64>().expect("julian date"))
        .collect()
}

fn read_reference(path: &Path) -> Vec<[f64; 3]> {
    std::fs::read_to_string(path)
        .expect("grid_ref2.txt")
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let mut fields = line.split_whitespace();
            [
                fields.next().expect("X").parse().expect("X"),
                fields.next().expect("Y").parse().expect("Y"),
                fields.next().expect("Z").parse().expect("Z"),
            ]
        })
        .collect()
}

#[test]
fn matches_the_official_fortran_grid() {
    let Some(bytes) = std::fs::read(DATA).ok() else {
        skip_or_fail(format!("{DATA} is not present"));
        return;
    };
    let Some(directory) = reference_directory() else {
        // The Fortran grid is an external, optional fixture; it is not part of
        // the committed data set, so OCTANT_REQUIRE_DATA does not cover it.
        eprintln!("skipping: no ELP82B reference grid (set ELP82B_REFERENCE_DIR)");
        return;
    };
    let dataset = Elp82b::from_bytes(&bytes).expect("valid container");
    let dates = read_dates(&directory.join("grid.txt"));
    let reference = read_reference(&directory.join("grid_ref2.txt"));
    assert_eq!(dates.len(), reference.len(), "grid files disagree");

    let mut worst = 0.0_f64;
    let mut worst_jd = f64::NAN;
    let mut worst_1800_2200 = 0.0_f64;
    let mut per_date = Vec::with_capacity(dates.len());
    for (&jd, expected) in dates.iter().zip(&reference) {
        let date = JulianDate::<Tdb>::from_jd(jd).expect("finite date");
        let position = dataset.extrapolate().state_cartesian(date).position();
        let mut date_worst = 0.0_f64;
        for component in 0..3 {
            let delta = (position[component] - expected[component]).abs();
            if delta > worst {
                worst = delta;
                worst_jd = jd;
            }
            date_worst = date_worst.max(delta);
        }
        per_date.push(date_worst);
        if (2_378_497.0..=2_524_594.0).contains(&jd) {
            worst_1800_2200 = worst_1800_2200.max(date_worst);
        }
    }
    per_date.sort_by(|a, b| a.partial_cmp(b).expect("finite"));
    let median = per_date[per_date.len() / 2];

    println!(
        "{} dates: max |delta| = {worst:.3e} km (JD {worst_jd}), \
         1800-2200 {worst_1800_2200:.3e} km, median {median:.3e} km",
        dates.len()
    );

    assert!(worst < 2.0e-5, "whole-grid tolerance: {worst:e} km");
    assert!(
        worst_1800_2200 < 3.0e-6,
        "1800-2200 tolerance: {worst_1800_2200:e} km"
    );
    assert!(median < 1.0e-6, "median tolerance: {median:e} km");
}
