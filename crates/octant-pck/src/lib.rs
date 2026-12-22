//! Allocation-free lunar PCK orientation reader and evaluator.
//!
//! `octant-pck` reads the validated PCK orientation bank (`OCTAUX1`,
//! `aux_kind = 3`, `aux_schema = 1`, payload `OCTPCK1`) from a universal
//! Octant v6 container. The payload stores Chebyshev polynomials of the three
//! SPICE `3-1-3` Euler angles `(phi, theta, psi)` in radians on uniform record
//! grids in TDB seconds past J2000:
//!
//! ```text
//! R = Rz(psi) * Rx(theta) * Rz(phi)
//! phi = RA + pi/2, theta = pi/2 - DEC, psi = W
//! v_body = R * v_base
//! ```
//!
//! `R` rotates a vector from the inertial base frame (`base_frame_id = 1`,
//! NAIF J2000 mean equator and equinox) into the body-fixed PCK frame. The
//! crate evaluates both the angles and their analytic TDB-day derivatives with
//! simultaneous Clenshaw recurrence and builds an [`octant_frames::Rot3`].
//! [`Pck::rotation_from_icrs`] additionally applies the ICRS/J2000 frame bias
//! to rotate ICRS/GCRS vectors into the body-fixed frame.
//!
//! # Model
//!
//! * [`Pck`] is a borrowed, validated view over one v6 container; parsing is
//!   delegated to [`octant_data::Container`] and [`octant_data::PckBank`].
//! * [`LunarOrientation`] is a thin helper that requires exactly one frame
//!   with `body_id = 301` and resolves the frame class id automatically.
//! * [`Orientation`] carries the raw angles, angle rates per TDB day and the
//!   validated [`octant_frames::Rot3`] (matrix and matrix derivative).
//! * [`FrameInfo`] summarises one `(body_id, frame_class_id)` group and its
//!   coverage in Julian dates (TDB).
//! * [`Workspace`] is an optional caller-owned cache for batched evaluation;
//!   it never changes results and never allocates.
//! * [`PckError`] is the typed, `#[non_exhaustive]` error enum.
//!
//! Segment search is a binary search over descriptors ordered by
//! `(frame_class_id, start_et)`. Segments of one frame may have gaps; epochs
//! outside the frame coverage or inside a gap return [`PckError::OutOfRange`].
//! There is no extrapolation. Adjacent segments sharing an endpoint (`end ==
//! next.start`) select the right-hand segment.
//!
//! # TDB and TT rates
//!
//! PCK epochs and angle derivatives are defined in TDB.
//! [`octant_frames::Rot3`] documents its
//! derivative with respect to TT days. This crate stores
//! `d(angle)/d(TDB day)` in `Rot3::rate`; the difference between
//! `d(TDB)/d(TT)` and one is about `3e-10`, which changes surface velocities on
//! the Moon by less than `1e-3` mm/s. Use `angle_rates_per_day[k] / 86_400.0`
//! for radians per second.
//!
//! # Features and `no_std`
//!
//! | feature | default | effect |
//! |---|---|---|
//! | `std` | yes | `DataRoot`, I/O and the `File` loader |
//! | `mmap` | yes | read-only memory mapping through `octant-data` |
//! | `copy-fallback` | no | copy the file into memory instead of mapping it |
//!
//! With default features disabled the crate is `#![no_std]`,
//! allocation-free and has no `libm` dependency. Use [`Pck::from_bytes`] or
//! [`Pck::from_store`].
//!
//! # `unsafe`
//!
//! This crate is `#![forbid(unsafe_code)]`. All arithmetic on untrusted data
//! is checked; coefficient reads and frame lookups never panic.
//!
//! # Example
//!
//! ```
//! use octant_pck::{Pck, PckError};
//!
//! let error = Pck::from_bytes(&[]).unwrap_err();
//! assert!(matches!(error, PckError::Container(_)));
//! ```

#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![deny(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used
)]

mod error;
#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
mod file;
mod pck;

pub use error::PckError;
#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
pub use file::{FILE_ENV, FILE_NAME, File, LUNAR_PCK_FILE_ENV};
pub use pck::{
    FrameInfo, J2000_BASE_FRAME_ID, LunarOrientation, MOON_BODY_ID, Orientation, Pck, Workspace,
};

#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
impl<'a> Pck<'a> {
    /// Parses a PCK orientation container from an opened [`File`] handle.
    ///
    /// Honours the verification mode requested when the file was opened and
    /// caches a successful payload verification on the handle.
    ///
    /// # Errors
    ///
    /// See [`File::pck`].
    pub fn from_file(file: &'a File) -> Result<Self, PckError> {
        file.pck()
    }
}
