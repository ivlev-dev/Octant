//! Generic numerical v6 ephemeris reader, graph resolver and batch evaluator.

use core::sync::atomic::{AtomicBool, Ordering};

#[cfg(feature = "std")]
use std::vec::Vec;

use octant_core::{AU_KM, Cartesian, JD_J2000, JulianDate, State, Tdb};
#[cfg(feature = "std")]
use octant_data::NumericBank;
use octant_data::ids::{
    BankKind, CoordinateSystem, FRAME_ICRF_EQUATORIAL_J2000, FRAME_SCHEME_OCTANT, NumericEncoding,
    TermSchema, TimeScale, TimeUnit, Units,
};
use octant_data::{Container, DataError, DataStore, SECTION_FLAG_PREFERRED, Verify};

use crate::error::EvalError;
#[cfg(feature = "std")]
use crate::evaluate::eval_cheb_uniform_fixed_4;
#[cfg(feature = "std")]
use crate::evaluate::{EquinoctialFast, FastCheb};
use crate::evaluate::{RawState, et_from_jd, eval_bank, jd_from_et};
use crate::workspace::{MAX_PATH, PathTopology, TopoStep, Workspace};

const SECONDS_PER_DAY: f64 = 86_400.0;
const EDGE_EPSILON_SEC: f64 = 1.0e-3;

/// NAIF target identifier (may be negative for spacecraft).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Target(pub i32);

/// NAIF center identifier (may be negative for spacecraft).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Center(pub i32);

/// Solar System Barycentre (NAIF center `0`).
pub const SSB: Center = Center(0);

impl From<i32> for Target {
    fn from(value: i32) -> Self {
        Self(value)
    }
}

impl From<i32> for Center {
    fn from(value: i32) -> Self {
        Self(value)
    }
}

impl Target {
    /// Creates a target from its integer identifier.
    #[must_use]
    pub const fn new(id: i32) -> Self {
        Self(id)
    }

    /// Returns the raw identifier.
    #[must_use]
    pub const fn id(self) -> i32 {
        self.0
    }
}

impl Center {
    /// Creates a center from its integer identifier.
    #[must_use]
    pub const fn new(id: i32) -> Self {
        Self(id)
    }

    /// Returns the raw identifier.
    #[must_use]
    pub const fn id(self) -> i32 {
        self.0
    }
}

/// Description of one numerical bank in the container.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SegmentInfo {
    /// Zero-based section-table index of the bank.
    pub section_index: usize,
    /// Canonical Octant body identifier from the section record.
    pub body_id: u16,
    /// NAIF target identifier.
    pub target: i32,
    /// NAIF center identifier.
    pub center: i32,
    /// Bank encoding.
    pub encoding: NumericEncoding,
    /// Bank priority (higher wins when several banks cover an epoch).
    pub priority: u32,
    /// Section series identifier (tie-breaker after priority).
    pub series_id: u32,
    /// Number of records in the bank.
    pub records: usize,
    /// First covered Julian date (TDB).
    pub start_jd: f64,
    /// Last covered Julian date (TDB).
    pub end_jd: f64,
    /// Whether the section's preferred flag is set.
    pub preferred: bool,
}

/// One bank of a resolved graph path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PathStep {
    /// Bank target identifier.
    pub target: i32,
    /// Bank center identifier.
    pub center: i32,
    /// True when the path traverses the bank in the reverse direction
    /// (`center - target` instead of `target - center`).
    pub reversed: bool,
    /// Zero-based section index of the chosen bank.
    pub section_index: usize,
    /// Priority of the chosen bank.
    pub priority: u32,
    /// Series identifier of the chosen bank.
    pub series_id: u32,
}

/// Summary of one stored `(target, center)` edge used by [`Ephemeris::paths`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PathEdge {
    /// Bank target identifier.
    pub target: i32,
    /// Bank center identifier.
    pub center: i32,
    /// Earliest covered Julian date (TDB) across the pair's banks.
    pub start_jd: f64,
    /// Latest covered Julian date (TDB) across the pair's banks.
    pub end_jd: f64,
    /// Number of banks for this pair.
    pub banks: usize,
}

/// Iterator over numerical banks in section order.
#[derive(Clone, Copy, Debug)]
pub struct Segments<'a> {
    sections: octant_data::Sections<'a>,
    index: usize,
}

impl<'a> Iterator for Segments<'a> {
    type Item = SegmentInfo;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let index = self.index;
            let section = self.sections.next()?;
            self.index += 1;
            if section.bank_kind != BankKind::Numerical.id() {
                continue;
            }
            let bank = section.numeric_bank()?;
            let encoding = section.numeric_encoding()?;
            return Some(SegmentInfo {
                section_index: index,
                body_id: section.body_id,
                target: bank.target(),
                center: bank.center(),
                encoding,
                priority: bank.priority(),
                series_id: section.series_id,
                records: bank.record_count(),
                start_jd: section.validity_start,
                end_jd: section.validity_end,
                preferred: section.flags & SECTION_FLAG_PREFERRED != 0,
            });
        }
    }
}

#[cfg(feature = "std")]
#[derive(Clone, Copy, Debug)]
struct BankMeta<'a> {
    target: i32,
    center: i32,
    priority: u32,
    series_id: u32,
    preferred: bool,
    start_jd: f64,
    end_jd: f64,
    start_et: f64,
    end_et: f64,
    section_index: u32,
    bank: NumericBank<'a>,
    fast: Option<FastCheb<'a>>,
    elements: Option<EquinoctialFast>,
}

/// One distinct `(target, center)` edge of the bank graph.
#[cfg(feature = "std")]
#[derive(Clone, Copy, Debug)]
struct Edge {
    target: i32,
    center: i32,
    bank_start: u32,
    bank_len: u32,
}

/// One step of a precomputed shortest path.
#[cfg(feature = "std")]
#[derive(Clone, Copy, Debug)]
struct PreStep {
    edge: u32,
    reversed: bool,
}

/// Precomputed shortest path for one ordered `(target, center)` pair.
#[cfg(feature = "std")]
#[derive(Clone, Copy, Debug)]
struct PathEntry {
    target: i32,
    center: i32,
    start: u32,
    len: u16,
}

/// A validated, borrowed numerical v6 container.
///
/// The reader accepts `format_version = 6` containers whose sections are all
/// numerical (`bank_kind = 2`), use XYZ coordinates in km and TDB seconds past
/// J2000, and are expressed in the canonical ICRF/J2000 equatorial frame
/// (`frame_scheme = 0`, `frame_id = 5`). Analytical sections and any other
/// frame are rejected at construction.
///
/// Evaluation is zero-copy: states are computed directly from the borrowed
/// bytes (a slice, [`DataStore`] or memory map) without allocation. A
/// [`Workspace`] can be supplied to cache the last tabular bracket and graph
/// topology across calls; the default methods use a small stack workspace.
pub struct Ephemeris<'a> {
    container: Container<'a>,
    verified: AtomicBool,
    #[cfg(feature = "std")]
    banks: Vec<BankMeta<'a>>,
    #[cfg(feature = "std")]
    edges: Vec<Edge>,
    #[cfg(feature = "std")]
    paths: Vec<PathEntry>,
    #[cfg(feature = "std")]
    path_steps: Vec<PreStep>,
}

impl core::fmt::Debug for Ephemeris<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Ephemeris")
            .field("sections", &self.container.section_count())
            .field("payload_verified", &self.payload_verified())
            .finish()
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Step {
    bank_target: i32,
    bank_center: i32,
    section_index: u32,
    reversed: bool,
}

#[derive(Clone, Copy, Debug)]
struct PathResult {
    len: usize,
    steps: [Step; MAX_PATH],
}

impl Default for PathResult {
    fn default() -> Self {
        Self {
            len: 0,
            steps: [Step::default(); MAX_PATH],
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Node {
    id: i32,
    parent: usize,
    step: TopoStep,
    from_parent_section: u32,
    reversed: bool,
}

impl<'a> Ephemeris<'a> {
    /// Parses and validates a container, verifying the payload SHA-256.
    ///
    /// # Errors
    ///
    /// Returns [`EvalError::Container`] for structural/checksum errors and
    /// [`EvalError::UnsupportedFrame`] when a section is not in the canonical
    /// ICRF/J2000 equatorial frame.
    pub fn from_bytes(bytes: &'a [u8]) -> Result<Self, EvalError> {
        Self::from_bytes_with_verify(bytes, Verify::Payload)
    }

    /// Parses and validates a container with an explicit [`Verify`] mode.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::from_bytes`].
    pub fn from_bytes_with_verify(bytes: &'a [u8], verify: Verify) -> Result<Self, EvalError> {
        let container = Container::parse(bytes, verify)?;
        Self::build(container, verify == Verify::Payload)
    }

    /// Parses a container from any [`DataStore`], verifying the payload.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::from_bytes`].
    pub fn from_store<S>(store: &'a S) -> Result<Self, EvalError>
    where
        S: DataStore + ?Sized,
    {
        Self::from_bytes(store.as_bytes())
    }

    /// Parses a container from a [`DataStore`] with an explicit verification
    /// mode.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::from_bytes`].
    pub fn from_store_with_verify<S>(store: &'a S, verify: Verify) -> Result<Self, EvalError>
    where
        S: DataStore + ?Sized,
    {
        Self::from_bytes_with_verify(store.as_bytes(), verify)
    }

    /// Parses bytes whose payload digest was already verified by a loader.
    ///
    /// Structural validation and frame checks still run; the handle reports
    /// [`Ephemeris::payload_verified`] as `true`.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::from_bytes`].
    pub fn from_verified_bytes(bytes: &'a [u8]) -> Result<Self, EvalError> {
        let container = Container::parse(bytes, Verify::HeaderOnly)?;
        Self::build(container, true)
    }

    /// Builds an ephemeris from an already parsed container.
    ///
    /// Used by the file loader so a file opened in [`Verify::Payload`] mode
    /// validates the container once instead of parsing it again after the
    /// checksum pass.
    #[cfg(feature = "std")]
    pub(crate) fn from_container(
        container: Container<'a>,
        verified: bool,
    ) -> Result<Self, EvalError> {
        Self::build(container, verified)
    }

    fn build(container: Container<'a>, verified: bool) -> Result<Self, EvalError> {
        #[cfg(feature = "std")]
        let mut banks = Vec::with_capacity(container.section_count());
        for (index, section) in container.sections().enumerate() {
            if section.term_schema != TermSchema::UniversalV6.id() {
                return Err(DataError::UnsupportedTermSchema {
                    found: section.term_schema,
                }
                .into());
            }
            if section.bank_kind != BankKind::Numerical.id() {
                return Err(DataError::UnsupportedBankKind {
                    found: section.bank_kind,
                }
                .into());
            }
            if section.frame_scheme != FRAME_SCHEME_OCTANT
                || section.frame_id != i32::from(FRAME_ICRF_EQUATORIAL_J2000)
            {
                return Err(EvalError::UnsupportedFrame {
                    frame_scheme: section.frame_scheme,
                    frame_id: section.frame_id,
                });
            }
            if section.coordinate_system != CoordinateSystem::Xyz.id() {
                return Err(DataError::UnsupportedCoordinateSystem {
                    found: section.coordinate_system,
                }
                .into());
            }
            if section.units != Units::KmRad.id() {
                return Err(DataError::UnsupportedUnits {
                    found: section.units,
                }
                .into());
            }
            if section.time_scale != TimeScale::Tdb.id() {
                return Err(DataError::UnsupportedTimeScale {
                    found: section.time_scale,
                }
                .into());
            }
            if section.time_unit() != Some(TimeUnit::TdbSecond) {
                return Err(DataError::BadTimeUnit {
                    found: section.time_unit_id(),
                }
                .into());
            }
            if section.coordinate != 1 || section.alpha != 0 {
                return Err(DataError::BadCoordinate {
                    found: section.coordinate,
                }
                .into());
            }
            let bank = section.try_numeric_bank()?;
            let encoding = section.numeric_encoding().ok_or(DataError::BadBankMode {
                found: section.bank_mode_id() as u8,
            })?;
            if bank.encoding() != encoding {
                return Err(DataError::BadBankMode {
                    found: section.bank_mode_id() as u8,
                }
                .into());
            }
            #[cfg(feature = "std")]
            banks.push(BankMeta {
                target: bank.target(),
                center: bank.center(),
                priority: bank.priority(),
                series_id: section.series_id,
                preferred: section.flags & SECTION_FLAG_PREFERRED != 0,
                start_jd: section.validity_start,
                end_jd: section.validity_end,
                start_et: et_from_jd(section.validity_start),
                end_et: et_from_jd(section.validity_end),
                section_index: index as u32,
                fast: FastCheb::from_bank(&bank),
                elements: EquinoctialFast::from_bank(&bank),
                bank,
            });
            let _ = (index, encoding);
        }
        #[cfg(feature = "std")]
        banks.sort_unstable_by_key(|meta| (meta.target, meta.center));
        #[cfg(feature = "std")]
        let (edges, paths, path_steps) = Self::build_graph(&banks);
        Ok(Self {
            container,
            verified: AtomicBool::new(verified),
            #[cfg(feature = "std")]
            banks,
            #[cfg(feature = "std")]
            edges,
            #[cfg(feature = "std")]
            paths,
            #[cfg(feature = "std")]
            path_steps,
        })
    }

    #[cfg(feature = "std")]
    fn build_graph(banks: &[BankMeta<'a>]) -> (Vec<Edge>, Vec<PathEntry>, Vec<PreStep>) {
        let mut edges: Vec<Edge> = Vec::with_capacity(banks.len());
        let mut index = 0_usize;
        while index < banks.len() {
            let meta = &banks[index];
            let start = index;
            while index < banks.len()
                && banks[index].target == meta.target
                && banks[index].center == meta.center
            {
                index += 1;
            }
            edges.push(Edge {
                target: meta.target,
                center: meta.center,
                bank_start: start as u32,
                bank_len: (index - start) as u32,
            });
        }
        let mut nodes: Vec<i32> = Vec::with_capacity(edges.len() * 2);
        for edge in &edges {
            nodes.push(edge.target);
            nodes.push(edge.center);
        }
        nodes.sort_unstable();
        nodes.dedup();
        let mut paths: Vec<PathEntry> = Vec::new();
        let mut path_steps: Vec<PreStep> = Vec::new();
        // Precompute all-pairs shortest paths for small graphs. Containers
        // with hundreds of bodies keep the direct-edge fast path instead.
        if nodes.len() <= 64 && !edges.is_empty() {
            let n_nodes = nodes.len();
            let pair_capacity = n_nodes.saturating_mul(n_nodes.saturating_sub(1));
            paths.reserve(pair_capacity);
            path_steps.reserve(pair_capacity.saturating_mul(2).min(65_536));
            let mut overflow = false;
            'outer: for start in 0..n_nodes {
                let mut prev_node = [usize::MAX; 64];
                let mut prev_edge = [0_u32; 64];
                let mut prev_rev = [false; 64];
                let mut queue = [0_usize; 64];
                let mut head = 0_usize;
                let mut tail = 1_usize;
                queue[0] = start;
                prev_node[start] = start;
                while head < tail {
                    let current = queue[head];
                    head += 1;
                    let current_id = nodes[current];
                    for (edge_index, edge) in edges.iter().enumerate() {
                        let (neighbor, reversed) = if edge.target == current_id {
                            (edge.center, false)
                        } else if edge.center == current_id {
                            (edge.target, true)
                        } else {
                            continue;
                        };
                        let Ok(neighbor_index) = nodes.binary_search(&neighbor) else {
                            continue;
                        };
                        if prev_node[neighbor_index] != usize::MAX {
                            continue;
                        }
                        prev_node[neighbor_index] = current;
                        prev_edge[neighbor_index] = edge_index as u32;
                        prev_rev[neighbor_index] = reversed;
                        queue[tail] = neighbor_index;
                        tail += 1;
                    }
                }
                let mut reversed_steps: [(u32, bool); 64] = [(0, false); 64];
                for target in 0..n_nodes {
                    if target == start || prev_node[target] == usize::MAX {
                        continue;
                    }
                    let mut len = 0_usize;
                    let mut cursor = target;
                    while cursor != start {
                        reversed_steps[len] = (prev_edge[cursor], prev_rev[cursor]);
                        len += 1;
                        cursor = prev_node[cursor];
                    }
                    if path_steps.len() + len > 65_536 {
                        overflow = true;
                        break 'outer;
                    }
                    let step_start = path_steps.len();
                    for slot in (0..len).rev() {
                        path_steps.push(PreStep {
                            edge: reversed_steps[slot].0,
                            reversed: reversed_steps[slot].1,
                        });
                    }
                    paths.push(PathEntry {
                        target: nodes[start],
                        center: nodes[target],
                        start: step_start as u32,
                        len: len as u16,
                    });
                }
            }
            if overflow {
                paths.clear();
                path_steps.clear();
            } else {
                paths.sort_unstable_by_key(|entry| (entry.target, entry.center));
                // Old resolution checks the direct `(target, center)` edge
                // before any reversed or multi-hop route; keep that priority.
                for (edge_index, edge) in edges.iter().enumerate() {
                    if let Ok(index) = paths
                        .binary_search_by_key(&(edge.target, edge.center), |entry| {
                            (entry.target, entry.center)
                        })
                    {
                        if let Some(entry) = paths.get(index) {
                            if entry.len == 1 {
                                if let Some(step) = path_steps.get_mut(entry.start as usize) {
                                    step.edge = edge_index as u32;
                                    step.reversed = false;
                                }
                            }
                        }
                    }
                }
            }
        }
        (edges, paths, path_steps)
    }

    #[cfg(feature = "std")]
    fn find_edge_index(&self, target: i32, center: i32) -> Option<usize> {
        self.edges
            .binary_search_by_key(&(target, center), |edge| (edge.target, edge.center))
            .ok()
    }

    #[cfg(feature = "std")]
    fn find_edge(&self, target: i32, center: i32) -> Option<&Edge> {
        self.find_edge_index(target, center)
            .and_then(|index| self.edges.get(index))
    }

    #[cfg(feature = "std")]
    fn lookup_path_steps(&self, target: i32, center: i32) -> Option<&[PreStep]> {
        let index = self
            .paths
            .binary_search_by_key(&(target, center), |entry| (entry.target, entry.center))
            .ok()?;
        let entry = self.paths.get(index)?;
        let start = entry.start as usize;
        let end = start.checked_add(usize::from(entry.len))?;
        self.path_steps.get(start..end)
    }

    #[cfg(feature = "std")]
    fn select_bank_index_in_edge(&self, edge: &Edge, et: f64) -> Option<usize> {
        let start = edge.bank_start as usize;
        let end = start + edge.bank_len as usize;
        if edge.bank_len == 1 {
            let meta = self.banks.get(start)?;
            if et >= meta.start_et - EDGE_EPSILON_SEC && et <= meta.end_et + EDGE_EPSILON_SEC {
                Some(start)
            } else {
                None
            }
        } else {
            let mut best: Option<(u8, u32, u32, u32, usize)> = None;
            for index in start..end {
                let Some(meta) = self.banks.get(index) else {
                    break;
                };
                if et < meta.start_et - EDGE_EPSILON_SEC || et > meta.end_et + EDGE_EPSILON_SEC {
                    continue;
                }
                let score = (
                    u8::from(meta.preferred),
                    meta.priority,
                    meta.series_id,
                    meta.section_index,
                    index,
                );
                if best.is_none_or(|current| score > current) {
                    best = Some(score);
                }
            }
            best.map(|entry| entry.4)
        }
    }

    /// Returns the generic validated container view.
    #[must_use]
    pub const fn container(&self) -> &Container<'a> {
        &self.container
    }

    /// Returns whether the payload SHA-256 has been verified for this handle.
    #[must_use]
    pub fn payload_verified(&self) -> bool {
        self.verified.load(Ordering::Relaxed)
    }

    /// Verifies the payload SHA-256 once and caches the result on success.
    ///
    /// # Errors
    ///
    /// Returns [`DataError::ChecksumMismatch`] if the digest does not match.
    pub fn verify_payload(&self) -> Result<(), DataError> {
        if self.payload_verified() {
            return Ok(());
        }
        self.container.verify_payload()?;
        self.verified.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// Iterates over numerical banks in section order.
    #[must_use]
    pub fn segments(&self) -> Segments<'a> {
        Segments {
            sections: self.container.sections(),
            index: 0,
        }
    }

    /// Number of numerical banks.
    #[must_use]
    pub fn segment_count(&self) -> usize {
        self.segments().count()
    }

    /// Returns the coverage hull of all banks as `(start_jd, end_jd)`.
    #[must_use]
    pub fn validity(&self) -> Option<(f64, f64)> {
        let mut hull: Option<(f64, f64)> = None;
        for segment in self.segments() {
            hull = Some(match hull {
                None => (segment.start_jd, segment.end_jd),
                Some((start, end)) => (start.min(segment.start_jd), end.max(segment.end_jd)),
            });
        }
        hull
    }

    /// Returns the coverage hull of all banks for one `(target, center)` pair.
    #[must_use]
    pub fn coverage(&self, target: Target, center: Center) -> Option<(f64, f64)> {
        let mut hull: Option<(f64, f64)> = None;
        for segment in self.segments() {
            if segment.target == target.0 && segment.center == center.0 {
                hull = Some(match hull {
                    None => (segment.start_jd, segment.end_jd),
                    Some((start, end)) => (start.min(segment.start_jd), end.max(segment.end_jd)),
                });
            }
        }
        hull
    }

    #[cfg(feature = "std")]
    fn pair_range(&self, target: i32, center: i32) -> core::ops::Range<usize> {
        let key = (target, center);
        let start = self
            .banks
            .partition_point(|meta| (meta.target, meta.center) < key);
        let end = self
            .banks
            .partition_point(|meta| (meta.target, meta.center) <= key);
        start..end
    }

    #[cfg(feature = "std")]
    fn select_bank_meta(&self, target: i32, center: i32, et: f64) -> Option<BankMeta<'a>> {
        let edge = self.find_edge(target, center)?;
        let index = self.select_bank_index_in_edge(edge, et)?;
        self.banks.get(index).copied()
    }

    #[cfg(feature = "std")]
    fn eval_meta_fast(
        &self,
        meta: &BankMeta<'a>,
        et: f64,
        workspace: &mut Workspace,
    ) -> Option<RawState> {
        if let Some(fast) = &meta.fast {
            return fast.eval(et).ok();
        }
        #[cfg(any(feature = "std", feature = "libm"))]
        if let Some(elements) = &meta.elements {
            return elements.eval(et).ok();
        }
        eval_bank(&meta.bank, et, workspace).ok()
    }

    #[cfg(feature = "std")]
    fn try_eval_fast_path(
        &self,
        target: i32,
        center: i32,
        et: f64,
        workspace: &mut Workspace,
    ) -> Option<RawState> {
        let ephemeris = self as *const Self as usize;
        if let Some(cache) = workspace.fast_path {
            if cache.ephemeris == ephemeris
                && cache.target == target
                && cache.center == center
                && cache.len > 0
            {
                let mut total = RawState::ZERO;
                for slot in 0..usize::from(cache.len) {
                    let edge = self.edges.get(cache.edges[slot] as usize)?;
                    let index = self.select_bank_index_in_edge(edge, et)?;
                    let meta = self.banks.get(index)?;
                    let state = self.eval_meta_fast(meta, et, workspace)?;
                    total = if cache.reversed & (1 << slot) != 0 {
                        total.sub(state)
                    } else {
                        total.add(state)
                    };
                }
                return Some(total);
            }
        }
        let mut direct = [PreStep {
            edge: 0,
            reversed: false,
        }; 1];
        let steps: &[PreStep] = if let Some(steps) = self.lookup_path_steps(target, center) {
            steps
        } else if let Some(edge) = self.find_edge_index(target, center) {
            direct[0] = PreStep {
                edge: edge as u32,
                reversed: false,
            };
            &direct[..1]
        } else if let Some(edge) = self.find_edge_index(center, target) {
            direct[0] = PreStep {
                edge: edge as u32,
                reversed: true,
            };
            &direct[..1]
        } else {
            return None;
        };
        if !steps.is_empty() && steps.len() <= crate::workspace::MAX_FAST_PATH {
            let mut cache = crate::workspace::FastPathCache {
                ephemeris,
                target,
                center,
                len: steps.len() as u8,
                ..crate::workspace::FastPathCache::default()
            };
            for (slot, step) in steps.iter().enumerate() {
                cache.edges[slot] = step.edge;
                if step.reversed {
                    cache.reversed |= 1 << slot;
                }
            }
            workspace.fast_path = Some(cache);
        }
        let mut total = RawState::ZERO;
        for step in steps {
            let edge = self.edges.get(step.edge as usize)?;
            let index = self.select_bank_index_in_edge(edge, et)?;
            let meta = self.banks.get(index)?;
            let state = self.eval_meta_fast(meta, et, workspace)?;
            total = if step.reversed {
                total.sub(state)
            } else {
                total.add(state)
            };
        }
        Some(total)
    }

    #[cfg(feature = "std")]
    fn check_path_fast(&self, target: i32, center: i32, et: f64) -> Option<bool> {
        if let Some(steps) = self.lookup_path_steps(target, center) {
            for step in steps {
                let edge = self.edges.get(step.edge as usize)?;
                if self.select_bank_index_in_edge(edge, et).is_none() {
                    return Some(false);
                }
            }
            return Some(true);
        }
        if let Some(edge) = self
            .find_edge(target, center)
            .or_else(|| self.find_edge(center, target))
        {
            return Some(self.select_bank_index_in_edge(edge, et).is_some());
        }
        None
    }

    fn select_bank(
        &self,
        target: i32,
        center: i32,
        et: f64,
        #[cfg(feature = "std")] _unused: (),
    ) -> Option<usize> {
        #[cfg(feature = "std")]
        {
            self.select_bank_meta(target, center, et)
                .map(|meta| meta.section_index as usize)
        }
        #[cfg(not(feature = "std"))]
        {
            let mut best: Option<(u8, u32, u32, usize)> = None;
            for (index, section) in self.container.sections().enumerate() {
                if section.bank_kind != BankKind::Numerical.id()
                    || section.target != target
                    || section.center != center
                {
                    continue;
                }
                let Some(bank) = section.numeric_bank() else {
                    continue;
                };
                if !Self::bank_covers(&section, et) {
                    continue;
                }
                let score = (
                    u8::from(section.flags & SECTION_FLAG_PREFERRED != 0),
                    bank.priority(),
                    section.series_id,
                    index,
                );
                if best.is_none_or(|current| score > current) {
                    best = Some(score);
                }
            }
            best.map(|entry| entry.3)
        }
    }

    #[cfg(not(feature = "std"))]
    fn bank_covers(section: &octant_data::Section<'_>, et: f64) -> bool {
        let start = et_from_jd(section.validity_start);
        let end = et_from_jd(section.validity_end);
        et >= start - EDGE_EPSILON_SEC && et <= end + EDGE_EPSILON_SEC
    }

    fn pair_banks(&self, target: i32, center: i32) -> usize {
        #[cfg(feature = "std")]
        {
            self.pair_range(target, center).len()
        }
        #[cfg(not(feature = "std"))]
        {
            self.container
                .sections()
                .filter(|section| {
                    section.bank_kind == BankKind::Numerical.id()
                        && section.target == target
                        && section.center == center
                })
                .count()
        }
    }

    fn incident_pairs(&self, node: i32, mut visit: impl FnMut(i32, i32, i32, bool)) {
        #[cfg(feature = "std")]
        {
            for meta in &self.banks {
                if meta.target == node && meta.center != node {
                    visit(meta.target, meta.center, meta.center, false);
                } else if meta.center == node && meta.target != node {
                    visit(meta.target, meta.center, meta.target, true);
                }
            }
        }
        #[cfg(not(feature = "std"))]
        {
            for section in self.container.sections() {
                if section.bank_kind != BankKind::Numerical.id() {
                    continue;
                }
                if section.target == node && section.center != node {
                    visit(section.target, section.center, section.center, false);
                } else if section.center == node && section.target != node {
                    visit(section.target, section.center, section.target, true);
                }
            }
        }
    }

    fn pair_coverage(&self, target: i32, center: i32) -> Option<(f64, f64)> {
        self.coverage(Target(target), Center(center))
    }

    fn topology_from_path(path: &PathResult, target: i32, center: i32) -> PathTopology {
        let mut topology = PathTopology {
            target,
            center,
            len: path.len,
            ..PathTopology::default()
        };
        for index in 0..path.len {
            topology.steps[index] = TopoStep {
                bank_target: path.steps[index].bank_target,
                bank_center: path.steps[index].bank_center,
                reversed: path.steps[index].reversed,
            };
        }
        topology
    }

    fn try_cached_topology(
        &self,
        topology: &PathTopology,
        target: i32,
        center: i32,
        et: f64,
    ) -> Option<PathResult> {
        if topology.target != target || topology.center != center {
            return None;
        }
        let mut result = PathResult::default();
        for index in 0..topology.len {
            let step = topology.steps[index];
            let section_index = self.select_bank(
                step.bank_target,
                step.bank_center,
                et,
                #[cfg(feature = "std")]
                (),
            )?;
            result.steps[index] = Step {
                bank_target: step.bank_target,
                bank_center: step.bank_center,
                section_index: section_index as u32,
                reversed: step.reversed,
            };
        }
        result.len = topology.len;
        Some(result)
    }

    fn resolve_path_uncovered(&self, target: i32, center: i32) -> Option<(i32, i32)> {
        // Breadth-first search ignoring epoch coverage to distinguish a missing
        // edge (MissingSegment) from an out-of-range edge (OutOfRange).
        if target == center {
            return None;
        }
        let mut queue = [Node {
            id: 0,
            parent: 0,
            step: TopoStep::default(),
            from_parent_section: 0,
            reversed: false,
        }; MAX_PATH];
        let mut count = 1_usize;
        queue[0].id = target;
        let mut head = 0_usize;
        let mut missing_pair: Option<(i32, i32)> = None;
        while head < count {
            let current = queue[head].id;
            head += 1;
            // Gather all pairs incident to `current`.
            let mut found_path = None;
            self.incident_pairs(current, |bank_target, bank_center, neighbor, reversed| {
                if found_path.is_some() || queue[..count].iter().any(|node| node.id == neighbor) {
                    return;
                }
                if neighbor == center {
                    found_path = Some((bank_target, bank_center));
                    return;
                }
                if count < MAX_PATH {
                    queue[count] = Node {
                        id: neighbor,
                        parent: head - 1,
                        step: TopoStep {
                            bank_target,
                            bank_center,
                            reversed,
                        },
                        from_parent_section: 0,
                        reversed,
                    };
                    count += 1;
                }
            });
            if let Some(pair) = found_path {
                return Some(pair);
            }
            let _ = missing_pair;
            if missing_pair.is_none() {
                missing_pair = Some((current, current));
            }
        }
        None
    }

    fn resolve_path_et(
        &self,
        target: i32,
        center: i32,
        et: f64,
        workspace: &mut Workspace,
    ) -> Result<PathResult, EvalError> {
        if target == center {
            return Ok(PathResult::default());
        }
        // Fast path: direct bank in either orientation.
        if let Some(section_index) = self.select_bank(
            target,
            center,
            et,
            #[cfg(feature = "std")]
            (),
        ) {
            let mut result = PathResult::default();
            result.len = 1;
            result.steps[0] = Step {
                bank_target: target,
                bank_center: center,
                section_index: section_index as u32,
                reversed: false,
            };
            workspace.path = Some(Self::topology_from_path(&result, target, center));
            return Ok(result);
        }
        if let Some(section_index) = self.select_bank(
            center,
            target,
            et,
            #[cfg(feature = "std")]
            (),
        ) {
            let mut result = PathResult::default();
            result.len = 1;
            result.steps[0] = Step {
                bank_target: center,
                bank_center: target,
                section_index: section_index as u32,
                reversed: true,
            };
            workspace.path = Some(Self::topology_from_path(&result, target, center));
            return Ok(result);
        }
        if let Some(cached) = workspace.path {
            if let Some(result) = self.try_cached_topology(&cached, target, center, et) {
                return Ok(result);
            }
        }
        // Breadth-first search over covered edges.
        let mut queue = [Node {
            id: 0,
            parent: 0,
            step: TopoStep::default(),
            from_parent_section: 0,
            reversed: false,
        }; MAX_PATH];
        let mut count = 1_usize;
        queue[0].id = target;
        let mut head = 0_usize;
        let mut found_end: Option<usize> = None;
        let mut out_of_range_pair: Option<(i32, i32)> = None;
        while head < count && found_end.is_none() {
            let current = queue[head].id;
            // Iterate incident pairs.
            let mut seen: [(i32, i32); 128] = [(0, 0); 128];
            let mut seen_count = 0_usize;
            let mut stop = false;
            self.incident_pairs(current, |bank_target, bank_center, neighbor, reversed| {
                if stop || found_end.is_some() {
                    return;
                }
                if seen[..seen_count].contains(&(bank_target, bank_center)) {
                    return;
                }
                if seen_count < seen.len() {
                    seen[seen_count] = (bank_target, bank_center);
                    seen_count += 1;
                }
                if queue[..count].iter().any(|node| node.id == neighbor) {
                    return;
                }
                let Some(section_index) = self.select_bank(
                    bank_target,
                    bank_center,
                    et,
                    #[cfg(feature = "std")]
                    (),
                ) else {
                    if out_of_range_pair.is_none() && self.pair_banks(bank_target, bank_center) > 0
                    {
                        out_of_range_pair = Some((bank_target, bank_center));
                    }
                    return;
                };
                if neighbor == center {
                    if count < MAX_PATH {
                        queue[count] = Node {
                            id: neighbor,
                            parent: head,
                            step: TopoStep {
                                bank_target,
                                bank_center,
                                reversed,
                            },
                            from_parent_section: section_index as u32,
                            reversed,
                        };
                        found_end = Some(count);
                        count += 1;
                    }
                    stop = true;
                    return;
                }
                if count < MAX_PATH {
                    queue[count] = Node {
                        id: neighbor,
                        parent: head,
                        step: TopoStep {
                            bank_target,
                            bank_center,
                            reversed,
                        },
                        from_parent_section: section_index as u32,
                        reversed,
                    };
                    count += 1;
                }
            });
            head += 1;
        }
        let Some(end_index) = found_end else {
            if let Some((bank_target, bank_center)) = out_of_range_pair {
                let (start_jd, end_jd) = self
                    .pair_coverage(bank_target, bank_center)
                    .unwrap_or((f64::NAN, f64::NAN));
                return Err(EvalError::OutOfRange {
                    target: bank_target,
                    center: bank_center,
                    start_jd,
                    end_jd,
                    jd: jd_from_et(et),
                });
            }
            if let Some((bank_target, bank_center)) = self.resolve_path_uncovered(target, center) {
                let (start_jd, end_jd) = self
                    .pair_coverage(bank_target, bank_center)
                    .unwrap_or((f64::NAN, f64::NAN));
                return Err(EvalError::OutOfRange {
                    target: bank_target,
                    center: bank_center,
                    start_jd,
                    end_jd,
                    jd: jd_from_et(et),
                });
            }
            return Err(EvalError::MissingSegment { target, center });
        };
        // Reconstruct path from parent chain.
        let mut reversed_steps = [Step::default(); MAX_PATH];
        let mut len = 0_usize;
        let mut cursor = end_index;
        while cursor != 0 {
            let node = queue[cursor];
            reversed_steps[len] = Step {
                bank_target: node.step.bank_target,
                bank_center: node.step.bank_center,
                section_index: node.from_parent_section,
                reversed: node.reversed,
            };
            len += 1;
            cursor = node.parent;
        }
        let mut result = PathResult::default();
        for index in 0..len {
            result.steps[index] = reversed_steps[len - 1 - index];
        }
        result.len = len;
        workspace.path = Some(Self::topology_from_path(&result, target, center));
        Ok(result)
    }

    fn eval_section_index(
        &self,
        section_index: usize,
        et: f64,
        workspace: &mut Workspace,
    ) -> Result<RawState, EvalError> {
        let section = self
            .container
            .section(section_index)
            .ok_or(EvalError::InvalidRecord)?;
        let bank = section.numeric_bank().ok_or(EvalError::InvalidRecord)?;
        eval_bank(&bank, et, workspace).map_err(|error| match error {
            EvalError::OutOfRange { target, center, .. } => EvalError::OutOfRange {
                target,
                center,
                start_jd: section.validity_start,
                end_jd: section.validity_end,
                jd: jd_from_et(et),
            },
            other => other,
        })
    }

    #[cfg(feature = "std")]
    fn eval_meta(
        &self,
        meta: BankMeta<'a>,
        et: f64,
        workspace: &mut Workspace,
    ) -> Result<RawState, EvalError> {
        eval_bank(&meta.bank, et, workspace).map_err(|error| match error {
            EvalError::OutOfRange { target, center, .. } => EvalError::OutOfRange {
                target,
                center,
                start_jd: meta.start_jd,
                end_jd: meta.end_jd,
                jd: jd_from_et(et),
            },
            other => other,
        })
    }

    #[cfg(feature = "std")]
    fn try_eval_topology_meta(
        &self,
        topology: &PathTopology,
        et: f64,
        workspace: &mut Workspace,
    ) -> Option<Result<RawState, EvalError>> {
        let mut total = RawState::ZERO;
        for index in 0..topology.len {
            let step = topology.steps[index];
            let Some(meta) = self.select_bank_meta(step.bank_target, step.bank_center, et) else {
                return None;
            };
            let state = match self.eval_meta(meta, et, workspace) {
                Ok(state) => state,
                Err(error) => return Some(Err(error)),
            };
            total = if step.reversed {
                total.sub(state)
            } else {
                total.add(state)
            };
        }
        Some(Ok(total))
    }

    fn eval_path_et(
        &self,
        path: &PathResult,
        et: f64,
        workspace: &mut Workspace,
    ) -> Result<RawState, EvalError> {
        let mut total = RawState::ZERO;
        for index in 0..path.len {
            let step = path.steps[index];
            let section_index = step.section_index as usize;
            let state = self.eval_section_index(section_index, et, workspace)?;
            total = if step.reversed {
                total.sub(state)
            } else {
                total.add(state)
            };
        }
        Ok(total)
    }

    fn eval_et_raw(
        &self,
        target: i32,
        center: i32,
        et: f64,
        workspace: &mut Workspace,
    ) -> Result<RawState, EvalError> {
        if !et.is_finite() {
            return Err(EvalError::NonFiniteTime);
        }
        if target == center {
            return Ok(RawState::ZERO);
        }
        #[cfg(feature = "std")]
        {
            if let Some(state) = self.try_eval_fast_path(target, center, et, workspace) {
                return Ok(state);
            }
            if let Some(topology) = workspace
                .path
                .filter(|path| path.target == target && path.center == center)
            {
                if let Some(result) = self.try_eval_topology_meta(&topology, et, workspace) {
                    return result;
                }
            }
            if let Some(meta) = self.select_bank_meta(target, center, et) {
                return self.eval_meta(meta, et, workspace);
            }
            if let Some(meta) = self.select_bank_meta(center, target, et) {
                let state = self.eval_meta(meta, et, workspace)?;
                return Ok(RawState {
                    position: [-state.position[0], -state.position[1], -state.position[2]],
                    velocity: [-state.velocity[0], -state.velocity[1], -state.velocity[2]],
                });
            }
        }
        #[cfg(not(feature = "std"))]
        {
            if let Some(section_index) = self.select_bank(
                target,
                center,
                et,
                #[cfg(feature = "std")]
                (),
            ) {
                return self.eval_section_index(section_index, et, workspace);
            }
            if let Some(section_index) = self.select_bank(
                center,
                target,
                et,
                #[cfg(feature = "std")]
                (),
            ) {
                let state = self.eval_section_index(section_index, et, workspace)?;
                return Ok(RawState {
                    position: [-state.position[0], -state.position[1], -state.position[2]],
                    velocity: [-state.velocity[0], -state.velocity[1], -state.velocity[2]],
                });
            }
        }
        let path = self.resolve_path_et(target, center, et, workspace)?;
        self.eval_path_et(&path, et, workspace)
    }

    fn check_et(
        &self,
        target: i32,
        center: i32,
        et: f64,
        workspace: &mut Workspace,
    ) -> Result<(), EvalError> {
        if !et.is_finite() {
            return Err(EvalError::NonFiniteTime);
        }
        if target == center {
            return Ok(());
        }
        #[cfg(feature = "std")]
        {
            if self.check_path_fast(target, center, et) == Some(true) {
                return Ok(());
            }
        }
        if let Some(topology) = workspace
            .path
            .as_ref()
            .filter(|path| path.target == target && path.center == center)
        {
            let mut valid = true;
            for index in 0..topology.len {
                let step = topology.steps[index];
                if self
                    .select_bank(
                        step.bank_target,
                        step.bank_center,
                        et,
                        #[cfg(feature = "std")]
                        (),
                    )
                    .is_none()
                {
                    valid = false;
                    break;
                }
            }
            if valid {
                return Ok(());
            }
        }
        if self
            .select_bank(
                target,
                center,
                et,
                #[cfg(feature = "std")]
                (),
            )
            .is_some()
            || self
                .select_bank(
                    center,
                    target,
                    et,
                    #[cfg(feature = "std")]
                    (),
                )
                .is_some()
        {
            return Ok(());
        }
        let _ = self.resolve_path_et(target, center, et, workspace)?;
        Ok(())
    }

    #[cfg(feature = "std")]
    fn select_bank_all_lanes(&self, edge: &Edge, ets: &[f64; 4]) -> Option<usize> {
        if edge.bank_len == 1 {
            let index = edge.bank_start as usize;
            let meta = self.banks.get(index)?;
            for &et in ets {
                if et < meta.start_et - EDGE_EPSILON_SEC || et > meta.end_et + EDGE_EPSILON_SEC {
                    return None;
                }
            }
            Some(index)
        } else {
            let first = self.select_bank_index_in_edge(edge, ets[0])?;
            let meta = self.banks.get(first)?;
            for &et in &ets[1..] {
                if et < meta.start_et - EDGE_EPSILON_SEC || et > meta.end_et + EDGE_EPSILON_SEC {
                    return None;
                }
                if self.select_bank_index_in_edge(edge, et)? != first {
                    return None;
                }
            }
            Some(first)
        }
    }

    #[cfg(feature = "std")]
    fn try_eval_batch4_raw(
        &self,
        target: i32,
        center: i32,
        ets: &[f64; 4],
        workspace: &mut Workspace,
    ) -> Option<[RawState; 4]> {
        if target == center {
            return Some([RawState::ZERO; 4]);
        }
        let mut direct = [PreStep {
            edge: 0,
            reversed: false,
        }; 1];
        let steps: &[PreStep] = if let Some(steps) = self.lookup_path_steps(target, center) {
            steps
        } else if let Some(edge) = self.find_edge_index(target, center) {
            direct[0] = PreStep {
                edge: edge as u32,
                reversed: false,
            };
            &direct[..1]
        } else if let Some(edge) = self.find_edge_index(center, target) {
            direct[0] = PreStep {
                edge: edge as u32,
                reversed: true,
            };
            &direct[..1]
        } else {
            return self.try_eval_batch4_raw_legacy(target, center, ets, workspace);
        };
        if steps.is_empty() {
            return None;
        }
        let mut accum = [RawState::ZERO; 4];
        for step in steps {
            let edge = self.edges.get(step.edge as usize)?;
            let index = self.select_bank_all_lanes(edge, ets)?;
            let meta = self.banks.get(index)?;
            let states = if let Some(fast) = &meta.fast {
                fast.eval_4(ets)?
            } else {
                if meta.bank.encoding() != NumericEncoding::ChebUniformFixed {
                    return None;
                }
                eval_cheb_uniform_fixed_4(&meta.bank, ets)?
            };
            for lane in 0..4 {
                accum[lane] = if step.reversed {
                    accum[lane].sub(states[lane])
                } else {
                    accum[lane].add(states[lane])
                };
            }
        }
        Some(accum)
    }

    #[cfg(feature = "std")]
    fn try_eval_batch4_raw_legacy(
        &self,
        target: i32,
        center: i32,
        ets: &[f64; 4],
        workspace: &mut Workspace,
    ) -> Option<[RawState; 4]> {
        if target == center {
            return Some([RawState::ZERO; 4]);
        }
        let has_cached = workspace
            .path
            .is_some_and(|path| path.target == target && path.center == center);
        if !has_cached {
            let _ = self
                .resolve_path_et(target, center, ets[0], workspace)
                .ok()?;
        }
        let topology = workspace
            .path
            .as_ref()
            .filter(|path| path.target == target && path.center == center)?;
        if topology.len == 0 || topology.len > MAX_PATH {
            return None;
        }
        let topology_len = topology.len;
        let mut accum = [RawState::ZERO; 4];
        for step_index in 0..topology_len {
            let step = topology.steps[step_index];
            let meta = self.select_bank_meta(step.bank_target, step.bank_center, ets[0])?;
            // Most chunks stay within one bank: check the other lanes directly
            // against the bank's validity interval before doing a lookup.
            let mut same_meta = true;
            for lane in 1..4 {
                if ets[lane] < meta.start_et - EDGE_EPSILON_SEC
                    || ets[lane] > meta.end_et + EDGE_EPSILON_SEC
                {
                    same_meta = false;
                    break;
                }
            }
            if !same_meta {
                for lane in 1..4 {
                    let other =
                        self.select_bank_meta(step.bank_target, step.bank_center, ets[lane])?;
                    if other.section_index != meta.section_index {
                        return None;
                    }
                }
            }
            let states = if let Some(fast) = &meta.fast {
                fast.eval_4(ets)?
            } else {
                if meta.bank.encoding() != NumericEncoding::ChebUniformFixed {
                    return None;
                }
                eval_cheb_uniform_fixed_4(&meta.bank, ets)?
            };
            for lane in 0..4 {
                accum[lane] = if step.reversed {
                    accum[lane].sub(states[lane])
                } else {
                    accum[lane].add(states[lane])
                };
            }
        }
        Some(accum)
    }

    #[cfg(not(feature = "std"))]
    fn try_eval_batch4_raw(
        &self,
        target: i32,
        center: i32,
        ets: &[f64; 4],
        workspace: &mut Workspace,
    ) -> Option<[RawState; 4]> {
        if target == center {
            return Some([RawState::ZERO; 4]);
        }
        let mut accum = [RawState::ZERO; 4];
        for lane in 0..4 {
            let state = self
                .eval_et_raw(target, center, ets[lane], workspace)
                .ok()?;
            accum[lane] = state;
        }
        Some(accum)
    }

    /// Fast batch path for a single-bank-per-edge path of Chebyshev uniform
    /// fixed banks. Returns `None` to fall back to the general evaluator.
    #[cfg(feature = "std")]
    fn eval_batch_fast(
        &self,
        target: i32,
        center: i32,
        times: &BatchTimes<'_>,
        out: &mut [State<Cartesian>],
        km: bool,
        workspace: &mut Workspace,
    ) -> Option<()> {
        let n = out.len();
        if target == center {
            for index in 0..n {
                let _ = times.et(index).ok()?;
            }
            let zero = raw_to_state(RawState::ZERO, km);
            for slot in out.iter_mut() {
                *slot = zero;
            }
            return Some(());
        }
        let mut direct = [PreStep {
            edge: 0,
            reversed: false,
        }; 1];
        let steps: &[PreStep] = if let Some(steps) = self.lookup_path_steps(target, center) {
            steps
        } else if let Some(edge) = self.find_edge_index(target, center) {
            direct[0] = PreStep {
                edge: edge as u32,
                reversed: false,
            };
            &direct[..1]
        } else if let Some(edge) = self.find_edge_index(center, target) {
            direct[0] = PreStep {
                edge: edge as u32,
                reversed: true,
            };
            &direct[..1]
        } else {
            return None;
        };
        if steps.is_empty() || steps.len() > MAX_PATH {
            return None;
        }
        let mut lo = f64::NEG_INFINITY;
        let mut hi = f64::INFINITY;
        let mut all_cheb = true;
        for step in steps {
            let edge = self.edges.get(step.edge as usize)?;
            if edge.bank_len != 1 {
                return None;
            }
            let meta = self.banks.get(edge.bank_start as usize)?;
            lo = lo.max(meta.start_et - EDGE_EPSILON_SEC);
            hi = hi.min(meta.end_et + EDGE_EPSILON_SEC);
            if let Some(fast) = &meta.fast {
                let (grid_start, grid_end) = fast.coverage_sec();
                lo = lo.max(grid_start);
                hi = hi.min(grid_end);
                if !fast.is_uniform() {
                    all_cheb = false;
                }
            } else {
                all_cheb = false;
            }
        }
        if lo > hi {
            return None;
        }
        if !all_cheb {
            // Non-Chebyshev encodings still benefit from a single validation
            // and bank-selection pass; evaluate each date through the cached
            // bank views and workspace brackets.
            for index in 0..n {
                let et = times.et(index).ok()?;
                if et < lo || et > hi {
                    return None;
                }
            }
            for index in 0..n {
                let et = times.et(index).ok()?;
                let mut total = RawState::ZERO;
                for step in steps {
                    let edge = self.edges.get(step.edge as usize)?;
                    let meta = self.banks.get(edge.bank_start as usize)?;
                    let state = if let Some(fast) = &meta.fast {
                        fast.eval(et).ok()?
                    } else if let Some(elements) = &meta.elements {
                        elements.eval(et).ok()?
                    } else {
                        eval_bank(&meta.bank, et, workspace).ok()?
                    };
                    total = if step.reversed {
                        total.sub(state)
                    } else {
                        total.add(state)
                    };
                }
                out[index] = raw_to_state(total, km);
            }
            return Some(());
        }
        for index in 0..n {
            let et = times.et(index).ok()?;
            if et < lo || et > hi {
                return None;
            }
        }
        let mut index = 0_usize;
        while index + 4 <= n {
            let mut ets = [0.0_f64; 4];
            for lane in 0..4 {
                ets[lane] = times.et(index + lane).ok()?;
            }
            let mut accum = [RawState::ZERO; 4];
            for step in steps {
                let edge = self.edges.get(step.edge as usize)?;
                let meta = self.banks.get(edge.bank_start as usize)?;
                let fast = meta.fast.as_ref()?;
                let states = fast.eval_4(&ets)?;
                for lane in 0..4 {
                    accum[lane] = if step.reversed {
                        accum[lane].sub(states[lane])
                    } else {
                        accum[lane].add(states[lane])
                    };
                }
            }
            for lane in 0..4 {
                out[index + lane] = raw_to_state(accum[lane], km);
            }
            index += 4;
        }
        while index < n {
            let et = times.et(index).ok()?;
            let mut total = RawState::ZERO;
            for step in steps {
                let edge = self.edges.get(step.edge as usize)?;
                let meta = self.banks.get(edge.bank_start as usize)?;
                let fast = meta.fast.as_ref()?;
                let state = fast.eval(et).ok()?;
                total = if step.reversed {
                    total.sub(state)
                } else {
                    total.add(state)
                };
            }
            out[index] = raw_to_state(total, km);
            index += 1;
        }
        Some(())
    }

    fn eval_batch_into(
        &self,
        target: Target,
        center: Center,
        times: BatchTimes<'_>,
        out: &mut [State<Cartesian>],
        km: bool,
        workspace: &mut Workspace,
    ) -> Result<(), EvalError> {
        if out.len() != times.len() {
            return Err(EvalError::LengthMismatch {
                expected: times.len(),
                found: out.len(),
            });
        }
        #[cfg(feature = "std")]
        if self
            .eval_batch_fast(target.0, center.0, &times, out, km, workspace)
            .is_some()
        {
            return Ok(());
        }
        // Validate every length and epoch before writing any output. The fast
        // path checks the cached path topology once when every step has a
        // single bank; otherwise fall back to per-date path resolution.
        let n_times = times.len();
        if n_times > 0 {
            let mut validated = false;
            if target.0 == center.0 {
                for index in 0..n_times {
                    let _ = times.et(index)?;
                }
                validated = true;
            } else {
                #[cfg(feature = "std")]
                {
                    let cached_match = workspace
                        .path
                        .is_some_and(|path| path.target == target.0 && path.center == center.0);
                    if !cached_match {
                        let et0 = times.et(0)?;
                        self.check_et(target.0, center.0, et0, workspace)?;
                    }
                    if let Some(topology) = workspace
                        .path
                        .filter(|path| path.target == target.0 && path.center == center.0)
                    {
                        let mut ok = true;
                        let et_first = times.et(0)?;
                        for step_index in 0..topology.len {
                            let step = topology.steps[step_index];
                            let Some(meta) =
                                self.select_bank_meta(step.bank_target, step.bank_center, et_first)
                            else {
                                ok = false;
                                break;
                            };
                            if self.pair_range(step.bank_target, step.bank_center).len() != 1 {
                                ok = false;
                                break;
                            }
                            for index in 0..n_times {
                                let et = times.et(index)?;
                                if et < meta.start_et - EDGE_EPSILON_SEC
                                    || et > meta.end_et + EDGE_EPSILON_SEC
                                {
                                    ok = false;
                                    break;
                                }
                            }
                            if !ok {
                                break;
                            }
                        }
                        validated = ok;
                    }
                }
            }
            if !validated {
                for index in 0..n_times {
                    let et = times.et(index)?;
                    self.check_et(target.0, center.0, et, workspace)?;
                }
            }
        }
        let mut index = 0_usize;
        while index < out.len() {
            if index + 4 <= out.len() {
                let mut ets = [0.0_f64; 4];
                let mut valid = true;
                for lane in 0..4 {
                    match times.et(index + lane) {
                        Ok(value) => ets[lane] = value,
                        Err(_) => {
                            valid = false;
                            break;
                        }
                    }
                }
                if valid {
                    if let Some(states) =
                        self.try_eval_batch4_raw(target.0, center.0, &ets, workspace)
                    {
                        for lane in 0..4 {
                            out[index + lane] = raw_to_state(states[lane], km);
                        }
                        index += 4;
                        continue;
                    }
                }
            }
            let et = times.et(index)?;
            let raw = self.eval_et_raw(target.0, center.0, et, workspace)?;
            out[index] = raw_to_state(raw, km);
            index += 1;
        }
        Ok(())
    }

    /// Evaluates the geometric state in km and km/s at `time`.
    ///
    /// # Errors
    ///
    /// Returns [`EvalError::NonFiniteTime`], [`EvalError::MissingSegment`] or
    /// [`EvalError::OutOfRange`].
    pub fn state_km(
        &self,
        target: Target,
        center: Center,
        time: JulianDate<Tdb>,
    ) -> Result<State<Cartesian>, EvalError> {
        self.state_km_with(target, center, time, &mut Workspace::new())
    }

    /// Like [`Ephemeris::state_km`] with a caller-owned [`Workspace`].
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_km`].
    pub fn state_km_with(
        &self,
        target: Target,
        center: Center,
        time: JulianDate<Tdb>,
        workspace: &mut Workspace,
    ) -> Result<State<Cartesian>, EvalError> {
        let et = date_to_et(time)?;
        self.state_km_et_with(target, center, et, workspace)
    }

    /// Evaluates the geometric state in km and km/s at `et` (TDB seconds past
    /// J2000), avoiding Julian-date rounding.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_km`].
    pub fn state_km_et(
        &self,
        target: Target,
        center: Center,
        et: f64,
    ) -> Result<State<Cartesian>, EvalError> {
        self.state_km_et_with(target, center, et, &mut Workspace::new())
    }

    /// Like [`Ephemeris::state_km_et`] with a caller-owned [`Workspace`].
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_km`].
    pub fn state_km_et_with(
        &self,
        target: Target,
        center: Center,
        et: f64,
        workspace: &mut Workspace,
    ) -> Result<State<Cartesian>, EvalError> {
        let raw = self.eval_et_raw(target.0, center.0, et, workspace)?;
        Ok(raw_to_state(raw, true))
    }

    /// Evaluates the geometric state in AU and AU/day at `time`.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_km`].
    pub fn state_au(
        &self,
        target: Target,
        center: Center,
        time: JulianDate<Tdb>,
    ) -> Result<State<Cartesian>, EvalError> {
        self.state_au_with(target, center, time, &mut Workspace::new())
    }

    /// Like [`Ephemeris::state_au`] with a caller-owned [`Workspace`].
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_km`].
    pub fn state_au_with(
        &self,
        target: Target,
        center: Center,
        time: JulianDate<Tdb>,
        workspace: &mut Workspace,
    ) -> Result<State<Cartesian>, EvalError> {
        let et = date_to_et(time)?;
        self.state_au_et_with(target, center, et, workspace)
    }

    /// Evaluates the geometric state in AU and AU/day at `et`.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_km`].
    pub fn state_au_et(
        &self,
        target: Target,
        center: Center,
        et: f64,
    ) -> Result<State<Cartesian>, EvalError> {
        self.state_au_et_with(target, center, et, &mut Workspace::new())
    }

    /// Like [`Ephemeris::state_au_et`] with a caller-owned [`Workspace`].
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_km`].
    pub fn state_au_et_with(
        &self,
        target: Target,
        center: Center,
        et: f64,
        workspace: &mut Workspace,
    ) -> Result<State<Cartesian>, EvalError> {
        let raw = self.eval_et_raw(target.0, center.0, et, workspace)?;
        Ok(raw_to_state(raw, false))
    }

    /// Evaluates the state in AU and AU/day for each date in `dates`.
    ///
    /// Length, finiteness and coverage of every date are validated before the
    /// first output element is written.
    ///
    /// # Errors
    ///
    /// See [`EvalError::LengthMismatch`], [`EvalError::NonFiniteTime`],
    /// [`EvalError::MissingSegment`] and [`EvalError::OutOfRange`].
    pub fn state_batch(
        &self,
        target: Target,
        center: Center,
        dates: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.eval_batch_into(
            target,
            center,
            BatchTimes::Dates(dates),
            out,
            false,
            &mut Workspace::new(),
        )
    }

    /// Like [`Ephemeris::state_batch`] with a caller-owned [`Workspace`].
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_batch`].
    pub fn state_batch_with(
        &self,
        target: Target,
        center: Center,
        dates: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
        workspace: &mut Workspace,
    ) -> Result<(), EvalError> {
        self.eval_batch_into(
            target,
            center,
            BatchTimes::Dates(dates),
            out,
            false,
            workspace,
        )
    }

    /// Evaluates the state in AU and AU/day for each `et` in `ets`.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_batch`].
    pub fn state_et_batch(
        &self,
        target: Target,
        center: Center,
        ets: &[f64],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.eval_batch_into(
            target,
            center,
            BatchTimes::Ets(ets),
            out,
            false,
            &mut Workspace::new(),
        )
    }

    /// Like [`Ephemeris::state_et_batch`] with a caller-owned [`Workspace`].
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_batch`].
    pub fn state_et_batch_with(
        &self,
        target: Target,
        center: Center,
        ets: &[f64],
        out: &mut [State<Cartesian>],
        workspace: &mut Workspace,
    ) -> Result<(), EvalError> {
        self.eval_batch_into(target, center, BatchTimes::Ets(ets), out, false, workspace)
    }

    /// Evaluates the state in km and km/s for each date in `dates`.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_batch`].
    pub fn state_km_batch(
        &self,
        target: Target,
        center: Center,
        dates: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.eval_batch_into(
            target,
            center,
            BatchTimes::Dates(dates),
            out,
            true,
            &mut Workspace::new(),
        )
    }

    /// Like [`Ephemeris::state_km_batch`] with a caller-owned [`Workspace`].
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_batch`].
    pub fn state_km_batch_with(
        &self,
        target: Target,
        center: Center,
        dates: &[JulianDate<Tdb>],
        out: &mut [State<Cartesian>],
        workspace: &mut Workspace,
    ) -> Result<(), EvalError> {
        self.eval_batch_into(
            target,
            center,
            BatchTimes::Dates(dates),
            out,
            true,
            workspace,
        )
    }

    /// Evaluates the state in km and km/s for each `et` in `ets`.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_batch`].
    pub fn state_km_et_batch(
        &self,
        target: Target,
        center: Center,
        ets: &[f64],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.eval_batch_into(
            target,
            center,
            BatchTimes::Ets(ets),
            out,
            true,
            &mut Workspace::new(),
        )
    }

    /// Like [`Ephemeris::state_km_et_batch`] with a caller-owned [`Workspace`].
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_batch`].
    pub fn state_km_et_batch_with(
        &self,
        target: Target,
        center: Center,
        ets: &[f64],
        out: &mut [State<Cartesian>],
        workspace: &mut Workspace,
    ) -> Result<(), EvalError> {
        self.eval_batch_into(target, center, BatchTimes::Ets(ets), out, true, workspace)
    }

    /// Resolves the graph path used for `(target, center)` at `time`.
    ///
    /// Only available with the `std` feature.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_km`].
    #[cfg(feature = "std")]
    pub fn path(
        &self,
        target: Target,
        center: Center,
        time: JulianDate<Tdb>,
    ) -> Result<Vec<PathStep>, EvalError> {
        let et = date_to_et(time)?;
        self.path_et(target, center, et)
    }

    /// Resolves the graph path used for `(target, center)` at `et`.
    ///
    /// Only available with the `std` feature.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_km`].
    #[cfg(feature = "std")]
    pub fn path_et(
        &self,
        target: Target,
        center: Center,
        et: f64,
    ) -> Result<Vec<PathStep>, EvalError> {
        if !et.is_finite() {
            return Err(EvalError::NonFiniteTime);
        }
        let mut workspace = Workspace::new();
        let path = self.resolve_path_et(target.0, center.0, et, &mut workspace)?;
        let mut out = Vec::with_capacity(path.len);
        for index in 0..path.len {
            let step = path.steps[index];
            let section = self
                .container
                .section(step.section_index as usize)
                .ok_or(EvalError::InvalidRecord)?;
            let bank = section.numeric_bank().ok_or(EvalError::InvalidRecord)?;
            out.push(PathStep {
                target: step.bank_target,
                center: step.bank_center,
                reversed: step.reversed,
                section_index: step.section_index as usize,
                priority: bank.priority(),
                series_id: section.series_id,
            });
        }
        Ok(out)
    }

    /// Lists all distinct `(target, center)` edges stored in the container.
    ///
    /// Only available with the `std` feature.
    #[cfg(feature = "std")]
    #[must_use]
    pub fn paths(&self) -> Vec<PathEdge> {
        let mut edges: Vec<PathEdge> = Vec::new();
        for segment in self.segments() {
            if let Some(existing) = edges
                .iter_mut()
                .find(|edge| edge.target == segment.target && edge.center == segment.center)
            {
                existing.start_jd = existing.start_jd.min(segment.start_jd);
                existing.end_jd = existing.end_jd.max(segment.end_jd);
                existing.banks += 1;
            } else {
                edges.push(PathEdge {
                    target: segment.target,
                    center: segment.center,
                    start_jd: segment.start_jd,
                    end_jd: segment.end_jd,
                    banks: 1,
                });
            }
        }
        edges
    }

    /// Evaluates many independent queries into `out` (AU and AU/day).
    ///
    /// All lengths, epochs and paths are validated before the first output
    /// element is written. Consecutive groups of four queries with the same
    /// `(target, center)` are evaluated with the SIMD Chebyshev kernel.
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_batch`].
    pub fn states_many(
        &self,
        queries: &[Query],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.states_many_impl(queries, out, false, false)
    }

    /// Evaluates many independent queries into `out` (km and km/s).
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_batch`].
    pub fn states_many_km(
        &self,
        queries: &[Query],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.states_many_impl(queries, out, true, false)
    }

    /// Evaluates many independent `et` queries into `out` (AU and AU/day).
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_batch`].
    pub fn states_many_et(
        &self,
        queries: &[QueryEt],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.states_many_et_impl(queries, out, false)
    }

    /// Evaluates many independent `et` queries into `out` (km and km/s).
    ///
    /// # Errors
    ///
    /// See [`Ephemeris::state_batch`].
    pub fn states_many_km_et(
        &self,
        queries: &[QueryEt],
        out: &mut [State<Cartesian>],
    ) -> Result<(), EvalError> {
        self.states_many_et_impl(queries, out, true)
    }

    fn states_many_impl(
        &self,
        queries: &[Query],
        out: &mut [State<Cartesian>],
        km: bool,
        _et: bool,
    ) -> Result<(), EvalError> {
        self.eval_many_impl(ManyInput::Dates(queries), out, km)
    }

    fn states_many_et_impl(
        &self,
        queries: &[QueryEt],
        out: &mut [State<Cartesian>],
        km: bool,
    ) -> Result<(), EvalError> {
        self.eval_many_impl(ManyInput::Ets(queries), out, km)
    }

    fn eval_many_impl(
        &self,
        input: ManyInput<'_>,
        out: &mut [State<Cartesian>],
        km: bool,
    ) -> Result<(), EvalError> {
        let n = input.len();
        if out.len() != n {
            return Err(EvalError::LengthMismatch {
                expected: n,
                found: out.len(),
            });
        }
        let mut workspace = Workspace::new();
        for index in 0..n {
            let et = input.et(index)?;
            let (target, center) = input.target_center(index);
            self.check_et(target, center, et, &mut workspace)?;
        }
        let mut chunked = n >= 4;
        if chunked {
            let mut index = 0_usize;
            while index + 4 <= n {
                let (target, center) = input.target_center(index);
                for lane in 1..4 {
                    let (other_target, other_center) = input.target_center(index + lane);
                    if other_target != target || other_center != center {
                        chunked = false;
                        break;
                    }
                }
                if !chunked {
                    break;
                }
                index += 4;
            }
        }
        if chunked {
            let mut index = 0_usize;
            while index < n {
                if index + 4 <= n {
                    let (target, center) = input.target_center(index);
                    let ets = [
                        input.et(index)?,
                        input.et(index + 1)?,
                        input.et(index + 2)?,
                        input.et(index + 3)?,
                    ];
                    if let Some(states) =
                        self.try_eval_batch4_raw(target, center, &ets, &mut workspace)
                    {
                        for lane in 0..4 {
                            out[index + lane] = raw_to_state(states[lane], km);
                        }
                    } else {
                        for lane in 0..4 {
                            let raw =
                                self.eval_et_raw(target, center, ets[lane], &mut workspace)?;
                            out[index + lane] = raw_to_state(raw, km);
                        }
                    }
                    index += 4;
                    continue;
                }
                let (target, center) = input.target_center(index);
                let et = input.et(index)?;
                let raw = self.eval_et_raw(target, center, et, &mut workspace)?;
                out[index] = raw_to_state(raw, km);
                index += 1;
            }
            return Ok(());
        }
        const MAX_GROUPS: usize = 8;
        #[derive(Clone, Copy)]
        struct Group {
            target: i32,
            center: i32,
            count: u8,
            ets: [f64; 4],
            indices: [usize; 4],
        }
        let empty = Group {
            target: 0,
            center: 0,
            count: 0,
            ets: [0.0_f64; 4],
            indices: [0_usize; 4],
        };
        let mut groups = [empty; MAX_GROUPS];
        let mut last_slot: Option<usize> = None;
        for index in 0..n {
            let (target, center) = input.target_center(index);
            let et = input.et(index)?;
            let mut slot = last_slot.filter(|&candidate| {
                let group = &groups[candidate];
                group.target == target && group.center == center
            });
            if slot.is_none() {
                for (candidate, group) in groups.iter().enumerate() {
                    if group.count > 0 && group.target == target && group.center == center {
                        slot = Some(candidate);
                        break;
                    }
                }
            }
            if slot.is_none() {
                for (candidate, group) in groups.iter().enumerate() {
                    if group.count == 0 {
                        slot = Some(candidate);
                        break;
                    }
                }
            }
            last_slot = slot;
            let Some(slot) = slot else {
                let raw = self.eval_et_raw(target, center, et, &mut workspace)?;
                out[index] = raw_to_state(raw, km);
                continue;
            };
            if groups[slot].count == 0 {
                groups[slot].target = target;
                groups[slot].center = center;
            }
            let count = usize::from(groups[slot].count);
            groups[slot].ets[count] = et;
            groups[slot].indices[count] = index;
            if count == 3 {
                let ets = groups[slot].ets;
                let indices = groups[slot].indices;
                groups[slot].count = 0;
                if let Some(states) = self.try_eval_batch4_raw(target, center, &ets, &mut workspace)
                {
                    for lane in 0..4 {
                        out[indices[lane]] = raw_to_state(states[lane], km);
                    }
                } else {
                    for lane in 0..4 {
                        let raw = self.eval_et_raw(target, center, ets[lane], &mut workspace)?;
                        out[indices[lane]] = raw_to_state(raw, km);
                    }
                }
            } else {
                groups[slot].count += 1;
            }
        }
        for group in groups {
            for lane in 0..usize::from(group.count) {
                let raw =
                    self.eval_et_raw(group.target, group.center, group.ets[lane], &mut workspace)?;
                out[group.indices[lane]] = raw_to_state(raw, km);
            }
        }
        Ok(())
    }
}

enum ManyInput<'a> {
    Dates(&'a [Query]),
    Ets(&'a [QueryEt]),
}

impl ManyInput<'_> {
    fn len(&self) -> usize {
        match self {
            Self::Dates(queries) => queries.len(),
            Self::Ets(queries) => queries.len(),
        }
    }

    fn target_center(&self, index: usize) -> (i32, i32) {
        match self {
            Self::Dates(queries) => {
                let query = queries[index];
                (query.target.0, query.center.0)
            }
            Self::Ets(queries) => {
                let query = queries[index];
                (query.target.0, query.center.0)
            }
        }
    }

    fn et(&self, index: usize) -> Result<f64, EvalError> {
        match self {
            Self::Dates(queries) => date_to_et(queries[index].time),
            Self::Ets(queries) => Ok(queries[index].et),
        }
    }
}

enum BatchTimes<'a> {
    Dates(&'a [JulianDate<Tdb>]),
    Ets(&'a [f64]),
}

impl BatchTimes<'_> {
    fn len(&self) -> usize {
        match self {
            Self::Dates(dates) => dates.len(),
            Self::Ets(ets) => ets.len(),
        }
    }

    fn et(&self, index: usize) -> Result<f64, EvalError> {
        match self {
            Self::Dates(dates) => {
                let date = dates.get(index).ok_or(EvalError::InvalidRecord)?;
                date_to_et(*date)
            }
            Self::Ets(ets) => {
                let et = *ets.get(index).ok_or(EvalError::InvalidRecord)?;
                if et.is_finite() {
                    Ok(et)
                } else {
                    Err(EvalError::NonFiniteTime)
                }
            }
        }
    }
}

fn date_to_et(time: JulianDate<Tdb>) -> Result<f64, EvalError> {
    let jd = time.to_jd();
    if !jd.is_finite() {
        return Err(EvalError::NonFiniteTime);
    }
    let et = (jd - JD_J2000) * SECONDS_PER_DAY;
    if et.is_finite() {
        Ok(et)
    } else {
        Err(EvalError::NonFiniteTime)
    }
}

fn raw_to_state(raw: RawState, km: bool) -> State<Cartesian> {
    if km {
        State::new(
            Cartesian::new(raw.position[0], raw.position[1], raw.position[2]),
            Cartesian::new(raw.velocity[0], raw.velocity[1], raw.velocity[2]),
        )
    } else {
        let position_scale = 1.0 / AU_KM;
        let velocity_scale = SECONDS_PER_DAY / AU_KM;
        State::new(
            Cartesian::new(
                raw.position[0] * position_scale,
                raw.position[1] * position_scale,
                raw.position[2] * position_scale,
            ),
            Cartesian::new(
                raw.velocity[0] * velocity_scale,
                raw.velocity[1] * velocity_scale,
                raw.velocity[2] * velocity_scale,
            ),
        )
    }
}

/// A query for [`Ephemeris::states_many`]: target, center and Julian date.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Query {
    /// Requested target.
    pub target: Target,
    /// Requested center/observer.
    pub center: Center,
    /// Epoch as a TDB Julian date.
    pub time: JulianDate<Tdb>,
}

/// A query for [`Ephemeris::states_many_et`]: target, center and `et`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QueryEt {
    /// Requested target.
    pub target: Target,
    /// Requested center/observer.
    pub center: Center,
    /// Epoch in TDB seconds past J2000.
    pub et: f64,
}

impl Query {
    /// Creates a date query.
    #[must_use]
    pub const fn new(target: Target, center: Center, time: JulianDate<Tdb>) -> Self {
        Self {
            target,
            center,
            time,
        }
    }
}

impl QueryEt {
    /// Creates an `et` query.
    #[must_use]
    pub const fn new(target: Target, center: Center, et: f64) -> Self {
        Self { target, center, et }
    }
}
