//! Owned `std` wrappers and bounded file readers for EOP/leap data.

use std::fs;
use std::io::Read;
use std::path::Path;
use std::string::String;
use std::vec::Vec;

use octant_time::{Calendar, EopSample, EopTable, LeapEntry, LeapTable, TimeError, mjd_to_ymd};

use super::{
    EopMeta, EopParseOptions, parse_c04_into, parse_finals2000a_into, parse_leap_dat_into,
    parse_leap_seconds_into,
};
use crate::error::EopError;

const EMPTY_EOP: EopSample = EopSample {
    mjd_utc: 0,
    ut1_minus_utc: 0.0,
    xp: 0.0,
    yp: 0.0,
    dx: 0.0,
    dy: 0.0,
};

const EMPTY_LEAP: LeapEntry = LeapEntry {
    mjd: 0,
    ref_mjd: 0,
    offset_at_ref: 0.0,
    rate_per_day: 0.0,
};

fn read_limited(path: &Path, max_bytes: usize) -> Result<Vec<u8>, EopError> {
    let metadata = fs::symlink_metadata(path).map_err(|error| EopError::Io(error.kind()))?;
    if !metadata.file_type().is_file() {
        return Err(EopError::NotRegularFile);
    }
    let max_u64 = u64::try_from(max_bytes).unwrap_or(u64::MAX);
    if metadata.len() > max_u64 {
        return Err(EopError::InputTooLarge);
    }
    let file = fs::File::open(path).map_err(|error| EopError::Io(error.kind()))?;
    let opened = file
        .metadata()
        .map_err(|error| EopError::Io(error.kind()))?;
    if !opened.file_type().is_file() {
        return Err(EopError::NotRegularFile);
    }
    if opened.len() > max_u64 {
        return Err(EopError::InputTooLarge);
    }
    let mut bytes = Vec::new();
    let limit = max_u64.saturating_add(1);
    file.take(limit)
        .read_to_end(&mut bytes)
        .map_err(|error| EopError::Io(error.kind()))?;
    if bytes.len() > max_bytes {
        return Err(EopError::InputTooLarge);
    }
    Ok(bytes)
}

fn capacity_for(input: &[u8], opts: &EopParseOptions) -> Result<usize, EopError> {
    if input.len() > opts.max_bytes {
        return Err(EopError::InputTooLarge);
    }
    let newlines = input.iter().filter(|&&byte| byte == b'\n').count();
    let lines = newlines.checked_add(1).ok_or(EopError::TooManyLines)?;
    Ok(lines.min(opts.max_rows.max(1)))
}

fn make_id(base: &str, mjd: i64) -> String {
    match mjd_to_ymd(Calendar::Gregorian, mjd) {
        Ok(date) => format!("{base}-{}-{:02}-{:02}", date.year, date.month, date.day),
        Err(_) => String::from(base),
    }
}

/// Owned EOP sample file parsed from `finals2000A` or C04 bytes.
#[derive(Clone, Debug)]
pub struct EopFile {
    samples: Vec<EopSample>,
    id: String,
    meta: EopMeta,
}

impl EopFile {
    /// Parses `finals2000A` bytes into an owned file.
    ///
    /// # Errors
    ///
    /// Returns [`EopError`] for invalid identifiers/input, malformed rows,
    /// parser policy violations or allocation/format errors.
    pub fn parse_finals2000a(bytes: &[u8], opts: EopParseOptions) -> Result<Self, EopError> {
        let cap = capacity_for(bytes, &opts)?;
        let mut samples = vec![EMPTY_EOP; cap];
        let (meta, len) = {
            let parsed = parse_finals2000a_into(bytes, &mut samples, opts, "finals2000A")?;
            (parsed.meta(), parsed.len())
        };
        samples.truncate(len);
        let id = make_id("finals2000A", meta.end_mjd);
        Ok(Self { samples, id, meta })
    }

    /// Parses EOP 20 C04 bytes into an owned file.
    ///
    /// # Errors
    ///
    /// Returns [`EopError`] for invalid input, unsupported sampling hours,
    /// malformed rows, policy violations or allocation/format errors.
    pub fn parse_c04(bytes: &[u8], opts: EopParseOptions) -> Result<Self, EopError> {
        let cap = capacity_for(bytes, &opts)?;
        let mut samples = vec![EMPTY_EOP; cap];
        let (meta, len) = {
            let parsed = parse_c04_into(bytes, &mut samples, opts, "eopc04")?;
            (parsed.meta(), parsed.len())
        };
        samples.truncate(len);
        let id = make_id("eopc04", meta.end_mjd);
        Ok(Self { samples, id, meta })
    }

    /// Reads and parses a bounded regular `finals2000A` file.
    ///
    /// Symlinks and non-regular files are rejected before reading; the file
    /// size is checked against `opts.max_bytes` before and after opening.
    ///
    /// # Errors
    ///
    /// Returns [`EopError::NotRegularFile`] or [`EopError::Io`] for file
    /// access failures, [`EopError::InputTooLarge`] when the file exceeds
    /// `opts.max_bytes`, and parser errors from
    /// [`EopFile::parse_finals2000a`].
    pub fn from_path_finals2000a(path: &Path, opts: EopParseOptions) -> Result<Self, EopError> {
        let bytes = read_limited(path, opts.max_bytes)?;
        Self::parse_finals2000a(&bytes, opts)
    }

    /// Reads and parses a bounded regular C04 file.
    ///
    /// # Errors
    ///
    /// Returns file-access, size and parser errors as described on
    /// [`EopFile::from_path_finals2000a`].
    pub fn from_path_c04(path: &Path, opts: EopParseOptions) -> Result<Self, EopError> {
        let bytes = read_limited(path, opts.max_bytes)?;
        Self::parse_c04(&bytes, opts)
    }

    /// Parsed samples.
    #[must_use]
    pub fn samples(&self) -> &[EopSample] {
        &self.samples
    }

    /// Parse metadata.
    #[must_use]
    pub fn meta(&self) -> EopMeta {
        self.meta
    }

    /// Table identifier (`finals2000A-YYYY-MM-DD` / `eopc04-YYYY-MM-DD`).
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Builds a validated [`EopTable`] borrowing this file.
    ///
    /// # Errors
    ///
    /// Propagates [`EopTable::new`] errors.
    pub fn table(&self) -> Result<EopTable<'_>, TimeError> {
        EopTable::new(&self.samples, &self.id)
    }
}

/// Owned leap-second entries parsed from `leap-seconds.list` or
/// `tai-utc.dat`.
#[derive(Clone, Debug)]
pub struct LeapFile {
    entries: Vec<LeapEntry>,
    id: String,
}

impl LeapFile {
    /// Parses NIST/IERS `leap-seconds.list` bytes into an owned file.
    ///
    /// # Errors
    ///
    /// Returns [`EopError`] for malformed rows, out-of-range dates/offsets,
    /// non-monotonic or non-`+1` steps, or format errors.
    pub fn parse_leap_seconds(bytes: &[u8], opts: EopParseOptions) -> Result<Self, EopError> {
        let cap = capacity_for(bytes, &opts)?;
        let mut entries = vec![EMPTY_LEAP; cap];
        let (last_mjd, len) = {
            let parsed = parse_leap_seconds_into(bytes, &mut entries, opts, "leap-seconds")?;
            (parsed.last_mjd(), parsed.len())
        };
        entries.truncate(len);
        let id = make_id("leap-seconds", last_mjd);
        Ok(Self { entries, id })
    }

    /// Parses USNO/IERS `tai-utc.dat` bytes into an owned file.
    ///
    /// # Errors
    ///
    /// Returns [`EopError`] for malformed rows, out-of-range dates/offsets,
    /// non-monotonic dates, invalid leap steps or format errors.
    pub fn parse_tai_utc_dat(bytes: &[u8], opts: EopParseOptions) -> Result<Self, EopError> {
        let cap = capacity_for(bytes, &opts)?;
        let mut entries = vec![EMPTY_LEAP; cap];
        let (last_mjd, len) = {
            let parsed = parse_leap_dat_into(bytes, &mut entries, opts, "tai-utc")?;
            (parsed.last_mjd(), parsed.len())
        };
        entries.truncate(len);
        let id = make_id("tai-utc", last_mjd);
        Ok(Self { entries, id })
    }

    /// Reads and parses a bounded regular `leap-seconds.list` file.
    ///
    /// # Errors
    ///
    /// Returns [`EopError::NotRegularFile`] or [`EopError::Io`] for file
    /// access failures, [`EopError::InputTooLarge`] when the file exceeds
    /// `opts.max_bytes`, and parser errors.
    pub fn from_path_leap_seconds(path: &Path, opts: EopParseOptions) -> Result<Self, EopError> {
        let bytes = read_limited(path, opts.max_bytes)?;
        Self::parse_leap_seconds(&bytes, opts)
    }

    /// Reads and parses a bounded regular `tai-utc.dat` file.
    ///
    /// # Errors
    ///
    /// Returns file-access, size and parser errors as described on
    /// [`LeapFile::from_path_leap_seconds`].
    pub fn from_path_tai_utc_dat(path: &Path, opts: EopParseOptions) -> Result<Self, EopError> {
        let bytes = read_limited(path, opts.max_bytes)?;
        Self::parse_tai_utc_dat(&bytes, opts)
    }

    /// Parsed leap entries.
    #[must_use]
    pub fn entries(&self) -> &[LeapEntry] {
        &self.entries
    }

    /// Table identifier.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Builds a validated [`LeapTable`] borrowing this file.
    ///
    /// # Errors
    ///
    /// Propagates [`LeapTable::new`] errors.
    pub fn table(&self) -> Result<LeapTable<'_>, TimeError> {
        LeapTable::new(&self.entries, &self.id)
    }
}
