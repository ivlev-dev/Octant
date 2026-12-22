//! Safe, checked DAF/PCK summary and name record reader.
//!
//! PCK files use `ND = 2`, `NI = 5` and 40-byte summaries (different fields
//! from SPK). Both little- and big-endian IEEE files are supported.

use crate::pck::error::PckConvertError;

/// Fixed DAF record length.
pub const DAF_RECORD_LEN: usize = 1024;
/// PCK DAF double-precision word count.
pub const PCK_ND: i32 = 2;
/// PCK DAF integer word count.
pub const PCK_NI: i32 = 5;
/// Size of one PCK summary entry in bytes (`8 * (ND + (NI + 1) / 2)`).
pub const SUMMARY_LEN: usize = 40;
/// Maximum summaries in one summary record.
pub const MAX_SUMMARIES_PER_RECORD: usize = 25;
/// Maximum comment text retained (1 MiB).
pub const MAX_COMMENT_BYTES: usize = 1024 * 1024;

/// DAF byte order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Endian {
    /// Little-endian IEEE doubles/integers (`LTL-IEEE`).
    Little,
    /// Big-endian IEEE doubles/integers (`BIG-IEEE`).
    Big,
}

impl Endian {
    /// Reads an `i32` at `offset`.
    #[must_use]
    pub fn read_i32(self, bytes: &[u8], offset: usize) -> Option<i32> {
        let raw = read_array::<4>(bytes, offset)?;
        Some(match self {
            Self::Little => i32::from_le_bytes(raw),
            Self::Big => i32::from_be_bytes(raw),
        })
    }

    /// Reads an `f64` at `offset`.
    #[must_use]
    pub fn read_f64(self, bytes: &[u8], offset: usize) -> Option<f64> {
        let raw = read_array::<8>(bytes, offset)?;
        Some(match self {
            Self::Little => f64::from_le_bytes(raw),
            Self::Big => f64::from_be_bytes(raw),
        })
    }

    /// Human-readable byte order name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Little => "little-endian (LTL-IEEE)",
            Self::Big => "big-endian (BIG-IEEE)",
        }
    }
}

fn read_array<const N: usize>(bytes: &[u8], offset: usize) -> Option<[u8; N]> {
    let end = offset.checked_add(N)?;
    let slice = bytes.get(offset..end)?;
    slice.try_into().ok()
}

/// Converts a DAF double-encoded non-negative integer.
#[must_use]
pub(crate) fn integral_u64(value: f64) -> Option<u64> {
    if !value.is_finite() || value < 0.0 || value.fract() != 0.0 || value > 9_007_199_254_740_992.0
    {
        return None;
    }
    Some(value as u64)
}

fn clean_ascii(raw: &[u8], max_len: usize) -> String {
    let mut out = String::new();
    for &byte in raw.iter().take(max_len) {
        let ch = match byte {
            b'\n' | b'\r' => '\n',
            b'\t' => ' ',
            0x20..=0x7e => char::from(byte),
            _ => ' ',
        };
        out.push(ch);
    }
    out.trim().to_string()
}

fn clean_name(raw: &[u8]) -> String {
    let mut out = String::new();
    for &byte in raw {
        match byte {
            0x21..=0x7e => out.push(char::from(byte)),
            _ => out.push(' '),
        }
    }
    out.trim_end_matches([' ', '\0']).trim().to_string()
}

/// One DAF array summary (PCK segment descriptor).
#[derive(Clone, Debug, PartialEq)]
pub struct SegmentSummary {
    /// Segment start epoch (TDB seconds past J2000).
    pub start_et: f64,
    /// Segment end epoch (TDB seconds past J2000).
    pub end_et: f64,
    /// NAIF frame class id.
    pub frame_class_id: i32,
    /// NAIF base frame id.
    pub base_frame_id: i32,
    /// PCK segment type (2 or 20 are supported by the converter).
    pub pck_type: i32,
    /// First word (1-based, 8-byte double word) of the segment.
    pub start_word: u64,
    /// Last word (1-based, inclusive) of the segment.
    pub end_word: u64,
    /// Segment name from the DAF name record (sanitized).
    pub name: String,
}

impl SegmentSummary {
    /// Byte range `[start, end)` of the segment data in the file.
    pub fn byte_range(&self) -> Result<(usize, usize), PckConvertError> {
        let start_word = self
            .start_word
            .checked_sub(1)
            .ok_or(PckConvertError::Truncated)?;
        let start = start_word
            .checked_mul(8)
            .and_then(|value| usize::try_from(value).ok())
            .ok_or(PckConvertError::Truncated)?;
        let end_word = self
            .end_word
            .checked_add(1)
            .ok_or(PckConvertError::Truncated)?;
        let end = end_word
            .checked_mul(8)
            .and_then(|value| usize::try_from(value).ok())
            .ok_or(PckConvertError::Truncated)?;
        if start >= end {
            return Err(PckConvertError::Truncated);
        }
        Ok((start, end))
    }

    /// Number of double words in the segment.
    pub fn word_count(&self) -> Result<u64, PckConvertError> {
        self.end_word
            .checked_sub(self.start_word)
            .and_then(|value| value.checked_add(1))
            .ok_or(PckConvertError::Truncated)
    }
}

/// Parsed DAF/PCK file-level information and summaries.
#[derive(Clone, Debug, PartialEq)]
pub struct DafInfo {
    /// Detected byte order.
    pub endian: Endian,
    /// `ND` from the file record (2).
    pub nd: i32,
    /// `NI` from the file record (5).
    pub ni: i32,
    /// First summary record number (1-based).
    pub fward: i32,
    /// Last summary record number (1-based).
    pub bward: i32,
    /// First free word (1-based double word) from the file record.
    pub free_word: i32,
    /// Internal file name (`LOCIFN`), sanitized for display.
    pub locifn: String,
    /// `LOCFMT` string (e.g. `LTL-IEEE`).
    pub locfmt: String,
    /// Cleaned comment text from records `2..=FWARD-1`.
    pub comments: String,
    /// Parsed summaries in linked-list order.
    pub summaries: Vec<SegmentSummary>,
}

fn read_string(raw: &[u8]) -> String {
    let mut out = String::new();
    for &byte in raw {
        if byte == 0 {
            break;
        }
        if (0x20..=0x7e).contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push(' ');
        }
    }
    out.trim().to_string()
}

/// Parses the DAF/PCK file record, summary linked list, names and comments.
pub fn parse(data: &[u8]) -> Result<DafInfo, PckConvertError> {
    if data.len() < DAF_RECORD_LEN {
        return Err(PckConvertError::InvalidFileLength { len: data.len() });
    }
    if data.len() % DAF_RECORD_LEN != 0 {
        return Err(PckConvertError::InvalidFileLength { len: data.len() });
    }
    if data.get(0..8) != Some(b"DAF/PCK ".as_slice()) {
        return Err(PckConvertError::BadMagic);
    }
    let little_nd = Endian::Little.read_i32(data, 8).unwrap_or(0);
    let little_ni = Endian::Little.read_i32(data, 12).unwrap_or(0);
    let big_nd = Endian::Big.read_i32(data, 8).unwrap_or(0);
    let big_ni = Endian::Big.read_i32(data, 12).unwrap_or(0);
    let little_ok = little_nd == PCK_ND && little_ni == PCK_NI;
    let big_ok = big_nd == PCK_ND && big_ni == PCK_NI;
    let locfmt = data.get(88..96).map(read_string).unwrap_or_default();
    let endian = match (little_ok, big_ok) {
        (true, false) => Endian::Little,
        (false, true) => Endian::Big,
        (true, true) => match locfmt.as_str() {
            "LTL-IEEE" => Endian::Little,
            "BIG-IEEE" => Endian::Big,
            _ => return Err(PckConvertError::BadEndianness),
        },
        (false, false) => {
            return Err(PckConvertError::UnsupportedSummaryFormat {
                nd: little_nd,
                ni: little_ni,
            });
        }
    };
    match locfmt.as_str() {
        "LTL-IEEE" if endian != Endian::Little => return Err(PckConvertError::BadEndianness),
        "BIG-IEEE" if endian != Endian::Big => return Err(PckConvertError::BadEndianness),
        "LTL-IEEE" | "BIG-IEEE" => {}
        _ => return Err(PckConvertError::BadEndianness),
    }

    let nd = endian.read_i32(data, 8).ok_or(PckConvertError::Truncated)?;
    let ni = endian
        .read_i32(data, 12)
        .ok_or(PckConvertError::Truncated)?;
    let locifn = data.get(16..76).map(read_string).unwrap_or_default();
    let fward = endian
        .read_i32(data, 76)
        .ok_or(PckConvertError::Truncated)?;
    let bward = endian
        .read_i32(data, 80)
        .ok_or(PckConvertError::Truncated)?;
    let free_word = endian
        .read_i32(data, 84)
        .ok_or(PckConvertError::Truncated)?;
    let total_records = data.len() / DAF_RECORD_LEN;
    let total_words = u64::try_from(data.len() / 8).map_err(|_| PckConvertError::Truncated)?;
    let total_records_i32 = i32::try_from(total_records).map_err(|_| PckConvertError::Truncated)?;
    if fward <= 0 || fward > total_records_i32 {
        return Err(PckConvertError::SummaryOutOfRange { record: fward });
    }
    if bward <= 0 || bward > total_records_i32 {
        return Err(PckConvertError::SummaryOutOfRange { record: bward });
    }
    if free_word <= 0 || u64::try_from(free_word).is_err() || free_word as u64 > total_words + 1 {
        return Err(PckConvertError::BadSummary {
            segment: 0,
            reason: "DAF FREE word is outside the file",
        });
    }

    let summary_doubles = nd + (ni + 1) / 2;
    if summary_doubles != 5 {
        return Err(PckConvertError::UnsupportedSummaryFormat { nd, ni });
    }
    let name_len = usize::try_from(summary_doubles * 8).map_err(|_| PckConvertError::Truncated)?;
    if name_len != SUMMARY_LEN {
        return Err(PckConvertError::UnsupportedSummaryFormat { nd, ni });
    }

    let mut summaries: Vec<SegmentSummary> = Vec::new();
    let mut occupied_records: Vec<usize> = vec![0];
    let mut current = fward;
    let mut steps = 0_usize;
    let mut seen_records: Vec<i32> = Vec::new();
    loop {
        steps += 1;
        if steps > total_records {
            return Err(PckConvertError::SummaryCycle);
        }
        if current <= 0 || current > total_records_i32 {
            return Err(PckConvertError::SummaryOutOfRange { record: current });
        }
        if seen_records.contains(&current) {
            return Err(PckConvertError::SummaryCycle);
        }
        seen_records.push(current);
        let record = usize::try_from(current - 1).map_err(|_| PckConvertError::Truncated)?;
        let base = record
            .checked_mul(DAF_RECORD_LEN)
            .ok_or(PckConvertError::Truncated)?;
        occupied_records.push(record);
        let next_raw = endian
            .read_f64(data, base)
            .ok_or(PckConvertError::Truncated)?;
        let prev_raw = endian
            .read_f64(data, base + 8)
            .ok_or(PckConvertError::Truncated)?;
        let nsum_raw = endian
            .read_f64(data, base + 16)
            .ok_or(PckConvertError::Truncated)?;
        let next = integral_u64(next_raw).ok_or(PckConvertError::BadSummary {
            segment: summaries.len(),
            reason: "summary NEXT pointer is not an integer",
        })?;
        let _prev = integral_u64(prev_raw).ok_or(PckConvertError::BadSummary {
            segment: summaries.len(),
            reason: "summary PREV pointer is not an integer",
        })?;
        let nsum = integral_u64(nsum_raw).ok_or(PckConvertError::BadSummary {
            segment: summaries.len(),
            reason: "summary NSUM is not an integer",
        })?;
        let nsum_usize = usize::try_from(nsum).map_err(|_| PckConvertError::Truncated)?;
        if nsum_usize > MAX_SUMMARIES_PER_RECORD {
            return Err(PckConvertError::BadSummary {
                segment: summaries.len(),
                reason: "summary record declares more than 25 summaries",
            });
        }
        // Name record immediately follows the summary record.
        let name_record = record.checked_add(1).ok_or(PckConvertError::Truncated)?;
        if name_record >= total_records {
            return Err(PckConvertError::SummaryOutOfRange { record: current });
        }
        occupied_records.push(name_record);
        let name_base = name_record
            .checked_mul(DAF_RECORD_LEN)
            .ok_or(PckConvertError::Truncated)?;
        let name_total = nsum_usize
            .checked_mul(name_len)
            .ok_or(PckConvertError::Truncated)?;
        let name_end = name_base
            .checked_add(name_total)
            .ok_or(PckConvertError::Truncated)?;
        if (name_total != 0 && name_end > data.len()) || name_base >= data.len() {
            return Err(PckConvertError::Truncated);
        }
        for index in 0..nsum_usize {
            let offset = base
                .checked_add(24)
                .and_then(|value| value.checked_add(index.checked_mul(SUMMARY_LEN)?))
                .ok_or(PckConvertError::Truncated)?;
            let end_offset = offset
                .checked_add(SUMMARY_LEN)
                .ok_or(PckConvertError::Truncated)?;
            if end_offset > base + DAF_RECORD_LEN {
                return Err(PckConvertError::BadSummary {
                    segment: summaries.len(),
                    reason: "summary entry overflows its 1024-byte record",
                });
            }
            let start_et = endian
                .read_f64(data, offset)
                .ok_or(PckConvertError::Truncated)?;
            let end_et = endian
                .read_f64(data, offset + 8)
                .ok_or(PckConvertError::Truncated)?;
            let frame_class_id = endian
                .read_i32(data, offset + 16)
                .ok_or(PckConvertError::Truncated)?;
            let base_frame_id = endian
                .read_i32(data, offset + 20)
                .ok_or(PckConvertError::Truncated)?;
            let pck_type = endian
                .read_i32(data, offset + 24)
                .ok_or(PckConvertError::Truncated)?;
            let start_word_raw = endian
                .read_i32(data, offset + 28)
                .ok_or(PckConvertError::Truncated)?;
            let end_word_raw = endian
                .read_i32(data, offset + 32)
                .ok_or(PckConvertError::Truncated)?;
            let segment_index = summaries.len();
            if !start_et.is_finite() || !end_et.is_finite() || start_et >= end_et {
                return Err(PckConvertError::BadSummary {
                    segment: segment_index,
                    reason: "summary start/end epochs are invalid or inverted",
                });
            }
            if frame_class_id == 0 || base_frame_id == 0 {
                return Err(PckConvertError::BadSummary {
                    segment: segment_index,
                    reason: "summary frame_class_id/base_frame_id is zero",
                });
            }
            if start_word_raw < 1 || end_word_raw < start_word_raw {
                return Err(PckConvertError::BadSummary {
                    segment: segment_index,
                    reason: "summary segment word range is invalid",
                });
            }
            let start_word =
                u64::try_from(start_word_raw).map_err(|_| PckConvertError::BadSummary {
                    segment: segment_index,
                    reason: "summary start word overflow",
                })?;
            let end_word =
                u64::try_from(end_word_raw).map_err(|_| PckConvertError::BadSummary {
                    segment: segment_index,
                    reason: "summary end word overflow",
                })?;
            if end_word > total_words {
                return Err(PckConvertError::SummaryOutOfRange { record: current });
            }
            let summary = SegmentSummary {
                start_et,
                end_et,
                frame_class_id,
                base_frame_id,
                pck_type,
                start_word,
                end_word,
                name: String::new(),
            };
            let (segment_start, segment_end) = summary.byte_range()?;
            if segment_start >= data.len() || segment_end > data.len() {
                return Err(PckConvertError::SummaryOutOfRange { record: current });
            }
            let name_offset = name_base
                .checked_add(
                    index
                        .checked_mul(name_len)
                        .ok_or(PckConvertError::Truncated)?,
                )
                .ok_or(PckConvertError::Truncated)?;
            let name_bytes = data
                .get(name_offset..name_offset + name_len)
                .map(clean_name)
                .unwrap_or_default();
            summaries.push(SegmentSummary {
                name: name_bytes,
                ..summary
            });
        }
        if next == 0 {
            break;
        }
        if next > u64::try_from(total_records).map_err(|_| PckConvertError::Truncated)? {
            return Err(PckConvertError::SummaryOutOfRange { record: current });
        }
        let next_i32 = i32::try_from(next).map_err(|_| PckConvertError::Truncated)?;
        if next_i32 == current {
            return Err(PckConvertError::SummaryCycle);
        }
        current = next_i32;
    }
    if summaries.is_empty() {
        return Err(PckConvertError::BadSummary {
            segment: 0,
            reason: "DAF/PCK file contains no segments",
        });
    }

    // Segments must not overlap each other in word address space.
    let mut ranges: Vec<(u64, u64, usize)> = summaries
        .iter()
        .enumerate()
        .map(|(index, summary)| (summary.start_word, summary.end_word, index))
        .collect();
    ranges.sort_by_key(|entry| (entry.0, entry.1));
    for pair in ranges.windows(2) {
        if let [left, right] = pair {
            if right.0 <= left.1 {
                return Err(PckConvertError::SegmentWordOverlap {
                    first: left.2,
                    second: right.2,
                });
            }
        }
    }

    // Segments must not overlap the DAF header/summary/name records.
    for (index, summary) in summaries.iter().enumerate() {
        let (start, end) = summary.byte_range()?;
        for &record in &occupied_records {
            let record_start = record
                .checked_mul(DAF_RECORD_LEN)
                .ok_or(PckConvertError::Truncated)?;
            let record_end = record_start
                .checked_add(DAF_RECORD_LEN)
                .ok_or(PckConvertError::Truncated)?;
            if start < record_end && record_start < end {
                return Err(PckConvertError::BadSummary {
                    segment: index,
                    reason: "segment data overlaps a DAF header/summary/name record",
                });
            }
        }
    }

    // Comments: records 2 ..= FWARD-1 (1-based).
    let comments = if fward > 2 {
        let start = DAF_RECORD_LEN;
        let end_record = usize::try_from(fward - 1).map_err(|_| PckConvertError::Truncated)?;
        let end = end_record
            .checked_mul(DAF_RECORD_LEN)
            .ok_or(PckConvertError::Truncated)?;
        let start = start.min(data.len());
        let end = end.min(data.len());
        if end > start {
            let slice = data.get(start..end).ok_or(PckConvertError::Truncated)?;
            clean_ascii(slice, MAX_COMMENT_BYTES)
        } else {
            String::new()
        }
    } else {
        String::new()
    };

    Ok(DafInfo {
        endian,
        nd,
        ni,
        fward,
        bward,
        free_word,
        locifn,
        locfmt,
        comments,
        summaries,
    })
}
