//! `cargo xtask pck` — DAF/PCK reader, converter, inspector and verifier.
//!
//! Supported inputs are binary PCK files with DAF summary format `ND = 2`,
//! `NI = 5` (little- or big-endian IEEE) and PCK type 2 (Chebyshev Euler
//! angles) or type 20 (Chebyshev angular rates). Both types are normalised to
//! the canonical `OCTAUX1` (`aux_kind = 3`, `aux_schema = 1`) payload that
//! stores three Chebyshev polynomials for `(phi, theta, psi)` in radians on a
//! uniform record grid:
//!
//! ```text
//! R = Rz(psi) * Rx(theta) * Rz(phi)
//! phi = RA + pi/2, theta = pi/2 - DEC, psi = W
//! ```
//!
//! All input bytes are untrusted: parsing is checked and returns typed errors,
//! never panics, and all sizes/counts are bounded by fixed limits and the
//! actual input length. No network access is performed.

pub mod check;
pub mod convert;
pub mod daf;
mod error;
pub mod inspect;
pub mod pck2;
pub mod pck20;
pub mod tf;
pub mod writer;

use std::collections::BTreeMap;

#[cfg(test)]
mod tests;

pub use error::PckConvertError;

/// Maximum number of records in one PCK bank / segment.
pub const MAX_RECORDS_PER_BANK: u32 = 10_000_000;
/// Maximum number of PCK segments in one bank.
pub const MAX_PCK_SEGMENTS: u32 = 65_536;
/// Maximum Chebyshev degree stored in schema 1.
pub const MAX_PCK_DEGREE: u16 = 32;
/// Maximum absolute epoch/interval in TDB seconds (~3 million years).
pub const MAX_ABS_EPOCH_ET: f64 = 1.0e14;
/// Julian date of J2000.0.
pub const JD_J2000: f64 = 2_451_545.0;
/// Seconds per day.
pub const SECONDS_PER_DAY: f64 = 86_400.0;

/// Rounds `value` up to a multiple of `alignment`.
#[must_use]
pub(crate) fn align_up(value: usize, alignment: usize) -> usize {
    value.div_ceil(alignment) * alignment
}

/// Rounds a `u64` up to a multiple of 64.
#[must_use]
pub(crate) fn align64(value: u64) -> u64 {
    value.div_ceil(64) * 64
}

/// Evaluation result: Euler angles, angle rates per TDB day and rotation matrix.
pub type PckEvaluation = ([f64; 3], [f64; 3], [[f64; 3]; 3]);

/// PCK segment trailer parameters preserved for inspection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PckTrailer {
    /// PCK type 2 trailer: `INIT, INTLEN, RSIZE, N` (all doubles).
    Type2 {
        init_et: f64,
        interval_et: f64,
        rsize: u64,
        records: u64,
    },
    /// PCK type 20 trailer: `ASCALE, TSCALE, INITJD, INITFR, INTLEN, RSIZE, N`.
    Type20 {
        ascale: f64,
        tscale: f64,
        init_jd: f64,
        init_fr: f64,
        interval_days: f64,
        rsize: u64,
        records: u64,
    },
}

/// One canonical PCK segment (three Chebyshev angle polynomials per record).
#[derive(Clone, Debug, PartialEq)]
pub struct CanonicalSegment {
    /// Index in the DAF summary order.
    pub summary_index: usize,
    /// Segment name from the DAF name record (sanitized for display/metadata).
    pub name: String,
    /// NAIF frame class id from the DAF summary.
    pub frame_class_id: i32,
    /// NAIF base frame id from the DAF summary (must be 1 for MVP).
    pub base_frame_id: i32,
    /// Source PCK type (2 or 20).
    pub pck_type: i32,
    /// Segment start epoch (ET, TDB seconds past J2000).
    pub start_et: f64,
    /// Segment end epoch (ET).
    pub end_et: f64,
    /// Record interval in TDB seconds.
    pub interval_et: f64,
    /// Storage degree of the canonical angle polynomials.
    pub degree: u16,
    /// Storage degree of the source records (equal to `degree` for type 2,
    /// `degree - 1` for type 20).
    pub source_degree: u16,
    /// Number of records in the segment.
    pub record_count: u32,
    /// Coefficients: for each record `3 * (degree + 1)` values laid out as
    /// `[phi[0..=D], theta[0..=D], psi[0..=D]]`.
    pub records: Vec<f64>,
    /// Original trailer fields.
    pub trailer: PckTrailer,
}

impl CanonicalSegment {
    /// Number of coefficients per record.
    #[must_use]
    pub fn stride(&self) -> usize {
        3 * (usize::from(self.degree) + 1)
    }
}

/// Complete parsed raw PCK file.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedPck {
    /// DAF-level information (header, comments, summaries, names).
    pub daf: daf::DafInfo,
    /// Parsed canonical segments in summary order.
    pub segments: Vec<CanonicalSegment>,
}

/// Parses and validates all segments of a raw DAF/PCK file.
pub fn parse_pck(data: &[u8]) -> Result<ParsedPck, PckConvertError> {
    let daf = daf::parse(data)?;
    let mut segments = Vec::with_capacity(daf.summaries.len());
    for (index, summary) in daf.summaries.iter().enumerate() {
        if summary.base_frame_id != 1 {
            return Err(PckConvertError::UnsupportedBaseFrame {
                found: summary.base_frame_id,
            });
        }
        let segment = match summary.pck_type {
            2 => pck2::parse(data, daf.endian, summary, index)?,
            20 => pck20::parse(data, daf.endian, summary, index)?,
            found => return Err(PckConvertError::UnsupportedPckType { found }),
        };
        segments.push(segment);
    }
    check_time_overlaps(&segments)?;
    Ok(ParsedPck { daf, segments })
}

/// Sorts canonical segments by `(frame_class_id, start_et)` and validates
/// strict frame order and non-overlap of intervals within one frame class.
pub fn sort_and_validate_segments(
    segments: &mut [CanonicalSegment],
) -> Result<(), PckConvertError> {
    segments.sort_by(|left, right| {
        left.frame_class_id
            .cmp(&right.frame_class_id)
            .then_with(|| left.start_et.total_cmp(&right.start_et))
    });
    check_time_overlaps(segments)
}

/// Checks finite intervals and non-overlap of segments grouped by frame class
/// (independent of the input summary order).
pub fn check_time_overlaps(segments: &[CanonicalSegment]) -> Result<(), PckConvertError> {
    let mut by_class: BTreeMap<i32, Vec<(usize, f64, f64)>> = BTreeMap::new();
    for (index, segment) in segments.iter().enumerate() {
        if !segment.start_et.is_finite()
            || !segment.end_et.is_finite()
            || !segment.interval_et.is_finite()
            || segment.start_et >= segment.end_et
        {
            return Err(PckConvertError::InvalidSegment {
                segment: index,
                reason: "non-finite or inverted segment interval",
            });
        }
        by_class.entry(segment.frame_class_id).or_default().push((
            index,
            segment.start_et,
            segment.end_et,
        ));
    }
    for (class, intervals) in &mut by_class {
        intervals.sort_by(|left, right| left.1.total_cmp(&right.1));
        for pair in intervals.windows(2) {
            if let [
                (_, first_start, first_end),
                (second_index, second_start, second_end),
            ] = pair
            {
                if *first_end > *second_start || *second_start < *first_start {
                    let _ = second_end;
                    return Err(PckConvertError::OverlappingPckSegments {
                        frame_class_id: *class,
                    });
                }
                let _ = second_index;
            }
        }
    }
    Ok(())
}

/// Returns whether `actual` is within `ulps` binary64 units of `expected`.
pub(crate) fn approx_ulp(actual: f64, expected: f64, ulps: f64) -> bool {
    if !actual.is_finite() || !expected.is_finite() {
        return false;
    }
    let scale = actual.abs().max(expected.abs()).max(1.0);
    (actual - expected).abs() <= ulps * f64::EPSILON * scale
}

/// Evaluates a Chebyshev series and its derivative with respect to `u` via
/// simultaneous Clenshaw recursion.
///
/// Returns `(sum c_j T_j(u), d/du sum c_j T_j(u))`. An empty slice yields
/// `(0.0, 0.0)`.
#[must_use]
pub fn eval_chebyshev(coeffs: &[f64], u: f64) -> (f64, f64) {
    let Some(&c0) = coeffs.first() else {
        return (0.0, 0.0);
    };
    let mut b1 = 0.0_f64;
    let mut b2 = 0.0_f64;
    let mut d1 = 0.0_f64;
    let mut d2 = 0.0_f64;
    for index in (1..coeffs.len()).rev() {
        let Some(&cj) = coeffs.get(index) else {
            continue;
        };
        let b = cj + 2.0 * u * b1 - b2;
        let db = 2.0 * b1 + 2.0 * u * d1 - d2;
        b2 = b1;
        b1 = b;
        d2 = d1;
        d1 = db;
    }
    let value = c0 + u * b1 - b2;
    let derivative = b1 + u * d1 - d2;
    (value, derivative)
}

fn mul3(left: [[f64; 3]; 3], right: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = [[0.0_f64; 3]; 3];
    for row in 0..3 {
        for column in 0..3 {
            let mut sum = 0.0_f64;
            for k in 0..3 {
                sum += left[row][k] * right[k][column];
            }
            out[row][column] = sum;
        }
    }
    out
}

/// Builds `R = Rz(psi) * Rx(theta) * Rz(phi)` (NAIF PCK passive rotation,
/// base -> body-fixed).
#[must_use]
pub fn euler_to_matrix(phi: f64, theta: f64, psi: f64) -> [[f64; 3]; 3] {
    let (sp, cp) = phi.sin_cos();
    let (st, ct) = theta.sin_cos();
    let (ss, cs) = psi.sin_cos();
    let rz_phi = [[cp, sp, 0.0], [-sp, cp, 0.0], [0.0, 0.0, 1.0]];
    let rx_theta = [[1.0, 0.0, 0.0], [0.0, ct, st], [0.0, -st, ct]];
    let rz_psi = [[cs, ss, 0.0], [-ss, cs, 0.0], [0.0, 0.0, 1.0]];
    mul3(mul3(rz_psi, rx_theta), rz_phi)
}

/// Converts TDB seconds past J2000 to JD TDB.
#[must_use]
pub fn et_to_jd(et: f64) -> f64 {
    JD_J2000 + et / SECONDS_PER_DAY
}

/// Evaluates one canonical segment at `et`.
///
/// Returns `(angles, angle_rates_per_day, rotation_matrix)`. `et` must lie
/// within the half-open/closed segment coverage; `et == end_et` uses the last
/// record (matching the runtime contract).
pub fn evaluate_segment(
    segment: &CanonicalSegment,
    et: f64,
) -> Result<PckEvaluation, PckConvertError> {
    if !et.is_finite() || et < segment.start_et || et > segment.end_et || segment.record_count == 0
    {
        return Err(PckConvertError::InvalidSegment {
            segment: segment.summary_index,
            reason: "epoch is outside the segment coverage",
        });
    }
    let rel = (et - segment.start_et) / segment.interval_et;
    if !rel.is_finite() {
        return Err(PckConvertError::NonFiniteValue {
            where_: "segment relative epoch".to_string(),
        });
    }
    let floored = rel.floor();
    let record = if floored < 0.0 {
        0_u32
    } else if floored >= f64::from(segment.record_count) {
        segment.record_count - 1
    } else {
        floored as u32
    };
    let mid = segment.start_et + (f64::from(record) + 0.5) * segment.interval_et;
    let radius = segment.interval_et / 2.0;
    let mut u = (et - mid) / radius;
    if !u.is_finite() || u < -1.0 - 1e-12 || u > 1.0 + 1e-12 {
        return Err(PckConvertError::InvalidSegment {
            segment: segment.summary_index,
            reason: "epoch normalized argument is outside [-1, 1]",
        });
    }
    u = u.clamp(-1.0, 1.0);
    let degree_plus_one = usize::from(segment.degree) + 1;
    let stride = segment.stride();
    let record_offset =
        (record as usize)
            .checked_mul(stride)
            .ok_or(PckConvertError::SizeOverflow {
                segment: segment.summary_index,
            })?;
    let mut angles = [0.0_f64; 3];
    let mut rates_per_day = [0.0_f64; 3];
    for angle in 0..3 {
        let start = record_offset + angle * degree_plus_one;
        let end = start + degree_plus_one;
        let coeffs = segment
            .records
            .get(start..end)
            .ok_or(PckConvertError::InvalidSegment {
                segment: segment.summary_index,
                reason: "record coefficient slice is out of bounds",
            })?;
        let (value, derivative_du) = eval_chebyshev(coeffs, u);
        let rate_per_day = derivative_du * (2.0 / segment.interval_et) * SECONDS_PER_DAY;
        if !value.is_finite() || !rate_per_day.is_finite() {
            return Err(PckConvertError::NonFiniteValue {
                where_: "segment evaluation".to_string(),
            });
        }
        angles[angle] = value;
        rates_per_day[angle] = rate_per_day;
    }
    let matrix = euler_to_matrix(angles[0], angles[1], angles[2]);
    Ok((angles, rates_per_day, matrix))
}

const USAGE: &str = "\
usage: cargo xtask pck <command> [options]

commands:
  inspect <file.bpc> [--in FILE] [--tf FILE] [--body ID] [--json]
      print DAF header, comments, summaries, PCK trailer, degree/records,
      sample Euler angles/matrices and optional .tf frame names/aliases
  convert --in FILE.bpc [--raw FILE.bpc] --out FILE.octant [--body ID]
          [--tf FILE] [--source-manifest FILE]
      convert a DAF/PCK type 2 or 20 file into a v6 .octant container with
      an OCTAUX1 PCK bank (aux_kind=3, aux_schema=1); --in and --raw are
      aliases; --body may be omitted when --tf supplies FRAME_<class>_CENTER
  check --in FILE [--raw FILE] [--inspect]
      validate and print a v6 .octant PCK container, or validate a raw
      DAF/PCK .bpc file when the input starts with DAF/PCK
  -h, --help
      print this help
";

/// Entry point for `cargo xtask pck ...` (arguments exclude `pck`).
///
/// # Errors
///
/// Returns a human-readable message on invalid arguments or conversion errors.
pub fn run_cli(arguments: &[String]) -> Result<String, String> {
    let Some(command) = arguments.first().map(String::as_str) else {
        return Err(format!("missing pck command\n\n{USAGE}"));
    };
    match command {
        "-h" | "--help" | "help" => Ok(USAGE.to_string()),
        "inspect" => inspect::run_cli(&arguments[1..]),
        "convert" => convert::run_cli(&arguments[1..]),
        "check" => check::run_cli(&arguments[1..]),
        other => Err(format!("unknown pck command '{other}'\n\n{USAGE}")),
    }
}
