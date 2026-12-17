//! Safe, checked DAF/SPK summary and name record reader.
//!
//! Only the fixed 1024-byte record DAF layout with `ND = 2`, `NI = 6` is
//! accepted. Both little- and big-endian IEEE files are supported.

/// DAF byte order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Endian {
    /// Little-endian IEEE doubles/integers.
    Little,
    /// Big-endian IEEE doubles/integers.
    Big,
}

impl Endian {
    /// Reads an `i32` at `offset`.
    pub fn read_i32(self, bytes: &[u8], offset: usize) -> Result<i32, String> {
        let raw = slice::<4>(bytes, offset)?;
        Ok(match self {
            Self::Little => i32::from_le_bytes(raw),
            Self::Big => i32::from_be_bytes(raw),
        })
    }

    /// Reads an `f64` at `offset`.
    pub fn read_f64(self, bytes: &[u8], offset: usize) -> Result<f64, String> {
        let raw = slice::<8>(bytes, offset)?;
        Ok(match self {
            Self::Little => f64::from_le_bytes(raw),
            Self::Big => f64::from_be_bytes(raw),
        })
    }
}

fn slice<const N: usize>(bytes: &[u8], offset: usize) -> Result<[u8; N], String> {
    let end = offset.checked_add(N).ok_or("offset overflow")?;
    let part = bytes.get(offset..end).ok_or("truncated DAF/SPK file")?;
    part.try_into()
        .map_err(|_| "truncated DAF/SPK record".to_string())
}

fn integral_u64(value: f64, label: &str) -> Result<u64, String> {
    if !value.is_finite() || value < 0.0 || value.fract() != 0.0 || value > 9_007_199_254_740_992.0
    {
        return Err(format!(
            "DAF {label} is not a non-negative integer: {value}"
        ));
    }
    Ok(value as u64)
}

/// One DAF array summary (SPK segment descriptor).
#[derive(Clone, Debug)]
pub struct SegmentSummary {
    /// NAIF target id.
    pub target: i32,
    /// NAIF center id.
    pub center: i32,
    /// NAIF frame id.
    pub frame: i32,
    /// SPK data type.
    pub spk_type: i32,
    /// Summary start epoch (TDB seconds past J2000).
    pub start_sec: f64,
    /// Summary end epoch (TDB seconds past J2000).
    pub end_sec: f64,
    /// First word (1-based) of the segment in the DAF file.
    pub start_word: u64,
    /// Last word (1-based, inclusive) of the segment.
    pub end_word: u64,
    /// Segment name from the corresponding name record (may be empty).
    pub name: String,
}

/// Parsed DAF/SPK file-level information and summaries.
#[derive(Clone, Debug)]
pub struct DafInfo {
    /// Detected byte order.
    pub endian: Endian,
    /// First summary record number (1-based).
    pub fward: i32,
    /// Last summary record number (1-based).
    pub bward: i32,
    /// First free word.
    pub free_word: i32,
    /// Parsed summaries in file order.
    pub summaries: Vec<SegmentSummary>,
}

/// Detects the byte order and parses all summaries and names.
pub fn parse(data: &[u8]) -> Result<DafInfo, String> {
    if data.len() < 1024 {
        return Err("SPK file is shorter than the 1024-byte DAF file record".to_string());
    }
    if data.len() % 1024 != 0 {
        return Err(format!(
            "SPK file length {} is not a multiple of the 1024-byte DAF record",
            data.len()
        ));
    }
    if !data.starts_with(b"DAF/SPK") {
        return Err("not a binary DAF/SPK file (bad identification word)".to_string());
    }
    let little =
        Endian::Little.read_i32(data, 8) == Ok(2) && Endian::Little.read_i32(data, 12) == Ok(6);
    let big = Endian::Big.read_i32(data, 8) == Ok(2) && Endian::Big.read_i32(data, 12) == Ok(6);
    let format = data
        .get(88..96)
        .map(|raw| {
            String::from_utf8_lossy(raw)
                .trim_matches(|c: char| c == '\0' || c == ' ')
                .to_string()
        })
        .unwrap_or_default();
    let endian = match (little, big) {
        (true, false) => Endian::Little,
        (false, true) => Endian::Big,
        (true, true) => match format.as_str() {
            "LTL-IEEE" => Endian::Little,
            "BIG-IEEE" => Endian::Big,
            _ => return Err("ambiguous DAF byte order (ND=2, NI=6 in both orders)".to_string()),
        },
        (false, false) => {
            return Err("unsupported DAF summary format (expected ND=2, NI=6)".to_string());
        }
    };
    let fward = endian.read_i32(data, 76)?;
    let bward = endian.read_i32(data, 80)?;
    let free_word = endian.read_i32(data, 84)?;
    if fward <= 0 || bward <= 0 {
        return Err("SPK file has no summary records (fward/bward is zero)".to_string());
    }
    let total_records = data.len() / 1024;
    let total_words = u64::try_from(data.len() / 8).map_err(|_| "file too large")?;
    let nd = endian.read_i32(data, 8)?;
    let ni = endian.read_i32(data, 12)?;
    let summary_doubles = nd + (ni + 1) / 2;
    if summary_doubles != 5 {
        return Err("unsupported DAF summary size".to_string());
    }
    let name_len = (summary_doubles * 8) as usize;

    let mut summaries = Vec::new();
    let mut current = fward;
    let mut steps = 0_usize;
    let mut seen_records = Vec::new();
    loop {
        steps += 1;
        if steps > total_records {
            return Err("summary-record linked list contains a cycle".to_string());
        }
        if current <= 0 {
            return Err(format!("invalid summary record number {current}"));
        }
        let record = usize::try_from(current - 1).map_err(|_| "summary record overflow")?;
        if record >= total_records {
            return Err(format!("summary record {current} is outside the file"));
        }
        if seen_records.contains(&current) {
            return Err("summary-record linked list contains a cycle".to_string());
        }
        seen_records.push(current);
        let base = record
            .checked_mul(1024)
            .ok_or("summary record offset overflow")?;
        let next = integral_u64(endian.read_f64(data, base)?, "summary next pointer")?;
        let _prev = integral_u64(endian.read_f64(data, base + 8)?, "summary previous pointer")?;
        let nsum = integral_u64(endian.read_f64(data, base + 16)?, "summary count")?;
        if nsum > 25 {
            return Err(format!(
                "summary record {current} declares {nsum} summaries (max 25)"
            ));
        }
        let nsum = usize::try_from(nsum).map_err(|_| "summary count overflow")?;
        // Name record immediately follows the summary record.
        let name_base = (record + 1)
            .checked_mul(1024)
            .ok_or("name record offset overflow")?;
        let name_available = name_base
            .checked_add(
                nsum.checked_mul(name_len)
                    .ok_or("name record size overflow")?,
            )
            .is_some_and(|end| end <= data.len());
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
            let spk_type = endian.read_i32(data, offset + 28)?;
            let start_addr = endian.read_i32(data, offset + 32)?;
            let end_addr = endian.read_i32(data, offset + 36)?;
            if !start.is_finite() || !end.is_finite() || start > end {
                return Err(format!(
                    "summary {index} in record {current} has an invalid time interval"
                ));
            }
            if target == center {
                return Err(format!(
                    "summary {index} in record {current} has target == center ({target})"
                ));
            }
            if start_addr < 1 || end_addr < start_addr {
                return Err(format!(
                    "SPK segment {target}<-{center} has invalid word range {start_addr}..={end_addr}"
                ));
            }
            let end_word = u64::try_from(end_addr).map_err(|_| "segment address overflow")?;
            if end_word > total_words {
                return Err(format!(
                    "SPK segment {target}<-{center} ends at word {end_addr}, past the {total_words}-word file"
                ));
            }
            let name = if name_available {
                let at = name_base + index * name_len;
                let raw = &data[at..at + name_len];
                String::from_utf8_lossy(raw)
                    .trim_end_matches(['\0', ' '])
                    .to_string()
            } else {
                String::new()
            };
            summaries.push(SegmentSummary {
                target,
                center,
                frame,
                spk_type,
                start_sec: start,
                end_sec: end,
                start_word: u64::try_from(start_addr - 1).map_err(|_| "address overflow")?,
                end_word: end_word - 1,
                name,
            });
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
    if summaries.is_empty() {
        return Err("SPK file contains no segments".to_string());
    }
    Ok(DafInfo {
        endian,
        fward,
        bward,
        free_word,
        summaries,
    })
}
