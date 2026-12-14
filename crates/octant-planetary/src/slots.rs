//! Open-addressed table of distinct series arguments.
//!
//! While a body is decoded, every term is keyed by the bit pattern of its
//! `(φ0, φ1)` pair. The table maps that key to the index of the distinct
//! argument, so the shared strategy can evaluate one `sin`/`cos` per key
//! instead of one per term (measured reuse: 7.96× for VSOP2013).
//!
//! A `BTreeMap` does the same job but costs `O(log n)` pointer-chasing per term;
//! with 2.6 million terms that was the dominant part of the load time. This
//! table is a power-of-two open-addressed array with linear probing and a
//! splitmix-style hash: `O(1)` average, one contiguous allocation, and no
//! dependencies (it must work under `no_std` + `alloc`).

use alloc::vec;
use alloc::vec::Vec;

/// Marks an empty slot. Argument indices are dense, so `u32::MAX` is free.
const EMPTY: u32 = u32::MAX;
/// Smallest table size; also the granularity of the growth steps.
const MIN_CAPACITY: usize = 64;

/// Maps `(phase0 bits, phase1 bits)` to a distinct-argument index.
pub(crate) struct ArgumentSlots {
    /// `capacity - 1`; the capacity is always a power of two.
    mask: usize,
    keys: Vec<(u64, u64)>,
    values: Vec<u32>,
    /// Number of occupied slots.
    len: usize,
}

impl ArgumentSlots {
    /// Creates an empty table.
    pub(crate) fn new() -> Self {
        Self::with_capacity(MIN_CAPACITY)
    }

    fn with_capacity(capacity: usize) -> Self {
        let capacity = capacity.max(MIN_CAPACITY).next_power_of_two();
        Self {
            mask: capacity - 1,
            keys: vec![(0, 0); capacity],
            values: vec![EMPTY; capacity],
            len: 0,
        }
    }

    /// Empties the table but keeps its allocation, ready for the next body.
    pub(crate) fn clear(&mut self) {
        self.values.fill(EMPTY);
        self.len = 0;
    }

    /// Returns the slot stored for `key`, if any.
    #[inline]
    pub(crate) fn get(&self, key: (u64, u64)) -> Option<u32> {
        let mut index = hash(key) as usize & self.mask;
        loop {
            match self.values[index] {
                EMPTY => return None,
                value if self.keys[index] == key => return Some(value),
                _ => index = (index + 1) & self.mask,
            }
        }
    }

    /// Inserts `key -> value`, growing the table when it is three quarters full.
    pub(crate) fn insert(&mut self, key: (u64, u64), value: u32) {
        if (self.len + 1) * 4 > self.values.len() * 3 {
            self.grow();
        }
        self.insert_no_grow(key, value);
        self.len += 1;
    }

    fn insert_no_grow(&mut self, key: (u64, u64), value: u32) {
        let mut index = hash(key) as usize & self.mask;
        loop {
            if self.values[index] == EMPTY {
                self.keys[index] = key;
                self.values[index] = value;
                return;
            }
            if self.keys[index] == key {
                self.values[index] = value;
                return;
            }
            index = (index + 1) & self.mask;
        }
    }

    fn grow(&mut self) {
        let capacity = self.values.len() * 2;
        let mut keys = vec![(0, 0); capacity];
        let mut values = vec![EMPTY; capacity];
        let mask = capacity - 1;
        for (slot, &value) in self.values.iter().enumerate() {
            if value == EMPTY {
                continue;
            }
            let key = self.keys[slot];
            let mut index = hash(key) as usize & mask;
            while values[index] != EMPTY {
                index = (index + 1) & mask;
            }
            keys[index] = key;
            values[index] = value;
        }
        self.keys = keys;
        self.values = values;
        self.mask = mask;
    }
}

/// Splitmix64 finaliser over the two halves of the key.
#[inline]
fn hash(key: (u64, u64)) -> u64 {
    let mut value = key.0 ^ key.1.rotate_left(32);
    value ^= value >> 30;
    value = value.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value ^= value >> 27;
    value = value.wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_and_retrieves() {
        let mut slots = ArgumentSlots::new();
        for index in 0..1_000_u64 {
            let key = (index, index * 7 + 1);
            assert_eq!(slots.get(key), None);
            slots.insert(key, index as u32);
            assert_eq!(slots.get(key), Some(index as u32));
        }
        for index in 0..1_000_u64 {
            assert_eq!(slots.get((index, index * 7 + 1)), Some(index as u32));
        }
        assert_eq!(slots.get((1_000, 1)), None);
    }

    #[test]
    fn zero_key_is_a_valid_argument() {
        // The constant term of every series has `φ0 = φ1 = 0`.
        let mut slots = ArgumentSlots::new();
        slots.insert((0, 0), 7);
        assert_eq!(slots.get((0, 0)), Some(7));
        assert_eq!(slots.get((0, 1)), None);
    }

    #[test]
    fn clear_keeps_the_allocation() {
        let mut slots = ArgumentSlots::new();
        for index in 0..100 {
            slots.insert((index, 0), index as u32);
        }
        let capacity = slots.values.len();
        slots.clear();
        assert_eq!(slots.get((0, 0)), None);
        slots.insert((5, 5), 1);
        assert_eq!(slots.get((5, 5)), Some(1));
        assert_eq!(slots.values.len(), capacity);
    }

    #[test]
    fn grows_past_the_initial_capacity() {
        let mut slots = ArgumentSlots::new();
        for index in 0..100_000_u64 {
            slots.insert((index, index ^ 0x5555), index as u32);
        }
        assert!(slots.values.len() >= 100_000);
        for index in 0..100_000_u64 {
            assert_eq!(slots.get((index, index ^ 0x5555)), Some(index as u32));
        }
    }
}
