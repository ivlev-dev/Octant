//! Typed errors for the star catalog converter and verifier.

use std::fmt;

/// Error returned by star catalog input parsing, validation, container
/// building and atomic output.
#[derive(Clone, Debug, PartialEq)]
pub enum StarsError {
    /// A file could not be read or written.
    Io { path: String, reason: String },
    /// An input path is not a regular file (for example a symlink or directory).
    NotRegularFile { path: String },
    /// An input or provenance file exceeds its configured size limit.
    InputTooLarge {
        path: String,
        bytes: u64,
        limit: u64,
    },
    /// Allocation for bounded input/output buffers failed.
    AllocationFailed { bytes: usize },
    /// A Hipparcos fixed-width line is malformed.
    Hipparcos {
        line: u64,
        field: &'static str,
        reason: String,
    },
    /// A text line exceeds the line length limit.
    LineTooLong {
        origin: &'static str,
        line: u64,
        bytes: usize,
        limit: usize,
    },
    /// A Gaia CSV/TSV/ECSV row is malformed.
    Gaia {
        line: u64,
        column: String,
        reason: String,
    },
    /// The Gaia header is missing or malformed.
    GaiaHeader { line: u64, reason: String },
    /// One or more required Gaia columns are missing.
    MissingColumns { columns: Vec<&'static str> },
    /// A Gaia mandatory astrometric field is empty/NULL/NaN.
    MissingAstrometry { line: u64, field: &'static str },
    /// A numeric field is outside the schema/format domain.
    OutOfDomain {
        origin: &'static str,
        line: u64,
        field: &'static str,
        value: String,
    },
    /// A numeric field is `NaN` or `±Inf`.
    NonFinite {
        origin: &'static str,
        line: u64,
        field: &'static str,
    },
    /// Two source records share the same `source_id`.
    DuplicateSourceId {
        source_id: u64,
        first_origin: &'static str,
        first_line: u64,
        second_origin: &'static str,
        second_line: u64,
    },
    /// The total row count exceeds the format/converter limit.
    TooManyRows { rows: usize, limit: usize },
    /// The inputs produced no usable records.
    NoEntries,
    /// A record has inconsistent flags/name fields.
    InvalidRecord {
        origin: &'static str,
        line: u64,
        reason: String,
    },
    /// A name or name pool exceeds the schema limit.
    NamePoolTooLarge { bytes: usize, limit: usize },
    /// A provenance manifest exceeds the 1 MiB limit.
    ProvenanceTooLarge { len: usize, limit: usize },
    /// A provenance manifest is not valid JSON/object or has disallowed shape.
    InvalidProvenance { reason: String },
    /// Provenance hashes disagree with the actual input bytes.
    ProvenanceMismatch { detail: String },
    /// Container metadata exceeds the 1 MiB v6 limit.
    MetadataTooLarge { len: usize },
    /// Container metadata is not a valid JSON object.
    InvalidMetadata { reason: String },
    /// `SOURCE_DATE_EPOCH` is malformed.
    InvalidSourceDateEpoch { reason: String },
    /// Container assembly failed.
    ContainerBuild { reason: String },
}

impl fmt::Display for StarsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, reason } => write!(f, "{path}: {reason}"),
            Self::NotRegularFile { path } => {
                write!(
                    f,
                    "{path}: input must be a regular file (not a symlink or directory)"
                )
            }
            Self::InputTooLarge { path, bytes, limit } => {
                write!(f, "{path}: {bytes} bytes exceeds limit {limit} bytes")
            }
            Self::AllocationFailed { bytes } => {
                write!(f, "failed to allocate {bytes} bytes")
            }
            Self::Hipparcos {
                line,
                field,
                reason,
            } => {
                write!(f, "Hipparcos line {line} field {field}: {reason}")
            }
            Self::LineTooLong {
                origin,
                line,
                bytes,
                limit,
            } => write!(
                f,
                "{origin} line {line}: {bytes} bytes exceeds line limit {limit} bytes"
            ),
            Self::Gaia {
                line,
                column,
                reason,
            } => write!(f, "Gaia line {line} column {column}: {reason}"),
            Self::GaiaHeader { line, reason } => {
                write!(f, "Gaia header line {line}: {reason}")
            }
            Self::MissingColumns { columns } => {
                write!(f, "missing required Gaia columns: {}", columns.join(", "))
            }
            Self::MissingAstrometry { line, field } => write!(
                f,
                "Gaia line {line}: mandatory astrometric field '{field}' is missing/null/NaN"
            ),
            Self::OutOfDomain {
                origin,
                line,
                field,
                value,
            } => write!(
                f,
                "{origin} line {line} field {field}: value '{value}' is outside the allowed domain"
            ),
            Self::NonFinite {
                origin,
                line,
                field,
            } => write!(
                f,
                "{origin} line {line} field {field}: non-finite numeric value"
            ),
            Self::DuplicateSourceId {
                source_id,
                first_origin,
                first_line,
                second_origin,
                second_line,
            } => write!(
                f,
                "duplicate source_id {source_id}: {first_origin} line {first_line} and \
                 {second_origin} line {second_line}"
            ),
            Self::TooManyRows { rows, limit } => {
                write!(f, "row count {rows} exceeds limit {limit}")
            }
            Self::NoEntries => write!(f, "no star catalog entries"),
            Self::InvalidRecord {
                origin,
                line,
                reason,
            } => write!(f, "{origin} line {line}: invalid record: {reason}"),
            Self::NamePoolTooLarge { bytes, limit } => write!(
                f,
                "name pool is {bytes} bytes, exceeding limit {limit} bytes"
            ),
            Self::ProvenanceTooLarge { len, limit } => write!(
                f,
                "provenance is {len} bytes, exceeding limit {limit} bytes"
            ),
            Self::InvalidProvenance { reason } => write!(f, "invalid provenance: {reason}"),
            Self::ProvenanceMismatch { detail } => {
                write!(f, "provenance mismatch: {detail}")
            }
            Self::MetadataTooLarge { len } => write!(
                f,
                "container metadata is {len} bytes, exceeding 1 MiB limit"
            ),
            Self::InvalidMetadata { reason } => write!(f, "invalid metadata: {reason}"),
            Self::InvalidSourceDateEpoch { reason } => {
                write!(f, "SOURCE_DATE_EPOCH: {reason}")
            }
            Self::ContainerBuild { reason } => {
                write!(f, "cannot build v6 star container: {reason}")
            }
        }
    }
}

impl std::error::Error for StarsError {}

/// Error returned by the independent star container/payload verifier.
#[derive(Clone, Debug, PartialEq)]
pub enum CheckError {
    /// Bad container/aux/payload magic.
    BadMagic,
    /// Unsupported container or bank version.
    BadVersion { found: u16 },
    /// Malformed/truncated header or file.
    Header(String),
    /// File length mismatch or truncation.
    Length { expected: u64, found: u64 },
    /// An offset/length is not aligned.
    Unaligned(&'static str),
    /// Header flags are invalid.
    BadFlags { found: u32 },
    /// Chunked SHA-256 mismatch.
    ChecksumMismatch,
    /// Metadata blob is invalid JSON/UTF-8/shape.
    Metadata(String),
    /// A section record or bank placement is invalid.
    Section(String),
    /// The `OCTAUX1` envelope is invalid.
    Aux(String),
    /// The `OCTSTR1` payload/SoA/names/epochs are invalid.
    Payload(String),
    /// A stored `f64` is non-finite.
    NonFinite { row: u32, field: &'static str },
    /// Section validity JDs disagree with payload epoch bounds.
    ValidityMismatch {
        start_jd: f64,
        end_jd: f64,
        epoch_start_jd: f64,
        epoch_end_jd: f64,
    },
}

impl fmt::Display for CheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadMagic => write!(f, "bad magic"),
            Self::BadVersion { found } => write!(f, "unsupported version {found}"),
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
            Self::Payload(reason) => write!(f, "invalid OCTSTR1 payload: {reason}"),
            Self::NonFinite { row, field } => {
                write!(f, "non-finite value in record {row} field {field}")
            }
            Self::ValidityMismatch {
                start_jd,
                end_jd,
                epoch_start_jd,
                epoch_end_jd,
            } => write!(
                f,
                "section validity {start_jd}..{end_jd} does not match star epochs \
                 {epoch_start_jd}..{epoch_end_jd}"
            ),
        }
    }
}

impl std::error::Error for CheckError {}
