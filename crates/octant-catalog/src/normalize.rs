//! Allocation-free query normalization matching the `OCTCAT1` stored keys.
//!
//! Stored keys are normalized by the bank builder and checked by
//! `octant_data::CatalogBank`: ASCII lowercase, ASCII spaces trimmed at both
//! ends, internal runs of ASCII spaces collapsed to one, and non-ASCII bytes
//! preserved verbatim. The resolver applies the same transformation to a
//! query while comparing it lazily against stored keys, so no stack buffer or
//! heap allocation is needed even for long or malformed queries.

use core::cmp::Ordering;

/// Iterator over the normalized bytes of a query string.
pub(crate) struct NormalizedBytes<'a> {
    bytes: &'a [u8],
    index: usize,
}

impl<'a> NormalizedBytes<'a> {
    /// Creates a normalized view over `input`.
    pub(crate) fn new(input: &'a str) -> Self {
        let bytes = input.as_bytes();
        let mut start = 0;
        let mut end = bytes.len();
        while start < end && bytes.get(start) == Some(&b' ') {
            start += 1;
        }
        while end > start && bytes.get(end - 1) == Some(&b' ') {
            end -= 1;
        }
        let trimmed = bytes.get(start..end).unwrap_or(&[]);
        Self {
            bytes: trimmed,
            index: 0,
        }
    }

    /// Returns `true` when normalization yields an empty key.
    pub(crate) fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }
}

impl Iterator for NormalizedBytes<'_> {
    type Item = u8;

    fn next(&mut self) -> Option<u8> {
        let byte = *self.bytes.get(self.index)?;
        self.index += 1;
        if byte == b' ' {
            // The input was trimmed, so a space is always followed by a
            // non-space byte; collapse the whole run into one emitted space.
            while self.bytes.get(self.index) == Some(&b' ') {
                self.index += 1;
            }
            return Some(b' ');
        }
        Some(byte.to_ascii_lowercase())
    }
}

/// Returns `true` when the query has no bytes after normalization.
pub(crate) fn query_is_empty(query: &str) -> bool {
    NormalizedBytes::new(query).is_empty()
}

/// Compares the normalized query with an already-normalized stored key.
///
/// Returns [`Ordering::Equal`] exactly when the normalized query equals the
/// stored key bytes.
pub(crate) fn cmp_query_to_key(query: &str, key: &str) -> Ordering {
    let mut query = NormalizedBytes::new(query);
    let mut key = key.as_bytes().iter().copied();
    loop {
        match (query.next(), key.next()) {
            (Some(left), Some(right)) => match left.cmp(&right) {
                Ordering::Equal => {}
                order => return order,
            },
            (Some(_), None) => return Ordering::Greater,
            (None, Some(_)) => return Ordering::Less,
            (None, None) => return Ordering::Equal,
        }
    }
}
