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

/// Fixed SPK type 1 difference-line parameters.
pub const TYPE1_MAXDIM: u8 = 15;
/// Fixed SPK type 1 difference line size (`4 * MAXDIM + 11`).
pub const TYPE1_DLSIZE: u16 = 71;
/// Minimum `MAXDIM` accepted for SPK type 21.
pub const TYPE21_MAXDIM_MIN: u64 = 15;
/// Maximum `MAXDIM` accepted for SPK type 21.
pub const TYPE21_MAXDIM_MAX: u64 = 25;

/// Validated MDA (SPK type 1 or type 21) segment layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MdaLayout {
    /// SPK type (1 or 21).
    pub spk_type: i32,
    /// Difference-line dimension.
    pub maxdim: u8,
    /// Number of words per difference line (`4 * MAXDIM + 11`).
    pub dlsize: u16,
    /// Number of difference lines.
    pub records: u64,
    /// Absolute byte offset of the first difference line.
    pub start_byte: usize,
    /// Absolute byte offset of the first final epoch.
    pub epochs_byte: usize,
    /// Absolute byte offset of the optional directory (may equal the trailer).
    pub directory_byte: usize,
}

/// Typed validation error for MDA segment records and trailers.
#[derive(Clone, Debug, PartialEq)]
pub enum MdaError {
    /// The summary does not describe a segment of the requested type.
    WrongSpkType { expected: i32, found: i32 },
    /// The segment word range is outside the file or empty.
    SegmentOutOfRange,
    /// A read or offset calculation exceeded the input.
    Truncated,
    /// Offset/count arithmetic overflowed.
    SizeOverflow,
    /// The segment is too short to contain a trailer.
    TooShort { spk_type: i32, words: usize },
    /// A trailer integer is negative, fractional or non-finite.
    NotInteger { label: &'static str, value: f64 },
    /// Type 21 `MAXDIM` is outside `15..=25`.
    MaxdimOutOfRange { maxdim: u64 },
    /// The segment declares zero records.
    ZeroRecords,
    /// The exact word count does not match the type 21 layout.
    WordCountMismatch { expected: u64, actual: u64 },
    /// A type 1 segment has an inconsistent directory size.
    DirectorySizeMismatch {
        directory: u64,
        allowed_a: u64,
        allowed_b: u64,
    },
    /// A difference-line word is NaN or infinite.
    NonFiniteLine {
        record: u64,
        word: usize,
        value: f64,
    },
    /// An epoch is NaN or infinite.
    NonFiniteEpoch { index: u64, value: f64 },
    /// A directory epoch is NaN or infinite.
    NonFiniteDirectory { index: u64, value: f64 },
    /// Epochs are not strictly increasing.
    EpochsNotIncreasing {
        index: u64,
        previous: f64,
        value: f64,
    },
    /// The first/last epoch falls outside the summary coverage window.
    EpochOutOfSummary {
        which: &'static str,
        value: f64,
        bound: f64,
    },
    /// A type 21 directory entry disagrees with its indexed epoch.
    DirectoryMismatch {
        index: u64,
        expected: f64,
        actual: f64,
    },
    /// A used step size `G[j]` is zero.
    GZero { record: u64, index: u64 },
    /// `KQMAX1` is non-integral or outside `2..=MAXDIM+1`.
    KqMax1OutOfRange { record: u64, value: f64 },
    /// `KQ[c]` is non-integral or outside `1..=MAXDIM`.
    KqOutOfRange {
        record: u64,
        component: usize,
        value: f64,
    },
}

impl std::fmt::Display for MdaError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WrongSpkType { expected, found } => {
                write!(formatter, "expected SPK type {expected}, found {found}")
            }
            Self::SegmentOutOfRange => {
                write!(formatter, "MDA segment range is outside the file")
            }
            Self::Truncated => write!(formatter, "truncated MDA segment"),
            Self::SizeOverflow => write!(formatter, "MDA segment size overflow"),
            Self::TooShort { spk_type, words } => {
                write!(
                    formatter,
                    "SPK type {spk_type} segment is too short ({words} words)"
                )
            }
            Self::NotInteger { label, value } => {
                write!(formatter, "MDA {label} is not an integer: {value}")
            }
            Self::MaxdimOutOfRange { maxdim } => {
                write!(formatter, "type 21 MAXDIM {maxdim} is out of range 15..=25")
            }
            Self::ZeroRecords => write!(formatter, "MDA segment has zero records"),
            Self::WordCountMismatch { expected, actual } => {
                write!(
                    formatter,
                    "type 21 segment word count mismatch: expected {expected} \
                     (N*DLSIZE + N + floor(N/100) + 2), got {actual}"
                )
            }
            Self::DirectorySizeMismatch {
                directory,
                allowed_a,
                allowed_b,
            } => write!(
                formatter,
                "MDA segment has an inconsistent directory size {directory} \
                 (expected {allowed_a} or {allowed_b})"
            ),
            Self::NonFiniteLine {
                record,
                word,
                value,
            } => write!(
                formatter,
                "type 21 record {record} word {word} is non-finite: {value}"
            ),
            Self::NonFiniteEpoch { index, value } => {
                write!(formatter, "MDA epoch {index} is non-finite: {value}")
            }
            Self::NonFiniteDirectory { index, value } => {
                write!(
                    formatter,
                    "type 21 directory entry {index} is non-finite: {value}"
                )
            }
            Self::EpochsNotIncreasing {
                index,
                previous,
                value,
            } => write!(
                formatter,
                "MDA epochs are not strictly increasing at record {index}: {value} <= {previous}"
            ),
            Self::EpochOutOfSummary {
                which,
                value,
                bound,
            } => write!(
                formatter,
                "MDA {which} epoch {value} is outside the segment summary bound {bound}"
            ),
            Self::DirectoryMismatch {
                index,
                expected,
                actual,
            } => write!(
                formatter,
                "type 21 directory entry {index} does not match its epoch: expected {expected}, got {actual}"
            ),
            Self::GZero { record, index } => {
                write!(
                    formatter,
                    "type 21 record {record} has zero step G[{index}]"
                )
            }
            Self::KqMax1OutOfRange { record, value } => {
                write!(
                    formatter,
                    "type 21 record {record} has KQMAX1 outside 2..=MAXDIM+1: {value}"
                )
            }
            Self::KqOutOfRange {
                record,
                component,
                value,
            } => write!(
                formatter,
                "type 21 record {record} has KQ[{component}] outside 1..=MAXDIM: {value}"
            ),
        }
    }
}

fn mda_bounds(data: &[u8], summary: &SegmentSummary) -> Result<(usize, usize, usize), MdaError> {
    let start_byte = usize::try_from(
        summary
            .start_word
            .checked_mul(8)
            .ok_or(MdaError::SizeOverflow)?,
    )
    .map_err(|_| MdaError::SizeOverflow)?;
    let end_word = summary
        .end_word
        .checked_add(1)
        .ok_or(MdaError::SizeOverflow)?;
    let end_byte = usize::try_from(end_word.checked_mul(8).ok_or(MdaError::SizeOverflow)?)
        .map_err(|_| MdaError::SizeOverflow)?;
    if start_byte >= end_byte || end_byte > data.len() || (end_byte - start_byte) % 8 != 0 {
        return Err(MdaError::SegmentOutOfRange);
    }
    Ok((start_byte, end_byte, (end_byte - start_byte) / 8))
}

fn mda_word(data: &[u8], endian: Endian, offset: usize) -> Result<f64, MdaError> {
    endian
        .read_f64(data, offset)
        .map_err(|_| MdaError::Truncated)
}

fn mda_word_at(
    data: &[u8],
    endian: Endian,
    start_byte: usize,
    index: usize,
) -> Result<f64, MdaError> {
    let offset = start_byte
        .checked_add(index.checked_mul(8).ok_or(MdaError::SizeOverflow)?)
        .ok_or(MdaError::SizeOverflow)?;
    mda_word(data, endian, offset)
}

fn mda_integral(value: f64, label: &'static str) -> Result<u64, MdaError> {
    if !value.is_finite() || value < 0.0 || value.fract() != 0.0 || value > 9_007_199_254_740_992.0
    {
        return Err(MdaError::NotInteger { label, value });
    }
    Ok(value as u64)
}

fn integral_in_closed_range(value: f64, min: u64, max: u64) -> Option<u64> {
    if !value.is_finite() || value < 0.0 || value.fract() != 0.0 || value > 9_007_199_254_740_992.0
    {
        return None;
    }
    let value = value as u64;
    (min..=max).contains(&value).then_some(value)
}

/// Validates an SPK type 1 MDA segment using its fixed 71-word record layout.
///
/// Type 1 keeps its historical directory rule: the directory size is either
/// `floor(N / 100)` or `floor((N - 1) / 100)`.
pub fn parse_type1(
    data: &[u8],
    endian: Endian,
    summary: &SegmentSummary,
) -> Result<MdaLayout, MdaError> {
    if summary.spk_type != 1 {
        return Err(MdaError::WrongSpkType {
            expected: 1,
            found: summary.spk_type,
        });
    }
    let (start_byte, _end_byte, words) = mda_bounds(data, summary)?;
    if words < 2 {
        return Err(MdaError::TooShort { spk_type: 1, words });
    }
    let n = mda_integral(
        mda_word_at(data, endian, start_byte, words - 1)?,
        "MDA record count",
    )?;
    if n == 0 {
        return Err(MdaError::ZeroRecords);
    }
    let dlsize = u64::from(TYPE1_DLSIZE);
    let needed = n
        .checked_mul(dlsize + 1)
        .and_then(|value| value.checked_add(1))
        .ok_or(MdaError::SizeOverflow)?;
    let actual = u64::try_from(words).map_err(|_| MdaError::SizeOverflow)?;
    if needed > actual {
        return Err(MdaError::Truncated);
    }
    let directory = actual - needed;
    let allowed_a = n / 100;
    let allowed_b = n.saturating_sub(1) / 100;
    if directory != allowed_a && directory != allowed_b {
        return Err(MdaError::DirectorySizeMismatch {
            directory,
            allowed_a,
            allowed_b,
        });
    }
    let dlsize_usize = usize::from(TYPE1_DLSIZE);
    let n_usize = usize::try_from(n).map_err(|_| MdaError::SizeOverflow)?;
    let epochs_byte = start_byte
        .checked_add(
            n_usize
                .checked_mul(dlsize_usize)
                .ok_or(MdaError::SizeOverflow)?
                .checked_mul(8)
                .ok_or(MdaError::SizeOverflow)?,
        )
        .ok_or(MdaError::SizeOverflow)?;
    let mut previous = f64::NEG_INFINITY;
    for index in 0..n_usize {
        let offset = epochs_byte
            .checked_add(index.checked_mul(8).ok_or(MdaError::SizeOverflow)?)
            .ok_or(MdaError::SizeOverflow)?;
        let value = mda_word(data, endian, offset)?;
        if !value.is_finite() {
            return Err(MdaError::NonFiniteEpoch {
                index: u64::try_from(index).map_err(|_| MdaError::SizeOverflow)?,
                value,
            });
        }
        if index > 0 && value <= previous {
            return Err(MdaError::EpochsNotIncreasing {
                index: u64::try_from(index).map_err(|_| MdaError::SizeOverflow)?,
                previous,
                value,
            });
        }
        previous = value;
    }
    Ok(MdaLayout {
        spk_type: 1,
        maxdim: TYPE1_MAXDIM,
        dlsize: TYPE1_DLSIZE,
        records: n,
        start_byte,
        epochs_byte,
        directory_byte: epochs_byte
            .checked_add(n_usize.checked_mul(8).ok_or(MdaError::SizeOverflow)?)
            .ok_or(MdaError::SizeOverflow)?,
    })
}

/// Validates an SPK type 21 segment: trailer (`MAXDIM`, `N`), exact word and
/// directory counts, all difference lines (`TL`, `G`, `KQMAX1`, `KQ`, finite
/// values), strictly increasing epochs and the directory copy of epoch `100*k`.
pub fn parse_type21(
    data: &[u8],
    endian: Endian,
    summary: &SegmentSummary,
) -> Result<MdaLayout, MdaError> {
    if summary.spk_type != 21 {
        return Err(MdaError::WrongSpkType {
            expected: 21,
            found: summary.spk_type,
        });
    }
    let (start_byte, _end_byte, words) = mda_bounds(data, summary)?;
    if words < 2 {
        return Err(MdaError::TooShort {
            spk_type: 21,
            words,
        });
    }
    let maxdim_raw = mda_integral(
        mda_word_at(data, endian, start_byte, words - 2)?,
        "type 21 MAXDIM",
    )?;
    if !(TYPE21_MAXDIM_MIN..=TYPE21_MAXDIM_MAX).contains(&maxdim_raw) {
        return Err(MdaError::MaxdimOutOfRange { maxdim: maxdim_raw });
    }
    let maxdim =
        u8::try_from(maxdim_raw).map_err(|_| MdaError::MaxdimOutOfRange { maxdim: maxdim_raw })?;
    let dlsize_raw = 4_u64
        .checked_mul(maxdim_raw)
        .and_then(|value| value.checked_add(11))
        .ok_or(MdaError::SizeOverflow)?;
    let dlsize = u16::try_from(dlsize_raw).map_err(|_| MdaError::SizeOverflow)?;
    let n = mda_integral(
        mda_word_at(data, endian, start_byte, words - 1)?,
        "type 21 record count",
    )?;
    if n == 0 {
        return Err(MdaError::ZeroRecords);
    }
    let directory_count = n / 100;
    let expected = n
        .checked_mul(dlsize_raw)
        .and_then(|value| value.checked_add(n))
        .and_then(|value| value.checked_add(directory_count))
        .and_then(|value| value.checked_add(2))
        .ok_or(MdaError::SizeOverflow)?;
    let actual = u64::try_from(words).map_err(|_| MdaError::SizeOverflow)?;
    if expected != actual {
        return Err(MdaError::WordCountMismatch { expected, actual });
    }
    let dlsize_usize = usize::from(dlsize);
    let maxdim_usize = usize::from(maxdim);
    let n_usize = usize::try_from(n).map_err(|_| MdaError::SizeOverflow)?;
    let line_bytes = dlsize_usize.checked_mul(8).ok_or(MdaError::SizeOverflow)?;
    let records_bytes = n_usize
        .checked_mul(line_bytes)
        .ok_or(MdaError::SizeOverflow)?;
    let epochs_byte = start_byte
        .checked_add(records_bytes)
        .ok_or(MdaError::SizeOverflow)?;
    let directory_byte = epochs_byte
        .checked_add(n_usize.checked_mul(8).ok_or(MdaError::SizeOverflow)?)
        .ok_or(MdaError::SizeOverflow)?;

    for record in 0..n_usize {
        let record_u64 = u64::try_from(record).map_err(|_| MdaError::SizeOverflow)?;
        let base = start_byte
            .checked_add(
                record
                    .checked_mul(line_bytes)
                    .ok_or(MdaError::SizeOverflow)?,
            )
            .ok_or(MdaError::SizeOverflow)?;
        for word in 0..dlsize_usize {
            let offset = base
                .checked_add(word.checked_mul(8).ok_or(MdaError::SizeOverflow)?)
                .ok_or(MdaError::SizeOverflow)?;
            let value = mda_word(data, endian, offset)?;
            if !value.is_finite() {
                return Err(MdaError::NonFiniteLine {
                    record: record_u64,
                    word,
                    value,
                });
            }
        }
        let kqmax1_index = 4 * maxdim_usize + 7;
        let kqmax1_raw = mda_word_at(data, endian, base, kqmax1_index)?;
        let kqmax1 = integral_in_closed_range(
            kqmax1_raw,
            2,
            u64::try_from(maxdim_usize + 1).map_err(|_| MdaError::SizeOverflow)?,
        )
        .ok_or(MdaError::KqMax1OutOfRange {
            record: record_u64,
            value: kqmax1_raw,
        })?;
        let used_g = usize::try_from(kqmax1 - 2).map_err(|_| MdaError::SizeOverflow)?;
        for j in 1..=used_g {
            let g = mda_word_at(data, endian, base, j)?;
            if g == 0.0 {
                return Err(MdaError::GZero {
                    record: record_u64,
                    index: u64::try_from(j).map_err(|_| MdaError::SizeOverflow)?,
                });
            }
        }
        for component in 0..3_usize {
            let word = kqmax1_index + 1 + component;
            let value = mda_word_at(data, endian, base, word)?;
            if integral_in_closed_range(
                value,
                1,
                u64::try_from(maxdim_usize).map_err(|_| MdaError::SizeOverflow)?,
            )
            .is_none()
            {
                return Err(MdaError::KqOutOfRange {
                    record: record_u64,
                    component,
                    value,
                });
            }
        }
    }

    let mut previous = f64::NEG_INFINITY;
    for index in 0..n_usize {
        let offset = epochs_byte
            .checked_add(index.checked_mul(8).ok_or(MdaError::SizeOverflow)?)
            .ok_or(MdaError::SizeOverflow)?;
        let value = mda_word(data, endian, offset)?;
        let index_u64 = u64::try_from(index).map_err(|_| MdaError::SizeOverflow)?;
        if !value.is_finite() {
            return Err(MdaError::NonFiniteEpoch {
                index: index_u64,
                value,
            });
        }
        if index > 0 && value <= previous {
            return Err(MdaError::EpochsNotIncreasing {
                index: index_u64,
                previous,
                value,
            });
        }
        if index == 0 && value < summary.start_sec {
            return Err(MdaError::EpochOutOfSummary {
                which: "first",
                value,
                bound: summary.start_sec,
            });
        }
        previous = value;
    }
    let last_epoch = previous;
    if last_epoch < summary.end_sec {
        return Err(MdaError::EpochOutOfSummary {
            which: "last",
            value: last_epoch,
            bound: summary.end_sec,
        });
    }

    let directory_count_usize =
        usize::try_from(directory_count).map_err(|_| MdaError::SizeOverflow)?;
    for index in 0..directory_count_usize {
        let offset = directory_byte
            .checked_add(index.checked_mul(8).ok_or(MdaError::SizeOverflow)?)
            .ok_or(MdaError::SizeOverflow)?;
        let actual = mda_word(data, endian, offset)?;
        let index_u64 = u64::try_from(index).map_err(|_| MdaError::SizeOverflow)?;
        if !actual.is_finite() {
            return Err(MdaError::NonFiniteDirectory {
                index: index_u64,
                value: actual,
            });
        }
        let epoch_index = (index + 1)
            .checked_mul(100)
            .and_then(|value| value.checked_sub(1))
            .ok_or(MdaError::SizeOverflow)?;
        let expected_offset = epochs_byte
            .checked_add(epoch_index.checked_mul(8).ok_or(MdaError::SizeOverflow)?)
            .ok_or(MdaError::SizeOverflow)?;
        let expected = mda_word(data, endian, expected_offset)?;
        if actual != expected {
            return Err(MdaError::DirectoryMismatch {
                index: index_u64,
                expected,
                actual,
            });
        }
    }

    Ok(MdaLayout {
        spk_type: 21,
        maxdim,
        dlsize,
        records: n,
        start_byte,
        epochs_byte,
        directory_byte,
    })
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
