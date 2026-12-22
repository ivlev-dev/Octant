//! Astronomical event searches for Octant: root/extremum search core,
//! lunar phases, conjunctions/oppositions, minimum angular separation,
//! greatest elongations and geometric illumination.
//!
//! `octant-events` is unconditionally `#![no_std]`, allocation-free and
//! `#![forbid(unsafe_code)]`. It does not depend on any ephemeris crate: all
//! angles, directions or vectors are supplied by caller closures or plain
//! arrays, and search results are written into caller-provided slices.
//!
//! # Scope of the MVP
//!
//! Implemented (stages S1–S2 of `docs/design/events.md`):
//!
//! * typed search window/options validation and deterministic zero-allocation
//!   grid search with an adaptive angular guard, Brent root refinement,
//!   golden-section extrema refinement and tangency/plateau detection;
//! * lunar phases — [`find_lunar_phases`] for new moon, first quarter, full
//!   moon and last quarter from visible geocentric or topocentric ecliptic
//!   longitudes of date;
//! * conjunctions/oppositions by ecliptic longitude of date or right
//!   ascension of date — [`find_longitude_aspects`], including multiple
//!   solutions in retrograde loops;
//! * minimum angular separations — [`find_minimum_separations`];
//! * greatest elongations — [`find_greatest_elongations`];
//! * scalar angular crossings — [`find_angle_crossings`] and
//!   [`find_first_angle_crossing`];
//! * coordinate helpers from [`octant_apparent::ApparentPlace`] to the true
//!   equator/ecliptic of date — [`true_equator_of_date`],
//!   [`true_ecliptic_of_date`];
//! * exact/approximate geometric illumination — [`Illumination`].
//!
//! Explicitly **not** included in this MVP:
//!
//! * apparent magnitudes (S3; requires photometric tables and additional
//!   elementary functions);
//! * eclipses, occultations, transits and Besselian elements (S4; requires
//!   3-D shadow geometry, lunar limb data and a separate specification).
//!   [`find_lunar_phases`] returns phases only, never eclipse predictions.
//!
//! # Time, windows and coordinates
//!
//! Every closure accepts an `Epoch<Tdb>` and events are returned as
//! `Epoch<Tdb>`. Windows are half-open `[start, end)`: a root at `start` is
//! included, a root at `end` is not. All angles are radians. The default
//! event convention is visible geocentric ecliptic longitude in the true
//! ecliptic of date, as in almanacs; conjunctions by right ascension are a
//! separate explicitly tagged coordinate ([`AngleCoordinate`]). The crate
//! chooses the coordinate convention; the caller's closure must evaluate the
//! requested angles/directions consistently (for example from
//! [`octant_apparent::apparent_body`] plus [`true_ecliptic_of_date`]).
//!
//! All closures must be pure (same input epoch gives the same value) and are
//! never called outside `[start, end]`; derivative estimates near a boundary
//! are one-sided. Errors returned by a closure stop the search immediately
//! and are preserved in [`EventsError::Source`].
//!
//! # Accuracy and convergence
//!
//! The crate guarantees numerical convergence of the time bracket to
//! `SearchOptions::time_tol_seconds` (default 1 ms); it does not promise a
//! physical accuracy independent of the caller's ephemeris and coordinate
//! chain. Tangencies, near-tangencies, plateaus and functions too fast for
//! the configured step/guard return [`EventsError::Ambiguous`] rather than
//! silently inventing or dropping events.
//!
//! # Verification scope
//!
//! The tests in this crate cover the numerical search core and analytic
//! geometry with synthetic closures; no ephemeris crate or external data is
//! linked. Golden dates of real lunar phases, conjunctions and elongations
//! require the caller's ephemeris chain and are therefore verified in
//! integration tests (`octant-tests`) against independent sources (Meeus
//! worked examples, USNO/NASA phase tables, Horizons/Astropy/Skyfield) with
//! explicitly recorded provenance and tolerances.
//!
//! # Features
//!
//! * `iau2000a` propagates the IAU 2006/2000A nutation feature to
//!   `octant-frames` and `octant-apparent` so that
//!   [`octant_frames::PnModel::Iau2006_2000A`] is available to the coordinate
//!   helpers. It is off by default; the default IAU 2006/2000B model works
//!   without it.
//!
//! # Example
//!
//! ```
//! use octant_events::{EventWindow, Phase, SearchOptions, find_lunar_phases};
//! use octant_time::{Epoch, Tdb};
//!
//! let start = Epoch::<Tdb>::from_mjd(51_544.0).expect("MJD 51544");
//! let end = Epoch::<Tdb>::from_mjd(51_544.0 + 29.530_588_853).expect("one lunation");
//! let window = EventWindow::lunar(start, end);
//! let second_period = 29.530_588_853_f64;
//! let mut out = [octant_events::PhaseEvent {
//!     epoch_tdb: start,
//!     phase: Phase::NewMoon,
//!     tangential: false,
//! }; 4];
//! // Synthetic uniform lunar elongation: one event of each phase per lunation.
//! let count = find_lunar_phases(
//!     window,
//!     |epoch| -> Result<(f64, f64), core::convert::Infallible> {
//!         let seconds = epoch.difference(start).expect("finite").to_seconds();
//!         let days = seconds / 86_400.0;
//!         let delta = 2.0 * core::f64::consts::PI * days / second_period;
//!         Ok((delta, 0.0_f64))
//!     },
//!     SearchOptions::default(),
//!     &mut out,
//! )
//! .expect("search");
//! // The interval is half-open, so the root at the end is excluded.
//! assert!((1..=4).contains(&count));
//! # let _ = (Phase::NewMoon, out[0]);
//! ```

#![no_std]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[cfg(test)]
extern crate std;

mod conjunctions;
mod coords;
mod elongation;
mod error;
mod extrema;
mod illumination;
mod math;
mod phases;
mod root;
mod window;

pub use conjunctions::{
    Aspect, ConjunctionEvent, ConjunctionKind, CrossingEvent, find_angle_crossings,
    find_first_angle_crossing, find_longitude_aspects, find_minimum_separations,
};
pub use coords::{
    AngleCoordinate, Direction, DirectionPair, declination_rad, longitude_rad, right_ascension_rad,
    true_ecliptic_of_date, true_equator_of_date,
};
pub use elongation::{GreatestElongation, find_greatest_elongations};
pub use error::{EventsError, MAX_EVENTS_HARD, MAX_SAMPLES_HARD};
pub use illumination::Illumination;
pub use math::{wrap_2pi, wrap_pi};
pub use phases::{Phase, PhaseEvent, find_lunar_phases};
pub use window::{EventWindow, SearchOptions};
