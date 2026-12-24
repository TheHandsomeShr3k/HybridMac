//! mac: `WINMAC_APU_CENSUS=1` (off by default; only counts): what the title's
//! Opus packets are, and how many of them it has us decode again.
//!
//! A sound that loops, or that several streams play at once, comes as the same
//! packets over and over. One with the same bytes in a stream that began the
//! same way (every packet since its last reset or activation was the same too)
//! has to decode to the same samples, so a memory of earlier results could
//! answer it. The line also counts the packets that gave samples they had given
//! before, whatever came ahead of them: as many as such a memory could reach
//! if it compared the decoders' states.
//!
//! One line every ten seconds, target `winmac_hle::modules::apu::census`.
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// So many of each kind are remembered, then all anew.
const KEPT: usize = 1 << 19;

/// How long ago something was there before: ever, and within so many seconds.
#[derive(Default, Clone, Copy, Debug, PartialEq)]
struct Again {
    ever: u64,
    s1: u64,
    s10: u64,
    s60: u64,
}

impl std::fmt::Display for Again {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} (within 1 s {}, 10 s {}, 60 s {})",
            self.ever, self.s1, self.s10, self.s60
        )
    }
}

#[derive(Default, Clone, Debug, PartialEq)]
struct Counts {
    packets: u64,
    bytes: u64,
    frames: u64,
    kept_frames: u64,
    silk: u64,
    hybrid: u64,
    celt: u64,
    stereo: u64,
    silent: u64,
    restarts: u64,
    same_bytes: Again,
    same_start: Again,
    same_result: Again,
}

/// When each hash was there last, in milliseconds since the count began.
#[derive(Default)]
struct Seen(HashMap<u64, u64>);

impl Seen {
    fn note(&mut self, key: u64, now: u64, again: &mut Again) {
        if self.0.len() >= KEPT {
            self.0.clear();
        }
        if let Some(last) = self.0.insert(key, now) {
            let age = now - last;
            again.ever += 1;
            again.s1 += u64::from(age < 1_000);
            again.s10 += u64::from(age < 10_000);
            again.s60 += u64::from(age < 60_000);
        }
    }
}

struct Inner {
    began: Instant,
    /// Of the line before.
    told: u64,
    bytes: Seen,
    starts: Seen,
    results: Seen,
    /// Each stream's hash over its packets since it began.
    streams: HashMap<u32, u64>,
    counts: Counts,
}

pub(super) struct Census(Mutex<Inner>);

pub(super) fn on() -> Option<&'static Census> {
    static CENSUS: OnceLock<Option<Census>> = OnceLock::new();
    CENSUS
        .get_or_init(|| {
            std::env::var_os("WINMAC_APU_CENSUS")
                .is_some_and(|v| v == "1")
                .then(Census::new)
        })
        .as_ref()
}

/// 64 bits over some bytes, good enough to tell packets apart.
fn hash(bytes: &[u8], seed: u64) -> u64 {
    const K: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut h = seed ^ (bytes.len() as u64).wrapping_mul(K);
    let (words, rest) = bytes.as_chunks::<8>();
    let mut last = [0u8; 8];
    last[..rest.len()].copy_from_slice(rest);
    for word in words.iter().chain([&last]) {
        let wide = u128::from(h ^ u64::from_le_bytes(*word)) * u128::from(K);
        h = (wide as u64 ^ (wide >> 64) as u64).wrapping_add(K);
    }
    h
}

impl Census {
    fn new() -> Self {
        Census(Mutex::new(Inner {
            began: Instant::now(),
            told: 0,
            bytes: Seen::default(),
            starts: Seen::default(),
            results: Seen::default(),
            streams: HashMap::new(),
            counts: Counts::default(),
        }))
    }

    /// The stream's decoder is as new.
    pub(super) fn restart(&self, stream: u32) {
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        inner.streams.insert(stream, 0);
        inner.counts.restarts += 1;
    }

    /// A packet decoded to `samples`, of which the title takes `kept` frames.
    pub(super) fn packet(
        &self,
        stream: u32,
        packet: &[u8],
        channels: usize,
        samples: &[f32],
        kept: usize,
    ) {
        let Some(&toc) = packet.first() else {
            return;
        };
        let key = hash(packet, channels as u64);
        // SAFETY: any float is four bytes.
        let raw = unsafe {
            std::slice::from_raw_parts(samples.as_ptr().cast::<u8>(), size_of_val(samples))
        };
        let result = hash(raw, key);
        let silent = samples.iter().all(|&s| s == 0.0);
        let mut inner = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let inner = &mut *inner;
        let now = inner.began.elapsed().as_millis() as u64;
        let start = inner.streams.entry(stream).or_insert(0);
        // With this packet the start is the next one's.
        *start = hash(packet, *start ^ channels as u64);
        let c = &mut inner.counts;
        c.packets += 1;
        c.bytes += packet.len() as u64;
        c.frames += (samples.len() / channels) as u64;
        c.kept_frames += kept as u64;
        match toc >> 3 {
            0..12 => c.silk += 1,
            12..16 => c.hybrid += 1,
            _ => c.celt += 1,
        }
        c.stereo += u64::from(toc & 4 != 0);
        c.silent += u64::from(silent);
        inner.bytes.note(key, now, &mut c.same_bytes);
        inner.starts.note(*start, now, &mut c.same_start);
        inner.results.note(result, now, &mut c.same_result);
        let span = now - inner.told;
        if span >= 10_000 {
            inner.told = now;
            let c = std::mem::take(&mut inner.counts);
            tracing::info!(
                "opus census (WINMAC_APU_CENSUS=1): {:.1} s, {} packets of {} bytes and {} frames each ({} frames kept), \
                 silk {} hybrid {} celt {}, stereo {}, silent {}, restarts {}; there before: bytes {}, start {}, result {}",
                span as f32 / 1000.0,
                c.packets,
                c.bytes / c.packets.max(1),
                c.frames / c.packets.max(1),
                c.kept_frames / c.packets.max(1),
                c.silk,
                c.hybrid,
                c.celt,
                c.stereo,
                c.silent,
                c.restarts,
                c.same_bytes,
                c.same_start,
                c.same_result,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_tells_a_loop_from_a_new_sound() {
        let census = Census::new();
        let sound = [[0x08u8, 1, 2, 3], [0x68, 4, 5, 6], [0xfc, 7, 8, 9]];
        let play = |stream: u32, samples: f32| {
            for (i, packet) in sound.iter().enumerate() {
                census.packet(stream, packet, 2, &[samples * i as f32; 8], 3);
            }
        };
        census.restart(1);
        play(1, 1.0); // new
        play(1, 1.0); // a loop: the same bytes and samples, not from the start
        census.restart(2);
        play(2, 1.0); // another stream of it, from the start
        play(1, 2.0); // the same bytes, other samples but for the silent first
        let c = census.0.lock().unwrap().counts.clone();
        assert_eq!(
            c,
            Counts {
                packets: 12,
                bytes: 48,
                frames: 48,
                kept_frames: 36,
                silk: 4,
                hybrid: 4,
                celt: 4,
                stereo: 4,
                silent: 4,
                restarts: 2,
                same_bytes: Again {
                    ever: 9,
                    s1: 9,
                    s10: 9,
                    s60: 9
                },
                same_start: Again {
                    ever: 3,
                    s1: 3,
                    s10: 3,
                    s60: 3
                },
                same_result: Again {
                    ever: 7,
                    s1: 7,
                    s10: 7,
                    s60: 7
                },
            }
        );
    }
}
