//! mac (`WINMAC_STREAM_ROOM`, off unless set): a list recorded again starts with room for as much as its last recording held.
//!
//! A recording starts with empty arrays. Each doubles when it is full, and every such step copies what is there to a new place. The title
//! records some 200 lists a frame. With `=1` a list's next recording has at its start the room the last one used and an eighth more; one that
//! is longer still grows on from there. What is recorded is the same either way. With `=count` everything is as before and only counted. Both
//! log every 65,536 lists how much was recorded and how much growing copied.

use super::{Fixup, Stream};
use std::sync::atomic::{AtomicU64, Ordering};

/// How many words, argument units, argument addresses and title addresses a stream holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Room([usize; 4]);

/// The bytes one of each takes.
const SIZES: [usize; 4] = [size_of::<u64>(), size_of::<u128>(), size_of::<(usize, usize)>(), size_of::<Fixup>()];

#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    Off,
    Count,
    On,
}

fn how() -> How {
    static HOW: std::sync::OnceLock<How> = std::sync::OnceLock::new();
    *HOW.get_or_init(|| match std::env::var("WINMAC_STREAM_ROOM").ok().as_deref().map(str::trim) {
        Some("1") => {
            tracing::info!("WINMAC_STREAM_ROOM=1: a list recorded again starts with the room its last recording used");
            How::On
        }
        Some("count") => How::Count,
        _ => How::Off,
    })
}

/// Lists closed, those that grew, bytes recorded, bytes growing copied.
static CLOSED: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// A list that started with `given` was closed with `stream` in it: the room its next recording gets.
pub(crate) fn closed(given: Room, stream: &Stream) -> Room {
    closed_as(how(), given, stream)
}

fn closed_as(how: How, given: Room, stream: &Stream) -> Room {
    if how == How::Off {
        return Room::default();
    }
    let used = stream.room();
    let copied = given.copied(used);
    let lists = CLOSED[0].fetch_add(1, Ordering::Relaxed) + 1;
    CLOSED[1].fetch_add(u64::from(copied > 0), Ordering::Relaxed);
    CLOSED[2].fetch_add(used.bytes(), Ordering::Relaxed);
    CLOSED[3].fetch_add(copied, Ordering::Relaxed);
    if lists.is_multiple_of(1 << 16) {
        let [_, grew, bytes, copied] = CLOSED.each_ref().map(|c| c.load(Ordering::Relaxed));
        tracing::info!(
            "command streams since the start: {lists} lists in {} frames, {grew} grew, {} MB recorded, {} MB copied by growing",
            crate::frame::current(),
            bytes >> 20,
            copied >> 20
        );
    }
    // (`WINMAC_DRAW_LEAN_WECHSEL`, for measuring: in turns.)
    if how == How::On && !crate::list::metal::lean::rests() { used.and_an_eighth() } else { Room::default() }
}

impl Room {
    /// The next recording is seldom exactly as long.
    fn and_an_eighth(self) -> Room {
        Room(self.0.map(|n| n + n / 8))
    }

    fn bytes(self) -> u64 {
        self.0.iter().zip(SIZES).map(|(&n, size)| (n * size) as u64).sum()
    }

    /// The bytes growing copies until a recording that started with `self` holds `used`: a full array doubles, from four at least.
    fn copied(self, used: Room) -> u64 {
        let mut bytes = 0;
        for i in 0..SIZES.len() {
            let mut room = self.0[i];
            while room < used.0[i] {
                bytes += (room * SIZES[i]) as u64;
                room = (room * 2).max(4);
            }
        }
        bytes
    }
}

impl Stream {
    pub(crate) fn room(&self) -> Room {
        Room([self.words.len(), self.bytes.len(), self.patches.len(), self.fixups.len()])
    }

    /// An empty stream with `room` (none: as [`Stream::default`]).
    pub(crate) fn with_room(Room([words, bytes, patches, fixups]): Room) -> Stream {
        Stream {
            words: Vec::with_capacity(words),
            bytes: Vec::with_capacity(bytes),
            patches: Vec::with_capacity(patches),
            fixups: Vec::with_capacity(fixups),
            ..Stream::default()
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::metal::stream::{ArgFix, RenderStage};

    /// Records `draws` draws of `arguments` bytes (256 at most) each into `s`.
    pub(crate) fn record(s: &mut Stream, draws: u64, arguments: usize) {
        for i in 0..draws {
            s.args(RenderStage::Vertex, (1, 2), &[i as u8; 256][..arguments]);
            s.fix_bytes(&[ArgFix::Gpu { byte: 0, va: 0x1000 * i, len: 8 }, ArgFix::WrapOffset { byte: 8, va: 0x1000 * i }]);
            s.draw_indexed(3, 6 + i as u32, false, (12, i), 1, 0, 0);
        }
    }

    pub(crate) fn places(s: &Stream) -> [usize; 4] {
        [s.words.as_ptr() as usize, s.bytes.as_ptr() as usize, s.patches.as_ptr() as usize, s.fixups.as_ptr() as usize]
    }

    #[test]
    fn a_stream_with_room_holds_the_same_and_does_not_move() {
        let mut first = Stream::default();
        record(&mut first, 700, 100);
        let room = closed_as(How::On, Room::default(), &first);
        assert_eq!(room, first.room().and_an_eighth());
        assert_eq!(Room([8, 7, 800, 0]).and_an_eighth(), Room([9, 7, 900, 0]));
        // The same once more, and one a tenth longer.
        for draws in [700, 770] {
            let mut again = Stream::with_room(room);
            assert!(again.is_empty());
            let at = places(&again);
            record(&mut again, draws, 100);
            assert_eq!(places(&again), at, "it grew with {draws} draws");
            if draws == 700 {
                assert_eq!((again.words(), &again.bytes, &again.patches), (first.words(), &first.bytes, &first.patches));
                assert_eq!((again.commands(), again.room()), (first.commands(), first.room()));
            }
        }
        // Longer than the room: it grows on, and holds the same as one that started with none.
        let (mut long, mut none) = (Stream::with_room(room), Stream::default());
        record(&mut long, 1500, 100);
        record(&mut none, 1500, 100);
        assert_eq!((long.words(), &long.bytes, &long.patches), (none.words(), &none.bytes, &none.patches));
        // Counted only, or off: the next one starts with none.
        assert_eq!(closed_as(How::Count, Room::default(), &first), Room::default());
        assert_eq!(closed_as(How::Off, Room::default(), &first), Room::default());
        assert_eq!(places(&Stream::with_room(Room::default())), places(&Stream::default()));
    }

    /// The time a recording takes without room and with it; the streams end on another thread, as the runtime's do.
    /// `--features slotprobe,mimalloc` takes the title's allocator.
    #[test]
    #[ignore = "a measurement"]
    fn what_growing_costs() {
        let (to, from) = std::sync::mpsc::sync_channel::<Vec<Stream>>(4);
        std::thread::scope(|scope| {
            scope.spawn(move || from.into_iter().for_each(drop));
            for draws in [5_u64, 20, 80, 320, 1280, 5120] {
                let count = (5120 / draws).min(200);
                let mut room = Room::default();
                let mut times = [Vec::new(), Vec::new()];
                for round in 0..120 {
                    let with = round % 2;
                    let started = std::time::Instant::now();
                    let streams: Vec<Stream> = (0..count)
                        .map(|_| {
                            let mut s = Stream::with_room(if with == 1 { room } else { Room::default() });
                            record(&mut s, draws, 160);
                            s
                        })
                        .collect();
                    times[with].push(started.elapsed().as_nanos() as f64 / count as f64);
                    room = streams[0].room().and_an_eighth();
                    to.send(streams).unwrap();
                }
                let [without, with] = times.map(|mut t| {
                    t.sort_by(f64::total_cmp);
                    t[t.len() / 2]
                });
                let mut one = Stream::default();
                record(&mut one, draws, 160);
                println!(
                    "{draws} draws, {} bytes, growing copies {}: {without:.0} ns without room, {with:.0} with, {:.0} less",
                    one.room().bytes(),
                    Room::default().copied(one.room()),
                    without - with
                );
            }
            drop(to);
        });
    }

    #[test]
    fn what_growing_copies_is_counted() {
        for (given, used) in [(0, 0), (0, 3), (0, 4), (0, 5), (0, 1000), (100, 100), (100, 101), (300, 5000)] {
            let mut v: Vec<u64> = Vec::with_capacity(given);
            let mut copied = 0;
            for i in 0..used {
                if v.len() == v.capacity() {
                    copied += v.len() * 8;
                }
                v.push(i);
            }
            let room = |n: usize| Room([n, 0, 0, 0]);
            assert_eq!(room(given).copied(room(used as usize)), copied as u64, "{given} to {used}");
        }
        assert_eq!(Room([1, 2, 3, 4]).bytes(), (8 + 32 + 48 + 4 * size_of::<Fixup>()) as u64);
    }
}
