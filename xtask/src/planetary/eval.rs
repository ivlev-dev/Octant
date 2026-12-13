//! Evaluation of the elliptic elements and the reference `ELLXYZ` algorithm.
//!
//! Used by `planetary check` to compare a container against the official
//! `.ctl` values. The code is a direct port of `VSOP2013.f`: the element
//! summation keeps the term-by-term `r = r + t^a * (S*sin + C*cos)` order, and
//! `ELLXYZ` keeps the exact operation sequence, including the complex-arithmetic
//! Kepler iteration.

use std::collections::BTreeMap;

use crate::planetary::theory::{self, Theory};
use crate::planetary::writer::{ContainerView, SectionView, read_planes};

/// One full turn (rad).
pub const TAU: f64 = std::f64::consts::TAU;

/// One evaluable body.
pub struct Body {
    /// Global body id.
    pub body_id: u16,
    /// Official planet index.
    pub planet: u16,
    /// `sqrt(GM_body + GM_sun)`.
    pub rgm: f64,
    /// Series sorted by `(coordinate, alpha)`.
    pub series: Vec<SeriesData>,
}

/// Planes of one section.
pub struct SeriesData {
    /// Coordinate component.
    pub coord: u8,
    /// Time power.
    pub alpha: u8,
    /// Constant phase plane.
    pub phi0: Vec<f64>,
    /// Phase rate plane.
    pub phi1: Vec<f64>,
    /// Sine plane.
    pub s: Vec<f64>,
    /// Cosine plane.
    pub c: Vec<f64>,
}

impl SeriesData {
    /// Number of terms.
    #[must_use]
    pub fn len(&self) -> usize {
        self.phi0.len()
    }

    /// True when the series has no terms.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.phi0.is_empty()
    }

    /// Adds the contribution of this series to `out`.
    fn accumulate(&self, t: f64, powers: &[f64; 21], out: &mut [f64; 6]) {
        let scale = powers[usize::from(self.alpha)];
        let mut sum = 0.0_f64;
        for index in 0..self.len() {
            let phase = self.phi0[index] + self.phi1[index] * t;
            sum += scale * (self.s[index] * phase.sin() + self.c[index] * phase.cos());
        }
        out[usize::from(self.coord) - 1] += sum;
    }
}

impl Body {
    /// Total number of terms.
    #[must_use]
    pub fn term_count(&self) -> usize {
        self.series.iter().map(SeriesData::len).sum()
    }

    /// Elliptic elements `a, l, k, h, q, p` at `t` (Julian millennia).
    #[must_use]
    pub fn elements(&self, t: f64) -> [f64; 6] {
        let mut powers = [1.0_f64; 21];
        for index in 1..21 {
            powers[index] = t * powers[index - 1];
        }
        let mut out = [0.0_f64; 6];
        for series in &self.series {
            series.accumulate(t, &powers, &mut out);
        }
        out[1] %= TAU;
        if out[1] < 0.0 {
            out[1] += TAU;
        }
        out
    }

    /// Position and velocity (`au`, `au/day`).
    #[must_use]
    pub fn state(&self, t: f64) -> [f64; 6] {
        ellxyz(&self.elements(t), self.rgm)
    }
}

/// Loads the bodies of a container.
#[must_use]
pub fn load_bodies(container: &ContainerView, bytes: &[u8], theory: &Theory) -> Vec<Body> {
    let by_body: BTreeMap<u16, Vec<&SectionView>> = {
        let mut map: BTreeMap<u16, Vec<&SectionView>> = BTreeMap::new();
        for section in &container.sections {
            map.entry(section.body_id).or_default().push(section);
        }
        map
    };
    let mut bodies = Vec::new();
    for (&body_id, sections) in &by_body {
        let Some(&planet) = theory
            .planets
            .iter()
            .find(|&&planet| theory::body_from_planet(planet) == body_id)
        else {
            continue;
        };
        let Some(gm) = theory.gm_of(planet) else {
            continue;
        };
        let series = sections
            .iter()
            .map(|section| {
                let [phi0, phi1, s, c] = read_planes(bytes, section);
                SeriesData {
                    coord: section.coordinate,
                    alpha: section.alpha,
                    phi0,
                    phi1,
                    s,
                    c,
                }
            })
            .filter(|series| !series.is_empty())
            .collect();
        bodies.push(Body {
            body_id,
            planet,
            rgm: (gm + theory.gm_sun).sqrt(),
            series,
        });
    }
    bodies
}

/// `ELLXYZ` from the reference Fortran, operation by operation.
#[must_use]
pub fn ellxyz(element: &[f64; 6], rgm: f64) -> [f64; 6] {
    let xa = element[0];
    let xl = element[1];
    let xk = element[2];
    let xh = element[3];
    let xq = element[4];
    let xp = element[5];

    let xfi = (1.0 - xk * xk - xh * xh).sqrt();
    let xki = (1.0 - xq * xq - xp * xp).sqrt();
    let u = 1.0 / (1.0 + xfi);
    let ex = xk.hypot(xh);
    let ex2 = ex * ex;
    let ex3 = ex2 * ex;
    let gl = xl % TAU;
    let gm = gl - xh.atan2(xk);
    let mut e = gl
        + (ex - 0.125 * ex3) * gm.sin()
        + 0.5 * ex2 * (2.0 * gm).sin()
        + 0.375 * ex3 * (3.0 * gm).sin();

    // The final formulas use the values from the last iteration, before its
    // update, exactly as the Fortran does after `exit`.
    let mut state = (1.0_f64, 0.0_f64, 0.0_f64, 1.0_f64);
    for _ in 0..40 {
        let (sin_e, cos_e) = (e.sin(), e.cos());
        let z3_re = xk * cos_e + xh * sin_e;
        let z3_im = xk * sin_e - xh * cos_e;
        let delta = gl - e + z3_im;
        let rsa_local = 1.0 - z3_re;
        if rsa_local == 0.0 {
            break;
        }
        e += delta / rsa_local;
        state = (cos_e, sin_e, z3_im, rsa_local);
        if delta.abs() < 1e-15 {
            break;
        }
    }
    let (cos_e, sin_e, z3_im, rsa) = state;

    // z2 = (imag(z1), -real(z1)) with z1 = u * z * imag(z3)
    let z2_re = u * z3_im * xh;
    let z2_im = -(u * z3_im * xk);
    let xcw = (-xk + cos_e + z2_re) / rsa;
    let xsw = (-xh + sin_e + z2_im) / rsa;

    let xm = xp * xcw - xq * xsw;
    let xr = xa * rsa;

    let x = xr * (xcw - 2.0 * xp * xm);
    let y = xr * (xsw + 2.0 * xq * xm);
    let z = -2.0 * xr * xki * xm;

    let xms = xa * (xh + xsw) / xfi;
    let xmc = xa * (xk + xcw) / xfi;
    let xn = rgm / xa.powf(1.5);

    let vx = xn * ((2.0 * xp * xp - 1.0) * xms + 2.0 * xp * xq * xmc);
    let vy = xn * ((1.0 - 2.0 * xq * xq) * xmc - 2.0 * xp * xq * xms);
    let vz = 2.0 * xn * xki * (xp * xms + xq * xmc);
    [x, y, z, vx, vy, vz]
}

/// One reference record from a `.ctl` file.
#[derive(Clone, Debug)]
pub struct Reference {
    /// Body name as printed in the file.
    pub body: String,
    /// Julian date (TDB).
    pub jd: f64,
    /// Elliptic elements.
    pub elements: [f64; 6],
    /// Ecliptic heliocentric `X, Y, Z, X', Y', Z'`.
    pub ecliptic: [f64; 6],
    /// Equatorial heliocentric `X, Y, Z, X', Y', Z'`.
    pub equatorial: [f64; 6],
}

/// Parses a `.ctl` file.
pub fn parse_ctl(path: &std::path::Path) -> Result<Vec<Reference>, String> {
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    let mut body = String::new();
    let mut index = 0_usize;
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
            let jd = line
                .split_whitespace()
                .find_map(|token| token.parse::<f64>().ok())
                .ok_or_else(|| format!("{}:{}: no Julian date", path.display(), index + 1))?;
            let mut rows = [[0.0_f64; 6]; 3];
            for (offset, row) in rows.iter_mut().enumerate() {
                let source = lines
                    .get(index + 1 + offset)
                    .ok_or_else(|| format!("{}:{}: truncated block", path.display(), index + 1))?;
                let values: Vec<f64> = source
                    .split_whitespace()
                    .filter_map(|token| token.parse::<f64>().ok())
                    .collect();
                if values.len() < 6 {
                    return Err(format!(
                        "{}:{}: expected 6 values",
                        path.display(),
                        index + 2 + offset
                    ));
                }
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
    if out.is_empty() {
        return Err(format!("{}: no reference records", path.display()));
    }
    Ok(out)
}

/// Official planet index for a `.ctl` body name.
#[must_use]
pub fn planet_of(name: &str) -> Option<u16> {
    match name {
        "MERCURY" => Some(1),
        "VENUS" => Some(2),
        "EMB" | "EARTH-MOON" => Some(3),
        "MARS" => Some(4),
        "JUPITER" => Some(5),
        "SATURN" => Some(6),
        "URANUS" => Some(7),
        "NEPTUNE" => Some(8),
        "PLUTO" => Some(9),
        _ => None,
    }
}

/// Rotates ecliptic `X, Y, Z` into the equatorial frame of the reference code.
#[must_use]
pub fn to_equatorial(xyz: [f64; 3], eps_deg: f64, phi_arcsec: f64) -> [f64; 3] {
    let eps = eps_deg.to_radians();
    let phi = (phi_arcsec / 3600.0).to_radians();
    let (cos_eps, sin_eps) = (eps.cos(), eps.sin());
    let (cos_phi, sin_phi) = (phi.cos(), phi.sin());
    [
        cos_phi * xyz[0] - sin_phi * cos_eps * xyz[1] + sin_phi * sin_eps * xyz[2],
        sin_phi * xyz[0] + cos_phi * cos_eps * xyz[1] - cos_phi * sin_eps * xyz[2],
        sin_eps * xyz[1] + cos_eps * xyz[2],
    ]
}

/// Comparison of one body against the reference values.
#[derive(Clone, Debug, Default)]
pub struct BodyComparison {
    /// Body name.
    pub name: String,
    /// Number of compared records.
    pub records: usize,
    /// Maximum absolute difference in the elliptic elements.
    pub elements: f64,
    /// Maximum absolute difference in the ecliptic position.
    pub ecliptic_position: f64,
    /// Maximum absolute difference in the ecliptic velocity.
    pub ecliptic_velocity: f64,
    /// Maximum absolute difference in the equatorial position.
    pub equatorial_position: f64,
    /// Maximum absolute difference in the equatorial velocity.
    pub equatorial_velocity: f64,
}

impl BodyComparison {
    /// Largest difference over every compared quantity.
    #[must_use]
    pub fn worst(&self) -> f64 {
        self.elements
            .max(self.ecliptic_position)
            .max(self.ecliptic_velocity)
            .max(self.equatorial_position)
            .max(self.equatorial_velocity)
    }
}

/// Compares every body of a theory against the reference records.
#[must_use]
pub fn compare(bodies: &[Body], references: &[Reference], theory: &Theory) -> Vec<BodyComparison> {
    let mut out = Vec::new();
    for body in bodies {
        let mut worst = BodyComparison {
            name: theory::body_name(body.body_id).to_string(),
            ..BodyComparison::default()
        };
        for reference in references {
            let Some(planet) = planet_of(&reference.body) else {
                continue;
            };
            if planet != body.planet {
                continue;
            }
            let t = (reference.jd - 2451545.0) / 365250.0;
            let elements = body.elements(t);
            let state = ellxyz(&elements, body.rgm);

            let mut elements_delta = 0.0_f64;
            for (index, (&evaluated, &expected)) in
                elements.iter().zip(reference.elements.iter()).enumerate()
            {
                let mut delta = (evaluated - expected).abs();
                if index == 1 {
                    // The mean longitude is compared modulo one turn.
                    delta %= TAU;
                    delta = delta.min(TAU - delta);
                }
                elements_delta = elements_delta.max(delta);
            }
            let ecliptic_position = (0..3)
                .map(|index| (state[index] - reference.ecliptic[index]).abs())
                .fold(0.0_f64, f64::max);
            let ecliptic_velocity = (3..6)
                .map(|index| (state[index] - reference.ecliptic[index]).abs())
                .fold(0.0_f64, f64::max);
            let equatorial = to_equatorial(
                [state[0], state[1], state[2]],
                theory.eps_deg,
                theory.phi_arcsec,
            );
            let equatorial_velocity = to_equatorial(
                [state[3], state[4], state[5]],
                theory.eps_deg,
                theory.phi_arcsec,
            );
            let equatorial_position = (0..3)
                .map(|index| (equatorial[index] - reference.equatorial[index]).abs())
                .fold(0.0_f64, f64::max);
            let equ_velocity = (0..3)
                .map(|index| (equatorial_velocity[index] - reference.equatorial[3 + index]).abs())
                .fold(0.0_f64, f64::max);

            worst.records += 1;
            worst.elements = worst.elements.max(elements_delta);
            worst.ecliptic_position = worst.ecliptic_position.max(ecliptic_position);
            worst.ecliptic_velocity = worst.ecliptic_velocity.max(ecliptic_velocity);
            worst.equatorial_position = worst.equatorial_position.max(equatorial_position);
            worst.equatorial_velocity = worst.equatorial_velocity.max(equ_velocity);
        }
        if worst.records > 0 {
            out.push(worst);
        }
    }
    out
}

/// One spherical reference record from a `*LBR.ctl` file.
#[derive(Clone, Debug)]
pub struct LbrReference {
    /// Body name as printed in the file.
    pub body: String,
    /// Julian date (TDB).
    pub jd: f64,
    /// Heliocentric longitude (rad).
    pub longitude: f64,
    /// Heliocentric latitude (rad).
    pub latitude: f64,
    /// Heliocentric distance (au).
    pub radius: f64,
}

/// Parses the text of a `*LBR.ctl` file.
#[must_use]
pub fn parse_lbr_text(text: &str) -> Vec<LbrReference> {
    let mut out = Vec::new();
    let mut body = String::new();
    for line in text.lines() {
        if line.contains("PLANETARY EPHEMERIS") {
            if let Some(last) = line.split_whitespace().last() {
                body = last.to_string();
            }
            continue;
        }
        let Some(rest) = line.split_once("Julian Date (TDB)") else {
            continue;
        };
        if !rest.0.trim().is_empty() {
            continue;
        }
        let values: Vec<f64> = rest
            .1
            .split_whitespace()
            .filter_map(|token| token.parse::<f64>().ok())
            .collect();
        if values.len() < 4 {
            continue;
        }
        out.push(LbrReference {
            body: body.clone(),
            jd: values[0],
            longitude: values[1],
            latitude: values[2],
            radius: values[3],
        });
    }
    out
}

/// Parses a `*LBR.ctl` file.
pub fn parse_lbr(path: &std::path::Path) -> Result<Vec<LbrReference>, String> {
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let records = parse_lbr_text(&text);
    if records.is_empty() {
        return Err(format!("{}: no LBR records", path.display()));
    }
    Ok(records)
}

/// Comparison of one body against the derived `LBR` series.
#[derive(Clone, Debug, Default)]
pub struct LbrComparison {
    /// Body name.
    pub name: String,
    /// Number of compared records.
    pub records: usize,
    /// Maximum longitude difference (rad).
    pub longitude: f64,
    /// Maximum latitude difference (rad).
    pub latitude: f64,
    /// Maximum radius difference (au).
    pub radius: f64,
}

impl LbrComparison {
    /// Largest difference over the three coordinates.
    #[must_use]
    pub fn worst(&self) -> f64 {
        self.longitude.max(self.latitude).max(self.radius)
    }
}

/// Compares elliptic bodies against the derived `LBR` reference values.
///
/// The `*LBR.dat` files are a re-expansion of the same elliptic series, so the
/// agreement is expected to be at the print precision of the `.ctl` file and
/// not bit-exact; the result is informational, never a failure.
#[must_use]
pub fn compare_lbr(bodies: &[Body], references: &[LbrReference]) -> Vec<LbrComparison> {
    let mut out = Vec::new();
    for body in bodies {
        let mut worst = LbrComparison {
            name: theory::body_name(body.body_id).to_string(),
            ..LbrComparison::default()
        };
        for reference in references {
            let Some(planet) = planet_of(&reference.body) else {
                continue;
            };
            if planet != body.planet {
                continue;
            }
            let t = (reference.jd - 2451545.0) / 365250.0;
            let state = body.state(t);
            let radius = (state[0] * state[0] + state[1] * state[1] + state[2] * state[2]).sqrt();
            if radius == 0.0 {
                continue;
            }
            let longitude = state[1].atan2(state[0]).rem_euclid(TAU);
            let latitude = (state[2] / radius).clamp(-1.0, 1.0).asin();
            let mut delta_longitude = (longitude - reference.longitude).abs() % TAU;
            delta_longitude = delta_longitude.min(TAU - delta_longitude);
            worst.records += 1;
            worst.longitude = worst.longitude.max(delta_longitude);
            worst.latitude = worst.latitude.max((latitude - reference.latitude).abs());
            worst.radius = worst.radius.max((radius - reference.radius).abs());
        }
        if worst.records > 0 {
            out.push(worst);
        }
    }
    out
}

/// One long-range state vector from `VSOP2013_ctl.txt`.
#[derive(Clone, Debug)]
pub struct LongRangeVector {
    /// Body name.
    pub body: String,
    /// Julian date (TDB).
    pub jd: f64,
    /// Position (au).
    pub position: [f64; 3],
    /// Velocity (au/day).
    pub velocity: [f64; 3],
}

/// Parses the Chebyshev comparison file.
pub fn parse_long_range(path: &std::path::Path) -> Result<Vec<LongRangeVector>, String> {
    let text =
        std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut out = Vec::new();
    let mut pending: Option<(String, f64, [f64; 3])> = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("***") {
            continue;
        }
        if let Some(at) = trimmed.find("JD") {
            let body = trimmed[..at].trim().to_string();
            let mut fields = trimmed[at + 2..].split_whitespace();
            let jd: f64 = fields
                .next()
                .and_then(|token| token.parse().ok())
                .ok_or_else(|| format!("{}: bad Julian date", path.display()))?;
            let position = [
                extract(trimmed, "X :"),
                extract(trimmed, "Y :"),
                extract(trimmed, "Z :"),
            ];
            pending = Some((body, jd, position));
            continue;
        }
        if let Some((body, jd, position)) = pending.take() {
            out.push(LongRangeVector {
                body,
                jd,
                position,
                velocity: [
                    extract(trimmed, "X':"),
                    extract(trimmed, "Y':"),
                    extract(trimmed, "Z':"),
                ],
            });
        }
    }
    if out.is_empty() {
        return Err(format!("{}: no vectors", path.display()));
    }
    Ok(out)
}

fn extract(line: &str, key: &str) -> f64 {
    let Some(at) = line.find(key) else {
        return f64::NAN;
    };
    line[at + key.len()..]
        .split_whitespace()
        .next()
        .and_then(|token| token.parse().ok())
        .unwrap_or(f64::NAN)
}

/// Long-range comparison result of one body.
#[derive(Clone, Debug)]
pub struct LongRangeComparison {
    /// Body name.
    pub name: String,
    /// Number of compared vectors.
    pub vectors: usize,
    /// Maximum position difference (au).
    pub position: f64,
    /// Maximum velocity difference (au/day).
    pub velocity: f64,
}

/// Compares bodies against the long-range vectors.
#[must_use]
pub fn compare_long_range(
    bodies: &[Body],
    vectors: &[LongRangeVector],
) -> Vec<LongRangeComparison> {
    let mut out = Vec::new();
    for body in bodies {
        let name = theory::body_name(body.body_id);
        let key = if body.planet == 3 {
            "EARTH-MOON".to_string()
        } else {
            name.to_ascii_uppercase()
        };
        let mut position = 0.0_f64;
        let mut velocity = 0.0_f64;
        let mut count = 0_usize;
        for vector in vectors {
            if vector.body != key {
                continue;
            }
            let t = (vector.jd - 2451545.0) / 365250.0;
            let state = body.state(t);
            position = position.max(
                (0..3)
                    .map(|index| (state[index] - vector.position[index]).abs())
                    .fold(0.0_f64, f64::max),
            );
            velocity = velocity.max(
                (3..6)
                    .map(|index| (state[index] - vector.velocity[index - 3]).abs())
                    .fold(0.0_f64, f64::max),
            );
            count += 1;
        }
        if count > 0 {
            out.push(LongRangeComparison {
                name: name.to_string(),
                vectors: count,
                position,
                velocity,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equatorial_rotation_is_orthogonal() {
        // The pole offset is -0.05188", so the x axis moves by ~2.5e-7 rad.
        let rotated = to_equatorial([1.0, 0.0, 0.0], 23.439_291_1, -0.051_88);
        assert!((rotated[0] - 1.0).abs() < 1e-6);
        assert!(rotated[1].abs() < 1e-6);
        assert!(rotated[2].abs() < 1e-12);
        let norm = rotated
            .iter()
            .map(|value| value * value)
            .sum::<f64>()
            .sqrt();
        assert!((norm - 1.0).abs() < 1e-12);

        // The ecliptic pole maps to (0, -sin(eps), cos(eps)) with the sign
        // convention of the reference Fortran matrix.
        let pole = to_equatorial([0.0, 0.0, 1.0], 23.439_291_1, -0.051_88);
        let eps = 23.439_291_1_f64.to_radians();
        assert!((pole[1] + eps.sin()).abs() < 1e-6);
        assert!((pole[2] - eps.cos()).abs() < 1e-9);
    }

    #[test]
    fn lbr_reference_parsing() {
        let text = "\n  PLANETARY EPHEMERIS TOP2013  JUPITER \n\n  \
                    Spherical Heliocentric Coordinates: Longitude & Latitude (rad) Distance (au)\n  \
                    Dynamical Frame J2000\n\n  \
                    Julian Date (TDB) 2411545.0    5.3376431424   -0.0098377767    5.0980976737\n  \
                    Julian Date (TDB) 2415545.0    4.8483194529    0.0009899423    5.2171965610\n";
        let records = parse_lbr_text(text);
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].body, "JUPITER");
        assert_eq!(records[0].jd, 2411545.0);
        assert!((records[0].longitude - 5.3376431424).abs() < 1e-12);
        assert!((records[0].latitude + 0.0098377767).abs() < 1e-12);
        assert!((records[0].radius - 5.0980976737).abs() < 1e-12);
        assert!((records[1].radius - 5.2171965610).abs() < 1e-12);
    }

    #[test]
    fn lbr_parser_ignores_other_lines() {
        let text = "  *** north\n  Julian Date (TDB) not-a-date\n";
        assert!(parse_lbr_text(text).is_empty());
    }

    #[test]
    fn ellxyz_is_finite_for_a_planet() {
        let element = [39.54, 1.39, -0.177, -0.175, -0.0515, 0.140];
        let rgm = (2.188_699_765_425_969_7e-12 + 2.959_122_083_684_144e-4_f64).sqrt();
        let state = ellxyz(&element, rgm);
        assert!(state.iter().all(|value| value.is_finite()));
        let radius = (state[0] * state[0] + state[1] * state[1] + state[2] * state[2]).sqrt();
        assert!(radius > 30.0 && radius < 50.0, "radius {radius}");
    }
}
