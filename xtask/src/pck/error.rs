//! Typed errors for the DAF/PCK reader, converter and verifier.
//!
//! The enum is deliberately small and structured so tests can match variants
//! without parsing strings. Human-readable diagnostics are provided by
//! [`Display`](std::fmt::Display).

use std::fmt;

/// Error returned by DAF/PCK parsing, conversion, `.tf` validation and
/// container writing/verification.
#[derive(Clone, Debug, PartialEq)]
pub enum PckConvertError {
    /// The input does not start with `DAF/PCK ` or `OCTANT\0\0`.
    BadMagic,
    /// The DAF file length is not a positive multiple of 1024 bytes.
    InvalidFileLength { len: usize },
    /// The DAF header does not describe `ND = 2, NI = 5`.
    UnsupportedSummaryFormat { nd: i32, ni: i32 },
    /// Byte order could not be determined unambiguously.
    BadEndianness,
    /// A read went past the end of an input or record.
    Truncated,
    /// A summary linked-list record pointer is outside the file.
    SummaryOutOfRange { record: i32 },
    /// The summary linked list contains a cycle.
    SummaryCycle,
    /// A summary record/entry is structurally invalid.
    BadSummary {
        segment: usize,
        reason: &'static str,
    },
    /// The segment PCK type is not 2 or 20.
    UnsupportedPckType { found: i32 },
    /// `RSIZE` is not consistent with an integer Chebyshev degree.
    InvalidRsize { segment: usize, rsize: u64 },
    /// The segment declares zero records.
    ZeroRecords { segment: usize },
    /// The segment declares more than `MAX_RECORDS_PER_BANK` records.
    TooManyRecords { segment: usize, found: u64 },
    /// The segment degree exceeds the schema-1 limit (or type 20 input 31).
    DegreeOutOfRange { segment: usize, degree: u64 },
    /// The trailer contains a bad value or fails a consistency check.
    TrailerInvalid {
        segment: usize,
        reason: &'static str,
    },
    /// A non-finite `f64` was found in the input.
    NonFiniteValue { where_: String },
    /// The declared segment word count does not match `N*RSIZE + trailer`.
    SegmentBoundsMismatch {
        segment: usize,
        expected: u64,
        actual: u64,
    },
    /// Checked size arithmetic overflowed.
    SizeOverflow { segment: usize },
    /// Summary coverage does not match the trailer/record grid.
    EpochsMismatch { segment: usize },
    /// A type-2 record has a non-uniform `MID`/`RADIUS` grid.
    NonUniformPckSegment { segment: usize, record: u64 },
    /// Two segments of one frame class overlap in time.
    OverlappingPckSegments { frame_class_id: i32 },
    /// Two DAF segments overlap in word (byte) address space.
    SegmentWordOverlap { first: usize, second: usize },
    /// `base_frame_id` is not the supported NAIF J2000 frame 1.
    UnsupportedBaseFrame { found: i32 },
    /// Converter self-check failed (value/rate/continuity).
    ConversionSelfCheck {
        segment: usize,
        record: u64,
        check: &'static str,
    },
    /// The descriptor order/base invariants are inconsistent.
    InvalidSegment {
        segment: usize,
        reason: &'static str,
    },
    /// Allocation for a validated segment failed.
    AllocationFailed { bytes: usize },
    /// A `.tf` file or KPL statement is malformed.
    BadTf { reason: String },
    /// A `.tf` file exceeds the 1 MiB limit.
    TfTooLarge { len: usize },
    /// A `.tf` alias chain uses a non-MATRIX or non-identity transform.
    UnsupportedTfChain { frame_id: i32, reason: &'static str },
    /// The `.tf` file disagrees with the PCK frame/body.
    TfMismatch { reason: String },
    /// Neither `--body` nor a `.tf` center supplied a body id.
    BodyRequired,
    /// The supplied `--body` disagrees with the `.tf` frame center.
    BodyMismatch {
        class_id: i32,
        expected: i32,
        found: i32,
    },
    /// The source manifest JSON is invalid or inconsistent.
    ManifestInvalid { reason: String },
    /// Container metadata exceeds the 1 MiB v6 metadata limit.
    MetadataTooLarge { len: usize },
    /// Container assembly failed.
    ContainerBuild { reason: String },
    /// A file could not be read/written.
    Io { path: String, reason: String },
}

impl fmt::Display for PckConvertError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadMagic => write!(f, "not a DAF/PCK or Octant container file (bad magic)"),
            Self::InvalidFileLength { len } => write!(
                f,
                "DAF/PCK file length {len} is not a positive multiple of 1024 bytes"
            ),
            Self::UnsupportedSummaryFormat { nd, ni } => write!(
                f,
                "unsupported DAF/PCK summary format ND={nd}, NI={ni} (expected ND=2, NI=5)"
            ),
            Self::BadEndianness => {
                write!(f, "ambiguous or unsupported DAF/PCK byte order")
            }
            Self::Truncated => write!(f, "truncated DAF/PCK input"),
            Self::SummaryOutOfRange { record } => {
                write!(f, "summary record pointer {record} is outside the file")
            }
            Self::SummaryCycle => write!(f, "summary record linked list contains a cycle"),
            Self::BadSummary { segment, reason } => {
                write!(f, "summary entry {segment} is invalid: {reason}")
            }
            Self::UnsupportedPckType { found } => {
                write!(
                    f,
                    "unsupported PCK segment type {found} (supported: 2 and 20)"
                )
            }
            Self::InvalidRsize { segment, rsize } => write!(
                f,
                "segment {segment}: RSIZE {rsize} is not consistent with a Chebyshev degree"
            ),
            Self::ZeroRecords { segment } => {
                write!(f, "segment {segment} declares zero records")
            }
            Self::TooManyRecords { segment, found } => write!(
                f,
                "segment {segment} declares {found} records, exceeding the schema limit"
            ),
            Self::DegreeOutOfRange { segment, degree } => write!(
                f,
                "segment {segment}: degree {degree} exceeds the supported limit"
            ),
            Self::TrailerInvalid { segment, reason } => {
                write!(f, "segment {segment} trailer is invalid: {reason}")
            }
            Self::NonFiniteValue { where_ } => {
                write!(f, "non-finite value in {where_}")
            }
            Self::SegmentBoundsMismatch {
                segment,
                expected,
                actual,
            } => write!(
                f,
                "segment {segment}: expected {expected} words, segment has {actual}"
            ),
            Self::SizeOverflow { segment } => {
                write!(f, "segment {segment}: checked size arithmetic overflow")
            }
            Self::EpochsMismatch { segment } => write!(
                f,
                "segment {segment}: summary coverage does not match the trailer/grid"
            ),
            Self::NonUniformPckSegment { segment, record } => write!(
                f,
                "segment {segment}: type-2 record {record} does not match the uniform grid"
            ),
            Self::OverlappingPckSegments { frame_class_id } => write!(
                f,
                "overlapping PCK segments for frame class {frame_class_id}"
            ),
            Self::SegmentWordOverlap { first, second } => write!(
                f,
                "DAF segments {first} and {second} overlap in word address space"
            ),
            Self::UnsupportedBaseFrame { found } => write!(
                f,
                "unsupported base_frame_id {found} (only NAIF J2000 frame 1 is supported)"
            ),
            Self::ConversionSelfCheck {
                segment,
                record,
                check,
            } => write!(
                f,
                "segment {segment} record {record}: converter self-check failed: {check}"
            ),
            Self::InvalidSegment { segment, reason } => {
                write!(f, "segment {segment} is invalid: {reason}")
            }
            Self::AllocationFailed { bytes } => {
                write!(
                    f,
                    "failed to allocate {bytes} bytes for a validated segment"
                )
            }
            Self::BadTf { reason } => write!(f, "invalid .tf kernel: {reason}"),
            Self::TfTooLarge { len } => {
                write!(f, ".tf kernel is {len} bytes, exceeding the 1 MiB limit")
            }
            Self::UnsupportedTfChain { frame_id, reason } => write!(
                f,
                ".tf frame {frame_id} alias chain is unsupported: {reason}"
            ),
            Self::TfMismatch { reason } => write!(f, ".tf mismatch: {reason}"),
            Self::BodyRequired => write!(
                f,
                "body id is required: pass --body ID or --tf with a FRAME_<class>_CENTER"
            ),
            Self::BodyMismatch {
                class_id,
                expected,
                found,
            } => write!(
                f,
                ".tf frame {class_id} center {found} does not match --body {expected}"
            ),
            Self::ManifestInvalid { reason } => {
                write!(f, "invalid source manifest: {reason}")
            }
            Self::MetadataTooLarge { len } => write!(
                f,
                "container metadata is {len} bytes, exceeding the 1 MiB v6 limit"
            ),
            Self::ContainerBuild { reason } => {
                write!(f, "cannot build v6 container: {reason}")
            }
            Self::Io { path, reason } => write!(f, "{path}: {reason}"),
        }
    }
}

impl std::error::Error for PckConvertError {}

/// Error returned by the standalone v6 container / PCK bank verifier.
#[derive(Clone, Debug, PartialEq)]
pub enum CheckError {
    /// Bad container magic.
    BadMagic,
    /// Unsupported format version.
    BadVersion { found: u16 },
    /// Malformed/truncated header or file.
    Header(&'static str),
    /// File length mismatch or truncation.
    Length { expected: u64, found: u64 },
    /// An offset/length is not aligned.
    Unaligned(&'static str),
    /// Header flags are invalid.
    BadFlags { found: u32 },
    /// Chunked SHA-256 mismatch.
    ChecksumMismatch,
    /// Metadata blob is invalid JSON/UTF-8.
    Metadata(String),
    /// A section record or bank placement is invalid.
    Section(String),
    /// The `OCTAUX1` envelope is invalid.
    Aux(String),
    /// The `OCTPCK1` payload/descriptors/records are invalid.
    Pck(String),
    /// A stored `f64` is non-finite.
    NonFinite { row: u32, field: &'static str },
    /// Two descriptors/segments overlap or violate ordering.
    Overlap(String),
    /// Section validity JDs disagree with the PCK coverage.
    ValidityMismatch {
        start_jd: f64,
        end_jd: f64,
        coverage_start_jd: f64,
        coverage_end_jd: f64,
    },
    /// Raw `.bpc` validation failed.
    Raw(PckConvertError),
}

impl fmt::Display for CheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadMagic => write!(f, "bad container magic"),
            Self::BadVersion { found } => write!(f, "unsupported container version {found}"),
            Self::Header(reason) => write!(f, "invalid v6 container header: {reason}"),
            Self::Length { expected, found } => {
                write!(f, "length mismatch: expected {expected}, found {found}")
            }
            Self::Unaligned(what) => write!(f, "{what} is not aligned"),
            Self::BadFlags { found } => write!(f, "invalid header flags {found:#x}"),
            Self::ChecksumMismatch => write!(f, "chunked SHA-256 mismatch"),
            Self::Metadata(reason) => write!(f, "invalid metadata: {reason}"),
            Self::Section(reason) => write!(f, "invalid section: {reason}"),
            Self::Aux(reason) => write!(f, "invalid OCTAUX1 bank: {reason}"),
            Self::Pck(reason) => write!(f, "invalid OCTPCK1 payload: {reason}"),
            Self::NonFinite { row, field } => {
                write!(f, "non-finite value in record {row} field {field}")
            }
            Self::Overlap(reason) => write!(f, "overlap/order violation: {reason}"),
            Self::ValidityMismatch {
                start_jd,
                end_jd,
                coverage_start_jd,
                coverage_end_jd,
            } => write!(
                f,
                "section validity {start_jd}..{end_jd} does not match PCK coverage \
                 {coverage_start_jd}..{coverage_end_jd}"
            ),
            Self::Raw(error) => write!(f, "raw PCK error: {error}"),
        }
    }
}

impl std::error::Error for CheckError {}

impl From<PckConvertError> for CheckError {
    fn from(error: PckConvertError) -> Self {
        Self::Raw(error)
    }
}
