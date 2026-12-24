//! mac (`WINMAC_HAIR_ATOMIC64=1`, off unless set): 64-bit minima and maxima
//! on image texels by the GPU's own texture atomics instead of our locks.
//!
//! The title's hair keeps the nearest fragment of a texel with a 64-bit
//! maximum on an image of two 32-bit numbers (the depth above, what lies
//! there below). Our translation holds one lock per texel for it
//! (`winmac_shader::emit::Options::atomic_locks`): where hair covers one texel
//! many times over, the lanes that wait for a lock turn, and a crowd made
//! them turn for so long that macOS may stop the command buffer. Apple GPUs
//! from family 9 on have the operation itself, on `RG32Uint` textures.
//!
//! What it does not have is the old value, so a program that reads what was
//! in the texel before, or that swaps, keeps its locks ([`Form`]). Both
//! kinds must not write one texel at one time: the GPU's own maximum can
//! land between a lock holder's read and its write, and be lost. Of the
//! 1,027 programs with locks in a filled cache one reads the old value;
//! it is named in the log when it is translated.
//!
//! No option of the translator is new, so no translation made without the
//! switch changes its key or its bytes: a program is translated as ever, and
//! only one that comes out with locks is translated once more without them
//! ([`own_options`]), under that translation's own key.
//!
//! The textures ask Metal for atomics when they are made ([`usage`]): every
//! flat single-sample `RG32Uint` texture the title makes for unordered
//! access. Metal gives them to no other format of that size, and does not
//! refuse: asked for on `RG32Float` it ends the process (measured, family
//! 10). So the format is chosen `RG32Uint` where the title leaves it open
//! ([`chosen`]), and is asked for nothing where it does not ([`kept`]).
//! Where a texture for atomics cannot be had ([`on`] tries one first, in a
//! heap and out of one), the switch does nothing and the locks stay.
//!
//! A program that keeps its locks draws in a pass of its own, with a barrier
//! before and after ([`keeps_locks`]): then nothing without locks runs
//! beside it.

#![cfg_attr(not(windows), allow(dead_code))]

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use winmac_shader::emit::Options;
use winmac_shader::gfx10::{Fields, decode};

/// `MTLPixelFormatRG32Uint` (`crate::metal::format` is there on Windows only).
const RG32_UINT: u64 = 103;

/// `MTLTextureUsageShaderAtomic`.
pub(crate) const ATOMIC: u64 = 0x20;

/// The first Apple GPU family with 64-bit minima and maxima on textures.
const FAMILY: u32 = 1009;

/// Which way a program's 64-bit image atomics can go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Form {
    /// It has none.
    Without,
    /// Minima and maxima whose old value nothing reads: the GPU's own.
    Own,
    /// The old value is read, or it is no minimum or maximum: the locks.
    Locks,
}

/// The [`Form`] of console code; code that does not decode keeps its locks.
pub(crate) fn form(code: &[u8]) -> Form {
    let Ok(all) = decode(code) else { return Form::Locks };
    let mut form = Form::Without;
    for i in &all {
        let Some(op) = i.name().and_then(|n| n.strip_prefix("image_atomic_")) else { continue };
        let Fields::Image { dmask, cache, .. } = i.fields(false) else { return Form::Locks };
        // Two data dwords a value: a 64-bit one (compare and swap has two values).
        if dmask.count_ones() != if op.ends_with("cmpswap") { 4 } else { 2 } {
            continue;
        }
        if !matches!(op, "umin" | "umax") || cache.glc {
            return Form::Locks;
        }
        form = Form::Own;
    }
    form
}

/// `options` without the locks and all that is only about them.
pub(crate) fn own_options(options: Options) -> Options {
    Options {
        atomic_locks: false,
        atomic_lock_rounds: false,
        atomic_umax: false,
        atomic_lock_helpers: false,
        atomic_lock_keys: false,
        ..options
    }
}

/// What the title asks of a texture that its hair can be in: made for
/// unordered access, flat (one slice or more), one sample.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Asked {
    pub(crate) unordered: bool,
    pub(crate) flat: bool,
    pub(crate) samples: u32,
}

impl Asked {
    fn fits(self) -> bool {
        self.unordered && self.flat && self.samples <= 1
    }
}

/// Whether `WINMAC_HAIR_ATOMIC64` asks for it, given the GPU family the run
/// was told (`WINMAC_METAL_GPU_FAMILY`: the converter's code for a lower one
/// has no such atomics) and whether the translations have locks at all.
/// `Err`: asked for, and why not.
fn wanted(value: Option<&str>, family: Option<&str>, locks: bool) -> Result<bool, &'static str> {
    if value.map(str::trim) != Some("1") {
        return Ok(false);
    }
    if !locks {
        return Err("the translations have no locks to replace (WINMAC_ATOMIC_LOCKS)");
    }
    match family.and_then(|f| f.trim().parse::<u32>().ok()) {
        Some(f) if f >= FAMILY => Ok(true),
        Some(_) => Err("the GPU family is below Apple9 (WINMAC_METAL_GPU_FAMILY)"),
        None => Err("the GPU family is not told (WINMAC_METAL_GPU_FAMILY)"),
    }
}

/// Metal refused a texture with [`ATOMIC`] after all.
static REFUSED: AtomicBool = AtomicBool::new(false);
/// Programs with the GPU's own atomics, programs that keep locks, textures
/// asked for atomics, textures of two 32-bit numbers that cannot be.
static COUNT: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// Whether textures are asked for atomics.
fn asks() -> bool {
    on() && !REFUSED.load(Ordering::Relaxed)
}

/// The usage a title texture asks for beyond the usual, of Metal format
/// `format`: [`ATOMIC`] or nothing.
pub(crate) fn usage(asked: Asked, format: u64) -> u64 {
    // Asked at every look for a texture: the cheap part first.
    if format == RG32_UINT && asked.fits() && asks() { ATOMIC } else { 0 }
}

/// Whether a texture of DXGI format `dxgi` is made as `RG32Uint`, which
/// alone takes atomics: one of two 32-bit numbers of no type (15), whose
/// views all name one.
pub(crate) fn chosen(asked: Asked, dxgi: u32) -> bool {
    dxgi == 15 && asked.fits() && on()
}

/// `usage` with [`ATOMIC`] only for a texture that takes it (one made again
/// for another format has the usage of the one before; Metal ends the
/// process for it).
pub(crate) fn kept(usage: u64, format: u64, flat: bool, samples: u32) -> u64 {
    if format == RG32_UINT && flat && samples <= 1 { usage } else { usage & !ATOMIC }
}

#[cfg(not(windows))]
pub(crate) fn on() -> bool {
    false
}

#[cfg(windows)]
pub(crate) use here::{is_own, keeps_locks, on, refused, texture_made, translation};

#[cfg(windows)]
mod here {
    use std::collections::HashSet;
    use std::sync::{OnceLock, RwLock};

    use winmac_shader::emit::HostShader;

    use super::*;
    use crate::metal::TextureArgs;

    /// The log target of what is only told: a filter that shows the Metal
    /// backend's lines (`winmac_gpu::metal=info`) shows these.
    const LOG: &str = "winmac_gpu::metal::hair_atomic";

    /// Whether 64-bit minima and maxima on images are the GPU's own in this
    /// run: asked for, and Metal gives textures for them. Decided once.
    pub(crate) fn on() -> bool {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| {
            let asked = std::env::var("WINMAC_HAIR_ATOMIC64").ok();
            let family = std::env::var("WINMAC_METAL_GPU_FAMILY").ok();
            if asked.is_none() || !crate::metal::on() {
                return false;
            }
            let locks = crate::shader_cache::runtime_options().atomic_locks;
            match wanted(asked.as_deref(), family.as_deref(), locks).and_then(|on| if on { tried().map(|()| true) } else { Ok(false) }) {
                Ok(on) => {
                    tracing::info!(target: LOG, on, "WINMAC_HAIR_ATOMIC64: 64-bit minima and maxima on images by the GPU's own atomics, not by locks");
                    on
                }
                Err(why) => {
                    tracing::warn!(why, "WINMAC_HAIR_ATOMIC64=1 does nothing: the locks stay");
                    false
                }
            }
        })
    }

    /// Whether Metal makes textures for atomics, alone and placed in a heap
    /// as the alias pool's are. A bridge that knows a GPU without them says no
    /// here (`make_texture`, `placed`); Metal itself would end the process,
    /// which is why the family is asked first ([`wanted`]).
    fn tried() -> Result<(), &'static str> {
        let m = crate::metal::metal().ok_or("no Metal backend")?;
        let args = TextureArgs {
            kind: 2,
            format: RG32_UINT,
            width: 16,
            height: 16,
            depth: 1,
            layers: 1,
            levels: 1,
            samples: 1,
            // Read, write, views of other formats, atomics; private.
            usage: 0x13 | ATOMIC,
            storage: 2,
            ..Default::default()
        };
        let alone = m.texture(args).ok_or("Metal refuses a texture for atomics")?;
        crate::metal::memory::bury(alone.handle);
        let (size, _) = m.heap_texture_size(&args).ok_or("Metal gives no size for a texture for atomics in a heap")?;
        let (heap, _) = m.placement_heap(size).ok_or("no heap to try a texture for atomics in")?;
        let placed = m.placed_texture(heap, 0, &args);
        if let Some(t) = placed {
            crate::metal::memory::bury(t.handle);
        }
        crate::metal::memory::bury(heap);
        placed.map(|_| ()).ok_or("Metal refuses a texture for atomics in a heap")
    }

    /// Programs by their containers' hash.
    struct Programs(RwLock<Option<HashSet<[u8; 32]>>>);

    impl Programs {
        fn has(&self, hash: &[u8; 32]) -> bool {
            self.0.read().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|s| s.contains(hash))
        }

        fn add(&self, hash: &blake3::Hash) {
            self.0.write().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashSet::new).insert(*hash.as_bytes());
        }
    }

    /// Those translated with the GPU's own atomics, and those that keep their locks beside them.
    static OWN: Programs = Programs(RwLock::new(None));
    static KEEP: Programs = Programs(RwLock::new(None));

    /// Whether the program of the container with this hash was translated
    /// with the GPU's own atomics: its other translations are to be as well.
    pub(crate) fn is_own(hash: &[u8; 32]) -> bool {
        OWN.has(hash)
    }

    /// Whether the program of the container with this hash has locks while
    /// others have the GPU's own atomics: nothing may write beside it.
    pub(crate) fn keeps_locks(hash: &[u8; 32]) -> bool {
        KEEP.has(hash)
    }

    /// `done`, the translation of `container` with `options`, or in its place
    /// the one without locks, where the program has them and can do without.
    pub(crate) fn translation(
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
            KEEP.add(&hash);
            let n = COUNT[1].fetch_add(1, Ordering::Relaxed) + 1;
            tracing::warn!(hash = name, n, why, "WINMAC_HAIR_ATOMIC64: a program keeps its locks (one that draws does it in passes of its own)");
        };
        if crate::shader_replace::names(name) {
            keep("it has a replacement");
            return done;
        }
        if code(container).map_or(Form::Locks, |c| super::form(&c)) != Form::Own {
            keep("it reads the old value, or does more than a minimum or maximum");
            return done;
        }
        let options = own_options(options.unwrap_or_else(crate::shader_cache::runtime_options));
        let (host, cached) = crate::shader_cache::host_shader_with(container, options);
        match host {
            Ok(mut host) if !host.view_marks => {
                // The locks' buffer stays among the root arguments, unread:
                // without it every partner stage would get another root
                // signature, and with that other code.
                host.view_marks = true;
                OWN.add(&hash);
                let n = COUNT[0].fetch_add(1, Ordering::Relaxed) + 1;
                if n.is_power_of_two() {
                    tracing::info!(target: LOG, hash = name, n, cached, "WINMAC_HAIR_ATOMIC64: programs with the GPU's own 64-bit image atomics");
                }
                (Ok(host), cached)
            }
            other => {
                keep(&other.err().unwrap_or_else(|| "its translation has locks all the same".into()));
                done
            }
        }
    }

    /// The console code of a container's program.
    fn code(container: &[u8]) -> Option<Vec<u8>> {
        use winmac_shader::{Container, FourCC, HwStage, native_programs};
        let c = Container::parse(container).ok()?;
        let part = c.part(FourCC::DXIL).or(c.part(FourCC::ACCC))?;
        let mut all = native_programs(part.data).ok()?.into_iter();
        all.find(|p| matches!(p.stage, HwStage::Vs | HwStage::Ps | HwStage::Ms | HwStage::Cs)).map(|p| p.code)
    }

    /// Metal made no texture of `args`: the usage to try it with once more,
    /// without [`ATOMIC`], if it had it. No texture is asked for atomics from
    /// then on (one that lacks them would be made again at every look).
    pub(crate) fn refused(args: &TextureArgs) -> Option<u64> {
        if args.usage & ATOMIC == 0 {
            return None;
        }
        if !REFUSED.swap(true, Ordering::Relaxed) {
            tracing::error!(
                format = args.format,
                width = args.width,
                height = args.height,
                usage = args.usage,
                "WINMAC_HAIR_ATOMIC64: Metal refuses a texture for atomics after it gave one: hair can be missing in this \
                 run; start without the switch"
            );
        }
        Some(args.usage & !ATOMIC)
    }

    /// The title's texture of DXGI format `dxgi` was made as `args` say; told
    /// at the first ones and at 16, 32, 64, ...
    pub(crate) fn texture_made(asked: Asked, args: &TextureArgs, dxgi: u32, placed: bool) {
        // Of two 32-bit numbers, for unordered access.
        if !(103..=105).contains(&args.format) || !asked.unordered || !on() {
            return;
        }
        let atomic = args.usage & ATOMIC != 0;
        let n = COUNT[if atomic { 2 } else { 3 }].fetch_add(1, Ordering::Relaxed) + 1;
        if n <= 8 || n.is_power_of_two() {
            tracing::info!(
                target: LOG,
                atomic,
                n,
                width = args.width,
                height = args.height,
                layers = args.layers,
                format = args.format,
                dxgi,
                usage = args.usage,
                placed,
                "WINMAC_HAIR_ATOMIC64: a texture of two 32-bit numbers the title's programs write"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S_ENDPGM: u32 = 0xBF81_0000;

    /// `image_atomic_<op> v[1..], v[3], v[4], s[8:15]`, 2D.
    fn atomic(op: u32, dmask: u32, glc: bool) -> [u32; 2] {
        [0xF000_0000 | op << 18 | u32::from(glc) << 13 | 1 << 12 | dmask << 8 | 1 << 3, 3 | 1 << 8 | (8 >> 2) << 16]
    }

    fn of(all: &[[u32; 2]]) -> Form {
        let words = all.iter().flatten().copied().chain([S_ENDPGM]);
        form(&words.flat_map(u32::to_le_bytes).collect::<Vec<_>>())
    }

    const SWAP: u32 = 0x0F;
    const CMPSWAP: u32 = 0x10;
    const ADD: u32 = 0x11;
    const UMIN: u32 = 0x15;
    const UMAX: u32 = 0x17;

    #[test]
    fn minima_and_maxima_nobody_reads_are_the_gpus_own() {
        assert_eq!(of(&[]), Form::Without);
        assert_eq!(of(&[atomic(UMAX, 3, false)]), Form::Own);
        assert_eq!(of(&[atomic(UMIN, 3, false), atomic(UMAX, 3, false)]), Form::Own);
        // 32-bit ones never had locks, whatever they do.
        assert_eq!(of(&[atomic(ADD, 1, true), atomic(SWAP, 1, true), atomic(CMPSWAP, 3, true)]), Form::Without);
        assert_eq!(of(&[atomic(ADD, 1, true), atomic(UMAX, 3, false)]), Form::Own);
    }

    #[test]
    fn a_read_old_value_or_another_operation_keeps_the_locks() {
        assert_eq!(of(&[atomic(UMAX, 3, true)]), Form::Locks);
        assert_eq!(of(&[atomic(UMAX, 3, false), atomic(UMAX, 3, true)]), Form::Locks);
        for op in [SWAP, ADD] {
            assert_eq!(of(&[atomic(op, 3, false)]), Form::Locks);
        }
        assert_eq!(of(&[atomic(CMPSWAP, 15, false)]), Form::Locks);
        // Code that does not decode.
        assert_eq!(form(&[1, 2, 3]), Form::Locks);
    }

    #[test]
    fn only_the_locks_go() {
        let all = Options {
            atomic_locks: true,
            atomic_lock_rounds: true,
            atomic_umax: true,
            atomic_lock_helpers: true,
            atomic_lock_keys: true,
            narrow_waves: true,
            m5_exact: true,
            ..Options::default()
        };
        let own = own_options(all);
        assert_eq!(own, Options { narrow_waves: true, m5_exact: true, ..Options::default() });
        assert_eq!(own_options(own), own);
    }

    #[test]
    fn only_flat_single_sample_textures_the_title_writes_can_be_asked() {
        let asked = |unordered, flat, samples| Asked { unordered, flat, samples }.fits();
        assert!(asked(true, true, 0) && asked(true, true, 1));
        assert!(!asked(false, true, 1) && !asked(true, false, 1) && !asked(true, true, 4));
    }

    #[test]
    fn a_texture_that_takes_no_atomics_is_never_asked_for_them() {
        assert_eq!(kept(0x37, RG32_UINT, true, 1), 0x37);
        assert_eq!(kept(0x37, RG32_UINT, true, 0), 0x37);
        assert_eq!(kept(0x37, RG32_UINT, false, 1), 0x17);
        assert_eq!(kept(0x37, RG32_UINT, true, 4), 0x17);
        // RG32Sint, RG32Float, R32Uint, RGBA16Float.
        for f in [104, 105, 53, 115, 0] {
            assert_eq!(kept(0x37, f, true, 1), 0x17);
        }
        assert_eq!(kept(0x17, RG32_UINT, true, 1), 0x17);
    }

    #[test]
    fn nothing_is_asked_without_the_switch() {
        if on() {
            println!("SKIPPED: WINMAC_HAIR_ATOMIC64 is on");
            return;
        }
        let asked = Asked { unordered: true, flat: true, samples: 1 };
        assert_eq!(usage(asked, RG32_UINT), 0);
        assert!(!chosen(asked, 15));
    }

    /// A console container (an `ACCC` part) of a wave32 compute program of groups of 32 whose thread `x` of its group does
    /// `op` with `[1, 2]` at texel `(x, 0)` of the 2D UAV at entry 0 of the table at user data 4 (root parameter 0).
    #[cfg(windows)]
    fn container(op: u32, glc: bool) -> Vec<u8> {
        let mut words = vec![
            0xBE86_0304, // s_mov_b32 s6, s4: the table's address
            0xBE87_0380, // s_mov_b32 s7, 0
            0xF40C_0203,
            0xFA00_0000, // s_load_dwordx8 s[8:15], s[6:7], 0
            0x7E02_0281, // v_mov_b32 v1, 1
            0x7E04_0282, // v_mov_b32 v2, 2
            0x7E06_0300, // v_mov_b32 v3, v0
            0x7E08_0280, // v_mov_b32 v4, 0
        ];
        words.extend(atomic(op, 3, glc));
        if glc {
            // s_waitcnt vmcnt(0); what was there goes to the row below.
            words.extend([0xBF8C_3F70, 0x7E08_0281]);
            words.extend(atomic(op, 3, false));
        }
        words.push(S_ENDPGM);
        let le = |w: &[u32]| w.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        let code = le(&words);
        // Wave32, 32 x 1 x 1 threads, 16 VGPRs; five user SGPRs, then the group id in x (RSRC2 bit 7).
        let packet = le(&[0, 0, 0, 32 | 1 << 16, 1 | (1 << 4) << 16, 1, 5 << 1 | 1 << 7]);
        let mut uav = [0u8; 32];
        uav[0] = 0x41;
        uav[4..6].copy_from_slice(&[3, 3]);
        uav[16] = 4;
        uav[20..23].copy_from_slice(&[8, 4, 0]);
        uav[24..28].copy_from_slice(&u32::MAX.to_le_bytes());
        let mut hash = [0u8; 32];
        hash[0] = 0x43;
        let mut meta = le(&[0x403, 0, words.len() as u32, 0, 0]);
        meta.extend_from_slice(&[0x40, 4, 1, 0]);
        meta.extend_from_slice(&uav);
        meta.extend_from_slice(&hash);
        let len = meta.len() as u32 - 0x14;
        meta[4..8].copy_from_slice(&len.to_le_bytes());
        let blobs: [(u32, &[u8]); 4] = [(0, &packet), (1, &[0; 0x14]), (6, &code), (7, &meta)];
        let mut part = vec![0u8; 0x10 + 16 * blobs.len()];
        for (i, (kind, blob)) in blobs.iter().enumerate() {
            let at = part.len().next_multiple_of(16);
            part.resize(at, 0);
            part[0x10 + 16 * i..][..16].copy_from_slice(&le(&[*kind, at as u32, blob.len() as u32, 0]));
            part.extend_from_slice(blob);
        }
        let header = le(&[u32::from_le_bytes(*b"FSPX"), 1, 4, part.len() as u32]);
        part[..16].copy_from_slice(&header);
        let mut out = b"DXBC".to_vec();
        out.extend([0; 16]);
        out.extend(le(&[1, 0x20 + 4 + 8 + part.len() as u32, 1, 0x24]));
        out.extend(winmac_shader::FourCC::ACCC.0);
        out.extend((part.len() as u32).to_le_bytes());
        out.extend(part);
        out
    }

    /// Runs with `WINMAC_HAIR_ATOMIC64=1`, `WINMAC_GPU=metal`, `WINMAC_METAL_GPU_FAMILY=1010` and the bridge.
    #[cfg(windows)]
    #[test]
    fn a_program_with_locks_is_translated_once_more_without_them() {
        let locks = Options { atomic_locks: true, ..crate::shader_cache::runtime_options() };
        let with = |c: &[u8]| crate::shader_cache::host_shader_with(c, locks);
        let maxima = container(UMAX, false);
        let done = with(&maxima);
        let old = done.0.as_ref().expect("a translation with locks").clone();
        assert!(old.view_marks, "no locks in it");
        if !on() {
            // As ever: the translation goes through untouched.
            let (same, _) = translation(&maxima, Some(locks), done);
            assert!(same.unwrap().dxil == old.dxil);
            println!("SKIPPED the rest: WINMAC_HAIR_ATOMIC64 is off");
            return;
        }
        let (new, _) = translation(&maxima, Some(locks), done);
        let new = new.expect("a translation without locks");
        assert!(new.view_marks, "its root signature would change");
        assert_ne!(new.dxil, old.dxil, "still the one with locks");
        assert!(new.dxil.len() < old.dxil.len());
        let direct = crate::shader_cache::host_shader_with(&maxima, own_options(locks)).0.unwrap();
        assert_eq!(new.dxil, direct.dxil);
        let hash = |c: &[u8]| *blake3::hash(c).as_bytes();
        assert!(is_own(&hash(&maxima)) && !keeps_locks(&hash(&maxima)));

        let reads = container(UMAX, true);
        let done = with(&reads);
        let old = done.0.as_ref().expect("a translation with locks").clone();
        let (kept, _) = translation(&reads, Some(locks), done);
        assert_eq!(kept.unwrap().dxil, old.dxil, "one that reads the old value keeps its locks");
        assert!(keeps_locks(&hash(&reads)) && !is_own(&hash(&reads)));
        println!("with locks {} bytes, without {} bytes; one that reads the old value keeps them", old.dxil.len(), new.dxil.len());
    }

    #[test]
    fn the_switch_needs_the_gpu_family_and_the_locks() {
        assert_eq!(wanted(None, Some("1010"), true), Ok(false));
        assert_eq!(wanted(Some("0"), Some("1010"), true), Ok(false));
        assert_eq!(wanted(Some("1"), Some("1010"), true), Ok(true));
        assert_eq!(wanted(Some("1"), Some("1009"), true), Ok(true));
        assert!(wanted(Some("1"), Some("1008"), true).is_err());
        assert!(wanted(Some("1"), None, true).is_err());
        assert!(wanted(Some("1"), Some("1010"), false).is_err());
    }
}
