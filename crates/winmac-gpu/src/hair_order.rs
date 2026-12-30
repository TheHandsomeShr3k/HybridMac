// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
//! mac (`WINMAC_HAIR_ORDER=1`, off unless set; the starter sets it on an M1 and an M2): 64-bit minima and maxima on image
//! texels in the GPU's raster order, not by our locks.
//!
//! What it is about is in `crate::hair_atomic`: the title's hair, leaves, fences and shards keep the nearest fragment of a texel
//! with a 64-bit maximum, and our translation holds one lock per texel for it. An M3 and later have the operation itself. An M1
//! and an M2 kept the locks: where one pixel is covered many times over, the lanes that wait for a lock turn, up to 65,536 times
//! each, and macOS ends a draw whose pixels run for about 50 ms. In a small test app of ours on an M1 (45 seconds, many layers)
//! 271 lanes gave up that way. They go on without the lock, and then a fragment can get lost. In order there is nothing to give
//! up, and the longest work took a tenth.
//!
//! Every Apple GPU can put the fragments of one pixel in order instead (a rasterizer ordered view, a raster order group in
//! Metal): the second waits, without turning, until the first is done. So the program reads the texel, compares and writes.
//! That is exact, however many there are, and none gives up.
//!
//! The order is among the fragments of one pixel, one layer and one sample, inside a render pass. So a program keeps its locks
//!
//! - if it is no pixel program,
//! - if the texel is not the drawn pixel's own, if the old value is read, or it is no minimum or maximum ([`rewrite`] says why),
//! - in a pipeline with more samples than one, with a layer for each primitive, or that Metal refuses otherwise.
//!
//! Then its draws have a pass of their own with a barrier before and after ([`keeps_locks`], `MetalPipeline::locks_alone`):
//! an order and a lock do not know of each other. Two passes are apart by the bridge's fences as ever, and so are draws and
//! compute programs.
//!
//! No option of the translator is new. A program is translated as ever; one that comes out with locks is translated once more
//! without them, under that translation's own key, as for `WINMAC_HAIR_ATOMIC64`, and what comes out is changed here. So no
//! translation in the cache gets another key or other bytes, and without the switch nothing in here runs.
//!
//! Metal's converter orders a view with a word that every fragment writes, whose address it takes from fragment buffer 5. The
//! bridge gives it address 0, as Apple's converter manual asks for, when it sees the same switch.

#![cfg_attr(not(windows), allow(dead_code))]

mod module;
mod rewrite;

/// Whether `WINMAC_HAIR_ORDER` asks for it, given whether 64-bit image atomics are the GPU's own in this run (`own`,
/// `crate::hair_atomic::on`) and whether the translations have locks at all. `Err`: asked for, and why not.
fn wanted(value: Option<&str>, own: bool, locks: bool) -> Result<bool, &'static str> {
    if value.map(str::trim) != Some("1") {
        return Ok(false);
    }
    if own {
        return Err("the GPU's own atomics do it (WINMAC_HAIR_ATOMIC64)");
    }
    if !locks {
        return Err("the translations have no locks to replace (WINMAC_ATOMIC_LOCKS)");
    }
    Ok(true)
}

/// Whether the first program of a pipeline gives each primitive a layer of its own to be drawn into: then two fragments of one
/// place are in no order. `container`: its translation, whose signatures of vertices and primitives name such an output.
pub(crate) fn layered(container: &[u8]) -> bool {
    /// `D3D_NAME_RENDER_TARGET_ARRAY_INDEX`.
    const LAYER: u32 = 4;
    const ELEMENT: usize = 32;
    let word = |b: &[u8], at: usize| b.get(at..at + 4).map(|w| u32::from_le_bytes(w.try_into().expect("4 bytes")));
    rewrite::parts(container).is_none_or(|parts| {
        parts.iter().filter(|(name, _)| matches!(*name, b"OSG1" | b"PSG1")).any(|(_, data)| {
            let n = word(data, 0).unwrap_or(0) as usize;
            // Count and place of the first; then each with its stream, name, index and meaning first.
            (0..n).any(|i| word(data, 8 + ELEMENT * i + 12).is_none_or(|meaning| meaning == LAYER))
        })
    })
}

#[cfg(windows)]
pub(crate) use here::{goes, keeps_locks, note_pipeline, on, pair, report, translation, why_not};

#[cfg(windows)]
mod here {
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    use std::sync::{Arc, OnceLock, RwLock};

    use winmac_shader::emit::{HostShader, Options};

    use super::*;
    use crate::hair_atomic::{Form, form_of, own_options};
    use crate::pipeline::Shader;

    /// The log target of what is only told: a filter that shows the Metal backend's lines (`winmac_gpu::metal=info`) shows
    /// these.
    const LOG: &str = "winmac_gpu::metal::hair_order";

    /// Whether pixel programs with locks go in order in this run. Decided once, and said.
    pub(crate) fn on() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| {
            if !crate::metal::on() {
                return false;
            }
            let asked = std::env::var("WINMAC_HAIR_ORDER").ok();
            let locks = crate::shader_cache::runtime_options().atomic_locks;
            let on = wanted(asked.as_deref(), crate::hair_atomic::on(), locks).unwrap_or_else(|why| {
                tracing::info!(target: LOG, why, "WINMAC_HAIR_ORDER=1 does nothing");
                false
            });
            tracing::info!(target: LOG, on, "WINMAC_HAIR_ORDER: 64-bit minima and maxima on images in the GPU's raster order, not by locks");
            on
        })
    }

    /// Programs by their containers' hash.
    struct Programs(RwLock<Option<HashSet<[u8; 32]>>>);

    impl Programs {
        fn has(&self, hash: &[u8; 32]) -> bool {
            self.0.read().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|s| s.contains(hash))
        }

        fn add(&self, hash: [u8; 32]) -> u64 {
            let mut all = self.0.write().unwrap_or_else(|e| e.into_inner());
            let all = all.get_or_insert_with(HashSet::new);
            all.insert(hash);
            all.len() as u64
        }

        fn count(&self) -> u64 {
            self.0.read().unwrap_or_else(|e| e.into_inner()).as_ref().map_or(0, |s| s.len() as u64)
        }
    }

    /// Those that go in order, and those that keep their locks beside them.
    static ORDERED: Programs = Programs(RwLock::new(None));
    static KEEP: Programs = Programs(RwLock::new(None));
    /// Pipelines whose pixel program has its locks although it goes in order elsewhere.
    static PIPELINES: AtomicU64 = AtomicU64::new(0);

    /// Whether the program of the container with this hash goes in order: its other translations are to as well.
    pub(crate) fn goes(hash: &[u8; 32]) -> bool {
        ORDERED.has(hash)
    }

    /// Whether the program of the container with this hash has locks while others go in order: nothing may write beside it.
    pub(crate) fn keeps_locks(hash: &[u8; 32]) -> bool {
        KEEP.has(hash)
    }

    /// `done`, the translation of `container` with `options`, or in its place the one whose 64-bit image atomics go in order,
    /// where the program has locks for them and can do without.
    pub(crate) fn translation(
        stage: &str,
        container: &[u8],
        options: Option<Options>,
        done: (Result<HostShader, String>, bool),
    ) -> (Result<HostShader, String>, bool) {
        // Nothing but locks sets this on Metal (`shader_cache::runtime_options`).
        if !done.0.as_ref().is_ok_and(|h| h.view_marks) || !on() {
            return done;
        }
        let hash = blake3::hash(container);
        let name = &hash.to_hex()[..16];
        let keep = |why: &str| {
            let n = KEEP.add(*hash.as_bytes());
            tracing::warn!(hash = name, stage, n, why, "WINMAC_HAIR_ORDER: a program keeps its locks (one that draws does it in passes of its own)");
        };
        if stage != "pixel" {
            keep("only pixels have an order");
            return done;
        }
        if crate::shader_replace::names(name) {
            keep("it has a replacement");
            return done;
        }
        if form_of(container) != Form::Own {
            keep("it reads the old value, or does more than a minimum or maximum");
            return done;
        }
        let options = own_options(options.unwrap_or_else(crate::shader_cache::runtime_options));
        let (host, cached) = crate::shader_cache::host_shader_with(container, options);
        match host.and_then(in_order) {
            Ok((host, places)) => {
                let n = ORDERED.add(*hash.as_bytes());
                if n.is_power_of_two() {
                    tracing::info!(target: LOG, hash = name, n, places, cached, "WINMAC_HAIR_ORDER: pixel programs whose 64-bit image atomics go in order");
                }
                (Ok(host), cached)
            }
            Err(why) => {
                keep(&why);
                done
            }
        }
    }

    /// The translation `host`, made without locks, with its atomics in order, and how many it has.
    fn in_order(mut host: HostShader) -> Result<(HostShader, u32), String> {
        if host.view_marks {
            return Err("its translation has locks all the same".into());
        }
        let (dxil, places) = rewrite::in_order(&host.dxil)?;
        host.dxil = dxil;
        // The locks' buffer stays among the root arguments, unread: without it every partner stage would get another root
        // signature, and with that other code.
        host.view_marks = true;
        Ok((host, places))
    }

    /// The same for a mesh and a pixel program translated together (`crate::pipeline::translate_linked`).
    pub(crate) fn pair((mesh, pixel): (HostShader, Option<HostShader>)) -> Result<(HostShader, Option<HostShader>), String> {
        let pixel = pixel.map(in_order).transpose().map_err(|why| format!("not in order: {why}"))?;
        Ok((mesh, pixel.map(|p| p.0)))
    }

    /// Why a pipeline of `stages` cannot have its pixel program in order, if it cannot: with `samples` for a pixel, or into
    /// layers.
    pub(crate) fn why_not(first: &[u8], samples: u32) -> Option<&'static str> {
        if samples > 1 {
            return Some("more samples than one for a pixel");
        }
        layered(first).then_some("a layer for each primitive")
    }

    /// A pipeline of `shaders` gets the locks after all.
    pub(crate) fn note_pipeline(shaders: &[Arc<Shader>], why: &str) {
        let n = PIPELINES.fetch_add(1, Relaxed) + 1;
        if n <= 8 || n.is_power_of_two() {
            tracing::warn!(?shaders, n, why, "WINMAC_HAIR_ORDER: a pipeline keeps its locks, and draws in passes of its own");
        }
    }

    /// How many programs there are of each kind, if that has changed since it was said last.
    pub(crate) fn report(frame: u64) {
        static SAID: AtomicU64 = AtomicU64::new(0);
        let [ordered, locks, pipelines] = [ORDERED.count(), KEEP.count(), PIPELINES.load(Relaxed)];
        let now = ordered << 40 | locks << 20 | pipelines;
        if SAID.swap(now, Relaxed) != now {
            tracing::info!(target: LOG, frame, in_order = ordered, with_locks = locks, pipelines_with_locks = pipelines, "WINMAC_HAIR_ORDER: programs with 64-bit image atomics");
        }
    }
}

#[cfg(test)]
mod tests;
