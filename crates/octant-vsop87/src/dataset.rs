//! Shared dataset engine used by every VSOP87 variant.
//!
//! The engine validates theory-level invariants, checks validity intervals and
//! sums the six `T^alpha` series of every coordinate. Variant modules wrap it
//! with typed `Body` enums and coordinate types.

use octant_core::{JulianDate, Tdb};
use octant_data::ids::{SeriesKind, TermSchema};
use octant_data::{Container, DataError, DataStore, Verify};
use octant_series::KernelSet;

use crate::EvalError;
use crate::eval::{self, TERM_SIZE};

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

/// Parses a container and applies variant-level semantic checks.
pub(crate) fn parse<'a>(bytes: &'a [u8], spec: &TheorySpec) -> Result<Container<'a>, DataError> {
    let container = Container::parse(bytes, Verify::Payload)?;
    validate(&container, spec)?;
    Ok(container)
}

/// Parses a container whose payload checksum has already been verified.
#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
pub(crate) fn parse_verified<'a>(
    bytes: &'a [u8],
    spec: &TheorySpec,
) -> Result<Container<'a>, DataError> {
    let container = Container::parse(bytes, Verify::HeaderOnly)?;
    validate(&container, spec)?;
    Ok(container)
}

/// Parses a container from any [`DataStore`].
pub(crate) fn parse_store<'a, S>(
    store: &'a S,
    spec: &TheorySpec,
) -> Result<Container<'a>, DataError>
where
    S: DataStore + ?Sized,
{
    parse(store.as_bytes(), spec)
}

fn validate(container: &Container<'_>, spec: &TheorySpec) -> Result<(), DataError> {
    let header = container.header();
    if header.theory_id != spec.theory_id {
        return Err(DataError::MissingTheory {
            expected: spec.theory_id,
            found: header.theory_id,
        });
    }

    for section in container.sections() {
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
        if section.kind != SeriesKind::Cosine.id() {
            return Err(DataError::UnsupportedSeriesKind {
                found: section.kind,
            });
        }
        // The evaluator reads `A, B, C` triples. v2 containers can carry other
        // term schemas (multi-argument AoS, SoA banks, linear-phase banks) that
        // a VSOP87 dataset must never use; reject them instead of reading the
        // bytes as if they were v1 records.
        if section.term_schema != TermSchema::V1.id() {
            return Err(DataError::UnsupportedTermSchema {
                found: section.term_schema,
            });
        }
        if usize::from(section.term_size) != TERM_SIZE {
            return Err(DataError::UnsupportedTermSize {
                found: section.term_size,
            });
        }
        if section.alpha > ALPHA_MAX {
            return Err(DataError::InvalidSection);
        }
        if !spec.bodies.contains(&section.body_id) {
            return Err(DataError::UnsupportedBody {
                found: section.body_id,
            });
        }
    }

    for body_id in spec.bodies {
        if !container.has_body(*body_id) {
            return Err(DataError::MissingBody { body_id: *body_id });
        }
    }

    Ok(())
}

/// Returns an error unless `jd` lies inside the body's validity interval.
pub(crate) fn ensure_in_range(
    container: &Container<'_>,
    body_id: u16,
    jd: f64,
) -> Result<(), EvalError> {
    let (start_jd, end_jd) = container
        .body_validity(body_id)
        .unwrap_or((f64::NAN, f64::NAN));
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
///
/// Scans only the body's contiguous section run and accumulates all six
/// `T^alpha` series in one pass.
pub(crate) fn position(
    kernel: KernelSet,
    container: &Container<'_>,
    body_id: u16,
    t: f64,
) -> [f64; 3] {
    let mut position = [0.0; 3];
    for section in container.sections_for_body(body_id) {
        if let Some(slot) = coordinate_slot(section.coordinate) {
            position[slot] += eval::position_terms(kernel, section.terms, t, section.alpha);
        }
    }
    position
}

/// Evaluates the three position and velocity components of a body.
///
/// Scans only the body's contiguous section run and accumulates position and
/// analytical velocity in one pass.
pub(crate) fn state(
    kernel: KernelSet,
    container: &Container<'_>,
    body_id: u16,
    t: f64,
) -> ([f64; 3], [f64; 3]) {
    let mut position = [0.0; 3];
    let mut velocity = [0.0; 3];
    for section in container.sections_for_body(body_id) {
        if let Some(slot) = coordinate_slot(section.coordinate) {
            let (p, v) = eval::state_terms(kernel, section.terms, t, section.alpha);
            position[slot] += p;
            velocity[slot] += v;
        }
    }
    (position, velocity)
}

/// Evaluates [`state`] for four time arguments at once.
///
/// Each lane is summed in the same term order as [`state`], so the result only
/// differs from four separate calls by the last bits of the `sin`/`cos` kernel.
pub(crate) fn state4(
    kernel: KernelSet,
    container: &Container<'_>,
    body_id: u16,
    ts: [f64; 4],
) -> [([f64; 3], [f64; 3]); 4] {
    let mut position = [[0.0; 3]; 4];
    let mut velocity = [[0.0; 3]; 4];
    for section in container.sections_for_body(body_id) {
        if let Some(slot) = coordinate_slot(section.coordinate) {
            let (p, v) = eval::state_terms4(kernel, section.terms, ts, section.alpha);
            for lane in 0..4 {
                position[lane][slot] += p[lane];
                velocity[lane][slot] += v[lane];
            }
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
#[cfg(all(test, feature = "std"))]
pub(crate) mod fixture {
    use octant_data::{
        ENDIANNESS_MARKER, FORMAT_VERSION, HEADER_LEN, MAGIC, SECTION_LEN, TERM_SIZE, sha256,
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
        pub(crate) terms: Vec<(f64, f64, f64)>,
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
            }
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
                    vec![(f64::from(coordinate), 0.0, 0.0)],
                ));
            }
        }
        sections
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
        let terms_start = HEADER_LEN + table_len;
        let terms_len: usize = sections
            .iter()
            .map(|section| section.terms.len() * TERM_SIZE)
            .sum();
        let total_len = terms_start + terms_len;

        let mut bytes = vec![0_u8; total_len];
        bytes[..8].copy_from_slice(&MAGIC);
        write_u16(&mut bytes, 8, FORMAT_VERSION);
        write_u16(&mut bytes, 10, HEADER_LEN as u16);
        write_u32(&mut bytes, 12, ENDIANNESS_MARKER);
        write_u16(&mut bytes, 20, theory_id);
        write_u64(&mut bytes, 24, total_len as u64);
        write_u64(&mut bytes, 32, HEADER_LEN as u64);
        write_u64(&mut bytes, 40, table_len as u64);
        write_u32(&mut bytes, 48, sections.len() as u32);

        let mut cursor = terms_start;
        for (index, section) in sections.iter().enumerate() {
            let base = HEADER_LEN + index * SECTION_LEN;
            write_u16(&mut bytes, base, section.body_id);
            bytes[base + 2] = section.frame;
            bytes[base + 3] = section.coordinate_system;
            write_u16(&mut bytes, base + 4, section.units);
            bytes[base + 6] = section.time_scale;
            bytes[base + 7] = 1;
            write_u16(&mut bytes, base + 8, 1);
            bytes[base + 10] = section.alpha;
            bytes[base + 11] = section.coordinate;
            write_u16(&mut bytes, base + 12, TERM_SIZE as u16);
            write_f64(&mut bytes, base + 16, section.validity.0);
            write_f64(&mut bytes, base + 24, section.validity.1);
            write_u64(&mut bytes, base + 32, cursor as u64);
            write_u64(
                &mut bytes,
                base + 40,
                (section.terms.len() * TERM_SIZE) as u64,
            );
            write_u64(&mut bytes, base + 48, section.terms.len() as u64);
            for (a, b, c) in &section.terms {
                write_f64(&mut bytes, cursor, *a);
                write_f64(&mut bytes, cursor + 8, *b);
                write_f64(&mut bytes, cursor + 16, *c);
                cursor += TERM_SIZE;
            }
        }

        let digest = sha256(&bytes[HEADER_LEN..]);
        bytes[56..88].copy_from_slice(&digest);
        bytes
    }
}
