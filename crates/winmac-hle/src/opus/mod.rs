//! mac: Opus, decoding only: [`OpusDecoder`] of opus-pure 0.2.4 (a port of
//! libopus, BSD-3-Clause, see LICENSE) with everything an encoder or a
//! container needs taken out and the decoding made cheaper. Used where
//! `WINMAC_APU_FAST=1` asks for it; without the switch the title's packets go
//! to opus-pure as before.
//!
//! What it promises is the same samples: for any packets in any order, bit for
//! bit what opus-pure gives on the same processor (`same.rs`). So no
//! operation on a sample is another one or rounds elsewhere; what changed is
//! how often buffers are cleared and copied, which values are worked out once
//! and kept, and how many values an instruction handles.
//!
//! On ARM64 it gives the samples it gives on x86-64 with AVX2 and FMA
//! (`x86_on_neon.rs`), which opus-pure's own ARM64 code does not.
//!
//! A module and not a crate of its own: a new crate changes `Cargo.lock`, which
//! is part of the key of the translated shaders on disk
//! (`winmac-shader/build.rs`), and every shader was translated again (measured
//! 23.12.2026: nine to ten threads busy for minutes, in every run).
#![allow(unsafe_op_in_unsafe_fn)]
#![allow(clippy::too_many_arguments)]
#![allow(clippy::needless_range_loop)]
#![allow(clippy::missing_safety_doc)]

#[cfg(target_arch = "x86_64")]
pub(crate) use std::arch::x86_64 as x86_intrinsics;
#[cfg(any(target_arch = "aarch64", target_arch = "arm64ec"))]
#[path = "x86_on_neon.rs"]
pub(crate) mod x86_intrinsics;

/// Whether the processor has what a kernel is written in; natively always,
/// see `x86_on_neon.rs`.
macro_rules! has {
    ($feature:tt) => {{
        #[cfg(target_arch = "x86_64")]
        {
            std::arch::is_x86_feature_detected!($feature)
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            true
        }
    }};
}
pub(crate) use has;

mod celt;
mod config;
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64", target_arch = "arm64ec"))]
mod cpu_features;
mod decoder;
mod error;
mod lanes;
mod packet;
mod range_coder;
mod silk;
mod toc;

pub use decoder::OpusDecoder;
pub use error::{Error, Result};

/// Every value decoding has from the system's `cos` and `sin`, which need not
/// round alike everywhere: the transforms' tables and the rotation of every
/// vector there can be.
pub fn table_values(add: &mut dyn FnMut(f32)) {
    celt::modes::default_mode().mdct.values(&mut |v| add(v));
    celt::pvq::rotation_values(&mut |v| add(v));
}

/// Decodes with the [`table_values`] of another build from here on, so that
/// both have the same samples (`crate::kerne`); `false` if they are not this
/// decoder's, or one was made before with others.
#[allow(dead_code)] // what native code calls
pub fn adopt_tables(values: &[f32]) -> bool {
    let mut count = 0;
    let mut own = celt::modes::CeltMode::new_48000_960_120();
    own.mdct.values(&mut |_| count += 1);
    if values.len() < count {
        return false;
    }
    let (transforms, rotations) = values.split_at(count);
    own.mdct.adopt(transforms);
    celt::modes::adopt(own);
    if !celt::pvq::adopt_rotations(rotations) {
        return false;
    }
    let (mut at, mut alike) = (0, true);
    table_values(&mut |v| {
        alike &= values.get(at).is_some_and(|w| w.to_bits() == v.to_bits());
        at += 1;
    });
    alike && at == values.len()
}

/// `2^x` as the bands' gains take it, and as the noise in collapsed bands
/// does: what the decoder calls, for tests over all of their arguments
/// (tools/macos/kerne/pruefung/libm.rs).
#[allow(dead_code)]
pub fn exp2_db(x: f32) -> f32 {
    celt::bands::exp2_db(x)
}

/// See [`exp2_db`].
#[allow(dead_code)]
pub fn exp2(x: f32) -> f32 {
    celt::bands::exp2(x)
}

#[cfg(test)]
mod same;
