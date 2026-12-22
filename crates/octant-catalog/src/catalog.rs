//! Borrowed catalog view and allocation-free resolver.

use core::cmp::Ordering;

use octant_data::ids::{BankKind, CatalogIdKind, CatalogKeyKind};
use octant_data::{
    CatalogBank as RawCatalogBank, Container, DataError, DataStore, Section, Verify,
};

use crate::normalize::{cmp_query_to_key, query_is_empty};
use crate::types::{BodyName, Elements, Lookup, ResolveError, SmallBody, TargetId};

/// A validated, borrowed small-body catalog (`OCTCAT1` bank in a v6
/// container).
///
/// The catalog borrows the complete container byte slice; parsing and every
/// lookup are allocation-free. Container validation (including the chunked
/// payload SHA-256 with [`Verify::Payload`]) is delegated to
/// [`octant_data::Container::parse`], which also validates the `OCTCAT1`
/// header, SoA columns, string pool and sorted key/ID indexes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Catalog<'a> {
    bytes: &'a [u8],
    bank: RawCatalogBank<'a>,
}

impl<'a> Catalog<'a> {
    /// Parses and validates a container, verifying the payload SHA-256.
    ///
    /// The container must contain one catalog service section (`bank_kind =
    /// 3`, `series_id = 1`, `bank_mode = 1`). Containers without a catalog
    /// section, or with more than one, are rejected with
    /// [`DataError::InvalidSection`].
    ///
    /// # Errors
    ///
    /// Returns [`DataError`] for any container, checksum, section or catalog
    /// bank validation failure.
    pub fn from_bytes(bytes: &'a [u8]) -> Result<Self, DataError> {
        Self::from_bytes_with_verify(bytes, Verify::Payload)
    }

    /// Parses and validates a container with an explicit [`Verify`] mode.
    ///
    /// [`Verify::HeaderOnly`] skips the payload SHA-256; structural validation
    /// of the container and the `OCTCAT1` bank still runs. Use it only for
    /// bytes verified by another trusted path.
    ///
    /// # Errors
    ///
    /// See [`Catalog::from_bytes`].
    pub fn from_bytes_with_verify(bytes: &'a [u8], verify: Verify) -> Result<Self, DataError> {
        let container = Container::parse(bytes, verify)?;
        Self::from_container(container)
    }

    /// Parses a container from any [`DataStore`], verifying the payload.
    ///
    /// # Errors
    ///
    /// See [`Catalog::from_bytes`].
    pub fn from_store<S>(store: &'a S) -> Result<Self, DataError>
    where
        S: DataStore + ?Sized,
    {
        Self::from_bytes(store.as_bytes())
    }

    /// Parses a container from any [`DataStore`] with an explicit
    /// [`Verify`] mode.
    ///
    /// # Errors
    ///
    /// See [`Catalog::from_bytes`].
    pub fn from_store_with_verify<S>(store: &'a S, verify: Verify) -> Result<Self, DataError>
    where
        S: DataStore + ?Sized,
    {
        Self::from_bytes_with_verify(store.as_bytes(), verify)
    }

    /// Builds a catalog from an already validated container.
    pub(crate) fn from_container(container: Container<'a>) -> Result<Self, DataError> {
        let bytes = container.bytes();
        let mut bank: Option<RawCatalogBank<'a>> = None;
        for section in container.sections() {
            if section.bank_kind != BankKind::Catalog.id() {
                continue;
            }
            if bank.is_some() {
                return Err(DataError::InvalidSection);
            }
            let parsed = validated_catalog_section(&section)?;
            bank = Some(parsed);
        }
        let bank = bank.ok_or(DataError::InvalidSection)?;
        Ok(Self { bytes, bank })
    }

    /// Returns the complete container byte slice this catalog borrows.
    #[must_use]
    pub const fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Returns the raw `OCTCAT1` bank view borrowed from this catalog.
    #[must_use]
    pub const fn bank(&self) -> &RawCatalogBank<'a> {
        &self.bank
    }

    /// Returns a copy of the raw `OCTCAT1` bank view.
    ///
    /// [`octant_data::CatalogBank`] is `Copy`, so this is a cheap handle to
    /// the same validated bank.
    #[must_use]
    pub const fn raw_bank(&self) -> RawCatalogBank<'a> {
        self.bank
    }

    /// Returns the number of small-body entries in the catalog.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.bank.len()
    }

    /// Returns `true` when the catalog has no entries.
    ///
    /// A validated `OCTCAT1` bank always has at least one entry, so this is
    /// `false` for values produced by the parser.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.bank.is_empty()
    }

    /// Returns the decoded entry at `index`, or `None` when out of bounds.
    #[must_use]
    pub fn get(&self, index: u32) -> Option<SmallBody<'a>> {
        let index = usize::try_from(index).ok()?;
        self.body_at(index)
    }

    /// Resolves a lookup request to a unique small body.
    ///
    /// Identifiers are searched in the sorted ID index; names, aliases and
    /// designations are normalized and searched in the sorted key index. When
    /// several distinct bodies match, the unique maximum `priority` wins; a
    /// tie returns [`ResolveError::Ambiguous`] or
    /// [`ResolveError::AmbiguousName`] with the number of tied bodies.
    ///
    /// # Errors
    ///
    /// Returns [`ResolveError::NotFound`] when nothing matches (including an
    /// empty query) and the ambiguous variants on equal-priority ties.
    pub fn resolve(&self, lookup: Lookup<'_>) -> Result<SmallBody<'a>, ResolveError> {
        match lookup {
            Lookup::Id(id) => self.resolve_id(id),
            Lookup::Name(name) => self.resolve_name(name),
            Lookup::Packed(packed) => self.resolve_packed(packed),
        }
    }

    /// Resolves a name, designation or alias.
    ///
    /// All key-index kinds are searched after normalization. Multiple keys for
    /// the same body are collapsed using their highest priority.
    ///
    /// # Errors
    ///
    /// See [`Catalog::resolve`].
    pub fn resolve_name(&self, name: BodyName<'_>) -> Result<SmallBody<'a>, ResolveError> {
        self.resolve_key(name.0, false)
    }

    /// Resolves a packed MPC designation (key kind `PackedMpc` only).
    ///
    /// The query is normalized like a name lookup; keys of other kinds are
    /// ignored.
    ///
    /// # Errors
    ///
    /// See [`Catalog::resolve`].
    pub fn resolve_packed(&self, packed: &str) -> Result<SmallBody<'a>, ResolveError> {
        self.resolve_key(packed, true)
    }

    /// Resolves a NAIF, legacy or MPC identifier.
    ///
    /// The sorted ID index is searched by the numeric identifier value.
    /// [`TargetId::Naif`] considers every stored `id_kind`;
    /// [`TargetId::Legacy`] considers legacy SPK entries and
    /// [`TargetId::Mpc`] considers MPC entries. Multiple entries for one body
    /// are collapsed using their highest priority.
    ///
    /// # Errors
    ///
    /// See [`Catalog::resolve`].
    pub fn resolve_id(&self, id: TargetId) -> Result<SmallBody<'a>, ResolveError> {
        let (value, required_kind) = match id {
            TargetId::Naif(value) => (value, None),
            TargetId::Legacy(value) => (value, Some(CatalogIdKind::LegacySpk.id())),
            TargetId::Mpc(value) => {
                let Ok(value) = i32::try_from(value) else {
                    return Err(ResolveError::NotFound);
                };
                (value, Some(CatalogIdKind::Mpc.id()))
            }
        };
        let (start, end) = self.id_range(value);
        let mut selection = Selection::default();
        let mut group: Option<(u32, u8)> = None;
        for index in start..end {
            let Some(entry) = self.bank.id(index) else {
                break;
            };
            if required_kind.is_some_and(|kind| entry.id_kind != kind) {
                continue;
            }
            match group {
                Some((body, priority)) if body == entry.body_index => {
                    group = Some((body, priority.max(entry.priority)));
                }
                Some((body, priority)) => {
                    selection.consider(body, priority);
                    group = Some((entry.body_index, entry.priority));
                }
                None => {
                    group = Some((entry.body_index, entry.priority));
                }
            }
        }
        if let Some((body, priority)) = group {
            selection.consider(body, priority);
        }
        selection.finish(self)
    }

    fn body_at(&self, index: usize) -> Option<SmallBody<'a>> {
        let entry = self.bank.entry(index)?;
        let packed_designation = self.packed_designation(entry.index);
        Some(SmallBody {
            index: entry.index,
            spk_id: entry.spk_id,
            legacy_id: (entry.legacy_id > 0).then_some(entry.legacy_id),
            name: entry.name,
            packed_designation,
            orbit_class: entry.orbit_class,
            condition_code: entry.condition_code,
            elements: entry.elements.map(Elements::from),
        })
    }

    fn packed_designation(&self, body_index: u32) -> Option<&'a str> {
        let count = self.bank.key_count();
        let mut best: Option<(u8, &'a str)> = None;
        for index in 0..count {
            let Some(raw) = self.bank.raw_key_entry(index) else {
                break;
            };
            if raw.body_index != body_index || raw.key_kind != CatalogKeyKind::PackedMpc.id() {
                continue;
            }
            let Some(key) = self.bank.key_str(&raw) else {
                continue;
            };
            let replace = match best {
                None => true,
                Some((priority, current)) => {
                    raw.priority > priority || (raw.priority == priority && key < current)
                }
            };
            if replace {
                best = Some((raw.priority, key));
            }
        }
        best.map(|(_, key)| key)
    }

    fn id_range(&self, target: i32) -> (usize, usize) {
        let count = self.bank.id_count();
        let start = self.lower_bound_id(count, target);
        let end = self.upper_bound_id(count, start, target);
        (start, end)
    }

    fn lower_bound_id(&self, count: usize, target: i32) -> usize {
        let mut low = 0;
        let mut high = count;
        while low < high {
            let middle = low + (high - low) / 2;
            match self.bank.id(middle) {
                Some(entry) if entry.id < target => low = middle + 1,
                Some(_) => high = middle,
                None => high = middle,
            }
        }
        low
    }

    fn upper_bound_id(&self, count: usize, start: usize, target: i32) -> usize {
        let mut low = start;
        let mut high = count;
        while low < high {
            let middle = low + (high - low) / 2;
            match self.bank.id(middle) {
                Some(entry) if entry.id <= target => low = middle + 1,
                Some(_) => high = middle,
                None => high = middle,
            }
        }
        low
    }

    fn key_range(&self, query: &str) -> Option<(usize, usize)> {
        if query_is_empty(query) {
            return None;
        }
        let count = self.bank.key_count();
        let start = self.lower_bound_key(count, query);
        let end = self.upper_bound_key(count, start, query);
        (start < end).then_some((start, end))
    }

    fn lower_bound_key(&self, count: usize, query: &str) -> usize {
        let mut low = 0;
        let mut high = count;
        while low < high {
            let middle = low + (high - low) / 2;
            match self.bank.key(middle) {
                Some(key) => {
                    if cmp_query_to_key(query, key.key) == Ordering::Greater {
                        low = middle + 1;
                    } else {
                        high = middle;
                    }
                }
                None => high = middle,
            }
        }
        low
    }

    fn upper_bound_key(&self, count: usize, start: usize, query: &str) -> usize {
        let mut low = start;
        let mut high = count;
        while low < high {
            let middle = low + (high - low) / 2;
            match self.bank.key(middle) {
                Some(key) => {
                    if cmp_query_to_key(query, key.key) == Ordering::Less {
                        high = middle;
                    } else {
                        low = middle + 1;
                    }
                }
                None => high = middle,
            }
        }
        low
    }

    fn resolve_key(&self, query: &str, packed_only: bool) -> Result<SmallBody<'a>, ResolveError> {
        let Some((start, end)) = self.key_range(query) else {
            return Err(ResolveError::NotFound);
        };
        let required_kind = packed_only.then(|| CatalogKeyKind::PackedMpc.id());
        let mut selection = Selection::default();
        let mut group: Option<(u32, u8)> = None;
        for index in start..end {
            let Some(key) = self.bank.key(index) else {
                break;
            };
            if required_kind.is_some_and(|kind| key.entry.key_kind != kind) {
                continue;
            }
            let body = key.entry.body_index;
            let priority = key.entry.priority;
            match group {
                Some((current, best)) if current == body => {
                    group = Some((body, best.max(priority)));
                }
                Some((current, best)) => {
                    selection.consider(current, best);
                    group = Some((body, priority));
                }
                None => {
                    group = Some((body, priority));
                }
            }
        }
        if let Some((body, priority)) = group {
            selection.consider(body, priority);
        }
        selection.finish_name(self)
    }
}

/// Selects the unique body with the highest priority among grouped candidates.
#[derive(Default)]
struct Selection {
    best_priority: Option<u8>,
    best_body: Option<u32>,
    ties: usize,
}

impl Selection {
    fn consider(&mut self, body: u32, priority: u8) {
        match self.best_priority {
            None => {
                self.best_priority = Some(priority);
                self.best_body = Some(body);
                self.ties = 1;
            }
            Some(best) if priority > best => {
                self.best_priority = Some(priority);
                self.best_body = Some(body);
                self.ties = 1;
            }
            Some(best) if priority == best => {
                self.ties = self.ties.saturating_add(1);
            }
            Some(_) => {}
        }
    }

    fn finish<'a>(&self, catalog: &Catalog<'a>) -> Result<SmallBody<'a>, ResolveError> {
        match (self.best_body, self.ties) {
            (Some(body), 1) => catalog.get(body).ok_or(ResolveError::NotFound),
            (Some(_), candidates) => Err(ResolveError::Ambiguous { candidates }),
            _ => Err(ResolveError::NotFound),
        }
    }

    fn finish_name<'a>(&self, catalog: &Catalog<'a>) -> Result<SmallBody<'a>, ResolveError> {
        match (self.best_body, self.ties) {
            (Some(body), 1) => catalog.get(body).ok_or(ResolveError::NotFound),
            (Some(_), candidates) => Err(ResolveError::AmbiguousName { candidates }),
            _ => Err(ResolveError::NotFound),
        }
    }
}

fn validated_catalog_section<'a>(section: &Section<'a>) -> Result<RawCatalogBank<'a>, DataError> {
    if section.bank_kind != BankKind::Catalog.id() {
        return Err(DataError::UnsupportedBankKind {
            found: section.bank_kind,
        });
    }
    section.catalog_bank()
}
