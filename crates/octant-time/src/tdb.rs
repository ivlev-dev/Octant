//! Time-scale conversions: TAI, TT, TDB, TCG and TCB.
//!
//! Formula references are ERFA v2.0.1 (BSD-3-Clause):
//! `taitt.c`, `tttai.c`, `dtdb.c`, `tttcg.c`, `tcgtt.c`, `tcbtdb.c` and
//! `tdbtcb.c`.

use crate::epoch::{Epoch, SECONDS_PER_DAY};
use crate::error::TimeError;
use crate::math::sin;
use crate::scale::{Tai, Tcb, Tcg, Tdb, Tt};
use crate::tables::DTDB_TERMS;

/// Number of seconds between TT and TAI: `TT = TAI + 32.184 s`.
pub const TTMTAI: f64 = 32.184;

/// Rate `L_G` relating TCG and TT (`6.969290134e-10`).
pub const ELG: f64 = 6.969290134e-10;

/// Rate `L_B` relating TCB and TDB (`1.550519768e-8`).
pub const ELB: f64 = 1.550519768e-8;

/// Constant offset `TDB0` relating TDB and TCB (`-6.55e-5 s`).
pub const TDB0: f64 = -6.55e-5;

/// Days since the 1977-01-01 reference epoch
/// `JD 2443144.5003725` (1977-01-01 00:00:32.184 in the nominal grid).
#[inline]
fn days_since_reference(day: i64, sec: f64) -> f64 {
    (day as f64 + 8400.0) + (sec - 32.184) / SECONDS_PER_DAY
}

/// Returns `TDB - TT` in seconds using the full geocentric Fairhead–Bretagnon
/// model of ERFA `eraDtdb` plus the JPL planetary-mass correction.
///
/// The periodic series has 787 terms (`DTDB_TERMS`); the topocentric part
/// (Moyer/Murray terms) is zero for `u = v = 0`. The model is accurate to
/// about ±3 ns in 1950–2050 relative to JPL DE405.
///
/// # Example
///
/// ```
/// use octant_time::{Epoch, Tt};
///
/// let tt = Epoch::<Tt>::from_jd_parts(2_400_000.5, 53_736.0).expect("finite");
/// let dt = octant_time::tdb_minus_tt_geocentric(tt);
/// assert!((dt - (-5.541_284_160_984_389_9e-5)).abs() < 1e-12);
/// ```
#[must_use]
pub fn tdb_minus_tt_geocentric(tt: Epoch<Tt>) -> f64 {
    let t = tt.julian_millennia();

    // ERFA accumulates each group from the highest table index to the
    // lowest to preserve its reproducibility.
    let mut w0 = 0.0_f64;
    for term in DTDB_TERMS[0..474].iter().rev() {
        w0 += term.amp_s * sin(term.freq_rad_per_millennium * t + term.phase_rad);
    }
    let mut w1 = 0.0_f64;
    for term in DTDB_TERMS[474..679].iter().rev() {
        w1 += term.amp_s * sin(term.freq_rad_per_millennium * t + term.phase_rad);
    }
    let mut w2 = 0.0_f64;
    for term in DTDB_TERMS[679..764].iter().rev() {
        w2 += term.amp_s * sin(term.freq_rad_per_millennium * t + term.phase_rad);
    }
    let mut w3 = 0.0_f64;
    for term in DTDB_TERMS[764..784].iter().rev() {
        w3 += term.amp_s * sin(term.freq_rad_per_millennium * t + term.phase_rad);
    }
    let mut w4 = 0.0_f64;
    for term in DTDB_TERMS[784..787].iter().rev() {
        w4 += term.amp_s * sin(term.freq_rad_per_millennium * t + term.phase_rad);
    }

    let wf = t * (t * (t * (t * w4 + w3) + w2) + w1) + w0;

    // Adjustments to use JPL planetary masses instead of IAU.
    // ERFA dtdb.c: `wj` terms.
    let wj = 0.00065e-6 * sin(6069.776754 * t + 4.021194)
        + 0.00033e-6 * sin(213.299095 * t + 5.543132)
        + (-0.00196e-6 * sin(6208.294251 * t + 5.696701))
        + (-0.00173e-6 * sin(74.781599 * t + 2.435900))
        + 0.03638e-6 * t * t;

    wf + wj
}

impl Epoch<Tai> {
    /// Converts TAI to TT (`TT = TAI + 32.184 s`).
    #[must_use]
    pub fn to_tt(self) -> Epoch<Tt> {
        Epoch::<Tt>::normalize_unchecked(self.day(), self.seconds_of_day() + TTMTAI)
    }
}

impl Epoch<Tt> {
    /// Converts TT to TAI (`TAI = TT - 32.184 s`).
    #[must_use]
    pub fn to_tai(self) -> Epoch<Tai> {
        Epoch::<Tai>::normalize_unchecked(self.day(), self.seconds_of_day() - TTMTAI)
    }

    /// Converts TT to TDB by adding `tdb_minus_tt_geocentric(self)`.
    #[must_use]
    pub fn to_tdb(self) -> Epoch<Tdb> {
        let delta = tdb_minus_tt_geocentric(self);
        Epoch::<Tdb>::normalize_unchecked(self.day(), self.seconds_of_day() + delta)
    }

    /// Converts TT to TCG using `L_G / (1 - L_G)` and the 1977 reference
    /// epoch.
    #[must_use]
    pub fn to_tcg(self) -> Epoch<Tcg> {
        let elgg = ELG / (1.0 - ELG);
        let offset_seconds =
            elgg * days_since_reference(self.day(), self.seconds_of_day()) * SECONDS_PER_DAY;
        Epoch::<Tcg>::normalize_unchecked(self.day(), self.seconds_of_day() + offset_seconds)
    }
}

impl Epoch<Tdb> {
    /// One-shot conversion to the single-`f64` [`octant_core::JulianDate`]
    /// with the `octant-core` TDB marker.
    ///
    /// The conversion rounds to one `f64` Julian Date; near J2000 one ULP is
    /// about 40.2 microseconds, so round-tripping loses the two-part epoch
    /// precision. Use [`Epoch<Tdb>`] directly inside numerical computations.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::NonFinite`] if the constructed Julian Date is
    /// not finite (practically unreachable for a valid epoch).
    pub fn to_julian_date(self) -> Result<octant_core::JulianDate<octant_core::Tdb>, TimeError> {
        let jd = self.to_jd_f64();
        if !jd.is_finite() {
            return Err(TimeError::NonFinite);
        }
        octant_core::JulianDate::from_jd(jd).map_err(|_| TimeError::NonFinite)
    }

    /// Reconstructs a two-part TDB epoch from a single-`f64`
    /// [`octant_core::JulianDate`].
    ///
    /// The integer day and fractional day are split before adding to the
    /// epoch grid so the available seconds are retained; precision already
    /// lost in the single `f64` JD cannot be recovered.
    ///
    /// # Errors
    ///
    /// Returns [`TimeError::NonFinite`] for a non-finite JD and
    /// [`TimeError::OutOfRange`] outside the supported calendar range.
    pub fn from_julian_date(
        jd: octant_core::JulianDate<octant_core::Tdb>,
    ) -> Result<Self, TimeError> {
        let value = jd.to_jd();
        if !value.is_finite() {
            return Err(TimeError::NonFinite);
        }
        let shifted = value - crate::epoch::JD_DAY_ZERO;
        if !shifted.is_finite() || shifted.abs() > 1.0e15 {
            return Err(TimeError::OutOfRange);
        }
        let day_f = crate::math::floor(shifted);
        let day = day_f as i64;
        let sec = (shifted - day_f) * SECONDS_PER_DAY;
        Epoch::<Tdb>::new(day, sec)
    }

    /// Converts TDB to TT by subtracting `tdb_minus_tt_geocentric(self)`.
    #[must_use]
    pub fn to_tt(self) -> Epoch<Tt> {
        let delta = tdb_minus_tt_geocentric(Epoch::<Tt>::from_normalized(
            self.day(),
            self.seconds_of_day(),
        ));
        Epoch::<Tt>::normalize_unchecked(self.day(), self.seconds_of_day() - delta)
    }

    /// Converts TDB to TCB using `ELB` and `TDB0`.
    ///
    /// `TCB - TDB = (L_B * (JD_TDB - JD_ref) * 86400 - TDB0) / (1 - L_B)`
    /// in seconds (algebraically equivalent to ERFA `eraTdbtcb`).
    #[must_use]
    pub fn to_tcb(self) -> Epoch<Tcb> {
        let d = days_since_reference(self.day(), self.seconds_of_day());
        let shift_seconds = (ELB * d * SECONDS_PER_DAY - TDB0) / (1.0 - ELB);
        Epoch::<Tcb>::normalize_unchecked(self.day(), self.seconds_of_day() + shift_seconds)
    }
}

impl Epoch<Tcg> {
    /// Converts TCG to TT using `L_G` and the 1977 reference epoch.
    #[must_use]
    pub fn to_tt(self) -> Epoch<Tt> {
        let days = days_since_reference(self.day(), self.seconds_of_day());
        let offset_seconds = -ELG * days * SECONDS_PER_DAY;
        Epoch::<Tt>::normalize_unchecked(self.day(), self.seconds_of_day() + offset_seconds)
    }
}

impl Epoch<Tcb> {
    /// Converts TCB to TDB using ERFA `eraTcbtdb`.
    ///
    /// `TDB = TCB + TDB0/86400 - L_B * (TCB - JD_ref)` in days.
    #[must_use]
    pub fn to_tdb(self) -> Epoch<Tdb> {
        let d = days_since_reference(self.day(), self.seconds_of_day());
        let offset_seconds = TDB0 - ELB * d * SECONDS_PER_DAY;
        Epoch::<Tdb>::normalize_unchecked(self.day(), self.seconds_of_day() + offset_seconds)
    }
}
