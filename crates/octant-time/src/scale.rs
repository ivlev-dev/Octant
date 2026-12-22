//! Sealed time-scale markers.

mod sealed {
    pub trait Sealed {}
    pub trait UniformSealed {}
}

/// A time scale marker used by [`crate::Epoch`].
///
/// The trait is sealed: downstream crates can use the seven markers
/// ([`Tai`], [`Tt`], [`Tdb`], [`Tcg`], [`Tcb`], [`Utc`], [`Ut1`]) but cannot
/// add new implicit conversions. [`Utc`] is the only marker that does not
/// implement [`UniformScale`], because UTC days may contain a leap second.
pub trait TimeScale: sealed::Sealed + Copy + 'static {
    /// Stable upper-case name of the scale (`"TAI"`, `"TT"`, ...).
    const NAME: &'static str;
}

/// A time scale whose days always contain exactly 86 400 seconds.
///
/// Implemented for [`Tai`], [`Tt`], [`Tdb`], [`Tcg`], [`Tcb`] and [`Ut1`].
/// It gates the uniform constructors and arithmetic on [`crate::Epoch`].
pub trait UniformScale: TimeScale + sealed::UniformSealed {}

/// Scale marker for International Atomic Time (TAI).
///
/// A uniform scale with days of 86 400 SI seconds. TAI is the hub of the
/// conversion graph in this crate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Tai;

impl sealed::Sealed for Tai {}
impl sealed::UniformSealed for Tai {}
impl TimeScale for Tai {
    const NAME: &'static str = "TAI";
}
impl UniformScale for Tai {}

/// Scale marker for Terrestrial Time (TT).
///
/// `TT = TAI + 32.184 s` exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Tt;

impl sealed::Sealed for Tt {}
impl sealed::UniformSealed for Tt {}
impl TimeScale for Tt {
    const NAME: &'static str = "TT";
}
impl UniformScale for Tt {}

/// Scale marker for Barycentric Dynamical Time (TDB).
///
/// TDB differs from TT by the periodic Fairhead–Bretagnon series plus the
/// JPL mass correction, with an amplitude of about 1.7 ms.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Tdb;

impl sealed::Sealed for Tdb {}
impl sealed::UniformSealed for Tdb {}
impl TimeScale for Tdb {
    const NAME: &'static str = "TDB";
}
impl UniformScale for Tdb {}

/// Scale marker for Geocentric Coordinate Time (TCG).
///
/// `TCG - TT = L_G / (1 - L_G) * (JD_TT - JD_ref)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Tcg;

impl sealed::Sealed for Tcg {}
impl sealed::UniformSealed for Tcg {}
impl TimeScale for Tcg {
    const NAME: &'static str = "TCG";
}
impl UniformScale for Tcg {}

/// Scale marker for Barycentric Coordinate Time (TCB).
///
/// TCB is related to TDB by a constant offset and the rate `L_B`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Tcb;

impl sealed::Sealed for Tcb {}
impl sealed::UniformSealed for Tcb {}
impl TimeScale for Tcb {
    const NAME: &'static str = "TCB";
}
impl UniformScale for Tcb {}

/// Scale marker for Universal Time (UT1).
///
/// UT1 is related to TAI through an interpolated `UT1 - TAI` Earth
/// orientation value. Its day is always 86 400 seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Ut1;

impl sealed::Sealed for Ut1 {}
impl sealed::UniformSealed for Ut1 {}
impl TimeScale for Ut1 {
    const NAME: &'static str = "UT1";
}
impl UniformScale for Ut1 {}

/// Scale marker for Coordinated Universal Time (UTC).
///
/// Unlike the other scales, a UTC day may contain a leap second, so [`Utc`]
/// does not implement [`UniformScale`] and UTC operations require a
/// [`crate::LeapTable`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Utc;

impl sealed::Sealed for Utc {}
impl TimeScale for Utc {
    const NAME: &'static str = "UTC";
}
