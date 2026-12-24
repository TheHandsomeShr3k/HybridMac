//! mac: words a heap's twin keeps for each slot, in an array of their own or side by side (`WINMAC_SLOT_RUN=1`).
//!
//! A title's view heap is a ring of over a million slots that it goes round in some 16 frames: whatever is kept for a
//! slot has left the caches when the slot comes round again. A table of eight slots touches one or two cache lines in
//! every array it has a word in; words side by side share them.

use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

/// One word a slot: word `slot * step` from `at`.
pub(super) struct Words<T> {
    at: *const T,
    step: usize,
    len: usize,
    _memory: Arc<[AtomicU64]>,
    _word: PhantomData<T>,
}

// SAFETY: atomic words in memory the value holds.
unsafe impl<T: Sync> Send for Words<T> {}
// SAFETY: as above.
unsafe impl<T: Sync> Sync for Words<T> {}

impl<T> Clone for Words<T> {
    /// The same words, not a copy of them.
    fn clone(&self) -> Words<T> {
        Words { at: self.at, step: self.step, len: self.len, _memory: self._memory.clone(), _word: PhantomData }
    }
}

impl<T> Words<T> {
    /// No slots.
    pub(super) fn none() -> Words<T> {
        Self::alone(0)
    }

    /// A word for each of `count` slots, all zero, in an array of their own.
    pub(super) fn alone(count: usize) -> Words<T> {
        let [words] = Self::beside::<1>(count);
        words
    }

    /// `N` words for each of `count` slots, all zero, side by side.
    pub(super) fn beside<const N: usize>(count: usize) -> [Words<T>; N] {
        const { assert!(size_of::<T>() == size_of::<AtomicU64>() && align_of::<T>() == align_of::<AtomicU64>()) };
        let memory: Arc<[AtomicU64]> = (0..count * N).map(|_| AtomicU64::new(0)).collect();
        std::array::from_fn(|k| Words {
            // Inside the words, or their end where there are none.
            at: memory.as_ptr().wrapping_add(k).cast(),
            step: N,
            len: count,
            _memory: memory.clone(),
            _word: PhantomData,
        })
    }

    /// The same words by another atomic type of their size.
    pub(super) fn cast<U>(self) -> Words<U> {
        const { assert!(size_of::<T>() == size_of::<U>() && align_of::<T>() == align_of::<U>()) };
        Words { at: self.at.cast(), step: self.step, len: self.len, _memory: self._memory, _word: PhantomData }
    }

    #[inline]
    pub(super) fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub(super) fn get(&self, slot: usize) -> Option<&T> {
        // SAFETY: inside the words: `beside` made `len * step` of them, and `at` is less than `step` past the first.
        (slot < self.len).then(|| unsafe { &*self.at.add(slot * self.step) })
    }

    /// Where slot `slot`'s word is, if the heap has the slot.
    #[inline]
    pub(super) fn place(&self, slot: usize) -> *const u8 {
        self.at.wrapping_add(slot.wrapping_mul(self.step)).cast()
    }

    /// The first slot's word, and how many words on the next slot's is.
    #[inline]
    pub(super) fn words(&self) -> (*const T, usize) {
        (self.at, self.step)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &T> {
        (0..self.len).filter_map(|slot| self.get(slot))
    }
}

impl<T> std::ops::Index<usize> for Words<T> {
    type Output = T;

    #[inline]
    fn index(&self, slot: usize) -> &T {
        self.get(slot).expect("a slot of the heap")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn words_side_by_side_are_apart() {
        let [a, b, c] = Words::<AtomicU64>::beside::<3>(5);
        let c = c.cast::<AtomicUsize>();
        for k in 0..5 {
            a[k].store(10 + k as u64, Ordering::Relaxed);
            b[k].store(20 + k as u64, Ordering::Relaxed);
            c[k].store(30 + k, Ordering::Relaxed);
        }
        assert_eq!(a.iter().map(|w| w.load(Ordering::Relaxed)).collect::<Vec<_>>(), [10, 11, 12, 13, 14]);
        assert_eq!(b.iter().map(|w| w.load(Ordering::Relaxed)).collect::<Vec<_>>(), [20, 21, 22, 23, 24]);
        assert_eq!(c.iter().map(|w| w.load(Ordering::Relaxed)).collect::<Vec<_>>(), [30, 31, 32, 33, 34]);
        assert!(a.get(5).is_none() && a.len() == 5);
        let none = Words::<AtomicU64>::none();
        assert!(none.len() == 0 && none.get(0).is_none() && none.iter().next().is_none());
        drop((a, b));
        assert_eq!(c[4].load(Ordering::Relaxed), 34, "the words stay while one of them is held");
    }
}
