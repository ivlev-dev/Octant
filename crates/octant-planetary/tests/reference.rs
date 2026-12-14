//! Reference values from the official IMCCE files.
//!
//! The IMCCE data are licence-restricted and never committed, so this test is a
//! no-op unless the containers and the reference files are present:
//!
//! * `OCTANT_PLANETARY_DIR` (default `/tmp/opencode/planetary-schema6rv2`)
//!   holds the schema-6 revision-2 containers produced by
//!   `cargo xtask planetary convert`;
//! * `OCTANT_PLANETARY_DATA` (default `/tmp/opencode/planetary/full`) holds the
//!   official `.ctl` files fetched by `scripts/fetch-planetary-data.sh`.
//!
//! Because it needs the fetch-only data it is **not** a pull-request gate:
//! `.github/workflows/planetary-reference.yml` runs it weekly and on demand,
//! while PR CI uses the data-free `reference_synthetic.rs` and `structural.rs`.
//!
//! Run it with:
//!
//! ```text
//! cargo test -p octant-planetary --test reference -- --nocapture
//! ```

use std::path::{Path, PathBuf};

use octant_core::{JulianDate, Tdb};
use octant_planetary::{Body, Planetary, Theory};

/// Largest tolerated difference against the `.ctl` values (they print ten
/// decimals, so anything at or below 5.198e-11 is indistinguishable from exact).
const CTL_TOLERANCE: f64 = 5.198e-11;
/// Largest tolerated difference against the long-range Chebyshev ephemerides.
const LONG_RANGE_TOLERANCE: f64 = 1e-8;
const TAU: f64 = std::f64::consts::TAU;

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

fn dir(variable: &str, default: &str) -> PathBuf {
    std::env::var_os(variable).map_or_else(|| PathBuf::from(default), PathBuf::from)
}

fn containers() -> PathBuf {
    dir("OCTANT_PLANETARY_DIR", "/tmp/opencode/planetary-schema6rv2")
}

fn raw() -> PathBuf {
    dir("OCTANT_PLANETARY_DATA", "/tmp/opencode/planetary/full")
}

fn jd(value: f64) -> JulianDate<Tdb> {
    JulianDate::from_jd(value).expect("finite date")
}

/// Loads a container and leaks it so the returned dataset borrows `'static`.
fn load(theory: Theory) -> Option<Planetary<'static>> {
    let path = containers().join(theory.file_name());
    let bytes: &'static [u8] = Box::leak(std::fs::read(path).ok()?.into_boxed_slice());
    Planetary::from_bytes(bytes).ok()
}

/// One long-range vector: body, date, position and (optional) velocity.
type Vector = (String, f64, [f64; 3], Option<[f64; 3]>);

/// One `.ctl` record.
#[derive(Debug)]
struct Reference {
    body: String,
    jd: f64,
    elements: [f64; 6],
    ecliptic: [f64; 6],
    equatorial: [f64; 6],
}

fn planet_of(name: &str) -> Option<Body> {
    match name {
        "MERCURY" => Some(Body::Mercury),
        "VENUS" => Some(Body::Venus),
        "EMB" | "EARTH-MOON" => Some(Body::Emb),
        "MARS" => Some(Body::Mars),
        "JUPITER" => Some(Body::Jupiter),
        "SATURN" => Some(Body::Saturn),
        "URANUS" => Some(Body::Uranus),
        "NEPTUNE" => Some(Body::Neptune),
        "PLUTO" => Some(Body::Pluto),
        _ => None,
    }
}

fn parse_ctl(path: &Path) -> Vec<Reference> {
    let text = std::fs::read_to_string(path).expect("ctl");
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    let mut body = String::new();
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        if line.contains("PLANETARY EPHEMERIS") {
            if let Some(last) = line.split_whitespace().last() {
                body = last.to_string();
            }
            index += 1;
            continue;
        }
        if line.contains("Julian Date JD") {
            let jd: f64 = line
                .split_whitespace()
                .find_map(|token| token.parse().ok())
                .expect("jd");
            let mut rows = [[0.0_f64; 6]; 3];
            for (offset, row) in rows.iter_mut().enumerate() {
                let values: Vec<f64> = lines[index + 1 + offset]
                    .split_whitespace()
                    .filter_map(|token| token.parse().ok())
                    .collect();
                row.copy_from_slice(&values[..6]);
            }
            out.push(Reference {
                body: body.clone(),
                jd,
                elements: rows[0],
                ecliptic: rows[1],
                equatorial: rows[2],
            });
            index += 4;
            continue;
        }
        index += 1;
    }
    out
}

#[test]
fn matches_the_official_ctl_grid() {
    let raw = raw();
    let mut worst_all = 0.0_f64;
    let mut total = 0_usize;
    let mut checked = 0_usize;
    for theory in Theory::ALL {
        let Some(dataset) = load(theory) else {
            skip_or_fail(format!("{}: container not present", theory.name()));
            continue;
        };
        let ctl = raw.join(format!("{}.ctl", theory.name().to_uppercase()));
        let Ok(text) = std::fs::read_to_string(&ctl) else {
            skip_or_fail(format!("{}: {ctl:?} not present", theory.name()));
            continue;
        };
        drop(text);
        let references = parse_ctl(&ctl);
        let mut worst = 0.0_f64;
        for reference in &references {
            let Some(body) = planet_of(&reference.body) else {
                continue;
            };
            if !dataset.has(body) {
                continue;
            }
            let time = jd(reference.jd);
            let elements = dataset.elements(body, time).expect("elements");
            let state = dataset.state(body, time).expect("state");
            let icrf = dataset.state_icrf(body, time).expect("icrf");
            for index in 0..6 {
                let mut delta = (elements[index] - reference.elements[index]).abs();
                if index == 1 {
                    delta %= TAU;
                    delta = delta.min(TAU - delta);
                }
                worst = worst.max(delta);
            }
            let position = [state.position.x, state.position.y, state.position.z];
            let velocity = [state.velocity.x, state.velocity.y, state.velocity.z];
            for index in 0..3 {
                worst = worst.max((position[index] - reference.ecliptic[index]).abs());
                worst = worst.max((velocity[index] - reference.ecliptic[3 + index]).abs());
            }
            let icrf_position = [icrf.position.x, icrf.position.y, icrf.position.z];
            let icrf_velocity = [icrf.velocity.x, icrf.velocity.y, icrf.velocity.z];
            for index in 0..3 {
                worst = worst.max((icrf_position[index] - reference.equatorial[index]).abs());
                worst = worst.max((icrf_velocity[index] - reference.equatorial[3 + index]).abs());
            }
            total += 1;
        }
        checked += 1;
        eprintln!(
            "{}: {} records, worst {worst:.3e}",
            theory.name(),
            references.len()
        );
        assert!(
            worst <= CTL_TOLERANCE,
            "{}: worst {worst:.3e} exceeds {CTL_TOLERANCE:.1e}",
            theory.name()
        );
        worst_all = worst_all.max(worst);
    }
    if checked == 0 {
        skip_or_fail("reference data absent; nothing compared");
        return;
    }
    eprintln!("compared {total} records over {checked} theories, worst {worst_all:.3e}");
}

#[test]
fn matches_the_long_range_chebyshev_vectors() {
    let Some(dataset) = load(Theory::Vsop2013) else {
        skip_or_fail("no vsop2013 container");
        return;
    };
    let path = raw().join("VSOP2013_ctl.txt");
    let Ok(text) = std::fs::read_to_string(&path) else {
        skip_or_fail(format!("{path:?} not present"));
        return;
    };
    let dataset = dataset.with_extrapolation();

    // Pair each `JD` line with the following velocity line.
    let mut vectors: Vec<Vector> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("***") {
            continue;
        }
        if let Some(at) = trimmed.find("JD") {
            let body = trimmed[..at].trim().to_string();
            let jd: f64 = trimmed[at + 2..]
                .split_whitespace()
                .next()
                .and_then(|token| token.parse().ok())
                .expect("jd");
            let position = [
                extract(trimmed, "X :"),
                extract(trimmed, "Y :"),
                extract(trimmed, "Z :"),
            ];
            vectors.push((body, jd, position, None));
        } else if let Some(last) = vectors.last_mut() {
            last.3 = Some([
                extract(trimmed, "X':"),
                extract(trimmed, "Y':"),
                extract(trimmed, "Z':"),
            ]);
        }
    }

    let mut worst = 0.0_f64;
    let mut count = 0_usize;
    for (body, jd_value, position, velocity) in &vectors {
        let Some(body) = planet_of(body) else {
            continue;
        };
        if !dataset.has(body) {
            continue;
        }
        let state = dataset.state(body, jd(*jd_value)).expect("state");
        for index in 0..3 {
            let p = [state.position.x, state.position.y, state.position.z][index];
            let v = [state.velocity.x, state.velocity.y, state.velocity.z][index];
            worst = worst.max((p - position[index]).abs());
            if let Some(velocity) = velocity {
                worst = worst.max((v - velocity[index]).abs());
            }
        }
        count += 1;
    }
    eprintln!("long range: {count} vectors, worst position {worst:.3e} au");
    assert!(count > 0, "no vectors matched");
    assert!(
        worst <= LONG_RANGE_TOLERANCE,
        "long range: {worst:.3e} exceeds {LONG_RANGE_TOLERANCE:.0e}"
    );
}

fn extract(line: &str, key: &str) -> f64 {
    let at = line.find(key).expect("key");
    line[at + key.len()..]
        .split_whitespace()
        .next()
        .and_then(|token| token.parse().ok())
        .expect("value")
}
