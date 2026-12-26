//! The order behind an answer (`WINMAC_M4_RT_ANTWORT` in `tools/macos/metal-bridge.sh`).
//!
//! A build answers the title's ask for a structure's compacted size with 4 bytes in the title's memory. The library writes
//! them where it builds, beside its main queue ([`super::rt`]). The barrier the title puts behind its build orders the main
//! queue only, so the library has to be told which one lets the title's programs read an answer: the first of them behind it
//! then waits for the block that writes it, and nothing else does.
//!
//! A [`Stream`] notes where its answers are written and what the title's barriers free for programs and for drawing
//! ([`Note`]). Lists are recorded side by side, so which barrier frees which answer shows only as their streams are put
//! together in the order they run ([`Open::place`], `metal::queue`): there, and only where an answer is open, the barrier
//! gets a mark. A list the title executes with its next call may read without a barrier, so the end of a call with an answer
//! frees it as well; so does every new submission, which the library knows by itself.
//!
//! Marks are set only if the library asks for them as it starts: an older one, or one with the switch at 0 or 2, gets the
//! same words as ever.

use super::Stream;
use std::sync::atomic::{AtomicBool, Ordering};

/// In `InitArgs::max_samplers` before the call: this side can mark barriers. A library that does not know the question
/// overwrites it.
pub(super) const ASK: u64 = u64::from_le_bytes(*b"answers?");
/// In `InitArgs::ok` after it: the library wants them marked.
const WANTED: u64 = 2;

static ON: AtomicBool = AtomicBool::new(false);

/// What the library said to [`ASK`].
pub(super) fn told(ok: u64) {
    ON.store(ok & WANTED != 0, Ordering::Relaxed);
}

/// Whether streams are noted and barriers marked.
#[inline]
pub(crate) fn on() -> bool {
    #[cfg(test)]
    if let Some(forced) = FORCED.get() {
        return forced;
    }
    ON.load(Ordering::Relaxed)
}

#[cfg(test)]
thread_local! {
    static FORCED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// What [`on`] says to the thread of a test while it lives: another test of the process may have a library that asks.
#[cfg(test)]
pub(crate) struct Forced;

#[cfg(test)]
impl Forced {
    pub(crate) fn new(on: bool) -> Self {
        FORCED.set(Some(on));
        Self
    }
}

#[cfg(test)]
impl Drop for Forced {
    fn drop(&mut self) {
        FORCED.set(None);
    }
}

/// Bytes of an answer.
const LEN: u64 = 4;

/// What a barrier of the title lets its programs and draws at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Freed {
    /// It names no buffer, or cannot be read.
    All,
    /// The resource it names. Where its bytes are is asked only where an answer is open, as the list is submitted; until
    /// then the title keeps it.
    Named(usize),
}

/// What a stream says about answers, in the order of its commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Note {
    /// A command before the next note writes one at title address `at`.
    Answer { at: u64 },
    /// From its word `word` on the title may read this.
    Free { word: usize, what: Freed },
}

/// The answers written in a batch so far that the title may not read yet.
#[derive(Default)]
pub(super) struct Open(Vec<u64>);

impl Open {
    /// Goes through the notes of a stream whose words have just been put into `words`, from `from` on, and marks the barriers
    /// that free an answer. `bytes`: where the bytes of a resource named by a barrier are, and how many (`None`: none that
    /// an answer could lie in).
    pub(super) fn place(&mut self, stream: &Stream, words: &mut Vec<u64>, from: usize, bytes: impl Fn(usize) -> Option<(u64, u64)>) {
        if self.0.is_empty() && !stream.has_answer() {
            return;
        }
        let mut marks: Vec<usize> = Vec::new();
        for note in stream.notes() {
            match *note {
                Note::Answer { at } => self.0.push(at),
                Note::Free { .. } if self.0.is_empty() => {}
                Note::Free { word, what } => {
                    let range = match what {
                        Freed::All => Some((0, u64::MAX)),
                        Freed::Named(resource) => bytes(resource),
                    };
                    if let Some((at, len)) = range
                        && self.0.iter().any(|&a| a < at.saturating_add(len) && at < a.saturating_add(LEN))
                    {
                        marks.push(from + word);
                        self.0.clear();
                    }
                }
            }
        }
        // From the back: a word put in moves only what has been looked at.
        for &at in marks.iter().rev() {
            mark(words, at);
        }
    }

    /// Everything written so far may be read from here on; whether anything was open.
    pub(super) fn free_all(&mut self) -> bool {
        let any = !self.0.is_empty();
        self.0.clear();
        any
    }
}

/// Marks the barrier at `at`, or puts one in there. A marked barrier holds for every stage: nothing is drawn ahead of it.
fn mark(words: &mut Vec<u64>, at: usize) {
    const KIND: u64 = 0xffff_ffff;
    match words.get_mut(at) {
        Some(word) if *word & KIND == Stream::BARRIER_WORD => {
            *word = (*word & !(Stream::BARRIER_PARTIAL | Stream::BARRIER_NARROW)) | Stream::BARRIER_FREES;
        }
        _ => words.insert(at, between()),
    }
}

/// The barrier between two batches the library gets as one: what the first one answered may be read in the second.
pub(super) fn between() -> u64 {
    Stream::BARRIER_WORD | if on() { Stream::BARRIER_FREES } else { 0 }
}

/// `D3D12_BARRIER_SYNC` stages in which no program of the title and no draw runs: `COPY`, `RESOLVE`,
/// `EMIT_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO`, `BUILD_RAYTRACING_ACCELERATION_STRUCTURE`,
/// `COPY_RAYTRACING_ACCELERATION_STRUCTURE`. The library looks at the address of a copy by itself.
const SYNC_NO_PROGRAM: u32 = 0x200 | 0x400 | 0x4000 | 0x80_0000 | 0x100_0000;
/// `D3D12_BARRIER_ACCESS` bits with which neither a program nor a draw reads or writes the plain bytes of a buffer: `RENDER_TARGET`,
/// `DEPTH_STENCIL_WRITE`, `DEPTH_STENCIL_READ`, `COPY_DEST`, `COPY_SOURCE`, `RESOLVE_DEST`, `RESOLVE_SOURCE`,
/// `RAYTRACING_ACCELERATION_STRUCTURE_READ` and `_WRITE`, `SHADING_RATE_SOURCE`, `NO_ACCESS`.
const ACCESS_NO_PROGRAM: u32 = 0x8 | 0x20 | 0x40 | 0x400 | 0x800 | 0x1000 | 0x2000 | 0x4000 | 0x8000 | 0x1_0000 | 0x8000_0000;
/// The same of `D3D12_RESOURCE_STATES`: `RENDER_TARGET`, `DEPTH_WRITE`, `DEPTH_READ`, `COPY_DEST`, `COPY_SOURCE`,
/// `RESOLVE_DEST`, `RESOLVE_SOURCE`, `RAYTRACING_ACCELERATION_STRUCTURE`.
const STATE_NO_PROGRAM: u32 = 0x4 | 0x10 | 0x20 | 0x400 | 0x800 | 0x1000 | 0x2000 | 0x40_0000;

/// Whether an enhanced barrier record lets programs or draws behind it at what it names. Not looked at: what came before it (a
/// chain of barriers frees with its last one), and whether the record orders anything for Metal. Unknown bits count.
pub(crate) fn enhanced_frees(sync_after: u32, access_after: u32) -> bool {
    sync_after & !SYNC_NO_PROGRAM != 0 && (access_after == 0 || access_after & !ACCESS_NO_PROGRAM != 0)
}

/// The same of a transition to the states `after` (0: `COMMON`).
pub(crate) fn legacy_frees(after: u32) -> bool {
    after == 0 || after & !STATE_NO_PROGRAM != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    const FREE: u64 = Stream::BARRIER_WORD | Stream::BARRIER_FREES;

    /// The buffers of these tests: a name is where they begin, its last digit how many pages they have (0: a texture).
    fn bytes(resource: usize) -> Option<(u64, u64)> {
        (resource % 16 != 0).then_some((resource as u64 & !15, resource as u64 % 16 * 0x1000))
    }

    fn put(open: &mut Open, stream: &Stream, words: &mut Vec<u64>) {
        let from = words.len();
        words.extend_from_slice(stream.words());
        open.place(stream, words, from, bytes);
    }

    /// An answer at `at`, with the barrier of our own the list puts behind it.
    fn answered(at: u64) -> Stream {
        let mut s = Stream::default();
        s.copy((1, 0), (2, 0), 4);
        s.note_answer(at);
        s.barrier();
        s
    }

    #[test]
    fn nothing_is_noted_or_marked_unless_the_library_asks() {
        let off = Forced::new(false);
        let mut s = answered(0x1000);
        s.note_free(Freed::All);
        assert!(s.notes().is_empty() && !s.has_answer());
        assert_eq!(between(), Stream::BARRIER_WORD);
        drop(off);
        let _on = Forced::new(true);
        assert_eq!(between(), FREE);
    }

    #[test]
    fn a_barrier_that_is_marked_holds_for_memory_with_two_addresses_too() {
        for bits in [0, Stream::BARRIER_NARROW, Stream::BARRIER_NARROW | Stream::BARRIER_PARTIAL] {
            let mut words = vec![7, Stream::BARRIER_WORD | bits];
            mark(&mut words, 1);
            assert_eq!(words, [7, FREE]);
        }
    }

    #[test]
    fn a_barrier_that_names_the_answers_place_is_marked_and_another_is_not() {
        let _on = Forced::new(true);
        let mut s = answered(0x1008);
        let at = s.words().len() - 1;
        s.note_free(Freed::Named(0x2001)); // another buffer
        s.note_free(Freed::Named(0x1000)); // a texture
        s.copy((3, 0), (4, 0), 64);
        s.barrier();
        let second = s.words().len() - 1;
        s.note_free(Freed::Named(0x1001));
        s.copy((3, 0), (4, 0), 64);
        s.barrier();
        s.note_free(Freed::Named(0x1001)); // nothing is open any more
        let (mut open, mut words) = (Open::default(), vec![7, 7]);
        put(&mut open, &s, &mut words);
        assert_eq!(words[2 + at], Stream::BARRIER_WORD);
        assert_eq!(words[2 + second], FREE);
        assert_eq!(words.iter().filter(|&&w| w == FREE).count(), 1);
        assert_eq!(words.len(), 2 + s.words().len());
        assert!(!open.free_all());
    }

    #[test]
    fn the_edges_of_a_range_count() {
        let _on = Forced::new(true);
        for (at, len, frees) in [(0x1004u64, 0x10u64, false), (0x1003, 1, true), (0xff0, 0x10, false), (0xff0, 0x11, true), (0, u64::MAX, true)] {
            let mut s = answered(0x1000);
            s.note_free(Freed::Named(1));
            let (mut open, mut words) = (Open::default(), s.words().to_vec());
            open.place(&s, &mut words, 0, |_| Some((at, len)));
            assert_eq!(words.contains(&FREE), frees, "{at:#x} {len:#x}");
            assert_eq!(open.free_all(), !frees);
        }
    }

    #[test]
    fn an_answer_stays_open_into_the_next_list() {
        let _on = Forced::new(true);
        let first = answered(0x1000);
        let mut other = Stream::default();
        other.copy((3, 0), (4, 0), 64);
        let mut second = Stream::default();
        second.barrier_frag_only(); // for pixel programs
        second.note_free(Freed::Named(0x1001));
        second.copy((3, 0), (4, 0), 64);
        let (mut open, mut words) = (Open::default(), Vec::new());
        put(&mut open, &first, &mut words);
        put(&mut open, &other, &mut words);
        let at = words.len();
        put(&mut open, &second, &mut words);
        assert_eq!(words[at], FREE, "for every stage now");
        assert_eq!(words.len(), first.words().len() + other.words().len() + second.words().len());
    }

    #[test]
    fn a_barrier_that_was_left_out_gets_a_word_of_its_own() {
        let _on = Forced::new(true);
        let mut s = answered(0x1000);
        s.copy((3, 0), (4, 0), 64);
        s.note_free(Freed::Named(0x1001)); // from one read to another: no barrier for Metal
        s.copy((5, 0), (6, 0), 64);
        let (mut open, mut words) = (Open::default(), Vec::new());
        put(&mut open, &s, &mut words);
        let before = s.words().len() - 6;
        assert_eq!(words[before], FREE);
        assert_eq!(&words[..before], &s.words()[..before]);
        assert_eq!(&words[before + 1..], &s.words()[before..]);
    }

    #[test]
    fn a_mark_never_lies_in_a_render_pass() {
        let _on = Forced::new(true);
        let mut s = answered(0x1000);
        s.copy((3, 0), (4, 0), 64);
        let pass = s.words().len();
        s.pass(&[], None, None, (64, 64), 1, 1);
        s.draw(3, 0, 3, 1, 0);
        s.barrier(); // in the pass
        s.note_free(Freed::All);
        s.draw(3, 0, 3, 1, 0);
        s.end_pass();
        let (mut open, mut words) = (Open::default(), Vec::new());
        put(&mut open, &s, &mut words);
        assert_eq!(words[pass], FREE);
        assert_eq!(&words[pass + 1..], &s.words()[pass..]);
        // Behind the pass the end of the stream counts again.
        let mut t = Stream::default();
        t.pass(&[], None, None, (64, 64), 1, 1);
        t.end_pass();
        t.note_free(Freed::All);
        assert_eq!(t.notes(), &[Note::Free { word: t.words().len(), what: Freed::All }]);
    }

    #[test]
    fn several_answers_and_barriers_in_one_stream() {
        let _on = Forced::new(true);
        let mut s = answered(0x1000);
        s.note_free(Freed::Named(0x1001));
        s.copy((3, 0), (4, 0), 64);
        s.append(&answered(0x3000));
        s.copy((3, 0), (4, 0), 64);
        s.note_free(Freed::Named(0x3001));
        let (mut open, mut words) = (Open::default(), Vec::new());
        put(&mut open, &s, &mut words);
        assert_eq!(words[6], FREE);
        assert_eq!(words[words.len() - 1], FREE);
        assert_eq!(words.iter().filter(|&&w| w == FREE).count(), 2);
        assert_eq!(words.len(), s.words().len() + 1);
    }

    #[test]
    fn notes_of_a_stream_without_commands_are_kept() {
        let _on = Forced::new(true);
        let mut empty = Stream::default();
        empty.note_free(Freed::Named(0x1001));
        let mut s = answered(0x1000);
        s.append(&empty);
        s.copy((3, 0), (4, 0), 64);
        let (mut open, mut words) = (Open::default(), Vec::new());
        put(&mut open, &s, &mut words);
        assert_eq!(words[7], FREE, "behind what came before it");
    }

    #[test]
    fn which_records_free() {
        const COPY: u32 = 0x200;
        const COMPUTE: u32 = 0x80;
        const ALL_STAGES: u32 = 1;
        for (sync, access, frees) in [
            (COMPUTE, 0x80, true),            // a program's read
            (COMPUTE, 0x10, true),            // UAV
            (0x800, 0x200, true),             // indirect arguments
            (0x2, 0x1, true),                 // vertex buffer
            (COPY, 0x800, false),             // copy only
            (ALL_STAGES, 0x800, false),       // copy only, by its access
            (ALL_STAGES, 0x880, true),        // copy and programs
            (COPY, 0x80, false),              // by its stage
            (0, 0x80, false),                 // nothing waits
            (ALL_STAGES, 0, true),            // COMMON
            (COMPUTE, 0x4000, false),         // the structures themselves
            (0x8000_0000, 0x80, true),        // split
            (ALL_STAGES, 0x8000_0000, false), // no access
            (COMPUTE, 0x4000_0000, true),     // a bit nobody knows
        ] {
            assert_eq!(enhanced_frees(sync, access), frees, "{sync:#x} {access:#x}");
        }
        for (after, frees) in [(0, true), (0x8, true), (0x40, true), (0x80, true), (0xac3, true), (0x200, true), (0x800, false), (0x400, false), (0x40_0000, false), (0x1, true), (0x2, true)] {
            assert_eq!(legacy_frees(after), frees, "{after:#x}");
        }
    }
}
