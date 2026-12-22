//! Borrowed star catalog view and allocation-free iterator.
//!
//! The wire format and all structural validation live in
//! [`octant_data::StarCatalogBank`]; this module converts validated records to
//! [`StarEntry`] values containing the checked [`Star`] type. No allocation,
//! `unsafe` or panicking path is used here.

use core::iter::FusedIterator;

use octant_data::{
    Container, DataError, DataStore, STAR_CATALOG_MASK, STAR_CATALOG_SHIFT, STAR_FLAG_HAS_NAME,
    STAR_FLAG_HAS_RV, StarCatalogBank, StarRecord, Verify,
};
use octant_time::{Epoch, Tdb};

use crate::Star;

/// A validated star catalog entry with catalog metadata.
///
/// The entry owns the validated [`Star`] and borrows an optional display name
/// from the catalog container. `flags` are the raw record flags defined by the
/// `OCTSTR1` schema (`STAR_FLAG_*`, `STAR_CATALOG_*` constants).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StarEntry<'a> {
    index: u32,
    source_id: u64,
    star: Star,
    flags: u8,
    name: &'a str,
}

impl<'a> StarEntry<'a> {
    /// Returns the zero-based catalog index of this entry.
    #[must_use]
    pub const fn index(&self) -> u32 {
        self.index
    }

    /// Returns the catalog source identifier (`HIP` or Gaia `source_id`).
    #[must_use]
    pub const fn source_id(&self) -> u64 {
        self.source_id
    }

    /// Returns the validated ICRS star astrometry.
    #[must_use]
    pub const fn star(&self) -> Star {
        self.star
    }

    /// Returns the raw record flags (`STAR_FLAG_*` and `STAR_CATALOG_*`).
    #[must_use]
    pub const fn flags(&self) -> u8 {
        self.flags
    }

    /// Returns the display name, or `""` when the record has no name.
    #[must_use]
    pub const fn name(&self) -> &'a str {
        self.name
    }

    /// Returns whether the record carries a measured radial velocity.
    #[must_use]
    pub const fn has_rv(&self) -> bool {
        self.flags & STAR_FLAG_HAS_RV != 0
    }

    /// Returns whether the record carries a name.
    #[must_use]
    pub const fn has_name(&self) -> bool {
        self.flags & STAR_FLAG_HAS_NAME != 0
    }

    /// Returns the catalog kind: `0` other, `1` Hipparcos, `2` Gaia.
    #[must_use]
    pub const fn catalog_kind(&self) -> u8 {
        (self.flags & STAR_CATALOG_MASK) >> STAR_CATALOG_SHIFT
    }
}

/// A validated, zero-copy star catalog from a v6 container.
///
/// The catalog borrows the complete container byte slice and the validated
/// `OCTSTR1` payload view. Parsing is delegated to [`Container::parse`] and
/// [`Container::star_catalog`]; checksum verification and structural checks
/// follow the requested [`Verify`] mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StarCatalog<'a> {
    bytes: &'a [u8],
    bank: StarCatalogBank<'a>,
}

impl<'a> StarCatalog<'a> {
    /// Parses and validates a container, verifying the payload SHA-256.
    ///
    /// The container must carry one star catalog service section (`bank_kind =
    /// 4`, `aux_kind = 4`, `aux_schema = 1`, `series_id = 5`). Missing or
    /// duplicate sections are rejected with [`DataError::InvalidSection`].
    ///
    /// # Errors
    ///
    /// Returns [`DataError`] for any container, checksum, section or star
    /// catalog payload validation failure.
    pub fn from_bytes(bytes: &'a [u8]) -> Result<Self, DataError> {
        Self::from_bytes_with_verify(bytes, Verify::Payload)
    }

    /// Parses and validates a container with an explicit [`Verify`] mode.
    ///
    /// [`Verify::HeaderOnly`] skips the payload SHA-256; structural validation
    /// of the container and the `OCTSTR1` payload still runs. Use it only for
    /// bytes verified by another trusted path.
    ///
    /// # Errors
    ///
    /// See [`StarCatalog::from_bytes`].
    pub fn from_bytes_with_verify(bytes: &'a [u8], verify: Verify) -> Result<Self, DataError> {
        let container = Container::parse(bytes, verify)?;
        Self::from_container(container)
    }

    /// Parses a container from any [`DataStore`], verifying the payload.
    ///
    /// # Errors
    ///
    /// See [`StarCatalog::from_bytes`].
    pub fn from_store<S>(store: &'a S) -> Result<Self, DataError>
    where
        S: DataStore + ?Sized,
    {
        Self::from_bytes(store.as_bytes())
    }

    /// Parses a container from any [`DataStore`] with an explicit [`Verify`]
    /// mode.
    ///
    /// # Errors
    ///
    /// See [`StarCatalog::from_bytes`].
    pub fn from_store_with_verify<S>(store: &'a S, verify: Verify) -> Result<Self, DataError>
    where
        S: DataStore + ?Sized,
    {
        Self::from_bytes_with_verify(store.as_bytes(), verify)
    }

    /// Builds a catalog from an already validated container.
    pub(crate) fn from_container(container: Container<'a>) -> Result<Self, DataError> {
        let bytes = container.bytes();
        let bank = container.star_catalog()?;
        Ok(Self { bytes, bank })
    }

    /// Returns the complete container byte slice this catalog borrows.
    #[must_use]
    pub const fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Returns the raw validated `StarCatalogBank` view.
    #[must_use]
    pub const fn bank(&self) -> &StarCatalogBank<'a> {
        &self.bank
    }

    /// Returns a copy of the raw validated `StarCatalogBank` view.
    ///
    /// [`StarCatalogBank`] is `Copy`, so this is a cheap handle to the same
    /// validated bank.
    #[must_use]
    pub const fn raw_bank(&self) -> StarCatalogBank<'a> {
        self.bank
    }

    /// Returns the number of stars in the catalog.
    #[must_use]
    pub fn len(&self) -> usize {
        self.bank.len()
    }

    /// Returns `true` when the catalog has no entries.
    ///
    /// A validated `OCTSTR1` payload always has at least one entry, so this is
    /// `false` for values produced by the parser.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bank.is_empty()
    }

    /// Returns the validated entry at `index`, or `None` when out of bounds.
    #[must_use]
    pub fn entry(&self, index: usize) -> Option<StarEntry<'a>> {
        let record = self.bank.get(index)?;
        entry_from_record(record)
    }

    /// Returns the converted [`Star`] at `index`, or `None` when out of
    /// bounds.
    #[must_use]
    pub fn get(&self, index: usize) -> Option<Star> {
        self.entry(index).map(|entry| entry.star())
    }

    /// Iterates over all catalog entries in `source_id` order.
    #[must_use]
    pub fn iter(&self) -> StarEntries<'a> {
        StarEntries {
            catalog: *self,
            index: 0,
        }
    }

    /// Finds an entry by its source identifier with a binary search.
    #[must_use]
    pub fn find_by_id(&self, source_id: u64) -> Option<StarEntry<'a>> {
        let record = self.bank.find_by_source_id(source_id)?;
        entry_from_record(record)
    }

    /// Finds a source identifier and returns its converted [`Star`].
    #[must_use]
    pub fn resolve_id(&self, source_id: u64) -> Option<Star> {
        self.find_by_id(source_id).map(|entry| entry.star())
    }

    /// Returns the `(minimum, maximum)` reference epochs of the catalog as
    /// TDB epochs.
    ///
    /// Returns `None` only if a value that already passed payload validation
    /// cannot be represented by `octant-time` (defensive).
    #[must_use]
    pub fn epoch_bounds(&self) -> Option<(Epoch<Tdb>, Epoch<Tdb>)> {
        let (min, max) = self.bank.epoch_bounds();
        let min = Epoch::<Tdb>::from_parts(i64::from(min.day), min.sec).ok()?;
        let max = Epoch::<Tdb>::from_parts(i64::from(max.day), max.sec).ok()?;
        Some((min, max))
    }
}

/// Iterator over the entries of a [`StarCatalog`].
#[derive(Clone, Debug)]
pub struct StarEntries<'a> {
    catalog: StarCatalog<'a>,
    index: usize,
}

impl<'a> Iterator for StarEntries<'a> {
    type Item = StarEntry<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.index >= self.catalog.len() {
            return None;
        }
        let entry = self.catalog.entry(self.index);
        match entry {
            Some(entry) => {
                self.index = self.index.saturating_add(1);
                Some(entry)
            }
            None => {
                self.index = self.catalog.len();
                None
            }
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.catalog.len().saturating_sub(self.index);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for StarEntries<'_> {
    fn len(&self) -> usize {
        self.catalog.len().saturating_sub(self.index)
    }
}

impl FusedIterator for StarEntries<'_> {}

fn entry_from_record<'a>(record: StarRecord<'a>) -> Option<StarEntry<'a>> {
    let epoch =
        Epoch::<Tdb>::from_parts(i64::from(record.ref_epoch.day), record.ref_epoch.sec).ok()?;
    let star = Star::new(
        record.ra_rad,
        record.dec_rad,
        record.pm_ra_cosdec_rad_per_year,
        record.pm_dec_rad_per_year,
        record.parallax_arcsec,
        record.radial_velocity_km_per_s,
        epoch,
    )
    .ok()?;
    Some(StarEntry {
        index: record.index,
        source_id: record.source_id,
        star,
        flags: record.flags,
        name: record.name,
    })
}
