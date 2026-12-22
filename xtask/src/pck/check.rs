//! Standalone v6 container / `OCTAUX1` + `OCTPCK1` verifier and `pck check`.

use std::fs;
use std::path::PathBuf;

use crate::container4;
use crate::pck::error::{CheckError, PckConvertError};
use crate::pck::writer::{
    ANGLE_CONVENTION_SPICE_313, ANGLE_UNIT_RADIAN, AUX_BANK_VERSION, AUX_HEADER_LEN, AUX_KIND_PCK,
    AUX_MAGIC, AUX_SCHEMA_PCK, BANK_KIND_AUX_TABLE, BANK_MODE_PCK, BASE_FRAME_SCHEME_NAIF,
    DESCRIPTOR_LEN, PCK_HEADER_LEN, PCK_MAGIC, PCK_PAYLOAD_VERSION, REPRESENTATION_CHEB_EULER,
    SERVICE_ID_PCK, TIME_SCALE_TDB,
};
use crate::pck::{
    MAX_ABS_EPOCH_ET, MAX_PCK_DEGREE, MAX_PCK_SEGMENTS, MAX_RECORDS_PER_BANK, ParsedPck, align_up,
    et_to_jd, euler_to_matrix, eval_chebyshev, parse_pck,
};
use crate::sha256;

/// Maximum metadata size checked by the v6 verifier.
const MAX_METADATA_BYTES: usize = 1024 * 1024;
/// Maximum sections accepted by this PCK checker.
const MAX_SECTIONS: u32 = 65_536;

/// Verified PCK bank summary and borrowed payload views.
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct CheckReport<'a> {
    /// Complete file length.
    pub file_bytes: usize,
    /// SHA-256 of the complete file.
    pub file_sha256: [u8; 32],
    /// v6 `total_len`.
    pub total_len: u64,
    /// Number of sections (1 for a PCK container).
    pub section_count: u32,
    /// Metadata offset (0 when absent).
    pub metadata_offset: u64,
    /// Metadata length.
    pub metadata_len: u64,
    /// Metadata blob when present.
    pub metadata: Option<&'a [u8]>,
    /// v6 payload root hash.
    pub payload_sha256: [u8; 32],
    /// Section validity window (JD TDB).
    pub section_validity: (f64, f64),
    /// Complete `OCTAUX1` bank bytes.
    pub bank: &'a [u8],
    /// `OCTAUX1` row count.
    pub row_count: u32,
    /// `OCTAUX1` aux kind (3).
    pub aux_kind: u16,
    /// `OCTAUX1` schema (1).
    pub aux_schema: u16,
    /// Exact PCK payload bytes.
    pub payload: &'a [u8],
    /// Descriptor/record views.
    pub pck: PckPayloadView<'a>,
}

impl CheckReport<'_> {
    #[allow(dead_code)]
    /// Lowercase hex digest of the complete file.
    #[must_use]
    pub fn file_hash_hex(&self) -> String {
        sha256::to_hex(&self.file_sha256)
    }
}

/// Verified `OCTPCK1` payload.
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct PckPayloadView<'a> {
    /// Number of segment descriptors.
    pub segment_count: u32,
    /// Sum of `record_count` over all descriptors.
    pub total_records: u32,
    /// Coverage `(start_et, end_et)`.
    pub coverage_et: (f64, f64),
    /// Descriptor block offset inside the payload.
    pub descriptors_off: u64,
    /// Descriptor block length.
    pub descriptors_len: u64,
    /// Records block offset inside the payload.
    pub records_off: u64,
    /// Records block length.
    pub records_len: u64,
    /// Verified segment descriptors and record slices.
    pub segments: Vec<PckSegmentView<'a>>,
}

/// Verified PCK segment descriptor with borrowed record bytes.
#[derive(Clone, Copy, Debug)]
pub struct PckSegmentView<'a> {
    /// NAIF body id.
    pub body_id: i32,
    /// NAIF frame class id.
    pub frame_class_id: i32,
    /// NAIF base frame id.
    pub base_frame_id: i32,
    /// Base frame scheme (1 = NAIF).
    pub base_frame_scheme: u8,
    /// Segment start ET.
    pub start_et: f64,
    /// Segment end ET.
    pub end_et: f64,
    /// Record interval ET.
    pub interval_et: f64,
    /// Records block offset from payload start.
    pub records_off: u64,
    /// Number of records.
    pub record_count: u32,
    /// Canonical degree.
    pub degree: u16,
    /// Raw record block (`record_count * 24 * (degree + 1)` bytes).
    pub records: &'a [u8],
}

#[allow(dead_code)]
impl PckSegmentView<'_> {
    /// Reads one little-endian coefficient.
    #[must_use]
    pub fn coefficient(&self, record: u32, angle: usize, k: usize) -> Option<f64> {
        if record >= self.record_count || angle >= 3 {
            return None;
        }
        let degree_plus_one = usize::from(self.degree) + 1;
        if k >= degree_plus_one {
            return None;
        }
        let index = (record as usize)
            .checked_mul(3 * degree_plus_one)?
            .checked_add(angle.checked_mul(degree_plus_one)?)?
            .checked_add(k)?;
        let offset = index.checked_mul(8)?;
        let slice = self.records.get(offset..offset.checked_add(8)?)?;
        let raw: [u8; 8] = slice.try_into().ok()?;
        Some(f64::from_le_bytes(raw))
    }

    /// Evaluates this segment at `et` returning angles, rates per day and
    /// rotation matrix.
    pub fn evaluate(&self, et: f64) -> Result<crate::pck::PckEvaluation, CheckError> {
        if !et.is_finite() || et < self.start_et || et > self.end_et || self.record_count == 0 {
            return Err(CheckError::Pck(
                "epoch outside segment coverage".to_string(),
            ));
        }
        let rel = (et - self.start_et) / self.interval_et;
        if !rel.is_finite() {
            return Err(CheckError::Pck("non-finite relative epoch".to_string()));
        }
        let floored = rel.floor();
        let record = if floored < 0.0 {
            0_u32
        } else if floored >= f64::from(self.record_count) {
            self.record_count - 1
        } else {
            floored as u32
        };
        let mid = self.start_et + (f64::from(record) + 0.5) * self.interval_et;
        let mut u = (et - mid) / (self.interval_et / 2.0);
        if !u.is_finite() || u < -1.0 - 1e-12 || u > 1.0 + 1e-12 {
            return Err(CheckError::Pck(
                "normalized argument outside [-1,1]".to_string(),
            ));
        }
        u = u.clamp(-1.0, 1.0);
        let count = usize::from(self.degree) + 1;
        let mut angles = [0.0_f64; 3];
        let mut rates = [0.0_f64; 3];
        for angle in 0..3 {
            let mut coeffs = Vec::with_capacity(count);
            for k in 0..count {
                let value = self
                    .coefficient(record, angle, k)
                    .ok_or_else(|| CheckError::Pck("coefficient out of bounds".to_string()))?;
                coeffs.push(value);
            }
            let (value, derivative) = eval_chebyshev(&coeffs, u);
            if !value.is_finite() || !derivative.is_finite() {
                return Err(CheckError::Pck("non-finite evaluation".to_string()));
            }
            angles[angle] = value;
            rates[angle] = derivative * (2.0 / self.interval_et) * 86_400.0;
        }
        Ok((
            angles,
            rates,
            euler_to_matrix(angles[0], angles[1], angles[2]),
        ))
    }
}

fn u16_at(bytes: &[u8], offset: usize) -> Option<u16> {
    let end = offset.checked_add(2)?;
    let slice = bytes.get(offset..end)?;
    let array: [u8; 2] = slice.try_into().ok()?;
    Some(u16::from_le_bytes(array))
}

fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let slice = bytes.get(offset..end)?;
    let array: [u8; 4] = slice.try_into().ok()?;
    Some(u32::from_le_bytes(array))
}

fn i32_at(bytes: &[u8], offset: usize) -> Option<i32> {
    u32_at(bytes, offset).map(|value| value as i32)
}

fn u64_at(bytes: &[u8], offset: usize) -> Option<u64> {
    let end = offset.checked_add(8)?;
    let slice = bytes.get(offset..end)?;
    let array: [u8; 8] = slice.try_into().ok()?;
    Some(u64::from_le_bytes(array))
}

fn f64_at(bytes: &[u8], offset: usize) -> Option<f64> {
    let end = offset.checked_add(8)?;
    let slice = bytes.get(offset..end)?;
    let array: [u8; 8] = slice.try_into().ok()?;
    Some(f64::from_le_bytes(array))
}

fn align_up_u64(value: u64, alignment: u64) -> u64 {
    value.div_ceil(alignment) * alignment
}

type SectionKey = (u16, i32, i32, u8, i32, u8, u32, u8);

fn section_key(raw: &[u8]) -> Result<SectionKey, CheckError> {
    Ok((
        u16_at(raw, 0).ok_or(CheckError::Header("truncated section"))?,
        i32_at(raw, 56).ok_or(CheckError::Header("truncated section"))?,
        i32_at(raw, 60).ok_or(CheckError::Header("truncated section"))?,
        *raw.get(2).ok_or(CheckError::Header("truncated section"))?,
        i32_at(raw, 12).ok_or(CheckError::Header("truncated section"))?,
        *raw.get(11).ok_or(CheckError::Header("truncated section"))?,
        u32_at(raw, 64).ok_or(CheckError::Header("truncated section"))?,
        *raw.get(70).ok_or(CheckError::Header("truncated section"))?,
    ))
}

fn check_extension(ext: &[u8]) -> Result<(), CheckError> {
    if ext.len() < 16 || ext.len() % 8 != 0 {
        return Err(CheckError::Aux("invalid extension length".to_string()));
    }
    if ext.get(0..8) != Some(b"OCTEXT1\0".as_slice()) {
        return Err(CheckError::Aux("bad extension magic".to_string()));
    }
    if u16_at(ext, 8) != Some(1) {
        return Err(CheckError::Aux("bad extension version".to_string()));
    }
    let entry_count = usize::from(
        u16_at(ext, 10).ok_or_else(|| CheckError::Aux("truncated extension".to_string()))?,
    );
    if u32_at(ext, 12) != Some(0) {
        return Err(CheckError::Aux(
            "extension reserved field is non-zero".to_string(),
        ));
    }
    let mut cursor = 16_usize;
    let mut last_tag: Option<u16> = None;
    for _ in 0..entry_count {
        let header_end = cursor
            .checked_add(8)
            .ok_or_else(|| CheckError::Aux("extension cursor overflow".to_string()))?;
        let header = ext
            .get(cursor..header_end)
            .ok_or_else(|| CheckError::Aux("truncated extension entry".to_string()))?;
        let tag = u16_at(header, 0).ok_or_else(|| CheckError::Aux("truncated tag".to_string()))?;
        let flags =
            u16_at(header, 2).ok_or_else(|| CheckError::Aux("truncated flags".to_string()))?;
        let len = u32_at(header, 4).ok_or_else(|| CheckError::Aux("truncated len".to_string()))?;
        if flags & !1 != 0 {
            return Err(CheckError::Aux("unknown extension flags".to_string()));
        }
        if flags & 1 != 0 {
            return Err(CheckError::Aux(format!(
                "unknown critical extension tag {tag}"
            )));
        }
        if last_tag.is_some_and(|previous| previous >= tag) {
            return Err(CheckError::Aux(
                "extension tags are not strictly ordered".to_string(),
            ));
        }
        last_tag = Some(tag);
        let len = usize::try_from(len)
            .map_err(|_| CheckError::Aux("extension entry length overflow".to_string()))?;
        let value_end = header_end
            .checked_add(len)
            .ok_or_else(|| CheckError::Aux("extension entry length overflow".to_string()))?;
        if value_end > ext.len() {
            return Err(CheckError::Aux("extension entry exceeds block".to_string()));
        }
        let padded_end = align_up(value_end, 8);
        if padded_end > ext.len() {
            return Err(CheckError::Aux(
                "extension padding exceeds block".to_string(),
            ));
        }
        let padding = ext
            .get(value_end..padded_end)
            .ok_or_else(|| CheckError::Aux("extension padding bounds".to_string()))?;
        if padding.iter().any(|byte| *byte != 0) {
            return Err(CheckError::Aux("extension padding is non-zero".to_string()));
        }
        cursor = padded_end;
    }
    if cursor != ext.len() {
        return Err(CheckError::Aux(
            "extension length does not match its entries".to_string(),
        ));
    }
    Ok(())
}

struct AuxHeader {
    row_count: u32,
    data_off: u64,
    data_len: u64,
}

fn parse_aux_header(bank: &[u8]) -> Result<AuxHeader, CheckError> {
    if bank.len() < AUX_HEADER_LEN {
        return Err(CheckError::Aux(
            "bank is shorter than 128 bytes".to_string(),
        ));
    }
    if bank.len() % 64 != 0 {
        return Err(CheckError::Aux("bank length is not 64-aligned".to_string()));
    }
    if bank.get(0..8) != Some(AUX_MAGIC.as_slice()) {
        return Err(CheckError::Aux("bad OCTAUX1 magic".to_string()));
    }
    if u16_at(bank, 8) != Some(AUX_BANK_VERSION) {
        return Err(CheckError::Aux(
            "unsupported OCTAUX1 bank_version".to_string(),
        ));
    }
    if u16_at(bank, 10) != Some(AUX_HEADER_LEN as u16) {
        return Err(CheckError::Aux("bad OCTAUX1 header_len".to_string()));
    }
    if u16_at(bank, 12) != Some(BANK_KIND_AUX_TABLE) {
        return Err(CheckError::Aux("bad OCTAUX1 bank_kind".to_string()));
    }
    if u16_at(bank, 14) != Some(AUX_KIND_PCK) {
        return Err(CheckError::Aux("unsupported aux_kind".to_string()));
    }
    if u16_at(bank, 16) != Some(AUX_SCHEMA_PCK) {
        return Err(CheckError::Aux("unsupported PCK aux_schema".to_string()));
    }
    if u16_at(bank, 18) != Some(0) {
        return Err(CheckError::Aux("non-zero aux flags".to_string()));
    }
    let row_count =
        u32_at(bank, 20).ok_or_else(|| CheckError::Aux("truncated row_count".to_string()))?;
    if row_count == 0 || row_count > MAX_RECORDS_PER_BANK {
        return Err(CheckError::Aux("row_count is out of range".to_string()));
    }
    let bank_len =
        u64_at(bank, 24).ok_or_else(|| CheckError::Aux("truncated bank_len".to_string()))?;
    if bank_len != bank.len() as u64 || bank_len % 64 != 0 {
        return Err(CheckError::Aux(
            "bank_len disagrees with the bank size".to_string(),
        ));
    }
    let data_off =
        u64_at(bank, 32).ok_or_else(|| CheckError::Aux("truncated data_off".to_string()))?;
    let data_len =
        u64_at(bank, 40).ok_or_else(|| CheckError::Aux("truncated data_len".to_string()))?;
    if data_off < AUX_HEADER_LEN as u64 || data_off % 8 != 0 || data_off >= bank_len {
        return Err(CheckError::Aux("data_off is invalid".to_string()));
    }
    if data_len == 0 {
        return Err(CheckError::Aux("data_len is zero".to_string()));
    }
    let data_end = data_off
        .checked_add(data_len)
        .ok_or_else(|| CheckError::Aux("data range overflow".to_string()))?;
    if data_end > bank_len {
        return Err(CheckError::Aux(
            "data range lies outside the bank".to_string(),
        ));
    }
    let index_off =
        u64_at(bank, 48).ok_or_else(|| CheckError::Aux("truncated aux_index_off".to_string()))?;
    let index_len =
        u64_at(bank, 56).ok_or_else(|| CheckError::Aux("truncated aux_index_len".to_string()))?;
    if index_off != 0 || index_len != 0 {
        return Err(CheckError::Aux(
            "PCK aux bank must not have aux_index".to_string(),
        ));
    }
    let ext_off =
        u64_at(bank, 64).ok_or_else(|| CheckError::Aux("truncated ext_off".to_string()))?;
    let ext_len =
        u64_at(bank, 72).ok_or_else(|| CheckError::Aux("truncated ext_len".to_string()))?;
    let required = u64_at(bank, 80)
        .ok_or_else(|| CheckError::Aux("truncated required_features".to_string()))?;
    if required != 0 {
        return Err(CheckError::Aux("unsupported required_features".to_string()));
    }
    if bank
        .get(88..128)
        .is_none_or(|reserved| reserved.iter().any(|byte| *byte != 0))
    {
        return Err(CheckError::Aux(
            "non-zero OCTAUX1 reserved bytes".to_string(),
        ));
    }
    if (ext_off == 0) != (ext_len == 0) {
        return Err(CheckError::Aux(
            "ext_off/ext_len are inconsistent".to_string(),
        ));
    }
    let mut regions: Vec<(u64, u64)> = Vec::new();
    regions.push((data_off, data_end));
    if ext_off != 0 {
        if ext_off < AUX_HEADER_LEN as u64 || ext_off % 8 != 0 {
            return Err(CheckError::Aux("ext_off is invalid".to_string()));
        }
        if ext_len < 16 || ext_len % 8 != 0 {
            return Err(CheckError::Aux("ext_len is invalid".to_string()));
        }
        let ext_end = ext_off
            .checked_add(ext_len)
            .ok_or_else(|| CheckError::Aux("extension range overflow".to_string()))?;
        if ext_end > bank_len {
            return Err(CheckError::Aux(
                "extension lies outside the bank".to_string(),
            ));
        }
        regions.push((ext_off, ext_end));
    }
    regions.sort_by_key(|entry| entry.0);
    let mut cursor = AUX_HEADER_LEN as u64;
    for (start, end) in &regions {
        if *start < cursor || *end <= *start {
            return Err(CheckError::Aux("aux regions overlap".to_string()));
        }
        let gap = bank
            .get(cursor as usize..*start as usize)
            .ok_or_else(|| CheckError::Aux("aux gap bounds".to_string()))?;
        if gap.iter().any(|byte| *byte != 0) {
            return Err(CheckError::Aux(
                "non-zero bytes between aux regions".to_string(),
            ));
        }
        cursor = *end;
    }
    let tail = bank
        .get(cursor as usize..bank.len())
        .ok_or_else(|| CheckError::Aux("aux tail bounds".to_string()))?;
    if tail.iter().any(|byte| *byte != 0) {
        return Err(CheckError::Aux("non-zero OCTAUX1 tail padding".to_string()));
    }
    if ext_off != 0 {
        let start = ext_off as usize;
        let end = (ext_off + ext_len) as usize;
        let ext = bank
            .get(start..end)
            .ok_or_else(|| CheckError::Aux("extension bounds".to_string()))?;
        check_extension(ext)?;
    }
    Ok(AuxHeader {
        row_count,
        data_off,
        data_len,
    })
}

#[derive(Clone, Copy)]
struct RawDescriptor {
    body_id: i32,
    frame_class_id: i32,
    base_frame_id: i32,
    base_frame_scheme: u8,
    start_et: f64,
    end_et: f64,
    interval_et: f64,
    records_off: u64,
    record_count: u32,
    degree: u16,
}

fn parse_pck_payload<'a>(
    payload: &'a [u8],
    row_count: u32,
) -> Result<PckPayloadView<'a>, CheckError> {
    if payload.len() < PCK_HEADER_LEN {
        return Err(CheckError::Pck(
            "payload is shorter than 128 bytes".to_string(),
        ));
    }
    if payload.get(0..8) != Some(PCK_MAGIC.as_slice()) {
        return Err(CheckError::Pck("bad OCTPCK1 magic".to_string()));
    }
    let pck_err = |message: &str| CheckError::Pck(message.to_string());
    if u16_at(payload, 8) != Some(PCK_PAYLOAD_VERSION) {
        return Err(pck_err("unsupported payload_version"));
    }
    if u16_at(payload, 10) != Some(PCK_HEADER_LEN as u16) {
        return Err(pck_err("bad payload header_len"));
    }
    if u32_at(payload, 12) != Some(0) {
        return Err(pck_err("non-zero payload flags"));
    }
    if u16_at(payload, 16) != Some(REPRESENTATION_CHEB_EULER) {
        return Err(pck_err("unsupported representation"));
    }
    if u16_at(payload, 18) != Some(ANGLE_CONVENTION_SPICE_313) {
        return Err(pck_err("unsupported angle_convention"));
    }
    if u16_at(payload, 20) != Some(TIME_SCALE_TDB) {
        return Err(pck_err("unsupported time_scale"));
    }
    if u16_at(payload, 22) != Some(ANGLE_UNIT_RADIAN) {
        return Err(pck_err("unsupported angle_unit"));
    }
    let segment_count = u32_at(payload, 24).ok_or_else(|| pck_err("truncated segment_count"))?;
    if segment_count == 0 || segment_count > MAX_PCK_SEGMENTS {
        return Err(pck_err("segment_count is out of range"));
    }
    let total_records = u32_at(payload, 28).ok_or_else(|| pck_err("truncated total_records"))?;
    if total_records == 0 || total_records > MAX_RECORDS_PER_BANK {
        return Err(pck_err("total_records is out of range"));
    }
    let coverage_start =
        f64_at(payload, 32).ok_or_else(|| pck_err("truncated coverage_start_et"))?;
    let coverage_end = f64_at(payload, 40).ok_or_else(|| pck_err("truncated coverage_end_et"))?;
    if !coverage_start.is_finite()
        || !coverage_end.is_finite()
        || coverage_start >= coverage_end
        || coverage_start.abs() > MAX_ABS_EPOCH_ET
        || coverage_end.abs() > MAX_ABS_EPOCH_ET
    {
        return Err(pck_err("invalid coverage interval"));
    }
    let descriptors_off =
        u64_at(payload, 48).ok_or_else(|| pck_err("truncated descriptors_off"))?;
    let descriptors_len =
        u64_at(payload, 56).ok_or_else(|| pck_err("truncated descriptors_len"))?;
    let records_off = u64_at(payload, 64).ok_or_else(|| pck_err("truncated records_off"))?;
    let records_len = u64_at(payload, 72).ok_or_else(|| pck_err("truncated records_len"))?;
    if payload
        .get(80..128)
        .is_none_or(|reserved| reserved.iter().any(|byte| *byte != 0))
    {
        return Err(pck_err("non-zero payload reserved bytes"));
    }
    if descriptors_off < 128 || descriptors_off % 64 != 0 {
        return Err(pck_err("descriptors_off is misaligned"));
    }
    let expected_descriptors_len = u64::from(segment_count)
        .checked_mul(DESCRIPTOR_LEN)
        .ok_or_else(|| pck_err("descriptor length overflow"))?;
    if descriptors_len != expected_descriptors_len {
        return Err(pck_err("descriptors_len does not match segment_count"));
    }
    let descriptors_end = descriptors_off
        .checked_add(descriptors_len)
        .ok_or_else(|| pck_err("descriptor range overflow"))?;
    if descriptors_end > payload.len() as u64 {
        return Err(pck_err("descriptor block lies outside the payload"));
    }
    if records_off % 64 != 0 {
        return Err(pck_err("records_off is misaligned"));
    }
    let expected_end = records_off
        .checked_add(records_len)
        .ok_or_else(|| pck_err("records range overflow"))?;
    if expected_end != payload.len() as u64 {
        return Err(pck_err("data_len != records_off + records_len"));
    }
    if records_off < align_up_u64(descriptors_end, 64) {
        return Err(pck_err("records_off precedes the descriptor block"));
    }
    let header_gap = payload
        .get(128..descriptors_off as usize)
        .ok_or_else(|| pck_err("descriptor gap bounds"))?;
    if header_gap.iter().any(|byte| *byte != 0) {
        return Err(pck_err("non-zero gap before descriptors"));
    }
    let descriptor_gap = payload
        .get(descriptors_end as usize..records_off as usize)
        .ok_or_else(|| pck_err("descriptor gap bounds"))?;
    if descriptor_gap.iter().any(|byte| *byte != 0) {
        return Err(pck_err("non-zero gap before records"));
    }

    let count = segment_count as usize;
    let mut descriptors: Vec<RawDescriptor> = Vec::with_capacity(count);
    let mut total: u64 = 0;
    let mut min_start = f64::INFINITY;
    let mut max_end = f64::NEG_INFINITY;
    let mut previous: Option<RawDescriptor> = None;
    for index in 0..count {
        let base = (descriptors_off as usize)
            .checked_add(
                index
                    .checked_mul(DESCRIPTOR_LEN as usize)
                    .ok_or_else(|| pck_err("descriptor offset overflow"))?,
            )
            .ok_or_else(|| pck_err("descriptor offset overflow"))?;
        let raw = payload
            .get(base..base + DESCRIPTOR_LEN as usize)
            .ok_or_else(|| pck_err("truncated descriptor"))?;
        let body_id = i32_at(raw, 0).ok_or_else(|| pck_err("truncated descriptor"))?;
        let frame_class_id = i32_at(raw, 4).ok_or_else(|| pck_err("truncated descriptor"))?;
        let base_frame_id = i32_at(raw, 8).ok_or_else(|| pck_err("truncated descriptor"))?;
        let base_frame_scheme = *raw.get(12).ok_or_else(|| pck_err("truncated descriptor"))?;
        let flags = *raw.get(13).ok_or_else(|| pck_err("truncated descriptor"))?;
        let reserved16_a = u16_at(raw, 14).ok_or_else(|| pck_err("truncated descriptor"))?;
        let start_et = f64_at(raw, 16).ok_or_else(|| pck_err("truncated descriptor"))?;
        let end_et = f64_at(raw, 24).ok_or_else(|| pck_err("truncated descriptor"))?;
        let interval_et = f64_at(raw, 32).ok_or_else(|| pck_err("truncated descriptor"))?;
        let records_off_seg = u64_at(raw, 40).ok_or_else(|| pck_err("truncated descriptor"))?;
        let record_count = u32_at(raw, 48).ok_or_else(|| pck_err("truncated descriptor"))?;
        let degree = u16_at(raw, 52).ok_or_else(|| pck_err("truncated descriptor"))?;
        let reserved16_b = u16_at(raw, 54).ok_or_else(|| pck_err("truncated descriptor"))?;
        let reserved64 = u64_at(raw, 56).ok_or_else(|| pck_err("truncated descriptor"))?;
        if body_id == 0 || frame_class_id == 0 || base_frame_id == 0 {
            return Err(pck_err(
                "descriptor body_id/frame_class_id/base_frame_id is zero",
            ));
        }
        if base_frame_scheme != BASE_FRAME_SCHEME_NAIF {
            return Err(pck_err("unsupported base_frame_scheme"));
        }
        if flags != 0 || reserved16_a != 0 || reserved16_b != 0 || reserved64 != 0 {
            return Err(pck_err("non-zero descriptor flags/reserved fields"));
        }
        if !start_et.is_finite()
            || !end_et.is_finite()
            || !interval_et.is_finite()
            || start_et >= end_et
            || interval_et <= 0.0
            || start_et.abs() > MAX_ABS_EPOCH_ET
            || end_et.abs() > MAX_ABS_EPOCH_ET
            || interval_et > MAX_ABS_EPOCH_ET
        {
            return Err(pck_err("invalid descriptor epochs/interval"));
        }
        if record_count == 0 || record_count > MAX_RECORDS_PER_BANK {
            return Err(pck_err("descriptor record_count is out of range"));
        }
        if degree > MAX_PCK_DEGREE {
            return Err(pck_err("descriptor degree exceeds 32"));
        }
        let span = interval_et * f64::from(record_count);
        let expected = start_et + span;
        let tolerance =
            16.0 * f64::EPSILON * start_et.abs().max(end_et.abs()).max(span.abs()).max(1.0);
        if !expected.is_finite() || (end_et - expected).abs() > tolerance {
            return Err(pck_err(
                "descriptor end_et disagrees with start + interval * record_count",
            ));
        }
        total = total
            .checked_add(u64::from(record_count))
            .ok_or_else(|| pck_err("record count overflow"))?;
        if let Some(prev) = previous {
            if frame_class_id < prev.frame_class_id {
                return Err(CheckError::Overlap(
                    "frame_class_id descriptors are not increasing".to_string(),
                ));
            }
            if frame_class_id == prev.frame_class_id {
                if body_id != prev.body_id
                    || base_frame_id != prev.base_frame_id
                    || base_frame_scheme != prev.base_frame_scheme
                {
                    return Err(CheckError::Overlap(
                        "segments of one frame class disagree on body/base frame".to_string(),
                    ));
                }
                if prev.end_et > start_et {
                    return Err(CheckError::Overlap(
                        "overlapping PCK segments in one frame class".to_string(),
                    ));
                }
                if start_et <= prev.start_et {
                    return Err(CheckError::Overlap(
                        "segments of one frame class are not ordered by start_et".to_string(),
                    ));
                }
            }
        }
        previous = Some(RawDescriptor {
            body_id,
            frame_class_id,
            base_frame_id,
            base_frame_scheme,
            start_et,
            end_et,
            interval_et,
            records_off: records_off_seg,
            record_count,
            degree,
        });
        descriptors.push(RawDescriptor {
            body_id,
            frame_class_id,
            base_frame_id,
            base_frame_scheme,
            start_et,
            end_et,
            interval_et,
            records_off: records_off_seg,
            record_count,
            degree,
        });
        min_start = min_start.min(start_et);
        max_end = max_end.max(end_et);
    }
    if total != u64::from(total_records) || total != u64::from(row_count) {
        return Err(pck_err("sum(record_count) != total_records / row_count"));
    }
    if min_start.to_bits() != coverage_start.to_bits()
        || max_end.to_bits() != coverage_end.to_bits()
    {
        return Err(pck_err(
            "coverage_start_et/coverage_end_et disagree with descriptors",
        ));
    }

    // Validate records block placement and gaps.
    let mut previous_end: Option<u64> = None;
    let mut global_row_base: u32 = 0;
    let mut views: Vec<PckSegmentView<'a>> = Vec::with_capacity(count);
    for (index, descriptor) in descriptors.iter().enumerate() {
        let stride = 3_u64
            .checked_mul(u64::from(descriptor.degree) + 1)
            .and_then(|value| value.checked_mul(8))
            .ok_or_else(|| pck_err("record stride overflow"))?;
        let seg_len = u64::from(descriptor.record_count)
            .checked_mul(stride)
            .ok_or_else(|| pck_err("segment record block overflow"))?;
        let seg_end = descriptor
            .records_off
            .checked_add(seg_len)
            .ok_or_else(|| pck_err("segment record block overflow"))?;
        if descriptor.records_off >= payload.len() as u64 || seg_end > payload.len() as u64 {
            return Err(pck_err("segment record block lies outside the payload"));
        }
        if descriptor.records_off % 64 != 0 {
            return Err(pck_err("segment records_off is misaligned"));
        }
        match previous_end {
            None => {
                if descriptor.records_off != records_off {
                    return Err(pck_err("first segment must start at header records_off"));
                }
            }
            Some(prev_end) => {
                let aligned = align_up_u64(prev_end, 64);
                if descriptor.records_off < aligned {
                    return Err(CheckError::Overlap(
                        "segment record blocks overlap or are misordered".to_string(),
                    ));
                }
                let gap = payload
                    .get(prev_end as usize..descriptor.records_off as usize)
                    .ok_or_else(|| pck_err("record gap bounds"))?;
                if gap.iter().any(|byte| *byte != 0) {
                    return Err(pck_err("non-zero padding between record blocks"));
                }
            }
        }
        previous_end = Some(seg_end);
        let records = payload
            .get(descriptor.records_off as usize..seg_end as usize)
            .ok_or_else(|| pck_err("records block bounds"))?;
        let words_per_record = 3 * (usize::from(descriptor.degree) + 1);
        for (word_index, chunk) in records.chunks_exact(8).enumerate() {
            let array: [u8; 8] = chunk
                .try_into()
                .map_err(|_| pck_err("records chunk size"))?;
            let value = f64::from_le_bytes(array);
            if !value.is_finite() {
                let local_record = (word_index / words_per_record) as u32;
                let row = global_row_base.saturating_add(local_record);
                return Err(CheckError::NonFinite {
                    row,
                    field: "coefficient",
                });
            }
        }
        if records.len() % 8 != 0 {
            return Err(pck_err("records block length is not a multiple of 8"));
        }
        let base_row = global_row_base;
        let _ = base_row;
        global_row_base = global_row_base
            .checked_add(descriptor.record_count)
            .ok_or_else(|| pck_err("global record counter overflow"))?;
        let _ = index;
        views.push(PckSegmentView {
            body_id: descriptor.body_id,
            frame_class_id: descriptor.frame_class_id,
            base_frame_id: descriptor.base_frame_id,
            base_frame_scheme: descriptor.base_frame_scheme,
            start_et: descriptor.start_et,
            end_et: descriptor.end_et,
            interval_et: descriptor.interval_et,
            records_off: descriptor.records_off,
            record_count: descriptor.record_count,
            degree: descriptor.degree,
            records,
        });
    }
    if previous_end != Some(payload.len() as u64) {
        return Err(pck_err("last record block does not end at data_len"));
    }
    Ok(PckPayloadView {
        segment_count,
        total_records,
        coverage_et: (coverage_start, coverage_end),
        descriptors_off,
        descriptors_len,
        records_off,
        records_len,
        segments: views,
    })
}

/// Validates a raw DAF/PCK file, returning the parsed segments.
pub fn verify_raw_bytes(bytes: &[u8]) -> Result<ParsedPck, CheckError> {
    parse_pck(bytes).map_err(CheckError::Raw)
}

/// Verifies a complete v6 `.octant` PCK container, including chunked SHA-256,
/// metadata JSON, section invariants, `OCTAUX1` and `OCTPCK1` layout and
/// finiteness of all coefficients.
pub fn verify_container(bytes: &[u8]) -> Result<CheckReport<'_>, CheckError> {
    if bytes.len() < 128 {
        return Err(CheckError::Header("truncated header"));
    }
    if bytes.get(0..8) != Some(container4::MAGIC.as_slice()) {
        return Err(CheckError::BadMagic);
    }
    let version = u16_at(bytes, 8).ok_or(CheckError::Header("truncated header"))?;
    if version != container4::FORMAT_VERSION {
        return Err(CheckError::BadVersion { found: version });
    }
    if u16_at(bytes, 10) != Some(128) {
        return Err(CheckError::Header("bad header_len"));
    }
    if u32_at(bytes, 12) != Some(container4::ENDIANNESS_MARKER) {
        return Err(CheckError::Header("bad endianness marker"));
    }
    let flags = u32_at(bytes, 16).ok_or(CheckError::Header("truncated flags"))?;
    if flags & !container4::HEADER_FLAGS_KNOWN != 0 {
        return Err(CheckError::BadFlags { found: flags });
    }
    if flags & container4::HEADER_FLAG_CHUNKED_SHA256 == 0 {
        return Err(CheckError::BadFlags { found: flags });
    }
    if u16_at(bytes, 22) != Some(0) {
        return Err(CheckError::Header("non-zero header reserved field"));
    }
    if u32_at(bytes, 52) != Some(0) {
        return Err(CheckError::Header("unsupported required_features"));
    }
    let total_len = u64_at(bytes, 24).ok_or(CheckError::Header("truncated total_len"))?;
    if total_len != bytes.len() as u64 {
        return Err(CheckError::Length {
            expected: total_len,
            found: bytes.len() as u64,
        });
    }
    if total_len % 64 != 0 {
        return Err(CheckError::Unaligned("total_len"));
    }
    if u64_at(bytes, 32) != Some(128) {
        return Err(CheckError::Header("section_table_offset must be 128"));
    }
    let section_count = u32_at(bytes, 48).ok_or(CheckError::Header("truncated section_count"))?;
    if section_count == 0 || section_count > MAX_SECTIONS {
        return Err(CheckError::Header("section_count is out of range"));
    }
    let table_len = u64_at(bytes, 40).ok_or(CheckError::Header("truncated table_len"))?;
    if table_len != u64::from(section_count) * 128 {
        return Err(CheckError::Header("section_table_len mismatch"));
    }
    let table_end = 128_u64
        .checked_add(table_len)
        .ok_or(CheckError::Header("table end overflow"))?;
    if table_end > total_len {
        return Err(CheckError::Header("section table exceeds total_len"));
    }
    let metadata_offset =
        u64_at(bytes, 88).ok_or(CheckError::Header("truncated metadata_offset"))?;
    let metadata_len = u64_at(bytes, 96).ok_or(CheckError::Header("truncated metadata_len"))?;
    let index_offset = u64_at(bytes, 104).ok_or(CheckError::Header("truncated index_offset"))?;
    let index_len = u64_at(bytes, 112).ok_or(CheckError::Header("truncated index_len"))?;
    let chunk_table_offset =
        u64_at(bytes, 120).ok_or(CheckError::Header("truncated chunk_table_offset"))?;
    if (metadata_offset == 0) != (metadata_len == 0)
        || (flags & container4::HEADER_FLAG_METADATA != 0) != (metadata_len != 0)
    {
        return Err(CheckError::Header("metadata flags/offsets disagree"));
    }
    if (index_offset == 0) != (index_len == 0)
        || (flags & container4::HEADER_FLAG_INDEX != 0) != (index_len != 0)
    {
        return Err(CheckError::Header("index flags/offsets disagree"));
    }
    if chunk_table_offset % 64 != 0 || chunk_table_offset < 129 || chunk_table_offset > total_len {
        return Err(CheckError::Header("invalid chunk_table_offset"));
    }
    let hashed_len = chunk_table_offset - 128;
    let chunk_count = hashed_len.div_ceil(container4::CHUNK_SIZE as u64);
    if chunk_count == 0 {
        return Err(CheckError::Header("zero chunk count"));
    }
    let chunk_table_len = chunk_count
        .checked_mul(container4::CHUNK_DIGEST_LEN as u64)
        .ok_or(CheckError::Header("chunk table overflow"))?;
    let chunk_table_end = chunk_table_offset
        .checked_add(chunk_table_len)
        .ok_or(CheckError::Header("chunk table overflow"))?;
    let expected_total = align_up_u64(chunk_table_end, 64);
    if expected_total != total_len {
        return Err(CheckError::Header("total_len disagrees with chunk table"));
    }
    let padding = bytes
        .get(chunk_table_end as usize..total_len as usize)
        .ok_or(CheckError::Header("chunk padding bounds"))?;
    if padding.iter().any(|byte| *byte != 0) {
        return Err(CheckError::Header("non-zero trailing padding"));
    }
    if table_end > chunk_table_offset {
        return Err(CheckError::Header("section table overlaps content end"));
    }

    // Chunked SHA-256 verification.
    let hashed = bytes
        .get(128..chunk_table_offset as usize)
        .ok_or(CheckError::Header("hashed content bounds"))?;
    let digests = container4::chunk_digests(hashed);
    if digests.len() as u64 != chunk_count {
        return Err(CheckError::ChecksumMismatch);
    }
    for (index, digest) in digests.iter().enumerate() {
        let offset = chunk_table_offset as usize + index * 32;
        let stored = bytes
            .get(offset..offset + 32)
            .ok_or(CheckError::Header("chunk digest bounds"))?;
        if stored != digest.as_slice() {
            return Err(CheckError::ChecksumMismatch);
        }
    }
    let root = container4::root_digest(hashed_len, &digests);
    let stored_root = bytes
        .get(56..88)
        .ok_or(CheckError::Header("payload hash bounds"))?;
    if stored_root != root.as_slice() {
        return Err(CheckError::ChecksumMismatch);
    }
    let mut payload_sha256 = [0_u8; 32];
    payload_sha256.copy_from_slice(stored_root);

    // Metadata / index region bounds.
    let validate_special = |offset: u64, len: u64, label: &str| -> Result<u64, CheckError> {
        if len == 0 {
            return Ok(0);
        }
        if offset % 8 != 0 {
            return Err(CheckError::Unaligned("metadata/index offset"));
        }
        if offset < table_end {
            return Err(CheckError::Header("metadata/index overlaps section table"));
        }
        let end = offset
            .checked_add(len)
            .ok_or(CheckError::Header("metadata/index range overflow"))?;
        if end > chunk_table_offset {
            return Err(CheckError::Header("metadata/index lies outside content"));
        }
        let _ = label;
        Ok(end)
    };
    let metadata_end = validate_special(metadata_offset, metadata_len, "metadata")?;
    let index_end = validate_special(index_offset, index_len, "index")?;
    if metadata_len != 0
        && index_len != 0
        && metadata_offset < index_end
        && index_offset < metadata_end
    {
        return Err(CheckError::Overlap(
            "metadata and index overlap".to_string(),
        ));
    }
    let metadata = if metadata_len != 0 {
        if metadata_len > MAX_METADATA_BYTES as u64 {
            return Err(CheckError::Metadata("exceeds 1 MiB".to_string()));
        }
        let slice = bytes
            .get(metadata_offset as usize..metadata_end as usize)
            .ok_or_else(|| CheckError::Metadata("bounds".to_string()))?;
        let text = std::str::from_utf8(slice)
            .map_err(|_| CheckError::Metadata("not valid UTF-8".to_string()))?;
        let parsed = crate::catalog::json::parse(text.as_bytes()).map_err(CheckError::Metadata)?;
        if !matches!(parsed, crate::catalog::json::Value::Object(_)) {
            return Err(CheckError::Metadata("must be a JSON object".to_string()));
        }
        Some(slice)
    } else {
        None
    };

    if section_count != 1 {
        return Err(CheckError::Section(
            "PCK container must contain exactly one service section".to_string(),
        ));
    }
    let section_raw = bytes
        .get(128..256)
        .ok_or(CheckError::Header("truncated section"))?;
    let key = section_key(section_raw)?;
    if key.0 != 0
        || key.1 != 0
        || key.2 != 0
        || key.3 != 0
        || key.4 != 0
        || key.5 != 0
        || key.6 != SERVICE_ID_PCK
        || key.7 != 0
    {
        return Err(CheckError::Section(
            "unexpected service section key".to_string(),
        ));
    }
    let body_id = u16_at(section_raw, 0).ok_or(CheckError::Header("truncated section"))?;
    let frame_scheme = *section_raw
        .get(2)
        .ok_or(CheckError::Header("truncated section"))?;
    let coordinate_system = *section_raw
        .get(3)
        .ok_or(CheckError::Header("truncated section"))?;
    let units = u16_at(section_raw, 4).ok_or(CheckError::Header("truncated section"))?;
    let time_scale = *section_raw
        .get(6)
        .ok_or(CheckError::Header("truncated section"))?;
    let kind = *section_raw
        .get(7)
        .ok_or(CheckError::Header("truncated section"))?;
    let term_schema = u16_at(section_raw, 8).ok_or(CheckError::Header("truncated section"))?;
    let bank_kind = *section_raw
        .get(10)
        .ok_or(CheckError::Header("truncated section"))?;
    let coordinate = *section_raw
        .get(11)
        .ok_or(CheckError::Header("truncated section"))?;
    let frame_id = i32_at(section_raw, 12).ok_or(CheckError::Header("truncated section"))?;
    let validity_start = f64_at(section_raw, 16).ok_or(CheckError::Header("truncated section"))?;
    let validity_end = f64_at(section_raw, 24).ok_or(CheckError::Header("truncated section"))?;
    let term_offset = u64_at(section_raw, 32).ok_or(CheckError::Header("truncated section"))?;
    let term_len = u64_at(section_raw, 40).ok_or(CheckError::Header("truncated section"))?;
    let term_count = u64_at(section_raw, 48).ok_or(CheckError::Header("truncated section"))?;
    let target = i32_at(section_raw, 56).ok_or(CheckError::Header("truncated section"))?;
    let center = i32_at(section_raw, 60).ok_or(CheckError::Header("truncated section"))?;
    let series_id = u32_at(section_raw, 64).ok_or(CheckError::Header("truncated section"))?;
    let bank_mode = u16_at(section_raw, 68).ok_or(CheckError::Header("truncated section"))?;
    let alpha = *section_raw
        .get(70)
        .ok_or(CheckError::Header("truncated section"))?;
    let time_unit = *section_raw
        .get(71)
        .ok_or(CheckError::Header("truncated section"))?;
    let section_flags = u32_at(section_raw, 72).ok_or(CheckError::Header("truncated section"))?;
    if body_id != 0
        || frame_scheme != 0
        || coordinate_system != 0
        || units != 0
        || time_scale != 0
        || kind != 0
        || coordinate != 0
        || frame_id != 0
        || term_schema != container4::TERM_SCHEMA
        || bank_kind != BANK_KIND_AUX_TABLE as u8
        || target != 0
        || center != 0
        || series_id != SERVICE_ID_PCK
        || bank_mode != BANK_MODE_PCK
        || alpha != 0
        || time_unit != 0
        || section_flags != 0
    {
        return Err(CheckError::Section(
            "service section fields are not canonical".to_string(),
        ));
    }
    if section_raw
        .get(76..128)
        .is_none_or(|reserved| reserved.iter().any(|byte| *byte != 0))
    {
        return Err(CheckError::Section(
            "non-zero section reserved fields".to_string(),
        ));
    }
    if !validity_start.is_finite() || !validity_end.is_finite() || validity_start > validity_end {
        return Err(CheckError::Section("invalid section validity".to_string()));
    }
    if term_count == 0 || term_count > u64::from(MAX_RECORDS_PER_BANK) {
        return Err(CheckError::Section(
            "term_count is out of range".to_string(),
        ));
    }
    if term_offset % 64 != 0 || term_len % 64 != 0 || term_len == 0 {
        return Err(CheckError::Unaligned("section bank"));
    }
    if term_offset < table_end || term_offset >= chunk_table_offset {
        return Err(CheckError::Section(
            "bank offset is out of range".to_string(),
        ));
    }
    let term_end = term_offset
        .checked_add(term_len)
        .ok_or_else(|| CheckError::Section("bank end overflow".to_string()))?;
    if term_end > chunk_table_offset {
        return Err(CheckError::Section("bank lies outside content".to_string()));
    }
    // Region overlaps and zero gaps for bank/metadata/index.
    let mut covered: Vec<(u64, u64)> = vec![(term_offset, term_end)];
    if metadata_len != 0 {
        covered.push((metadata_offset, metadata_end));
    }
    if index_len != 0 {
        covered.push((index_offset, index_end));
    }
    covered.sort_by_key(|entry| entry.0);
    let mut cursor = table_end;
    for (start, end) in &covered {
        if *start < cursor {
            return Err(CheckError::Overlap(
                "bank/metadata/index regions overlap".to_string(),
            ));
        }
        let gap = bytes
            .get(cursor as usize..*start as usize)
            .ok_or(CheckError::Header("gap bounds"))?;
        if gap.iter().any(|byte| *byte != 0) {
            return Err(CheckError::Header("non-zero gap between container regions"));
        }
        cursor = *end;
    }
    let tail = bytes
        .get(cursor as usize..chunk_table_offset as usize)
        .ok_or(CheckError::Header("content tail bounds"))?;
    if tail.iter().any(|byte| *byte != 0) {
        return Err(CheckError::Header("non-zero tail before chunk table"));
    }

    let bank = bytes
        .get(term_offset as usize..term_end as usize)
        .ok_or_else(|| CheckError::Section("bank bounds".to_string()))?;
    if bank.len() as u64 != term_len {
        return Err(CheckError::Section("bank length mismatch".to_string()));
    }
    let aux = parse_aux_header(bank)?;
    if u64::from(aux.row_count) != term_count {
        return Err(CheckError::Section(
            "section term_count != OCTAUX1 row_count".to_string(),
        ));
    }
    let data_start = aux.data_off as usize;
    let data_end = data_start
        .checked_add(aux.data_len as usize)
        .ok_or_else(|| CheckError::Aux("payload range overflow".to_string()))?;
    let payload = bank
        .get(data_start..data_end)
        .ok_or_else(|| CheckError::Aux("payload bounds".to_string()))?;
    let pck = parse_pck_payload(payload, aux.row_count)?;
    let coverage_start_jd = et_to_jd(pck.coverage_et.0);
    let coverage_end_jd = et_to_jd(pck.coverage_et.1);
    if (validity_start - coverage_start_jd).abs() > 1e-8
        || (validity_end - coverage_end_jd).abs() > 1e-8
    {
        return Err(CheckError::ValidityMismatch {
            start_jd: validity_start,
            end_jd: validity_end,
            coverage_start_jd,
            coverage_end_jd,
        });
    }
    let file_sha256 = sha256::hash(bytes);
    Ok(CheckReport {
        file_bytes: bytes.len(),
        file_sha256,
        total_len,
        section_count,
        metadata_offset,
        metadata_len,
        metadata,
        payload_sha256,
        section_validity: (validity_start, validity_end),
        bank,
        row_count: aux.row_count,
        aux_kind: AUX_KIND_PCK,
        aux_schema: AUX_SCHEMA_PCK,
        payload,
        pck,
    })
}

/// CLI entry point for `cargo xtask pck check ...`.
pub fn run_cli(arguments: &[String]) -> Result<String, String> {
    let mut input: Option<PathBuf> = None;
    let mut inspect_details = false;
    let mut index = 0_usize;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "-h" | "--help" => return crate::pck::run_cli(&["--help".to_string()]),
            "--in" | "--raw" => {
                let option = arguments[index].clone();
                index += 1;
                let value = arguments
                    .get(index)
                    .ok_or_else(|| format!("{option} requires a path"))?;
                if input.is_some() {
                    return Err("use only one --in/--raw input file".to_string());
                }
                input = Some(PathBuf::from(value));
            }
            "--inspect" => inspect_details = true,
            other => return Err(format!("unknown pck check option '{other}'")),
        }
        index += 1;
    }
    let input = input.ok_or_else(|| "pck check requires --in FILE".to_string())?;
    let bytes = fs::read(&input).map_err(|error| format!("{}: {error}", input.display()))?;
    let sha = sha256::to_hex(&sha256::hash(&bytes));
    if bytes.starts_with(b"DAF/PCK ") {
        let parsed = verify_raw_bytes(&bytes).map_err(|error| error.to_string())?;
        let mut report = String::new();
        report.push_str("pck check: ok (raw DAF/PCK)\n");
        report.push_str(&format!(
            "  file: {} bytes={} sha256={}\n",
            input.display(),
            bytes.len(),
            sha
        ));
        report.push_str(&format!(
            "  daf: endian={} nd={} ni={} fward={} bward={} free={} locifn='{}'\n",
            parsed.daf.endian.name(),
            parsed.daf.nd,
            parsed.daf.ni,
            parsed.daf.fward,
            parsed.daf.bward,
            parsed.daf.free_word,
            parsed.daf.locifn
        ));
        report.push_str(&format!("  segments: {}\n", parsed.segments.len()));
        for segment in &parsed.segments {
            let details = match &segment.trailer {
                crate::pck::PckTrailer::Type2 {
                    init_et,
                    interval_et,
                    rsize,
                    records,
                } => format!(
                    "type=2 init_et={init_et} interval_et={interval_et} rsize={rsize} n={records}"
                ),
                crate::pck::PckTrailer::Type20 {
                    ascale,
                    tscale,
                    init_jd,
                    init_fr,
                    interval_days,
                    rsize,
                    records,
                } => format!(
                    "type=20 ascale={ascale} tscale={tscale} initjd={init_jd} initfr={init_fr} intlen_days={interval_days} rsize={rsize} n={records}"
                ),
            };
            report.push_str(&format!(
                "  segment {}: name='{}' class={} base={} {} source_degree={} degree={} records={} coverage_et={}..{} ({:.6}..{:.6} JD)\n",
                segment.summary_index,
                segment.name,
                segment.frame_class_id,
                segment.base_frame_id,
                details,
                segment.source_degree,
                segment.degree,
                segment.record_count,
                segment.start_et,
                segment.end_et,
                et_to_jd(segment.start_et),
                et_to_jd(segment.end_et)
            ));
        }
        return Ok(report);
    }
    if bytes.starts_with(b"OCTANT\0\0") {
        let report = verify_container(&bytes).map_err(|error| error.to_string())?;
        let mut out = String::new();
        out.push_str("pck check: ok (v6 container)\n");
        out.push_str(&format!(
            "  file: {} bytes={} sha256={}\n",
            input.display(),
            report.file_bytes,
            sha
        ));
        out.push_str(&format!(
            "  container: total_len={} sections={} metadata={} bytes payload_sha256={}\n",
            report.total_len,
            report.section_count,
            report.metadata_len,
            sha256::to_hex(&report.payload_sha256)
        ));
        out.push_str(&format!(
            "  section: validity_jd={:.9}..{:.9} bank_len={} row_count={}\n",
            report.section_validity.0,
            report.section_validity.1,
            report.bank.len(),
            report.row_count
        ));
        out.push_str(&format!(
            "  bank: OCTAUX1 aux_kind={} aux_schema={} payload={} bytes\n",
            report.aux_kind,
            report.aux_schema,
            report.payload.len()
        ));
        out.push_str(&format!(
            "  payload: OCTPCK1 segments={} total_records={} coverage_et={}..{} ({:.6}..{:.6} JD)\n",
            report.pck.segment_count,
            report.pck.total_records,
            report.pck.coverage_et.0,
            report.pck.coverage_et.1,
            et_to_jd(report.pck.coverage_et.0),
            et_to_jd(report.pck.coverage_et.1)
        ));
        if inspect_details {
            for (index, segment) in report.pck.segments.iter().enumerate() {
                out.push_str(&format!(
                    "  segment {index}: body={} class={} base={} scheme={} start_et={} end_et={} interval_et={} records={} degree={} records_off={} records_bytes={}\n",
                    segment.body_id,
                    segment.frame_class_id,
                    segment.base_frame_id,
                    segment.base_frame_scheme,
                    segment.start_et,
                    segment.end_et,
                    segment.interval_et,
                    segment.record_count,
                    segment.degree,
                    segment.records_off,
                    segment.records.len()
                ));
            }
        }
        return Ok(out);
    }
    let error = PckConvertError::BadMagic;
    Err(error.to_string())
}
