//! `octant`: convenient re-exports for the VSOP87 A–E planetary theory.
//!
//! This facade ties together three crates:
//!
//! * [`octant_core`] — [`JulianDate`], [`Tdb`], [`Cartesian`], [`Spherical`],
//!   [`State`], [`Frame`], [`AU_KM`] and [`TimeError`].
//! * [`octant_data`] — the `.octant` [`Container`], [`DataStore`], `DataRoot`
//!   and `MmapStore`, plus [`DataError`] and `LoadError`.
//! * [`octant_vsop87`] — the VSOP87 evaluator, re-exported as [`vsop87`];
//! * [`octant_elp2000`] — the Moon, re-exported as [`elp2000`];
//! * [`octant_planetary`] — VSOP2013/2010 and TOP2013/2010, re-exported as
//!   [`planetary`].
//! * [`system`] — planets and the Moon in one call (`system` feature).
//!
//! # Quick start
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # #[cfg(all(feature = "vsop87a", feature = "mmap"))]
//! # {
//! use octant::{JulianDate, Vsop87};
//! use octant::vsop87::a::{Body, File};
//!
//! let root = Vsop87::open("path/to/octant-data")?;
//! let file = File::open(&root)?;
//! let dataset = file.dataset()?;
//! let state = dataset.state(Body::Earth, JulianDate::J2000)?;
//! # let _ = state;
//! # }
//! # Ok(())
//! # }
//! ```
//!
//! Data files are not bundled into the crate. Download the data archive,
//! unpack it, and point `OCTANT_DATA_DIR` (or an explicit path) at the
//! directory containing `vsop87a.octant` … `vsop87e.octant` and
//! `elp82b.octant`.
//!
//! # Moon
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # #[cfg(all(feature = "elp2000", feature = "mmap"))]
//! # {
//! use octant::JulianDate;
//! use octant::elp2000::{Elp82b, File};
//!
//! let file = File::open_from_env()?;
//! let moon = file.dataset()?;
//! let state = moon.state_cartesian(JulianDate::J2000)?;
//! # let _ = state;
//! # }
//! # Ok(())
//! # }
//! ```
//!
//! # Mixed systems
//!
//! With the `system` feature one [`System`](system::System) registers the
//! planetary containers and the Moon, and evaluates a mixed target list into a
//! date-major matrix:
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # #[cfg(all(feature = "system", feature = "mmap"))]
//! # {
//! use octant::JulianDate;
//! use octant::planetary::{Body, Theory};
//! use octant::system::{Parallelism, System, Target};
//!
//! let system = System::new();
//! let targets = [Target::planet(Theory::Vsop2013, Body::Mars), Target::moon()];
//! let dates = [JulianDate::J2000];
//! // Register the datasets first, then evaluate the mixed target list.
//! let batch = system.states_batch_vec(&targets, &dates, Parallelism::Auto)?;
//! let mars = batch.get(0, 0).expect("in range");
//! let mars_au = mars.to_cartesian_au().expect("au conversion");
//! # let _ = mars_au;
//! # }
//! # Ok(())
//! # }
//! ```
//!
//! See [`system`] for the full API, the date-major layout and the parallelism
//! modes.
//!
//! # `no_std`
//!
//! Disable default features and enable the variants you need; then parse a
//! container from a byte slice with `Dataset::from_bytes`. The portable
//! `octant-series` kernel and `octant-vsop87` build without `libm`; enable it
//! for platform-quality `sin`/`cos` when arguments exceed
//! `octant_series::LIMIT`. The `elp2000` and `planetary` features (and thus
//! `system`) require `libm` in `no_std` builds:
//!
//! ```toml
//! octant = { version = "0.1", default-features = false, features = ["vsop87a"] }
//! # Lunar or planetary theories additionally need "libm":
//! # features = ["libm", "vsop87a", "planetary"]
//! ```

#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub use octant_core::{
    AU_KM, Cartesian, DAYS_PER_JULIAN_MILLENNIUM, Frame, JD_J2000, JulianDate, Scale, Spherical,
    State, Tdb, TimeError,
};
#[cfg(all(feature = "std", feature = "copy-fallback"))]
pub use octant_data::CopyStore;
#[cfg(all(feature = "std", feature = "mmap"))]
pub use octant_data::MmapStore;
#[cfg(all(feature = "std", any(feature = "mmap", feature = "copy-fallback")))]
pub use octant_data::Store;
pub use octant_data::{
    Container, DataError, DataStore, Header, Section, Verify, sha256, verify_sha256,
};
#[cfg(feature = "std")]
pub use octant_data::{DEFAULT_MAX_FILE_SIZE, DataRoot, LoadError};
pub use octant_vsop87::EvalError;
pub use octant_vsop87::vsop87;

#[cfg(feature = "elp2000")]
pub use octant_elp2000 as elp2000;

#[cfg(feature = "planetary")]
pub use octant_planetary as planetary;

#[cfg(feature = "system")]
pub mod system;

#[cfg(feature = "std")]
use std::path::Path;

/// Convenience entry point for the VSOP87 data directory.
///
/// The root must contain the bundled `vsop87a.octant` … `vsop87e.octant`
/// files. Opening a file is done through the variant modules, for example
/// `vsop87::a::File::open`.
///
/// Only available with the `std` feature.
#[cfg(feature = "std")]
#[derive(Clone, Copy, Debug)]
pub struct Vsop87;

#[cfg(feature = "std")]
impl Vsop87 {
    /// Canonicalises a data directory and returns a [`DataRoot`].
    ///
    /// # Errors
    ///
    /// Returns [`LoadError`] when the directory does not exist or cannot be
    /// canonicalised.
    pub fn open(path: impl AsRef<Path>) -> Result<DataRoot, LoadError> {
        DataRoot::new(path)
    }

    /// Opens the data directory named by `OCTANT_DATA_DIR`.
    ///
    /// # Errors
    ///
    /// Returns [`LoadError::DataDirNotSet`] when the variable is missing.
    pub fn open_from_env() -> Result<DataRoot, LoadError> {
        DataRoot::from_env()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_reexports_are_usable() {
        let date = JulianDate::<Tdb>::from_jd(JD_J2000).expect("finite");
        assert_eq!(date.julian_millennia(), 0.0);
        let state = State::new(Cartesian::new(1.0, 2.0, 3.0), Cartesian::new(0.0, 0.0, 0.0));
        assert_eq!(state.position_array(), [1.0, 2.0, 3.0]);
        let spherical = Spherical::new(-0.5, 0.0, 1.0);
        assert!(spherical.normalized_longitude() > 0.0);
        let _ = Frame::HeliocentricEclipticJ2000;
        let _ = Tdb;
    }

    #[cfg(feature = "vsop87a")]
    #[test]
    fn vsop87_a_is_reexported() {
        assert_eq!(vsop87::a::Body::Earth.body_id(), 3);
        assert_eq!(vsop87::a::THEORY_ID, 1);
    }

    #[cfg(feature = "elp2000")]
    #[test]
    fn elp2000_is_reexported() {
        assert_eq!(elp2000::THEORY_ID, 10);
        assert_eq!(elp2000::BODY_ID, 12);
        assert_eq!(elp2000::FRAME, Frame::GeocentricEclipticJ2000);
    }

    #[cfg(feature = "planetary")]
    #[test]
    fn planetary_is_reexported() {
        assert_eq!(planetary::Theory::Vsop2013.id(), 7);
        assert_eq!(planetary::Body::Pluto.id(), 11);
        assert_eq!(
            planetary::Theory::Top2013.bodies().len(),
            5,
            "TOP holds Jupiter..Pluto only"
        );
    }

    #[cfg(feature = "std")]
    #[test]
    fn vsop87_open_rejects_missing_directory() {
        let missing = std::env::temp_dir().join("octant-facade-definitely-missing");
        assert!(matches!(
            Vsop87::open(missing),
            Err(LoadError::FileNotFound { .. })
        ));
    }
}
