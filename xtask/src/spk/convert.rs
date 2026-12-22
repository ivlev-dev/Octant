//! Streaming DAF/SPK → Octant v6 `OCTNUM5` converter.

use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{Seek, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};

use crate::container4::{
    self, NUM_ENCODING_CHEB_TABLE, NUM_ENCODING_CHEB_UNIFORM_FIXED, NUM_ENCODING_CHEB_VELOCITY,
    NUM_ENCODING_ELEMENTS, NUM_ENCODING_KEPLER, NUM_ENCODING_MDA, NUM_ENCODING_TABULAR,
    NUM_FLAG_DERIVED_VELOCITY, NUM_FLAG_LAGRANGE, NUM_FLAG_LAGRANGE18, NUM_FLAG_SPLIT_HERMITE,
    NUM_FLAG_STORED_VELOCITY, NUM_FLAG_UNIFORM_GRID, NUM_FLAG_VELOCITY_ONLY, NumericBankHeader,
    SectionHeaderV4,
};
use crate::sha256::{self, Sha256};
use crate::spk::daf::{self, Endian, SegmentSummary};
use crate::spk::mmap;
use crate::spk::source_manifest::{self, SourceManifest};

const JD_J2000: f64 = 2_451_545.0;
const SECONDS_PER_DAY: f64 = 86_400.0;
const THEORY_ID: u16 = 12;
const FRAME_SCHEME_OCTANT: u8 = 0;
const FRAME_ICRF_J2000: i32 = 5;
const FRAME_NAIF_J2000: i32 = 1;
const FRAME_NAIF_ECLIPJ2000: i32 = 17;
const FRAME_NAIF_ECLIPJ2000_DE405: i32 = 1_900_017;
const OBLIQUITY_J2000_ARCSEC: f64 = 84_381.448;
const OBLIQUITY_DE405_ARCSEC: f64 = 84_381.412;

fn align(value: usize, alignment: usize) -> usize {
    value.div_ceil(alignment) * alignment
}

fn et_to_jd(seconds: f64) -> f64 {
    JD_J2000 + seconds / SECONDS_PER_DAY
}

/// Read-only rotation matrix mapping an input fixed frame to canonical ICRF/J2000.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rotation {
    m: [[f64; 3]; 3],
    identity: bool,
}

impl Rotation {
    /// Identity rotation.
    #[must_use]
    pub const fn identity() -> Self {
        Self {
            m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            identity: true,
        }
    }

    /// Rotation about an axis by an angle in arcseconds.
    #[must_use]
    pub fn axis_arcsec(axis: u8, arcsec: f64) -> Self {
        let angle = arcsec * PI / (180.0 * 3600.0);
        if angle == 0.0 {
            return Self::identity();
        }
        let (s, c) = angle.sin_cos();
        let m = match axis {
            b'x' | b'X' => [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]],
            b'y' | b'Y' => [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]],
            _ => [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]],
        };
        Self { m, identity: false }
    }

    /// True for the identity transform.
    #[must_use]
    pub const fn is_identity(&self) -> bool {
        self.identity
    }

    /// Applies the rotation to a 3-vector.
    #[must_use]
    pub fn apply(&self, v: [f64; 3]) -> [f64; 3] {
        if self.identity {
            return v;
        }
        [
            self.m[0][0] * v[0] + self.m[0][1] * v[1] + self.m[0][2] * v[2],
            self.m[1][0] * v[0] + self.m[1][1] * v[1] + self.m[1][2] * v[2],
            self.m[2][0] * v[0] + self.m[2][1] * v[1] + self.m[2][2] * v[2],
        ]
    }
}

/// A user-supplied fixed frame definition (`--fixed-frame`).
#[derive(Clone, Debug)]
pub struct FixedFrame {
    /// Frame id accepted in SPK summaries.
    pub id: i32,
    /// Rotation to canonical ICRF/J2000.
    pub rotation: Rotation,
}

/// Parses one `--fixed-frame` specification.
///
/// Accepted forms: `ID:identity`, `ID:rotx:ARCSEC` (also `x`, `roty`, `y`,
/// `rotz`, `z`); `:` may be replaced by `=`.
pub fn parse_fixed_frame(spec: &str) -> Result<FixedFrame, String> {
    let normalized = spec.replace('=', ":");
    let parts: Vec<&str> = normalized.split(':').filter(|p| !p.is_empty()).collect();
    if parts.len() < 2 {
        return Err(format!(
            "invalid --fixed-frame '{spec}'; expected ID:identity or ID:rotx:ARCSEC"
        ));
    }
    let id: i32 = parts[0]
        .parse()
        .map_err(|_| format!("invalid fixed frame id '{}'", parts[0]))?;
    match parts[1] {
        "identity" | "none" | "0" => Ok(FixedFrame {
            id,
            rotation: Rotation::identity(),
        }),
        "rotx" | "x" | "roty" | "y" | "rotz" | "z" => {
            if parts.len() != 3 {
                return Err(format!(
                    "--fixed-frame '{spec}' requires an angle in arcseconds"
                ));
            }
            let arcsec: f64 = parts[2]
                .parse()
                .map_err(|_| format!("invalid angle '{}' in --fixed-frame", parts[2]))?;
            if !arcsec.is_finite() {
                return Err("non-finite --fixed-frame angle".to_string());
            }
            let axis = match parts[1] {
                "rotx" | "x" => b'x',
                "roty" | "y" => b'y',
                _ => b'z',
            };
            Ok(FixedFrame {
                id,
                rotation: Rotation::axis_arcsec(axis, arcsec),
            })
        }
        other => Err(format!(
            "unknown --fixed-frame transform '{other}'; expected identity, rotx, roty or rotz"
        )),
    }
}

fn rotation_for_frame(
    frame: i32,
    target: i32,
    center: i32,
    custom: &[FixedFrame],
) -> Result<Rotation, String> {
    if let Some(entry) = custom.iter().find(|entry| entry.id == frame) {
        return Ok(entry.rotation);
    }
    match frame {
        FRAME_NAIF_J2000 => Ok(Rotation::identity()),
        FRAME_NAIF_ECLIPJ2000 => Ok(Rotation::axis_arcsec(b'x', OBLIQUITY_J2000_ARCSEC)),
        FRAME_NAIF_ECLIPJ2000_DE405 => Ok(Rotation::axis_arcsec(b'x', OBLIQUITY_DE405_ARCSEC)),
        _ => Err(format!(
            "UnsupportedDynamicFrame {{ target: {target}, center: {center}, frame_id: {frame} }}"
        )),
    }
}

fn body_id_for_target(target: i32) -> u16 {
    match target {
        1 | 199 => 1,
        2 | 299 => 2,
        399 => 3,
        4 | 499 => 4,
        5 | 599 => 5,
        6 | 699 => 6,
        7 | 799 => 7,
        8 | 899 => 8,
        3 => 9,
        10 => 10,
        9 | 999 => 11,
        301 => 12,
        _ => 0,
    }
}

fn integral(value: f64, label: &str) -> Result<u64, String> {
    if !value.is_finite() || value < 0.0 || value.fract() != 0.0 || value > 9_007_199_254_740_992.0
    {
        return Err(format!("{label} is not a non-negative integer: {value}"));
    }
    Ok(value as u64)
}

fn read_f64_at(data: &[u8], endian: Endian, offset: usize, label: &str) -> Result<f64, String> {
    endian
        .read_f64(data, offset)
        .map_err(|error| format!("{label}: {error}"))
}

fn check_rotation_supported(rotation: &Rotation, summary: &SegmentSummary) -> Result<(), String> {
    if !rotation.is_identity() {
        return Err(format!(
            "UnsupportedFrameRotation {{ target: {}, center: {}, spk_type: {}, frame_id: {} }}",
            summary.target, summary.center, summary.spk_type, summary.frame
        ));
    }
    Ok(())
}

/// One input SPK file (path, size, digest and read-only mapping).
pub struct InputFile {
    pub path: String,
    pub name: String,
    pub bytes: u64,
    pub mmap: mmap::Mapped,
    pub _file: File,
    pub endian: Endian,
}

fn open_input(path: &Path) -> Result<InputFile, String> {
    let (file, mmap) =
        mmap::map_file(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let info = daf::parse(&mmap).map_err(|error| format!("{}: {error}", path.display()))?;
    let name = path
        .file_name()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    Ok(InputFile {
        path: path.display().to_string(),
        name,
        bytes: mmap.len() as u64,
        mmap,
        _file: file,
        endian: info.endian,
    })
}

/// Hashes one mapped input file with the xtask's FIPS 180-4 SHA-256.
fn hash_input_bytes(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    for chunk in data.chunks(1 << 20) {
        hasher.update(chunk);
    }
    hasher.finish()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TabKind {
    /// SPKR08/SPKR09 window placement (SPK types 8, 9, 12, 13).
    Lagrange,
    /// SPKR18/SPKR19 boundary-truncated window placement (type 18/19 subtype 1).
    Lagrange18,
    /// SPKR09 window placement (type 12/13).
    Hermite,
    /// SPKR19 boundary-truncated window placement (type 19 subtype 2).
    Hermite19,
    SplitHermite,
}

#[derive(Clone, Debug)]
enum SegLayout {
    ChebUniformFixed {
        endian: Endian,
        data_byte: usize,
        record_bytes: usize,
        kp: usize,
        stored: bool,
        init: f64,
        step: f64,
        n: u64,
    },
    ChebTable {
        endian: Endian,
        packets_byte: usize,
        packet_stride_bytes: usize,
        extra_bytes: usize,
        kp: usize,
        n: u64,
    },
    ChebVelocity {
        endian: Endian,
        data_byte: usize,
        record_bytes: usize,
        k: usize,
        init_sec: f64,
        step_sec: f64,
        dscale: f64,
        tscale: f64,
        n: u64,
    },
    Tabular {
        endian: Endian,
        data_byte: usize,
        time_tags_byte: Option<usize>,
        n: u64,
        components: usize,
        degree_window: u16,
        kind: TabKind,
        uniform: bool,
        grid_init: f64,
        grid_step: f64,
    },
    Mda {
        endian: Endian,
        data_byte: usize,
        epochs_byte: usize,
        dlsize: usize,
        maxdim: u8,
        n: u64,
    },
    Kepler {
        endian: Endian,
        states_byte: usize,
        epochs_byte: usize,
        n: u64,
        gm: f64,
        uniform: bool,
        grid_init: f64,
        grid_step: f64,
    },
    Elements {
        aux: Vec<f64>,
        params: usize,
    },
}

#[derive(Clone, Debug)]
struct RawSeg {
    source: usize,
    target: i32,
    center: i32,
    spk_type: i32,
    original_frame: i32,
    priority: u32,
    valid_start_sec: f64,
    valid_end_sec: f64,
    rotation: Rotation,
    layout: SegLayout,
}

fn validate_epochs(
    data: &[u8],
    endian: Endian,
    offset: usize,
    n: u64,
    label: &str,
) -> Result<(), String> {
    let mut previous = f64::NEG_INFINITY;
    for index in 0..n {
        let at = offset
            .checked_add(usize::try_from(index).map_err(|_| "epoch index overflow")? * 8)
            .ok_or("epoch offset overflow")?;
        let value = read_f64_at(data, endian, at, label)?;
        if !value.is_finite() {
            return Err(format!("{label}: non-finite epoch at record {index}"));
        }
        if index > 0 && value <= previous {
            return Err(format!("{label}: epochs are not strictly increasing"));
        }
        previous = value;
    }
    Ok(())
}

fn parse_layouts(
    input_index: usize,
    data: &[u8],
    endian: Endian,
    summary: &SegmentSummary,
    custom_frames: &[FixedFrame],
    skip_frames: bool,
    skipped: &mut Vec<(i32, i32, i32)>,
) -> Result<Vec<RawSeg>, String> {
    let rotation =
        match rotation_for_frame(summary.frame, summary.target, summary.center, custom_frames) {
            Ok(rotation) => rotation,
            Err(error) => {
                if skip_frames {
                    skipped.push((summary.target, summary.center, summary.frame));
                    return Ok(Vec::new());
                }
                return Err(error);
            }
        };
    let start_byte =
        usize::try_from(summary.start_word * 8).map_err(|_| "segment offset overflow")?;
    let end_byte =
        usize::try_from((summary.end_word + 1) * 8).map_err(|_| "segment end overflow")?;
    if end_byte > data.len() || start_byte >= end_byte {
        return Err(format!(
            "SPK segment {}<-{} has a byte range outside the file",
            summary.target, summary.center
        ));
    }
    let words = (end_byte - start_byte) / 8;
    let word_at = |index: usize| -> Result<f64, String> {
        let offset = start_byte
            .checked_add(index.checked_mul(8).ok_or("word offset overflow")?)
            .ok_or("word offset overflow")?;
        read_f64_at(data, endian, offset, "SPK segment")
    };
    let int_at =
        |index: usize, label: &str| -> Result<u64, String> { integral(word_at(index)?, label) };
    let make = |layout: SegLayout, valid_start: f64, valid_end: f64| RawSeg {
        source: input_index,
        target: summary.target,
        center: summary.center,
        spk_type: summary.spk_type,
        original_frame: summary.frame,
        priority: (input_index as u32) + 1,
        valid_start_sec: valid_start,
        valid_end_sec: valid_end,
        rotation,
        layout,
    };
    let mut out = Vec::new();
    match summary.spk_type {
        1 => {
            check_rotation_supported(&rotation, summary)?;
            let layout =
                daf::parse_type1(data, endian, summary).map_err(|error| error.to_string())?;
            let dlsize = usize::from(layout.dlsize);
            out.push(make(
                SegLayout::Mda {
                    endian,
                    data_byte: layout.start_byte,
                    epochs_byte: layout.epochs_byte,
                    dlsize,
                    maxdim: layout.maxdim,
                    n: layout.records,
                },
                summary.start_sec,
                summary.end_sec,
            ));
        }
        21 => {
            check_rotation_supported(&rotation, summary)?;
            let layout =
                daf::parse_type21(data, endian, summary).map_err(|error| error.to_string())?;
            let dlsize = usize::from(layout.dlsize);
            out.push(make(
                SegLayout::Mda {
                    endian,
                    data_byte: layout.start_byte,
                    epochs_byte: layout.epochs_byte,
                    dlsize,
                    maxdim: layout.maxdim,
                    n: layout.records,
                },
                summary.start_sec,
                summary.end_sec,
            ));
        }
        2 | 3 => {
            if words < 4 {
                return Err("Chebyshev segment has no directory".to_string());
            }
            let init = word_at(words - 4)?;
            let intlen = word_at(words - 3)?;
            let rsize = int_at(words - 2, "RSIZE")?;
            let n = int_at(words - 1, "record count")?;
            if !init.is_finite() || !intlen.is_finite() || intlen <= 0.0 || n == 0 {
                return Err(format!(
                    "SPK type {} segment {}<-{} has an invalid directory",
                    summary.spk_type, summary.target, summary.center
                ));
            }
            let expected = 4_u64
                .checked_add(n.checked_mul(rsize).ok_or("segment size overflow")?)
                .ok_or("segment size overflow")?;
            if expected != words as u64 {
                return Err(format!(
                    "SPK segment {}<-{} spans {words} words, directory implies {expected}",
                    summary.target, summary.center
                ));
            }
            let rsize = usize::try_from(rsize).map_err(|_| "RSIZE overflow")?;
            if rsize <= 2 {
                return Err("Chebyshev RSIZE is too small".to_string());
            }
            let sets = if summary.spk_type == 2 { 3 } else { 6 };
            if (rsize - 2) % sets != 0 {
                return Err("Chebyshev RSIZE is inconsistent with the SPK type".to_string());
            }
            let kp = (rsize - 2) / sets;
            if kp == 0 || kp > 64 {
                return Err(format!(
                    "Chebyshev coefficient count {kp} is outside 1..=64"
                ));
            }
            out.push(make(
                SegLayout::ChebUniformFixed {
                    endian,
                    data_byte: start_byte,
                    record_bytes: rsize * 8,
                    kp,
                    stored: summary.spk_type == 3,
                    init,
                    step: intlen,
                    n,
                },
                summary.start_sec,
                summary.end_sec,
            ));
        }
        5 => {
            if words < 2 {
                return Err("type 5 segment is too short".to_string());
            }
            let n = int_at(words - 1, "type 5 record count")?;
            let gm = word_at(words - 2)?;
            if n == 0 || !gm.is_finite() || gm <= 0.0 {
                return Err(format!(
                    "SPK type 5 segment {}<-{} has invalid GM or count",
                    summary.target, summary.center
                ));
            }
            let needed = n
                .checked_mul(7)
                .and_then(|value| value.checked_add(2))
                .ok_or("type 5 size overflow")?;
            if needed > words as u64 {
                return Err("type 5 segment is truncated".to_string());
            }
            let directory = words as u64 - needed;
            if directory != n / 100 && directory != n.saturating_sub(1) / 100 {
                return Err(format!(
                    "type 5 segment has inconsistent directory {directory}"
                ));
            }
            let states_byte = start_byte;
            let epochs_byte = start_byte
                .checked_add(usize::try_from(n).map_err(|_| "count overflow")? * 6 * 8)
                .ok_or("epoch offset overflow")?;
            validate_epochs(data, endian, epochs_byte, n, "type 5 epochs")?;
            let first = read_f64_at(data, endian, epochs_byte, "type 5 epochs")?;
            let mut uniform = n > 1;
            let mut step = 0.0_f64;
            if uniform {
                let second = read_f64_at(data, endian, epochs_byte + 8, "type 5 epochs")?;
                step = second - first;
                if !(step > 0.0 && step.is_finite()) {
                    uniform = false;
                } else {
                    for index in 1..n {
                        let at = epochs_byte
                            + usize::try_from(index).map_err(|_| "epoch index overflow")? * 8;
                        let value = read_f64_at(data, endian, at, "type 5 epochs")?;
                        let diff = value - first - step * index as f64;
                        if diff.abs() > 1e-9 * step.abs().max(1.0) {
                            uniform = false;
                            break;
                        }
                    }
                }
            }
            out.push(make(
                SegLayout::Kepler {
                    endian,
                    states_byte,
                    epochs_byte,
                    n,
                    gm,
                    uniform,
                    grid_init: first,
                    grid_step: step,
                },
                summary.start_sec,
                summary.end_sec,
            ));
        }
        8 | 9 | 12 | 13 | 18 => {
            let parsed =
                parse_tabular_type(summary.spk_type, data, endian, start_byte, words, summary)?;
            out.push(make(parsed, summary.start_sec, summary.end_sec));
        }
        14 => {
            out.push(make(
                parse_type14(data, endian, start_byte, words, summary)?,
                summary.start_sec,
                summary.end_sec,
            ));
        }
        19 => {
            let mut minis = parse_type19(
                data,
                endian,
                start_byte,
                words,
                summary,
                input_index,
                rotation,
            )?;
            out.append(&mut minis);
        }
        15 | 17 => {
            let (expected_min, expected_max) = if summary.spk_type == 15 {
                (16_usize, 17_usize)
            } else {
                (12, 12)
            };
            if words < expected_min || words > expected_max {
                return Err(format!(
                    "SPK type {} segment {}<-{} has {words} parameters, expected {expected_min}",
                    summary.spk_type, summary.target, summary.center
                ));
            }
            let mut params = Vec::with_capacity(words);
            for index in 0..words {
                let value = word_at(index)?;
                if !value.is_finite() {
                    return Err("SPK elements segment contains a non-finite parameter".to_string());
                }
                params.push(value);
            }
            if summary.spk_type == 15 {
                while params.len() < 17 {
                    params.push(0.0);
                }
                if !rotation.is_identity() {
                    for range in [1..4, 4..7, 10..13] {
                        let v = [
                            params[range.start],
                            params[range.start + 1],
                            params[range.start + 2],
                        ];
                        let r = rotation.apply(v);
                        params[range.start] = r[0];
                        params[range.start + 1] = r[1];
                        params[range.start + 2] = r[2];
                    }
                }
            } else if !rotation.is_identity() {
                // Type 17: the pole RA/dec is the only frame-relative vector.
                let ra = params[10];
                let dec = params[11];
                let (sin_dec, cos_dec) = dec.sin_cos();
                let (sin_ra, cos_ra) = ra.sin_cos();
                let v = [cos_dec * cos_ra, cos_dec * sin_ra, sin_dec];
                let r = rotation.apply(v);
                let norm = (r[0] * r[0] + r[1] * r[1] + r[2] * r[2]).sqrt();
                if norm == 0.0 || !norm.is_finite() {
                    return Err("type 17 pole rotation failed".to_string());
                }
                let z = (r[2] / norm).clamp(-1.0, 1.0);
                params[10] = r[1].atan2(r[0]).rem_euclid(2.0 * PI);
                params[11] = z.asin();
            }
            let params_len = params.len();
            out.push(make(
                SegLayout::Elements {
                    aux: params,
                    params: params_len,
                },
                summary.start_sec,
                summary.end_sec,
            ));
        }
        20 => {
            if words < 7 {
                return Err("type 20 segment is too short".to_string());
            }
            let tail = words - 7;
            let dscale = word_at(tail)?;
            let tscale = word_at(tail + 1)?;
            let initjd = word_at(tail + 2)?;
            let initfr = word_at(tail + 3)?;
            let intlen = word_at(tail + 4)?;
            let rsize = int_at(tail + 5, "type 20 RSIZE")?;
            let n = int_at(tail + 6, "type 20 record count")?;
            if !dscale.is_finite()
                || !tscale.is_finite()
                || dscale <= 0.0
                || tscale <= 0.0
                || !initjd.is_finite()
                || !initfr.is_finite()
                || !intlen.is_finite()
                || intlen <= 0.0
                || n == 0
            {
                return Err("type 20 segment has invalid tail parameters".to_string());
            }
            if rsize < 3 || rsize % 3 != 0 {
                return Err(format!("type 20 RSIZE {rsize} is invalid"));
            }
            let k = usize::try_from(rsize / 3 - 1).map_err(|_| "RSIZE overflow")?;
            if k == 0 || k > 64 {
                return Err(format!("type 20 coefficient count {k} is outside 1..=64"));
            }
            let expected = n
                .checked_mul(rsize)
                .and_then(|value| value.checked_add(7))
                .ok_or("type 20 size overflow")?;
            if expected != words as u64 {
                return Err(format!(
                    "type 20 segment {}<-{} spans {words} words, tail implies {expected}",
                    summary.target, summary.center
                ));
            }
            let init_sec = (initjd + initfr - JD_J2000) * SECONDS_PER_DAY;
            let step_sec = intlen * SECONDS_PER_DAY;
            if !init_sec.is_finite() || !step_sec.is_finite() || step_sec <= 0.0 {
                return Err("type 20 timestamps overflow".to_string());
            }
            out.push(make(
                SegLayout::ChebVelocity {
                    endian,
                    data_byte: start_byte,
                    record_bytes: usize::try_from(rsize).map_err(|_| "RSIZE overflow")? * 8,
                    k,
                    init_sec,
                    step_sec,
                    dscale,
                    tscale,
                    n,
                },
                summary.start_sec,
                summary.end_sec,
            ));
        }
        other => {
            return Err(format!(
                "UnsupportedSpkType {{ spk_type: {other}, target: {}, center: {} }}",
                summary.target, summary.center
            ));
        }
    }
    Ok(out)
}

fn parse_tabular_type(
    spk_type: i32,
    data: &[u8],
    endian: Endian,
    start_byte: usize,
    words: usize,
    summary: &SegmentSummary,
) -> Result<SegLayout, String> {
    let word_at = |index: usize| -> Result<f64, String> {
        let offset = start_byte
            .checked_add(index.checked_mul(8).ok_or("word offset overflow")?)
            .ok_or("word offset overflow")?;
        read_f64_at(data, endian, offset, "tabular segment")
    };
    let int_at =
        |index: usize, label: &str| -> Result<u64, String> { integral(word_at(index)?, label) };
    match spk_type {
        8 | 12 => {
            if words < 4 {
                return Err(format!("SPK type {spk_type} segment is too short"));
            }
            let n = int_at(words - 1, "tabular record count")?;
            let param = int_at(words - 2, "tabular degree/window")?;
            let step = word_at(words - 3)?;
            let epoch = word_at(words - 4)?;
            if n == 0
                || !step.is_finite()
                || step <= 0.0
                || !epoch.is_finite()
                || n.checked_mul(6).and_then(|value| value.checked_add(4)) != Some(words as u64)
            {
                return Err(format!(
                    "SPK type {spk_type} segment {}<-{} has an invalid directory",
                    summary.target, summary.center
                ));
            }
            let (components, degree_window, kind) = if spk_type == 8 {
                if param == 0 || param > 64 || n <= param {
                    return Err("type 8 degree/count is invalid".to_string());
                }
                (6_usize, param as u16, TabKind::Lagrange)
            } else {
                let window = param.checked_add(1).ok_or("type 12 window overflow")?;
                if !(2..=64).contains(&window) || n < window {
                    return Err("type 12 window/count is invalid".to_string());
                }
                (6_usize, window as u16, TabKind::Hermite)
            };
            Ok(SegLayout::Tabular {
                endian,
                data_byte: start_byte,
                time_tags_byte: None,
                n,
                components,
                degree_window,
                kind,
                uniform: true,
                grid_init: epoch,
                grid_step: step,
            })
        }
        9 | 13 => {
            if words < 2 {
                return Err(format!("SPK type {spk_type} segment is too short"));
            }
            let n = int_at(words - 1, "tabular record count")?;
            let param = int_at(words - 2, "tabular degree/window")?;
            if n == 0 {
                return Err("tabular segment has zero records".to_string());
            }
            let needed = n
                .checked_mul(7)
                .and_then(|value| value.checked_add(2))
                .ok_or("tabular size overflow")?;
            if needed > words as u64 {
                return Err(format!("SPK type {spk_type} segment is truncated"));
            }
            let directory = words as u64 - needed;
            if directory != n / 100 && directory != n.saturating_sub(1) / 100 {
                return Err(format!(
                    "SPK type {spk_type} segment has inconsistent directory {directory}"
                ));
            }
            let (degree_window, kind) = if spk_type == 9 {
                if param == 0 || param > 64 || n <= param {
                    return Err("type 9 degree/count is invalid".to_string());
                }
                (param as u16, TabKind::Lagrange)
            } else {
                let window = param.checked_add(1).ok_or("type 13 window overflow")?;
                if !(2..=64).contains(&window) || n < window {
                    return Err("type 13 window/count is invalid".to_string());
                }
                (window as u16, TabKind::Hermite)
            };
            let epochs_byte = start_byte
                .checked_add(usize::try_from(n).map_err(|_| "count overflow")? * 6 * 8)
                .ok_or("epoch offset overflow")?;
            validate_epochs(data, endian, epochs_byte, n, "tabular epochs")?;
            Ok(SegLayout::Tabular {
                endian,
                data_byte: start_byte,
                time_tags_byte: Some(epochs_byte),
                n,
                components: 6,
                degree_window,
                kind,
                uniform: false,
                grid_init: 0.0,
                grid_step: 0.0,
            })
        }
        18 => {
            if words < 3 {
                return Err("type 18 segment is too short".to_string());
            }
            let n = int_at(words - 1, "type 18 record count")?;
            let window = int_at(words - 2, "type 18 window")?;
            let subtype = int_at(words - 3, "type 18 subtype")?;
            let (components, kind, degree_window) = match subtype {
                0 => {
                    if !(2..=64).contains(&window) {
                        return Err("type 18 subtype 0 window is invalid".to_string());
                    }
                    (12_usize, TabKind::SplitHermite, window as u16)
                }
                1 => {
                    if !(2..=64).contains(&window) {
                        return Err("type 18 subtype 1 window is invalid".to_string());
                    }
                    if window % 2 != 0 {
                        return Err("type 18 subtype 1 window must be even".to_string());
                    }
                    (6_usize, TabKind::Lagrange18, (window - 1) as u16)
                }
                other => {
                    return Err(format!(
                        "UnsupportedSpkType {{ spk_type: 18, subtype: {other} }}"
                    ));
                }
            };
            if n == 0 || n < window {
                return Err("type 18 count is smaller than the window".to_string());
            }
            let needed = n
                .checked_mul((components + 1) as u64)
                .and_then(|value| value.checked_add(3))
                .ok_or("type 18 size overflow")?;
            if needed > words as u64 {
                return Err("type 18 segment is truncated".to_string());
            }
            let directory = words as u64 - needed;
            if directory != n / 100 && directory != n.saturating_sub(1) / 100 {
                return Err(format!(
                    "type 18 segment has inconsistent directory {directory}"
                ));
            }
            let epochs_byte = start_byte
                .checked_add(usize::try_from(n).map_err(|_| "count overflow")? * components * 8)
                .ok_or("epoch offset overflow")?;
            validate_epochs(data, endian, epochs_byte, n, "type 18 epochs")?;
            Ok(SegLayout::Tabular {
                endian,
                data_byte: start_byte,
                time_tags_byte: Some(epochs_byte),
                n,
                components,
                degree_window,
                kind,
                uniform: false,
                grid_init: 0.0,
                grid_step: 0.0,
            })
        }
        _ => Err("internal: not a tabular type".to_string()),
    }
}

fn parse_type14(
    data: &[u8],
    endian: Endian,
    start_byte: usize,
    words: usize,
    summary: &SegmentSummary,
) -> Result<SegLayout, String> {
    if words < 17 {
        return Err("type 14 segment is too short for metadata".to_string());
    }
    let meta_base = words - 17;
    let meta_word = |index: usize| -> Result<u64, String> {
        let offset = start_byte
            .checked_add((meta_base + index) * 8)
            .ok_or("metadata offset overflow")?;
        integral(
            read_f64_at(data, endian, offset, "type 14 metadata")?,
            "type 14 metadata",
        )
    };
    let meta0 = meta_word(0)?;
    let meta1 = meta_word(1)?;
    let meta5 = meta_word(5)?;
    let meta6 = meta_word(6)?;
    let meta10 = meta_word(10)?;
    let meta11 = meta_word(11)?;
    let meta14 = meta_word(14)?;
    let meta15 = meta_word(15)?;
    let meta16 = meta_word(16)?;
    if meta16 != 17 || meta1 == 0 {
        return Err("type 14 metadata has an unexpected version/size".to_string());
    }
    let n = meta11;
    if n == 0 || meta6 != n {
        return Err("type 14 metadata has inconsistent record counts".to_string());
    }
    let extra = meta15;
    if extra > 1 {
        return Err("type 14 metadata has an unexpected per-packet prefix".to_string());
    }
    let rs = usize::try_from(meta14).map_err(|_| "type 14 RSIZE overflow")?;
    if rs <= 2 || (rs - 2) % 6 != 0 {
        return Err("type 14 RSIZE is inconsistent".to_string());
    }
    let kp = (rs - 2) / 6;
    if kp == 0 || kp > 64 {
        return Err("type 14 degree is outside the supported range".to_string());
    }
    let const_word = meta0.checked_add(0).ok_or("type 14 constants overflow")?;
    let const_val = integral(
        read_f64_at(
            data,
            endian,
            start_byte
                .checked_add(usize::try_from(const_word * 8).map_err(|_| "overflow")?)
                .ok_or("overflow")?,
            "type 14 constants",
        )?,
        "type 14 constants",
    )?;
    if const_val as usize != kp {
        return Err("type 14 constants disagree with the packet degree".to_string());
    }
    let stride_words = rs
        .checked_add(usize::try_from(extra).map_err(|_| "overflow")?)
        .ok_or("type 14 stride overflow")?;
    let packets_end = meta10
        .checked_add(n.checked_mul(stride_words as u64).ok_or("size overflow")?)
        .ok_or("type 14 packet range overflow")?;
    if packets_end > words as u64 {
        return Err("type 14 packet range lies outside the segment".to_string());
    }
    if meta5 + meta6 > words as u64 {
        return Err("type 14 reference epochs lie outside the segment".to_string());
    }
    let packets_byte = start_byte
        .checked_add(usize::try_from(meta10 * 8).map_err(|_| "overflow")?)
        .ok_or("packet offset overflow")?;
    let packet_stride_bytes = stride_words.checked_mul(8).ok_or("stride overflow")?;
    let extra_bytes = usize::try_from(extra)
        .map_err(|_| "overflow")?
        .checked_mul(8)
        .ok_or("extra offset overflow")?;
    let mut previous_end = f64::NEG_INFINITY;
    for index in 0..n {
        let record = packets_byte
            .checked_add(
                usize::try_from(index)
                    .map_err(|_| "index overflow")?
                    .checked_mul(packet_stride_bytes)
                    .ok_or("record offset overflow")?,
            )
            .and_then(|value| value.checked_add(extra_bytes))
            .ok_or("record offset overflow")?;
        let mid = read_f64_at(data, endian, record, "type 14 packet")?;
        let radius = read_f64_at(data, endian, record + 8, "type 14 packet")?;
        if !mid.is_finite() || !radius.is_finite() || radius <= 0.0 {
            return Err(format!(
                "type 14 record {index} has invalid midpoint/radius"
            ));
        }
        let start = mid - radius;
        let end = mid + radius;
        if start < previous_end - 1e-9 * radius.abs().max(1.0) {
            return Err("type 14 packets overlap or are not sorted".to_string());
        }
        if start < summary.start_sec - 1.0 || end > summary.end_sec + 1.0 {
            return Err("type 14 packet lies outside the summary interval".to_string());
        }
        previous_end = end;
    }
    Ok(SegLayout::ChebTable {
        endian,
        packets_byte,
        packet_stride_bytes,
        extra_bytes,
        kp,
        n,
    })
}

fn parse_type19(
    data: &[u8],
    endian: Endian,
    start_byte: usize,
    words: usize,
    summary: &SegmentSummary,
    input_index: usize,
    rotation: Rotation,
) -> Result<Vec<RawSeg>, String> {
    if words < 4 {
        return Err("type 19 segment is too short".to_string());
    }
    let word_at = |index: usize| -> Result<f64, String> {
        let offset = start_byte
            .checked_add(index.checked_mul(8).ok_or("word offset overflow")?)
            .ok_or("word offset overflow")?;
        read_f64_at(data, endian, offset, "type 19 segment")
    };
    let int_at =
        |index: usize, label: &str| -> Result<u64, String> { integral(word_at(index)?, label) };
    let n_intervals = int_at(words - 1, "type 19 interval count")?;
    if n_intervals == 0 || n_intervals > 100_000 {
        return Err("type 19 interval count is invalid".to_string());
    }
    let n_usize = usize::try_from(n_intervals).map_err(|_| "type 19 count overflow")?;
    let flag = word_at(words - 2)?;
    if flag != 0.0 && flag != 1.0 {
        return Err("type 19 boundary flag is invalid".to_string());
    }
    let mut index = words
        .checked_sub(2 + (n_usize + 1))
        .ok_or("type 19 pointers are truncated")?;
    let pointers_start = index;
    let mut pointers = Vec::with_capacity(n_usize + 1);
    for i in 0..=n_usize {
        let value = int_at(pointers_start + i, "type 19 pointer")?;
        if value == 0 || value as usize > words {
            return Err("type 19 pointer is outside the segment".to_string());
        }
        pointers.push(value as usize - 1);
    }
    index = pointers_start;
    let dir_count = n_usize / 100;
    if index < dir_count {
        return Err("type 19 directory is truncated".to_string());
    }
    index -= dir_count;
    let boundary_count = n_usize + 1;
    if index < boundary_count {
        return Err("type 19 boundary times are truncated".to_string());
    }
    index -= boundary_count;
    let boundaries_start = index;
    let mut boundaries = Vec::with_capacity(boundary_count);
    for i in 0..boundary_count {
        let value = word_at(boundaries_start + i)?;
        if !value.is_finite() {
            return Err("type 19 boundary time is non-finite".to_string());
        }
        if i > 0 && value <= boundaries[i - 1] {
            return Err("type 19 boundary times are not increasing".to_string());
        }
        boundaries.push(value);
    }
    let mut out = Vec::with_capacity(n_usize);
    for i in 0..n_usize {
        let p_start = pointers[i];
        let p_end = pointers[i + 1];
        if p_start >= p_end || p_end > boundaries_start {
            return Err("type 19 mini-segment pointers are invalid".to_string());
        }
        let mini_words = p_end - p_start;
        if mini_words < 3 {
            return Err("type 19 mini-segment is too short".to_string());
        }
        let subtype = int_at(p_start + mini_words - 3, "type 19 subtype")?;
        let window = int_at(p_start + mini_words - 2, "type 19 window")?;
        let m = int_at(p_start + mini_words - 1, "type 19 packet count")?;
        if m == 0 || window == 0 || window > 64 {
            return Err("type 19 mini-segment has invalid window/count".to_string());
        }
        let (components, kind, degree_window) = match subtype {
            0 => {
                if window < 2 {
                    return Err("type 19 subtype 0 window is too small".to_string());
                }
                (12_usize, TabKind::SplitHermite, window as u16)
            }
            1 => {
                if window < 2 {
                    return Err("type 19 subtype 1 window is too small".to_string());
                }
                if window % 2 != 0 {
                    return Err("type 19 subtype 1 window must be even".to_string());
                }
                (6_usize, TabKind::Lagrange18, (window - 1) as u16)
            }
            2 => {
                if window < 2 {
                    return Err("type 19 subtype 2 window is too small".to_string());
                }
                if window % 2 != 0 {
                    return Err("type 19 subtype 2 window must be even".to_string());
                }
                (6_usize, TabKind::Hermite19, window as u16)
            }
            other => {
                return Err(format!(
                    "UnsupportedSpkType {{ spk_type: 19, subtype: {other} }}"
                ));
            }
        };
        if m < window {
            return Err("type 19 mini-segment count is smaller than the window".to_string());
        }
        let needed = m
            .checked_mul((components + 1) as u64)
            .and_then(|value| value.checked_add(3))
            .ok_or("type 19 mini-segment size overflow")?;
        if needed > mini_words as u64 {
            return Err("type 19 mini-segment is truncated".to_string());
        }
        let directory = mini_words as u64 - needed;
        if directory != m / 100 && directory != m.saturating_sub(1) / 100 {
            return Err(format!(
                "type 19 mini-segment has inconsistent directory {directory}"
            ));
        }
        let data_byte = start_byte
            .checked_add(p_start * 8)
            .ok_or("type 19 data offset overflow")?;
        let epochs_byte = data_byte
            .checked_add(
                usize::try_from(m)
                    .map_err(|_| "count overflow")?
                    .checked_mul(components * 8)
                    .ok_or("offset overflow")?,
            )
            .ok_or("epoch offset overflow")?;
        validate_epochs(data, endian, epochs_byte, m, "type 19 epochs")?;
        out.push(RawSeg {
            source: input_index,
            target: summary.target,
            center: summary.center,
            spk_type: summary.spk_type,
            original_frame: summary.frame,
            priority: (input_index as u32) + 1,
            valid_start_sec: boundaries[i],
            valid_end_sec: boundaries[i + 1],
            rotation,
            layout: SegLayout::Tabular {
                endian,
                data_byte,
                time_tags_byte: Some(epochs_byte),
                n: m,
                components,
                degree_window,
                kind,
                uniform: false,
                grid_init: 0.0,
                grid_step: 0.0,
            },
        });
    }
    Ok(out)
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum UniformKey {
    Cheb {
        target: i32,
        center: i32,
        kp: usize,
        stored: bool,
    },
    Velocity {
        target: i32,
        center: i32,
        k: usize,
        dscale_bits: u64,
        tscale_bits: u64,
    },
}

#[derive(Clone, Debug)]
struct UniformCluster {
    key: UniformKey,
    encoding: u8,
    anchor_init: f64,
    step: f64,
    segments: Vec<(usize, i64)>, // raw index, first cell index relative to anchor
}

fn segment_encoding(layout: &SegLayout) -> u8 {
    match layout {
        SegLayout::ChebUniformFixed { .. } => NUM_ENCODING_CHEB_UNIFORM_FIXED,
        SegLayout::ChebTable { .. } => NUM_ENCODING_CHEB_TABLE,
        SegLayout::ChebVelocity { .. } => NUM_ENCODING_CHEB_VELOCITY,
        SegLayout::Tabular { .. } => NUM_ENCODING_TABULAR,
        SegLayout::Mda { .. } => NUM_ENCODING_MDA,
        SegLayout::Kepler { .. } => NUM_ENCODING_KEPLER,
        SegLayout::Elements { .. } => NUM_ENCODING_ELEMENTS,
    }
}

fn compatible_grid(anchor_init: f64, anchor_step: f64, init: f64, step: f64) -> bool {
    let step_diff = (step - anchor_step).abs();
    if step_diff > 1e-12 * anchor_step.abs().max(1.0) {
        return false;
    }
    let ratio = (init - anchor_init) / anchor_step;
    if !ratio.is_finite() {
        return false;
    }
    (ratio - ratio.round()).abs() * anchor_step.abs() <= 1e-6
}

#[derive(Clone, Debug)]
struct UniformPiece {
    raw: usize,
    raw_record0: i64,
    cells: i64,
}

#[derive(Clone, Debug)]
enum Producer {
    Uniform(Vec<UniformPiece>),
    Single(usize),
}

#[derive(Clone, Debug)]
struct PlannedBank {
    body_id: u16,
    target: i32,
    center: i32,
    series_id: u32,
    priority: u32,
    encoding: u8,
    kind: u8,
    validity_start: f64,
    validity_end: f64,
    record_count: u64,
    term_offset: u64,
    term_len: u64,
    header: NumericBankHeader,
    producer: Producer,
    original_frames: Vec<i32>,
    spk_types: Vec<i32>,
    mda_maxdim: Option<u8>,
}

fn add_unique(target: &mut Vec<i32>, value: i32) {
    if !target.contains(&value) {
        target.push(value);
    }
}

fn push_unique_i32(list: &mut Vec<i32>, value: i32) {
    add_unique(list, value);
}

#[allow(clippy::too_many_arguments)]
fn uniform_header(
    raw: &[RawSeg],
    target: i32,
    center: i32,
    priority: u32,
    encoding: u8,
    grid_init: f64,
    step: f64,
    count: u64,
) -> Result<NumericBankHeader, String> {
    let mut header = NumericBankHeader {
        encoding: u16::from(encoding),
        target,
        center,
        priority,
        record_count: count,
        ..NumericBankHeader::default()
    };
    match encoding {
        NUM_ENCODING_CHEB_UNIFORM_FIXED => {
            let SegLayout::ChebUniformFixed { kp, stored, .. } = &raw[0].layout else {
                unreachable!()
            };
            let components = if *stored { 6_usize } else { 3_usize };
            // Compact fixed records: exact coefficient payload, 8-byte aligned
            // (no per-record 64-byte padding). Only the bank end is padded to
            // the 64-byte bank alignment.
            let stride = components
                .checked_mul(*kp)
                .and_then(|count| count.checked_mul(8))
                .ok_or("record stride overflow")?;
            if stride > u32::MAX as usize {
                return Err("record stride overflow".to_string());
            }
            let data_len = count
                .checked_mul(stride as u64)
                .ok_or("bank size overflow")?;
            let bank_len = 256_u64
                .checked_add(data_len)
                .ok_or("bank size overflow")?
                .checked_add(63)
                .map(|value| value & !63)
                .ok_or("bank size overflow")?;
            header.flags = NUM_FLAG_UNIFORM_GRID
                | if *stored {
                    NUM_FLAG_STORED_VELOCITY
                } else {
                    NUM_FLAG_DERIVED_VELOCITY
                };
            header.bank_len = bank_len;
            header.data_off = 256;
            header.data_len = data_len;
            header.grid_init_sec = grid_init;
            header.grid_step_sec = step;
            header.grid_inv_step_sec = 1.0 / step;
            header.pos_coeffs = *kp as u16;
            header.vel_coeffs = if *stored { *kp as u16 } else { 0 };
            header.component_count = 3;
            header.degree_or_window = (*kp).saturating_sub(1) as u16;
            header.record_stride = stride as u32;
        }
        NUM_ENCODING_CHEB_VELOCITY => {
            let SegLayout::ChebVelocity {
                k, dscale, tscale, ..
            } = &raw[0].layout
            else {
                unreachable!()
            };
            let stride = 3_usize
                .checked_mul(k.checked_add(1).ok_or("record stride overflow")?)
                .and_then(|count| count.checked_mul(8))
                .ok_or("record stride overflow")?;
            if stride > u32::MAX as usize {
                return Err("record stride overflow".to_string());
            }
            let data_len = count
                .checked_mul(stride as u64)
                .ok_or("bank size overflow")?;
            let bank_len = 256_u64
                .checked_add(data_len)
                .ok_or("bank size overflow")?
                .checked_add(63)
                .map(|value| value & !63)
                .ok_or("bank size overflow")?;
            header.flags = NUM_FLAG_UNIFORM_GRID | NUM_FLAG_VELOCITY_ONLY;
            header.bank_len = bank_len;
            header.data_off = 256;
            header.data_len = data_len;
            header.grid_init_sec = grid_init;
            header.grid_step_sec = step;
            header.grid_inv_step_sec = 1.0 / step;
            header.pos_coeffs = *k as u16;
            header.vel_coeffs = 0;
            header.component_count = 3;
            header.degree_or_window = (*k).saturating_sub(1) as u16;
            header.record_stride = stride as u32;
            header.dscale = *dscale;
            header.tscale = *tscale;
        }
        _ => return Err("internal: not a uniform encoding".to_string()),
    }
    Ok(header)
}

fn plan_banks(raw: &[RawSeg]) -> Result<Vec<PlannedBank>, String> {
    let mut clusters: Vec<UniformCluster> = Vec::new();
    let mut non_uniform: Vec<usize> = Vec::new();
    for (index, seg) in raw.iter().enumerate() {
        match &seg.layout {
            SegLayout::ChebUniformFixed {
                kp,
                stored,
                init,
                step,
                ..
            } => {
                let key = UniformKey::Cheb {
                    target: seg.target,
                    center: seg.center,
                    kp: *kp,
                    stored: *stored,
                };
                let found = clusters.iter_mut().find(|cluster| {
                    cluster.key == key
                        && compatible_grid(cluster.anchor_init, cluster.step, *init, *step)
                });
                if let Some(cluster) = found {
                    let first = ((*init - cluster.anchor_init) / cluster.step).round() as i64;
                    cluster.segments.push((index, first));
                } else {
                    clusters.push(UniformCluster {
                        key,
                        encoding: NUM_ENCODING_CHEB_UNIFORM_FIXED,
                        anchor_init: *init,
                        step: *step,
                        segments: vec![(index, 0)],
                    });
                }
            }
            SegLayout::ChebVelocity {
                k,
                init_sec,
                step_sec,
                dscale,
                tscale,
                ..
            } => {
                let key = UniformKey::Velocity {
                    target: seg.target,
                    center: seg.center,
                    k: *k,
                    dscale_bits: dscale.to_bits(),
                    tscale_bits: tscale.to_bits(),
                };
                let found = clusters.iter_mut().find(|cluster| {
                    cluster.key == key
                        && compatible_grid(cluster.anchor_init, cluster.step, *init_sec, *step_sec)
                });
                if let Some(cluster) = found {
                    let first = ((*init_sec - cluster.anchor_init) / cluster.step).round() as i64;
                    cluster.segments.push((index, first));
                } else {
                    clusters.push(UniformCluster {
                        key,
                        encoding: NUM_ENCODING_CHEB_VELOCITY,
                        anchor_init: *init_sec,
                        step: *step_sec,
                        segments: vec![(index, 0)],
                    });
                }
            }
            _ => non_uniform.push(index),
        }
    }

    let mut banks = Vec::new();
    for cluster in &clusters {
        // Sorted non-overlapping cell intervals keyed by start; later
        // segments overwrite earlier ones on overlap. A map keeps the merge
        // O(n log n) even for kernels with tens of thousands of segments
        // (e.g. merged comet SPKs).
        let mut intervals: BTreeMap<i64, (i64, usize, i64)> = BTreeMap::new();
        for &(raw_index, seg_i0) in &cluster.segments {
            let n = match &raw[raw_index].layout {
                SegLayout::ChebUniformFixed { n, .. } => *n,
                SegLayout::ChebVelocity { n, .. } => *n,
                _ => unreachable!(),
            };
            let i1 = seg_i0
                .checked_add(i64::try_from(n).map_err(|_| "record count overflow")?)
                .ok_or("cell index overflow")?;
            let mut affected = Vec::new();
            if let Some((&a, &(b, _, _))) = intervals.range(..seg_i0).next_back() {
                if b > seg_i0 {
                    affected.push(a);
                }
            }
            for (&a, &(b, _, _)) in intervals.range(seg_i0..i1) {
                if b > seg_i0 {
                    affected.push(a);
                }
            }
            let mut retained = Vec::new();
            for a in affected {
                if let Some((b, old_raw, old_i0)) = intervals.remove(&a) {
                    if a < seg_i0 {
                        retained.push((a, seg_i0, old_raw, old_i0));
                    }
                    if i1 < b {
                        retained.push((i1, b, old_raw, old_i0));
                    }
                }
            }
            for (a, b, old_raw, old_i0) in retained {
                intervals.insert(a, (b, old_raw, old_i0));
            }
            intervals.insert(seg_i0, (i1, raw_index, seg_i0));
        }
        let intervals: Vec<(i64, i64, usize, i64)> = intervals
            .into_iter()
            .map(|(a, (b, raw_index, i0))| (a, b, raw_index, i0))
            .collect();
        // Validate non-overlap.
        for pair in intervals.windows(2) {
            if pair[0].1 > pair[1].0 {
                return Err("internal: overlapping uniform intervals".to_string());
            }
        }
        // Split into contiguous coverage runs.
        let mut runs: Vec<Vec<(i64, i64, usize, i64)>> = Vec::new();
        for interval in intervals {
            if let Some(last_run) = runs.last_mut() {
                if last_run.last().map(|entry| entry.1) == Some(interval.0) {
                    last_run.push(interval);
                    continue;
                }
            }
            runs.push(vec![interval]);
        }
        for run in runs {
            let run_start = run.first().ok_or("empty run")?.0;
            let run_end = run.last().ok_or("empty run")?.1;
            if run_end <= run_start {
                continue;
            }
            let mut pieces = Vec::new();
            let mut frames = Vec::new();
            let mut types = Vec::new();
            let mut priority = 0_u32;
            for (a, b, raw_index, i0) in &run {
                let count = *b - *a;
                let record0 = *a - *i0;
                if let Some(last) = pieces.last_mut() {
                    let last: &mut UniformPiece = last;
                    if last.raw == *raw_index && last.raw_record0 + last.cells == record0 {
                        last.cells += count;
                    } else {
                        pieces.push(UniformPiece {
                            raw: *raw_index,
                            raw_record0: record0,
                            cells: count,
                        });
                    }
                } else {
                    pieces.push(UniformPiece {
                        raw: *raw_index,
                        raw_record0: record0,
                        cells: count,
                    });
                }
                priority = priority.max(raw[*raw_index].priority);
                push_unique_i32(&mut frames, raw[*raw_index].original_frame);
                push_unique_i32(&mut types, raw[*raw_index].spk_type);
            }
            let first_raw = run.first().ok_or("empty run")?.2;
            let grid_init = cluster.anchor_init + run_start as f64 * cluster.step;
            let count = u64::try_from(run_end - run_start).map_err(|_| "cell count overflow")?;
            let header = uniform_header(
                &raw[first_raw..=first_raw],
                raw[first_raw].target,
                raw[first_raw].center,
                priority,
                cluster.encoding,
                grid_init,
                cluster.step,
                count,
            )?;
            let body_id = body_id_for_target(raw[first_raw].target);
            banks.push(PlannedBank {
                body_id,
                target: raw[first_raw].target,
                center: raw[first_raw].center,
                series_id: 0,
                priority,
                encoding: cluster.encoding,
                kind: container4::numeric_kind_for_encoding(cluster.encoding)?,
                validity_start: et_to_jd(grid_init),
                validity_end: et_to_jd(grid_init + count as f64 * cluster.step),
                record_count: count,
                term_offset: 0,
                term_len: header.bank_len,
                header,
                producer: Producer::Uniform(pieces),
                original_frames: frames,
                spk_types: types,
                mda_maxdim: None,
            });
        }
    }

    for &raw_index in &non_uniform {
        let seg = &raw[raw_index];
        let encoding = segment_encoding(&seg.layout);
        let kind = container4::numeric_kind_for_encoding(encoding)?;
        let priority = seg.priority;
        let mut header = NumericBankHeader {
            encoding: u16::from(encoding),
            target: seg.target,
            center: seg.center,
            priority,
            ..NumericBankHeader::default()
        };
        let (validity_start, validity_end, record_count);
        let mda_maxdim = match &seg.layout {
            SegLayout::Mda { maxdim, .. } => Some(*maxdim),
            _ => None,
        };
        match &seg.layout {
            SegLayout::ChebTable { kp, n, .. } => {
                let stride = align(3 * 2 * kp * 8, 64);
                let n_usize = usize::try_from(*n).map_err(|_| "count overflow")?;
                let coeff_base = align(256 + n_usize * 32, 64);
                let coeff_len = n_usize.checked_mul(stride).ok_or("bank size overflow")?;
                let bank_len = align(
                    coeff_base
                        .checked_add(coeff_len)
                        .ok_or("bank size overflow")?,
                    64,
                );
                header.flags = 0;
                header.bank_len = bank_len as u64;
                header.record_count = *n;
                // ChebTable coefficients are addressed through descriptor
                // offsets; the direct data / fixed-stride header fields stay
                // zero per the OCTNUM5 contract.
                header.data_off = 0;
                header.data_len = 0;
                header.record_stride = 0;
                header.pos_coeffs = *kp as u16;
                header.vel_coeffs = *kp as u16;
                header.component_count = 6;
                header.degree_or_window = (*kp).saturating_sub(1) as u16;
                header.descriptor_stride = 32;
                header.descriptor_off = 256;
                validity_start = et_to_jd(seg.valid_start_sec);
                validity_end = et_to_jd(seg.valid_end_sec);
                record_count = *n;
            }
            SegLayout::Tabular {
                n,
                components,
                degree_window,
                kind: tab_kind,
                uniform,
                grid_init,
                grid_step,
                ..
            } => {
                let plane_size = align(usize::try_from(*n).map_err(|_| "count overflow")? * 8, 64);
                let data_len = plane_size
                    .checked_mul(*components)
                    .ok_or("tabular data overflow")?;
                let tags_len = if *uniform {
                    0
                } else {
                    usize::try_from(*n).map_err(|_| "count overflow")? * 8
                };
                let bank_len = align(256 + data_len + tags_len, 64);
                // Plain Hermite types 12/13 use 6 components and no
                // SPLIT_HERMITE flag; only type 18 subtype 0 / type 19 subtype 0
                // use 12 split components. LAGRANGE18 distinguishes the
                // SPKR18/SPKR19 window placement from plain SPKR08/SPKR09
                // Lagrange.
                header.flags = (if *uniform { NUM_FLAG_UNIFORM_GRID } else { 0 })
                    | match tab_kind {
                        TabKind::Lagrange => NUM_FLAG_LAGRANGE,
                        TabKind::Lagrange18 => NUM_FLAG_LAGRANGE | NUM_FLAG_LAGRANGE18,
                        TabKind::Hermite => 0,
                        TabKind::Hermite19 => NUM_FLAG_LAGRANGE18,
                        TabKind::SplitHermite => NUM_FLAG_SPLIT_HERMITE,
                    };
                header.bank_len = bank_len as u64;
                header.record_count = *n;
                header.data_off = 256;
                header.data_len = data_len as u64;
                header.component_count = *components as u16;
                header.degree_or_window = *degree_window;
                if *uniform {
                    header.grid_init_sec = *grid_init;
                    header.grid_step_sec = *grid_step;
                    header.grid_inv_step_sec = 1.0 / *grid_step;
                } else {
                    header.time_tags_off = (256 + data_len) as u64;
                }
                validity_start = et_to_jd(seg.valid_start_sec);
                validity_end = et_to_jd(seg.valid_end_sec);
                record_count = *n;
            }
            SegLayout::Mda { dlsize, n, .. } => {
                // Compact MDA records (exact raw f64 payload); time tags and
                // bank end keep their 64-byte alignment.
                let stride = dlsize.checked_mul(8).ok_or("MDA stride overflow")?;
                let n_usize = usize::try_from(*n).map_err(|_| "count overflow")?;
                let data_len = n_usize.checked_mul(stride).ok_or("MDA data overflow")?;
                let time_tags_off = 256_usize
                    .checked_add(data_len)
                    .ok_or("MDA layout overflow")?
                    .checked_add(63)
                    .map(|value| value & !63)
                    .ok_or("MDA layout overflow")?;
                let bank_len = align(
                    time_tags_off
                        .checked_add(n_usize.checked_mul(8).ok_or("MDA tags overflow")?)
                        .ok_or("MDA layout overflow")?,
                    64,
                );
                header.flags = 0;
                header.bank_len = bank_len as u64;
                header.record_count = *n;
                header.data_off = 256;
                header.data_len = data_len as u64;
                header.component_count = 6;
                header.degree_or_window = *dlsize as u16;
                header.record_stride = stride as u32;
                header.time_tags_off = time_tags_off as u64;
                validity_start = et_to_jd(seg.valid_start_sec);
                validity_end = et_to_jd(seg.valid_end_sec);
                record_count = *n;
            }
            SegLayout::Kepler {
                n,
                gm,
                uniform,
                grid_init,
                grid_step,
                ..
            } => {
                let n_usize = usize::try_from(*n).map_err(|_| "count overflow")?;
                let plane_size = align(n_usize * 8, 64);
                let data_len = plane_size * 6;
                let tags_len = if *uniform { 0 } else { n_usize * 8 };
                let bank_len = align(256 + data_len + tags_len, 64);
                header.flags = if *uniform { NUM_FLAG_UNIFORM_GRID } else { 0 };
                header.bank_len = bank_len as u64;
                header.record_count = *n;
                header.data_off = 256;
                header.data_len = data_len as u64;
                header.component_count = 6;
                header.gm_km3_s2 = *gm;
                if *uniform {
                    header.grid_init_sec = *grid_init;
                    header.grid_step_sec = *grid_step;
                    header.grid_inv_step_sec = 1.0 / *grid_step;
                } else {
                    header.time_tags_off = (256 + data_len) as u64;
                }
                validity_start = et_to_jd(seg.valid_start_sec);
                validity_end = et_to_jd(seg.valid_end_sec);
                record_count = *n;
            }
            SegLayout::Elements { params, .. } => {
                let aux_len = params * 8;
                let bank_len = align(256 + aux_len, 64);
                header.flags = 0;
                header.bank_len = bank_len as u64;
                header.record_count = 1;
                header.component_count = *params as u16;
                header.pos_coeffs = 0;
                header.vel_coeffs = 0;
                header.degree_or_window = 0;
                header.record_stride = 0;
                header.aux_off = 256;
                validity_start = et_to_jd(seg.valid_start_sec);
                validity_end = et_to_jd(seg.valid_end_sec);
                record_count = 1;
            }
            _ => return Err("internal: unexpected non-uniform layout".to_string()),
        }
        banks.push(PlannedBank {
            body_id: body_id_for_target(seg.target),
            target: seg.target,
            center: seg.center,
            series_id: 0,
            priority,
            encoding,
            kind,
            validity_start,
            validity_end,
            record_count,
            term_offset: 0,
            term_len: header.bank_len,
            header,
            producer: Producer::Single(raw_index),
            original_frames: vec![seg.original_frame],
            spk_types: vec![seg.spk_type],
            mda_maxdim,
        });
    }
    // Deterministic ordering and series ids.
    banks.sort_by(|a, b| {
        (
            a.body_id,
            a.target,
            a.center,
            a.validity_start.to_bits(),
            a.validity_end.to_bits(),
            a.encoding,
            a.priority,
        )
            .cmp(&(
                b.body_id,
                b.target,
                b.center,
                b.validity_start.to_bits(),
                b.validity_end.to_bits(),
                b.encoding,
                b.priority,
            ))
    });
    let mut current_key: Option<(u16, i32, i32)> = None;
    let mut series = 0_u32;
    for bank in &mut banks {
        let key = (bank.body_id, bank.target, bank.center);
        if current_key != Some(key) {
            current_key = Some(key);
            series = 0;
        }
        bank.series_id = series;
        series = series
            .checked_add(1)
            .ok_or("too many series for one target/center")?;
    }
    Ok(banks)
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Removes a temporary output file unless explicitly disarmed after rename.
struct TempOutput {
    path: PathBuf,
    armed: bool,
}

impl TempOutput {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for TempOutput {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Creates a new temporary file next to `output` without following symlinks
/// or reusing an existing path (`create_new`). The returned guard removes the
/// file on every error path until [`TempOutput::disarm`] is called after a
/// successful rename.
fn create_temp_output(output: &Path) -> Result<(TempOutput, File), String> {
    let parent = output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty());
    if let Some(parent) = parent {
        fs::create_dir_all(parent)
            .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    }
    let file_name = output
        .file_name()
        .ok_or_else(|| format!("{}: output path has no file name", output.display()))?;
    for _ in 0..32 {
        let attempt = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let mut temp_name = file_name.to_os_string();
        temp_name.push(format!(".tmp{}-{attempt}", std::process::id()));
        let temp_path = parent.map_or_else(
            || PathBuf::from(&temp_name),
            |parent| parent.join(&temp_name),
        );
        match OpenOptions::new()
            .write(true)
            .read(true)
            .create_new(true)
            .open(&temp_path)
        {
            Ok(file) => return Ok((TempOutput::new(temp_path), file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("{}: {error}", temp_path.display())),
        }
    }
    Err(format!(
        "{}: cannot create a unique temporary output file",
        output.display()
    ))
}

/// Reopens the finished temporary file read-only and re-validates the complete
/// v6 container (header, chunked payload SHA-256/root, section table, numeric
/// bank layout and finite values, metadata JSON) before it may replace
/// `output`.
fn validate_written_container(
    path: &Path,
    expected_sections: usize,
    expected_len: u64,
) -> Result<(), String> {
    let (_file, map) = mmap::map_file(path)
        .map_err(|error| format!("cannot reopen {} for verification: {error}", path.display()))?;
    let bytes: &[u8] = &map;
    if bytes.len() as u64 != expected_len {
        return Err(format!(
            "verification of {} failed: length {} != expected {expected_len}",
            path.display(),
            bytes.len()
        ));
    }
    let view = container4::parse(bytes)
        .map_err(|error| format!("verification of {} failed: {error}", path.display()))?;
    if view.sections.len() != expected_sections {
        return Err(format!(
            "verification of {} failed: {} sections != expected {expected_sections}",
            path.display(),
            view.sections.len()
        ));
    }
    if view.header.metadata_len != 0 {
        let start = usize::try_from(view.header.metadata_offset)
            .map_err(|_| "verification: metadata offset too large".to_string())?;
        let len = usize::try_from(view.header.metadata_len)
            .map_err(|_| "verification: metadata length too large".to_string())?;
        let end = start
            .checked_add(len)
            .ok_or_else(|| "verification: metadata range overflow".to_string())?;
        let metadata = bytes
            .get(start..end)
            .ok_or_else(|| "verification: metadata lies outside the container".to_string())?;
        let text = std::str::from_utf8(metadata)
            .map_err(|_| "verification: metadata is not valid UTF-8".to_string())?;
        let parsed = crate::catalog::json::parse(text.as_bytes())
            .map_err(|error| format!("verification: metadata JSON is invalid: {error}"))?;
        if !matches!(parsed, crate::catalog::json::Value::Object(_)) {
            return Err("verification: metadata JSON must be an object".to_string());
        }
    }
    Ok(())
}

fn json_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if ch.is_control() => {
                let _ = write!(out, "\\u{:04x}", ch as u32);
            }
            ch => out.push(ch),
        }
    }
    out
}

fn build_metadata(
    inputs: &[InputFile],
    input_digests: &[[u8; 32]],
    banks: &[PlannedBank],
    summary_count: usize,
    skipped: &[(i32, i32, i32)],
    provenance: Option<&SourceManifest>,
) -> String {
    let mut out = String::new();
    out.push_str("{\"format\":\"octant-v6/numeric\",\"generator\":\"octant xtask spk convert\",");
    let _ = write!(
        out,
        "\"container\":\"v6\",\"format_version\":{},\"term_schema\":{},\"theory_id\":{THEORY_ID},\
         \"bank_magic\":\"OCTNUM5\",\"bank_version\":{},\"frame\":\"ICRF/J2000 equatorial\",\
         \"frame_scheme\":{FRAME_SCHEME_OCTANT},\"frame_id\":{FRAME_ICRF_J2000},\
         \"units\":\"km, km/s\",\"time_scale\":\"TDB\",\"input_segments\":{summary_count},\
         \"skipped_segments\":{},",
        container4::FORMAT_VERSION,
        container4::TERM_SCHEMA,
        container4::NUM_BANK_VERSION,
        skipped.len(),
    );
    let mut spk_types = banks.iter().flat_map(|bank| bank.spk_types.iter().copied());
    if let Some(first) = spk_types.next() {
        if spk_types.all(|value| value == first) {
            let _ = write!(out, "\"spk_type\":{first},");
        }
    }
    if let Some(first_bank) = banks.first() {
        if first_bank.encoding == NUM_ENCODING_MDA {
            let dlsize = first_bank.header.degree_or_window;
            let maxdim = first_bank.mda_maxdim;
            if maxdim.is_some()
                && banks.iter().all(|bank| {
                    bank.encoding == NUM_ENCODING_MDA
                        && bank.header.degree_or_window == dlsize
                        && bank.mda_maxdim == maxdim
                })
            {
                if let Some(maxdim) = maxdim {
                    let _ = write!(out, "\"dlsize\":{dlsize},\"maxdim\":{maxdim},");
                }
            }
        }
    }
    if let Some(first_bank) = banks.first() {
        let start_jd = banks
            .iter()
            .map(|bank| bank.validity_start)
            .fold(f64::INFINITY, f64::min);
        let end_jd = banks
            .iter()
            .map(|bank| bank.validity_end)
            .fold(f64::NEG_INFINITY, f64::max);
        if start_jd.is_finite()
            && end_jd.is_finite()
            && start_jd <= end_jd
            && first_bank.validity_start.is_finite()
        {
            let _ = write!(
                out,
                "\"coverage\":{{\"start_jd\":{start_jd:.12},\"end_jd\":{end_jd:.12}}},"
            );
        }
    }
    if let Some(provenance) = provenance {
        if !provenance.canonical_json.is_empty() {
            out.push_str(&provenance.canonical_json);
            out.push(',');
        }
        let _ = write!(out, "\"provenance\":{{{}}},", provenance.provenance_json);
    }
    out.push_str("\"sources\":[");
    for (index, input) in inputs.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"file\":\"{}\",\"bytes\":{},\"sha256\":\"{}\"}}",
            json_escape(&input.name),
            input.bytes,
            sha256::to_hex(&input_digests[index])
        );
    }
    out.push_str("],\"skipped\":[");
    for (index, &(target, center, frame_id)) in skipped.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"target\":{target},\"center\":{center},\"frame_id\":{frame_id}}}"
        );
    }
    out.push_str("],\"segments\":[");
    for (index, bank) in banks.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let spk_type = bank.spk_types.first().copied().unwrap_or(0);
        let original_frame = bank.original_frames.first().copied().unwrap_or(0);
        let _ = write!(
            out,
            "{{\"body_id\":{},\"series_id\":{},\"target\":{},\"center\":{},\"encoding\":{},\
             \"kind\":{},\"priority\":{},\"records\":{},\"spk_type\":{spk_type},",
            bank.body_id,
            bank.series_id,
            bank.target,
            bank.center,
            bank.encoding,
            bank.kind,
            bank.priority,
            bank.record_count,
        );
        if let Some(maxdim) = bank.mda_maxdim {
            let _ = write!(
                out,
                "\"dlsize\":{},\"maxdim\":{maxdim},",
                bank.header.degree_or_window
            );
        }
        let _ = write!(out, "\"original_frame\":{original_frame},\"spk_types\":[",);
        for (i, value) in bank.spk_types.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(out, "{value}");
        }
        out.push_str("],\"original_frames\":[");
        for (i, value) in bank.original_frames.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let _ = write!(out, "{value}");
        }
        let _ = write!(
            out,
            "],\"validity_start_jd\":{:.12},\"validity_end_jd\":{:.12},\
             \"term_offset\":{},\"term_len\":{}}}",
            bank.validity_start, bank.validity_end, bank.term_offset, bank.term_len,
        );
    }
    out.push_str("]}");
    out
}

const OUTPUT_BUFFER_BYTES: usize = 4 << 20;

/// Pipelined payload writer: the producing thread formats container bytes
/// into 4 MiB staging buffers while a dedicated worker writes them to the file
/// and computes the SHA-256 of every 4 MiB payload chunk (SHA-NI accelerated
/// through `sha2`) in one streaming pass. No extra pass over the payload is
/// needed; the converter later appends the chunk table and root digest.
type OutputWorkerResult = Result<(File, Vec<[u8; 32]>, u64), String>;

struct PayloadWriter {
    sender: Option<SyncSender<Vec<u8>>>,
    recycler: Receiver<Vec<u8>>,
    worker: Option<std::thread::JoinHandle<OutputWorkerResult>>,
    buffer: Vec<u8>,
    pos: u64,
}

impl PayloadWriter {
    fn new(file: File) -> Result<Self, String> {
        let (sender, receiver) = sync_channel::<Vec<u8>>(4);
        let (recycler_tx, recycler) = sync_channel::<Vec<u8>>(4);
        let worker = std::thread::Builder::new()
            .name("octant-output-hash".to_string())
            .spawn(move || -> Result<(File, Vec<[u8; 32]>, u64), String> {
                let mut file = file;
                let mut chunk_hasher = Sha256::new();
                let mut chunk_filled = 0usize;
                let mut digests: Vec<[u8; 32]> = Vec::new();
                let mut hashed_len = 0u64;
                while let Ok(mut buffer) = receiver.recv() {
                    file.write_all(&buffer)
                        .map_err(|error| format!("write output: {error}"))?;
                    let mut data: &[u8] = &buffer;
                    while !data.is_empty() {
                        let space = container4::CHUNK_SIZE - chunk_filled;
                        let take = space.min(data.len());
                        chunk_hasher.update(&data[..take]);
                        chunk_filled += take;
                        hashed_len += take as u64;
                        data = &data[take..];
                        if chunk_filled == container4::CHUNK_SIZE {
                            digests
                                .push(std::mem::replace(&mut chunk_hasher, Sha256::new()).finish());
                            chunk_filled = 0;
                        }
                    }
                    buffer.clear();
                    // Never block returning a spare buffer: the producer may
                    // already be joining this worker at the end of the stream.
                    let _ = recycler_tx.try_send(buffer);
                }
                if chunk_filled > 0 {
                    digests.push(chunk_hasher.finish());
                }
                file.flush()
                    .map_err(|error| format!("write output: {error}"))?;
                Ok((file, digests, hashed_len))
            })
            .map_err(|error| format!("cannot start output writer: {error}"))?;
        Ok(Self {
            sender: Some(sender),
            recycler,
            worker: Some(worker),
            buffer: Vec::with_capacity(OUTPUT_BUFFER_BYTES),
            pos: 0,
        })
    }

    fn next_buffer(&mut self) -> Vec<u8> {
        match self.recycler.try_recv() {
            Ok(mut buffer) => {
                buffer.clear();
                if buffer.capacity() < OUTPUT_BUFFER_BYTES {
                    buffer.reserve(OUTPUT_BUFFER_BYTES - buffer.capacity());
                }
                buffer
            }
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => {
                Vec::with_capacity(OUTPUT_BUFFER_BYTES)
            }
        }
    }

    fn worker_failure(&mut self) -> String {
        if let Some(worker) = self.worker.take() {
            match worker.join() {
                Ok(Err(error)) => error,
                _ => "output writer stopped".to_string(),
            }
        } else {
            "output writer stopped".to_string()
        }
    }

    fn flush_buffer(&mut self) -> Result<(), String> {
        if self.buffer.is_empty() {
            return Ok(());
        }
        let buffer = std::mem::take(&mut self.buffer);
        let Some(sender) = self.sender.as_ref() else {
            return Err("output writer is finished".to_string());
        };
        if sender.send(buffer).is_err() {
            self.buffer = self.next_buffer();
            return Err(self.worker_failure());
        }
        self.buffer = self.next_buffer();
        Ok(())
    }

    fn write(&mut self, mut bytes: &[u8]) -> Result<(), String> {
        self.pos = self
            .pos
            .checked_add(bytes.len() as u64)
            .ok_or("output position overflow")?;
        while !bytes.is_empty() {
            if self.buffer.len() == OUTPUT_BUFFER_BYTES {
                self.flush_buffer()?;
            }
            let space = OUTPUT_BUFFER_BYTES - self.buffer.len();
            let take = space.min(bytes.len());
            self.buffer.extend_from_slice(&bytes[..take]);
            bytes = &bytes[take..];
        }
        Ok(())
    }

    fn write_zeros(&mut self, mut count: u64) -> Result<(), String> {
        const ZEROS: [u8; 4096] = [0_u8; 4096];
        while count > 0 {
            let take = count.min(ZEROS.len() as u64) as usize;
            self.write(&ZEROS[..take])?;
            count -= take as u64;
        }
        Ok(())
    }

    fn pad_to(&mut self, absolute: u64) -> Result<(), String> {
        let current = 128_u64
            .checked_add(self.pos)
            .ok_or("output position overflow")?;
        if current > absolute {
            return Err(format!(
                "output layout mismatch: at {current}, expected {absolute}"
            ));
        }
        self.write_zeros(absolute - current)
    }

    /// Flushes the last buffer, stops the worker and returns the file (with
    /// the payload written) plus the ordered chunk digests and content length.
    fn finish(mut self) -> Result<(File, Vec<[u8; 32]>, u64), String> {
        self.flush_buffer()?;
        self.sender.take();
        let worker = self
            .worker
            .take()
            .ok_or_else(|| "output writer is finished".to_string())?;
        worker
            .join()
            .map_err(|_| "output writer thread panicked".to_string())?
    }
}

impl Drop for PayloadWriter {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn rotate_sets(values: &mut [f64], groups: usize, k: usize, rotation: &Rotation) {
    if rotation.is_identity() {
        return;
    }
    for group in 0..groups {
        let base = group * 3 * k;
        for index in 0..k {
            let v = [
                values[base + index],
                values[base + k + index],
                values[base + 2 * k + index],
            ];
            let r = rotation.apply(v);
            values[base + index] = r[0];
            values[base + k + index] = r[1];
            values[base + 2 * k + index] = r[2];
        }
    }
}

fn write_f64_le(buf: &mut [u8], offset: usize, value: f64) {
    buf[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn write_u64_le(buf: &mut [u8], offset: usize, value: u64) {
    buf[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn write_u16_le(buf: &mut [u8], offset: usize, value: u16) {
    buf[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn write_bank(
    writer: &mut PayloadWriter,
    bank: &PlannedBank,
    inputs: &[InputFile],
    raw: &[RawSeg],
) -> Result<(), String> {
    let header_bytes = bank.header.encode()?;
    writer.write(&header_bytes)?;
    match bank.encoding {
        NUM_ENCODING_CHEB_UNIFORM_FIXED => {
            let Producer::Uniform(pieces) = &bank.producer else {
                return Err("internal: uniform bank without pieces".to_string());
            };
            let stride = bank.header.record_stride as usize;
            let mut buffer = vec![0_u8; stride];
            let mut values = Vec::new();
            for piece in pieces {
                let seg = &raw[piece.raw];
                let SegLayout::ChebUniformFixed {
                    endian,
                    data_byte,
                    record_bytes,
                    kp,
                    stored,
                    ..
                } = &seg.layout
                else {
                    return Err("internal: piece source is not uniform Chebyshev".to_string());
                };
                let sets = if *stored { 6 } else { 3 };
                values.resize(sets * kp, 0.0);
                let data = &inputs[seg.source].mmap;
                for cell in 0..piece.cells {
                    let record = piece.raw_record0 + cell;
                    let record = usize::try_from(record)
                        .map_err(|_| "negative source record index".to_string())?;
                    let base = data_byte
                        .checked_add(record.checked_mul(*record_bytes).ok_or("offset overflow")?)
                        .ok_or("record offset overflow")?;
                    for (index, value) in values.iter_mut().enumerate() {
                        let at = base
                            .checked_add(16 + index * 8)
                            .ok_or("coefficient offset overflow")?;
                        *value = read_f64_at(data, *endian, at, "Chebyshev coefficient")?;
                        if !value.is_finite() {
                            return Err("SPK Chebyshev coefficient is non-finite".to_string());
                        }
                    }
                    rotate_sets(&mut values, sets / 3, *kp, &seg.rotation);
                    buffer.fill(0);
                    for (index, value) in values.iter().enumerate() {
                        write_f64_le(&mut buffer, index * 8, *value);
                    }
                    writer.write(&buffer)?;
                }
            }
            writer.pad_to(bank.term_offset + bank.term_len)?;
            if writer.pos + 128 != bank.term_offset + bank.term_len {
                return Err("internal: uniform bank length mismatch".to_string());
            }
        }
        NUM_ENCODING_CHEB_VELOCITY => {
            let Producer::Uniform(pieces) = &bank.producer else {
                return Err("internal: uniform bank without pieces".to_string());
            };
            let stride = bank.header.record_stride as usize;
            let mut buffer = vec![0_u8; stride];
            let mut values = Vec::new();
            for piece in pieces {
                let seg = &raw[piece.raw];
                let SegLayout::ChebVelocity {
                    endian,
                    data_byte,
                    record_bytes,
                    k,
                    ..
                } = &seg.layout
                else {
                    return Err("internal: piece source is not type 20".to_string());
                };
                let per_component = k + 1;
                values.resize(3 * per_component, 0.0);
                let data = &inputs[seg.source].mmap;
                for cell in 0..piece.cells {
                    let record = piece.raw_record0 + cell;
                    let record = usize::try_from(record)
                        .map_err(|_| "negative source record index".to_string())?;
                    let base = data_byte
                        .checked_add(record.checked_mul(*record_bytes).ok_or("offset overflow")?)
                        .ok_or("record offset overflow")?;
                    for (index, value) in values.iter_mut().enumerate() {
                        let at = base
                            .checked_add(index * 8)
                            .ok_or("coefficient offset overflow")?;
                        *value = read_f64_at(data, *endian, at, "type 20 coefficient")?;
                        if !value.is_finite() {
                            return Err("type 20 coefficient is non-finite".to_string());
                        }
                    }
                    if !seg.rotation.is_identity() {
                        for index in 0..per_component {
                            let v = [
                                values[index],
                                values[per_component + index],
                                values[2 * per_component + index],
                            ];
                            let r = seg.rotation.apply(v);
                            values[index] = r[0];
                            values[per_component + index] = r[1];
                            values[2 * per_component + index] = r[2];
                        }
                    }
                    buffer.fill(0);
                    for (index, value) in values.iter().enumerate() {
                        write_f64_le(&mut buffer, index * 8, *value);
                    }
                    writer.write(&buffer)?;
                }
            }
            writer.pad_to(bank.term_offset + bank.term_len)?;
            if writer.pos + 128 != bank.term_offset + bank.term_len {
                return Err("internal: velocity bank length mismatch".to_string());
            }
        }
        NUM_ENCODING_CHEB_TABLE => {
            let Producer::Single(raw_index) = &bank.producer else {
                return Err("internal: ChebTable must be a single segment".to_string());
            };
            let seg = &raw[*raw_index];
            let SegLayout::ChebTable {
                endian,
                packets_byte,
                packet_stride_bytes,
                extra_bytes,
                kp,
                n,
            } = &seg.layout
            else {
                return Err("internal: not a ChebTable source".to_string());
            };
            let data = &inputs[seg.source].mmap;
            let stride = align(6 * kp * 8, 64);
            let mut descriptors =
                vec![0_u8; usize::try_from(*n).map_err(|_| "count overflow")? * 32];
            let coeff_base = align(256 + descriptors.len(), 64) as u64;
            for index in 0..*n {
                let record_byte = packets_byte
                    .checked_add(
                        usize::try_from(index)
                            .map_err(|_| "index overflow")?
                            .checked_mul(*packet_stride_bytes)
                            .ok_or("offset overflow")?,
                    )
                    .and_then(|value| value.checked_add(*extra_bytes))
                    .ok_or("offset overflow")?;
                let mid = read_f64_at(data, *endian, record_byte, "type 14 packet")?;
                let radius = read_f64_at(data, *endian, record_byte + 8, "type 14 packet")?;
                if !mid.is_finite() || !radius.is_finite() || radius <= 0.0 {
                    return Err("type 14 packet has invalid midpoint/radius".to_string());
                }
                let coeff_off = coeff_base
                    .checked_add(index * stride as u64)
                    .ok_or("coefficient offset overflow")?;
                let off = usize::try_from(index).map_err(|_| "index overflow")? * 32;
                write_f64_le(&mut descriptors, off, mid);
                write_f64_le(&mut descriptors, off + 8, radius);
                write_u64_le(&mut descriptors, off + 16, coeff_off);
                write_u16_le(&mut descriptors, off + 24, *kp as u16);
                write_u16_le(&mut descriptors, off + 26, *kp as u16);
                descriptors[off + 28] = 1;
            }
            writer.write(&descriptors)?;
            let desc_end = 128 + writer.pos;
            if desc_end > bank.term_offset + coeff_base {
                return Err("type 14 descriptor table overflow".to_string());
            }
            writer.pad_to(bank.term_offset + coeff_base)?;
            let mut buffer = vec![0_u8; stride];
            let mut values = vec![0.0; 6 * kp];
            for index in 0..*n {
                let record_byte = packets_byte
                    .checked_add(
                        usize::try_from(index)
                            .map_err(|_| "index overflow")?
                            .checked_mul(*packet_stride_bytes)
                            .ok_or("offset overflow")?,
                    )
                    .and_then(|value| value.checked_add(*extra_bytes))
                    .ok_or("offset overflow")?;
                for (slot, value) in values.iter_mut().enumerate() {
                    let at = record_byte
                        .checked_add(16 + slot * 8)
                        .ok_or("offset overflow")?;
                    *value = read_f64_at(data, *endian, at, "type 14 coefficient")?;
                    if !value.is_finite() {
                        return Err("type 14 coefficient is non-finite".to_string());
                    }
                }
                rotate_sets(&mut values, 2, *kp, &seg.rotation);
                buffer.fill(0);
                for (slot, value) in values.iter().enumerate() {
                    write_f64_le(&mut buffer, slot * 8, *value);
                }
                writer.write(&buffer)?;
            }
            let bank_end = bank.term_offset + bank.term_len;
            writer.pad_to(bank_end)?;
        }
        NUM_ENCODING_TABULAR => {
            let Producer::Single(raw_index) = &bank.producer else {
                return Err("internal: Tabular must be a single segment".to_string());
            };
            let seg = &raw[*raw_index];
            let SegLayout::Tabular {
                endian,
                data_byte,
                time_tags_byte,
                n,
                components,
                kind,
                uniform,
                ..
            } = &seg.layout
            else {
                return Err("internal: not a Tabular source".to_string());
            };
            let data = &inputs[seg.source].mmap;
            let n_usize = usize::try_from(*n).map_err(|_| "count overflow")?;
            let mut state = vec![0.0; *components];
            for component in 0..*components {
                for index in 0..n_usize {
                    let base = data_byte
                        .checked_add(
                            index
                                .checked_mul(*components * 8)
                                .ok_or("offset overflow")?,
                        )
                        .ok_or("offset overflow")?;
                    for (slot, value) in state.iter_mut().enumerate() {
                        let at = base.checked_add(slot * 8).ok_or("offset overflow")?;
                        *value = read_f64_at(data, *endian, at, "tabular state")?;
                        if !value.is_finite() {
                            return Err("tabular state value is non-finite".to_string());
                        }
                    }
                    if !seg.rotation.is_identity() {
                        match kind {
                            TabKind::Lagrange | TabKind::Lagrange18 => {
                                for offset in [0_usize, 3] {
                                    let v = [state[offset], state[offset + 1], state[offset + 2]];
                                    let r = seg.rotation.apply(v);
                                    state[offset] = r[0];
                                    state[offset + 1] = r[1];
                                    state[offset + 2] = r[2];
                                }
                            }
                            TabKind::Hermite | TabKind::Hermite19 => {
                                for offset in [0_usize, 3] {
                                    let v = [state[offset], state[offset + 1], state[offset + 2]];
                                    let r = seg.rotation.apply(v);
                                    state[offset] = r[0];
                                    state[offset + 1] = r[1];
                                    state[offset + 2] = r[2];
                                }
                            }
                            TabKind::SplitHermite => {
                                for offset in [0_usize, 3, 6, 9] {
                                    let v = [state[offset], state[offset + 1], state[offset + 2]];
                                    let r = seg.rotation.apply(v);
                                    state[offset] = r[0];
                                    state[offset + 1] = r[1];
                                    state[offset + 2] = r[2];
                                }
                            }
                        }
                    }
                    let bytes = state[component].to_le_bytes();
                    writer.write(&bytes)?;
                }
                let plane_size = align(n_usize * 8, 64);
                writer.pad_to(
                    bank.term_offset + bank.header.data_off + ((component + 1) * plane_size) as u64,
                )?;
            }
            let plane_end = 128 + writer.pos;
            let expected_planes_end =
                bank.term_offset + bank.header.data_off + bank.header.data_len;
            if plane_end != expected_planes_end {
                return Err("internal: Tabular planes overflow".to_string());
            }
            let _ = uniform;
            if let Some(epochs_byte) = time_tags_byte {
                writer.pad_to(bank.term_offset + bank.header.time_tags_off)?;
                for index in 0..n_usize {
                    let at = epochs_byte
                        .checked_add(index.checked_mul(8).ok_or("offset overflow")?)
                        .ok_or("offset overflow")?;
                    let value = read_f64_at(data, *endian, at, "tabular epoch")?;
                    let bytes = value.to_le_bytes();
                    writer.write(&bytes)?;
                }
            }
            let bank_end = bank.term_offset + bank.term_len;
            writer.pad_to(bank_end)?;
        }
        NUM_ENCODING_MDA => {
            let Producer::Single(raw_index) = &bank.producer else {
                return Err("internal: MDA must be a single segment".to_string());
            };
            let seg = &raw[*raw_index];
            let SegLayout::Mda {
                endian,
                data_byte,
                epochs_byte,
                dlsize,
                maxdim: _,
                n,
            } = &seg.layout
            else {
                return Err("internal: not an MDA source".to_string());
            };
            let data = &inputs[seg.source].mmap;
            let n_usize = usize::try_from(*n).map_err(|_| "count overflow")?;
            let stride = bank.header.record_stride as usize;
            let mut buffer = vec![0_u8; stride];
            for index in 0..n_usize {
                let base = data_byte
                    .checked_add(index.checked_mul(*dlsize * 8).ok_or("offset overflow")?)
                    .ok_or("offset overflow")?;
                buffer.fill(0);
                for slot in 0..*dlsize {
                    let at = base.checked_add(slot * 8).ok_or("offset overflow")?;
                    let value = read_f64_at(data, *endian, at, "MDA coefficient")?;
                    if !value.is_finite() {
                        return Err("MDA coefficient is non-finite".to_string());
                    }
                    write_f64_le(&mut buffer, slot * 8, value);
                }
                writer.write(&buffer)?;
            }
            writer.pad_to(bank.term_offset + bank.header.time_tags_off)?;
            for index in 0..n_usize {
                let at = epochs_byte
                    .checked_add(index * 8)
                    .ok_or("epoch offset overflow")?;
                let value = read_f64_at(data, *endian, at, "MDA epoch")?;
                writer.write(&value.to_le_bytes())?;
            }
            writer.pad_to(bank.term_offset + bank.term_len)?;
        }
        NUM_ENCODING_KEPLER => {
            let Producer::Single(raw_index) = &bank.producer else {
                return Err("internal: Kepler must be a single segment".to_string());
            };
            let seg = &raw[*raw_index];
            let SegLayout::Kepler {
                endian,
                states_byte,
                epochs_byte,
                n,
                uniform,
                ..
            } = &seg.layout
            else {
                return Err("internal: not a Kepler source".to_string());
            };
            let data = &inputs[seg.source].mmap;
            let n_usize = usize::try_from(*n).map_err(|_| "count overflow")?;
            let mut state = [0.0_f64; 6];
            for component in 0..6 {
                for index in 0..n_usize {
                    let base = states_byte
                        .checked_add(index.checked_mul(48).ok_or("offset overflow")?)
                        .ok_or("offset overflow")?;
                    for (slot, value) in state.iter_mut().enumerate() {
                        let at = base.checked_add(slot * 8).ok_or("offset overflow")?;
                        *value = read_f64_at(data, *endian, at, "type 5 state")?;
                        if !value.is_finite() {
                            return Err("type 5 state value is non-finite".to_string());
                        }
                    }
                    if !seg.rotation.is_identity() {
                        for offset in [0_usize, 3] {
                            let v = [state[offset], state[offset + 1], state[offset + 2]];
                            let r = seg.rotation.apply(v);
                            state[offset] = r[0];
                            state[offset + 1] = r[1];
                            state[offset + 2] = r[2];
                        }
                    }
                    writer.write(&state[component].to_le_bytes())?;
                }
                let plane_size = align(n_usize * 8, 64);
                writer.pad_to(
                    bank.term_offset + bank.header.data_off + ((component + 1) * plane_size) as u64,
                )?;
            }
            if !uniform {
                writer.pad_to(bank.term_offset + bank.header.time_tags_off)?;
                for index in 0..n_usize {
                    let at = epochs_byte
                        .checked_add(index * 8)
                        .ok_or("epoch offset overflow")?;
                    let value = read_f64_at(data, *endian, at, "type 5 epoch")?;
                    writer.write(&value.to_le_bytes())?;
                }
            }
            writer.pad_to(bank.term_offset + bank.term_len)?;
        }
        NUM_ENCODING_ELEMENTS => {
            let Producer::Single(raw_index) = &bank.producer else {
                return Err("internal: Elements must be a single segment".to_string());
            };
            let seg = &raw[*raw_index];
            let SegLayout::Elements { aux, .. } = &seg.layout else {
                return Err("internal: not an Elements source".to_string());
            };
            writer.pad_to(bank.term_offset + bank.header.aux_off)?;
            for value in aux {
                writer.write(&value.to_le_bytes())?;
            }
            writer.pad_to(bank.term_offset + bank.term_len)?;
        }
        other => return Err(format!("internal: unsupported encoding {other}")),
    }
    Ok(())
}

/// Converts one or more SPK files into one v6 container at `output`.
pub fn convert(
    inputs_spec: &[PathBuf],
    output: &Path,
    custom_frames: &[FixedFrame],
    skip_unsupported_frames: bool,
    source_manifest: Option<&Path>,
) -> Result<String, String> {
    if inputs_spec.is_empty() {
        return Err("at least one --raw SPK file is required".to_string());
    }
    let provenance = if let Some(path) = source_manifest {
        let bytes = fs::read(path)
            .map_err(|error| format!("{}: cannot read source manifest: {error}", path.display()))?;
        let digest = sha256::to_hex(&sha256::hash(&bytes));
        Some(
            source_manifest::parse(&bytes, &digest)
                .map_err(|error| format!("{}: {error}", path.display()))?,
        )
    } else {
        None
    };
    let mut inputs = Vec::with_capacity(inputs_spec.len());
    for path in inputs_spec {
        inputs.push(open_input(path)?);
    }

    std::thread::scope(|scope| -> Result<String, String> {
        // Input SHA-256 digests are only needed for the metadata blob and the
        // final report, both written after the banks. Hash every mapped input
        // on its own scoped thread while the main thread parses, plans and
        // formats the payload; multi-file conversions hash concurrently.
        let hash_handles: Vec<_> = inputs
            .iter()
            .map(|input| {
                let data: &[u8] = &input.mmap;
                scope.spawn(move || hash_input_bytes(data))
            })
            .collect();

        let mut raw = Vec::new();
        let mut skipped = Vec::new();
        let mut summary_count = 0_usize;
        for (input_index, input) in inputs.iter().enumerate() {
            let info =
                daf::parse(&input.mmap).map_err(|error| format!("{}: {error}", input.path))?;
            for summary in &info.summaries {
                summary_count += 1;
                let mut segs = parse_layouts(
                    input_index,
                    &input.mmap,
                    input.endian,
                    summary,
                    custom_frames,
                    skip_unsupported_frames,
                    &mut skipped,
                )
                .map_err(|error| {
                    format!(
                        "{}: target {} center {} type {} frame {}: {error}",
                        input.path, summary.target, summary.center, summary.spk_type, summary.frame
                    )
                })?;
                raw.append(&mut segs);
            }
        }
        if raw.is_empty() {
            return Err("no supported SPK segments were found".to_string());
        }
        let mut banks = plan_banks(&raw)?;
        if let Some(provenance) = &provenance {
            if let Some(target) = provenance.target {
                let target = i32::try_from(target)
                    .map_err(|_| "source manifest target is outside the i32 range".to_string())?;
                if banks.iter().any(|bank| bank.target != target) {
                    return Err(format!(
                        "source manifest target {target} disagrees with the SPK segments"
                    ));
                }
            }
            if let Some(center) = provenance.center {
                let center = i32::try_from(center)
                    .map_err(|_| "source manifest center is outside the i32 range".to_string())?;
                if banks.iter().any(|bank| bank.center != center) {
                    return Err(format!(
                        "source manifest center {center} disagrees with the SPK segments"
                    ));
                }
            }
            if let Some(frame_id) = provenance.frame_id {
                if frame_id != i64::from(FRAME_NAIF_J2000) {
                    return Err(format!(
                        "source manifest frame_id {frame_id} is not supported (expected NAIF 1 / ICRF)"
                    ));
                }
            }
            if let Some(spk_type) = provenance.spk_type {
                let spk_type = i32::try_from(spk_type)
                    .map_err(|_| "source manifest spk_type is outside the i32 range".to_string())?;
                if banks.iter().any(|bank| !bank.spk_types.contains(&spk_type)) {
                    return Err(format!(
                        "source manifest spk_type {spk_type} disagrees with the SPK segments"
                    ));
                }
            }
        }
        // Assign absolute offsets.
        let table_len = 128_usize
            .checked_mul(banks.len())
            .ok_or("section table length overflow")?;
        let mut cursor = align(
            128_usize.checked_add(table_len).ok_or("offset overflow")?,
            64,
        );
        for bank in &mut banks {
            bank.term_offset = cursor as u64;
            bank.term_len = bank.header.bank_len;
            cursor = cursor
                .checked_add(usize::try_from(bank.term_len).map_err(|_| "bank too large")?)
                .ok_or("container length overflow")?;
        }
        let metadata_offset = if banks.is_empty() {
            0
        } else {
            align(cursor, 8)
        };

        let (mut temp, file) = create_temp_output(output)?;
        let mut file = file;
        file.write_all(&[0_u8; 128])
            .map_err(|error| format!("{}: {error}", temp.path().display()))?;
        let mut writer = PayloadWriter::new(file)
            .map_err(|error| format!("{}: {error}", temp.path().display()))?;
        // Section table bytes.
        let mut table = Vec::with_capacity(table_len);
        for bank in &banks {
            let mut section = SectionHeaderV4 {
                body_id: bank.body_id,
                frame_scheme: FRAME_SCHEME_OCTANT,
                coordinate_system: 1,
                units: 3,
                time_scale: 1,
                kind: bank.kind,
                bank_kind: 2,
                coordinate: 1,
                frame_id: FRAME_ICRF_J2000,
                validity_start: bank.validity_start,
                validity_end: bank.validity_end,
                term_offset: bank.term_offset,
                term_len: bank.term_len,
                term_count: bank.record_count,
                target: bank.target,
                center: bank.center,
                series_id: bank.series_id,
                bank_mode: u16::from(bank.encoding),
                alpha: 0,
                time_unit: 3,
                flags: if bank.body_id != 0 { 1 } else { 0 },
                ..SectionHeaderV4::default()
            };
            section.has_period = 0;
            table.extend_from_slice(&container4::encode_section_v4(&section));
        }
        writer.write(&table)?;
        for bank in &banks {
            writer.pad_to(bank.term_offset)?;
            write_bank(&mut writer, bank, &inputs, &raw)?;
            let current = 128 + writer.pos;
            if current != bank.term_offset + bank.term_len {
                return Err(format!(
                    "internal: bank ended at {current}, expected {}",
                    bank.term_offset + bank.term_len
                ));
            }
        }

        // The bank pass overlapped the background input hashing; collect the
        // digests now to build the metadata blob at the end of the payload.
        let mut digests = Vec::with_capacity(hash_handles.len());
        for handle in hash_handles {
            digests.push(
                handle
                    .join()
                    .map_err(|_| "input hashing thread panicked".to_string())?,
            );
        }
        let metadata = build_metadata(
            &inputs,
            &digests,
            &banks,
            summary_count,
            &skipped,
            provenance.as_ref(),
        );
        let metadata_len = metadata.len() as u64;
        let total_len = align(
            usize::try_from(
                (metadata_offset as u64)
                    .checked_add(metadata_len)
                    .ok_or("container length overflow")?,
            )
            .map_err(|_| "container too large")?,
            64,
        );
        let metadata_offset_u64 = if metadata.is_empty() {
            0
        } else {
            metadata_offset as u64
        };
        if metadata_offset_u64 != 0 {
            writer.pad_to(metadata_offset_u64)?;
            writer.write(metadata.as_bytes())?;
        }
        writer.pad_to(total_len as u64)?;
        let (mut file, chunk_digests, hashed_len) = writer.finish()?;
        let chunk_table_offset = total_len as u64;
        let expected_hashed = chunk_table_offset
            .checked_sub(128)
            .ok_or("content length underflow")?;
        if hashed_len != expected_hashed || chunk_digests.is_empty() {
            return Err(format!(
                "internal: hashed {hashed_len} content bytes, expected {expected_hashed}"
            ));
        }
        let chunk_count = chunk_digests.len() as u64;
        if chunk_count != container4::chunk_count_for(hashed_len) {
            return Err("internal: chunk digest count mismatch".to_string());
        }
        let payload_sha = container4::root_digest(hashed_len, &chunk_digests);
        let chunk_table_end = chunk_table_offset
            .checked_add(chunk_count * container4::CHUNK_DIGEST_LEN as u64)
            .ok_or("chunk table end overflow")?;
        let final_total_len = chunk_table_end
            .checked_add(63)
            .map(|value| value & !63)
            .ok_or("container length overflow")?;
        let mut table = Vec::with_capacity(chunk_digests.len() * container4::CHUNK_DIGEST_LEN);
        for digest in &chunk_digests {
            table.extend_from_slice(digest);
        }
        file.write_all(&table).map_err(|error| {
            format!(
                "cannot write chunk table {}: {error}",
                temp.path().display()
            )
        })?;
        let pad = usize::try_from(final_total_len - chunk_table_end)
            .map_err(|_| "padding length overflow")?;
        if pad > 0 {
            file.write_all(&vec![0_u8; pad]).map_err(|error| {
                format!("cannot write padding {}: {error}", temp.path().display())
            })?;
        }
        let header = container4::encode_header_v6(
            THEORY_ID,
            banks.len() as u32,
            final_total_len,
            metadata_offset_u64,
            metadata_len,
            0,
            0,
            chunk_table_offset,
            payload_sha,
        );
        file.flush()
            .map_err(|error| format!("cannot flush {}: {error}", temp.path().display()))?;
        file.seek(SeekFrom::Start(0))
            .map_err(|error| format!("cannot seek {}: {error}", temp.path().display()))?;
        file.write_all(&header)
            .map_err(|error| format!("cannot write header {}: {error}", temp.path().display()))?;
        file.sync_all()
            .map_err(|error| format!("cannot sync {}: {error}", temp.path().display()))?;
        drop(file);
        validate_written_container(temp.path(), banks.len(), final_total_len)?;
        fs::rename(temp.path(), output)
            .map_err(|error| format!("cannot rename {}: {error}", output.display()))?;
        temp.disarm();

        let mut report = String::new();
        let _ = writeln!(report, "SPK v6 container written: {}", output.display());
        let _ = writeln!(
            report,
            "  format_version=6 term_schema=9 theory_id={THEORY_ID} sections={} sources={}",
            banks.len(),
            inputs.len()
        );
        let _ = writeln!(report, "  bytes: {final_total_len}");
        let _ = writeln!(
            report,
            "  chunk_table_offset: {chunk_table_offset}, chunk_count: {chunk_count}"
        );
        let _ = writeln!(report, "  payload_sha256: {}", sha256::to_hex(&payload_sha));
        if !skipped.is_empty() {
            let _ = writeln!(
                report,
                "  skipped segments (unsupported frames): {}",
                skipped.len()
            );
        }
        for (input, digest) in inputs.iter().zip(&digests) {
            let _ = writeln!(
                report,
                "  source: {} ({} bytes, sha256 {})",
                input.name,
                input.bytes,
                sha256::to_hex(digest)
            );
        }
        for bank in &banks {
            let _ = writeln!(
                report,
                "  section: body={} series={} target={} center={} encoding={} records={} JD {:.6}..{:.6} bank={}+{}",
                bank.body_id,
                bank.series_id,
                bank.target,
                bank.center,
                bank.encoding,
                bank.record_count,
                bank.validity_start,
                bank.validity_end,
                bank.term_offset,
                bank.term_len
            );
        }
        Ok(report)
    })
}
