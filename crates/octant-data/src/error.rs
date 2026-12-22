//! Error types for container parsing and file loading.
//!
//! [`DataError`] is available in every build and describes structural or
//! semantic container problems. [`LoadError`] is available with the `std`
//! feature and wraps file-system, path-policy and mapping failures.

use core::fmt;

/// Errors produced while parsing, validating or interpreting a `.octant`
/// container.
///
/// The enum is `#[non_exhaustive]`: future format versions may report additional
/// structural problems. The structural variants are produced by
/// [`crate::Container::parse`], [`crate::Section`] and [`crate::Schema6Bank`];
/// the semantic variants (`UnsupportedTheory`, `UnsupportedBody`,
/// `MissingTheory`, `MissingBody`, `InvalidValidity`, `TheoryWindowMismatch`)
/// are additionally returned by theory crates when they check a container
/// against their own contract.
///
/// `Display` is stable for diagnostics and includes the offending identifiers
/// or byte counts; [`core::error::Error`] is implemented in `no_std` via
/// `core::error::Error`.
///
/// # Example
///
/// ```
/// use octant_data::{DataError, verify_sha256};
///
/// let error = verify_sha256(b"actual", &[0; 32]).unwrap_err();
/// assert!(matches!(error, DataError::ChecksumMismatch { .. }));
/// ```
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataError {
    /// The magic bytes are not `OCTANT\0\0`.
    InvalidMagic,
    /// The format version is not supported.
    UnsupportedVersion {
        /// Version found in the header.
        found: u16,
        /// Version supported by this crate.
        supported: u16,
    },
    /// The theory identifier is not supported by the caller.
    ///
    /// Produced by theory crates, not by the generic container parser.
    UnsupportedTheory {
        /// Theory identifier found in the header.
        found: u16,
    },
    /// A body identifier is not part of the requested theory.
    ///
    /// Produced by theory crates that validate their body table.
    UnsupportedBody {
        /// Body identifier found in a section.
        found: u16,
    },
    /// The reference frame identifier is unknown.
    UnsupportedFrame {
        /// Frame identifier found in a section.
        found: u8,
    },
    /// The reference frame scheme identifier is unknown.
    UnsupportedFrameScheme {
        /// Frame scheme byte found in a section (must be `0` or `1`).
        found: u8,
    },
    /// The section bank kind is unknown or not supported by this crate.
    UnsupportedBankKind {
        /// Bank kind byte found in a section.
        found: u8,
    },
    /// A required feature bit is not understood by this crate.
    UnsupportedFeature {
        /// Unsupported feature bit mask found in the container or bank header.
        feature: u64,
    },
    /// A critical extension tag is not understood by this crate.
    UnsupportedExtensionTag {
        /// Tag identifier found in an `OCTEXT1` extension entry.
        tag: u16,
    },
    /// An `OCTEXT1` extension block is malformed.
    ///
    /// Raised for inconsistent `ext_off`/`ext_len` fields, wrong magic or
    /// version, reserved bytes, bad flags or ordering, out-of-bounds entries
    /// or non-zero padding.
    CorruptExtension,
    /// The numeric bank encoding identifier is unknown.
    UnsupportedNumericEncoding {
        /// Encoding identifier found in the numeric bank header or section.
        found: u16,
    },
    /// The coordinate system identifier is unknown.
    UnsupportedCoordinateSystem {
        /// Coordinate system identifier found in a section.
        found: u8,
    },
    /// The units identifier is unknown.
    UnsupportedUnits {
        /// Units identifier found in a section.
        found: u16,
    },
    /// The time scale identifier is unknown.
    UnsupportedTimeScale {
        /// Time scale identifier found in a section.
        found: u8,
    },
    /// The series kind identifier is unknown, or contradicts the bank layout.
    UnsupportedSeriesKind {
        /// Series kind identifier found in a section.
        found: u8,
    },
    /// The term schema identifier is unknown.
    UnsupportedTermSchema {
        /// Term schema identifier found in a section.
        found: u16,
    },
    /// The `aux_kind` in an `OCTAUX1` bank is not in the known registry.
    UnsupportedAuxKind {
        /// `aux_kind` identifier found in the bank header.
        found: u16,
    },
    /// A known `aux_kind` uses an unsupported `aux_schema`.
    UnsupportedAuxSchema {
        /// `aux_kind` identifier from the bank header.
        aux_kind: u16,
        /// `aux_schema` identifier found in the bank header.
        found: u16,
    },
    /// An `OCTAUX1` bank or its PCK/star runtime payload is structurally
    /// corrupt.
    ///
    /// Covers malformed headers, offsets/alignments, regions, padding,
    /// PCK descriptor ordering/overlaps/coverage gaps/record layout, star
    /// catalog SoA layout/sorting/ranges/names/epoch bounds, and
    /// section/header inconsistencies.
    CorruptAuxBank,
    /// A payload field of an auxiliary bank is `NaN` or infinite.
    ///
    /// Field codes are interpreted together with `aux_kind`: PCK orientation
    /// (`aux_kind = 3`) codes `0..=7` are documented in the `aux` module and
    /// star catalog (`aux_kind = 4`) codes `0..=8` in the `star` module.
    NonFiniteAuxValue {
        /// `aux_kind` of the auxiliary bank.
        aux_kind: u16,
        /// Record/descriptor row (`0` for a payload header field).
        row: u32,
        /// Field code documented in the `aux` / `star` modules.
        field: u8,
    },
    /// The term size does not match the schema.
    ///
    /// Legacy banks used `term_size = 0` because terms are described by
    /// the bank header and planes rather than fixed-size records.
    UnsupportedTermSize {
        /// Term size found in a section.
        found: u16,
    },
    /// The revision of a term bank, index or extension header is not supported.
    UnsupportedBankVersion {
        /// Revision found in the bank, index or extension header.
        found: u16,
    },
    /// A bank uses unknown flag bits or conflicting mode flags.
    BadBankFlags {
        /// Flags found in the bank header.
        found: u64,
    },
    /// The section `bank_mode` byte is unknown or contradicts the bank flags.
    BadBankMode {
        /// Value found in the section extension.
        found: u8,
    },
    /// The section `time_unit` byte is unknown.
    BadTimeUnit {
        /// Value found in the section extension.
        found: u8,
    },
    /// The endianness marker does not match little-endian encoding.
    UnsupportedEndianness,
    /// The input ended before the requested range.
    Truncated {
        /// Number of bytes required.
        needed: usize,
        /// Number of bytes available.
        available: usize,
    },
    /// The fixed header is inconsistent.
    ///
    /// Raised for a wrong header length, reserved header fields, an invalid
    /// theory id, inconsistent table metadata, a `total_len` shorter than the
    /// input, invalid metadata padding/flags or similar header invariants.
    InvalidHeader,
    /// A section record is inconsistent.
    ///
    /// Raised for a zero body id, `alpha > 20`, a non-finite or inverted
    /// validity window, zero term count/length, a term range outside the
    /// payload, or other per-section structural violations.
    InvalidSection,
    /// The section extension or its term bank is corrupt.
    ///
    /// Covers inconsistent analytical/numerical flags/planes, wrong bank magic or length,
    /// bad padding, a shared table with the wrong offset, missing or reserved
    /// bytes that are non-zero, invalid catalog headers/columns/strings/indexes,
    /// and invalid bank layout combinations.
    CorruptSection,
    /// `arg_count` is outside `0..=17`.
    BadArgumentCount {
        /// Value found in the section.
        found: u8,
    },
    /// `args_count` of a shared argument table is above
    /// [`crate::MAX_SHARED_ARGUMENTS`] (`65_536`).
    BadSharedArgumentCount {
        /// Value found in the bank header.
        found: u64,
    },
    /// An argument identifier is outside the known range.
    BadArgumentId {
        /// Identifier found in `arg_ids`.
        found: u8,
    },
    /// `arg_max_power` is outside `0..=4`.
    BadArgumentPower {
        /// Power found in the section.
        found: u8,
    },
    /// The same argument appears twice in `arg_ids`.
    DuplicateArgument {
        /// Duplicated identifier.
        id: u8,
    },
    /// `coef_count` is outside `0..=6`.
    BadCoefficientCount {
        /// Value found in the section.
        found: u8,
    },
    /// `cal_count` is outside `0..=8`.
    BadCalibrationCount {
        /// Value found in the section.
        found: u8,
    },
    /// A calibration parameter identifier is unknown.
    BadCalibrationParameter {
        /// Identifier found in `cal_param_ids`.
        found: u8,
    },
    /// The calibration kind is unknown.
    UnsupportedCalibrationKind {
        /// Value found in the section.
        found: u8,
    },
    /// The fundamental-argument catalog is unknown.
    UnsupportedArgSet {
        /// Value found in the section.
        found: u8,
    },
    /// The parameter set selector is unknown.
    UnsupportedParamSet {
        /// Value found in the section.
        found: u8,
    },
    /// The coordinate component is zero or outside the coordinate system.
    BadCoordinate {
        /// Coordinate byte found in the section.
        found: u8,
    },
    /// The section table or optional container index is out of order,
    /// duplicated or contains invalid references.
    ///
    /// Sections must be strictly increasing by the v4 section key
    /// `(body_id, target, center, frame_scheme, frame_id, coordinate,
    /// series_id, alpha)`; catalog key and id indexes must also be strictly
    /// sorted and free of duplicate tuples.
    InvalidIndex,
    /// The optional container index blob (`OCTIDX1`) is structurally corrupt.
    CorruptIndex,
    /// Two term ranges overlap, or a section table/metadata range overlaps
    /// another payload range.
    SectionOverlap,
    /// A value is not aligned to the required eight-byte boundary.
    Unaligned,
    /// The payload digest does not match the header.
    ChecksumMismatch {
        /// Digest stored in the header.
        expected: [u8; 32],
        /// Digest computed from the payload.
        actual: [u8; 32],
    },
    /// The container does not contain the requested theory.
    ///
    /// Produced by theory crates after checking [`crate::Header::theory_id`].
    MissingTheory {
        /// Theory identifier expected by the caller.
        expected: u16,
        /// Theory identifier found in the header.
        found: u16,
    },
    /// A required body is absent.
    ///
    /// Produced by theory crates when a required body has no section.
    MissingBody {
        /// Global body identifier.
        body_id: u16,
    },
    /// Sections of one body disagree on frame, units or validity.
    ///
    /// The generic parser reports this when sections of one body disagree on
    /// frame, coordinate system, units, time scale or validity window.
    InconsistentValidity {
        /// Global body identifier.
        body_id: u16,
    },
    /// A section stores a non-finite or inverted validity window, or a theory
    /// crate rejects the window as unusable.
    ///
    /// The generic parser reports a non-finite or inverted window as
    /// [`DataError::InvalidSection`]; theory crates use this variant when the
    /// validity window fails their semantic checks.
    InvalidValidity {
        /// Global body identifier.
        body_id: u16,
    },
    /// A section's validity window disagrees with the documented theory window.
    ///
    /// Produced by theory crates that know the published validity interval of
    /// their theory.
    TheoryWindowMismatch {
        /// Global body identifier.
        body_id: u16,
    },
    /// A term coefficient is `NaN` or infinite.
    NonFiniteTerm {
        /// Global body identifier of the section.
        body_id: u16,
        /// Coordinate index within the section's coordinate system.
        coordinate: u8,
        /// Power of `T` for the section.
        alpha: u8,
    },
}

fn write_hex(f: &mut fmt::Formatter<'_>, bytes: &[u8]) -> fmt::Result {
    for byte in bytes {
        write!(f, "{byte:02x}")?;
    }
    Ok(())
}

impl fmt::Display for DataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMagic => f.write_str("invalid container magic"),
            Self::UnsupportedVersion { found, supported } => write!(
                f,
                "unsupported container version {found} (supported: {supported})"
            ),
            Self::UnsupportedTheory { found } => {
                write!(f, "unsupported theory id {found}")
            }
            Self::UnsupportedBody { found } => {
                write!(f, "body id {found} is not part of this theory")
            }
            Self::UnsupportedFrame { found } => {
                write!(f, "unsupported frame id {found}")
            }
            Self::UnsupportedFrameScheme { found } => {
                write!(f, "unsupported frame scheme id {found}")
            }
            Self::UnsupportedBankKind { found } => {
                write!(f, "unsupported section bank kind {found}")
            }
            Self::UnsupportedFeature { feature } => {
                write!(f, "unsupported required feature bits {feature:#x}")
            }
            Self::UnsupportedExtensionTag { tag } => {
                write!(f, "unsupported critical extension tag {tag}")
            }
            Self::CorruptExtension => f.write_str("corrupt bank extension block"),
            Self::UnsupportedNumericEncoding { found } => {
                write!(f, "unsupported numeric bank encoding {found}")
            }
            Self::UnsupportedCoordinateSystem { found } => {
                write!(f, "unsupported coordinate system id {found}")
            }
            Self::UnsupportedUnits { found } => {
                write!(f, "unsupported units id {found}")
            }
            Self::UnsupportedTimeScale { found } => {
                write!(f, "unsupported time scale id {found}")
            }
            Self::UnsupportedSeriesKind { found } => {
                write!(f, "unsupported series kind id {found}")
            }
            Self::UnsupportedTermSchema { found } => {
                write!(f, "unsupported term schema id {found}")
            }
            Self::UnsupportedAuxKind { found } => {
                write!(f, "unsupported auxiliary bank kind {found}")
            }
            Self::UnsupportedAuxSchema { aux_kind, found } => write!(
                f,
                "unsupported auxiliary schema {found} for auxiliary kind {aux_kind}"
            ),
            Self::CorruptAuxBank => f.write_str("corrupt auxiliary bank"),
            Self::NonFiniteAuxValue {
                aux_kind,
                row,
                field,
            } => write!(
                f,
                "non-finite auxiliary value in kind {aux_kind}, row {row}, field {field}"
            ),
            Self::UnsupportedTermSize { found } => {
                write!(f, "unsupported term size {found}")
            }
            Self::UnsupportedBankVersion { found } => {
                write!(f, "unsupported term bank revision {found}")
            }
            Self::BadBankFlags { found } => {
                write!(f, "invalid bank flags {found:#x}")
            }
            Self::BadBankMode { found } => {
                write!(f, "invalid bank mode {found}")
            }
            Self::BadTimeUnit { found } => {
                write!(f, "invalid term time unit {found}")
            }
            Self::UnsupportedEndianness => f.write_str("unsupported endianness marker"),
            Self::Truncated { needed, available } => write!(
                f,
                "truncated container: needed {needed} bytes, available {available}"
            ),
            Self::InvalidHeader => f.write_str("invalid container header"),
            Self::InvalidSection => f.write_str("invalid section record"),
            Self::CorruptSection => f.write_str("corrupt section extension or term bank"),
            Self::BadArgumentCount { found } => {
                write!(f, "invalid argument count {found}")
            }
            Self::BadSharedArgumentCount { found } => {
                write!(f, "invalid shared argument count {found}")
            }
            Self::BadArgumentId { found } => {
                write!(f, "unknown fundamental argument id {found}")
            }
            Self::BadArgumentPower { found } => {
                write!(f, "invalid argument polynomial power {found}")
            }
            Self::DuplicateArgument { id } => {
                write!(f, "duplicate fundamental argument id {id}")
            }
            Self::BadCoefficientCount { found } => {
                write!(f, "invalid coefficient count {found}")
            }
            Self::BadCalibrationCount { found } => {
                write!(f, "invalid calibration count {found}")
            }
            Self::BadCalibrationParameter { found } => {
                write!(f, "unknown calibration parameter id {found}")
            }
            Self::UnsupportedCalibrationKind { found } => {
                write!(f, "unsupported calibration kind {found}")
            }
            Self::UnsupportedArgSet { found } => {
                write!(f, "unsupported argument set id {found}")
            }
            Self::UnsupportedParamSet { found } => {
                write!(f, "unsupported parameter set id {found}")
            }
            Self::BadCoordinate { found } => {
                write!(f, "invalid coordinate component {found}")
            }
            Self::InvalidIndex => {
                f.write_str("section table or index is not sorted or is duplicated")
            }
            Self::CorruptIndex => f.write_str("corrupt container index"),
            Self::SectionOverlap => f.write_str("overlapping section or term ranges"),
            Self::Unaligned => f.write_str("misaligned container offset"),
            Self::ChecksumMismatch { expected, actual } => {
                f.write_str("payload checksum mismatch: expected ")?;
                write_hex(f, expected)?;
                f.write_str(", actual ")?;
                write_hex(f, actual)
            }
            Self::MissingTheory { expected, found } => write!(
                f,
                "container theory id {found} does not match expected {expected}"
            ),
            Self::MissingBody { body_id } => write!(f, "missing required body {body_id}"),
            Self::InconsistentValidity { body_id } => {
                write!(f, "inconsistent sections for body {body_id}")
            }
            Self::InvalidValidity { body_id } => {
                write!(f, "invalid validity window for body {body_id}")
            }
            Self::TheoryWindowMismatch { body_id } => write!(
                f,
                "validity window of body {body_id} does not match the documented theory window"
            ),
            Self::NonFiniteTerm {
                body_id,
                coordinate,
                alpha,
            } => write!(
                f,
                "non-finite term in body {body_id}, coordinate {coordinate}, alpha {alpha}"
            ),
        }
    }
}

impl core::error::Error for DataError {}

/// Errors produced while resolving, opening and mapping a data file.
///
/// Only available with the `std` feature. The enum is `#[non_exhaustive]`.
/// `source()` exposes the underlying [`std::io::Error`] for [`LoadError::Io`],
/// [`LoadError::Data`] for a wrapped [`DataError`], and the OS error of
/// [`LoadError::MmapFailed`].
///
/// # Example
///
/// ```
/// # #[cfg(feature = "std")]
/// # {
/// use octant_data::{DataError, LoadError};
///
/// let error: LoadError = DataError::InvalidMagic.into();
/// assert!(matches!(error, LoadError::Data(DataError::InvalidMagic)));
/// # }
/// ```
#[cfg(feature = "std")]
#[non_exhaustive]
#[derive(Debug)]
pub enum LoadError {
    /// An operating-system error while inspecting or reading a file.
    Io(std::io::Error),
    /// The container was opened but failed validation.
    Data(DataError),
    /// `OCTANT_DATA_DIR` was not set when `DataRoot::from_env` was called.
    DataDirNotSet,
    /// An explicit `OCTANT_*_FILE` path was given without `OCTANT_DATA_DIR`.
    ///
    /// Explicit paths are confined to the data root, so they require
    /// `OCTANT_DATA_DIR` to be set. Theory crates construct this variant when
    /// their explicit variable is set and `DataRoot::from_env` reports
    /// [`LoadError::DataDirNotSet`].
    DataDirRequiredForExplicitPath {
        /// Explicit path from the environment variable.
        path: std::path::PathBuf,
    },
    /// The file or directory does not exist.
    FileNotFound {
        /// Requested path.
        path: std::path::PathBuf,
    },
    /// The path exists but is not a regular file, or a requested data root is
    /// not a directory.
    NotAFile {
        /// Requested path.
        path: std::path::PathBuf,
    },
    /// The file name is malformed: empty, contains a separator or NUL, has a
    /// parent component, or does not have the `.octant` extension.
    InvalidFileName {
        /// Requested file name.
        name: String,
    },
    /// The file is empty (zero bytes).
    EmptyFile {
        /// Requested path.
        path: std::path::PathBuf,
    },
    /// The path is not allowed: it resolves outside the configured data root,
    /// or a bundled file name is not in the allowlist.
    PathNotAllowed {
        /// Requested path.
        path: std::path::PathBuf,
        /// Canonical data root.
        root: std::path::PathBuf,
    },
    /// A symbolic link (or Windows reparse point) was rejected.
    SymlinkNotAllowed {
        /// Requested path.
        path: std::path::PathBuf,
    },
    /// The file size changed between metadata snapshots while opening, reading
    /// or mapping it.
    SizeChanged {
        /// Requested path.
        path: std::path::PathBuf,
    },
    /// The path was replaced (device, inode or modification time changed)
    /// while opening, reading or mapping it.
    ConcurrentModification {
        /// Requested path.
        path: std::path::PathBuf,
    },
    /// The file exceeds the configured size limit.
    TooLarge {
        /// Requested path.
        path: std::path::PathBuf,
        /// Actual size in bytes.
        size: u64,
        /// Configured limit in bytes.
        limit: u64,
    },
    /// The operating system refused to create a read-only mapping.
    MmapFailed {
        /// Requested path.
        path: std::path::PathBuf,
        /// Underlying operating-system error.
        source: std::io::Error,
    },
}

#[cfg(feature = "std")]
impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "I/O error: {error}"),
            Self::Data(error) => write!(f, "container error: {error}"),
            Self::DataDirNotSet => {
                f.write_str("OCTANT_DATA_DIR is not set and no explicit path was given")
            }
            Self::DataDirRequiredForExplicitPath { path } => write!(
                f,
                "OCTANT_DATA_DIR must be set when an explicit data file path is given: {}",
                path.display()
            ),
            Self::FileNotFound { path } => write!(f, "file not found: {}", path.display()),
            Self::NotAFile { path } => write!(f, "not a regular file: {}", path.display()),
            Self::InvalidFileName { name } => write!(f, "invalid data file name: {name}"),
            Self::EmptyFile { path } => write!(f, "empty data file: {}", path.display()),
            Self::PathNotAllowed { path, root } => write!(
                f,
                "path {} is outside data root {}",
                path.display(),
                root.display()
            ),
            Self::SymlinkNotAllowed { path } => {
                write!(f, "symbolic links are not allowed: {}", path.display())
            }
            Self::SizeChanged { path } => {
                write!(f, "file changed while opening: {}", path.display())
            }
            Self::ConcurrentModification { path } => write!(
                f,
                "file identity changed while opening (replaced or modified): {}",
                path.display()
            ),
            Self::TooLarge { path, size, limit } => write!(
                f,
                "file {} is too large: {size} bytes (limit {limit})",
                path.display()
            ),
            Self::MmapFailed { path, source } => {
                write!(f, "mmap failed for {}: {source}", path.display())
            }
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for LoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Data(error) => Some(error),
            Self::MmapFailed { source, .. } => Some(source),
            _ => None,
        }
    }
}

#[cfg(feature = "std")]
impl From<DataError> for LoadError {
    fn from(value: DataError) -> Self {
        Self::Data(value)
    }
}

#[cfg(feature = "std")]
impl From<std::io::Error> for LoadError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;
    use std::string::ToString;

    #[test]
    fn data_error_display() {
        let error = DataError::Truncated {
            needed: 128,
            available: 10,
        };
        assert!(error.to_string().contains("needed 128"));
    }

    #[test]
    fn checksum_display_has_hex() {
        let error = DataError::ChecksumMismatch {
            expected: [0xab; 32],
            actual: [0xcd; 32],
        };
        let text = error.to_string();
        assert!(text.contains("abab"));
        assert!(text.contains("cdcd"));
    }

    #[test]
    fn load_error_from_data() {
        let error: LoadError = DataError::InvalidMagic.into();
        assert!(matches!(error, LoadError::Data(DataError::InvalidMagic)));
    }

    #[test]
    fn validity_errors_have_clear_display() {
        let invalid = DataError::InvalidValidity { body_id: 1 }.to_string();
        assert!(invalid.contains("invalid validity window") && invalid.contains('1'));
        let mismatch = DataError::TheoryWindowMismatch { body_id: 1 }.to_string();
        assert!(mismatch.contains("documented theory window") && mismatch.contains('1'));
    }

    #[test]
    fn mmap_failed_preserves_source() {
        let error = LoadError::MmapFailed {
            path: std::path::PathBuf::from("data.octant"),
            source: std::io::Error::new(std::io::ErrorKind::OutOfMemory, "mapping refused"),
        };
        let text = error.to_string();
        assert!(text.contains("data.octant"), "{text}");
        assert!(text.contains("mapping refused"), "{text}");
        let source = std::error::Error::source(&error).expect("mmap source is exposed");
        assert!(source.to_string().contains("mapping refused"));
    }
}
