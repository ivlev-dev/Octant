//! Optional container index (`OCTIDX1`, header flag bit 1).
//!
//! The index is a small optional blob referenced by the v4 header
//! (`index_offset`/`index_len`). It stores a sorted table of `(target, center)`
//! pairs with the section-table range and edge-table range belonging to each
//! pair, followed by a table of graph edges that reference a pair. All offsets
//! inside the blob are relative to its start:
//!
//! * 64-byte header (`OCTIDX1\0`, version `1`, header length `64`, pair/edge
//!   counts and table offsets/lengths);
//! * `pair_count` 32-byte pair entries:
//!   `target: i32`, `center: i32`, `section_start: u32`,
//!   `section_count: u32`, `edge_start: u32`, `edge_count: u32`,
//!   `reserved: u64 = 0`;
//! * `edge_count` 16-byte edge entries:
//!   `target: i32`, `center: i32`, `pair_index: u32`, `reserved: u32 = 0`.
//!
//! Bytes outside the header, pair table and edge table must be zero.

use crate::container::{Container, Section, read_i32, read_u16, read_u32, read_u64};
use crate::error::DataError;

/// Index blob magic bytes (`OCTIDX1` plus a NUL terminator).
pub const INDEX_MAGIC: [u8; 8] = *b"OCTIDX1\0";

/// Revision stored at offset 8 of the index header.
pub const INDEX_VERSION: u16 = 1;

/// Size of the fixed index header in bytes.
pub const INDEX_HEADER_LEN: usize = 64;

/// Size of one pair entry in bytes.
pub const INDEX_PAIR_LEN: usize = 32;

/// Size of one edge entry in bytes.
pub const INDEX_EDGE_LEN: usize = 16;

/// One `(target, center)` pair entry of a container index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IndexPair {
    /// Target identifier.
    pub target: i32,
    /// Center identifier.
    pub center: i32,
    /// First section-table index belonging to this pair.
    pub section_start: u32,
    /// Number of contiguous sections belonging to this pair.
    pub section_count: u32,
    /// First edge-table index belonging to this pair.
    pub edge_start: u32,
    /// Number of edges belonging to this pair.
    pub edge_count: u32,
    /// Reserved, must be zero.
    pub reserved: u64,
}

/// One graph edge entry of a container index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IndexEdge {
    /// Target identifier (must match the referenced pair).
    pub target: i32,
    /// Center identifier (must match the referenced pair).
    pub center: i32,
    /// Referenced pair-table index.
    pub pair_index: u32,
    /// Reserved, must be zero.
    pub reserved: u32,
}

/// Decoded view over a validated `OCTIDX1` index blob.
#[derive(Clone, Copy, Debug)]
pub struct ContainerIndex<'a> {
    bytes: &'a [u8],
    container_bytes: &'a [u8],
    pair_count: usize,
    edge_count: usize,
    pairs_offset: usize,
    edges_offset: usize,
}

impl<'a> ContainerIndex<'a> {
    /// Parses and validates an index blob against the container sections.
    pub(crate) fn parse(bytes: &'a [u8], container: &Container<'a>) -> Result<Self, DataError> {
        if bytes.len() < INDEX_HEADER_LEN {
            return Err(DataError::CorruptIndex);
        }
        if bytes.get(..8) != Some(INDEX_MAGIC.as_slice()) {
            return Err(DataError::CorruptIndex);
        }
        let version = read_u16(bytes, 8).ok_or(DataError::CorruptIndex)?;
        if version != INDEX_VERSION {
            return Err(DataError::UnsupportedBankVersion { found: version });
        }
        if read_u16(bytes, 10) != Some(INDEX_HEADER_LEN as u16) || read_u32(bytes, 12) != Some(0) {
            return Err(DataError::CorruptIndex);
        }
        let pair_count = read_u32(bytes, 16).ok_or(DataError::CorruptIndex)? as usize;
        let edge_count = read_u32(bytes, 20).ok_or(DataError::CorruptIndex)? as usize;
        let pairs_offset = usize::try_from(read_u64(bytes, 24).ok_or(DataError::CorruptIndex)?)
            .map_err(|_| DataError::CorruptIndex)?;
        let pairs_len = usize::try_from(read_u64(bytes, 32).ok_or(DataError::CorruptIndex)?)
            .map_err(|_| DataError::CorruptIndex)?;
        let edges_offset = usize::try_from(read_u64(bytes, 40).ok_or(DataError::CorruptIndex)?)
            .map_err(|_| DataError::CorruptIndex)?;
        let edges_len = usize::try_from(read_u64(bytes, 48).ok_or(DataError::CorruptIndex)?)
            .map_err(|_| DataError::CorruptIndex)?;
        if read_u64(bytes, 56) != Some(0) {
            return Err(DataError::CorruptIndex);
        }
        let expected_pairs = pair_count
            .checked_mul(INDEX_PAIR_LEN)
            .ok_or(DataError::CorruptIndex)?;
        let expected_edges = edge_count
            .checked_mul(INDEX_EDGE_LEN)
            .ok_or(DataError::CorruptIndex)?;
        if pairs_len != expected_pairs || edges_len != expected_edges {
            return Err(DataError::CorruptIndex);
        }
        if pair_count > 0 && (pairs_offset % 8 != 0 || pairs_offset < INDEX_HEADER_LEN)
            || pair_count == 0 && (pairs_offset != 0 || pairs_len != 0)
        {
            return Err(DataError::CorruptIndex);
        }
        if edge_count > 0 && (edges_offset % 8 != 0 || edges_offset < INDEX_HEADER_LEN)
            || edge_count == 0 && (edges_offset != 0 || edges_len != 0)
        {
            return Err(DataError::CorruptIndex);
        }
        let pairs_end = pairs_offset
            .checked_add(pairs_len)
            .ok_or(DataError::CorruptIndex)?;
        let edges_end = edges_offset
            .checked_add(edges_len)
            .ok_or(DataError::CorruptIndex)?;
        if pairs_end > bytes.len() || edges_end > bytes.len() {
            return Err(DataError::CorruptIndex);
        }
        if pairs_len > 0 && edges_len > 0 && pairs_offset < edges_end && edges_offset < pairs_end {
            return Err(DataError::CorruptIndex);
        }
        // All bytes outside header/pairs/edges must be zero padding.
        check_index_gaps_zero(bytes, pairs_offset, pairs_end, edges_offset, edges_end)?;

        let index = Self {
            bytes,
            container_bytes: container.bytes(),
            pair_count,
            edge_count,
            pairs_offset,
            edges_offset,
        };
        let section_count = container.section_count();
        let mut previous_key: Option<(i32, i32)> = None;
        let mut previous_edge_start: Option<u32> = None;
        for pair_index in 0..pair_count {
            let pair = index.pair(pair_index).ok_or(DataError::CorruptIndex)?;
            if pair.reserved != 0 {
                return Err(DataError::CorruptIndex);
            }
            let key = (pair.target, pair.center);
            if let Some(previous) = previous_key {
                if key <= previous {
                    return Err(DataError::InvalidIndex);
                }
            }
            previous_key = Some(key);
            if pair.section_count == 0 {
                return Err(DataError::CorruptIndex);
            }
            let section_start = pair.section_start as usize;
            let section_end = section_start
                .checked_add(pair.section_count as usize)
                .ok_or(DataError::CorruptIndex)?;
            if section_end > section_count {
                return Err(DataError::CorruptIndex);
            }
            for section_index in section_start..section_end {
                let section = container
                    .section(section_index)
                    .ok_or(DataError::CorruptIndex)?;
                if section.target != pair.target || section.center != pair.center {
                    return Err(DataError::CorruptIndex);
                }
            }
            let edge_start = pair.edge_start as usize;
            let edge_end = edge_start
                .checked_add(pair.edge_count as usize)
                .ok_or(DataError::CorruptIndex)?;
            if edge_end > edge_count {
                return Err(DataError::CorruptIndex);
            }
            if let Some(previous_start) = previous_edge_start {
                if pair.edge_start < previous_start && pair.edge_count > 0 {
                    return Err(DataError::CorruptIndex);
                }
            }
            previous_edge_start = Some(pair.edge_start);
        }
        for edge_index in 0..edge_count {
            let edge = index.edge(edge_index).ok_or(DataError::CorruptIndex)?;
            if edge.reserved != 0 {
                return Err(DataError::CorruptIndex);
            }
            let pair_index = edge.pair_index as usize;
            if pair_index >= pair_count {
                return Err(DataError::CorruptIndex);
            }
            let pair = index.pair(pair_index).ok_or(DataError::CorruptIndex)?;
            if edge.target != pair.target || edge.center != pair.center {
                return Err(DataError::CorruptIndex);
            }
        }
        Ok(index)
    }

    /// Returns the number of pair entries.
    #[must_use]
    pub const fn pair_count(&self) -> usize {
        self.pair_count
    }

    /// Returns the number of edge entries.
    #[must_use]
    pub const fn edge_count(&self) -> usize {
        self.edge_count
    }

    /// Returns whether the index has no pairs.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.pair_count == 0
    }

    /// Returns pair entry `index`, or `None` when out of bounds.
    #[must_use]
    pub fn pair(&self, index: usize) -> Option<IndexPair> {
        if index >= self.pair_count {
            return None;
        }
        let base = self
            .pairs_offset
            .checked_add(index.checked_mul(INDEX_PAIR_LEN)?)?;
        let raw = self.bytes.get(base..base.checked_add(INDEX_PAIR_LEN)?)?;
        Some(IndexPair {
            target: read_i32(raw, 0)?,
            center: read_i32(raw, 4)?,
            section_start: read_u32(raw, 8)?,
            section_count: read_u32(raw, 12)?,
            edge_start: read_u32(raw, 16)?,
            edge_count: read_u32(raw, 20)?,
            reserved: read_u64(raw, 24)?,
        })
    }

    /// Returns edge entry `index`, or `None` when out of bounds.
    #[must_use]
    pub fn edge(&self, index: usize) -> Option<IndexEdge> {
        if index >= self.edge_count {
            return None;
        }
        let base = self
            .edges_offset
            .checked_add(index.checked_mul(INDEX_EDGE_LEN)?)?;
        let raw = self.bytes.get(base..base.checked_add(INDEX_EDGE_LEN)?)?;
        Some(IndexEdge {
            target: read_i32(raw, 0)?,
            center: read_i32(raw, 4)?,
            pair_index: read_u32(raw, 8)?,
            reserved: read_u32(raw, 12)?,
        })
    }

    /// Iterates over all pair entries in ascending `(target, center)` order.
    pub fn pairs(&self) -> impl Iterator<Item = IndexPair> + '_ {
        (0..self.pair_count).filter_map(|index| self.pair(index))
    }

    /// Iterates over all edge entries.
    pub fn edges(&self) -> impl Iterator<Item = IndexEdge> + '_ {
        (0..self.edge_count).filter_map(|index| self.edge(index))
    }

    /// Finds the pair entry for `(target, center)` by binary search.
    #[must_use]
    pub fn find_pair(&self, target: i32, center: i32) -> Option<IndexPair> {
        let mut low = 0_usize;
        let mut high = self.pair_count;
        while low < high {
            let middle = low + (high - low) / 2;
            let pair = self.pair(middle)?;
            match (pair.target, pair.center).cmp(&(target, center)) {
                core::cmp::Ordering::Less => low = middle + 1,
                core::cmp::Ordering::Equal => return Some(pair),
                core::cmp::Ordering::Greater => high = middle,
            }
        }
        None
    }

    /// Returns the sections of a pair as an iterator, or an empty list.
    #[must_use]
    pub fn sections(&self, pair: IndexPair) -> IndexSections<'a> {
        let start = pair.section_start as usize;
        let end = start.saturating_add(pair.section_count as usize);
        IndexSections {
            bytes: self.container_bytes,
            start,
            end,
            index: start,
        }
    }
}

/// Iterator over the sections of an indexed pair.
#[derive(Clone, Copy, Debug)]
pub struct IndexSections<'a> {
    bytes: &'a [u8],
    start: usize,
    end: usize,
    index: usize,
}

impl<'a> Iterator for IndexSections<'a> {
    type Item = Section<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.index >= self.end {
            return None;
        }
        let section = Section::decode_table(self.bytes, self.index)?;
        self.index += 1;
        Some(section)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.end.saturating_sub(self.index);
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for IndexSections<'_> {}

impl<'a> IndexSections<'a> {
    /// Returns the section-table start index.
    #[must_use]
    pub const fn start(&self) -> usize {
        self.start
    }
}

fn check_index_gaps_zero(
    bytes: &[u8],
    pairs_offset: usize,
    pairs_end: usize,
    edges_offset: usize,
    edges_end: usize,
) -> Result<(), DataError> {
    let mut ranges = [(0_usize, 0_usize); 3];
    let mut count = 0;
    ranges[count] = (0, INDEX_HEADER_LEN);
    count += 1;
    if pairs_end > pairs_offset {
        ranges[count] = (pairs_offset, pairs_end);
        count += 1;
    }
    if edges_end > edges_offset {
        ranges[count] = (edges_offset, edges_end);
        count += 1;
    }
    let slice = &mut ranges[..count];
    for i in 1..slice.len() {
        let mut j = i;
        while j > 0 && slice[j - 1].0 > slice[j].0 {
            slice.swap(j - 1, j);
            j -= 1;
        }
    }
    let mut cursor = 0_usize;
    for &(start, end) in slice.iter() {
        if start < cursor || end > bytes.len() || start > end {
            return Err(DataError::CorruptIndex);
        }
        if bytes[cursor..start].iter().any(|byte| *byte != 0) {
            return Err(DataError::CorruptIndex);
        }
        cursor = end;
    }
    if bytes[cursor..].iter().any(|byte| *byte != 0) {
        return Err(DataError::CorruptIndex);
    }
    Ok(())
}
