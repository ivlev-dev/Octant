//! Safe, dependency-free DAF/SPK reader for SPK data types 2 and 3.
//!
//! The reader understands little- and big-endian `DAF/SPK` files with the
//! standard SPK summary format (`ND = 2`, `NI = 6`, 1024-byte records) and
//! converts the Chebyshev segments used by the JPL DE ephemerides into an
//! in-memory representation. It never uses `unsafe`, performs checked
//! arithmetic on every offset and rejects truncated, inconsistent or
//! non-finite input with a descriptive error.
//!
//! SPK type 2 stores position Chebyshev coefficients only; velocity is the
//! analytic derivative of the position polynomial. Type 3 additionally stores
//! velocity coefficients. A type-2/type-3 record is laid out as
//! `[MID, RADIUS, X coefficients, Y coefficients, Z coefficients, (VX, VY, VZ)]`
//! with `RSIZE` double words per record and a four-word directory
//! `[INIT, INTLEN, RSIZE, N]` at the end of the segment.

/// One Chebyshev record of an SPK segment.
#[derive(Clone, Debug, PartialEq)]
pub struct SpkRecord {
    /// Midpoint of the record interval, TDB seconds past J2000.
    pub midpoint: f64,
    /// Half-width of the record interval in TDB seconds.
    pub radius: f64,
    /// Position coefficients per component: `[x, y, z]`, in km.
    pub position: [Vec<f64>; 3],
    /// Stored velocity coefficients per component (`[vx, vy, vz]`, km/s), or
    /// `None` when the segment is type 2 and velocity is derived.
    pub velocity: Option<[Vec<f64>; 3]>,
}

impl SpkRecord {
    /// Start of the record interval in TDB seconds past J2000.
    #[must_use]
    pub fn start_seconds(&self) -> f64 {
        self.midpoint - self.radius
    }

    /// End of the record interval in TDB seconds past J2000.
    #[must_use]
    pub fn end_seconds(&self) -> f64 {
        self.midpoint + self.radius
    }
}

/// One SPK segment with its summaries expanded into records.
#[derive(Clone, Debug)]
pub struct SpkSegment {
    /// NAIF target identifier.
    pub target: i32,
    /// NAIF centre identifier.
    pub center: i32,
    /// Chebyshev records in ascending time order.
    pub records: Vec<SpkRecord>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Endian {
    Little,
    Big,
}

impl Endian {
    fn read_i32(self, bytes: &[u8], offset: usize) -> Result<i32, String> {
        let raw: [u8; 4] = bytes
            .get(offset..offset.checked_add(4).ok_or("offset overflow")?)
            .ok_or("truncated SPK file")?
            .try_into()
            .map_err(|_| "truncated SPK file")?;
        Ok(match self {
            Self::Little => i32::from_le_bytes(raw),
            Self::Big => i32::from_be_bytes(raw),
        })
    }

    fn read_f64(self, bytes: &[u8], offset: usize) -> Result<f64, String> {
        let raw: [u8; 8] = bytes
            .get(offset..offset.checked_add(8).ok_or("offset overflow")?)
            .ok_or("truncated SPK file")?
            .try_into()
            .map_err(|_| "truncated SPK file")?;
        Ok(match self {
            Self::Little => f64::from_le_bytes(raw),
            Self::Big => f64::from_be_bytes(raw),
        })
    }
}

fn detect_endian(data: &[u8]) -> Result<Endian, String> {
    if data.len() < 1024 {
        return Err("SPK file is shorter than the 1024-byte DAF file record".to_string());
    }
    if !data.starts_with(b"DAF/SPK") {
        return Err("not a binary DAF/SPK file (bad identification word)".to_string());
    }
    let plausible = |endian: Endian| -> bool {
        endian.read_i32(data, 8) == Ok(2) && endian.read_i32(data, 12) == Ok(6)
    };
    let little = plausible(Endian::Little);
    let big = plausible(Endian::Big);
    let format = data
        .get(88..96)
        .map(|raw| {
            String::from_utf8_lossy(raw)
                .trim_matches(|c: char| c == '\0' || c == ' ')
                .to_string()
        })
        .unwrap_or_default();
    match (little, big) {
        (true, false) => Ok(Endian::Little),
        (false, true) => Ok(Endian::Big),
        (true, true) => match format.as_str() {
            "LTL-IEEE" => Ok(Endian::Little),
            "BIG-IEEE" => Ok(Endian::Big),
            _ => Err("ambiguous DAF byte order (ND=2, NI=6 in both orders)".to_string()),
        },
        (false, false) => Err("unsupported DAF summary format (expected ND=2, NI=6)".to_string()),
    }
}

fn integral_u64(value: f64, label: &str) -> Result<u64, String> {
    if !value.is_finite() || value < 0.0 || value.fract() != 0.0 || value > 9_007_199_254_740_992.0
    {
        return Err(format!(
            "SPK {label} is not a non-negative integer: {value}"
        ));
    }
    Ok(value as u64)
}

/// Parses a binary DAF/SPK file and returns its type-2/type-3 segments.
///
/// # Errors
///
/// Returns a human-readable message for unsupported DAF summary formats,
/// byte-order ambiguity, truncated or overlapping segments, unsupported SPK
/// data types/frames, invalid directories and non-finite coefficients.
pub fn parse(data: &[u8]) -> Result<Vec<SpkSegment>, String> {
    if data.len() % 1024 != 0 {
        return Err(format!(
            "SPK file length {} is not a multiple of the 1024-byte DAF record",
            data.len()
        ));
    }
    let endian = detect_endian(data)?;
    let total_records = data.len() / 1024;
    let fward = endian.read_i32(data, 76)?;
    let bward = endian.read_i32(data, 80)?;
    if fward <= 0 || bward <= 0 {
        return Err("SPK file has no summary records (fward/bward is zero)".to_string());
    }
    let total_words = u64::try_from(data.len() / 8).map_err(|_| "file too large")?;

    let mut segments = Vec::new();
    let mut current = fward;
    let mut steps = 0_usize;
    let mut seen_any = false;
    loop {
        steps += 1;
        if steps > total_records {
            return Err("summary-record linked list contains a cycle".to_string());
        }
        let record = usize::try_from(current - 1).map_err(|_| "summary record index overflow")?;
        if record >= total_records {
            return Err(format!("summary record {current} is outside the file"));
        }
        let base = record
            .checked_mul(1024)
            .ok_or("summary record offset overflow")?;
        let next_raw = endian.read_f64(data, base)?;
        let prev_raw = endian.read_f64(data, base + 8)?;
        let nsum_raw = endian.read_f64(data, base + 16)?;
        let next = integral_u64(next_raw, "summary next pointer")?;
        let _prev = integral_u64(prev_raw, "summary previous pointer")?;
        let nsum = integral_u64(nsum_raw, "summary count")?;
        // Each summary occupies five double words; 125 words remain after the
        // three control words in a 1024-byte (128-word) record.
        if nsum > 25 {
            return Err(format!(
                "summary record {current} declares {nsum} summaries (max 25)"
            ));
        }
        let nsum = usize::try_from(nsum).map_err(|_| "summary count overflow")?;
        if nsum > 0 {
            seen_any = true;
        }
        for index in 0..nsum {
            let offset = base
                .checked_add(24)
                .and_then(|value| value.checked_add(index.checked_mul(40)?))
                .ok_or("summary offset overflow")?;
            let start = endian.read_f64(data, offset)?;
            let end = endian.read_f64(data, offset + 8)?;
            let target = endian.read_i32(data, offset + 16)?;
            let center = endian.read_i32(data, offset + 20)?;
            let frame = endian.read_i32(data, offset + 24)?;
            let data_type = endian.read_i32(data, offset + 28)?;
            let start_addr = endian.read_i32(data, offset + 32)?;
            let end_addr = endian.read_i32(data, offset + 36)?;
            if !start.is_finite() || !end.is_finite() || start > end {
                return Err(format!(
                    "summary {index} in record {current} has an invalid time interval"
                ));
            }
            if target <= 0 || center < 0 || target == center {
                return Err(format!(
                    "summary {index} has invalid target/center {target}/{center}"
                ));
            }
            if frame != 1 {
                return Err(format!(
                    "SPK segment {target}<-{center} uses frame {frame}; only frame 1 (J2000/ICRF) is supported"
                ));
            }
            if data_type != 2 && data_type != 3 {
                return Err(format!(
                    "SPK segment {target}<-{center} uses data type {data_type}; only types 2 and 3 are supported"
                ));
            }
            if start_addr < 1 || end_addr < start_addr {
                return Err(format!(
                    "SPK segment {target}<-{center} has invalid word range {start_addr}..={end_addr}"
                ));
            }
            let segment = parse_segment(
                data,
                endian,
                total_words,
                target,
                center,
                data_type,
                start,
                end,
                start_addr,
                end_addr,
            )?;
            segments.push(segment);
        }
        if next == 0 {
            break;
        }
        if next > u64::try_from(total_records).unwrap_or(u64::MAX) {
            return Err(format!("next summary record {next} is outside the file"));
        }
        let next_i32 = i32::try_from(next).map_err(|_| "summary record pointer overflow")?;
        if next_i32 == current {
            return Err("summary-record linked list points to itself".to_string());
        }
        current = next_i32;
    }
    if !seen_any {
        return Err("SPK file contains no segments".to_string());
    }
    Ok(segments)
}

#[allow(clippy::too_many_arguments)]
fn parse_segment(
    data: &[u8],
    endian: Endian,
    total_words: u64,
    target: i32,
    center: i32,
    data_type: i32,
    summary_start: f64,
    summary_end: f64,
    start_addr: i32,
    end_addr: i32,
) -> Result<SpkSegment, String> {
    let start_word = u64::try_from(start_addr - 1).map_err(|_| "segment address overflow")?;
    let end_word = u64::try_from(end_addr).map_err(|_| "segment address overflow")?;
    if end_word > total_words {
        return Err(format!(
            "SPK segment {target}<-{center} ends at word {end_addr}, past the {total_words}-word file"
        ));
    }
    let segment_words = end_word
        .checked_sub(start_word)
        .ok_or("segment address underflow")?;
    if segment_words < 4 {
        return Err(format!(
            "SPK segment {target}<-{center} is too short for a directory"
        ));
    }
    let directory_bytes = usize::try_from(end_word - 4)
        .ok()
        .and_then(|word| word.checked_mul(8))
        .ok_or("directory offset overflow")?;
    let init = endian.read_f64(data, directory_bytes)?;
    let intlen = endian.read_f64(data, directory_bytes + 8)?;
    let rsize_raw = endian.read_f64(data, directory_bytes + 16)?;
    let records_raw = endian.read_f64(data, directory_bytes + 24)?;
    if !init.is_finite() || !intlen.is_finite() || intlen <= 0.0 {
        return Err(format!(
            "SPK segment {target}<-{center} has an invalid directory (INIT/INTLEN)"
        ));
    }
    let rsize = usize::try_from(integral_u64(rsize_raw, "RSIZE")?).map_err(|_| "RSIZE overflow")?;
    let record_count = usize::try_from(integral_u64(records_raw, "record count")?)
        .map_err(|_| "record count overflow")?;
    if rsize <= 2 || record_count == 0 {
        return Err(format!(
            "SPK segment {target}<-{center} has an invalid RSIZE/record count ({rsize}, {record_count})"
        ));
    }
    let expected_words = 4_u64
        .checked_add(
            u64::try_from(record_count)
                .ok()
                .and_then(|count| count.checked_mul(u64::try_from(rsize).ok()?))
                .ok_or("segment size overflow")?,
        )
        .ok_or("segment size overflow")?;
    if segment_words != expected_words {
        return Err(format!(
            "SPK segment {target}<-{center} spans {segment_words} words, directory implies {expected_words}"
        ));
    }
    let sets = match data_type {
        2 => 3_usize,
        3 => 6_usize,
        _ => return Err("unsupported SPK data type".to_string()),
    };
    let coefficient_words = rsize - 2;
    if coefficient_words % sets != 0 {
        return Err(format!(
            "SPK segment {target}<-{center}: RSIZE {rsize} is inconsistent with data type {data_type}"
        ));
    }
    let coefficients = coefficient_words / sets;
    if coefficients == 0 || coefficients > 64 {
        return Err(format!(
            "SPK segment {target}<-{center}: {coefficients} coefficients per component is outside 1..=64"
        ));
    }
    let records_bytes = usize::try_from(start_word)
        .ok()
        .and_then(|word| word.checked_mul(8))
        .ok_or("record offset overflow")?;
    let record_bytes = rsize.checked_mul(8).ok_or("record size overflow")?;
    let half = intlen * 0.5;
    let tolerance = intlen * 1e-6 + 1e-6;
    let mut records = Vec::with_capacity(record_count);
    let mut previous_end: Option<f64> = None;
    for index in 0..record_count {
        let base = records_bytes
            .checked_add(
                index
                    .checked_mul(record_bytes)
                    .ok_or("record offset overflow")?,
            )
            .ok_or("record offset overflow")?;
        let midpoint = endian.read_f64(data, base)?;
        let radius = endian.read_f64(data, base + 8)?;
        if !midpoint.is_finite() || !radius.is_finite() || radius <= 0.0 {
            return Err(format!(
                "SPK segment {target}<-{center}: record {index} has invalid midpoint/radius"
            ));
        }
        let start = midpoint - radius;
        let end = midpoint + radius;
        if !start.is_finite() || !end.is_finite() || start >= end {
            return Err(format!(
                "SPK segment {target}<-{center}: record {index} has an invalid interval"
            ));
        }
        if let Some(previous) = previous_end {
            if start < previous {
                return Err(format!(
                    "SPK segment {target}<-{center}: record {index} overlaps or precedes its predecessor"
                ));
            }
        }
        previous_end = Some(end);
        let expected_midpoint = init + intlen * (index as f64 + 0.5);
        if (midpoint - expected_midpoint).abs() > tolerance || (radius - half).abs() > tolerance {
            return Err(format!(
                "SPK segment {target}<-{center}: record {index} disagrees with the segment directory"
            ));
        }
        if start < summary_start - 1.0 || end > summary_end + 1.0 {
            return Err(format!(
                "SPK segment {target}<-{center}: record {index} lies outside the summary interval"
            ));
        }
        let mut coefficient_sets = Vec::with_capacity(coefficients);
        for set in 0..sets {
            let mut values = Vec::with_capacity(coefficients);
            for k in 0..coefficients {
                let offset = base
                    .checked_add(16)
                    .and_then(|value| value.checked_add((set * coefficients + k).checked_mul(8)?))
                    .ok_or("coefficient offset overflow")?;
                let value = endian.read_f64(data, offset)?;
                if !value.is_finite() {
                    return Err(format!(
                        "SPK segment {target}<-{center}: record {index} contains a non-finite coefficient"
                    ));
                }
                values.push(value);
            }
            coefficient_sets.push(values);
        }
        let mut position_iter = coefficient_sets.into_iter();
        let position = [
            position_iter.next().ok_or("missing X coefficients")?,
            position_iter.next().ok_or("missing Y coefficients")?,
            position_iter.next().ok_or("missing Z coefficients")?,
        ];
        let velocity = if sets == 6 {
            Some([
                position_iter.next().ok_or("missing VX coefficients")?,
                position_iter.next().ok_or("missing VY coefficients")?,
                position_iter.next().ok_or("missing VZ coefficients")?,
            ])
        } else {
            None
        };
        records.push(SpkRecord {
            midpoint,
            radius,
            position,
            velocity,
        });
    }
    let _ = (summary_start, summary_end);
    Ok(SpkSegment {
        target,
        center,
        records,
    })
}
