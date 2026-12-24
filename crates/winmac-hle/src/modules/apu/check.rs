//! mac: `WINMAC_APU_FAST=check`, `WINMAC_XMA_FAST=check` and
//! `WINMAC_DSP_FAST=check`: the title's own sound done both ways, the plain
//! one's samples given out, and here the count of results that were not the
//! same bit for bit. For one run that proves the fast ways on real sounds; it
//! costs what both together do.
//!
//! One line every ten seconds, target `winmac_hle::modules::apu::check`; a
//! warning once anything differed.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::Instant;

pub(crate) struct Compared {
    results: AtomicU64,
    unlike: AtomicU64,
}

/// Decoded Opus packets.
pub(crate) static OPUS: Compared = Compared::new();
/// Blocks of the DSP's convolution.
pub(crate) static REVERB: Compared = Compared::new();

impl Compared {
    const fn new() -> Self {
        Compared {
            results: AtomicU64::new(0),
            unlike: AtomicU64::new(0),
        }
    }

    pub(crate) fn note(&self, same: bool) {
        self.results.fetch_add(1, Relaxed);
        self.unlike.fetch_add(u64::from(!same), Relaxed);
        tell();
    }

    pub(crate) fn so_far(&self) -> (u64, u64) {
        (self.results.load(Relaxed), self.unlike.load(Relaxed))
    }
}

/// Bit for bit, but for which NaN it is.
pub(crate) fn same(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(a, b)| a.to_bits() == b.to_bits() || a.is_nan() && b.is_nan())
}

fn tell() {
    static BEGAN: OnceLock<Instant> = OnceLock::new();
    static NEXT: AtomicU64 = AtomicU64::new(10_000);
    let now = BEGAN.get_or_init(Instant::now).elapsed().as_millis() as u64;
    let next = NEXT.load(Relaxed);
    if now < next
        || NEXT
            .compare_exchange(next, now + 10_000, Relaxed, Relaxed)
            .is_err()
    {
        return;
    }
    let ((opus, a), (xma, b), (reverb, c)) = (
        OPUS.so_far(),
        winmac_formats::xma::checked(),
        REVERB.so_far(),
    );
    if a + b + c == 0 {
        tracing::info!(
            "sound both ways (=check): opus {opus} packets, xma {xma} frames, reverb {reverb} blocks, all the same"
        );
    } else {
        tracing::warn!(
            "sound both ways (=check): UNLIKE opus {a} of {opus} packets, xma {b} of {xma} frames, reverb {c} of {reverb} blocks"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_counts_what_differs() {
        let c = Compared::new();
        assert!(same(&[1.0, f32::NAN], &[1.0, -f32::NAN]));
        for (a, b) in [
            ([0.0], [0.0]),
            ([0.0], [-0.0]),
            ([1.0], [1.0 + f32::EPSILON]),
            ([2.5], [2.5]),
        ] {
            c.note(same(&a, &b));
        }
        assert!(!same(&[1.0], &[]));
        assert_eq!(c.so_far(), (4, 2));
    }
}
