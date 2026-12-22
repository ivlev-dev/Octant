//! Numerical ephemeris bank (`OCTNUM5`, `bank_kind = 2`).
//!
//! A numerical bank is a 256-byte little-endian header followed by regions
//! (descriptor tables, time tags, block indexes, auxiliary parameters and
//! coefficient/state data). Region offsets are relative to the start of the
//! bank; data/descriptor/time-tag/aux regions are 64-byte aligned, optional
//! block indexes are 8-byte aligned, and compact fixed records only need
//! 8-byte (native `f64`) alignment. All offsets are validated together with
//! every range, overlap, zero padding, finiteness and encoding-specific
//! invariant without allocating.

use crate::container::{
    F64Array, MAX_RECORDS_PER_BANK, Section, f64_plane_all_finite, read_f64, read_i32, read_u16,
    read_u32, read_u64,
};
use crate::error::DataError;
use crate::extension::{SUPPORTED_BANK_FEATURES_V6, validate_extension};
use crate::ids::NumericEncoding;

/// Magic bytes at the start of a numerical bank header.
pub const NUMERIC_BANK_MAGIC: [u8; 8] = *b"OCTNUM5\0";

/// Bank revision stored at offset 8 of a numerical bank header.
pub const NUMERIC_BANK_VERSION: u16 = 5;

/// Size in bytes of a numerical bank header.
pub const NUMERIC_BANK_HEADER_LEN: usize = 256;

/// Size in bytes of one descriptor in encoding 2 (`ChebTable`).
pub const NUMERIC_DESCRIPTOR_LEN: usize = 32;

/// Maximum number of Chebyshev coefficients per component/record.
pub const MAX_NUMERIC_COEFFICIENTS: usize = 64;

/// Minimum difference-line size (`DLSIZE = 4 * MAXDIM + 11`) accepted for
/// modified-difference-array banks (encoding 5, SPK types 1 and 21).
pub const MDA_MIN_DLSIZE: u16 = 71;

/// Maximum difference-line size (`DLSIZE = 4 * MAXDIM + 11`) accepted for
/// modified-difference-array banks (encoding 5, SPK types 1 and 21).
pub const MDA_MAX_DLSIZE: u16 = 111;

/// Minimum `MAXDIM` accepted for modified-difference-array banks.
pub const MDA_MIN_MAXDIM: u8 = 15;

/// Maximum `MAXDIM` accepted for modified-difference-array banks.
pub const MDA_MAX_MAXDIM: u8 = 25;

/// Julian date of J2000.0 (TDB), used to relate section validity windows to
/// MDA final epochs (seconds past J2000 TDB).
const JD_J2000: f64 = 2_451_545.0;

/// Seconds per Julian day.
const SECONDS_PER_DAY: f64 = 86_400.0;

/// Tolerance (seconds) for comparing MDA epochs with section validity dates.
///
/// Validity windows are stored as Julian dates while MDA epochs are seconds
/// past J2000; converting a Julian date back to seconds loses up to a few
/// tens of microseconds near J2000. The tolerance only absorbs that
/// representation round-trip noise.
const MDA_EPOCH_TOLERANCE_SEC: f64 = 1.0e-3;

/// Validated layout of an MDA bank (encoding 5, SPK types 1 and 21).
///
/// The difference-line size is `DLSIZE = 4 * MAXDIM + 11` with
/// `MAXDIM` in `15..=25`; the type is not stored separately, so type 1
/// (`MAXDIM = 15`, `DLSIZE = 71`) and type 21 (`MAXDIM` 15 through 25) share
/// this layout. The stored record stride is the exact payload size
/// `DLSIZE * 8` for compact v6 banks, with legacy 8-byte-aligned padded
/// strides accepted when the tail bytes are zero.
///
/// # Example
///
/// ```
/// use octant_data::MdaLayout;
///
/// let layout = MdaLayout::from_dlsize(71).expect("valid DLSIZE");
/// assert_eq!(layout.maxdim(), 15);
/// assert_eq!(layout.dlsize(), 71);
/// assert_eq!(layout.record_stride(), 71 * 8);
/// assert!(MdaLayout::from_dlsize(67).is_none()); // MAXDIM = 14
/// assert!(MdaLayout::from_dlsize(115).is_none()); // MAXDIM = 26
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MdaLayout {
    dlsize: u16,
    maxdim: u8,
    record_stride: u32,
}

impl MdaLayout {
    /// Builds the compact layout for a difference-line size `DLSIZE`.
    ///
    /// Returns `None` unless `DLSIZE` is in `71..=111`, congruent to `3`
    /// modulo `4` (so `MAXDIM = (DLSIZE - 11) / 4` is an integer in
    /// `15..=25`). The returned record stride is the exact payload length
    /// `DLSIZE * 8`.
    #[must_use]
    pub const fn from_dlsize(dlsize: u16) -> Option<Self> {
        if dlsize < MDA_MIN_DLSIZE || dlsize > MDA_MAX_DLSIZE || (dlsize - 11) % 4 != 0 {
            return None;
        }
        let maxdim = ((dlsize - 11) / 4) as u8;
        if maxdim < MDA_MIN_MAXDIM || maxdim > MDA_MAX_MAXDIM {
            return None;
        }
        Some(Self {
            dlsize,
            maxdim,
            record_stride: dlsize as u32 * 8,
        })
    }

    /// Builds a layout from a bank header, accepting a compact or
    /// 8-byte-aligned padded record stride of at least `DLSIZE * 8` bytes.
    fn from_header(dlsize: u16, record_stride: u32) -> Option<Self> {
        let mut layout = Self::from_dlsize(dlsize)?;
        let min_stride = layout.record_stride;
        if record_stride == 0 || record_stride % 8 != 0 || record_stride < min_stride {
            return None;
        }
        layout.record_stride = record_stride;
        Some(layout)
    }

    /// Returns `DLSIZE`, the number of `f64` values in one difference line.
    #[must_use]
    pub const fn dlsize(self) -> u16 {
        self.dlsize
    }

    /// Returns `MAXDIM = (DLSIZE - 11) / 4`, in `15..=25`.
    #[must_use]
    pub const fn maxdim(self) -> u8 {
        self.maxdim
    }

    /// Returns the validated record stride in bytes (at least `DLSIZE * 8`).
    #[must_use]
    pub const fn record_stride(self) -> u32 {
        self.record_stride
    }

    /// Returns the exact compact difference-line payload in bytes
    /// (`DLSIZE * 8`).
    #[must_use]
    pub const fn payload_len(self) -> usize {
        self.dlsize as usize * 8
    }
}

/// Numeric bank flag: uniform time grid (`grid_init_sec`/`grid_step_sec`).
pub const NUMERIC_FLAG_UNIFORM_GRID: u32 = 1 << 0;
/// Numeric bank flag: explicit velocity coefficients are stored.
pub const NUMERIC_FLAG_STORED_VELOCITY: u32 = 1 << 1;
/// Numeric bank flag: velocity is derived from the position polynomial.
pub const NUMERIC_FLAG_DERIVED_VELOCITY: u32 = 1 << 2;
/// Numeric bank flag: tabular Lagrange interpolation.
pub const NUMERIC_FLAG_LAGRANGE: u32 = 1 << 3;
/// Numeric bank flag: tabular interpolation using the SPKR18/SPKR19
/// boundary-truncated window semantics (`lsize`/`rsize` truncation instead of
/// SPKR08/SPKR09 window placement). Required on SPK type 18 subtype 1 and type
/// 19 subtype 1 Lagrange banks; also set on type 19 subtype 2 plain Hermite
/// banks. The name is retained for the type 18 subtype 1 case.
pub const NUMERIC_FLAG_LAGRANGE18: u32 = 1 << 8;
/// Descriptive alias for [`NUMERIC_FLAG_LAGRANGE18`].
pub const NUMERIC_FLAG_WINDOW18: u32 = NUMERIC_FLAG_LAGRANGE18;
/// Numeric bank flag: tabular Hermite interpolation with split components.
pub const NUMERIC_FLAG_SPLIT_HERMITE: u32 = 1 << 4;
/// Numeric bank flag: only velocity coefficients are stored (encoding 3).
pub const NUMERIC_FLAG_VELOCITY_ONLY: u32 = 1 << 5;
/// Numeric bank flag: an optional block index is present.
pub const NUMERIC_FLAG_HAS_BLOCK_INDEX: u32 = 1 << 6;
/// Numeric bank flag: scaled quantities are already normalised in km.
pub const NUMERIC_FLAG_NORMALIZED_KM: u32 = 1 << 7;
/// All defined numeric bank flag bits.
pub const NUMERIC_FLAGS_KNOWN: u32 = NUMERIC_FLAG_UNIFORM_GRID
    | NUMERIC_FLAG_STORED_VELOCITY
    | NUMERIC_FLAG_DERIVED_VELOCITY
    | NUMERIC_FLAG_LAGRANGE
    | NUMERIC_FLAG_SPLIT_HERMITE
    | NUMERIC_FLAG_VELOCITY_ONLY
    | NUMERIC_FLAG_HAS_BLOCK_INDEX
    | NUMERIC_FLAG_NORMALIZED_KM
    | NUMERIC_FLAG_LAGRANGE18;

const _: () = assert!(NUMERIC_FLAGS_KNOWN == 0x1ff);

/// Alignment helper.
fn align64(value: usize) -> Result<usize, DataError> {
    value
        .checked_add(63)
        .map(|value| value & !63)
        .ok_or(DataError::CorruptSection)
}

/// Validates a fixed-record stride for a payload of `payload` bytes.
///
/// The compact writer emits `stride == payload` (a multiple of 8 for every
/// fixed encoding). Legacy 64-byte-padded banks with `stride > payload` stay
/// accepted as long as the stride is still 8-byte aligned; every byte of the
/// per-record tail `[payload..stride)` must then be zero (validated by the
/// encoding loops and the chunked parallel path).
fn fixed_record_stride(record_stride: u32, payload: usize) -> Result<usize, DataError> {
    let stride = record_stride as usize;
    if stride == 0 || stride % 8 != 0 || stride < payload {
        return Err(DataError::CorruptSection);
    }
    Ok(stride)
}

/// A decoded and validated numerical bank.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NumericBank<'a> {
    bytes: &'a [u8],
    encoding: NumericEncoding,
    flags: u32,
    target: i32,
    center: i32,
    priority: u32,
    record_count: usize,
    data_off: usize,
    data_len: usize,
    grid_init_sec: f64,
    grid_step_sec: f64,
    grid_inv_step_sec: f64,
    pos_coeffs: u16,
    vel_coeffs: u16,
    component_count: u16,
    degree_or_window: u16,
    record_stride: u32,
    descriptor_stride: u32,
    descriptor_off: u64,
    time_tags_off: u64,
    index_off: u64,
    index_len: u64,
    aux_off: u64,
    gm_km3_s2: f64,
    dscale: f64,
    tscale: f64,
}

/// Header fields decoded without scanning the bank payload.
struct BankHeader {
    encoding: NumericEncoding,
    flags: u32,
    target: i32,
    center: i32,
    priority: u32,
    record_count: usize,
    data_off: u64,
    data_len: u64,
    grid_init_sec: f64,
    grid_step_sec: f64,
    grid_inv_step_sec: f64,
    pos_coeffs: u16,
    vel_coeffs: u16,
    component_count: u16,
    degree_or_window: u16,
    record_stride: u32,
    descriptor_stride: u32,
    descriptor_off: u64,
    time_tags_off: u64,
    index_off: u64,
    index_len: u64,
    aux_off: u64,
    gm_km3_s2: f64,
    dscale: f64,
    tscale: f64,
    ext_off: u64,
    ext_len: u64,
}

fn decode_header(section: &Section<'_>) -> Result<BankHeader, DataError> {
    let bytes = section.terms;
    let header = bytes
        .get(..NUMERIC_BANK_HEADER_LEN)
        .ok_or(DataError::CorruptSection)?;
    if header.get(..8) != Some(NUMERIC_BANK_MAGIC.as_slice()) {
        return Err(DataError::CorruptSection);
    }
    let version = read_u16(header, 8).ok_or(DataError::CorruptSection)?;
    if version != NUMERIC_BANK_VERSION {
        return Err(DataError::UnsupportedBankVersion { found: version });
    }
    if read_u16(header, 10) != Some(NUMERIC_BANK_HEADER_LEN as u16)
        || read_u16(header, 12) != Some(2)
    {
        return Err(DataError::CorruptSection);
    }
    let encoding_raw = read_u16(header, 14).ok_or(DataError::CorruptSection)?;
    let encoding =
        NumericEncoding::from_id(encoding_raw).ok_or(DataError::UnsupportedNumericEncoding {
            found: encoding_raw,
        })?;
    if section.bank_mode_id() != encoding_raw {
        return Err(DataError::BadBankMode {
            found: section.bank_mode_id() as u8,
        });
    }
    if section.kind != encoding.series_kind().id() {
        return Err(DataError::UnsupportedSeriesKind {
            found: section.kind,
        });
    }
    let flags = read_u32(header, 16).ok_or(DataError::CorruptSection)?;
    if flags & !NUMERIC_FLAGS_KNOWN != 0 {
        return Err(DataError::BadBankFlags {
            found: u64::from(flags),
        });
    }
    let target = read_i32(header, 20).ok_or(DataError::CorruptSection)?;
    let center = read_i32(header, 24).ok_or(DataError::CorruptSection)?;
    if target == center {
        return Err(DataError::CorruptSection);
    }
    if target != section.target || center != section.center {
        return Err(DataError::CorruptSection);
    }
    let priority = read_u32(header, 28).ok_or(DataError::CorruptSection)?;

    let bank_len_raw = read_u64(header, 32).ok_or(DataError::CorruptSection)?;
    if bank_len_raw != bytes.len() as u64 || bytes.len() % 64 != 0 {
        return Err(DataError::CorruptSection);
    }
    if bytes.len() < NUMERIC_BANK_HEADER_LEN {
        return Err(DataError::CorruptSection);
    }
    let record_count_raw = read_u64(header, 40).ok_or(DataError::CorruptSection)?;
    if record_count_raw == 0
        || record_count_raw > MAX_RECORDS_PER_BANK
        || section.term_count != record_count_raw
    {
        return Err(DataError::CorruptSection);
    }
    let record_count = usize::try_from(record_count_raw).map_err(|_| DataError::CorruptSection)?;

    let data_off = read_u64(header, 48).ok_or(DataError::CorruptSection)?;
    let data_len = read_u64(header, 56).ok_or(DataError::CorruptSection)?;
    let grid_init_sec = read_f64(header, 64).ok_or(DataError::CorruptSection)?;
    let grid_step_sec = read_f64(header, 72).ok_or(DataError::CorruptSection)?;
    let grid_inv_step_sec = read_f64(header, 80).ok_or(DataError::CorruptSection)?;
    if !grid_init_sec.is_finite() || !grid_step_sec.is_finite() || !grid_inv_step_sec.is_finite() {
        return Err(DataError::CorruptSection);
    }
    let pos_coeffs = read_u16(header, 88).ok_or(DataError::CorruptSection)?;
    let vel_coeffs = read_u16(header, 90).ok_or(DataError::CorruptSection)?;
    let component_count = read_u16(header, 92).ok_or(DataError::CorruptSection)?;
    let degree_or_window = read_u16(header, 94).ok_or(DataError::CorruptSection)?;
    let record_stride = read_u32(header, 96).ok_or(DataError::CorruptSection)?;
    let descriptor_stride = read_u32(header, 100).ok_or(DataError::CorruptSection)?;
    let descriptor_off = read_u64(header, 104).ok_or(DataError::CorruptSection)?;
    let time_tags_off = read_u64(header, 112).ok_or(DataError::CorruptSection)?;
    let index_off = read_u64(header, 120).ok_or(DataError::CorruptSection)?;
    let index_len = read_u64(header, 128).ok_or(DataError::CorruptSection)?;
    let aux_off = read_u64(header, 136).ok_or(DataError::CorruptSection)?;
    let gm_km3_s2 = read_f64(header, 144).ok_or(DataError::CorruptSection)?;
    let dscale = read_f64(header, 152).ok_or(DataError::CorruptSection)?;
    let tscale = read_f64(header, 160).ok_or(DataError::CorruptSection)?;
    if !gm_km3_s2.is_finite() || !dscale.is_finite() || !tscale.is_finite() {
        return Err(DataError::CorruptSection);
    }
    let ext_off = read_u64(header, 168).ok_or(DataError::CorruptSection)?;
    let ext_len = read_u64(header, 176).ok_or(DataError::CorruptSection)?;
    let required_features = read_u64(header, 184).ok_or(DataError::CorruptSection)?;
    let unsupported = required_features & !SUPPORTED_BANK_FEATURES_V6;
    if unsupported != 0 {
        return Err(DataError::UnsupportedFeature {
            feature: unsupported,
        });
    }
    if header
        .get(192..NUMERIC_BANK_HEADER_LEN)
        .is_none_or(|reserved| reserved.iter().any(|byte| *byte != 0))
    {
        return Err(DataError::CorruptSection);
    }

    if data_off != 0 && data_off % 64 != 0
        || descriptor_off != 0 && descriptor_off % 64 != 0
        || time_tags_off != 0 && time_tags_off % 64 != 0
        || index_off != 0 && index_off % 8 != 0
        || aux_off != 0 && aux_off % 8 != 0
    {
        return Err(DataError::Unaligned);
    }
    if descriptor_stride != 0 && descriptor_stride != NUMERIC_DESCRIPTOR_LEN as u32 {
        return Err(DataError::CorruptSection);
    }
    if (index_off == 0) != (index_len == 0) || index_len % 8 != 0 {
        return Err(DataError::CorruptSection);
    }
    if (flags & NUMERIC_FLAG_HAS_BLOCK_INDEX != 0) != (index_len != 0) {
        return Err(DataError::CorruptSection);
    }

    Ok(BankHeader {
        encoding,
        flags,
        target,
        center,
        priority,
        record_count,
        data_off,
        data_len,
        grid_init_sec,
        grid_step_sec,
        grid_inv_step_sec,
        pos_coeffs,
        vel_coeffs,
        component_count,
        degree_or_window,
        record_stride,
        descriptor_stride,
        descriptor_off,
        time_tags_off,
        index_off,
        index_len,
        aux_off,
        gm_km3_s2,
        dscale,
        tscale,
        ext_off,
        ext_len,
    })
}

fn to_usize(value: u64) -> Result<usize, DataError> {
    usize::try_from(value).map_err(|_| DataError::CorruptSection)
}

fn checked_region(bytes_len: usize, offset: u64, len: usize) -> Result<(usize, usize), DataError> {
    let start = to_usize(offset)?;
    let end = start.checked_add(len).ok_or(DataError::CorruptSection)?;
    if end > bytes_len {
        return Err(DataError::CorruptSection);
    }
    Ok((start, end))
}

/// Small fixed-capacity range registry for allocation-free layout validation.
struct Ranges {
    entries: [(usize, usize); 16],
    used: usize,
}

impl Ranges {
    fn new() -> Self {
        Self {
            entries: [(0, 0); 16],
            used: 0,
        }
    }

    fn push(&mut self, start: usize, end: usize) -> Result<(), DataError> {
        if start > end {
            return Err(DataError::CorruptSection);
        }
        for &(existing_start, existing_end) in &self.entries[..self.used] {
            if start < existing_end && existing_start < end {
                return Err(DataError::CorruptSection);
            }
        }
        let slot = self
            .entries
            .get_mut(self.used)
            .ok_or(DataError::CorruptSection)?;
        *slot = (start, end);
        self.used += 1;
        Ok(())
    }

    /// Verifies that every byte outside the registered ranges is zero.
    fn check_gaps_zero(&self, bytes: &[u8]) -> Result<(), DataError> {
        let mut sorted = [(0_usize, 0_usize); 16];
        sorted[..self.used].copy_from_slice(&self.entries[..self.used]);
        let slice = &mut sorted[..self.used];
        // Insertion sort (at most 16 entries, no allocation).
        for i in 1..slice.len() {
            let mut j = i;
            while j > 0 && slice[j - 1].0 > slice[j].0 {
                slice.swap(j - 1, j);
                j -= 1;
            }
        }
        let mut cursor = 0_usize;
        for &(start, end) in slice.iter() {
            if start < cursor || end > bytes.len() {
                return Err(DataError::CorruptSection);
            }
            if bytes[cursor..start].iter().any(|byte| *byte != 0) {
                return Err(DataError::CorruptSection);
            }
            cursor = end.max(cursor);
        }
        if bytes[cursor..].iter().any(|byte| *byte != 0) {
            return Err(DataError::CorruptSection);
        }
        Ok(())
    }
}

fn corrupt_if(condition: bool) -> Result<(), DataError> {
    if condition {
        Err(DataError::CorruptSection)
    } else {
        Ok(())
    }
}

fn validate_uniform_grid(bank: &BankHeader) -> Result<(), DataError> {
    if bank.grid_step_sec <= 0.0 || bank.grid_inv_step_sec <= 0.0 {
        return Err(DataError::CorruptSection);
    }
    let product = bank.grid_step_sec * bank.grid_inv_step_sec;
    if !product.is_finite() || (product - 1.0).abs() > 1e-6 * product.abs().max(1.0) {
        return Err(DataError::CorruptSection);
    }
    Ok(())
}

fn read_f64_array(bytes: &[u8], start: usize, len: usize) -> Result<F64Array<'_>, DataError> {
    let end = start.checked_add(len).ok_or(DataError::CorruptSection)?;
    let slice = bytes.get(start..end).ok_or(DataError::CorruptSection)?;
    Ok(F64Array::new(slice))
}

fn check_finite_slice(bytes: &[u8], start: usize, len: usize) -> Result<(), DataError> {
    let array = read_f64_array(bytes, start, len)?;
    if f64_plane_all_finite(array) {
        Ok(())
    } else {
        Err(DataError::CorruptSection)
    }
}

/// Returns whether the `[start..end)` byte range exists and is all zero.
fn slice_is_zero(bytes: &[u8], start: usize, end: usize) -> bool {
    bytes
        .get(start..end)
        .is_some_and(|slice| !slice.iter().any(|byte| *byte != 0))
}

/// Returns whether the chunked parallel record-plane path should run for a
/// bank of `record_count` records of `stride` bytes.
///
/// Chunking is only used inside the already-parallel container path when the
/// container has fewer sections than twice the worker count (a few very large
/// banks would otherwise leave most of the pool idle), for banks of at least
/// 1 MiB and with more than one worker. All sequential/small/no-parallel
/// builds return `false`, keeping the exact allocation-free sequential loop.
#[cfg(all(feature = "std", feature = "parallel"))]
fn record_payloads_parallel_enabled(
    record_count: usize,
    stride: usize,
    allow_parallel: bool,
) -> bool {
    const PARALLEL_RECORD_MIN_BYTES: usize = 1024 * 1024;
    allow_parallel
        && record_count
            .checked_mul(stride)
            .is_some_and(|len| len >= PARALLEL_RECORD_MIN_BYTES)
        && rayon::current_num_threads() > 1
}

#[cfg(not(all(feature = "std", feature = "parallel")))]
#[inline(always)]
fn record_payloads_parallel_enabled(
    _record_count: usize,
    _stride: usize,
    _allow_parallel: bool,
) -> bool {
    false
}

/// Chunked parallel validation of fixed-stride coefficient records.
///
/// A chunk first checks its whole contiguous byte range (payload plus zero
/// padding are all finite; padding is re-checked for zero below) with the
/// vectorised finite scan, then checks every record's zero padding. Every
/// error here is [`DataError::CorruptSection`]; the failing chunk with the
/// lowest byte offset is reported, so the outcome is deterministic and
/// matches the sequential error kind and priority.
#[cfg(all(feature = "std", feature = "parallel"))]
fn validate_record_payloads_parallel(
    bytes: &[u8],
    data_start: usize,
    record_count: usize,
    stride: usize,
    payload_len: usize,
) -> Result<(), DataError> {
    crate::container::ensure_parallel_pool();
    use rayon::prelude::*;
    let threads = rayon::current_num_threads();
    let target_chunks = threads.saturating_mul(4).max(2);
    let chunk_records = record_count.div_ceil(target_chunks).max(1);
    let chunk_count = record_count.div_ceil(chunk_records);
    let first_error = (0..chunk_count)
        .into_par_iter()
        .filter_map(|chunk| {
            let start_record = chunk * chunk_records;
            let end_record = (start_record + chunk_records).min(record_count);
            let chunk_start = data_start.checked_add(start_record.checked_mul(stride)?)?;
            let chunk_len = end_record.checked_sub(start_record)?.checked_mul(stride)?;
            let chunk_end = chunk_start.checked_add(chunk_len)?;
            let Some(chunk_bytes) = bytes.get(chunk_start..chunk_end) else {
                return Some((chunk_start, DataError::CorruptSection));
            };
            if !f64_plane_all_finite(F64Array::new(chunk_bytes)) {
                return Some((chunk_start, DataError::CorruptSection));
            }
            if payload_len < stride {
                for index in start_record..end_record {
                    let Some(record_start) = data_start.checked_add(index.checked_mul(stride)?)
                    else {
                        return Some((chunk_start, DataError::CorruptSection));
                    };
                    let Some(tail_start) = record_start.checked_add(payload_len) else {
                        return Some((chunk_start, DataError::CorruptSection));
                    };
                    let Some(tail_end) = record_start.checked_add(stride) else {
                        return Some((chunk_start, DataError::CorruptSection));
                    };
                    if !slice_is_zero(bytes, tail_start, tail_end) {
                        return Some((tail_start, DataError::CorruptSection));
                    }
                }
            }
            None
        })
        .min_by_key(|(offset, _)| *offset);
    if let Some((_, error)) = first_error {
        return Err(error);
    }
    Ok(())
}

#[cfg(not(all(feature = "std", feature = "parallel")))]
#[inline(always)]
fn validate_record_payloads_parallel(
    _bytes: &[u8],
    _data_start: usize,
    _record_count: usize,
    _stride: usize,
    _payload_len: usize,
) -> Result<(), DataError> {
    Ok(())
}

/// Returns whether the chunked parallel contiguous finite scan should run.
#[cfg(all(feature = "std", feature = "parallel"))]
#[inline]
fn finite_region_parallel_enabled(len: usize, allow_parallel: bool) -> bool {
    const PARALLEL_REGION_MIN_BYTES: usize = 1024 * 1024;
    allow_parallel
        && len >= PARALLEL_REGION_MIN_BYTES
        && len % 8 == 0
        && rayon::current_num_threads() > 1
}

#[cfg(not(all(feature = "std", feature = "parallel")))]
#[inline(always)]
fn finite_region_parallel_enabled(_len: usize, _allow_parallel: bool) -> bool {
    false
}

/// Split a contiguous finite `f64` region on 8-byte boundaries across the
/// current rayon pool; lowest failing chunk offset wins deterministically.
#[cfg(all(feature = "std", feature = "parallel"))]
fn validate_finite_region_parallel(
    bytes: &[u8],
    start: usize,
    len: usize,
) -> Result<(), DataError> {
    crate::container::ensure_parallel_pool();
    use rayon::prelude::*;
    let end = start.checked_add(len).ok_or(DataError::CorruptSection)?;
    if end > bytes.len() || len % 8 != 0 {
        return Err(DataError::CorruptSection);
    }
    let threads = rayon::current_num_threads();
    let elements = len / 8;
    let target_chunks = threads.saturating_mul(4).max(2);
    let chunk_elements = elements.div_ceil(target_chunks).max(1);
    let chunk_count = elements.div_ceil(chunk_elements);
    let first_error = (0..chunk_count)
        .into_par_iter()
        .filter_map(|chunk| {
            let chunk_start =
                start.checked_add(chunk.checked_mul(chunk_elements)?.checked_mul(8)?)?;
            let remaining = elements.checked_sub(chunk.checked_mul(chunk_elements)?)?;
            let take = remaining.min(chunk_elements).checked_mul(8)?;
            let Some(slice) = bytes.get(chunk_start..chunk_start.checked_add(take)?) else {
                return Some((chunk_start, DataError::CorruptSection));
            };
            if f64_plane_all_finite(F64Array::new(slice)) {
                None
            } else {
                Some((chunk_start, DataError::CorruptSection))
            }
        })
        .min_by_key(|(offset, _)| *offset);
    if let Some((_, error)) = first_error {
        return Err(error);
    }
    Ok(())
}

#[cfg(not(all(feature = "std", feature = "parallel")))]
#[inline(always)]
fn validate_finite_region_parallel(
    _bytes: &[u8],
    _start: usize,
    _len: usize,
) -> Result<(), DataError> {
    Ok(())
}

/// Validates an array of `n` ascending finite time tags at `offset`.
///
/// Returns the bank-relative `[start, end)` byte range of the tags.
fn validate_time_tags(
    bytes: &[u8],
    offset: u64,
    count: usize,
    ranges: &mut Ranges,
) -> Result<(usize, usize), DataError> {
    if offset == 0 || offset % 64 != 0 {
        return Err(DataError::CorruptSection);
    }
    let len = count.checked_mul(8).ok_or(DataError::CorruptSection)?;
    let (start, end) = checked_region(bytes.len(), offset, len)?;
    if start < NUMERIC_BANK_HEADER_LEN {
        return Err(DataError::CorruptSection);
    }
    let tags = read_f64_array(bytes, start, len)?;
    let mut previous: Option<f64> = None;
    for value in tags.iter() {
        if !value.is_finite() {
            return Err(DataError::CorruptSection);
        }
        if let Some(previous) = previous {
            if value <= previous {
                return Err(DataError::CorruptSection);
            }
        }
        previous = Some(value);
    }
    ranges.push(start, end)?;
    Ok((start, end))
}

/// Validates the optional block index against block-maximum epochs/tags.
fn validate_block_index(
    bytes: &[u8],
    offset: u64,
    index_len: u64,
    record_count: usize,
    expected: impl Fn(usize) -> Option<f64>,
    ranges: &mut Ranges,
) -> Result<(), DataError> {
    let blocks = record_count.div_ceil(64);
    let expected_len = blocks.checked_mul(8).ok_or(DataError::CorruptSection)?;
    if index_len != expected_len as u64 || offset == 0 || offset % 8 != 0 {
        return Err(DataError::CorruptSection);
    }
    let (start, end) = checked_region(bytes.len(), offset, expected_len)?;
    if start < NUMERIC_BANK_HEADER_LEN {
        return Err(DataError::CorruptSection);
    }
    let index = read_f64_array(bytes, start, expected_len)?;
    for block in 0..blocks {
        let expected = expected(block).ok_or(DataError::CorruptSection)?;
        let value = index.get(block).ok_or(DataError::CorruptSection)?;
        if !expected.is_finite()
            || !value.is_finite()
            || (value - expected).abs() > 1e-9 * expected.abs().max(1.0)
        {
            return Err(DataError::CorruptSection);
        }
    }
    ranges.push(start, end)
}

fn validate_block_index_absent(
    index_off: u64,
    index_len: u64,
    flags: u32,
) -> Result<(), DataError> {
    if flags & NUMERIC_FLAG_HAS_BLOCK_INDEX != 0 || index_off != 0 || index_len != 0 {
        return Err(DataError::CorruptSection);
    }
    Ok(())
}

/// Validates a numeric bank fully.
pub(crate) fn parse_numeric_bank<'a>(
    section: &Section<'a>,
    chunk_parallel: bool,
) -> Result<NumericBank<'a>, DataError> {
    let header = decode_header(section)?;
    let bytes = section.terms;
    let mut ranges = Ranges::new();
    ranges.push(0, NUMERIC_BANK_HEADER_LEN)?;
    if let Some((start, end)) = validate_extension(
        bytes,
        header.ext_off,
        header.ext_len,
        NUMERIC_BANK_HEADER_LEN,
    )? {
        ranges
            .push(start, end)
            .map_err(|_| DataError::CorruptExtension)?;
    }

    let bank = match header.encoding {
        NumericEncoding::ChebUniformFixed => {
            validate_cheb_uniform_fixed(section, &header, &mut ranges, chunk_parallel)?
        }
        NumericEncoding::ChebTable => validate_cheb_table(section, &header, &mut ranges)?,
        NumericEncoding::ChebVelocity => {
            validate_cheb_velocity(section, &header, &mut ranges, chunk_parallel)?
        }
        NumericEncoding::Tabular => {
            validate_tabular(section, &header, &mut ranges, chunk_parallel)?
        }
        NumericEncoding::Mda => validate_mda(section, &header, &mut ranges, chunk_parallel)?,
        NumericEncoding::Kepler => validate_kepler(section, &header, &mut ranges, chunk_parallel)?,
        NumericEncoding::Elements => validate_elements(section, &header, &mut ranges)?,
    };

    ranges.check_gaps_zero(bytes)?;
    Ok(bank)
}

fn finish_bank<'a>(
    section: &Section<'a>,
    header: &BankHeader,
    data_off: u64,
    data_len: usize,
    data_region: Option<(usize, usize)>,
    ranges: &mut Ranges,
) -> Result<NumericBank<'a>, DataError> {
    if let Some((start, end)) = data_region {
        ranges.push(start, end)?;
    }
    Ok(NumericBank {
        bytes: section.terms,
        encoding: header.encoding,
        flags: header.flags,
        target: header.target,
        center: header.center,
        priority: header.priority,
        record_count: header.record_count,
        data_off: to_usize(data_off)?,
        data_len,
        grid_init_sec: header.grid_init_sec,
        grid_step_sec: header.grid_step_sec,
        grid_inv_step_sec: header.grid_inv_step_sec,
        pos_coeffs: header.pos_coeffs,
        vel_coeffs: header.vel_coeffs,
        component_count: header.component_count,
        degree_or_window: header.degree_or_window,
        record_stride: header.record_stride,
        descriptor_stride: header.descriptor_stride,
        descriptor_off: header.descriptor_off,
        time_tags_off: header.time_tags_off,
        index_off: header.index_off,
        index_len: header.index_len,
        aux_off: header.aux_off,
        gm_km3_s2: header.gm_km3_s2,
        dscale: header.dscale,
        tscale: header.tscale,
    })
}

fn require_zero_offsets(fields: &[u64]) -> Result<(), DataError> {
    if fields.iter().any(|value| *value != 0) {
        return Err(DataError::CorruptSection);
    }
    Ok(())
}

fn validate_cheb_uniform_fixed<'a>(
    section: &Section<'a>,
    header: &BankHeader,
    ranges: &mut Ranges,
    chunk_parallel: bool,
) -> Result<NumericBank<'a>, DataError> {
    const ALLOWED: u32 =
        NUMERIC_FLAG_UNIFORM_GRID | NUMERIC_FLAG_STORED_VELOCITY | NUMERIC_FLAG_DERIVED_VELOCITY;
    if header.flags & !ALLOWED != 0 || header.flags & NUMERIC_FLAG_UNIFORM_GRID == 0 {
        return Err(DataError::BadBankFlags {
            found: u64::from(header.flags),
        });
    }
    let stored = header.flags & NUMERIC_FLAG_STORED_VELOCITY != 0;
    let derived = header.flags & NUMERIC_FLAG_DERIVED_VELOCITY != 0;
    if stored == derived {
        return Err(DataError::BadBankFlags {
            found: u64::from(header.flags),
        });
    }
    let kp = usize::from(header.pos_coeffs);
    if kp == 0 || kp > MAX_NUMERIC_COEFFICIENTS {
        return Err(DataError::CorruptSection);
    }
    if header.component_count != 3 {
        return Err(DataError::CorruptSection);
    }
    if stored {
        corrupt_if(usize::from(header.vel_coeffs) != kp)?;
    } else {
        corrupt_if(header.vel_coeffs != 0)?;
    }
    validate_uniform_grid(header)?;
    require_zero_offsets(&[
        header.descriptor_off,
        header.time_tags_off,
        header.index_off,
        header.index_len,
        header.aux_off,
    ])?;
    corrupt_if(header.descriptor_stride != 0)?;

    let payload = 3_usize
        .checked_mul(kp)
        .and_then(|count| count.checked_mul(8))
        .ok_or(DataError::CorruptSection)?;
    let full_payload = if stored {
        payload.checked_mul(2).ok_or(DataError::CorruptSection)?
    } else {
        payload
    };
    let stride = fixed_record_stride(header.record_stride, full_payload)?;
    corrupt_if(header.data_off == 0 || header.data_len == 0)?;
    let data_len = header
        .record_count
        .checked_mul(stride)
        .ok_or(DataError::CorruptSection)?;
    corrupt_if(usize::try_from(header.data_len).ok() != Some(data_len))?;
    let (data_start, data_end) = checked_region(bytes_len(section), header.data_off, data_len)?;
    if data_start < NUMERIC_BANK_HEADER_LEN {
        return Err(DataError::CorruptSection);
    }
    let _ = chunk_parallel;
    if record_payloads_parallel_enabled(header.record_count, stride, chunk_parallel) {
        validate_record_payloads_parallel(
            section.terms,
            data_start,
            header.record_count,
            stride,
            full_payload,
        )?;
    } else {
        for index in 0..header.record_count {
            let record_start = data_start
                .checked_add(index.checked_mul(stride).ok_or(DataError::CorruptSection)?)
                .ok_or(DataError::CorruptSection)?;
            check_finite_slice(section.terms, record_start, full_payload)?;
            let tail_start = record_start
                .checked_add(full_payload)
                .ok_or(DataError::CorruptSection)?;
            let tail_end = record_start
                .checked_add(stride)
                .ok_or(DataError::CorruptSection)?;
            if section
                .terms
                .get(tail_start..tail_end)
                .is_none_or(|tail| tail.iter().any(|byte| *byte != 0))
            {
                return Err(DataError::CorruptSection);
            }
        }
    }
    finish_bank(
        section,
        header,
        header.data_off,
        data_len,
        Some((data_start, data_end)),
        ranges,
    )
}

fn bytes_len(section: &Section<'_>) -> usize {
    section.terms.len()
}

struct DescriptorInfo {
    midpoint: f64,
    radius: f64,
    coeff_off: usize,
    pos_count: usize,
    vel_count: usize,
    stored_velocity: bool,
}

fn descriptor_at(
    section: &Section<'_>,
    header: &BankHeader,
    index: usize,
) -> Result<DescriptorInfo, DataError> {
    let desc_start = to_usize(header.descriptor_off)?
        .checked_add(
            index
                .checked_mul(NUMERIC_DESCRIPTOR_LEN)
                .ok_or(DataError::CorruptSection)?,
        )
        .ok_or(DataError::CorruptSection)?;
    let descriptor = section
        .terms
        .get(
            desc_start
                ..desc_start
                    .checked_add(NUMERIC_DESCRIPTOR_LEN)
                    .ok_or(DataError::CorruptSection)?,
        )
        .ok_or(DataError::CorruptSection)?;
    let midpoint = read_f64(descriptor, 0).ok_or(DataError::CorruptSection)?;
    let radius = read_f64(descriptor, 8).ok_or(DataError::CorruptSection)?;
    if !midpoint.is_finite() || !radius.is_finite() || radius <= 0.0 {
        return Err(DataError::CorruptSection);
    }
    let start = midpoint - radius;
    let end = midpoint + radius;
    if !start.is_finite() || !end.is_finite() || start >= end {
        return Err(DataError::CorruptSection);
    }
    let coeff_off = to_usize(read_u64(descriptor, 16).ok_or(DataError::CorruptSection)?)?;
    if coeff_off % 64 != 0 {
        return Err(DataError::Unaligned);
    }
    let pos_count = usize::from(read_u16(descriptor, 24).ok_or(DataError::CorruptSection)?);
    let vel_count = usize::from(read_u16(descriptor, 26).ok_or(DataError::CorruptSection)?);
    if pos_count == 0 || pos_count > MAX_NUMERIC_COEFFICIENTS {
        return Err(DataError::CorruptSection);
    }
    let flags = *descriptor.get(28).ok_or(DataError::CorruptSection)?;
    if flags & !1 != 0 {
        return Err(DataError::CorruptSection);
    }
    let stored_velocity = flags & 1 != 0;
    if stored_velocity {
        corrupt_if(vel_count != pos_count)?;
    } else {
        corrupt_if(vel_count != 0)?;
    }
    if descriptor
        .get(29..NUMERIC_DESCRIPTOR_LEN)
        .is_none_or(|reserved| reserved.iter().any(|byte| *byte != 0))
    {
        return Err(DataError::CorruptSection);
    }
    Ok(DescriptorInfo {
        midpoint,
        radius,
        coeff_off,
        pos_count,
        vel_count,
        stored_velocity,
    })
}

fn validate_cheb_table<'a>(
    section: &Section<'a>,
    header: &BankHeader,
    ranges: &mut Ranges,
) -> Result<NumericBank<'a>, DataError> {
    const ALLOWED: u32 = NUMERIC_FLAG_HAS_BLOCK_INDEX;
    if header.flags & !ALLOWED != 0 {
        return Err(DataError::BadBankFlags {
            found: u64::from(header.flags),
        });
    }
    if header.descriptor_stride != NUMERIC_DESCRIPTOR_LEN as u32
        || header.descriptor_off == 0
        || header.record_stride != 0
    {
        return Err(DataError::CorruptSection);
    }
    require_zero_offsets(&[
        header.data_off,
        header.data_len,
        header.time_tags_off,
        header.aux_off,
    ])?;

    let desc_len = header
        .record_count
        .checked_mul(NUMERIC_DESCRIPTOR_LEN)
        .ok_or(DataError::CorruptSection)?;
    let (desc_start, desc_end) =
        checked_region(bytes_len(section), header.descriptor_off, desc_len)?;
    if desc_start < NUMERIC_BANK_HEADER_LEN {
        return Err(DataError::CorruptSection);
    }

    let mut previous_end: Option<f64> = None;
    let mut previous_coeff_end = desc_end;
    let mut first_coeff: Option<usize> = None;
    let mut last_coeff_end = desc_end;
    for index in 0..header.record_count {
        let descriptor = descriptor_at(section, header, index)?;
        let start = descriptor.midpoint - descriptor.radius;
        let end = descriptor.midpoint + descriptor.radius;
        match previous_end {
            None => {}
            Some(previous) if start < previous => return Err(DataError::CorruptSection),
            Some(_) => {}
        }
        previous_end = Some(end);

        if descriptor.coeff_off < previous_coeff_end {
            return Err(DataError::CorruptSection);
        }
        if section
            .terms
            .get(previous_coeff_end..descriptor.coeff_off)
            .is_none_or(|gap| gap.iter().any(|byte| *byte != 0))
        {
            return Err(DataError::CorruptSection);
        }
        let payload_count = 3_usize
            .checked_mul(descriptor.pos_count + descriptor.vel_count)
            .ok_or(DataError::CorruptSection)?;
        let payload_len = payload_count
            .checked_mul(8)
            .ok_or(DataError::CorruptSection)?;
        let coeff_end = descriptor
            .coeff_off
            .checked_add(payload_len)
            .ok_or(DataError::CorruptSection)?;
        if coeff_end > section.terms.len() {
            return Err(DataError::CorruptSection);
        }
        check_finite_slice(section.terms, descriptor.coeff_off, payload_len)?;
        first_coeff.get_or_insert(descriptor.coeff_off);
        last_coeff_end = coeff_end;
        previous_coeff_end = coeff_end;
        let _ = (descriptor.stored_velocity, descriptor.vel_count);
    }
    ranges.push(desc_start, desc_end)?;
    if let Some(first) = first_coeff {
        ranges.push(first, last_coeff_end)?;
    }
    // Ensure padding after the final coefficient plane to the bank end is zero
    // via the global gap check; verify trailing zero tail before any later
    // region by treating it as a gap. Also ensure the coefficient planes end
    // within the bank (checked above).

    if header.flags & NUMERIC_FLAG_HAS_BLOCK_INDEX != 0 {
        validate_block_index(
            section.terms,
            header.index_off,
            header.index_len,
            header.record_count,
            |block| {
                let last = ((block + 1) * 64).min(header.record_count) - 1;
                let desc = descriptor_at(section, header, last).ok()?;
                Some(desc.midpoint + desc.radius)
            },
            ranges,
        )?;
    } else {
        validate_block_index_absent(header.index_off, header.index_len, header.flags)?;
    }

    finish_bank(section, header, 0, 0, None, ranges)
}

fn validate_cheb_velocity<'a>(
    section: &Section<'a>,
    header: &BankHeader,
    ranges: &mut Ranges,
    chunk_parallel: bool,
) -> Result<NumericBank<'a>, DataError> {
    const ALLOWED: u32 =
        NUMERIC_FLAG_UNIFORM_GRID | NUMERIC_FLAG_VELOCITY_ONLY | NUMERIC_FLAG_NORMALIZED_KM;
    if header.flags & !ALLOWED != 0
        || header.flags & NUMERIC_FLAG_UNIFORM_GRID == 0
        || header.flags & NUMERIC_FLAG_VELOCITY_ONLY == 0
    {
        return Err(DataError::BadBankFlags {
            found: u64::from(header.flags),
        });
    }
    let k = usize::from(header.pos_coeffs);
    if k == 0
        || k > MAX_NUMERIC_COEFFICIENTS
        || header.vel_coeffs != 0
        || header.component_count != 3
    {
        return Err(DataError::CorruptSection);
    }
    validate_uniform_grid(header)?;
    if header.flags & NUMERIC_FLAG_NORMALIZED_KM == 0 {
        corrupt_if(header.dscale <= 0.0 || header.tscale <= 0.0)?;
    }
    require_zero_offsets(&[
        header.descriptor_off,
        header.time_tags_off,
        header.index_off,
        header.index_len,
        header.aux_off,
    ])?;
    corrupt_if(header.descriptor_stride != 0)?;

    let payload = 3_usize
        .checked_mul(k.checked_add(1).ok_or(DataError::CorruptSection)?)
        .and_then(|count| count.checked_mul(8))
        .ok_or(DataError::CorruptSection)?;
    let stride = fixed_record_stride(header.record_stride, payload)?;
    corrupt_if(header.data_off == 0 || header.data_len == 0)?;
    let data_len = header
        .record_count
        .checked_mul(stride)
        .ok_or(DataError::CorruptSection)?;
    corrupt_if(usize::try_from(header.data_len).ok() != Some(data_len))?;
    let (data_start, data_end) = checked_region(bytes_len(section), header.data_off, data_len)?;
    if data_start < NUMERIC_BANK_HEADER_LEN {
        return Err(DataError::CorruptSection);
    }
    let _ = chunk_parallel;
    if record_payloads_parallel_enabled(header.record_count, stride, chunk_parallel) {
        validate_record_payloads_parallel(
            section.terms,
            data_start,
            header.record_count,
            stride,
            payload,
        )?;
    } else {
        for index in 0..header.record_count {
            let record_start = data_start
                .checked_add(index.checked_mul(stride).ok_or(DataError::CorruptSection)?)
                .ok_or(DataError::CorruptSection)?;
            check_finite_slice(section.terms, record_start, payload)?;
            let tail_start = record_start
                .checked_add(payload)
                .ok_or(DataError::CorruptSection)?;
            let tail_end = record_start
                .checked_add(stride)
                .ok_or(DataError::CorruptSection)?;
            if section
                .terms
                .get(tail_start..tail_end)
                .is_none_or(|tail| tail.iter().any(|byte| *byte != 0))
            {
                return Err(DataError::CorruptSection);
            }
        }
    }
    finish_bank(
        section,
        header,
        header.data_off,
        data_len,
        Some((data_start, data_end)),
        ranges,
    )
}

struct TimeLayout {
    tags_start: Option<usize>,
}

fn validate_times(
    section: &Section<'_>,
    header: &BankHeader,
    ranges: &mut Ranges,
) -> Result<TimeLayout, DataError> {
    if header.flags & NUMERIC_FLAG_UNIFORM_GRID != 0 {
        validate_uniform_grid(header)?;
        if header.time_tags_off != 0 {
            return Err(DataError::CorruptSection);
        }
        Ok(TimeLayout { tags_start: None })
    } else {
        let _ = validate_time_tags(
            section.terms,
            header.time_tags_off,
            header.record_count,
            ranges,
        )?;
        Ok(TimeLayout {
            tags_start: Some(to_usize(header.time_tags_off)?),
        })
    }
}

fn epoch_at(header: &BankHeader, layout: &TimeLayout, bytes: &[u8], index: usize) -> Option<f64> {
    if index >= header.record_count {
        return None;
    }
    if let Some(start) = layout.tags_start {
        read_f64(bytes, start.checked_add(index.checked_mul(8)?)?)
    } else {
        Some(header.grid_init_sec + index as f64 * header.grid_step_sec)
    }
}

fn validate_soa_planes(
    section: &Section<'_>,
    header: &BankHeader,
    ranges: &mut Ranges,
    chunk_parallel: bool,
) -> Result<(usize, usize), DataError> {
    let n = header.record_count;
    let plane_size = align64(n.checked_mul(8).ok_or(DataError::CorruptSection)?)?;
    let components = usize::from(header.component_count);
    let data_len = components
        .checked_mul(plane_size)
        .ok_or(DataError::CorruptSection)?;
    if header.data_off == 0
        || usize::try_from(header.data_len).ok() != Some(data_len)
        || header.record_stride != 0
    {
        return Err(DataError::CorruptSection);
    }
    let (data_start, data_end) = checked_region(bytes_len(section), header.data_off, data_len)?;
    if data_start < NUMERIC_BANK_HEADER_LEN {
        return Err(DataError::CorruptSection);
    }
    let payload = n.checked_mul(8).ok_or(DataError::CorruptSection)?;
    let _ = chunk_parallel;
    if finite_region_parallel_enabled(data_len, chunk_parallel) {
        // The whole component area is contiguous: every payload coefficient
        // plus zero padding is finite, and the padding is re-checked for zero.
        validate_finite_region_parallel(section.terms, data_start, data_len)?;
        if payload < plane_size {
            for component in 0..components {
                let plane_start = data_start
                    .checked_add(
                        component
                            .checked_mul(plane_size)
                            .ok_or(DataError::CorruptSection)?,
                    )
                    .ok_or(DataError::CorruptSection)?;
                let pad_start = plane_start
                    .checked_add(payload)
                    .ok_or(DataError::CorruptSection)?;
                let pad_end = plane_start
                    .checked_add(plane_size)
                    .ok_or(DataError::CorruptSection)?;
                if !slice_is_zero(section.terms, pad_start, pad_end) {
                    return Err(DataError::CorruptSection);
                }
            }
        }
    } else {
        for component in 0..components {
            let plane_start = data_start
                .checked_add(
                    component
                        .checked_mul(plane_size)
                        .ok_or(DataError::CorruptSection)?,
                )
                .ok_or(DataError::CorruptSection)?;
            check_finite_slice(section.terms, plane_start, payload)?;
            let pad_start = plane_start
                .checked_add(payload)
                .ok_or(DataError::CorruptSection)?;
            let pad_end = plane_start
                .checked_add(plane_size)
                .ok_or(DataError::CorruptSection)?;
            if section
                .terms
                .get(pad_start..pad_end)
                .is_none_or(|pad| pad.iter().any(|byte| *byte != 0))
            {
                return Err(DataError::CorruptSection);
            }
        }
    }
    ranges.push(data_start, data_end)?;
    Ok((data_start, data_end))
}

fn validate_tabular<'a>(
    section: &Section<'a>,
    header: &BankHeader,
    ranges: &mut Ranges,
    chunk_parallel: bool,
) -> Result<NumericBank<'a>, DataError> {
    let known = NUMERIC_FLAG_LAGRANGE
        | NUMERIC_FLAG_LAGRANGE18
        | NUMERIC_FLAG_SPLIT_HERMITE
        | NUMERIC_FLAG_STORED_VELOCITY
        | NUMERIC_FLAG_UNIFORM_GRID
        | NUMERIC_FLAG_HAS_BLOCK_INDEX;
    if header.flags & !known != 0 {
        return Err(DataError::BadBankFlags {
            found: u64::from(header.flags),
        });
    }
    let lagrange = header.flags & NUMERIC_FLAG_LAGRANGE != 0;
    let lagrange18 = header.flags & NUMERIC_FLAG_LAGRANGE18 != 0;
    if lagrange && header.flags & NUMERIC_FLAG_SPLIT_HERMITE != 0 {
        return Err(DataError::BadBankFlags {
            found: u64::from(header.flags),
        });
    }
    if lagrange18
        && (header.flags & NUMERIC_FLAG_UNIFORM_GRID != 0
            || header.flags & NUMERIC_FLAG_SPLIT_HERMITE != 0)
    {
        return Err(DataError::BadBankFlags {
            found: u64::from(header.flags),
        });
    }
    let components = header.component_count;
    if components != 6 && components != 12 {
        return Err(DataError::CorruptSection);
    }
    if header.flags & NUMERIC_FLAG_SPLIT_HERMITE != 0 && components != 12 {
        return Err(DataError::CorruptSection);
    }
    if lagrange18 && components != 6 {
        return Err(DataError::CorruptSection);
    }
    let window = if lagrange {
        let degree = usize::from(header.degree_or_window);
        if degree == 0 || degree > MAX_NUMERIC_COEFFICIENTS {
            return Err(DataError::CorruptSection);
        }
        degree + 1
    } else {
        // Plain Hermite or split Hermite stores the window size directly.
        let window = usize::from(header.degree_or_window);
        if !(2..=MAX_NUMERIC_COEFFICIENTS * 2).contains(&window) {
            return Err(DataError::CorruptSection);
        }
        window
    };
    if header.record_count < window {
        return Err(DataError::CorruptSection);
    }
    if header.descriptor_off != 0 || header.descriptor_stride != 0 || header.aux_off != 0 {
        return Err(DataError::CorruptSection);
    }
    let layout = validate_times(section, header, ranges)?;
    let (data_start, data_end) = validate_soa_planes(section, header, ranges, chunk_parallel)?;
    if header.flags & NUMERIC_FLAG_HAS_BLOCK_INDEX != 0 {
        validate_block_index(
            section.terms,
            header.index_off,
            header.index_len,
            header.record_count,
            |block| {
                let last = ((block + 1) * 64).min(header.record_count) - 1;
                epoch_at(header, &layout, section.terms, last)
            },
            ranges,
        )?;
    } else {
        validate_block_index_absent(header.index_off, header.index_len, header.flags)?;
    }
    finish_bank(
        section,
        header,
        header.data_off,
        data_end - data_start,
        None,
        ranges,
    )
}

fn validate_mda_order(value: f64, min: u64, max: u64) -> Option<u64> {
    if !value.is_finite() || value < min as f64 || value > max as f64 {
        return None;
    }
    let integer = value as u64;
    if integer as f64 != value {
        return None;
    }
    Some(integer)
}

/// Validates the `KQMAX1`, `G` and `KQ` fields of one finite MDA record.
///
/// The caller has already verified that every `f64` in `record` is finite and
/// that `record` is exactly `DLSIZE * 8` bytes long.
fn validate_mda_record_fields(record: &[u8], maxdim: usize) -> Result<(), DataError> {
    let value_at = |index: usize| -> Result<f64, DataError> {
        index
            .checked_mul(8)
            .and_then(|offset| read_f64(record, offset))
            .ok_or(DataError::CorruptSection)
    };
    let tl = value_at(0)?;
    if !tl.is_finite() {
        return Err(DataError::CorruptSection);
    }
    let kqmax1_index = maxdim
        .checked_mul(4)
        .and_then(|value| value.checked_add(7))
        .ok_or(DataError::CorruptSection)?;
    let maxdim_u64 = u64::try_from(maxdim).map_err(|_| DataError::CorruptSection)?;
    let max_kqmax1 = maxdim_u64.checked_add(1).ok_or(DataError::CorruptSection)?;
    let kqmax1 = validate_mda_order(value_at(kqmax1_index)?, 2, max_kqmax1)
        .ok_or(DataError::CorruptSection)?;
    let used_g = usize::try_from(kqmax1 - 2).map_err(|_| DataError::CorruptSection)?;
    for j in 1..=used_g {
        let step = value_at(j)?;
        if !step.is_finite() || step == 0.0 {
            return Err(DataError::CorruptSection);
        }
    }
    for component in 0..3 {
        let kq_index = kqmax1_index
            .checked_add(1)
            .and_then(|value| value.checked_add(component))
            .ok_or(DataError::CorruptSection)?;
        let order = value_at(kq_index)?;
        if validate_mda_order(order, 1, maxdim_u64).is_none() {
            return Err(DataError::CorruptSection);
        }
    }
    Ok(())
}

fn validate_mda<'a>(
    section: &Section<'a>,
    header: &BankHeader,
    ranges: &mut Ranges,
    chunk_parallel: bool,
) -> Result<NumericBank<'a>, DataError> {
    if header.flags != 0 {
        return Err(DataError::BadBankFlags {
            found: u64::from(header.flags),
        });
    }
    if header.component_count != 6
        || header.pos_coeffs != 0
        || header.vel_coeffs != 0
        || header.grid_init_sec != 0.0
        || header.grid_step_sec != 0.0
        || header.grid_inv_step_sec != 0.0
    {
        return Err(DataError::CorruptSection);
    }
    let layout = MdaLayout::from_header(header.degree_or_window, header.record_stride)
        .ok_or(DataError::CorruptSection)?;
    let maxdim = usize::from(layout.maxdim());
    let payload = layout.payload_len();
    let stride = layout.record_stride() as usize;
    if header.descriptor_off != 0 || header.descriptor_stride != 0 || header.aux_off != 0 {
        return Err(DataError::CorruptSection);
    }
    if header.data_off == 0 || header.time_tags_off == 0 {
        return Err(DataError::CorruptSection);
    }
    let (tags_start, tags_end) = validate_time_tags(
        section.terms,
        header.time_tags_off,
        header.record_count,
        ranges,
    )?;
    let first_epoch = read_f64(section.terms, tags_start).ok_or(DataError::CorruptSection)?;
    let last_offset = tags_end.checked_sub(8).ok_or(DataError::CorruptSection)?;
    let last_epoch = read_f64(section.terms, last_offset).ok_or(DataError::CorruptSection)?;
    let start_et = (section.validity_start - JD_J2000) * SECONDS_PER_DAY;
    let end_et = (section.validity_end - JD_J2000) * SECONDS_PER_DAY;
    if !start_et.is_finite()
        || !end_et.is_finite()
        || first_epoch < start_et - MDA_EPOCH_TOLERANCE_SEC
        || last_epoch < end_et - MDA_EPOCH_TOLERANCE_SEC
    {
        return Err(DataError::CorruptSection);
    }
    let data_len = header
        .record_count
        .checked_mul(stride)
        .ok_or(DataError::CorruptSection)?;
    corrupt_if(usize::try_from(header.data_len).ok() != Some(data_len))?;
    let (data_start, data_end) = checked_region(bytes_len(section), header.data_off, data_len)?;
    if data_start < NUMERIC_BANK_HEADER_LEN {
        return Err(DataError::CorruptSection);
    }
    ranges.push(data_start, data_end)?;
    if record_payloads_parallel_enabled(header.record_count, stride, chunk_parallel) {
        validate_record_payloads_parallel(
            section.terms,
            data_start,
            header.record_count,
            stride,
            payload,
        )?;
        for index in 0..header.record_count {
            let record_start = data_start
                .checked_add(index.checked_mul(stride).ok_or(DataError::CorruptSection)?)
                .ok_or(DataError::CorruptSection)?;
            let record_end = record_start
                .checked_add(payload)
                .ok_or(DataError::CorruptSection)?;
            let record = section
                .terms
                .get(record_start..record_end)
                .ok_or(DataError::CorruptSection)?;
            validate_mda_record_fields(record, maxdim)?;
        }
    } else {
        for index in 0..header.record_count {
            let record_start = data_start
                .checked_add(index.checked_mul(stride).ok_or(DataError::CorruptSection)?)
                .ok_or(DataError::CorruptSection)?;
            let record_end = record_start
                .checked_add(payload)
                .ok_or(DataError::CorruptSection)?;
            let record = section
                .terms
                .get(record_start..record_end)
                .ok_or(DataError::CorruptSection)?;
            if !f64_plane_all_finite(F64Array::new(record)) {
                return Err(DataError::CorruptSection);
            }
            let tail_start = record_end;
            let tail_end = record_start
                .checked_add(stride)
                .ok_or(DataError::CorruptSection)?;
            if section
                .terms
                .get(tail_start..tail_end)
                .is_none_or(|tail| tail.iter().any(|byte| *byte != 0))
            {
                return Err(DataError::CorruptSection);
            }
            validate_mda_record_fields(record, maxdim)?;
        }
    }
    validate_block_index_absent(header.index_off, header.index_len, header.flags)?;
    finish_bank(section, header, header.data_off, data_len, None, ranges)
}

fn validate_kepler<'a>(
    section: &Section<'a>,
    header: &BankHeader,
    ranges: &mut Ranges,
    chunk_parallel: bool,
) -> Result<NumericBank<'a>, DataError> {
    const ALLOWED: u32 = NUMERIC_FLAG_UNIFORM_GRID | NUMERIC_FLAG_HAS_BLOCK_INDEX;
    if header.flags & !ALLOWED != 0 {
        return Err(DataError::BadBankFlags {
            found: u64::from(header.flags),
        });
    }
    if header.component_count != 6 || header.gm_km3_s2 <= 0.0 {
        return Err(DataError::CorruptSection);
    }
    if header.descriptor_off != 0 || header.descriptor_stride != 0 || header.aux_off != 0 {
        return Err(DataError::CorruptSection);
    }
    let layout = validate_times(section, header, ranges)?;
    let (data_start, data_end) = validate_soa_planes(section, header, ranges, chunk_parallel)?;
    if header.flags & NUMERIC_FLAG_HAS_BLOCK_INDEX != 0 {
        validate_block_index(
            section.terms,
            header.index_off,
            header.index_len,
            header.record_count,
            |block| {
                let last = ((block + 1) * 64).min(header.record_count) - 1;
                epoch_at(header, &layout, section.terms, last)
            },
            ranges,
        )?;
    } else {
        validate_block_index_absent(header.index_off, header.index_len, header.flags)?;
    }
    finish_bank(
        section,
        header,
        header.data_off,
        data_end - data_start,
        None,
        ranges,
    )
}

fn validate_elements<'a>(
    section: &Section<'a>,
    header: &BankHeader,
    ranges: &mut Ranges,
) -> Result<NumericBank<'a>, DataError> {
    if header.flags != 0 {
        return Err(DataError::BadBankFlags {
            found: u64::from(header.flags),
        });
    }
    let count = usize::from(header.component_count);
    if count != 12 && count != 17 {
        return Err(DataError::CorruptSection);
    }
    if header.record_count != 1
        || header.pos_coeffs != 0
        || header.vel_coeffs != 0
        || header.degree_or_window != 0
        || header.record_stride != 0
    {
        return Err(DataError::CorruptSection);
    }
    require_zero_offsets(&[
        header.data_off,
        header.data_len,
        header.descriptor_off,
        header.time_tags_off,
        header.index_off,
        header.index_len,
    ])?;
    if header.descriptor_stride != 0 || header.aux_off == 0 {
        return Err(DataError::CorruptSection);
    }
    let len = count.checked_mul(8).ok_or(DataError::CorruptSection)?;
    let (start, end) = checked_region(bytes_len(section), header.aux_off, len)?;
    if start < NUMERIC_BANK_HEADER_LEN {
        return Err(DataError::CorruptSection);
    }
    check_finite_slice(section.terms, start, len)?;
    ranges.push(start, end)?;
    finish_bank(section, header, 0, 0, None, ranges)
}

impl<'a> NumericBank<'a> {
    pub(crate) fn decode(section: &Section<'a>) -> Result<Self, DataError> {
        let header = decode_header(section)?;
        Ok(Self {
            bytes: section.terms,
            encoding: header.encoding,
            flags: header.flags,
            target: header.target,
            center: header.center,
            priority: header.priority,
            record_count: header.record_count,
            data_off: to_usize(header.data_off)?,
            data_len: to_usize(header.data_len)?,
            grid_init_sec: header.grid_init_sec,
            grid_step_sec: header.grid_step_sec,
            grid_inv_step_sec: header.grid_inv_step_sec,
            pos_coeffs: header.pos_coeffs,
            vel_coeffs: header.vel_coeffs,
            component_count: header.component_count,
            degree_or_window: header.degree_or_window,
            record_stride: header.record_stride,
            descriptor_stride: header.descriptor_stride,
            descriptor_off: header.descriptor_off,
            time_tags_off: header.time_tags_off,
            index_off: header.index_off,
            index_len: header.index_len,
            aux_off: header.aux_off,
            gm_km3_s2: header.gm_km3_s2,
            dscale: header.dscale,
            tscale: header.tscale,
        })
    }

    /// Returns the bank revision (`4`).
    #[must_use]
    pub const fn revision(&self) -> u16 {
        NUMERIC_BANK_VERSION
    }

    /// Returns the bank encoding.
    #[must_use]
    pub const fn encoding(&self) -> NumericEncoding {
        self.encoding
    }

    /// Returns the raw flag bits.
    #[must_use]
    pub const fn flags(&self) -> u32 {
        self.flags
    }

    /// Returns the bank flags.
    #[must_use]
    pub const fn has_flag(&self, flag: u32) -> bool {
        self.flags & flag != 0
    }

    /// Returns the target identifier.
    #[must_use]
    pub const fn target(&self) -> i32 {
        self.target
    }

    /// Returns the center identifier.
    #[must_use]
    pub const fn center(&self) -> i32 {
        self.center
    }

    /// Returns the priority of the bank.
    #[must_use]
    pub const fn priority(&self) -> u32 {
        self.priority
    }

    /// Returns the number of records.
    #[must_use]
    pub const fn record_count(&self) -> usize {
        self.record_count
    }

    /// Returns whether the bank holds no records (always false for a validated
    /// bank).
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.record_count == 0
    }

    /// Returns the total bank length in bytes.
    #[must_use]
    pub const fn bank_len(&self) -> usize {
        self.bytes.len()
    }

    /// Returns the raw bank bytes.
    #[must_use]
    pub const fn bank_bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Returns the grid start epoch in TDB seconds past J2000.
    #[must_use]
    pub const fn grid_init_sec(&self) -> f64 {
        self.grid_init_sec
    }

    /// Returns the grid step in seconds.
    #[must_use]
    pub const fn grid_step_sec(&self) -> f64 {
        self.grid_step_sec
    }

    /// Returns the reciprocal grid step in inverse seconds.
    #[must_use]
    pub const fn grid_inv_step_sec(&self) -> f64 {
        self.grid_inv_step_sec
    }

    /// Returns the number of position (or velocity, for encoding 3)
    /// coefficients per component.
    #[must_use]
    pub const fn pos_coeffs(&self) -> u16 {
        self.pos_coeffs
    }

    /// Returns the number of stored velocity coefficients per component.
    #[must_use]
    pub const fn vel_coeffs(&self) -> u16 {
        self.vel_coeffs
    }

    /// Returns the component count (3 for Chebyshev banks, 6/12 for tabular
    /// and Kepler, 12/17 for elements).
    #[must_use]
    pub const fn component_count(&self) -> u16 {
        self.component_count
    }

    /// Returns the interpolator degree or window size.
    #[must_use]
    pub const fn degree_or_window(&self) -> u16 {
        self.degree_or_window
    }

    /// Returns the fixed record stride in bytes.
    ///
    /// For encodings 1, 3 and 5 the compact layout uses the exact payload
    /// length (a multiple of 8); legacy 64-byte-padded banks keep their larger
    /// stride with a zero per-record tail.
    #[must_use]
    pub const fn record_stride(&self) -> u32 {
        self.record_stride
    }

    /// Returns the descriptor stride in bytes (`32` for encoding 2, else `0`).
    #[must_use]
    pub const fn descriptor_stride(&self) -> u32 {
        self.descriptor_stride
    }

    /// Returns the bank-relative descriptor table offset.
    #[must_use]
    pub const fn descriptor_offset(&self) -> u64 {
        self.descriptor_off
    }

    /// Returns the bank-relative time-tag offset, or zero.
    #[must_use]
    pub const fn time_tags_offset(&self) -> u64 {
        self.time_tags_off
    }

    /// Returns the bank-relative block-index offset, or zero.
    #[must_use]
    pub const fn index_offset(&self) -> u64 {
        self.index_off
    }

    /// Returns the block-index length in bytes, or zero.
    #[must_use]
    pub const fn index_len(&self) -> u64 {
        self.index_len
    }

    /// Returns the bank-relative auxiliary-parameter offset, or zero.
    #[must_use]
    pub const fn aux_offset(&self) -> u64 {
        self.aux_off
    }

    /// Returns the gravitational parameter in km^3/s^2 (encoding 6).
    #[must_use]
    pub const fn gm_km3_s2(&self) -> f64 {
        self.gm_km3_s2
    }

    /// Returns the distance scale (encoding 3).
    #[must_use]
    pub const fn dscale(&self) -> f64 {
        self.dscale
    }

    /// Returns the time scale (encoding 3).
    #[must_use]
    pub const fn tscale(&self) -> f64 {
        self.tscale
    }

    /// Returns the time tags (`record_count` values) for nonuniform banks.
    #[must_use]
    pub fn time_tags(&self) -> Option<F64Array<'a>> {
        if self.time_tags_off == 0
            || !matches!(
                self.encoding,
                NumericEncoding::Tabular | NumericEncoding::Mda | NumericEncoding::Kepler
            )
        {
            return None;
        }
        let start = usize::try_from(self.time_tags_off).ok()?;
        let len = self.record_count.checked_mul(8)?;
        let end = start.checked_add(len)?;
        self.bytes.get(start..end).map(F64Array::new)
    }

    /// Returns the optional block index (`ceil(record_count / 64)` values).
    #[must_use]
    pub fn block_index(&self) -> Option<F64Array<'a>> {
        if self.index_len == 0 {
            return None;
        }
        let start = usize::try_from(self.index_off).ok()?;
        let len = usize::try_from(self.index_len).ok()?;
        let end = start.checked_add(len)?;
        self.bytes.get(start..end).map(F64Array::new)
    }

    /// Returns the auxiliary parameters (`component_count` values, encoding 7).
    #[must_use]
    pub fn aux_params(&self) -> Option<F64Array<'a>> {
        if self.encoding != NumericEncoding::Elements || self.aux_off == 0 {
            return None;
        }
        let start = usize::try_from(self.aux_off).ok()?;
        let len = usize::from(self.component_count).checked_mul(8)?;
        let end = start.checked_add(len)?;
        self.bytes.get(start..end).map(F64Array::new)
    }

    /// Returns the element parameter array (alias of [`Self::aux_params`]).
    #[must_use]
    pub fn elements(&self) -> Option<F64Array<'a>> {
        self.aux_params()
    }

    /// Returns the index of the uniform-grid record covering `seconds`.
    ///
    /// Record `i` covers `[grid_init + i*step, grid_init + (i+1)*step)`.
    #[must_use]
    pub fn uniform_record_index(&self, seconds: f64) -> Option<usize> {
        if !seconds.is_finite() || self.grid_step_sec <= 0.0 || self.record_count == 0 {
            return None;
        }
        let relative = (seconds - self.grid_init_sec) / self.grid_step_sec;
        if !relative.is_finite() || relative < 0.0 || relative >= self.record_count as f64 {
            return None;
        }
        let mut index = relative as usize;
        if index >= self.record_count {
            index = self.record_count - 1;
        }
        // Adjust for rounding at exact grid boundaries.
        while index > 0 && seconds < self.grid_init_sec + index as f64 * self.grid_step_sec {
            index -= 1;
        }
        while index + 1 < self.record_count
            && seconds >= self.grid_init_sec + (index + 1) as f64 * self.grid_step_sec
        {
            index += 1;
        }
        let start = self.grid_init_sec + index as f64 * self.grid_step_sec;
        let end = start + self.grid_step_sec;
        (start <= seconds && seconds < end).then_some(index)
    }

    fn f64_region(&self, offset: usize, len: usize) -> Option<F64Array<'a>> {
        let end = offset.checked_add(len)?;
        self.bytes.get(offset..end).map(F64Array::new)
    }

    /// Returns uniform fixed Chebyshev record `index` (encoding 1).
    #[must_use]
    pub fn uniform_record(&self, index: usize) -> Option<UniformRecord<'a>> {
        if self.encoding != NumericEncoding::ChebUniformFixed || index >= self.record_count {
            return None;
        }
        let kp = usize::from(self.pos_coeffs);
        let stride = self.record_stride as usize;
        let start = self.data_off.checked_add(index.checked_mul(stride)?)?;
        let coeff_len = 3_usize.checked_mul(kp)?.checked_mul(8)?;
        let position = self.f64_region(start, coeff_len)?;
        let velocity = if self.flags & NUMERIC_FLAG_STORED_VELOCITY != 0 {
            Some(self.f64_region(start.checked_add(coeff_len)?, coeff_len)?)
        } else {
            None
        };
        Some(UniformRecord {
            position,
            velocity,
            position_coefficients: kp,
            velocity_coefficients: if velocity.is_some() { kp } else { 0 },
        })
    }

    /// Returns descriptor record `index` (encoding 2).
    #[must_use]
    pub fn table_record(&self, index: usize) -> Option<ChebTableRecord<'a>> {
        if self.encoding != NumericEncoding::ChebTable || index >= self.record_count {
            return None;
        }
        let desc_start = usize::try_from(self.descriptor_off)
            .ok()?
            .checked_add(index.checked_mul(NUMERIC_DESCRIPTOR_LEN)?)?;
        let descriptor = self
            .bytes
            .get(desc_start..desc_start.checked_add(NUMERIC_DESCRIPTOR_LEN)?)?;
        let midpoint = read_f64(descriptor, 0)?;
        let radius = read_f64(descriptor, 8)?;
        let coeff_off = usize::try_from(read_u64(descriptor, 16)?).ok()?;
        let pos_count = usize::from(read_u16(descriptor, 24)?);
        let vel_count = usize::from(read_u16(descriptor, 26)?);
        let stored = descriptor.get(28).copied()? & 1 != 0;
        let pos_len = 3_usize.checked_mul(pos_count)?.checked_mul(8)?;
        let position = self.f64_region(coeff_off, pos_len)?;
        let velocity = if stored {
            let vel_len = 3_usize.checked_mul(vel_count)?.checked_mul(8)?;
            Some(self.f64_region(coeff_off.checked_add(pos_len)?, vel_len)?)
        } else {
            None
        };
        Some(ChebTableRecord {
            midpoint_sec: midpoint,
            radius_sec: radius,
            position,
            velocity,
            pos_count,
            vel_count,
        })
    }

    /// Finds the descriptor record covering `seconds` (TDB seconds past
    /// J2000). At a shared endpoint the earlier record wins.
    #[must_use]
    pub fn find_table_record(&self, seconds: f64) -> Option<ChebTableRecord<'a>> {
        if self.encoding != NumericEncoding::ChebTable || !seconds.is_finite() {
            return None;
        }
        let mut low = 0_usize;
        let mut high = self.record_count;
        while low < high {
            let middle = low + (high - low) / 2;
            let record = self.table_record(middle)?;
            if record.midpoint_sec + record.radius_sec < seconds {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        let record = self.table_record(low)?;
        (record.start_seconds() <= seconds && seconds <= record.end_seconds()).then_some(record)
    }

    /// Returns the raw record of a uniform velocity-Chebyshev bank (encoding 3).
    ///
    /// Each record holds `3 * (pos_coeffs + 1)` values laid out per component as
    /// `[v[0..k], pos_mid]`.
    #[must_use]
    pub fn velocity_record(&self, index: usize) -> Option<F64Array<'a>> {
        if self.encoding != NumericEncoding::ChebVelocity || index >= self.record_count {
            return None;
        }
        let k = usize::from(self.pos_coeffs);
        let stride = self.record_stride as usize;
        let start = self.data_off.checked_add(index.checked_mul(stride)?)?;
        let len = 3_usize.checked_mul(k.checked_add(1)?)?.checked_mul(8)?;
        self.f64_region(start, len)
    }

    /// Returns the state planes of a tabular or Kepler bank (encodings 4 and 6).
    #[must_use]
    pub fn state_planes(&self) -> Option<StatePlanes<'a>> {
        if !matches!(
            self.encoding,
            NumericEncoding::Tabular | NumericEncoding::Kepler
        ) {
            return None;
        }
        let payload = self.record_count.checked_mul(8)?;
        let plane_size = payload.checked_add(63)? & !63;
        Some(StatePlanes {
            bytes: self.bytes,
            data_off: self.data_off,
            plane_size,
            component_count: usize::from(self.component_count),
            record_count: self.record_count,
        })
    }

    /// Returns the validated MDA layout (`DLSIZE`, `MAXDIM`, record stride),
    /// or `None` for other encodings (encoding 5 only).
    ///
    /// For a bank parsed from a validated container this is always `Some`
    /// when [`Self::encoding`] is [`NumericEncoding::Mda`]. The layout exposes
    /// `DLSIZE = 4 * MAXDIM + 11` without duplicating `MAXDIM` in the record.
    ///
    /// # Example
    ///
    /// ```
    /// use octant_data::MdaLayout;
    ///
    /// let layout = MdaLayout::from_dlsize(111).expect("MAXDIM = 25");
    /// assert_eq!(layout.maxdim(), 25);
    /// assert_eq!(layout.record_stride(), 111 * 8);
    /// ```
    #[must_use]
    pub fn mda_layout(&self) -> Option<MdaLayout> {
        if self.encoding != NumericEncoding::Mda {
            return None;
        }
        MdaLayout::from_header(self.degree_or_window, self.record_stride)
    }

    /// Returns MDA record `index` (encoding 5): `DLSIZE` raw `f64` values.
    ///
    /// The returned array has exactly `layout.dlsize()` elements; all of them
    /// are guaranteed finite for a validated bank. The record does not repeat
    /// `MAXDIM`; derive it from [`Self::mda_layout`].
    #[must_use]
    pub fn mda_record(&self, index: usize) -> Option<F64Array<'a>> {
        let layout = self.mda_layout()?;
        if index >= self.record_count {
            return None;
        }
        let stride = usize::try_from(layout.record_stride()).ok()?;
        let start = self.data_off.checked_add(index.checked_mul(stride)?)?;
        self.f64_region(start, layout.payload_len())
    }

    /// Returns the epoch of record `index` when the bank has a time layout
    /// (uniform grid or nonuniform time tags).
    #[must_use]
    pub fn record_epoch(&self, index: usize) -> Option<f64> {
        if index >= self.record_count {
            return None;
        }
        if let Some(tags) = self.time_tags() {
            return tags.get(index);
        }
        match self.encoding {
            NumericEncoding::ChebUniformFixed | NumericEncoding::ChebVelocity => {
                Some(self.grid_init_sec + index as f64 * self.grid_step_sec)
            }
            _ => None,
        }
    }
}

/// One uniform fixed-order Chebyshev record (encoding 1).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UniformRecord<'a> {
    position: F64Array<'a>,
    velocity: Option<F64Array<'a>>,
    position_coefficients: usize,
    velocity_coefficients: usize,
}

impl<'a> UniformRecord<'a> {
    /// Number of position coefficients per component.
    #[must_use]
    pub const fn position_coefficients(&self) -> usize {
        self.position_coefficients
    }

    /// Number of velocity coefficients per component (`0` when derived).
    #[must_use]
    pub const fn velocity_coefficients(&self) -> usize {
        self.velocity_coefficients
    }

    /// Returns whether explicit velocity coefficients are stored.
    #[must_use]
    pub const fn has_stored_velocity(&self) -> bool {
        self.velocity.is_some()
    }

    /// Position coefficient plane (`3 * k` values: `[x][y][z]`).
    #[must_use]
    pub const fn position(&self) -> F64Array<'a> {
        self.position
    }

    /// Stored velocity coefficient plane (`3 * k` values), if present.
    #[must_use]
    pub const fn velocity(&self) -> Option<F64Array<'a>> {
        self.velocity
    }
}

/// One descriptor-selected Chebyshev record (encoding 2).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChebTableRecord<'a> {
    midpoint_sec: f64,
    radius_sec: f64,
    position: F64Array<'a>,
    velocity: Option<F64Array<'a>>,
    pos_count: usize,
    vel_count: usize,
}

impl<'a> ChebTableRecord<'a> {
    /// Midpoint of the record interval in TDB seconds past J2000.
    #[must_use]
    pub const fn midpoint_sec(&self) -> f64 {
        self.midpoint_sec
    }

    /// Half-width of the record interval in seconds.
    #[must_use]
    pub const fn radius_sec(&self) -> f64 {
        self.radius_sec
    }

    /// Start of the record interval in TDB seconds past J2000.
    #[must_use]
    pub fn start_seconds(&self) -> f64 {
        self.midpoint_sec - self.radius_sec
    }

    /// End of the record interval in TDB seconds past J2000.
    #[must_use]
    pub fn end_seconds(&self) -> f64 {
        self.midpoint_sec + self.radius_sec
    }

    /// Number of position coefficients per component.
    #[must_use]
    pub const fn position_coefficients(&self) -> usize {
        self.pos_count
    }

    /// Number of stored velocity coefficients per component.
    #[must_use]
    pub const fn velocity_coefficients(&self) -> usize {
        self.vel_count
    }

    /// Returns whether explicit velocity coefficients are stored.
    #[must_use]
    pub const fn has_stored_velocity(&self) -> bool {
        self.velocity.is_some()
    }

    /// Position coefficient plane (`3 * k` values: `[x][y][z]`).
    #[must_use]
    pub const fn position(&self) -> F64Array<'a> {
        self.position
    }

    /// Stored velocity coefficient plane (`3 * k` values), if present.
    #[must_use]
    pub const fn velocity(&self) -> Option<F64Array<'a>> {
        self.velocity
    }
}

/// SoA state planes of a tabular or Kepler bank (encodings 4 and 6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatePlanes<'a> {
    bytes: &'a [u8],
    data_off: usize,
    plane_size: usize,
    component_count: usize,
    record_count: usize,
}

impl<'a> StatePlanes<'a> {
    /// Number of records (epochs) per component plane.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.record_count
    }

    /// Returns whether there are no records.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.record_count == 0
    }

    /// Number of component planes.
    #[must_use]
    pub const fn component_count(&self) -> usize {
        self.component_count
    }

    /// Size in bytes of one component plane including 64-byte padding.
    #[must_use]
    pub const fn plane_size(&self) -> usize {
        self.plane_size
    }

    /// Returns component plane `component` as `record_count` `f64`s.
    #[must_use]
    pub fn plane(&self, component: usize) -> Option<F64Array<'a>> {
        if component >= self.component_count {
            return None;
        }
        let start = self
            .data_off
            .checked_add(component.checked_mul(self.plane_size)?)?;
        let len = self.record_count.checked_mul(8)?;
        let end = start.checked_add(len)?;
        self.bytes.get(start..end).map(F64Array::new)
    }

    /// Returns value `record` of component `component`.
    #[must_use]
    pub fn get(&self, component: usize, record: usize) -> Option<f64> {
        self.plane(component)?.get(record)
    }
}
