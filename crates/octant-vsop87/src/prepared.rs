//! Opt-in prepared dataset: every `A`, `B`, `C` term copied into three `f64`
//! columns.
//!
//! The default `Dataset` evaluates straight from the container bytes: each
//! call binary-searches the body's section run, decodes the section records and
//! lets the shared kernel transpose four `(A, B, C)` records per vector. A
//! prepared dataset pays that once:
//!
//! * one `AoS -> SoA` copy of the term payload (`Vec<f64>` per column, one
//!   entry per term, so the columns cost the same 24 bytes per term as the
//!   container's `AoS` records);
//! * a decoded plan per body — validity interval and, per section, the
//!   coordinate, the `T` power and the slice of the columns.
//!
//! Evaluation then reads the three columns in place, which removes the
//! per-call section decode and the per-vector transpose. The default dataset is
//! untouched and stays allocation-free; builds without the `prepared` feature
//! do not compile this module.
//!
//! Everything semantic is preserved: the metadata and validity intervals are
//! the container's, the coordinate and `T^alpha` bookkeeping is the same, and
//! the term order is the file order, so a prepared result matches the borrowed
//! one to the last bits.

use core::ops::Range;

use alloc::vec;
use alloc::vec::Vec;

use octant_data::Container;
use octant_series::{KernelSet, TripleSoa};

use crate::EvalError;
use crate::dataset::coordinate_slot;
use crate::eval::{self, TERM_SIZE};

/// One section of the decoded plan.
#[derive(Clone, Debug)]
struct SectionPlan {
    /// Coordinate index inside the coordinate system (1-based).
    coordinate: u8,
    /// Power of `T` applied to the whole section.
    alpha: u8,
    /// Slice of every column that holds this section's terms.
    terms: Range<usize>,
}

/// All sections of one body, in container order.
#[derive(Clone, Debug)]
struct BodyPlan {
    body_id: u16,
    validity: (f64, f64),
    sections: Vec<SectionPlan>,
}

/// SoA copies of every `A`, `B`, `C` triple, grouped by body.
///
/// The three columns share one index space: section plans name a half-open
/// range, so a prepared dataset owns three allocations plus the plan vectors
/// instead of three allocations per section.
#[derive(Clone, Debug, Default)]
pub(crate) struct Columns {
    a: Vec<f64>,
    b: Vec<f64>,
    c: Vec<f64>,
    bodies: Vec<BodyPlan>,
}

impl Columns {
    /// Copies every term of `container` into the columns.
    pub(crate) fn build(container: &Container<'_>) -> Self {
        let capacity = container
            .sections()
            .map(|section| usize::try_from(section.term_count).unwrap_or(0))
            .sum();
        let mut columns = Self {
            a: Vec::with_capacity(capacity),
            b: Vec::with_capacity(capacity),
            c: Vec::with_capacity(capacity),
            bodies: Vec::new(),
        };

        for section in container.sections() {
            let start = columns.a.len();
            for term in section.terms.chunks_exact(TERM_SIZE) {
                columns.a.push(eval::read_term(term, 0));
                columns.b.push(eval::read_term(term, 8));
                columns.c.push(eval::read_term(term, 16));
            }
            let plan = SectionPlan {
                coordinate: section.coordinate,
                alpha: section.alpha,
                terms: start..columns.a.len(),
            };
            match columns.bodies.last_mut() {
                Some(body) if body.body_id == section.body_id => body.sections.push(plan),
                _ => columns.bodies.push(BodyPlan {
                    body_id: section.body_id,
                    validity: (section.validity_start, section.validity_end),
                    sections: vec![plan],
                }),
            }
        }

        columns
    }

    /// Number of copied terms over every body.
    pub(crate) fn term_count(&self) -> usize {
        self.a.len()
    }

    /// Bytes held by the three columns.
    pub(crate) fn column_bytes(&self) -> usize {
        (self.a.len() + self.b.len() + self.c.len()) * core::mem::size_of::<f64>()
    }

    /// Number of bodies in the plan.
    #[cfg(all(test, feature = "std"))]
    fn body_count(&self) -> usize {
        self.bodies.len()
    }

    /// Returns the plan of `body_id`.
    fn body(&self, body_id: u16) -> Option<&BodyPlan> {
        self.bodies
            .binary_search_by_key(&body_id, |body| body.body_id)
            .ok()
            .map(|index| &self.bodies[index])
    }

    /// Returns the SoA view of one section.
    fn bank(&self, section: &SectionPlan) -> TripleSoa<'_> {
        TripleSoa {
            a: &self.a[section.terms.clone()],
            b: &self.b[section.terms.clone()],
            c: &self.c[section.terms.clone()],
        }
    }

    /// Returns the validity interval of `body_id`.
    pub(crate) fn body_validity(&self, body_id: u16) -> Option<(f64, f64)> {
        self.body(body_id).map(|body| body.validity)
    }

    /// Returns an error unless `jd` lies inside the body's validity interval.
    pub(crate) fn ensure_in_range(&self, body_id: u16, jd: f64) -> Result<(), EvalError> {
        let (start_jd, end_jd) = self.body_validity(body_id).unwrap_or((f64::NAN, f64::NAN));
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
    pub(crate) fn position(&self, kernel: KernelSet, body_id: u16, t: f64) -> [f64; 3] {
        let mut position = [0.0; 3];
        if let Some(body) = self.body(body_id) {
            for section in &body.sections {
                if let Some(slot) = coordinate_slot(section.coordinate) {
                    position[slot] +=
                        eval::position_terms_soa(kernel, &self.bank(section), t, section.alpha);
                }
            }
        }
        position
    }

    /// Evaluates the position and analytical velocity of a body.
    pub(crate) fn state(&self, kernel: KernelSet, body_id: u16, t: f64) -> ([f64; 3], [f64; 3]) {
        let mut position = [0.0; 3];
        let mut velocity = [0.0; 3];
        if let Some(body) = self.body(body_id) {
            for section in &body.sections {
                if let Some(slot) = coordinate_slot(section.coordinate) {
                    let (p, v) =
                        eval::state_terms_soa(kernel, &self.bank(section), t, section.alpha);
                    position[slot] += p;
                    velocity[slot] += v;
                }
            }
        }
        (position, velocity)
    }

    /// Evaluates [`Columns::state`] for four time arguments at once.
    pub(crate) fn state4(
        &self,
        kernel: KernelSet,
        body_id: u16,
        ts: [f64; 4],
    ) -> [([f64; 3], [f64; 3]); 4] {
        let mut position = [[0.0; 3]; 4];
        let mut velocity = [[0.0; 3]; 4];
        if let Some(body) = self.body(body_id) {
            for section in &body.sections {
                if let Some(slot) = coordinate_slot(section.coordinate) {
                    let (p, v) =
                        eval::state_terms4_soa(kernel, &self.bank(section), ts, section.alpha);
                    for lane in 0..4 {
                        position[lane][slot] += p[lane];
                        velocity[lane][slot] += v[lane];
                    }
                }
            }
        }
        core::array::from_fn(|lane| (position[lane], velocity[lane]))
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;
    use crate::dataset::fixture::{self, SectionSpec};

    const VALIDITY: (f64, f64) = (octant_core::JD_J2000 - 30.0, octant_core::JD_J2000 + 30.0);

    /// A deterministic pseudo-random term list (xorshift64*).
    fn terms(count: usize, seed: u64) -> Vec<(f64, f64, f64)> {
        let mut state = seed | 1;
        let mut next = || {
            state ^= state >> 12;
            state ^= state << 25;
            state ^= state >> 27;
            (state.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1_u64 << 52) as f64 * 2.0
                - 1.0
        };
        (0..count)
            .map(|index| {
                (
                    next() * 10f64.powi((index % 4) as i32),
                    next() * 6.3,
                    next() * 1.0e3,
                )
            })
            .collect()
    }

    /// Builds a container with every `T` power for one body.
    fn container_bytes() -> Vec<u8> {
        let mut sections = Vec::new();
        for coordinate in 1_u8..=3 {
            for alpha in 0_u8..=2 {
                sections.push(SectionSpec::new(
                    7,
                    coordinate,
                    alpha,
                    VALIDITY,
                    terms(
                        5 + usize::from(coordinate) * 3 + usize::from(alpha),
                        0x51 + u64::from(coordinate) * 8 + u64::from(alpha),
                    ),
                ));
            }
        }
        fixture::build(1, 1, 1, sections)
    }

    fn dataset(bytes: &[u8]) -> (Container<'_>, Columns, KernelSet) {
        let container =
            Container::parse(bytes, octant_data::Verify::HeaderOnly).expect("fixture container");
        let columns = Columns::build(&container);
        let kernel = KernelSet::default();
        (container, columns, kernel)
    }

    #[test]
    fn prepared_matches_the_borrowed_dataset() {
        let bytes = container_bytes();
        let (container, columns, kernel) = dataset(&bytes);
        assert_eq!(columns.body_count(), 1);
        // coordinate * alpha term counts: (8, 9, 10) (11, 12, 13) (14, 15, 16).
        assert_eq!(columns.term_count(), 108);
        assert_eq!(columns.column_bytes(), columns.term_count() * 3 * 8);
        assert_eq!(
            columns.body_validity(7),
            container.body_validity(7),
            "validity is preserved"
        );

        for step in 0..7 {
            let jd = octant_core::JD_J2000 - 30.0 + f64::from(step) * 10.0;
            let t = (jd - octant_core::JD_J2000) / octant_core::DAYS_PER_JULIAN_MILLENNIUM;

            let borrowed = crate::dataset::position(kernel, &container, 7, t);
            let prepared = columns.position(kernel, 7, t);
            for (got, want) in prepared.iter().zip(borrowed) {
                assert_eq!(got.to_bits(), want.to_bits(), "position at jd={jd}");
            }

            let (borrowed_p, borrowed_v) = crate::dataset::state(kernel, &container, 7, t);
            let (prepared_p, prepared_v) = columns.state(kernel, 7, t);
            for (got, want) in prepared_p.iter().zip(borrowed_p) {
                assert_eq!(got.to_bits(), want.to_bits(), "state position at jd={jd}");
            }
            for (got, want) in prepared_v.iter().zip(borrowed_v) {
                assert_eq!(got.to_bits(), want.to_bits(), "state velocity at jd={jd}");
            }
        }
    }

    #[test]
    fn prepared_four_dates_match_the_borrowed_four_dates() {
        let bytes = container_bytes();
        let (container, columns, kernel) = dataset(&bytes);
        let ts = [0.0, 0.003, -0.004, 0.008];
        let borrowed = crate::dataset::state4(kernel, &container, 7, ts);
        let prepared = columns.state4(kernel, 7, ts);
        for lane in 0..4 {
            for (got, want) in prepared[lane]
                .0
                .iter()
                .zip(borrowed[lane].0)
                .chain(prepared[lane].1.iter().zip(borrowed[lane].1))
            {
                let scale = got.abs().max(want.abs()).max(1.0);
                assert!(
                    (got - want).abs() <= 1e-12 * scale,
                    "lane {lane}: {got} vs {want}"
                );
            }
        }
    }

    #[test]
    fn range_checks_come_from_the_container() {
        let bytes = container_bytes();
        let (_container, columns, _kernel) = dataset(&bytes);
        assert!(columns.ensure_in_range(7, VALIDITY.0).is_ok());
        assert!(columns.ensure_in_range(7, VALIDITY.1).is_ok());
        assert!(matches!(
            columns.ensure_in_range(7, VALIDITY.1 + 1.0),
            Err(EvalError::OutOfRange { body_id: 7, .. })
        ));
        assert!(columns.ensure_in_range(8, 0.0).is_err());
    }
}
