//! Typed errors returned by event searches and geometry helpers.

use core::convert::Infallible;
use core::fmt;

use octant_frames::FrameError;

/// Hard upper bound for [`SearchOptions::max_samples`](crate::SearchOptions::max_samples).
pub const MAX_SAMPLES_HARD: usize = 1_000_000;

/// Hard upper bound for [`SearchOptions::max_events`](crate::SearchOptions::max_events).
pub const MAX_EVENTS_HARD: usize = 65_536;

/// Errors returned by `octant-events`.
///
/// The type parameter `E` carries caller errors returned by the closure that
/// supplies angles, directions or vectors. The default [`Infallible`] is used
/// by the geometry/coordinate helpers that do not invoke a closure.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EventsError<E = Infallible> {
    /// `start >= end`, a non-finite interval, or an epoch overflow while
    /// mapping a search offset back to `Epoch<Tdb>`.
    InvalidWindow,
    /// A non-finite or out-of-range option, or a non-positive/non-finite step.
    InvalidOptions,
    /// The uniform grid would require more than `max_samples` nodes, or the
    /// span/step ratio is not finite.
    WindowTooLong,
    /// More events were found than `max_events` or the output slice can hold.
    TooManyEvents,
    /// Adaptive guard splitting or root/extremum refinement exceeded the
    /// configured evaluation budget.
    BudgetExceeded,
    /// A closure value or direction component was not finite.
    NonFinite,
    /// A value left its domain (for example a zero vector).
    OutOfRange,
    /// A reference-frame transformation failed.
    Frame(FrameError),
    /// The window contains no root for a single-root search.
    NoRoot,
    /// The function is too fast for the grid/guard, or a tangency/plateau
    /// cannot be classified unambiguously within `value_tol`.
    Ambiguous,
    /// Brent/golden-section refinement did not converge within `max_iter`.
    NoConvergence,
    /// The caller-supplied closure returned an error.
    Source(E),
}

impl<E: fmt::Display> fmt::Display for EventsError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidWindow => f.write_str("invalid event search window"),
            Self::InvalidOptions => f.write_str("invalid event search options"),
            Self::WindowTooLong => f.write_str("event search window exceeds max_samples"),
            Self::TooManyEvents => f.write_str("too many events for the output buffer"),
            Self::BudgetExceeded => f.write_str("event search evaluation budget exceeded"),
            Self::NonFinite => f.write_str("non-finite value in event search"),
            Self::OutOfRange => f.write_str("value outside its domain"),
            Self::Frame(error) => write!(f, "reference-frame error: {error}"),
            Self::NoRoot => f.write_str("no root in the event window"),
            Self::Ambiguous => f.write_str("ambiguous event search result"),
            Self::NoConvergence => f.write_str("event refinement did not converge"),
            Self::Source(error) => write!(f, "event source error: {error}"),
        }
    }
}

impl<E: core::error::Error + 'static> core::error::Error for EventsError<E> {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Frame(error) => Some(error),
            Self::Source(error) => Some(error),
            _ => None,
        }
    }
}
