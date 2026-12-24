//! mac: where title addresses are, kept by thread and 64 KiB page (`WINMAC_FIND_KEPT=1`, off unless set).
//!
//! The recording threads ask three questions for nearly every draw: which wrap holds an address, which wrap or span a
//! root view reads through the heap, and which title buffer holds an address. The answers come from sorted maps of over
//! 30,000 wraps and thousands of buffers, under locks all threads share, and what the threads kept of them was kept for
//! one address each, or for the last eight or sixteen wraps: the next draw's constants lie 256 bytes on, and are asked
//! for again. Here an answer is kept with the addresses it holds for.
//!
//! A wrap's place is good while the wraps' move epoch stands ([`super::memory::move_epoch`]): it moves when a wrap goes
//! or a span could change. Outside the slot builders' lock the caller pins the object and then looks at the epoch again:
//! whoever lets the object go moves the epoch first and looks for pins after. A title buffer's bounds are good while the
//! buffers' epoch stands (`crate::shadow::lookup_epoch`).

use std::cell::RefCell;

use super::Handle;
use super::memory::Place;

/// Whether answers are kept.
#[inline]
pub(crate) fn on() -> bool {
    #[cfg(any(test, feature = "slotprobe"))]
    if let Some(on) = FORCED.get() {
        return on;
    }
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_FIND_KEPT");
        if on {
            tracing::info!("WINMAC_FIND_KEPT=1: each recording thread keeps where title addresses are by page");
        }
        on
    })
}

#[cfg(any(test, feature = "slotprobe"))]
thread_local! {
    pub(crate) static FORCED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Rows of each table of a thread; a page has one row in each.
const ROWS: usize = 512;

#[inline]
fn row_of(va: u64) -> usize {
    ((va >> 16).wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 55) as usize
}

/// A wrap or span, and the addresses it is the answer for: `[from, to)`.
#[derive(Clone, Copy)]
struct Held {
    /// 0: nothing kept.
    epoch: u64,
    from: u64,
    to: u64,
    /// The window a root view's answer was found for (`memory::translate_root_view`); 0 for a wrap.
    window: (u64, u64),
    /// The place of `from`.
    handle: Handle,
    offset: u64,
    wrap_offset: u64,
    gpu: u64,
    left: u64,
    wrap_id: u64,
    id: Option<u32>,
}

const NOTHING: Held = Held {
    epoch: 0,
    from: 0,
    to: 0,
    window: (0, 0),
    handle: 0,
    offset: 0,
    wrap_offset: 0,
    gpu: 0,
    left: 0,
    wrap_id: 0,
    id: None,
};

impl Held {
    /// The place `p` of `va`, for the addresses `[from, to)` around it, which lie in the same wrap or span.
    fn of(epoch: u64, va: u64, p: &Place, from: u64, to: u64, window: (u64, u64)) -> Option<Held> {
        let back = va.checked_sub(from)?;
        Some(Held {
            epoch,
            from,
            to,
            window,
            handle: p.handle,
            offset: p.offset.checked_sub(back)?,
            wrap_offset: p.wrap_offset.checked_sub(back)?,
            gpu: p.gpu.checked_sub(back)?,
            left: p.left as u64 + back,
            wrap_id: p.wrap_id,
            id: p.id,
        })
    }

    #[inline]
    fn at(&self, va: u64) -> Place {
        let d = va - self.from;
        Place {
            handle: self.handle,
            offset: self.offset + d,
            wrap_offset: self.wrap_offset + d,
            gpu: self.gpu + d,
            left: (self.left - d) as usize,
            id: self.id,
            wrap_id: self.wrap_id,
        }
    }
}

/// A title buffer (`start`, `len`), or none (`len` = `u64::MAX`), and the addresses it is the innermost one for.
#[derive(Clone, Copy)]
struct Buffer {
    epoch: u64,
    from: u64,
    to: u64,
    start: u64,
    len: u64,
}

struct Kept {
    wraps: Box<[Held; ROWS]>,
    roots: Box<[Held; ROWS]>,
    buffers: Box<[Buffer; ROWS]>,
}

thread_local! {
    static KEPT: RefCell<Option<Kept>> = const { RefCell::new(None) };
}

fn boxed<T: Copy>(value: T) -> Box<[T; ROWS]> {
    // (No array on the stack: the title's threads come here.)
    match vec![value; ROWS].into_boxed_slice().try_into() {
        Ok(rows) => rows,
        Err(_) => unreachable!("as many rows as asked for"),
    }
}

fn with<R>(f: impl FnOnce(&mut Kept) -> R) -> R {
    KEPT.with(|k| {
        f(k.borrow_mut().get_or_insert_with(|| Kept {
            wraps: boxed(NOTHING),
            roots: boxed(NOTHING),
            buffers: boxed(Buffer { epoch: 0, from: 0, to: 0, start: 0, len: 0 }),
        }))
    })
}

/// The place of `[va, va + len)`, if one wrap kept at move epoch `epoch` holds all of it. Not pinned.
#[inline]
pub(crate) fn wrap(va: u64, len: u64, epoch: u64) -> Option<Place> {
    let end = va.checked_add(len.max(1))?;
    with(|k| {
        let row = &k.wraps[row_of(va)];
        (row.epoch == epoch && va >= row.from && end <= row.to).then(|| row.at(va))
    })
}

/// Keeps that `va` is at `p`, in one wrap, as looked up after the move epoch was `epoch`.
pub(crate) fn keep_wrap(va: u64, p: &Place, epoch: u64) {
    let (Some(from), Some(to)) = (va.checked_sub(p.wrap_offset), va.checked_add(p.left as u64)) else { return };
    if p.handle == 0 || p.wrap_id == 0 {
        return;
    }
    if let Some(held) = Held::of(epoch, va, p, from, to, (0, 0)) {
        with(|k| k.wraps[row_of(va)] = held);
    }
}

/// The place root view `va` reads through, whose window is `window`, if it was found at move epoch `epoch` for an address
/// of the same wrap and the same window. Not pinned.
#[inline]
pub(crate) fn root(va: u64, window: (u64, u64), epoch: u64) -> Option<Place> {
    with(|k| {
        let row = &k.roots[row_of(va)];
        (row.epoch == epoch && row.window == window && va >= row.from && va < row.to).then(|| row.at(va))
    })
}

/// Keeps `p`, found for root view `va` in the wrap `[from, to)` with window `window` after the move epoch was `epoch`.
pub(crate) fn keep_root(va: u64, p: &Place, (from, to): (u64, u64), window: (u64, u64), epoch: u64) {
    if p.handle == 0 {
        return;
    }
    if let Some(held) = Held::of(epoch, va, p, from, to, window) {
        with(|k| k.roots[row_of(va)] = held);
    }
}

/// The innermost title buffer `(start, len)` holding `[address, end)`, `None` in it for none, if it was found at the
/// buffers' epoch `epoch`.
#[inline]
pub(crate) fn buffer(address: u64, end: u64, epoch: u64) -> Option<Option<(u64, u64)>> {
    with(|k| {
        let row = &k.buffers[row_of(address)];
        if row.epoch != epoch || address < row.from || address >= row.to {
            return None;
        }
        if row.len == u64::MAX {
            return Some(None);
        }
        (end <= row.start + row.len).then_some(Some((row.start, row.len)))
    })
}

/// Keeps `found`, the innermost title buffer holding the byte at `address`, for the addresses `[from, to)`.
pub(crate) fn keep_buffer(address: u64, found: Option<(u64, u64)>, (from, to): (u64, u64), epoch: u64) {
    let (start, len) = found.unwrap_or((0, u64::MAX));
    with(|k| k.buffers[row_of(address)] = Buffer { epoch, from, to, start, len });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(start: u64, va: u64, len: u64) -> Place {
        let d = va - start;
        Place { handle: 7, offset: 0x1000 + d, wrap_offset: d, gpu: 0x9_0000_0000 + d, left: (len - d) as usize, id: Some(3), wrap_id: 11 }
    }

    /// A kept wrap answers for its addresses as the lookup does, at its epoch, and for ranges it holds whole.
    #[test]
    fn a_kept_wrap_answers_for_all_it_holds() {
        let (start, len) = (0x70_0001_0000u64, 0x3_0000u64);
        keep_wrap(start + 0x1_2345, &place(start, start + 0x1_2345, len), 5);
        // Its row is the page's it was asked for.
        let page = (start + 0x1_2345) & !0xffff;
        for va in [page, page + 1, page + 0xffff] {
            assert_eq!(wrap(va, 1, 5), Some(place(start, va, len)));
        }
        assert_eq!(wrap(page, start + len - page, 5), Some(place(start, page, len)));
        assert_eq!(wrap(page, start + len - page + 1, 5), None, "past its end");
        assert_eq!(wrap(page, 1, 6), None, "another epoch");
        assert_eq!(wrap(u64::MAX, 2, 5), None);
    }

    /// A root view's answer holds for its wrap and window alone; the span it names starts before the wrap.
    #[test]
    fn a_kept_root_view_answers_for_its_wrap_and_window() {
        let (span, len) = (0x71_0000_0000u64, 0x20_0000u64);
        let wrap_at = (span + 0x4_0000, span + 0x5_0000);
        let window = (span, span + len);
        keep_root(wrap_at.0 + 0x100, &place(span, wrap_at.0 + 0x100, len), wrap_at, window, 9);
        assert_eq!(root(wrap_at.0, window, 9), Some(place(span, wrap_at.0, len)));
        assert_eq!(root(wrap_at.0 + 0xffff, window, 9), Some(place(span, wrap_at.0 + 0xffff, len)));
        assert_eq!(root(wrap_at.0, (window.0, window.1 + 1), 9), None);
        assert_eq!(root(wrap_at.1, window, 9), None);
        assert_eq!(root(wrap_at.0, window, 10), None);
    }
}
