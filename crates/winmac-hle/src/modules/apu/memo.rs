//! mac: `WINMAC_APU_MEMO=<MiB>` (off by default, and only with
//! `WINMAC_APU_FAST`): a memory of decoded Opus packets.
//!
//! Titles play the same sounds again and again, and in several streams at
//! once. A decoder's samples depend on nothing but the packets it got since
//! its start, so a packet that follows the same ones as one before, in
//! whatever stream, gives the same samples, and those are copied from here
//! instead (`WINMAC_APU_CENSUS=1` counts such packets: `start`).
//!
//! A stream answered from here leaves its decoder behind. At the first packet
//! that is not here the decoder catches up: it decodes the ones it missed, of
//! which the stream has the bytes. That stays short, as every 16th packet of a
//! stream is kept with the decoder's state after it, to go on from.
//!
//! No thread waits for another here for more than some microseconds: a packet
//! whose part of the memory is in use for longer is decoded.
//!
//! With `WINMAC_APU_MEMO_SPARE=1` (off by default) a memory that is full takes
//! nothing from the heap, whose lock all threads of the title share: a state
//! is written over one that had to go.
use std::collections::{HashMap, VecDeque};
use std::hash::{BuildHasherDefault, Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, TryLockError};
use std::time::Instant;

use super::MAX_FRAMES;
use crate::kerne::OpusDecoder;

/// Samples of a place: 20 ms, as titles' packets have. Longer ones are not
/// kept, nor are stereo streams, which play what is heard once.
const FRAMES: usize = 960;
/// Longer packets than titles have are not copied: a length may be wrong.
const LONGEST: usize = 4096;
/// Every so many packets the decoder's state is kept as well.
const STATE_EVERY: u32 = 16;
/// Parts of the memory, with a lock each.
const PARTS: usize = 8;
/// What a place takes, with its share of the states (18 KB each).
const PLACE_BYTES: usize = FRAMES * 4 + 18_000 / STATE_EVERY as usize + 100;
/// Each part knows about so many packets that it had kept before.
const GONE: usize = 1 << 14;

/// All packets of a stream since its start, as two hashes that have nothing
/// but their input in common.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Chain([u64; 2]);

impl Chain {
    fn then(self, packet: &[u8]) -> Chain {
        const K: [u64; 2] = [0x9e37_79b9_7f4a_7c15, 0xd6e8_feb8_6659_fd93];
        let (words, rest) = packet.as_chunks::<8>();
        let mut last = [0; 8];
        last[..rest.len()].copy_from_slice(rest);
        let mut h = self.0;
        for (h, k) in h.iter_mut().zip(K) {
            let mut mix = |v: u64| {
                let wide = u128::from(*h ^ v) * u128::from(k);
                *h = (wide as u64 ^ (wide >> 64) as u64).wrapping_add(k);
            };
            mix(packet.len() as u64);
            words
                .iter()
                .chain([&last])
                .for_each(|w| mix(u64::from_le_bytes(*w)));
        }
        Chain(h)
    }
}

impl Hash for Chain {
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.0[0]);
    }
}

/// A chain is a hash already.
#[derive(Default)]
struct AsIs(u64);

impl Hasher for AsIs {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, _: &[u8]) {
        unreachable!("only chains are looked up");
    }

    fn write_u64(&mut self, v: u64) {
        self.0 = v;
    }
}

/// A mono stream, answered from the memory where it can be.
pub(super) struct Stream {
    memory: &'static Memory,
    decoder: OpusDecoder,
    /// Where set, `missed` goes on from this and not from `decoder`.
    state: Option<Arc<OpusDecoder>>,
    /// The packets the decoder has not seen, one after the other, and where
    /// each ends: fewer than `STATE_EVERY`.
    missed: Vec<u8>,
    ends: Vec<usize>,
    chain: Chain,
    /// In `chain`.
    packets: u32,
}

impl Stream {
    pub(super) fn new(memory: &'static Memory) -> Option<Self> {
        Some(Self {
            memory,
            decoder: OpusDecoder::new(48_000, 1).ok()?,
            state: None,
            missed: Vec::new(),
            ends: Vec::new(),
            chain: Chain::default(),
            packets: 0,
        })
    }

    pub(super) fn reset(&mut self) {
        // Has no reason to fail.
        _ = self.decoder.reset_state();
        self.state = None;
        self.missed.clear();
        self.ends.clear();
        self.chain = Chain::default();
        self.packets = 0;
    }

    /// As the decoder's `decode`: frames decoded into `pcm`, `None` for a
    /// packet that is none.
    pub(super) fn decode(&mut self, packet: &[u8], pcm: &mut [f32]) -> Option<usize> {
        let memory = self.memory;
        memory.counts.packet();
        if packet.len() > LONGEST {
            return self.decode_alone(packet, pcm);
        }
        // A title that gave the stream up may write over the packet: what is
        // looked up and what is decoded, and kept for others, is one copy.
        self.missed.extend_from_slice(packet);
        let begin = self.ends.last().copied().unwrap_or(0);
        self.chain = self.chain.then(&self.missed[begin..]);
        self.packets = self.packets.wrapping_add(1);
        if let Some((frames, state)) = memory.find(self.chain, pcm) {
            self.ends.push(self.missed.len());
            if state.is_some() {
                self.state = state;
                self.missed.clear();
                self.ends.clear();
            }
            return Some(frames);
        }
        self.catch_up(pcm);
        let frames = self
            .decoder
            .decode(&self.missed[begin..], MAX_FRAMES, pcm)
            .ok();
        self.missed.clear();
        self.ends.clear();
        let frames = frames?;
        let state = self.packets.is_multiple_of(STATE_EVERY);
        memory.keep(self.chain, &pcm[..frames], state.then_some(&self.decoder));
        Some(frames)
    }

    /// As without a memory. What follows is like nothing else until the next
    /// start, as this packet is not in the chain.
    fn decode_alone(&mut self, packet: &[u8], pcm: &mut [f32]) -> Option<usize> {
        static ALONE: AtomicU64 = AtomicU64::new(0);
        self.catch_up(pcm);
        self.missed.clear();
        self.ends.clear();
        self.chain = Chain([ALONE.fetch_add(1, Relaxed), u64::MAX]);
        self.decoder.decode(packet, MAX_FRAMES, pcm).ok()
    }

    /// Has the decoder see the packets it missed.
    fn catch_up(&mut self, pcm: &mut [f32]) {
        if self.state.is_none() && self.ends.is_empty() {
            return;
        }
        if let Some(state) = self.state.take() {
            if self.memory.spares {
                self.decoder.clone_from(&state);
            } else {
                self.decoder = OpusDecoder::clone(&state);
            }
        }
        let mut begin = 0;
        for &end in &self.ends {
            // Decoded before, by whoever kept it: only the state is of use.
            _ = self
                .decoder
                .decode(&self.missed[begin..end], MAX_FRAMES, pcm);
            begin = end;
        }
        let counts = &self.memory.counts;
        counts.caught_up.fetch_add(1, Relaxed);
        counts.again.fetch_add(self.ends.len() as u64, Relaxed);
    }
}

/// Since the last line.
#[derive(Default)]
struct Counts {
    packets: AtomicU64,
    found: AtomicU64,
    caught_up: AtomicU64,
    again: AtomicU64,
    kept: AtomicU64,
    in_use: AtomicU64,
    /// When the last line came, and at how many packets.
    told: Mutex<Option<(Instant, u64)>>,
}

impl Counts {
    /// A packet came; now and then a look at the time, for the line.
    fn packet(&self) {
        if self.packets.fetch_add(1, Relaxed) % 1024 == 1023 {
            self.tell();
        }
    }

    #[cold]
    fn tell(&self) {
        let Ok(mut told) = self.told.try_lock() else {
            return;
        };
        let now = Instant::now();
        let (last, before) = told.get_or_insert((now, 0));
        let span = (now - *last).as_secs_f32();
        if span < 10.0 {
            return;
        }
        // This one goes on, so that every 1024th packet comes by.
        let packets = self.packets.load(Relaxed) - *before;
        (*last, *before) = (now, *before + packets);
        let take = |c: &AtomicU64| c.swap(0, Relaxed);
        let found = take(&self.found);
        tracing::info!(
            "opus memory (WINMAC_APU_MEMO): {span:.1} s, {packets} packets, {found} from memory ({:.0} %), \
             caught up {} times with {} packets, {} kept, {} times in use for too long",
            found as f32 * 100.0 / packets.max(1) as f32,
            take(&self.caught_up),
            take(&self.again),
            take(&self.kept),
            take(&self.in_use),
        );
    }
}

pub(super) struct Memory {
    parts: [Mutex<Part>; PARTS],
    counts: Counts,
    /// `WINMAC_APU_MEMO_SPARE`, as in each part.
    spares: bool,
}

/// The memory, if the switch asks for one.
pub(super) fn on() -> Option<&'static Memory> {
    static MEMORY: OnceLock<Option<Memory>> = OnceLock::new();
    let memory = MEMORY.get_or_init(|| {
        let mib = std::env::var("WINMAC_APU_MEMO")
            .ok()?
            .trim()
            .parse::<usize>()
            .ok()?;
        let places = (mib.min(1024) << 20) / PLACE_BYTES;
        tracing::info!(
            WINMAC_APU_MEMO = mib,
            places,
            "memory of decoded Opus packets"
        );
        let spares = std::env::var_os("WINMAC_APU_MEMO_SPARE").is_some_and(|v| v == "1");
        if spares && mib > 0 {
            tracing::info!("WINMAC_APU_MEMO_SPARE: a full memory of decoded Opus packets takes nothing from the heap");
        }
        (mib > 0).then(|| Memory::new(places, spares))
    });
    memory.as_ref()
}

impl Memory {
    fn new(places: usize, spares: bool) -> Self {
        Self {
            parts: std::array::from_fn(|_| Mutex::new(Part::new(places.div_ceil(PARTS), spares))),
            counts: Counts::default(),
            spares,
        }
    }

    /// The part a chain belongs to, `None` if another thread has it for longer
    /// than it takes to copy a few packets: it may have lost its core.
    fn part(&self, chain: Chain) -> Option<MutexGuard<'_, Part>> {
        let part = &self.parts[chain.0[1] as usize % PARTS];
        for _ in 0..1000 {
            match part.try_lock() {
                Ok(part) => return Some(part),
                Err(TryLockError::Poisoned(e)) => return Some(e.into_inner()),
                Err(TryLockError::WouldBlock) => std::hint::spin_loop(),
            }
        }
        self.counts.in_use.fetch_add(1, Relaxed);
        None
    }

    /// Copies the samples of a chain's last packet to `pcm`: how many, and the
    /// decoder's state after it, if that was kept.
    fn find(&self, chain: Chain, pcm: &mut [f32]) -> Option<(usize, Option<Arc<OpusDecoder>>)> {
        let mut part = self.part(chain)?;
        let part = &mut *part;
        let i = *part.index.get(&chain)? as usize;
        let place = &mut part.places[i];
        let frames = place.frames;
        pcm[..frames].copy_from_slice(&part.samples[i][..frames]);
        place.hits = (place.hits + 1).min(3);
        self.counts.found.fetch_add(1, Relaxed);
        Some((frames, place.state.clone()))
    }

    /// With `decoder`, its state is kept as well.
    fn keep(&self, chain: Chain, samples: &[f32], decoder: Option<&OpusDecoder>) {
        if samples.len() > FRAMES {
            return;
        }
        // Without spare states one is made before the part is taken, and what
        // is not needed any more is freed after the part is given back.
        let mut state = decoder.filter(|_| !self.spares).map(|now| Arc::new(now.clone()));
        if let Some(mut part) = self.part(chain) {
            part.keep(chain, samples, decoder, &mut state);
            self.counts.kept.fetch_add(1, Relaxed);
        }
    }
}

struct Place {
    chain: Chain,
    frames: usize,
    /// Found here since it last had to prove itself.
    hits: u8,
    state: Option<Arc<OpusDecoder>>,
}

/// A part of the memory. What is new has to be found once within a quarter of
/// the places to stay on, among the old. There it goes round until it was not
/// found for as many rounds as it had been, at most three. What had to go
/// starts among the old if it comes back.
struct Part {
    index: HashMap<Chain, u32, BuildHasherDefault<AsIs>>,
    places: Vec<Place>,
    samples: Vec<[f32; FRAMES]>,
    /// Places at most.
    most: usize,
    /// In the order they came.
    young: VecDeque<u32>,
    old: VecDeque<u32>,
    /// Chains that had to go, each where its hash says, over what was there.
    gone: Box<[u64]>,
    /// States that had to go, to write the next ones over: a full memory takes
    /// nothing from the heap, whose lock all threads of the title share.
    /// None without `spares`.
    spare: Vec<Arc<OpusDecoder>>,
    spares: bool,
}

impl Part {
    fn new(most: usize, spares: bool) -> Self {
        // Twice as large as it gets, or it would grow for what it lost.
        let room = if spares { 2 * most } else { most };
        Self {
            index: HashMap::with_capacity_and_hasher(room, BuildHasherDefault::default()),
            places: Vec::with_capacity(most),
            // Only what is used of it takes memory.
            samples: Vec::with_capacity(most),
            most,
            young: VecDeque::with_capacity(most),
            old: VecDeque::with_capacity(most),
            gone: vec![0; GONE].into(),
            spare: Vec::with_capacity(if spares { most } else { 0 }),
            spares,
        }
    }

    /// Where `gone` has a chain. The lowest bits chose the part.
    fn gone(&mut self, chain: Chain) -> &mut u64 {
        &mut self.gone[(chain.0[1] >> 32) as usize % GONE]
    }

    /// Without `spares`, `made` is the state to keep, and then the one that is
    /// not needed any more: of what went, or the new one.
    fn keep(
        &mut self,
        chain: Chain,
        samples: &[f32],
        decoder: Option<&OpusDecoder>,
        made: &mut Option<Arc<OpusDecoder>>,
    ) {
        if self.index.contains_key(&chain) {
            // Another thread decoded it at the same time.
            return;
        }
        let back = *self.gone(chain) == chain.0[0];
        let i = if self.places.len() < self.most {
            self.samples.push([0.0; FRAMES]);
            self.places.len()
        } else {
            self.make_room()
        };
        let state = if self.spares { decoder.map(|now| self.state(now)) } else { made.take() };
        let place = Place {
            chain,
            frames: samples.len(),
            hits: 0,
            state,
        };
        match self.places.get_mut(i) {
            Some(before) => *made = std::mem::replace(before, place).state,
            None => self.places.push(place),
        }
        self.samples[i][..samples.len()].copy_from_slice(samples);
        self.index.insert(chain, i as u32);
        let among = if back { &mut self.old } else { &mut self.young };
        among.push_back(i as u32);
    }

    fn state(&mut self, decoder: &OpusDecoder) -> Arc<OpusDecoder> {
        // Those a stream still wants to go on from stay for another time: few,
        // as a stream has one at most.
        let free = self.spare.iter_mut().rposition(|state| Arc::get_mut(state).is_some());
        let mut state = match free {
            Some(i) => self.spare.swap_remove(i),
            None => return Arc::new(decoder.clone()),
        };
        if let Some(own) = Arc::get_mut(&mut state) {
            own.clone_from(decoder);
        }
        state
    }

    /// A place whose packet is no longer in the index.
    fn make_room(&mut self) -> usize {
        loop {
            let among_young = self.young.len() > self.most / 4 || self.old.is_empty();
            let from = if among_young {
                &mut self.young
            } else {
                &mut self.old
            };
            let i = from.pop_front().expect("every place is in one of them");
            let place = &mut self.places[i as usize];
            if place.hits > 0 {
                place.hits = if among_young { 0 } else { place.hits - 1 };
                self.old.push_back(i);
                continue;
            }
            if self.spares {
                self.spare.extend(place.state.take());
            }
            let chain = place.chain;
            self.index.remove(&chain);
            *self.gone(chain) = chain.0[0];
            return i as usize;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Random(u64);

    impl Random {
        fn below(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 20) as usize % n
        }
    }

    /// Made-up sounds of 20 ms packets for one channel, of every kind: random
    /// bytes decode to noise. One in four begins as the one before it does.
    fn sounds(random: &mut Random, n: usize) -> Vec<Vec<Vec<u8>>> {
        let mut sounds: Vec<Vec<Vec<u8>>> = Vec::new();
        for _ in 0..n {
            let long = random.below(4) == 0;
            let len = 2 + random.below(if long { 150 } else { 40 });
            let kinds = [1, 5, 9, 13, 15, 15, 15, 19, 23, 27, 31, 31];
            let kind = kinds[random.below(kinds.len())];
            let mut sound: Vec<Vec<u8>> = (0..len)
                .map(|_| {
                    // Now and then a packet of another kind, one that is none,
                    // one of two frames or one that is too long.
                    let (toc, bytes) = match random.below(90) {
                        0 => (kinds[random.below(kinds.len())] << 3, 30),
                        1 => (kind << 3 | 3, 1),
                        2 => (kind << 3 | 1, 60),
                        3 => (kind << 3 | 3, LONGEST + random.below(900)),
                        _ => (kind << 3, 20 + random.below(120)),
                    };
                    [toc]
                        .into_iter()
                        .chain((0..bytes).map(|_| random.below(256) as u8))
                        .collect()
                })
                .collect();
            if let (0, Some(before)) = (random.below(4), sounds.last()) {
                let same = (1 + random.below(6)).min(before.len()).min(sound.len());
                sound[..same].clone_from_slice(&before[..same]);
            }
            sounds.push(sound);
        }
        sounds
    }

    /// Streams that play sounds, often the same, from the start or on and on,
    /// and stop them anywhere, next to a decoder without a memory each.
    fn play(
        memory: &'static Memory,
        sounds: &[Vec<Vec<u8>>],
        seed: u64,
        streams: usize,
        rounds: usize,
    ) -> usize {
        struct Playing {
            with: Stream,
            without: OpusDecoder,
            sound: usize,
            at: usize,
            stop: usize,
        }
        let mut random = Random(seed);
        let mut playing: Vec<_> = (0..streams)
            .map(|_| Playing {
                with: Stream::new(memory).unwrap(),
                without: OpusDecoder::new(48_000, 1).unwrap(),
                sound: 0,
                at: 0,
                stop: 0,
            })
            .collect();
        let (mut a, mut b) = (vec![0.0; MAX_FRAMES], vec![0.0; MAX_FRAMES]);
        let mut good = 0;
        for round in 0..rounds {
            for (i, p) in playing.iter_mut().enumerate() {
                if p.stop == 0 {
                    // Half of the time one of a few sounds.
                    let any = random.below(2) == 0;
                    p.sound = random.below(if any { sounds.len() } else { 5 });
                    p.at = 0;
                    p.stop = match random.below(4) {
                        0 => 1 + random.below(sounds[p.sound].len()),
                        1 => sounds[p.sound].len() * (1 + random.below(4)),
                        _ => sounds[p.sound].len(),
                    };
                    match random.below(8) {
                        // Goes on without a new start.
                        0 => {}
                        1 => {
                            p.with = Stream::new(memory).unwrap();
                            p.without = OpusDecoder::new(48_000, 1).unwrap();
                        }
                        _ => {
                            p.with.reset();
                            p.without.reset_state().unwrap();
                        }
                    }
                }
                p.stop -= 1;
                let sound = &sounds[p.sound];
                let packet = &sound[p.at % sound.len()];
                p.at += 1;
                // What is there from before must not matter.
                a.fill(random.below(100) as f32);
                let with = p.with.decode(packet, &mut a);
                let without = p.without.decode(packet, MAX_FRAMES, &mut b).ok();
                assert_eq!(with, without, "round {round}, stream {i}");
                let n = without.unwrap_or(0);
                assert!(
                    a[..n]
                        .iter()
                        .zip(&b[..n])
                        .all(|(a, b)| a.to_bits() == b.to_bits()),
                    "round {round}, stream {i}, packet {} of sound {}",
                    p.at,
                    p.sound
                );
                assert!(p.with.ends.len() < STATE_EVERY as usize);
                good += usize::from(without.is_some());
            }
        }
        good
    }

    fn counts(memory: &Memory) -> [u64; 5] {
        let c = &memory.counts;
        [&c.found, &c.caught_up, &c.again, &c.kept, &c.in_use].map(|c| c.load(Relaxed))
    }

    #[test]
    fn no_sample_differs_from_memory() {
        let mut random = Random(0x1234_5678_9abc_def1);
        let sounds = sounds(&mut random, 40);
        // From one where nothing stays for long to one that keeps everything.
        for (places, spares) in [16, 200, 1000, 20_000].into_iter().flat_map(|places| [(places, false), (places, true)]) {
            let memory: &'static Memory = Box::leak(Box::new(Memory::new(places, spares)));
            let good = play(memory, &sounds, places as u64 + 77, 12, 250);
            let [found, caught_up, again, kept, _] = counts(memory);
            println!(
                "{places} places, spares {spares}: {good} packets, {found} found, caught up {caught_up} times with {again}, {kept} kept"
            );
            assert!(good > 2500 && kept > 500 && caught_up > 20 && again > caught_up);
            assert!(places < 200 || found > 300);
            for part in &memory.parts {
                let part = part.lock().unwrap();
                assert!(part.places.len() <= places.div_ceil(PARTS));
                assert_eq!(part.index.len(), part.places.len());
                assert_eq!(part.young.len() + part.old.len(), part.places.len());
                assert!(spares || part.spare.is_empty());
                assert!(
                    part.index
                        .iter()
                        .all(|(c, &i)| part.places[i as usize].chain == *c)
                );
            }
        }
    }

    #[test]
    fn several_threads_share_a_memory() {
        let mut random = Random(0xfeed_beef_1234_5671);
        let sounds = sounds(&mut random, 12);
        for spares in [false, true] {
            let memory: &'static Memory = Box::leak(Box::new(Memory::new(600, spares)));
            std::thread::scope(|s| {
                for t in 0..4 {
                    let sounds = &sounds;
                    s.spawn(move || play(memory, sounds, 99 + t, 5, 150));
                }
            });
            let [found, caught_up, again, kept, in_use] = counts(memory);
            println!(
                "{found} found, caught up {caught_up} times with {again}, {kept} kept, {in_use} times in use"
            );
            assert!(found > 300 && kept > 100);
        }
    }

    /// All threads of the title share the heap's locks: a memory that is full
    /// takes nothing from there (each state it kept was a block of 18 KB, and
    /// its index grew anew for what it had lost), also while streams go on from
    /// states that had to go.
    #[test]
    fn a_full_memory_leaves_the_heap_alone() {
        const PLACES: usize = 64;
        let decoder = OpusDecoder::new(48_000, 1).unwrap();
        let mut random = Random(0x0bad_cafe_1357_2467);
        let mut part = Part::new(PLACES, true);
        let mut chain = Chain::default();
        // What `find` hands to six streams, each for a while.
        let mut goes_on: [Option<Arc<OpusDecoder>>; 6] = Default::default();
        let mut keep = |packets: usize, state_every: usize| {
            for k in 0..packets {
                chain = chain.then(&k.to_le_bytes());
                let state = k % state_every == 0;
                part.keep(chain, &[0.5; FRAMES], state.then_some(&decoder), &mut None);
                let place = random.below(part.places.len());
                let place = &mut part.places[place];
                place.hits = (place.hits + 1).min(3);
                if place.state.is_some() {
                    goes_on[random.below(6)] = place.state.clone();
                }
            }
        };
        // More states than it keeps later, so that some are to spare.
        keep(40 * PLACES, 3);
        let packets = 100 * PLACES;
        let (blocks, _) = crate::test_heap::taken(|| keep(packets, 16));
        assert_eq!(blocks, 0, "blocks from the heap for {packets} packets kept");
    }

    /// Whoever has the part does not hold up the sound.
    #[test]
    fn a_part_in_use_is_left_alone() {
        let memory: &'static Memory = Box::leak(Box::new(Memory::new(64, true)));
        let all: Vec<_> = memory.parts.iter().map(|p| p.lock().unwrap()).collect();
        let mut random = Random(5);
        let sounds = sounds(&mut random, 3);
        std::thread::scope(|s| {
            s.spawn(|| assert!(play(memory, &sounds, 3, 2, 40) > 60));
        });
        drop(all);
        let [found, _, _, kept, in_use] = counts(memory);
        assert_eq!((found, kept), (0, 0));
        assert!(in_use >= 120);
    }

    #[test]
    fn a_chain_is_its_packets_in_order() {
        let of = |packets: &[&[u8]]| packets.iter().fold(Chain::default(), |c, p| c.then(p));
        let all = [
            of(&[]),
            of(&[b"a"]),
            of(&[b"a", b""]),
            of(&[b"a", b"\0"]),
            of(&[b"a\0"]),
            of(&[b"a", b"b"]),
            of(&[b"b", b"a"]),
            of(&[b"ab"]),
            of(&[b"01234567"]),
            of(&[b"01234567\0"]),
        ];
        for (i, a) in all.iter().enumerate() {
            for b in &all[..i] {
                assert!(a.0[0] != b.0[0] && a.0[1] != b.0[1], "{i}");
            }
        }
        assert_eq!(of(&[b"a", b"b"]), of(&[b"a"]).then(b"b"));
    }

    /// `cargo test the_cost_of_a_packet -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn the_cost_of_a_packet() {
        const STREAMS: usize = 120;
        const PACKETS: usize = 25;
        let mut random = Random(0x55aa_1234_9876_3331);
        let mut packet = || -> Vec<u8> {
            let bytes = (0..89).map(|_| random.below(256) as u8);
            [15 << 3].into_iter().chain(bytes).collect()
        };
        let sounds: Vec<Vec<Vec<u8>>> = (0..1200)
            .map(|_| (0..PACKETS).map(|_| packet()).collect())
            .collect();
        let mut pcm = vec![0.0; MAX_FRAMES];
        // 60 sounds come again, so many in a hundred; the others are new.
        for again in [0, 20, 40, 60, 100] {
            let memory: &'static Memory =
                Box::leak(Box::new(Memory::new((64 << 20) / PLACE_BYTES, true)));
            let mut with: Vec<_> = (0..STREAMS).map(|_| Stream::new(memory).unwrap()).collect();
            let mut without: Vec<_> = (0..STREAMS)
                .map(|_| OpusDecoder::new(48_000, 1).unwrap())
                .collect();
            let mut at: Vec<_> = (0..STREAMS).map(|i| (i % 60, i % PACKETS)).collect();
            let mut new = 60;
            // A round is a packet of each stream, one way and then the other.
            let mut took = [vec![], vec![]];
            for round in 0..600 {
                if round == 200 {
                    // The memory is full now.
                    memory.counts.found.store(0, Relaxed);
                    took = [vec![], vec![]];
                }
                let begin = Instant::now();
                for (without, &(sound, k)) in without.iter_mut().zip(&at) {
                    if k == 0 {
                        without.reset_state().unwrap();
                    }
                    _ = without.decode(&sounds[sound][k], MAX_FRAMES, &mut pcm);
                }
                let middle = Instant::now();
                for (with, &(sound, k)) in with.iter_mut().zip(&at) {
                    if k == 0 {
                        with.reset();
                    }
                    _ = with.decode(&sounds[sound][k], &mut pcm);
                }
                took[0].push(middle - begin);
                took[1].push(middle.elapsed());
                for (sound, k) in &mut at {
                    *k = (*k + 1) % PACKETS;
                    if *k == 0 {
                        new = if new + 1 < sounds.len() { new + 1 } else { 60 };
                        *sound = match random.below(100) {
                            n if n < again => random.below(60),
                            _ => new,
                        };
                    }
                }
            }
            let found = memory.counts.found.load(Relaxed) / (4 * STREAMS) as u64;
            let [without, with] = took.map(|mut t| {
                t.sort();
                t[t.len() / 2].as_secs_f64() * 1e6 / STREAMS as f64
            });
            println!("{again} % again: {found} % found, {without:.2} -> {with:.2} us");
        }
    }
}
