//! PCK orientation view, frame lookup and Chebyshev evaluation.

use octant_core::JD_J2000;
use octant_data::ids::BankKind;
use octant_data::{
    AUX_KIND_PCK_ORIENTATION, AUX_SCHEMA_PCK_ORIENTATION_V1, AuxBank, Container, DataError,
    DataStore, MAX_ABS_EPOCH_ET, PCK_BASE_FRAME_SCHEME_NAIF, PCK_PAYLOAD_HEADER_LEN, PckBank,
    PckSegment, Verify,
};
use octant_frames::{Mat3, Rot3};
use octant_time::{Epoch, Tdb};

use crate::PckError;

/// NAIF identifier of the Moon.
pub const MOON_BODY_ID: i32 = 301;

/// NAIF identifier of the J2000 inertial base frame supported by this crate.
pub const J2000_BASE_FRAME_ID: i32 = 1;

const SECONDS_PER_DAY: f64 = 86_400.0;
const RATE_TOLERANCE: f64 = 1.0e-12;
const U_TOLERANCE: f64 = 1.0e-12;

/// Summary of one `(body_id, frame_class_id)` group in a PCK bank.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameInfo {
    /// NAIF body identifier.
    pub body_id: i32,
    /// NAIF frame class identifier.
    pub frame_class_id: i32,
    /// NAIF inertial base frame identifier.
    pub base_frame_id: i32,
    /// Overall frame coverage as Julian dates (TDB), inclusive bounds.
    pub coverage_jd_tdb: (f64, f64),
    /// Number of segments belonging to the frame.
    pub segments: usize,
    /// Total number of records across the frame's segments.
    pub records: u32,
}

/// Evaluated orientation of a body-fixed frame at one TDB epoch.
///
/// `angles` and `angle_rates_per_day` are given per TDB day even though
/// [`Rot3`] documents its rate per TT day. The difference `d(TDB)/d(TT) - 1`
/// is about `3e-10`, corresponding to less than `1e-3` mm/s on the lunar
/// surface; the rates are not rescaled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orientation {
    /// NAIF body identifier.
    pub body_id: i32,
    /// NAIF frame class identifier.
    pub frame_class_id: i32,
    /// NAIF inertial base frame identifier (always `1`, J2000).
    pub base_frame_id: i32,
    /// Requested epoch in TDB seconds past J2000.
    pub et: f64,
    /// Raw SPICE `3-1-3` Euler angles `[phi, theta, psi]` in radians, not
    /// reduced modulo `2*pi`.
    pub angles: [f64; 3],
    /// Analytic angle derivatives in radians per TDB day.
    pub angle_rates_per_day: [f64; 3],
    /// `R`: base frame (`EquatorJ2000`) to body-fixed frame; `rate` is
    /// `dR/d(TDB day)`.
    pub rotation: Rot3,
}

#[derive(Clone, Copy, Debug)]
struct FrameGroup {
    body_id: i32,
    frame_class_id: i32,
    base_frame_id: i32,
    base_frame_scheme: u8,
    start: usize,
    end: usize,
    coverage_start_et: f64,
    coverage_end_et: f64,
    records: u32,
}

impl FrameGroup {
    fn frame_info(self) -> FrameInfo {
        FrameInfo {
            body_id: self.body_id,
            frame_class_id: self.frame_class_id,
            base_frame_id: self.base_frame_id,
            coverage_jd_tdb: (
                et_to_jd(self.coverage_start_et),
                et_to_jd(self.coverage_end_et),
            ),
            segments: self.end.saturating_sub(self.start),
            records: self.records,
        }
    }

    fn out_of_range(self, et: f64) -> PckError {
        PckError::OutOfRange {
            body_id: self.body_id,
            frame_class_id: self.frame_class_id,
            coverage_start_jd: et_to_jd(self.coverage_start_et),
            coverage_end_jd: et_to_jd(self.coverage_end_et),
            jd: et_to_jd(et),
        }
    }
}

/// Structural fingerprint of a validated PCK bank.
///
/// The cache stores only indices and derived frame/segment descriptors, never
/// coefficient bytes (those are always read from the evaluated segment). The
/// fingerprint covers the payload header, the descriptor table and the payload
/// length, which completely determine descriptor ordering, frame groups and
/// segment lookup. Coefficients are intentionally excluded so that equal
/// layouts in different buffers may share a cache entry while every value is
/// still read from the current bank.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BankFingerprint {
    structure_hash: u64,
    len: usize,
}

impl BankFingerprint {
    fn of(bank: &PckBank<'_>) -> Option<Self> {
        let raw = bank.raw_bytes();
        let header = raw.get(..PCK_PAYLOAD_HEADER_LEN)?;
        let descriptors_off = usize::try_from(read_u64_le(header, 48)?).ok()?;
        let descriptors_len = usize::try_from(read_u64_le(header, 56)?).ok()?;
        let descriptors_end = descriptors_off.checked_add(descriptors_len)?;
        let descriptors = raw.get(descriptors_off..descriptors_end)?;
        let mut hash = hash_bytes(0xcbf2_9ce4_8422_2325, header);
        hash = hash_bytes(hash, descriptors);
        hash = hash_bytes(hash, &(raw.len() as u64).to_le_bytes());
        Some(Self {
            structure_hash: hash,
            len: raw.len(),
        })
    }
}

fn hash_bytes(mut hash: u64, bytes: &[u8]) -> u64 {
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn read_u64_le(bytes: &[u8], offset: usize) -> Option<u64> {
    let slice: [u8; 8] = bytes.get(offset..offset.checked_add(8)?)?.try_into().ok()?;
    Some(u64::from_le_bytes(slice))
}

/// Optional caller-owned cache for repeated or batched evaluations.
///
/// A workspace stores the last resolved frame group, segment and record,
/// together with a structural fingerprint of the [`Pck`] bank it came from.
/// It only accelerates lookup; results never depend on its contents and every
/// value can be evaluated with a fresh [`Workspace::default`] (or without a
/// workspace for the single-epoch methods). A workspace can be safely reused
/// across frames, epochs and different [`Pck`] values; entries from another
/// bank are discarded automatically.
#[derive(Clone, Copy, Debug, Default)]
pub struct Workspace {
    bank: Option<BankFingerprint>,
    frame: Option<FrameGroup>,
    segment_index: usize,
    record_index: u32,
}

impl Workspace {
    /// Creates an empty workspace.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            bank: None,
            frame: None,
            segment_index: 0,
            record_index: 0,
        }
    }
}

/// Validated, borrowed PCK orientation bank from a v6 container.
///
/// The view borrows the complete container bytes. Container, checksum and
/// `OCTAUX1`/`OCTPCK1` validation are delegated to [`octant_data::Container`]
/// and [`octant_data::PckBank`]. Parsing and evaluation are allocation-free.
#[derive(Clone, Copy, Debug)]
pub struct Pck<'a> {
    bytes: &'a [u8],
    container: Container<'a>,
    aux: AuxBank<'a>,
    bank: PckBank<'a>,
}

impl<'a> Pck<'a> {
    /// Parses a container and verifies its payload SHA-256.
    ///
    /// The container must contain exactly one PCK orientation section
    /// (`bank_kind = 4`, `aux_kind = 3`, `aux_schema = 1`). Other sections
    /// are validated by [`Container::parse`] and ignored.
    ///
    /// # Errors
    ///
    /// Returns [`PckError::Container`] for malformed containers, checksum
    /// mismatches or malformed auxiliary/PCK banks,
    /// [`PckError::MissingPck`] when no PCK section exists and
    /// [`PckError::MultiplePck`] when more than one exists.
    pub fn from_bytes(bytes: &'a [u8]) -> Result<Self, PckError> {
        Self::from_bytes_with_verify(bytes, Verify::Payload)
    }

    /// Parses a container with an explicit [`Verify`] mode.
    ///
    /// [`Verify::HeaderOnly`] skips the payload SHA-256; structural validation
    /// of the container and of the PCK bank still runs. Use it only for bytes
    /// verified by another trusted path.
    ///
    /// # Errors
    ///
    /// See [`Pck::from_bytes`].
    pub fn from_bytes_with_verify(bytes: &'a [u8], verify: Verify) -> Result<Self, PckError> {
        let container = Container::parse(bytes, verify)?;
        Self::from_container(container)
    }

    /// Parses a container from any [`DataStore`], verifying the payload.
    ///
    /// # Errors
    ///
    /// See [`Pck::from_bytes`].
    pub fn from_store<S>(store: &'a S) -> Result<Self, PckError>
    where
        S: DataStore + ?Sized,
    {
        Self::from_bytes(store.as_bytes())
    }

    /// Parses a container from any [`DataStore`] with an explicit [`Verify`]
    /// mode.
    ///
    /// # Errors
    ///
    /// See [`Pck::from_bytes`].
    pub fn from_store_with_verify<S>(store: &'a S, verify: Verify) -> Result<Self, PckError>
    where
        S: DataStore + ?Sized,
    {
        Self::from_bytes_with_verify(store.as_bytes(), verify)
    }

    pub(crate) fn from_container(container: Container<'a>) -> Result<Self, PckError> {
        let bytes = container.bytes();
        let mut found: Option<(AuxBank<'a>, PckBank<'a>)> = None;
        for section in container.sections() {
            if section.bank_kind != BankKind::AuxTable.id() {
                continue;
            }
            let aux = section.aux_bank()?;
            if aux.kind() != AUX_KIND_PCK_ORIENTATION
                || aux.schema() != AUX_SCHEMA_PCK_ORIENTATION_V1
            {
                continue;
            }
            let bank = aux.pck_orientation()?;
            if found.is_some() {
                return Err(PckError::MultiplePck);
            }
            found = Some((aux, bank));
        }
        let (aux, bank) = found.ok_or(PckError::MissingPck)?;
        Ok(Self {
            bytes,
            container,
            aux,
            bank,
        })
    }

    /// Returns the complete container byte slice this view borrows.
    #[must_use]
    pub const fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Returns the validated v6 container.
    #[must_use]
    pub const fn container(&self) -> &Container<'a> {
        &self.container
    }

    /// Returns the validated `OCTAUX1` auxiliary bank.
    #[must_use]
    pub const fn aux_bank(&self) -> &AuxBank<'a> {
        &self.aux
    }

    /// Returns the validated `OCTPCK1` payload view.
    #[must_use]
    pub const fn pck(&self) -> &PckBank<'a> {
        &self.bank
    }

    /// Returns a copy of the validated `OCTPCK1` payload view.
    #[must_use]
    pub const fn pck_bank(&self) -> PckBank<'a> {
        self.bank
    }

    /// Verifies the container payload SHA-256.
    ///
    /// # Errors
    ///
    /// Returns [`DataError::ChecksumMismatch`] when a chunk or the root digest
    /// does not match.
    pub fn verify_payload(&self) -> Result<(), DataError> {
        self.container.verify_payload()
    }

    /// Iterates over all `(body_id, frame_class_id)` frame groups in frame
    /// class order.
    pub fn frames(&self) -> impl Iterator<Item = FrameInfo> + '_ {
        let bank = self.bank;
        let mut index = 0_usize;
        core::iter::from_fn(move || {
            if index >= bank.segment_count() {
                return None;
            }
            let first = bank.segment(index)?;
            let frame_class_id = first.frame_class_id();
            let body_id = first.body_id();
            let base_frame_id = first.base_frame_id();
            let base_frame_scheme = first.base_frame_scheme();
            let start_et = first.start_et();
            let mut end_et = first.end_et();
            let mut records = first.record_count();
            let mut end = index + 1;
            while let Some(segment) = bank.segment(end) {
                if segment.frame_class_id() != frame_class_id {
                    break;
                }
                if segment.body_id() != body_id
                    || segment.base_frame_id() != base_frame_id
                    || segment.base_frame_scheme() != base_frame_scheme
                {
                    return None;
                }
                records = records.checked_add(segment.record_count())?;
                if segment.end_et() > end_et {
                    end_et = segment.end_et();
                }
                end += 1;
            }
            let info = FrameInfo {
                body_id,
                frame_class_id,
                base_frame_id,
                coverage_jd_tdb: (et_to_jd(start_et), et_to_jd(end_et)),
                segments: end - index,
                records,
            };
            index = end;
            Some(info)
        })
    }

    /// Returns the frame summary for `(body_id, frame_class_id)`, if present.
    #[must_use]
    pub fn frame(&self, body_id: i32, frame_class_id: i32) -> Option<FrameInfo> {
        find_frame_group(&self.bank, body_id, frame_class_id)
            .ok()
            .flatten()
            .map(FrameGroup::frame_info)
    }

    /// Returns the frame coverage `(start_jd_tdb, end_jd_tdb)` in Julian dates.
    #[must_use]
    pub fn coverage(&self, body_id: i32, frame_class_id: i32) -> Option<(f64, f64)> {
        self.frame(body_id, frame_class_id)
            .map(|frame| frame.coverage_jd_tdb)
    }

    /// Evaluates the orientation of `(body_id, frame_class_id)` at a TDB
    /// epoch.
    ///
    /// # Errors
    ///
    /// Returns [`PckError::MissingFrame`] for an unknown body/frame pair,
    /// [`PckError::UnsupportedBaseFrame`] or [`PckError::UnsupportedFrameScheme`]
    /// for unsupported base frames, [`PckError::OutOfRange`] outside the frame
    /// coverage or inside a segment gap, and finite-result validation errors.
    pub fn orientation(
        &self,
        body_id: i32,
        frame_class_id: i32,
        epoch: Epoch<Tdb>,
    ) -> Result<Orientation, PckError> {
        let et = et_from_epoch(epoch)?;
        self.orientation_et(body_id, frame_class_id, et)
    }

    /// Evaluates the orientation at `et` in TDB seconds past J2000.
    ///
    /// # Errors
    ///
    /// See [`Pck::orientation`]; additionally returns
    /// [`PckError::NonFiniteTime`] for a non-finite `et`.
    pub fn orientation_et(
        &self,
        body_id: i32,
        frame_class_id: i32,
        et: f64,
    ) -> Result<Orientation, PckError> {
        self.evaluate_et(body_id, frame_class_id, et, None)
    }

    /// Returns `R`: `EquatorJ2000` (NAIF J2000) to body-fixed.
    ///
    /// # Errors
    ///
    /// See [`Pck::orientation`].
    pub fn rotation(
        &self,
        body_id: i32,
        frame_class_id: i32,
        epoch: Epoch<Tdb>,
    ) -> Result<Rot3, PckError> {
        Ok(self.orientation(body_id, frame_class_id, epoch)?.rotation)
    }

    /// Returns `R`: ICRS/GCRS to body-fixed (`R_base * frame_bias`).
    ///
    /// # Errors
    ///
    /// See [`Pck::orientation`].
    pub fn rotation_from_icrs(
        &self,
        body_id: i32,
        frame_class_id: i32,
        epoch: Epoch<Tdb>,
    ) -> Result<Rot3, PckError> {
        let rotation = self.rotation(body_id, frame_class_id, epoch)?;
        Ok(rotation_from_icrs(rotation))
    }

    /// Evaluates a slice of epochs, writing one [`Orientation`] per input.
    ///
    /// The evaluation is allocation-free and reuses `workspace` between
    /// consecutive epochs. The lengths of `epochs` and `out` must match. On
    /// error, elements written before the failure remain valid; the function
    /// returns the first error encountered.
    ///
    /// # Errors
    ///
    /// Returns [`PckError::LengthMismatch`] when the slice lengths differ, or
    /// the same errors as [`Pck::orientation`] for the first failing epoch.
    pub fn orientation_batch(
        &self,
        body_id: i32,
        frame_class_id: i32,
        epochs: &[Epoch<Tdb>],
        workspace: &mut Workspace,
        out: &mut [Orientation],
    ) -> Result<(), PckError> {
        if epochs.len() != out.len() {
            return Err(PckError::LengthMismatch {
                expected: epochs.len(),
                found: out.len(),
            });
        }
        for (epoch, slot) in epochs.iter().zip(out.iter_mut()) {
            let et = et_from_epoch(*epoch)?;
            let orientation = self.evaluate_et(body_id, frame_class_id, et, Some(workspace))?;
            *slot = orientation;
        }
        Ok(())
    }

    fn evaluate_et(
        &self,
        body_id: i32,
        frame_class_id: i32,
        et: f64,
        workspace: Option<&mut Workspace>,
    ) -> Result<Orientation, PckError> {
        if !et.is_finite() {
            return Err(PckError::NonFiniteTime);
        }
        let bank_fingerprint = BankFingerprint::of(&self.bank);
        let cache_matches_bank = match &workspace {
            Some(ws) => bank_fingerprint.is_some() && ws.bank == bank_fingerprint,
            None => false,
        };
        let (cached_frame, cached_segment, cached_frame_matches) = match &workspace {
            Some(ws) if cache_matches_bank => {
                let matches = ws.frame.is_some_and(|frame| {
                    frame.body_id == body_id && frame.frame_class_id == frame_class_id
                });
                (ws.frame, ws.segment_index, matches)
            }
            _ => (None, 0, false),
        };
        let group = if cached_frame_matches {
            cached_frame.ok_or_else(corrupt_pck)?
        } else {
            find_frame_group(&self.bank, body_id, frame_class_id)?.ok_or(
                PckError::MissingFrame {
                    body_id,
                    frame_class_id,
                },
            )?
        };
        if group.base_frame_id != J2000_BASE_FRAME_ID {
            return Err(PckError::UnsupportedBaseFrame {
                found: group.base_frame_id,
            });
        }
        if group.base_frame_scheme != PCK_BASE_FRAME_SCHEME_NAIF {
            return Err(PckError::UnsupportedFrameScheme {
                found: group.base_frame_scheme,
            });
        }
        if et.abs() > MAX_ABS_EPOCH_ET {
            return Err(group.out_of_range(et));
        }

        let cached_candidate = if cached_frame_matches
            && cached_segment >= group.start
            && cached_segment < group.end
        {
            if let Some(segment) = self.bank.segment(cached_segment) {
                let end_et = segment.end_et();
                let within = et >= segment.start_et() && et <= end_et;
                let right_of_stick = et == end_et
                    && cached_segment.checked_add(1).is_some_and(|next_index| {
                        self.bank.segment(next_index).is_some_and(|next| {
                            next.frame_class_id() == frame_class_id && next.start_et() <= et
                        })
                    });
                (within && !right_of_stick).then_some((cached_segment, segment))
            } else {
                None
            }
        } else {
            None
        };
        let (segment_index, segment) = match cached_candidate {
            Some(found) => found,
            None => {
                let index = find_segment(&self.bank, group, et)?;
                let segment = self.bank.segment(index).ok_or_else(corrupt_pck)?;
                (index, segment)
            }
        };

        if segment.base_frame_id() != J2000_BASE_FRAME_ID {
            return Err(PckError::UnsupportedBaseFrame {
                found: segment.base_frame_id(),
            });
        }
        if segment.base_frame_scheme() != PCK_BASE_FRAME_SCHEME_NAIF {
            return Err(PckError::UnsupportedFrameScheme {
                found: segment.base_frame_scheme(),
            });
        }

        let record_count = segment.record_count();
        if record_count == 0 {
            return Err(corrupt_pck());
        }
        let interval = segment.interval_et();
        if !interval.is_finite() || interval <= 0.0 {
            return Err(corrupt_pck());
        }
        let rel = (et - segment.start_et()) / interval;
        if !rel.is_finite() {
            return Err(group.out_of_range(et));
        }
        let record_count_f = f64::from(record_count);
        let record = if rel <= 0.0 {
            0
        } else if rel >= record_count_f {
            record_count - 1
        } else {
            // `rel` is finite, non-negative and below `record_count <= 1e7`;
            // truncation therefore equals the floor and fits in `u32`.
            rel as u32
        };
        let mid = segment.start_et() + (f64::from(record) + 0.5) * interval;
        let half = interval * 0.5;
        if !half.is_finite() || half <= 0.0 {
            return Err(corrupt_pck());
        }
        let u = (et - mid) / half;
        if !u.is_finite() {
            return Err(corrupt_pck());
        }
        if u.abs() > 1.0 + U_TOLERANCE {
            return Err(group.out_of_range(et));
        }
        let u = u.clamp(-1.0, 1.0);

        let (phi, dphi_du) = eval_angle(&segment, record, 0, u)?;
        let (theta, dtheta_du) = eval_angle(&segment, record, 1, u)?;
        let (psi, dpsi_du) = eval_angle(&segment, record, 2, u)?;
        let rate_scale = 2.0 / interval * SECONDS_PER_DAY;
        let dphi = dphi_du * rate_scale;
        let dtheta = dtheta_du * rate_scale;
        let dpsi = dpsi_du * rate_scale;
        let angles = [phi, theta, psi];
        let angle_rates_per_day = [dphi, dtheta, dpsi];
        if !angles.iter().all(|value| value.is_finite())
            || !angle_rates_per_day.iter().all(|value| value.is_finite())
        {
            return Err(PckError::NonFiniteEvaluation);
        }

        let rotation = Rot3::rz(phi, dphi)
            .then(Rot3::rx(theta, dtheta))
            .then(Rot3::rz(psi, dpsi));
        validate_rot3(rotation)?;

        if let Some(ws) = workspace {
            if let Some(fingerprint) = bank_fingerprint {
                if ws.bank != Some(fingerprint) {
                    ws.frame = None;
                    ws.segment_index = 0;
                    ws.record_index = 0;
                }
                ws.bank = Some(fingerprint);
                ws.frame = Some(group);
                ws.segment_index = segment_index;
                ws.record_index = record;
            } else {
                ws.bank = None;
                ws.frame = None;
                ws.segment_index = 0;
                ws.record_index = 0;
            }
        }

        Ok(Orientation {
            body_id,
            frame_class_id,
            base_frame_id: group.base_frame_id,
            et,
            angles,
            angle_rates_per_day,
            rotation,
        })
    }
}

/// Thin helper for the unique lunar frame in a PCK container.
///
/// It requires exactly one frame class with `body_id = 301` and base frame 1.
/// When several lunar frame classes are present use [`Pck`] with an explicit
/// `frame_class_id` chosen from [`Pck::frames`].
#[derive(Clone, Copy, Debug)]
pub struct LunarOrientation<'a> {
    pck: Pck<'a>,
    frame: FrameInfo,
}

impl<'a> LunarOrientation<'a> {
    /// Parses a container, verifies its payload and selects the unique lunar
    /// frame (`body_id = 301`).
    ///
    /// # Errors
    ///
    /// Returns [`PckError::MissingFrame`] when no lunar frame exists,
    /// [`PckError::AmbiguousBodyFrame`] when several lunar frame classes
    /// exist, [`PckError::UnsupportedBaseFrame`] when the frame base is not
    /// J2000, and the container errors of [`Pck::from_bytes`].
    pub fn from_bytes(bytes: &'a [u8]) -> Result<Self, PckError> {
        Self::from_bytes_with_verify(bytes, Verify::Payload)
    }

    /// Like [`LunarOrientation::from_bytes`] with an explicit [`Verify`] mode.
    ///
    /// # Errors
    ///
    /// See [`LunarOrientation::from_bytes`].
    pub fn from_bytes_with_verify(bytes: &'a [u8], verify: Verify) -> Result<Self, PckError> {
        let pck = Pck::from_bytes_with_verify(bytes, verify)?;
        let mut selected: Option<FrameInfo> = None;
        let mut count = 0_usize;
        for frame in pck.frames() {
            if frame.body_id != MOON_BODY_ID {
                continue;
            }
            count += 1;
            if selected.is_none() {
                selected = Some(frame);
            }
        }
        if count == 0 {
            return Err(PckError::MissingFrame {
                body_id: MOON_BODY_ID,
                frame_class_id: 0,
            });
        }
        if count > 1 {
            return Err(PckError::AmbiguousBodyFrame {
                body_id: MOON_BODY_ID,
                count,
            });
        }
        let frame = selected.ok_or(PckError::MissingFrame {
            body_id: MOON_BODY_ID,
            frame_class_id: 0,
        })?;
        if frame.base_frame_id != J2000_BASE_FRAME_ID {
            return Err(PckError::UnsupportedBaseFrame {
                found: frame.base_frame_id,
            });
        }
        Ok(Self { pck, frame })
    }

    /// Returns the selected lunar frame summary.
    #[must_use]
    pub const fn frame(&self) -> FrameInfo {
        self.frame
    }

    /// Evaluates the lunar orientation at `epoch`.
    ///
    /// # Errors
    ///
    /// See [`Pck::orientation`].
    pub fn orientation(&self, epoch: Epoch<Tdb>) -> Result<Orientation, PckError> {
        self.pck
            .orientation(self.frame.body_id, self.frame.frame_class_id, epoch)
    }

    /// Returns `R`: `EquatorJ2000` to lunar body-fixed.
    ///
    /// # Errors
    ///
    /// See [`Pck::orientation`].
    pub fn rotation(&self, epoch: Epoch<Tdb>) -> Result<Rot3, PckError> {
        self.pck
            .rotation(self.frame.body_id, self.frame.frame_class_id, epoch)
    }

    /// Returns `R`: ICRS/GCRS to lunar body-fixed.
    ///
    /// # Errors
    ///
    /// See [`Pck::orientation`].
    pub fn rotation_from_icrs(&self, epoch: Epoch<Tdb>) -> Result<Rot3, PckError> {
        self.pck
            .rotation_from_icrs(self.frame.body_id, self.frame.frame_class_id, epoch)
    }
}

fn corrupt_pck() -> PckError {
    PckError::Container(DataError::CorruptAuxBank)
}

fn et_to_jd(et: f64) -> f64 {
    JD_J2000 + et / SECONDS_PER_DAY
}

fn et_from_epoch(epoch: Epoch<Tdb>) -> Result<f64, PckError> {
    let et = (epoch.day() as f64) * SECONDS_PER_DAY + epoch.seconds_of_day() - 43_200.0;
    if et.is_finite() {
        Ok(et)
    } else {
        Err(PckError::NonFiniteTime)
    }
}

fn find_frame_group(
    bank: &PckBank<'_>,
    body_id: i32,
    frame_class_id: i32,
) -> Result<Option<FrameGroup>, PckError> {
    let count = bank.segment_count();
    let mut low = 0_usize;
    let mut high = count;
    while low < high {
        let middle = low + (high - low) / 2;
        let segment = bank.segment(middle).ok_or_else(corrupt_pck)?;
        if segment.frame_class_id() < frame_class_id {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    if low >= count {
        return Ok(None);
    }
    let first = bank.segment(low).ok_or_else(corrupt_pck)?;
    if first.frame_class_id() != frame_class_id || first.body_id() != body_id {
        return Ok(None);
    }
    let start_et = first.start_et();
    let mut end_et = first.end_et();
    let mut records = first.record_count();
    let mut end = low + 1;
    while end < count {
        let segment = bank.segment(end).ok_or_else(corrupt_pck)?;
        if segment.frame_class_id() != frame_class_id {
            break;
        }
        if segment.body_id() != body_id
            || segment.base_frame_id() != first.base_frame_id()
            || segment.base_frame_scheme() != first.base_frame_scheme()
        {
            return Err(corrupt_pck());
        }
        records = records
            .checked_add(segment.record_count())
            .ok_or_else(corrupt_pck)?;
        if segment.end_et() > end_et {
            end_et = segment.end_et();
        }
        end += 1;
    }
    Ok(Some(FrameGroup {
        body_id,
        frame_class_id,
        base_frame_id: first.base_frame_id(),
        base_frame_scheme: first.base_frame_scheme(),
        start: low,
        end,
        coverage_start_et: start_et,
        coverage_end_et: end_et,
        records,
    }))
}

fn find_segment(bank: &PckBank<'_>, group: FrameGroup, et: f64) -> Result<usize, PckError> {
    let mut low = group.start;
    let mut high = group.end;
    while low < high {
        let middle = low + (high - low) / 2;
        let segment = bank.segment(middle).ok_or_else(corrupt_pck)?;
        if segment.start_et() <= et {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    if low == group.start {
        return Err(group.out_of_range(et));
    }
    let index = low - 1;
    let segment = bank.segment(index).ok_or_else(corrupt_pck)?;
    if et > segment.end_et() {
        return Err(group.out_of_range(et));
    }
    Ok(index)
}

fn eval_angle(
    segment: &PckSegment<'_>,
    record: u32,
    angle: usize,
    u: f64,
) -> Result<(f64, f64), PckError> {
    let expected = usize::from(segment.degree())
        .checked_add(1)
        .and_then(|count| count.checked_mul(8))
        .ok_or_else(corrupt_pck)?;
    let coefficients = segment
        .coefficients(record, angle)
        .ok_or_else(corrupt_pck)?;
    if coefficients.len() != expected {
        return Err(corrupt_pck());
    }
    let mut b1 = 0.0_f64;
    let mut b2 = 0.0_f64;
    let mut d1 = 0.0_f64;
    let mut d2 = 0.0_f64;
    let mut c0 = 0.0_f64;
    for (index, chunk) in coefficients.chunks_exact(8).enumerate().rev() {
        let Ok(bytes) = <[u8; 8]>::try_from(chunk) else {
            return Err(corrupt_pck());
        };
        let value = f64::from_le_bytes(bytes);
        if !value.is_finite() {
            return Err(PckError::NonFiniteEvaluation);
        }
        if index == 0 {
            c0 = value;
        } else {
            let b = value + 2.0 * u * b1 - b2;
            let db = 2.0 * b1 + 2.0 * u * d1 - d2;
            b2 = b1;
            b1 = b;
            d2 = d1;
            d1 = db;
        }
    }
    let value = c0 + u * b1 - b2;
    let derivative = b1 + u * d1 - d2;
    if !value.is_finite() || !derivative.is_finite() {
        return Err(PckError::NonFiniteEvaluation);
    }
    Ok((value, derivative))
}

fn validate_rot3(rotation: Rot3) -> Result<(), PckError> {
    let matrix = rotation.matrix.rows();
    let rate = rotation.rate.rows();
    let finite = matrix
        .iter()
        .flatten()
        .chain(rate.iter().flatten())
        .all(|value| value.is_finite());
    if !finite {
        return Err(PckError::NonFiniteEvaluation);
    }
    let determinant = rotation.matrix.det();
    let orthonormal = rotation.matrix.is_orthonormal(RATE_TOLERANCE);
    let proper = determinant.is_finite() && (determinant - 1.0).abs() <= RATE_TOLERANCE;
    if !orthonormal || !proper {
        return Err(PckError::InvalidMatrix);
    }
    Ok(())
}

fn rotation_from_icrs(rotation: Rot3) -> Rot3 {
    let bias: Mat3 = octant_frames::icrs_to_equator_j2000().matrix();
    Rot3::from_matrix(bias).then(rotation)
}
