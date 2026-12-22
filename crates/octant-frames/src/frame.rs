//! Reference-frame markers and pure rotations between frames.

use core::marker::PhantomData;

use crate::mat::Mat3;
use crate::rot::Rot3;

mod sealed {
    pub trait Sealed {}
}

/// A reference frame marker.
///
/// The trait is sealed: downstream crates can use the provided markers and
/// write generic code over frames, but cannot introduce new frames.
pub trait ReferenceFrame: sealed::Sealed + Copy + 'static {
    /// Stable short name of the frame.
    const NAME: &'static str;
}

macro_rules! frame {
    ($(#[$meta:meta])* $name:ident, $label:literal) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct $name;

        impl sealed::Sealed for $name {}

        impl ReferenceFrame for $name {
            const NAME: &'static str = $label;
        }
    };
}

frame!(
    /// The International Celestial Reference System (ICRS/ICRF).
    ///
    /// Axes coincide with the Geocentric Celestial Reference System (GCRS);
    /// the difference between ICRS and GCRS is the origin (barycentre versus
    /// geocentre). [`Transform`] does not change origins, so callers are
    /// responsible for applying a GCRS vector when a geocentric position is
    /// intended.
    Icrs,
    "ICRS"
);

/// Alias for [`Icrs`]: the GCRS axes coincide with ICRS.
///
/// The alias exists for readable signatures such as
/// `Transform<Icrs, Itrs>` documented as GCRS to ITRS; the caller is
/// responsible for the geocentric origin.
pub type Gcrs = Icrs;

frame!(
    /// The mean equator and equinox of J2000.0.
    EquatorJ2000,
    "EquatorJ2000"
);

frame!(
    /// The mean ecliptic and equinox of J2000.0.
    EclipticJ2000,
    "EclipticJ2000"
);

frame!(
    /// The mean equator and equinox of date (IAU 2006 precession).
    EquatorOfDate,
    "EquatorOfDate"
);

frame!(
    /// The true equator and equinox of date (IAU 2006 precession and nutation).
    TrueEquatorOfDate,
    "TrueEquatorOfDate"
);

frame!(
    /// The Celestial Intermediate Reference System.
    Cirs,
    "CIRS"
);

frame!(
    /// The Terrestrial Intermediate Reference System, before polar motion.
    Tirs,
    "TIRS"
);

frame!(
    /// The International Terrestrial Reference System.
    Itrs,
    "ITRS"
);

/// Precession-nutation model selector.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PnModel {
    /// IAU 2006 (P03) precession plus IAU 2000B nutation.
    ///
    /// This is the combination of `eraPfw06` and `eraNut00b`, not the
    /// classical ERFA `eraPnm00b` matrix (which uses IAU 2000 precession).
    #[default]
    Iau2006_2000B,
    /// IAU 2006/2000A: P03 precession plus IAU 2006/2000A nutation.
    ///
    /// Available when the `iau2000a` feature is enabled; otherwise functions
    /// using this variant return
    /// [`FrameError::ModelUnavailable`](crate::FrameError::ModelUnavailable).
    Iau2006_2000A,
}

/// A pure rotation `F -> T`: coordinates in `F` are transformed to `T`.
///
/// The transform changes only the orientation of the axes, never the origin.
/// Applying `Transform<Icrs, Itrs>` to a geocentric vector yields ITRS
/// coordinates; applying it to a barycentric vector would rotate the
/// barycentric direction without moving the origin to the geocentre.
///
/// Non-finite vectors are not validated by the `apply_*` methods, mirroring
/// the plain value types of `octant-core`. Angles and epochs passed to the
/// constructors of concrete transforms are validated by those constructors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform<F: ReferenceFrame, T: ReferenceFrame> {
    rot: Rot3,
    _marker: PhantomData<fn() -> (F, T)>,
}

impl<F: ReferenceFrame, T: ReferenceFrame> Transform<F, T> {
    /// The identity rotation from a frame to itself.
    #[must_use]
    pub const fn identity() -> Self {
        Self {
            rot: Rot3::IDENTITY,
            _marker: PhantomData,
        }
    }

    /// Wraps an existing rotation.
    #[must_use]
    pub const fn from_rot3(rot: Rot3) -> Self {
        Self {
            rot,
            _marker: PhantomData,
        }
    }

    /// Returns the rotation matrix.
    #[must_use]
    pub fn matrix(&self) -> Mat3 {
        self.rot.matrix
    }

    /// Returns the derivative of the rotation matrix with respect to TT days.
    #[must_use]
    pub fn rate(&self) -> Mat3 {
        self.rot.rate
    }

    /// Applies the rotation to a position vector.
    #[must_use]
    pub fn apply_position(&self, p: [f64; 3]) -> [f64; 3] {
        self.rot.apply_position(p)
    }

    /// Applies the rotation to a position and a velocity in units per day.
    #[must_use]
    pub fn apply_state_per_day(&self, p: [f64; 3], v_per_day: [f64; 3]) -> ([f64; 3], [f64; 3]) {
        self.rot.apply_state_per_day(p, v_per_day)
    }

    /// Applies the rotation to a position and a velocity in units per second.
    #[must_use]
    pub fn apply_state_per_second(
        &self,
        p: [f64; 3],
        v_per_second: [f64; 3],
    ) -> ([f64; 3], [f64; 3]) {
        self.rot.apply_state_per_second(p, v_per_second)
    }

    /// Returns the inverse transform `T -> F`.
    #[must_use]
    pub fn inverse(&self) -> Transform<T, F> {
        Transform::from_rot3(self.rot.inverse())
    }

    /// Composes `self: F -> T` with `next: T -> U`, yielding `F -> U`.
    #[must_use]
    pub fn then<U: ReferenceFrame>(&self, next: &Transform<T, U>) -> Transform<F, U> {
        Transform::from_rot3(self.rot.then(next.rot))
    }

    /// Returns the underlying [`Rot3`].
    pub(crate) fn rot3(&self) -> Rot3 {
        self.rot
    }
}
