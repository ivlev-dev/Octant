//! Caller-owned scratch state for repeated evaluations.
//!
//! `Workspace` carries no data of its own and is safe to reuse across targets
//! and files. It caches the last tabular interpolation bracket and Hermite
//! window plan, the last MDA record bracket, and the last resolved graph
//! topology, which removes repeated binary searches, graph walks and divisions
//! in batches. It is `Copy` and does not allocate.

/// Maximum number of graph edges cached in a [`Workspace`].
pub(crate) const MAX_PATH: usize = 64;

/// One edge of a cached topology path.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TopoStep {
    pub bank_target: i32,
    pub bank_center: i32,
    pub reversed: bool,
}

/// Cached graph topology for one requested `(target, center)` pair.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PathTopology {
    pub target: i32,
    pub center: i32,
    pub len: usize,
    pub steps: [TopoStep; MAX_PATH],
}

impl Default for PathTopology {
    fn default() -> Self {
        Self {
            target: 0,
            center: 0,
            len: 0,
            steps: [TopoStep::default(); MAX_PATH],
        }
    }
}

/// Cached descriptor record of a `ChebTable` bank.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ChebTableCache {
    pub bank_ptr: usize,
    pub index: usize,
}

/// Cached nonuniform tabular bracket.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TabularBracket {
    pub bank_ptr: usize,
    pub low: usize,
    pub low_epoch: f64,
    pub high_epoch: f64,
}

/// Largest Hermite window for which inverse denominators are cached.
pub(crate) const MAX_CACHED_TABULAR_NODES: usize = 8;
/// Cached inverse node differences of one nonuniform Hermite window.
///
/// The nodes and denominators depend only on the window, not on the query
/// epoch or the component values, so contiguous evaluations reuse the plan.
#[derive(Clone, Copy, Debug)]
pub(crate) struct HrmintPlan {
    pub bank_ptr: usize,
    pub first: usize,
    pub len: usize,
    pub xs: [f64; MAX_CACHED_TABULAR_NODES],
    pub inv_diff: [[f64; MAX_CACHED_TABULAR_NODES]; MAX_CACHED_TABULAR_NODES],
    pub coeff_valid: bool,
    pub coeffs: [[f64; 2 * MAX_CACHED_TABULAR_NODES]; 3],
}

impl Default for HrmintPlan {
    fn default() -> Self {
        Self {
            bank_ptr: 0,
            first: 0,
            len: 0,
            xs: [0.0; MAX_CACHED_TABULAR_NODES],
            inv_diff: [[0.0; MAX_CACHED_TABULAR_NODES]; MAX_CACHED_TABULAR_NODES],
            coeff_valid: false,
            coeffs: [[0.0; 2 * MAX_CACHED_TABULAR_NODES]; 3],
        }
    }
}

/// Cached MDA record bracket.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MdaBracket {
    pub bank_ptr: usize,
    pub index: usize,
    pub epoch: f64,
    pub low_epoch: f64,
}

/// Parsed fields of the cached MDA record.
#[derive(Clone, Copy, Debug)]
pub(crate) struct MdaRecord {
    pub bank_ptr: usize,
    pub index: usize,
    pub dlsize: usize,
    pub tl: f64,
    pub g: [f64; 26],
    pub refpos: [f64; 3],
    pub refvel: [f64; 3],
    pub dt: [[f64; 26]; 3],
    pub kqmax1: i64,
    pub kq: [i64; 3],
}

impl Default for MdaRecord {
    fn default() -> Self {
        Self {
            bank_ptr: 0,
            index: 0,
            dlsize: 0,
            tl: 0.0,
            g: [0.0; 26],
            refpos: [0.0; 3],
            refvel: [0.0; 3],
            dt: [[0.0; 26]; 3],
            kqmax1: 0,
            kq: [0; 3],
        }
    }
}

/// Maximum number of steps kept in the compact fast-path cache.
#[cfg(feature = "std")]
pub(crate) const MAX_FAST_PATH: usize = 4;

/// Cached resolved steps of one short `(target, center)` path.
#[cfg(feature = "std")]
#[derive(Clone, Copy, Debug)]
pub(crate) struct FastPathCache {
    pub ephemeris: usize,
    pub target: i32,
    pub center: i32,
    pub len: u8,
    pub edges: [u32; MAX_FAST_PATH],
    pub reversed: u8,
}

#[cfg(feature = "std")]
impl FastPathCache {
    pub(crate) const EMPTY: Self = Self {
        ephemeris: 0,
        target: 0,
        center: 0,
        len: 0,
        edges: [0; MAX_FAST_PATH],
        reversed: 0,
    };
}

#[cfg(feature = "std")]
impl Default for FastPathCache {
    fn default() -> Self {
        Self::EMPTY
    }
}

/// Reusable scratch space for [`crate::Ephemeris`] evaluations.
///
/// Create one with [`Workspace::new`] and pass it to the `*_with` methods; the
/// default methods create a fresh workspace internally. The type is
/// `#[non_exhaustive]` to allow future cache fields.
#[derive(Clone, Copy, Debug, Default)]
pub struct Workspace {
    #[cfg(feature = "std")]
    pub(crate) fast_path: Option<FastPathCache>,
    pub(crate) tabular: Option<TabularBracket>,
    pub(crate) path: Option<PathTopology>,
    pub(crate) hrmint: Option<HrmintPlan>,
    pub(crate) mda: Option<MdaBracket>,
    pub(crate) mda_record: Option<MdaRecord>,
    pub(crate) cheb_table: Option<ChebTableCache>,
}

impl Workspace {
    /// Creates an empty workspace.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            tabular: None,
            cheb_table: None,
            path: None,
            hrmint: None,
            mda: None,
            mda_record: None,
            #[cfg(feature = "std")]
            fast_path: None,
        }
    }

    /// Drops all cached lookups while keeping the allocation-free workspace.
    pub fn clear(&mut self) {
        self.tabular = None;
        self.cheb_table = None;
        self.path = None;
        self.hrmint = None;
        self.mda = None;
        self.mda_record = None;
        #[cfg(feature = "std")]
        {
            self.fast_path = None;
        }
    }
}
