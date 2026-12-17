//! Caller-owned scratch state for repeated evaluations.
//!
//! `Workspace` carries no data of its own and is safe to reuse across targets
//! and files. It currently caches the last tabular interpolation bracket and
//! the last resolved graph topology, which removes repeated binary searches and
//! graph walks in batches. It is `Copy`-friendly in size (about one kilobyte)
//! and does not allocate.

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

/// Cached nonuniform tabular bracket.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TabularBracket {
    pub bank_ptr: usize,
    pub low: usize,
    pub low_epoch: f64,
    pub high_epoch: f64,
}

/// Reusable scratch space for [`crate::Ephemeris`] evaluations.
///
/// Create one with [`Workspace::new`] and pass it to the `*_with` methods; the
/// default methods create a fresh workspace internally. The type is
/// `#[non_exhaustive]` to allow future cache fields.
#[derive(Clone, Copy, Debug, Default)]
pub struct Workspace {
    pub(crate) tabular: Option<TabularBracket>,
    pub(crate) path: Option<PathTopology>,
}

impl Workspace {
    /// Creates an empty workspace.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            tabular: None,
            path: None,
        }
    }

    /// Drops all cached lookups while keeping the allocation-free workspace.
    pub fn clear(&mut self) {
        self.tabular = None;
        self.path = None;
    }
}
