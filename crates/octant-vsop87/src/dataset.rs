//! Shared dataset engine used by every VSOP87 variant.
//!
//! The engine validates theory-level invariants, checks validity intervals and
//! sums the six `T^alpha` series of every coordinate. Variant modules wrap it
//! with typed `Body` enums and coordinate types.
//!
//! A VSOP87 section is a universal analytical linear per-term bank
//! (`term_schema = 9`, `OCTBANK5`, `bank_version = 5`): the
//! container stores one `(phi0, phi1)` pair and one cosine amplitude `C` per
//! term. The sine amplitude plane `S` is logically zero and omitted through
//! `BANK_FLAG_ZERO_S`; the cosine plane may likewise be omitted through
//! `BANK_FLAG_ZERO_C` and then contributes nothing. The converter maps the
//! raw `A`, `B`, `C` columns to `S = 0`, `C = A`, `phi0 = B`, `phi1 = C`, and
//! the time unit is the Julian millennium.

use octant_core::{JulianDate, Tdb};
use octant_data::ids::{BankMode, SeriesKind, TermSchema, TimeUnit};
use octant_data::{
    Container, DataError, FORMAT_VERSION_V6, LinearView, SCHEMA6_BANK_VERSION, Schema6View,
};
use octant_series::KernelSet;

use crate::EvalError;
use crate::eval;

/// Highest `T` power emitted by VSOP87.
pub(crate) const ALPHA_MAX: u8 = 5;

/// Static description of one VSOP87 variant.
pub(crate) struct TheorySpec {
    pub(crate) theory_id: u16,
    pub(crate) frame: u8,
    pub(crate) coordinate_system: u8,
    pub(crate) units: u16,
    pub(crate) time_scale: u8,
    pub(crate) bodies: &'static [u16],
}

/// Checks the container header against the variant.
fn validate_header(container: &Container<'_>, spec: &TheorySpec) -> Result<(), DataError> {
    let header = container.header();
    if header.format_version != FORMAT_VERSION_V6 {
        return Err(DataError::UnsupportedVersion {
            found: header.format_version,
            supported: FORMAT_VERSION_V6,
        });
    }
    if header.theory_id != spec.theory_id {
        return Err(DataError::MissingTheory {
            expected: spec.theory_id,
            found: header.theory_id,
        });
    }
    Ok(())
}

/// Checks the theory metadata of one section.
fn validate_section_meta(
    section: &octant_data::Section<'_>,
    spec: &TheorySpec,
) -> Result<(), DataError> {
    if section.frame != spec.frame {
        return Err(DataError::UnsupportedFrame {
            found: section.frame,
        });
    }
    if section.coordinate_system != spec.coordinate_system {
        return Err(DataError::UnsupportedCoordinateSystem {
            found: section.coordinate_system,
        });
    }
    if section.units != spec.units {
        return Err(DataError::UnsupportedUnits {
            found: section.units,
        });
    }
    if section.time_scale != spec.time_scale {
        return Err(DataError::UnsupportedTimeScale {
            found: section.time_scale,
        });
    }
    if section.kind != SeriesKind::Sine.id() {
        return Err(DataError::UnsupportedSeriesKind {
            found: section.kind,
        });
    }
    if section.term_schema != TermSchema::UniversalV6.id() {
        return Err(DataError::UnsupportedTermSchema {
            found: section.term_schema,
        });
    }
    if section.series_id != 0 {
        return Err(DataError::InvalidSection);
    }
    if section.time_unit() != Some(TimeUnit::Millennium) {
        return Err(DataError::BadTimeUnit {
            found: section.time_unit_id(),
        });
    }
    if section.bank_mode() != Some(BankMode::LinearPerTerm) {
        return Err(DataError::BadBankMode {
            found: u8::try_from(section.bank_mode_id()).unwrap_or(u8::MAX),
        });
    }
    if section.alpha > ALPHA_MAX {
        return Err(DataError::InvalidSection);
    }
    if !(1..=3).contains(&section.coordinate) {
        return Err(DataError::BadCoordinate {
            found: section.coordinate,
        });
    }
    if !spec.bodies.contains(&section.body_id) {
        return Err(DataError::UnsupportedBody {
            found: section.body_id,
        });
    }
    Ok(())
}

/// Checks the analytical bank of one section and returns its linear view.
fn checked_linear_bank<'a>(
    section: &octant_data::Section<'a>,
) -> Result<LinearView<'a>, DataError> {
    let bank = section.schema6_bank()?;
    if bank.revision() != SCHEMA6_BANK_VERSION {
        return Err(DataError::UnsupportedBankVersion {
            found: bank.revision(),
        });
    }
    let Schema6View::Linear(view) = bank.view() else {
        return Err(DataError::InvalidSection);
    };
    if !view.has_per_term_phases() || view.has_shared_table() {
        return Err(DataError::InvalidSection);
    }
    if view.len() != usize::try_from(section.term_count).unwrap_or(usize::MAX) {
        return Err(DataError::InvalidSection);
    }
    // The evaluator uses `KernelSet::linear_phase` with the cosine plane only;
    // VSOP87 never emits a sine amplitude. A `ZERO_S` bank has no sine bytes to
    // scan; an explicit plane must still contain only zeros.
    if view.has_sine_plane() {
        let sine = view.sine_plane();
        let nonzero = match sine.as_slice() {
            Some(values) => values.iter().any(|&value| value != 0.0),
            None => sine.iter().any(|value| value != 0.0),
        };
        if nonzero {
            return Err(DataError::InvalidSection);
        }
    }
    Ok(view)
}

/// Parses a container and applies variant-level semantic checks.
#[cfg(test)]
pub(crate) fn parse<'a>(bytes: &'a [u8], spec: &TheorySpec) -> Result<Container<'a>, DataError> {
    let container = Container::parse(bytes, octant_data::Verify::Payload)?;
    validate(&container, spec)?;
    Ok(container)
}

#[cfg(test)]
fn validate(container: &Container<'_>, spec: &TheorySpec) -> Result<(), DataError> {
    validate_header(container, spec)?;
    for section in container.sections() {
        validate_section_meta(&section, spec)?;
        let _view = checked_linear_bank(&section)?;
    }
    for body_id in spec.bodies {
        if !container.has_body(*body_id) {
            return Err(DataError::MissingBody { body_id: *body_id });
        }
    }
    Ok(())
}

/// Maximum number of sections one VSOP87 body can have.
///
/// The validator restricts `coordinate` to 1..=3 and `alpha` to 0..=5 and the
/// container requires strictly increasing section keys, so at most 3*6 sections
/// fit in one body.
const MAX_SECTIONS_PER_BODY: usize = 18;

/// One section decoded once at load time: coordinate slot, power and planes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CachedSection<'a> {
    slot: u8,
    alpha: u8,
    planes: eval::Planes<'a>,
}

impl<'a> CachedSection<'a> {
    const EMPTY: Self = Self {
        slot: 0,
        alpha: 0,
        planes: eval::Planes::EMPTY,
    };
}

/// Cached sections and validity window of one body.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BodyCache<'a> {
    validity: (f64, f64),
    sections: [CachedSection<'a>; MAX_SECTIONS_PER_BODY],
    len: usize,
}

impl<'a> BodyCache<'a> {
    const EMPTY: Self = Self {
        validity: (f64::NAN, f64::NAN),
        sections: [CachedSection::EMPTY; MAX_SECTIONS_PER_BODY],
        len: 0,
    };

    /// Returns the body validity interval cached from its first section.
    pub(crate) const fn validity(&self) -> (f64, f64) {
        self.validity
    }

    /// Returns the cached sections of this body in container order.
    pub(crate) fn sections(&self) -> &[CachedSection<'a>] {
        &self.sections[..self.len]
    }
}

/// Validates every section and decodes it once into per-body caches, returning
/// the argument bound used to select the kernel.
pub(crate) fn build_checked<'a, const N: usize>(
    container: &Container<'a>,
    spec: &TheorySpec,
) -> Result<([BodyCache<'a>; N], f64), DataError> {
    validate_header(container, spec)?;
    let mut bodies = [BodyCache::EMPTY; N];
    let mut max_phase0 = 0.0_f64;
    let mut max_phase1 = 0.0_f64;
    let mut max_t = 0.0_f64;

    for section in container.sections() {
        validate_section_meta(&section, spec)?;
        let view = checked_linear_bank(&section)?;
        max_t = max_t
            .max(eval::millennia(section.validity_start))
            .max(eval::millennia(section.validity_end));
        let body_index = spec
            .bodies
            .iter()
            .position(|id| *id == section.body_id)
            .ok_or(DataError::UnsupportedBody {
                found: section.body_id,
            })?;
        // A `ZERO_C` section has no amplitude and contributes nothing, so its
        // (present) phase planes need not widen the kernel argument bound.
        if view.has_cosine_plane() {
            let phase0 = view.phase0_plane();
            let phase1 = view.phase1_plane();
            if let (Some(values0), Some(values1)) = (phase0.as_slice(), phase1.as_slice()) {
                for &value in values0 {
                    max_phase0 = max_phase0.max(value.abs());
                }
                for &value in values1 {
                    max_phase1 = max_phase1.max(value.abs());
                }
            } else {
                for value in phase0.iter() {
                    max_phase0 = max_phase0.max(value.abs());
                }
                for value in phase1.iter() {
                    max_phase1 = max_phase1.max(value.abs());
                }
            }
        }
        let slot = coordinate_slot(section.coordinate).ok_or(DataError::BadCoordinate {
            found: section.coordinate,
        })?;
        let cached = CachedSection {
            slot: u8::try_from(slot).map_err(|_| DataError::InvalidSection)?,
            alpha: section.alpha,
            planes: eval::Planes::from_view(&view),
        };
        let body = bodies
            .get_mut(body_index)
            .ok_or(DataError::InvalidSection)?;
        if body.len == 0 {
            body.validity = (section.validity_start, section.validity_end);
        }
        let target = body
            .sections
            .get_mut(body.len)
            .ok_or(DataError::InvalidSection)?;
        *target = cached;
        body.len += 1;
    }

    for body_id in spec.bodies {
        if !container.has_body(*body_id) {
            return Err(DataError::MissingBody { body_id: *body_id });
        }
    }

    Ok((bodies, max_phase0 + max_phase1 * max_t))
}

/// Returns the dataset-wide validity window when every cached body agrees.
///
/// VSOP87 stores one validity interval per body: sections of one body are
/// guaranteed by the container parser to share the same window, but different
/// bodies may have different windows (for example Jupiter/Saturn are
/// ±2000 years while Uranus/Neptune are ±6000 years). This helper returns
/// `Some((start_jd, end_jd))` only when every body in the variant has the same
/// interval; otherwise, or if any cached body is missing, it returns `None`.
pub(crate) fn common_validity<const N: usize>(bodies: &[BodyCache<'_>; N]) -> Option<(f64, f64)> {
    let mut windows = bodies.iter().map(BodyCache::validity);
    let first = windows.next()?;
    if first.0.is_finite() && first.1.is_finite() && windows.all(|window| window == first) {
        Some(first)
    } else {
        None
    }
}

/// Returns an error unless `jd` lies inside the body's validity interval.
pub(crate) fn ensure_in_range(
    body: &BodyCache<'_>,
    body_id: u16,
    jd: f64,
) -> Result<(), EvalError> {
    let (start_jd, end_jd) = body.validity();
    if start_jd <= jd && jd <= end_jd {
        Ok(())
    } else {
        Err(EvalError::OutOfRange {
            body_id,
            start_jd,
            end_jd,
            jd,
        })
    }
}

/// Evaluates the three position components of a body.
pub(crate) fn position(kernel: KernelSet, body: &BodyCache<'_>, t: f64) -> [f64; 3] {
    let mut position = [0.0; 3];
    for section in body.sections() {
        let slot = usize::from(section.slot);
        position[slot] += eval::position_terms_planes(kernel, &section.planes, t, section.alpha);
    }
    position
}

/// Evaluates the three position and velocity components of a body.
pub(crate) fn state(kernel: KernelSet, body: &BodyCache<'_>, t: f64) -> ([f64; 3], [f64; 3]) {
    let mut position = [0.0; 3];
    let mut velocity = [0.0; 3];
    for section in body.sections() {
        let slot = usize::from(section.slot);
        let (p, v) = eval::state_terms_planes(kernel, &section.planes, t, section.alpha);
        position[slot] += p;
        velocity[slot] += v;
    }
    (position, velocity)
}

/// Evaluates [`state`] for four time arguments at once.
pub(crate) fn state4(
    kernel: KernelSet,
    body: &BodyCache<'_>,
    ts: [f64; 4],
) -> [([f64; 3], [f64; 3]); 4] {
    let mut position = [[0.0; 3]; 4];
    let mut velocity = [[0.0; 3]; 4];
    for section in body.sections() {
        let slot = usize::from(section.slot);
        let (p, v) = eval::state_terms4_planes(kernel, &section.planes, ts, section.alpha);
        for lane in 0..4 {
            position[lane][slot] += p[lane];
            velocity[lane][slot] += v[lane];
        }
    }
    core::array::from_fn(|lane| (position[lane], velocity[lane]))
}

pub(crate) const fn coordinate_slot(coordinate: u8) -> Option<usize> {
    match coordinate {
        1 => Some(0),
        2 => Some(1),
        3 => Some(2),
        _ => None,
    }
}

/// Converts a [`JulianDate`] into the VSOP87 time argument.
pub(crate) fn time_argument(time: JulianDate<Tdb>) -> f64 {
    time.julian_millennia()
}

/// Test fixture builder shared by the variant modules.
///
/// The builder writes the same v6 universal linear per-term layout as
/// `xtask vsop87 convert6`: one bank per section with `S = 0` (normally a
/// `ZERO_S` plane), `C = A` (or `ZERO_C` for a zero-cosine section),
/// `phi0 = B`, `phi1 = C`, `time_unit = millennium` and `bank_mode = 2`.
#[cfg(all(test, feature = "std"))]
pub(crate) mod fixture {
    use octant_data::ids::TermSchema;
    use octant_data::{
        ANALYTICAL_BANK_MAGIC, BANK_FLAG_LINEAR, BANK_FLAG_PER_TERM_PHI, BANK_FLAG_ZERO_C,
        BANK_FLAG_ZERO_S, CHUNK_SIZE, ENDIANNESS_MARKER, FORMAT_VERSION_V6,
        HEADER_FLAG_CHUNKED_SHA256, HEADER_LEN, MAGIC, ROOT_DOMAIN, SCHEMA6_BANK_HEADER_LEN,
        SCHEMA6_BANK_VERSION, SECTION_LEN, sha256,
    };

    /// One synthetic section.
    #[derive(Clone)]
    pub(crate) struct SectionSpec {
        pub(crate) body_id: u16,
        pub(crate) coordinate: u8,
        pub(crate) alpha: u8,
        pub(crate) validity: (f64, f64),
        pub(crate) frame: u8,
        pub(crate) coordinate_system: u8,
        pub(crate) units: u16,
        pub(crate) time_scale: u8,
        /// `(phi0, phi1, C)` per term; `S` is always zero.
        pub(crate) terms: Vec<(f64, f64, f64)>,
        /// Omit the zero sine plane and set `BANK_FLAG_ZERO_S` (the
        /// shipped layout). Set to `false` to emit an explicit zero `S` plane.
        pub(crate) zero_sine: bool,
        /// Omit the cosine plane and set `BANK_FLAG_ZERO_C`.
        pub(crate) zero_cosine: bool,
    }

    impl SectionSpec {
        /// Creates a section with VSOP87-appropriate defaults.
        pub(crate) fn new(
            body_id: u16,
            coordinate: u8,
            alpha: u8,
            validity: (f64, f64),
            terms: Vec<(f64, f64, f64)>,
        ) -> Self {
            Self {
                body_id,
                coordinate,
                alpha,
                validity,
                frame: 1,
                coordinate_system: 1,
                units: 1,
                time_scale: 1,
                terms,
                zero_sine: true,
                zero_cosine: false,
            }
        }

        /// Marks the cosine amplitude plane as a logical zero plane (`ZERO_C`).
        pub(crate) fn with_zero_cosine(mut self) -> Self {
            self.zero_cosine = true;
            self
        }
    }

    /// Builds sections `(1, 2, 3)` for every body using `alpha = 0`.
    pub(crate) fn basic_sections(body_ids: &[u16], validity: (f64, f64)) -> Vec<SectionSpec> {
        let mut sections = Vec::with_capacity(body_ids.len() * 3);
        for &body_id in body_ids {
            for coordinate in 1_u8..=3 {
                sections.push(SectionSpec::new(
                    body_id,
                    coordinate,
                    0,
                    validity,
                    vec![(0.0, 0.0, f64::from(coordinate))],
                ));
            }
        }
        sections
    }

    fn chunk_digests_v6(bytes: &[u8], chunk_table_offset: usize) -> Vec<[u8; 32]> {
        let mut digests = Vec::new();
        let mut start = HEADER_LEN;
        while start < chunk_table_offset {
            let end = (start + CHUNK_SIZE).min(chunk_table_offset);
            digests.push(sha256(&bytes[start..end]));
            start = end;
        }
        digests
    }

    fn root_digest_v6(hashed_len: u64, digests: &[[u8; 32]]) -> [u8; 32] {
        let mut data = Vec::new();
        data.extend_from_slice(ROOT_DOMAIN);
        data.extend_from_slice(&(CHUNK_SIZE as u64).to_le_bytes());
        data.extend_from_slice(&hashed_len.to_le_bytes());
        data.extend_from_slice(&(digests.len() as u64).to_le_bytes());
        for digest in digests {
            data.extend_from_slice(digest);
        }
        sha256(&data)
    }

    fn seal_v6(bytes: &mut Vec<u8>, chunk_table_offset: usize) {
        let hashed_len = chunk_table_offset as u64 - HEADER_LEN as u64;
        let digests = chunk_digests_v6(bytes, chunk_table_offset);
        let total_len = (chunk_table_offset + digests.len() * 32).div_ceil(64) * 64;
        bytes.resize(total_len, 0);
        for (index, digest) in digests.iter().enumerate() {
            let base = chunk_table_offset + index * 32;
            bytes[base..base + 32].copy_from_slice(digest);
        }
        let root = root_digest_v6(hashed_len, &digests);
        bytes[56..88].copy_from_slice(&root);
        write_u64(bytes, 24, total_len as u64);
        write_u64(bytes, 120, chunk_table_offset as u64);
        let flags = u32::from_le_bytes(bytes[16..20].try_into().expect("flags"));
        write_u32(bytes, 16, flags | HEADER_FLAG_CHUNKED_SHA256);
    }

    fn write_u16(bytes: &mut [u8], offset: usize, value: u16) {
        bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
    }

    fn write_u32(bytes: &mut [u8], offset: usize, value: u32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn write_u64(bytes: &mut [u8], offset: usize, value: u64) {
        bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn write_f64(bytes: &mut [u8], offset: usize, value: f64) {
        bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn align64(value: usize) -> usize {
        (value + 63) & !63
    }

    /// Appends a 64-aligned `f64` plane and returns the bank-relative offset.
    fn push_f64(out: &mut Vec<u8>, values: &[f64]) -> u64 {
        while out.len() % 64 != 0 {
            out.push(0);
        }
        let offset = out.len();
        for value in values {
            out.extend_from_slice(&value.to_le_bytes());
        }
        offset as u64
    }

    /// Serialises one revision-5 (`OCTBANK5`) linear per-term bank.
    fn bank(terms: &[(f64, f64, f64)], zero_sine: bool, zero_cosine: bool) -> Vec<u8> {
        let mut out = vec![0_u8; SCHEMA6_BANK_HEADER_LEN];
        let mut flags = BANK_FLAG_LINEAR | BANK_FLAG_PER_TERM_PHI;
        let sine = if zero_sine {
            flags |= BANK_FLAG_ZERO_S;
            0
        } else {
            push_f64(&mut out, &vec![0.0; terms.len()])
        };
        let cosine = if zero_cosine {
            flags |= BANK_FLAG_ZERO_C;
            0
        } else {
            push_f64(
                &mut out,
                &terms.iter().map(|term| term.2).collect::<Vec<_>>(),
            )
        };
        let phase0 = push_f64(
            &mut out,
            &terms.iter().map(|term| term.0).collect::<Vec<_>>(),
        );
        let phase1 = push_f64(
            &mut out,
            &terms.iter().map(|term| term.1).collect::<Vec<_>>(),
        );
        while out.len() % 64 != 0 {
            out.push(0);
        }
        let bank_len = out.len() as u64;
        out[..8].copy_from_slice(&ANALYTICAL_BANK_MAGIC);
        write_u64(&mut out, 8, flags);
        write_u64(&mut out, 16, terms.len() as u64);
        write_u64(&mut out, 40, sine);
        write_u64(&mut out, 48, cosine);
        write_u64(&mut out, 64, phase0);
        write_u64(&mut out, 72, phase1);
        write_u64(&mut out, 136, bank_len);
        write_u16(&mut out, 144, SCHEMA6_BANK_VERSION);
        out
    }

    /// Serialises a container from the given sections.
    pub(crate) fn build(
        theory_id: u16,
        frame: u8,
        coordinate_system: u8,
        mut sections: Vec<SectionSpec>,
    ) -> Vec<u8> {
        sections.sort_by_key(|section| (section.body_id, section.coordinate, section.alpha));
        for section in &mut sections {
            section.frame = frame;
            section.coordinate_system = coordinate_system;
        }

        let table_len = SECTION_LEN * sections.len();
        let mut cursor = HEADER_LEN + table_len;
        let mut banks = Vec::with_capacity(sections.len());
        let mut offsets = Vec::with_capacity(sections.len());
        for section in &sections {
            cursor = align64(cursor);
            offsets.push(cursor);
            let payload = bank(&section.terms, section.zero_sine, section.zero_cosine);
            cursor += payload.len();
            banks.push(payload);
        }
        let content_len = align64(cursor);
        let mut bytes = vec![0_u8; content_len];

        bytes[..8].copy_from_slice(&MAGIC);
        write_u16(&mut bytes, 8, FORMAT_VERSION_V6);
        write_u16(&mut bytes, 10, HEADER_LEN as u16);
        write_u32(&mut bytes, 12, ENDIANNESS_MARKER);
        write_u16(&mut bytes, 20, theory_id);
        write_u64(&mut bytes, 24, content_len as u64);
        write_u64(&mut bytes, 32, HEADER_LEN as u64);
        write_u64(&mut bytes, 40, table_len as u64);
        write_u32(&mut bytes, 48, sections.len() as u32);

        for (index, section) in sections.iter().enumerate() {
            let base = HEADER_LEN + index * SECTION_LEN;
            write_u16(&mut bytes, base, section.body_id);
            bytes[base + 2] = 0; // frame_scheme: Octant legacy frame id.
            bytes[base + 3] = section.coordinate_system;
            write_u16(&mut bytes, base + 4, section.units);
            bytes[base + 6] = section.time_scale;
            bytes[base + 7] = 2; // SeriesKind::Sine for a linear bank.
            write_u16(&mut bytes, base + 8, TermSchema::UniversalV6.id());
            bytes[base + 10] = octant_data::ids::BankKind::Analytical.id();
            bytes[base + 11] = section.coordinate;
            write_u32(&mut bytes, base + 12, u32::from(section.frame));
            write_f64(&mut bytes, base + 16, section.validity.0);
            write_f64(&mut bytes, base + 24, section.validity.1);
            write_u64(&mut bytes, base + 32, offsets[index] as u64);
            write_u64(&mut bytes, base + 40, banks[index].len() as u64);
            write_u64(&mut bytes, base + 48, section.terms.len() as u64);
            write_u16(&mut bytes, base + 68, 2); // BankMode::LinearPerTerm.
            bytes[base + 70] = section.alpha;
            bytes[base + 71] = 1; // TimeUnit::Millennium.
        }

        for (index, payload) in banks.iter().enumerate() {
            bytes[offsets[index]..offsets[index] + payload.len()].copy_from_slice(payload);
        }

        seal_v6(&mut bytes, content_len);
        bytes
    }
}
