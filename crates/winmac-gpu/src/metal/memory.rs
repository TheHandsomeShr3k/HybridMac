//! mac: title memory as Metal buffers, with no copy (`WINMAC_GPU=metal`).
//!
//! Each committed range of GPU-visible title memory is wrapped once as a
//! shared, untracked Metal buffer over the same pages
//! (`newBufferWithBytesNoCopy`), and stays resident. Metal refuses a wrap
//! over pages that are not committed (Wine maps them with no access), so a
//! wrap covers one commit: the title's `XMemVirtualAlloc` commits, our own
//! allocations the GPU reads, and mapped physical-page views. A wrap goes
//! before its memory is released or unmapped.
//!
//! The GPU address of title address `va` is its wrap's GPU address plus its
//! offset there ([`translate`]); a range that runs past its wrap's end has
//! no single GPU address, and is counted ([`crossings`]). Shaders that read
//! memory at addresses they compute find its wrap through the page table
//! (`super::pages`), which wraps enter as they come and go.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock, Weak};

use super::Handle;

/// One wrapped range.
#[derive(Debug)]
pub(crate) struct Wrap {
    pub(crate) len: usize,
    pub(crate) handle: Handle,
    /// Byte offset of this wrap's start within `handle` (0 for standalone
    /// wraps, non-zero for mapped views backed by a physical-section buffer).
    pub(crate) base_offset: usize,
    pub(crate) gpu: u64,
    /// Its id in the page tables (none: they had no room).
    pub(crate) id: Option<u32>,
    /// Unique wrap instance id (used by `descriptor::metal::USES` and `TYPED`
    /// so unmapping one mapped view of a shared section invalidates only that
    /// view's heap slots and typed views).
    pub(crate) wrap_id: u64,
    /// True if this wrap owns `handle` and must bury it on unwrap; false for
    /// views/virtual spans sharing a `PhysicalHeap` backing buffer.
    pub(crate) owned: bool,
    /// True once `translate` or `span` handed out this wrap to GPU work.
    pub(crate) touched: AtomicBool,
    /// mac (`WINMAC_METAL_LAZY_RESIDENCY`): true while this wrap's buffer
    /// is not resident: a step of a large commit that nothing has used yet.
    pub(crate) lazy: AtomicBool,
    /// mac (`WINMAC_METAL_LAZY_MAT=1` / `WINMAC_METAL_ALIAS_MACH_VM=1`):
    /// on-demand `MTLBuffer` slot for a 32 MiB `LAZY_STEP` or lazy Mach-VM
    /// physical-section slice whose `newBufferWithBytesNoCopy:` call is
    /// deferred until first GPU lookup or page-table exposure.
    pub(crate) backing: Option<Arc<LazyBacking>>,
    /// One-shot flag avoiding repeated `ALIAS_POOL_CENSUS` locks on hot `find()`.
    pub(crate) census_gpu_noted: AtomicBool,
}

static NEXT_MACH_VM_ID: AtomicU64 = AtomicU64::new(1);

struct MachVmSlices {
    retired: bool,
    slots: Vec<Option<super::Wrapped>>,
}

/// Single-VM-object anonymous backing for `WINMAC_METAL_ALIAS_MACH_VM=1`.
///
/// Materializes `slice_bytes`-sized resident `MTLBuffer` slices on demand via
/// `newBufferWithBytesNoCopy:`. Every handle backed by this section holds an
/// `Arc<MachVmSection>` in [`MACH_VM_HANDLES`] and is removed ONLY after
/// `m.release(handle)` returns in `reap_grave`, guaranteeing `VirtualFree`
/// cannot run while the GPU or a pinned command list references the memory.
pub struct MachVmSection {
    id: u64,
    base: usize,
    len: usize,
    slice_bytes: usize,
    inner: Mutex<MachVmSlices>,
    #[cfg(test)]
    on_drop: Mutex<Option<Arc<AtomicBool>>>,
}

impl std::fmt::Debug for MachVmSection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MachVmSection")
            .field("id", &self.id)
            .field("base", &format_args!("{:#x}", self.base))
            .field("len", &self.len)
            .field("slice_bytes", &self.slice_bytes)
            .finish()
    }
}

impl MachVmSection {
    pub(crate) fn new(base: usize, len: usize, slice_bytes: usize) -> Self {
        let count = len.div_ceil(slice_bytes);
        Self {
            id: NEXT_MACH_VM_ID.fetch_add(1, Ordering::Relaxed),
            base,
            len,
            slice_bytes,
            inner: Mutex::new(MachVmSlices {
                retired: false,
                slots: vec![None; count],
            }),
            #[cfg(test)]
            on_drop: Mutex::new(None),
        }
    }

    #[inline]
    pub(crate) fn id(&self) -> u64 {
        self.id
    }

    #[inline]
    pub(crate) fn base(&self) -> usize {
        self.base
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub(crate) fn slice_bytes(&self) -> usize {
        self.slice_bytes
    }

    #[cfg(test)]
    pub(crate) fn set_on_drop_for_test(&self, flag: Arc<AtomicBool>) {
        *self.on_drop.lock().unwrap_or_else(|e| e.into_inner()) = Some(flag);
    }

    /// Returns the resident `MTLBuffer` backing slice `idx`, wrapping it on
    /// demand on first GPU touch and binding `Arc<MachVmSection>` to the new
    /// handle in [`MACH_VM_HANDLES`] before releasing the lock.
    pub(crate) fn materialize_slice(self: &Arc<Self>, idx: usize) -> Option<super::Wrapped> {
        let (made, created) = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if idx >= inner.slots.len() {
                return None;
            }
            if let Some(w) = inner.slots[idx] {
                return Some(w);
            }
            if inner.retired {
                return None;
            }
            let off = idx * self.slice_bytes;
            let slice_len = self.slice_bytes.min(self.len - off);
            let m = super::metal()?;
            let w = wrap_writable(m, self.base + off, slice_len, false)?;
            register_mach_vm_handles(w.handle, vec![self.clone()]);
            inner.slots[idx] = Some(w);
            (w, true)
        };
        if created {
            alias_pool_census_note_slice_wrap(self.id);
        }
        Some(made)
    }

    /// Retires this section on `MetalPhysicalHeap::drop`: prevents future
    /// slice materializations and buries every materialized slice handle.
    /// `MACH_VM_HANDLES` keeps `self.base` alive until `m.release(handle)` runs.
    pub(crate) fn retire(&self) {
        let to_bury: Vec<Handle> = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.retired = true;
            inner.slots.iter_mut().filter_map(|s| s.take().map(|w| w.handle)).collect()
        };
        for h in to_bury {
            bury(h);
        }
    }
}

impl Drop for MachVmSection {
    fn drop(&mut self) {
        self.retire();
        #[cfg(test)]
        if let Some(flag) = self.on_drop.get_mut().unwrap_or_else(|e| e.into_inner()).take() {
            flag.store(true, Ordering::Release);
        }
        // SAFETY: final `Arc` dropped — `MetalPhysicalHeap` is gone and every
        // materialized slice/cross-slice/span handle has been released via
        // `m.release(handle)`.
        unsafe {
            windows_sys::Win32::System::Memory::VirtualFree(
                self.base as *mut _,
                0,
                windows_sys::Win32::System::Memory::MEM_RELEASE,
            );
        }
    }
}

/// Live `MTLBuffer` handles referencing one or more `MachVmSection`s.
/// Entries are removed ONLY immediately after `m.release(handle)` completes.
static MACH_VM_HANDLES: Mutex<Option<std::collections::HashMap<Handle, Vec<Arc<MachVmSection>>>>> =
    Mutex::new(None);

fn register_mach_vm_handles(handle: Handle, sections: Vec<Arc<MachVmSection>>) {
    if handle == 0 || sections.is_empty() {
        return;
    }
    let mut map = MACH_VM_HANDLES.lock().unwrap_or_else(|e| e.into_inner());
    map.get_or_insert_with(Default::default).insert(handle, sections);
}

fn release_mach_vm_handles(handle: Handle) {
    if handle == 0 {
        return;
    }
    let dropped = {
        let mut map = MACH_VM_HANDLES.lock().unwrap_or_else(|e| e.into_inner());
        map.as_mut().and_then(|m| m.remove(&handle))
    };
    drop(dropped);
}

#[cfg(test)]
pub(crate) fn is_mach_vm_handle_held_for_test(handle: Handle) -> bool {
    let map = MACH_VM_HANDLES.lock().unwrap_or_else(|e| e.into_inner());
    map.as_ref().is_some_and(|m| m.contains_key(&handle))
}

#[cfg(test)]
pub(crate) fn grave_frames_for_test() -> u64 {
    GRAVE_FRAMES
}

#[derive(Debug)]
enum LazyKind {
    Step {
        va: usize,
        from_cold_reap: bool,
    },
    MachVmSingleSlice {
        section: Arc<MachVmSection>,
        slice_idx: usize,
        slice_off: usize,
    },
    MachVmCrossSlice {
        section: Arc<MachVmSection>,
        base_offset: usize,
    },
}

/// Shared on-demand `MTLBuffer` slot for a 32 MiB `LAZY_STEP` (`WINMAC_METAL_LAZY_MAT=1`)
/// or a lazy Mach-VM physical-section view (`WINMAC_METAL_ALIAS_MACH_VM=1`).
///
/// Pure leaf synchronization (`OnceLock` + `AtomicBool`s): never acquires
/// `BUILDING`, `WRAPS`, `SPANS`, or `pages::OWNERS`.
#[derive(Debug)]
pub(crate) struct LazyBacking {
    kind: LazyKind,
    len: usize,
    whole: OnceLock<Option<super::Wrapped>>,
    whole_resident: AtomicBool,
    pair_published: AtomicBool,
}

impl LazyBacking {
    pub(crate) fn new(va: usize, len: usize) -> Self {
        Self {
            kind: LazyKind::Step { va, from_cold_reap: false },
            len,
            whole: OnceLock::new(),
            whole_resident: AtomicBool::new(false),
            pair_published: AtomicBool::new(false),
        }
    }

    pub(crate) fn new_cold_reaped(va: usize, len: usize) -> Self {
        Self {
            kind: LazyKind::Step { va, from_cold_reap: true },
            len,
            whole: OnceLock::new(),
            whole_resident: AtomicBool::new(false),
            pair_published: AtomicBool::new(false),
        }
    }

    pub(crate) fn new_mach_vm_single_slice(
        section: Arc<MachVmSection>,
        slice_idx: usize,
        slice_off: usize,
        len: usize,
    ) -> Self {
        Self {
            kind: LazyKind::MachVmSingleSlice { section, slice_idx, slice_off },
            len,
            whole: OnceLock::new(),
            whole_resident: AtomicBool::new(false),
            pair_published: AtomicBool::new(false),
        }
    }

    pub(crate) fn new_mach_vm_cross_slice(
        section: Arc<MachVmSection>,
        base_offset: usize,
        len: usize,
    ) -> Self {
        Self {
            kind: LazyKind::MachVmCrossSlice { section, base_offset },
            len,
            whole: OnceLock::new(),
            whole_resident: AtomicBool::new(false),
            pair_published: AtomicBool::new(false),
        }
    }

    #[inline]
    pub(crate) fn is_lazy_step(&self) -> bool {
        matches!(self.kind, LazyKind::Step { .. })
    }

    #[cfg(test)]
    #[inline]
    fn is_from_cold_reap(&self) -> bool {
        matches!(self.kind, LazyKind::Step { from_cold_reap: true, .. })
    }

    /// Returns `(section, slice_idx, slice_off, is_single_slice)` for Mach-VM
    /// backings without triggering materialization.
    #[inline]
    fn mach_vm_info(&self) -> Option<(&Arc<MachVmSection>, usize, usize, bool)> {
        match &self.kind {
            LazyKind::MachVmSingleSlice { section, slice_idx, slice_off } => {
                Some((section, *slice_idx, *slice_off, true))
            }
            LazyKind::MachVmCrossSlice { section, base_offset } => {
                let sb = section.slice_bytes();
                Some((section, *base_offset / sb, *base_offset % sb, false))
            }
            LazyKind::Step { .. } => None,
        }
    }

    #[inline]
    fn mach_vm_offset(&self) -> Option<(&Arc<MachVmSection>, usize)> {
        match &self.kind {
            LazyKind::MachVmSingleSlice { section, slice_idx, slice_off } => {
                Some((section, *slice_idx * section.slice_bytes() + *slice_off))
            }
            LazyKind::MachVmCrossSlice { section, base_offset } => Some((section, *base_offset)),
            LazyKind::Step { .. } => None,
        }
    }

    #[inline]
    pub(crate) fn peek(&self) -> Option<super::Wrapped> {
        self.whole.get().copied().flatten()
    }

    #[inline]
    pub(crate) fn is_resident(&self) -> bool {
        self.whole_resident.load(Ordering::Acquire)
    }

    #[inline]
    pub(crate) fn mark_pair_published(&self) -> bool {
        !self.pair_published.swap(true, Ordering::AcqRel)
    }

    fn ensure_whole_resident(&self, handle: Handle) {
        if self.whole_resident.load(Ordering::Acquire) {
            return;
        }
        // Resident first, then flip `whole_resident`: any racing thread that
        // observes `whole_resident == false` also calls `make_resident` and
        // returns only once the buffer is in the residency set.
        if let Some(m) = super::metal() {
            m.make_resident(handle);
        }
        if !self.whole_resident.swap(true, Ordering::AcqRel) {
            LAZY[1].fetch_add(1, Ordering::Relaxed);
            LAZY[2].fetch_add(self.len as u64, Ordering::Relaxed);
        }
    }

    /// Pre-materializes the 32 MiB step as an unresident `MTLBuffer`
    /// (`wrap_deferred`, `ok == 2`) right before `alias::alias_region` calls
    /// `mach_vm_remap` over sub-pages inside `[va, va + len)`.
    fn materialize_deferred_pre_remap(&self) -> Option<super::Wrapped> {
        let LazyKind::Step { va, from_cold_reap } = self.kind else {
            return None;
        };
        *self.whole.get_or_init(|| {
            let m = super::metal()?;
            let made = wrap_writable(m, va, self.len, true)?;
            if from_cold_reap {
                COLD_REAP_STATS[3].fetch_add(1, Ordering::Relaxed);
            }
            Some(made)
        })
    }

    /// Materializes the backing via `wrap_writable` and ensures it is resident
    /// in the Metal residency set.
    pub(crate) fn materialize_whole_resident(&self) -> Option<super::Wrapped> {
        match &self.kind {
            LazyKind::Step { va, from_cold_reap } => {
                let va = *va;
                let from_cold_reap = *from_cold_reap;
                let wrapped = *self.whole.get_or_init(|| {
                    let m = super::metal()?;
                    let made = wrap_writable(m, va, self.len, false)?;
                    m.make_resident(made.handle);
                    if !self.whole_resident.swap(true, Ordering::AcqRel) {
                        LAZY[1].fetch_add(1, Ordering::Relaxed);
                        LAZY[2].fetch_add(self.len as u64, Ordering::Relaxed);
                    }
                    if from_cold_reap {
                        let rewrapped = COLD_REAP_STATS[3].fetch_add(1, Ordering::Relaxed) + 1;
                        if rewrapped == 1 || rewrapped % 16 == 0 {
                            tracing::info!(
                                rewrapped,
                                va = format_args!("{va:#x}"),
                                len_mib = self.len >> 20,
                                "WINMAC_WRAP_COLD_REAP: re-wrapped previously reaped cold step on demand"
                            );
                        }
                    }
                    Some(made)
                });
                let w = wrapped?;
                self.ensure_whole_resident(w.handle);
                Some(w)
            }
            LazyKind::MachVmSingleSlice { section, slice_idx, slice_off } => {
                let wrapped = *self.whole.get_or_init(|| {
                    let slice_w = section.materialize_slice(*slice_idx)?;
                    let mv_off = *slice_idx * section.slice_bytes() + *slice_off;
                    alias_pool_census_note_gpu_mach_vm(section.id(), mv_off, self.len);
                    Some(super::Wrapped {
                        handle: slice_w.handle,
                        gpu: slice_w.gpu + *slice_off as u64,
                    })
                });
                let w = wrapped?;
                self.whole_resident.store(true, Ordering::Release);
                Some(w)
            }
            LazyKind::MachVmCrossSlice { section, base_offset } => {
                let wrapped = *self.whole.get_or_init(|| {
                    let m = super::metal()?;
                    let made = wrap_writable(m, section.base() + *base_offset, self.len, false)?;
                    register_mach_vm_handles(made.handle, vec![section.clone()]);
                    alias_pool_census_note_slice_wrap(section.id());
                    alias_pool_census_note_gpu_mach_vm(section.id(), *base_offset, self.len);
                    Some(made)
                });
                let w = wrapped?;
                self.whole_resident.store(true, Ordering::Release);
                Some(w)
            }
        }
    }

    #[cfg(test)]
    fn new_synthetic_for_test(va: usize, len: usize, resolved: Option<super::Wrapped>, resident: bool) -> Self {
        let whole = OnceLock::new();
        if let Some(w) = resolved {
            let _ = whole.set(Some(w));
        }
        Self {
            kind: LazyKind::Step { va, from_cold_reap: false },
            len,
            whole,
            whole_resident: AtomicBool::new(resident),
            pair_published: AtomicBool::new(false),
        }
    }
}

/// `WINMAC_METAL_LAZY_MAT=1` (default OFF): defers `[device newBufferWithBytesNoCopy:]`
/// on 32 MiB `LAZY_STEP` commits until first GPU lookup or page-table exposure,
/// avoiding ~5.0 GiB of wired `IOGPU` `device.currentAllocatedSize` charge on
/// unused title/pager steps.
pub(crate) fn lazy_mat_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_METAL_LAZY_MAT");
        if on {
            tracing::info!(
                "WINMAC_METAL_LAZY_MAT=1: large title-commit LazySteps defer MTLBuffer creation until first GPU touch"
            );
        }
        on
    })
}

/// First presented frame at which `WINMAC_WRAP_COLD_REAP=1` may begin reaping untouched
/// post-boot cold 32 MiB `LAZY_STEP` buffers (strictly after boot/streaming `xmem` remaps).
const COLD_REAP_START_FRAME: u64 = 1500;
/// Hard upper frame bound for boot cold-step reaping (auto-stops earlier once
/// [`COLD_REAP_MAX_EMPTY_STREAK`] consecutive sweeps reap 0 steps, guaranteeing
/// `0` locks / `0.00 ms` overhead during driving while keeping 100% of the ~4.35 GiB VRAM win).
/// v5.0 (#78): widened `2400 -> 3600` so slow cold boots (late 3D entry) still reap the full window.
const COLD_REAP_END_FRAME: u64 = 3600;
const COLD_REAP_CADENCE_FRAMES: u64 = 30;
const COLD_REAP_BATCH_MAX: usize = 8;
/// v5.0 (#78): `2 -> 10` consecutive empty sweeps (300 frames) before the one-way auto-stop, so a
/// short streaming lull right after 3D entry can no longer latch `done` before the cold steps appear.
const COLD_REAP_MAX_EMPTY_STREAK: u64 = 10;

/// `WINMAC_WRAP_COLD_REAP=1` (default OFF): post-boot (`frame >= 1500`) cold-step `MTLBuffer`
/// reaping for untouched (`!touched`), non-resident (`lazy`), non-page-table-exposed,
/// non-`xmem`-aliased 32 MiB `LAZY_STEP` wraps verified as a single contiguous Mach VM object
/// (`Call::Wrap ok == 3`), transitioning each to `LazyBacking` for seamless on-demand re-wrap.
pub(crate) fn cold_reap_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_WRAP_COLD_REAP");
        if on {
            tracing::info!(
                start_frame = COLD_REAP_START_FRAME,
                end_frame = COLD_REAP_END_FRAME,
                cadence = COLD_REAP_CADENCE_FRAMES,
                batch_max = COLD_REAP_BATCH_MAX,
                max_empty_streak = COLD_REAP_MAX_EMPTY_STREAK,
                "WINMAC_WRAP_COLD_REAP=1: boot-bounded cold 32 MiB wrap-step reaping enabled (single-VM-object verified)"
            );
        }
        on
    })
}

/// `[reaped_steps, reaped_bytes, probe_rejected, rewrapped_on_demand]` telemetry.
static COLD_REAP_STATS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// One-way auto-stop latch once boot reaping has drained all cold steps (or reached [`COLD_REAP_END_FRAME`]).
static COLD_REAP_DONE: AtomicBool = AtomicBool::new(false);
/// Consecutive sweeps in `[COLD_REAP_START_FRAME, COLD_REAP_END_FRAME)` that reaped 0 steps.
static COLD_REAP_EMPTY_STREAK: AtomicU64 = AtomicU64::new(0);

/// Whether the sweep is over at this frame, or never runs: it counts in frames, so the frame clock
/// keeps the title's rate until then (`crate::frame::pace`).
pub(crate) fn swept_after_start(frame: u64) -> bool {
    !cold_reap_on() || COLD_REAP_DONE.load(Ordering::Acquire) || frame >= COLD_REAP_END_FRAME
}

#[inline]
fn should_run_cold_reap(frame: u64, done: bool) -> bool {
    !done
        && frame >= COLD_REAP_START_FRAME
        && frame < COLD_REAP_END_FRAME
        && frame.is_multiple_of(COLD_REAP_CADENCE_FRAMES)
}

fn finish_cold_reap_sweep(batch_steps: usize, frame: u64, empty_streak: &AtomicU64, done: &AtomicBool) -> bool {
    let at_end = frame.saturating_add(COLD_REAP_CADENCE_FRAMES) >= COLD_REAP_END_FRAME;
    if batch_steps > 0 {
        empty_streak.store(0, Ordering::Relaxed);
        if at_end {
            done.store(true, Ordering::Release);
            return true;
        }
        return false;
    }
    let streak = empty_streak.fetch_add(1, Ordering::Relaxed) + 1;
    if streak >= COLD_REAP_MAX_EMPTY_STREAK || at_end {
        done.store(true, Ordering::Release);
        return true;
    }
    false
}

/// Owned lazy wrap handles made resident via [`resident_now`] (e.g. exposed in `pages::Table`
/// without going through `Wrap::used()`), never eligible for cold-step reaping.
static RESIDENT_BY_PAGES: Mutex<Option<std::collections::HashSet<Handle>>> = Mutex::new(None);

/// `wrap_id`s rejected by `wrap_probe_single_vm` (e.g. `xmem`-aliased / multi-VM-object steps)
/// so subsequent reap sweeps skip them in O(1) without re-probing.
static COLD_REAP_SKIPPED: Mutex<Option<std::collections::HashSet<u64>>> = Mutex::new(None);

impl Wrap {
    /// The GPU address of its first byte, if it has a buffer yet ([`Wrap::current_handle`]).
    fn current_gpu(&self) -> Option<u64> {
        match &self.backing {
            Some(b) => b.peek().map(|w| w.gpu),
            None => Some(self.gpu),
        }
        .filter(|&gpu| gpu != 0)
    }

    /// Returns the currently materialized `MTLBuffer` handle (if any) without
    /// triggering on-demand materialization.
    #[inline]
    fn current_handle(&self) -> Option<Handle> {
        if let Some(b) = &self.backing {
            b.peek().map(|w| w.handle).filter(|&h| h != 0)
        } else {
            (self.handle != 0).then_some(self.handle)
        }
    }

    #[inline]
    fn is_lazy_unresident(&self) -> bool {
        if let Some(b) = &self.backing {
            !b.is_resident()
        } else {
            self.lazy.load(Ordering::Acquire)
        }
    }

    #[inline]
    fn is_gpu_touched(&self) -> bool {
        self.touched.load(Ordering::Acquire) || self.backing.as_ref().is_some_and(|b| b.is_resident())
    }

    /// Marks this wrap touched by GPU work, materializes/makes-resident any
    /// deferred `LazyBacking`, and returns `(handle, gpu)`.
    fn used_resolved(&self) -> Option<(Handle, u64)> {
        if !self.touched.load(Ordering::Relaxed) {
            self.touched.store(true, Ordering::Release);
        }
        if let Some(b) = &self.backing {
            let w = b.materialize_whole_resident()?;
            if self.lazy.load(Ordering::Relaxed) {
                self.lazy.store(false, Ordering::Release);
            }
            if b.mark_pair_published()
                && let Some(id) = self.id
            {
                super::pages::publish_lazy_pair(id, w.gpu, self.len as u64);
            }
            return Some((w.handle, w.gpu));
        }
        self.used();
        Some((self.handle, self.gpu))
    }

    /// This wrap is handed to GPU work: it counts as touched, and a buffer
    /// that was left out of the residency set is resident when this
    /// returns.
    fn used(&self) {
        if !self.touched.load(Ordering::Relaxed) {
            self.touched.store(true, Ordering::Release);
        }
        if self.lazy.load(Ordering::Acquire) && !self.owned {
            // A view of a physical section made without residency
            // (`WINMAC_METAL_ALIAS_LAZY`): the section's buffer is
            // resident when this returns, whichever of its views came
            // first.
            section_pages_used(self.handle, self.gpu, self.len);
            resident_now(self.handle, 0);
            self.lazy.store(false, Ordering::Release);
        } else if self.lazy.load(Ordering::Acquire) {
            // Resident first, then no longer lazy: a second thread that
            // finds the flag still set makes the same call and is back
            // only when the buffer is resident too.
            if let Some(m) = super::metal() {
                m.make_resident(self.handle);
            }
            if self.lazy.swap(false, Ordering::AcqRel) {
                LAZY[1].fetch_add(1, Ordering::Relaxed);
                LAZY[2].fetch_add(self.len as u64, Ordering::Relaxed);
            }
        }
    }
}

/// mac: `WINMAC_METAL_LAZY_RESIDENCY=1` (off unless set): a commit of the
/// title's of [`LAZY_MIN`] bytes or more is wrapped as steps of [`LAZY_STEP`]
/// bytes, each a buffer of its own that is not resident until something
/// hands it to GPU work: a lookup here ([`Wrap::used`]) or a page of it
/// named in the page tables (`super::pages`), the only ways a shader
/// reaches title memory. A page the title committed and never wrote is not
/// wired then, so it does not exist. Late in the scripted scene 1.65 of the
/// 2.97 GiB of such commits had never been written
/// (`WINMAC_METAL_ZERO_SCAN`).
pub(crate) fn lazy_residency() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("WINMAC_METAL_LAZY_RESIDENCY").is_ok_and(|v| v != "0"))
}

/// mac (`WINMAC_METAL_ALIAS_LAZY`): the buffers of physical sections made
/// without residency (`crate::alias::MetalPhysicalHeap::new_lazy`), each
/// with `(bytes, resident, section_ordinal)`.
static LAZY_SECTIONS: RwLock<BTreeMap<Handle, (usize, bool, u64)>> = RwLock::new(BTreeMap::new());
static LAZY_SECTION_SEQ: AtomicU64 = AtomicU64::new(0);
static LAZY_SECTION_WARNED: AtomicBool = AtomicBool::new(false);

/// `handle` is the buffer of a physical section of `len` bytes made without
/// residency: a view of it is wrapped as not resident ([`wrap_slice`]).
pub(crate) fn section_lazy(handle: Handle, len: usize) {
    let ord = LAZY_SECTION_SEQ.fetch_add(1, Ordering::Relaxed);
    LAZY_SECTIONS.write().unwrap_or_else(|e| e.into_inner()).insert(handle, (len, false, ord));
}

/// The section whose buffer is `handle` is gone.
pub(crate) fn section_gone(handle: Handle) {
    if !LAZY_SECTIONS.read().unwrap_or_else(|e| e.into_inner()).is_empty() {
        LAZY_SECTIONS.write().unwrap_or_else(|e| e.into_inner()).remove(&handle);
    }
}

/// Whether `handle` is a section's buffer that is not resident yet.
fn section_waits(handle: Handle) -> bool {
    LAZY_SECTIONS.read().unwrap_or_else(|e| e.into_inner()).get(&handle).is_some_and(|s| !s.1)
}

/// A buffer left out of the residency set is handed to GPU work, or a page
/// of it is named in the page tables: resident when this returns. For a
/// section's buffer the bridge is asked once, not once for each of its
/// views; a second thread that finds it still waiting makes the same call
/// and is back only when the buffer is resident too.
///
/// `why`, counted for a section: 0 a lookup handed a view of it to GPU work,
/// 1 a page of it was named in the page tables.
fn alias_pool_census_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_ALIAS_POOL_CENSUS"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum CensusKey {
    Buffer(Handle),
    MachVm(u64),
}

#[derive(Clone, Default)]
struct CensusEntry {
    alloc_bytes: u64,
    mapped_max_end: u64,
    mapped_16m_bits: u64,
    mapped_1m_bits: [u64; 16],
    gpu_16m_bits: u64,
    gpu_1m_bits: [u64; 16],
    gpu_slice_wraps: u64,
    cpu_res_bytes_max: u64,
    cpu_16m_bits_max: u64,
    mach_vm: Option<Weak<MachVmSection>>,
}

impl CensusEntry {
    fn mark_1m(bits: &mut [u64; 16], start: u64, end: u64) {
        if end <= start {
            return;
        }
        let first = (start >> 20).min(1023) as usize;
        let last = (end.saturating_sub(1) >> 20).min(1023) as usize;
        for mb in first..=last {
            bits[mb >> 6] |= 1u64 << (mb & 63);
        }
    }

    fn mark_16m(bits: &mut u64, start: u64, end: u64) {
        if end <= start {
            return;
        }
        let first = (start >> 24).min(63) as u32;
        let last = (end.saturating_sub(1) >> 24).min(63) as u32;
        for s in first..=last {
            *bits |= 1u64 << s;
        }
    }

    fn count_1m(bits: &[u64; 16]) -> u32 {
        bits.iter().map(|w| w.count_ones()).sum()
    }
}

struct AliasPoolCensus {
    by_key: std::collections::HashMap<CensusKey, CensusEntry>,
    last_log: Option<std::time::Instant>,
}

static ALIAS_POOL_CENSUS: Mutex<Option<AliasPoolCensus>> = Mutex::new(None);

pub(crate) fn alias_pool_census_register_buffer(handle: Handle, alloc_bytes: usize) {
    if !alias_pool_census_on() || handle == 0 {
        return;
    }
    let mut guard = ALIAS_POOL_CENSUS.lock().unwrap_or_else(|e| e.into_inner());
    let st = guard.get_or_insert_with(|| AliasPoolCensus {
        by_key: std::collections::HashMap::new(),
        last_log: None,
    });
    let entry = st.by_key.entry(CensusKey::Buffer(handle)).or_default();
    entry.alloc_bytes = entry.alloc_bytes.max(alloc_bytes as u64);
}

pub(crate) fn alias_pool_census_register_mach_vm(section: &Arc<MachVmSection>) {
    if !alias_pool_census_on() {
        return;
    }
    let mut guard = ALIAS_POOL_CENSUS.lock().unwrap_or_else(|e| e.into_inner());
    let st = guard.get_or_insert_with(|| AliasPoolCensus {
        by_key: std::collections::HashMap::new(),
        last_log: None,
    });
    let entry = st.by_key.entry(CensusKey::MachVm(section.id())).or_default();
    entry.alloc_bytes = entry.alloc_bytes.max(section.len() as u64);
    entry.mach_vm = Some(Arc::downgrade(section));
}

fn alias_pool_census_note_mapped(key: CensusKey, base_offset: usize, len: usize) {
    if !alias_pool_census_on() || len == 0 {
        return;
    }
    let probe_list: Option<Vec<(CensusKey, CensusEntry)>> = {
        let mut guard = ALIAS_POOL_CENSUS.lock().unwrap_or_else(|e| e.into_inner());
        let st = guard.get_or_insert_with(|| AliasPoolCensus {
            by_key: std::collections::HashMap::new(),
            last_log: None,
        });
        let start = base_offset as u64;
        let end = start.saturating_add(len as u64);
        let entry = st.by_key.entry(key).or_default();
        entry.mapped_max_end = entry.mapped_max_end.max(end);
        CensusEntry::mark_16m(&mut entry.mapped_16m_bits, start, end);
        CensusEntry::mark_1m(&mut entry.mapped_1m_bits, start, end);
        let due = st.last_log.is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(5));
        if due {
            st.last_log = Some(std::time::Instant::now());
            let mut top: Vec<(CensusKey, CensusEntry)> =
                st.by_key.iter().map(|(&k, e)| (k, e.clone())).collect();
            top.sort_unstable_by(|a, b| {
                (b.1.alloc_bytes, b.1.mapped_max_end, b.1.mapped_16m_bits.count_ones()).cmp(&(
                    a.1.alloc_bytes,
                    a.1.mapped_max_end,
                    a.1.mapped_16m_bits.count_ones(),
                ))
            });
            top.truncate(5);
            Some(top)
        } else {
            None
        }
    };
    if let Some(top) = probe_list {
        alias_pool_census_log_top(top);
    }
}

fn alias_pool_census_note_gpu_buffer(handle: Handle, base_offset: usize, len: usize) {
    if !alias_pool_census_on() || handle == 0 || len == 0 {
        return;
    }
    let mut guard = ALIAS_POOL_CENSUS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(st) = guard.as_mut() else { return };
    let entry = st.by_key.entry(CensusKey::Buffer(handle)).or_default();
    let start = base_offset as u64;
    let end = start.saturating_add(len as u64);
    CensusEntry::mark_16m(&mut entry.gpu_16m_bits, start, end);
    CensusEntry::mark_1m(&mut entry.gpu_1m_bits, start, end);
}

fn alias_pool_census_note_gpu_mach_vm(section_id: u64, base_offset: usize, len: usize) {
    if !alias_pool_census_on() || len == 0 {
        return;
    }
    let mut guard = ALIAS_POOL_CENSUS.lock().unwrap_or_else(|e| e.into_inner());
    let Some(st) = guard.as_mut() else { return };
    let entry = st.by_key.entry(CensusKey::MachVm(section_id)).or_default();
    let start = base_offset as u64;
    let end = start.saturating_add(len as u64);
    CensusEntry::mark_16m(&mut entry.gpu_16m_bits, start, end);
    CensusEntry::mark_1m(&mut entry.gpu_1m_bits, start, end);
}

fn alias_pool_census_note_slice_wrap(section_id: u64) {
    if !alias_pool_census_on() {
        return;
    }
    let mut guard = ALIAS_POOL_CENSUS.lock().unwrap_or_else(|e| e.into_inner());
    let st = guard.get_or_insert_with(|| AliasPoolCensus {
        by_key: std::collections::HashMap::new(),
        last_log: None,
    });
    st.by_key.entry(CensusKey::MachVm(section_id)).or_default().gpu_slice_wraps += 1;
}

/// Runs read-only `mincore()` probes OUTSIDE `ALIAS_POOL_CENSUS` and every hot
/// lock, updates high-water marks, and logs the top 5 sections.
fn alias_pool_census_log_top(mut top: Vec<(CensusKey, CensusEntry)>) {
    let m = super::metal();
    for (_, entry) in &mut top {
        if let (Some(metal), Some(weak)) = (m, entry.mach_vm.as_ref())
            && let Some(sec) = weak.upgrade()
            && let Some((res_bytes, cpu_bits)) = metal.probe_mincore(sec.base() as *const u8, sec.len())
        {
            entry.cpu_res_bytes_max = entry.cpu_res_bytes_max.max(res_bytes);
            entry.cpu_16m_bits_max |= cpu_bits;
        }
    }
    {
        let mut guard = ALIAS_POOL_CENSUS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(st) = guard.as_mut() {
            for (k, snap) in &top {
                if let Some(e) = st.by_key.get_mut(k) {
                    e.cpu_res_bytes_max = e.cpu_res_bytes_max.max(snap.cpu_res_bytes_max);
                    e.cpu_16m_bits_max |= snap.cpu_16m_bits_max;
                }
            }
        }
    }
    for (k, e) in top {
        let (kind, raw) = match k {
            CensusKey::Buffer(h) => ("buffer", h),
            CensusKey::MachVm(id) => ("mach_vm", id),
        };
        tracing::info!(
            kind,
            id = format_args!("{raw:#x}"),
            alloc_mib = e.alloc_bytes >> 20,
            mapped_mib = CensusEntry::count_1m(&e.mapped_1m_bits),
            mapped_hi_mib = e.mapped_max_end >> 20,
            mapped_16m = e.mapped_16m_bits.count_ones(),
            gpu_mib = CensusEntry::count_1m(&e.gpu_1m_bits),
            gpu_16m = e.gpu_16m_bits.count_ones(),
            gpu_slice_wraps = e.gpu_slice_wraps,
            cpu_res_mib = e.cpu_res_bytes_max >> 20,
            cpu_16m = e.cpu_16m_bits_max.count_ones(),
            slices_total = e.alloc_bytes.max(e.mapped_max_end).div_ceil(16 << 20),
            "alias pool census"
        );
    }
}

pub(crate) fn resident_now(handle: Handle, why: usize) {
    if handle != 0 {
        let mut seen = RESIDENT_BY_PAGES.lock().unwrap_or_else(|e| e.into_inner());
        seen.get_or_insert_with(std::collections::HashSet::new).insert(handle);
    }
    let known = LAZY_SECTIONS.read().unwrap_or_else(|e| e.into_inner()).get(&handle).map(|s| s.1);
    if known == Some(true) {
        return;
    }
    if let Some(m) = super::metal() {
        m.make_resident(handle);
    }
    if known == Some(false)
        && let Some(s) = LAZY_SECTIONS.write().unwrap_or_else(|e| e.into_inner()).get_mut(&handle)
        && !s.1
    {
        s.1 = true;
        let (sec_len, sec_ord) = (s.0, s.2);
        SECTION_WHY[why.min(1)].fetch_add(1, Ordering::Relaxed);
        if sec_ord >= 1 && !LAZY_SECTION_WARNED.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                section = sec_ord + 1,
                handle = format_args!("{handle:#x}"),
                mib = sec_len >> 20,
                why,
                "WINMAC_METAL_ALIAS_LAZY: section #2/#3 became resident"
            );
        }
    }
}

/// The 64 KiB pages of sections made without residency that a view handed
/// to GPU work or named in the page tables has shown (by GPU address): what
/// sections of one page each would have had resident.
static SECTION_PAGES: Mutex<std::collections::BTreeSet<u64>> = Mutex::new(std::collections::BTreeSet::new());

/// A view of `len` bytes at GPU address `gpu` of the section whose buffer is
/// `handle` is used for the first time: its pages are counted.
pub(crate) fn section_pages_used(handle: Handle, gpu: u64, len: usize) {
    if !LAZY_SECTIONS.read().unwrap_or_else(|e| e.into_inner()).contains_key(&handle) {
        return;
    }
    let mut pages = SECTION_PAGES.lock().unwrap_or_else(|e| e.into_inner());
    for page in (gpu >> 16)..(gpu + len as u64).div_ceil(1 << 16) {
        pages.insert(page);
    }
}

/// Sections made resident by a lookup and by a page named ([`resident_now`]).
static SECTION_WHY: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// For the alias pool's line: the sections made resident by a lookup and
/// by a page named in the page tables; then, of the views mapped now onto
/// sections made without residency, their bytes and the bytes of those a
/// lookup has handed to GPU work; then the bytes of the distinct pages used
/// ([`SECTION_PAGES`]).
pub(crate) fn lazy_section_use() -> [u64; 5] {
    let sections = LAZY_SECTIONS.read().unwrap_or_else(|e| e.into_inner());
    let map = WRAPS.read().unwrap_or_else(|e| e.into_inner());
    let (mut mapped, mut touched) = (0u64, 0u64);
    for w in map.values().filter(|w| !w.owned && sections.contains_key(&w.handle)) {
        mapped += w.len as u64;
        if w.touched.load(Ordering::Relaxed) {
            touched += w.len as u64;
        }
    }
    let pages = SECTION_PAGES.lock().unwrap_or_else(|e| e.into_inner()).len() as u64;
    [SECTION_WHY[0].load(Ordering::Relaxed), SECTION_WHY[1].load(Ordering::Relaxed), mapped, touched, pages << 16]
}

/// (sections made without residency now, their bytes, those made resident
/// since, their bytes), for the alias pool's line (`super::poolheap`).
pub(crate) fn lazy_sections() -> [u64; 4] {
    let map = LAZY_SECTIONS.read().unwrap_or_else(|e| e.into_inner());
    let mut n = [0u64; 4];
    for &(len, resident, _) in map.values() {
        n[0] += 1;
        n[1] += len as u64;
        if resident {
            n[2] += 1;
            n[3] += len as u64;
        }
    }
    n
}

const LAZY_STEP: usize = 32 << 20;
const LAZY_MIN: usize = 64 << 20;

/// mac: `WINMAC_METAL_LAZY_STEP_MB=<n>` (32 unless set; a power of two below it): the length of the steps a large commit is
/// wrapped as ([`lazy_residency`]). A step is wired whole once something uses a byte of it, and a range that runs over a
/// step's edge wires both, so shorter steps hold less memory. The bytes a shader finds are the same, only where a buffer
/// ends is another place.
fn lazy_step() -> usize {
    static BYTES: OnceLock<usize> = OnceLock::new();
    *BYTES.get_or_init(|| {
        let asked = std::env::var("WINMAC_METAL_LAZY_STEP_MB").ok();
        let bytes = lazy_step_of(asked.as_deref());
        if bytes != LAZY_STEP {
            tracing::info!(
                "WINMAC_METAL_LAZY_STEP_MB={}: the title's commits of {} MiB or more are wrapped in steps of {} MiB instead of {}",
                asked.unwrap_or_default(),
                LAZY_MIN >> 20,
                bytes >> 20,
                LAZY_STEP >> 20
            );
        }
        bytes
    })
}

fn lazy_step_of(asked: Option<&str>) -> usize {
    match asked.and_then(|v| v.trim().parse::<usize>().ok()) {
        Some(n) if n.is_power_of_two() && n <= LAZY_STEP >> 20 => n << 20,
        _ => LAZY_STEP,
    }
}

/// The pieces `(start, length)` a commit of `len` bytes at `at` is wrapped as, in steps of `step`.
fn steps_of_commit(at: usize, len: usize, step: usize) -> impl Iterator<Item = (usize, usize)> {
    (at..at + len).step_by(step).map(move |from| (from, (at + len - from).min(step)))
}
/// Steps wrapped without residency (count), those made resident since
/// (count, bytes), and the bytes of all steps.
static LAZY: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
/// The commits wrapped as steps: their start and whole length, for the
/// release that names only the start.
static SPLIT: Mutex<BTreeMap<usize, usize>> = Mutex::new(BTreeMap::new());

/// (steps wrapped without residency, steps made resident since, their
/// bytes, the bytes of all steps), for the frame summary's line.
pub(crate) fn lazy_counts() -> [u64; 4] {
    std::array::from_fn(|i| LAZY[i].load(Ordering::Relaxed))
}

/// Monotonic unique id for every wrap and span instance.
static NEXT_WRAP_ID: AtomicU64 = AtomicU64::new(1);

fn next_wrap_id() -> u64 {
    NEXT_WRAP_ID.fetch_add(1, Ordering::Relaxed)
}

/// Wraps by their start.
static WRAPS: RwLock<BTreeMap<usize, Wrap>> = RwLock::new(BTreeMap::new());
/// Ranges asked for that ran past their wrap, and lookups that found none.
static CROSSINGS: AtomicU64 = AtomicU64::new(0);
static MISSES: AtomicU64 = AtomicU64::new(0);
/// Bytes wrapped now, wraps Metal refused, and wrap-addition epoch (for
/// descriptor heaps to retry forgotten slots only after new memory arrives).
static WRAPPED: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);
static WRAP_EPOCH: AtomicU64 = AtomicU64::new(0);
/// Incremented whenever any touched wrap or span is removed/replaced, or a new
/// wrap lands immediately adjacent to a touched wrap (so an existing segment's
/// resolved addresses or root-view spans could change).
static MOVE_EPOCH: AtomicU64 = AtomicU64::new(1);

/// Dual-VA diagnostic switch (`WINMAC_DUAL_VA_DIAG=1`, default OFF).
pub(crate) fn dual_va_diag_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_DUAL_VA_DIAG");
        if on {
            tracing::info!(
                "WINMAC_DUAL_VA_DIAG=1: counting owned Metal spans over indirect count buffers and BLAS inputs"
            );
        }
        on
    })
}

/// Returns `true` if any span in `SPANS` with its own Metal buffer (`w.owned`)
/// overlaps `[va, va + len)`.
pub(crate) fn has_owned_span(va: u64, len: u64) -> bool {
    if va == 0 || len == 0 {
        return false;
    }
    let max_len = SPAN_MAX.load(Ordering::Relaxed) as usize;
    if max_len == 0 {
        return false;
    }
    let start = va as usize;
    let end = start.saturating_add(len as usize);
    let lowest = start.saturating_sub(max_len);
    let spans = SPANS.read().unwrap_or_else(|e| e.into_inner());
    spans
        .range((lowest, 0)..(end, 0))
        .any(|(&(s, l), w)| w.owned && s.saturating_add(l) > start)
}

/// mac (`WINMAC_M4_VIS_ALIAS=2`): what speaks against the GPU having one address for the title memory `[va, va + len)`, as
/// bits of [`super::one_address::why`]; 0 if nothing does. It has one if the wraps over it follow each other in one Metal
/// buffer, as a span over them that has no buffer of its own does, and if no span that has one shows any of its pages,
/// here or wherever else the title sees them.
pub(crate) fn second_address(va: u64, len: u64) -> u32 {
    use super::one_address::{is_shown_twice, why};
    /// More wraps than this are not followed.
    const MOST: usize = 1024;
    let start = va as usize;
    let Some(end) = start.checked_add(len as usize).filter(|_| va != 0 && len != 0) else { return why::UNKNOWN };
    if has_owned_span(va, len) {
        return why::TWICE;
    }
    let map = WRAPS.read().unwrap_or_else(|e| e.into_inner());
    let Some((&first, mut w)) = map.range(..=start).next_back().filter(|&(&at, w)| at + w.len > start) else {
        return why::UNKNOWN;
    };
    let (mut at, mut follows) = (first, None);
    for _ in 0..MOST {
        // One whose buffer is made late is known once it is; a late slice of a section never.
        let handle = match &w.backing {
            None => w.handle,
            Some(_) if w.owned => w.current_handle().unwrap_or(0),
            Some(_) => 0,
        };
        if handle == 0 || follows.is_some_and(|next| next != (handle, w.base_offset)) {
            return why::UNKNOWN;
        }
        if is_shown_twice(handle, w.base_offset + (start.max(at) - at), w.base_offset + (end.min(at + w.len) - at)) {
            return why::TWICE;
        }
        follows = Some((handle, w.base_offset + w.len));
        at += w.len;
        if at >= end {
            return 0;
        }
        match map.get(&at) {
            Some(next) => w = next,
            None => return why::UNKNOWN,
        }
    }
    why::UNKNOWN
}

/// mac (`WINMAC_M4_VIS_ALIAS=3`): what a barrier about the title memory `[va, va + len)` needs the option for, as bits of
/// [`super::given::why`]. Asked of the wraps' own addresses: bytes that clash are marked so at all of theirs. A wrap whose
/// buffer is not made yet was given to nobody.
pub(crate) fn clashes(va: u64, len: u64) -> u32 {
    use super::given::{clash, why};
    let start = va as usize;
    let Some(end) = start.checked_add(len as usize).filter(|_| va != 0 && len != 0) else { return why::UNKNOWN };
    if super::given::no_clash() {
        return 0;
    }
    // (As a barrier about everything.)
    let unknown = if super::given::none() { 0 } else { why::UNKNOWN };
    let map = WRAPS.read().unwrap_or_else(|e| e.into_inner());
    let Some(mut at) = map.range(..=start).next_back().filter(|&(&at, w)| at + w.len > start).map(|(&at, _)| at) else {
        return unknown;
    };
    while at < end {
        let Some(w) = map.get(&at) else { return unknown };
        let (from, to) = (start.max(at) - at, end.min(at + w.len) - at);
        if w.current_gpu().is_some_and(|gpu| clash(gpu + from as u64, (to - from) as u64)) {
            return why::CLASH;
        }
        at += w.len;
    }
    0
}

/// For the log: where the title has the memory that is at `gpu` in the buffer over it, and in which of its buffers (how far in, how
/// long that is).
pub(crate) fn title_place(gpu: u64) -> Option<(usize, Option<(u64, u64)>)> {
    let va = {
        let map = WRAPS.read().unwrap_or_else(|e| e.into_inner());
        map.iter().find_map(|(&at, w)| {
            let into = gpu.checked_sub(w.current_gpu()?).filter(|&n| n < w.len as u64)?;
            Some(at + into as usize)
        })?
    };
    Some((va, crate::shadow::buffer_holding(va as u64, 1).map(|(start, len)| (va as u64 - start, len))))
}

/// How many bytes a program that is given a root view of `va` may reach: to the end of the title's buffer. Memory the title made no
/// buffer of ends where its next buffer begins, or with what holds it.
fn reach(va: u64) -> u64 {
    match crate::shadow::buffer_holding(va, 1) {
        Some((start, len)) => start + len - va,
        None => {
            let left = translate_root_view(va).map_or(1, |p| p.left as u64);
            crate::shadow::buffer_behind(va).map_or(left, |next| left.min(next - va))
        }
    }
}

/// Notes that a program reads (or writes: `what`) root view `va` through a pair of the heap, at the GPU address `gpu`.
pub(crate) fn mark_root_view(va: u64, gpu: u64, what: super::given::Use) {
    if va != 0 && super::given::on() {
        super::given::mark(gpu, reach(va), what);
    }
}

/// Notes that a program is given `gpu`, the address of root view `va` itself, looked up for `len` bytes. A look-up of a MiB or
/// more may be one that was cut short (the title's buffer is not known, or longer than the most that is looked up): a program
/// that has the address may go on behind it.
pub(crate) fn mark_root_address(va: u64, gpu: u64, len: u64, what: super::given::Use) {
    if super::given::on() {
        super::given::mark(gpu, if len >= 1 << 20 { len.max(reach(va)) } else { len }, what);
    }
}

/// The Metal buffer of `w`, a wrap or a span, goes ([`super::given::gone`]).
fn given_gone(w: &Wrap) {
    if super::given::on()
        && let Some(gpu) = w.current_gpu()
    {
        super::given::gone(gpu, w.len as u64);
    }
}

/// What a span over the wraps in `[start, end)` shows, for [`super::given`]: the GPU address of each (0: not known), its bytes.
fn pieces_given(map: &BTreeMap<usize, Wrap>, start: usize, end: usize) -> impl Iterator<Item = (u64, usize)> + '_ {
    map.range(start..end).map(|(_, w)| (w.current_gpu().unwrap_or(0), w.len))
}

/// What a span over the wraps in `[start, end)` shows: of each its buffer, its place there and its bytes.
fn pieces(map: &BTreeMap<usize, Wrap>, start: usize, end: usize) -> impl Iterator<Item = (Handle, usize, usize)> + '_ {
    map.range(start..end).map(|(_, w)| (w.current_handle().unwrap_or(0), w.base_offset, w.len))
}

/// `[indirect_count, blas_build_input, blas_refit_input, indirect_records]`
/// hit counters and first-32 log limiter for `WINMAC_DUAL_VA_DIAG=1`.
static DUAL_VA_DIAG_COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
static DUAL_VA_DIAG_LOGS: AtomicU64 = AtomicU64::new(0);
static DUAL_VA_INDIRECT_BY_PROG: Mutex<Option<std::collections::HashMap<u64, u64>>> = Mutex::new(None);
static DUAL_VA_RECORDS_BY_PROG: Mutex<Option<std::collections::HashMap<u64, u64>>> = Mutex::new(None);

/// Records a dual-VA hit for an indirect command count buffer (`kind = 0`),
/// BLAS full-build vertex/index input (`kind = 1`), BLAS refit input (`kind = 2`),
/// or indirect command records buffer (`kind = 3`).
pub(crate) fn note_dual_va_hit(kind: u8, tag: u64, va: u64, len: u64) {
    let idx = (kind as usize).min(3);
    DUAL_VA_DIAG_COUNTS[idx].fetch_add(1, Ordering::Relaxed);
    if kind == 0 {
        let mut g = DUAL_VA_INDIRECT_BY_PROG.lock().unwrap_or_else(|e| e.into_inner());
        *g.get_or_insert_with(Default::default).entry(tag).or_insert(0) += 1;
    } else if kind == 3 {
        let mut g = DUAL_VA_RECORDS_BY_PROG.lock().unwrap_or_else(|e| e.into_inner());
        *g.get_or_insert_with(Default::default).entry(tag).or_insert(0) += 1;
    }
    let seq = DUAL_VA_DIAG_LOGS.fetch_add(1, Ordering::Relaxed);
    if seq < 32 {
        let label = match kind {
            0 => "indirect_count",
            1 => "blas_build",
            2 => "blas_refit",
            _ => "indirect_records",
        };
        tracing::warn!(
            hit = seq + 1,
            kind = label,
            tag = format_args!("{tag:#x}"),
            va = format_args!("{va:#x}"),
            len,
            "dual-va diag: range covered by owned Metal span"
        );
    }
}

/// Logs `WINMAC_DUAL_VA_DIAG=1` totals in the 5 s frame summary (no-op when OFF).
pub(crate) fn dual_va_diag_log() {
    if !dual_va_diag_on() {
        return;
    }
    let indirect = DUAL_VA_DIAG_COUNTS[0].load(Ordering::Relaxed);
    let blas_build = DUAL_VA_DIAG_COUNTS[1].load(Ordering::Relaxed);
    let blas_refit = DUAL_VA_DIAG_COUNTS[2].load(Ordering::Relaxed);
    let indirect_records = DUAL_VA_DIAG_COUNTS[3].load(Ordering::Relaxed);
    let top_fmt = |table: &Mutex<Option<std::collections::HashMap<u64, u64>>>| -> String {
        let mut top: Vec<(u64, u64)> = {
            let g = table.lock().unwrap_or_else(|e| e.into_inner());
            g.as_ref().map_or_else(Vec::new, |m| m.iter().map(|(&p, &c)| (p, c)).collect())
        };
        top.sort_unstable_by(|a, b| b.1.cmp(&a.1));
        top.truncate(8);
        top.into_iter().map(|(p, c)| format!("{p:#x}:{c}")).collect::<Vec<_>>().join(",")
    };
    tracing::info!(
        indirect,
        indirect_records,
        blas_build,
        blas_refit,
        indirect_progs = %top_fmt(&DUAL_VA_INDIRECT_BY_PROG),
        records_progs = %top_fmt(&DUAL_VA_RECORDS_BY_PROG),
        "dual-va diag summary"
    );
}

/// Incremented each time a new wrap is added.
pub(crate) fn wrap_epoch() -> u64 {
    WRAP_EPOCH.load(Ordering::Acquire)
}

/// mac: the spans made so far.
static SPAN_EPOCH: AtomicU64 = AtomicU64::new(0);

/// mac (`WINMAC_SLOT_LATE`): counts the wraps and spans added. While it and [`move_epoch`] stand, an address is found where
/// it was, or is not found again (`super::again`).
pub(crate) fn added_epoch() -> u64 {
    wrap_epoch().wrapping_add(SPAN_EPOCH.load(Ordering::Acquire))
}

/// Epoch bumped only when an active mapping/span could change out from under a
/// recorded segment (letting `queue::pump` skip `stream.resolved` otherwise).
pub(crate) fn move_epoch() -> u64 {
    MOVE_EPOCH.load(Ordering::Acquire)
}

/// Where `va` is: its wrap's handle, its offset in that buffer (`offset`), its
/// offset from the wrap's start (`wrap_offset`, matching `pages::Table` pairs),
/// its GPU address, and the bytes left in the wrap from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) handle: Handle,
    pub(crate) offset: u64,
    pub(crate) wrap_offset: u64,
    pub(crate) gpu: u64,
    pub(crate) left: usize,
    /// The wrap's page-table id (`super::pages`).
    pub(crate) id: Option<u32>,
    /// Unique instance id of the wrap or span that produced this place.
    pub(crate) wrap_id: u64,
}

/// `COLD_REAP` invariant: `w.used_resolved()` runs while holding `WRAPS.read()`,
/// materializing any `LazyBacking` and setting `touched = true` before returning `(handle, gpu)`.
/// Because `reap_cold_steps` transitions only under `BUILDING.write() -> WRAPS.write()` and re-checks
/// `is_cold_reap_candidate` (`!touched && lazy && backing.is_none()`), a step returned here can never
/// be cold-reaped out from under the caller.
fn find(map: &BTreeMap<usize, Wrap>, va: usize) -> Option<Place> {
    let (&start, w) = map.range(..=va).next_back()?;
    let offset = va - start;
    if offset >= w.len {
        return None;
    }
    let (handle, gpu) = w.used_resolved()?;
    if alias_pool_census_on()
        && !w.owned
        && w.backing.is_none()
        && handle != 0
        && !w.census_gpu_noted.load(Ordering::Relaxed)
        && !w.census_gpu_noted.swap(true, Ordering::Relaxed)
    {
        alias_pool_census_note_gpu_buffer(handle, w.base_offset, w.len);
    }
    Some(Place {
        handle,
        offset: (w.base_offset + offset) as u64,
        wrap_offset: offset as u64,
        gpu: gpu + offset as u64,
        left: w.len - offset,
        id: w.id,
        wrap_id: w.wrap_id,
    })
}

/// Where title address `va` (`len` bytes from it) is now, for a recorded
/// command submitted again (`stream::Stream::resolved`): its buffer, the
/// offset in it, the GPU address, and its page-table id; memory no wrap
/// holds, our scratch. Pins the wrap if called inside [`collecting`].
pub(crate) fn resolve(va: u64, len: u64) -> (super::Handle, u64, u64, u64, Option<u32>) {
    match translate(va, len) {
        Some(p) => (p.handle, p.offset, p.wrap_offset, p.gpu, p.id),
        None => super::pages::scratch().map_or((0, 0, 0, 0, None), |(handle, gpu)| (handle, 0, 0, gpu, None)),
    }
}

/// mac (`WINMAC_SLOT_LATE=check`): whether a wrap or span there is shows title address `va` as `is` asks, given where each
/// that holds it has it ([`resolve`]).
pub(crate) fn shown(va: u64, is: &dyn Fn(super::stream::Resolved) -> bool) -> bool {
    let va = va as usize;
    let map = WRAPS.read().unwrap_or_else(|e| e.into_inner());
    if find(&map, va).is_some_and(|p| is((p.handle, p.offset, p.wrap_offset, p.gpu, p.id))) {
        return true;
    }
    let spans = SPANS.read().unwrap_or_else(|e| e.into_inner());
    let lowest = va.saturating_sub(SPAN_MAX.load(Ordering::Relaxed) as usize);
    spans.range((lowest, 0)..=(va, usize::MAX)).any(|(&(start, len), w)| {
        let at = va - start;
        at < len && is((w.handle, (w.base_offset + at) as u64, at as u64, w.gpu + at as u64, w.id))
    })
}

/// Resolves a root SRV/UAV read through a heap pair slot (`ROOT_SRV_VIEW` /
/// `ROOT_UAV_VIEW` / `ROOT_VIEW_OFFSET`), spanning contiguous mapped wraps so
/// shaders reading past a single 64 KiB physical-page view stay in bounds.
pub(crate) fn resolve_root_view(va: u64) -> (super::Handle, u64, u64, u64, Option<u32>) {
    match translate_root_view(va) {
        Some(p) => (p.handle, p.offset, p.wrap_offset, p.gpu, p.id),
        None => super::pages::scratch().map_or((0, 0, 0, 0, None), |(handle, gpu)| (handle, 0, 0, gpu, None)),
    }
}

/// Translates `va` for a root SRV/UAV bound through a descriptor-heap pair:
/// if adjacent mapped wraps continue past `va`'s wrap (e.g. 64 KiB XMem
/// physical-page views of a larger vertex/compute buffer), spans the
/// contiguous mapped run (up to the enclosing title buffer or a 16–32 MiB
/// aligned window, stopping at any unmapped gap) and ensures the span has a
/// heap pair slot (`Place::id`).
pub(crate) fn translate_root_view(va: u64) -> Option<Place> {
    const CHUNK: u64 = 16 << 20;
    const MAX_BUF: u64 = 32 << 20;
    let buf = crate::shadow::buffer_holding(va, 1);
    let (lo_limit, hi_limit) = match buf {
        Some((start, len)) if len <= MAX_BUF => (start as usize, start.saturating_add(len) as usize),
        Some((start, len)) => {
            let end = start.saturating_add(len);
            let lo = (va & !(CHUNK - 1)).max(start);
            let hi = lo.saturating_add(2 * CHUNK).min(end);
            (lo as usize, hi as usize)
        }
        None => {
            let lo = va & !(CHUNK - 1);
            (lo as usize, lo.saturating_add(2 * CHUNK) as usize)
        }
    };
    let va_u = va as usize;
    // mac (`WINMAC_PAGER_ARENA`): in the pager's arena the window ends with the step `va` lies in, where no
    // hand-out runs from one step into the next: each step is a buffer of its own, and a window over two is a
    // third buffer of 64 MiB over both.
    let (lo_limit, hi_limit) = crate::pager::within_step(va_u, lo_limit, hi_limit);
    // mac (`WINMAC_FIND_KEPT`): what an address of the same wrap, with the same window, was given; pinned, and only
    // then known to be there still.
    let keep = super::kept::on();
    let epoch = if keep { move_epoch() } else { 0 };
    let window = (lo_limit as u64, hi_limit as u64);
    if keep && let Some(hit) = super::kept::root(va, window, epoch) {
        collect(hit.handle);
        if move_epoch() == epoch {
            return Some(hit);
        }
    }
    let map = WRAPS.read().unwrap_or_else(|e| e.into_inner());
    let (&first, w) = match map.range(..=va_u).next_back() {
        Some((s, w)) if va_u - *s < w.len => (s, w),
        _ => {
            MISSES.fetch_add(1, Ordering::Relaxed);
            note_miss();
            return None;
        }
    };
    let first_end = first + w.len;
    // (A home that ends before `hi_limit` with nothing mapped behind it reaches as far as anything here. The step alone would do for
    // the last one before such a gap, but what the title copies there has the home's address.)
    let at_home = if homes_on() { home(&map, va_u, 1, buf).map(|(p, _)| p) } else { None }
        .filter(|p| p.id.is_some() && (p.left >= hi_limit - va_u || !map.contains_key(&(va_u + p.left))));
    // Fast path: this single wrap already reaches `hi_limit`, or no adjacent
    // wrap follows it. Use its existing wrap + page-table pair directly.
    let found = if at_home.is_some() {
        at_home
    } else if first_end >= hi_limit || !map.contains_key(&first_end) {
        find(&map, va_u)
    } else {
        // Fast path for multi-wrap root views: if an existing span with a pair
        // id already covers `va` and reaches `hi_limit` (or ends at a gap),
        // use it directly without walking hundreds of 64 KiB wraps.
        let fast_span = {
            let spans = SPANS.read().unwrap_or_else(|e| e.into_inner());
            let max_len = SPAN_MAX.load(Ordering::Relaxed) as usize;
            let lowest = va_u.saturating_sub(max_len);
            spans
                .range((lowest, 0)..=(va_u, usize::MAX))
                .rev()
                .find(|&(&(s, l), w)| {
                    s + l > va_u && w.id.is_some() && (s + l >= hi_limit || !map.contains_key(&(s + l)))
                })
                .map(|(&(s, _), w)| {
                    let offset = va_u - s;
                    Place {
                        handle: w.handle,
                        offset: (w.base_offset + offset) as u64,
                        wrap_offset: offset as u64,
                        gpu: w.gpu + offset as u64,
                        left: w.len - offset,
                        id: w.id,
                        wrap_id: w.wrap_id,
                    }
                })
        };
        if let Some(p) = fast_span {
            Some(p)
        } else {
            // Walk forward over contiguous mapped wraps up to `hi_limit`, stopping
            // cleanly at the first unmapped gap rather than failing.
            let mut run_end = first_end;
            while run_end < hi_limit {
                let Some(next) = map.get(&run_end) else { break };
                run_end += next.len;
            }
            span_for_root_view(&map, va_u, first, run_end, lo_limit).or_else(|| find(&map, va_u))
        }
    };
    if let Some(p) = found {
        collect(p.handle);
        if keep {
            super::kept::keep_root(va, &p, (first as u64, first_end as u64), window, epoch);
        }
        // What the title copies to addresses in this span, or reads from them, is found in it from here on.
        if homes_on()
            && buf.is_none()
            && let Some(key) = bare_wanted(&map, va_u, &p)
        {
            drop(map);
            adopt_bare(key, p.wrap_id);
        }
    }
    found
}

/// mac (`WINMAC_M4_VIS_ALIAS=3`): one GPU address for each of the title's buffers.
///
/// A large commit is wrapped in steps, each a Metal buffer. A buffer of the title's that runs over a step's edge has a span, and
/// what of it was asked for decided which of the two addresses was given: a view of all of it got the span's, the counts of an
/// indirect call in it, or its indices, the step's. So bytes written through the one were read through the other all the time,
/// and [`super::given`] would keep the option at most barriers. Such a buffer has the span as its home: whatever lies in it is
/// found there, whoever asks. Everything else in the same steps keeps the steps' addresses.
///
/// The spans are those there would be, but over the whole buffer from the start. What is found is the same memory in either
/// case, and [`super::given`] looks at the addresses that were given, not at what was meant here.
struct Home {
    /// The title addresses that are found there: a buffer's.
    from: usize,
    to: usize,
    /// The span's place in [`SPANS`] and its id; none while nothing of the buffer was asked for.
    span: Option<((usize, usize), u64)>,
}

/// The same for memory in none of the title's buffers. A root view there has no length and gets a span over up to 32 MiB; what the
/// title copies to an address in it lies in one step, and had the step's. So the copy wrote through the one what programs were
/// given to read through the other.
///
/// Such a span is the home of all it covers but for the bytes of the buffers the title had there when it became one: their views
/// have the steps' addresses, and go on having them. Every byte has one answer, whoever asks and whatever comes later: a buffer
/// made there afterwards is found in the span, as what was copied there before it was, unless it has bytes of an earlier one.
struct Bare {
    /// The span's place in [`SPANS`] and its id.
    span: ((usize, usize), u64),
    /// What stays with the steps: in order, with room between any two.
    apart: Vec<(usize, usize)>,
}

/// Where a [`Bare`] home has some bytes it covers, and the addresses around them of which that is true as well.
#[derive(Debug, PartialEq, Eq)]
enum Bytes {
    InSpan(usize, usize),
    InSteps(usize, usize),
    InBoth,
}

impl Bare {
    fn from(&self) -> usize {
        self.span.0.0
    }

    fn to(&self) -> usize {
        self.span.0.0 + self.span.0.1
    }

    fn covers(&self, from: usize, to: usize) -> bool {
        self.from() <= from && to <= self.to()
    }

    /// Of `[from, to)`, which it covers.
    fn bytes(&self, from: usize, to: usize) -> Bytes {
        let n = self.apart.partition_point(|&(_, end)| end <= from);
        match self.apart.get(n) {
            Some(&(start, end)) if start < to && start <= from && to <= end => Bytes::InSteps(start, end),
            Some(&(start, _)) if start < to => Bytes::InBoth,
            next => Bytes::InSpan(n.checked_sub(1).map_or(self.from(), |k| self.apart[k].1), next.map_or(self.to(), |&(start, _)| start)),
        }
    }

    /// What it covers of `[from, to)` stays with the steps.
    fn set_apart(&mut self, from: usize, to: usize) {
        let (from, to) = (from.max(self.from()), to.min(self.to()));
        if from >= to {
            return;
        }
        let first = self.apart.partition_point(|&(_, end)| end < from);
        let behind = self.apart.partition_point(|&(start, _)| start <= to);
        let joined = self.apart[first..behind].iter().fold((from, to), |(a, b), &(start, end)| (a.min(start), b.max(end)));
        self.apart.splice(first..behind, [joined]);
    }

    /// Whether a buffer `[from, to)` made now would have some of its bytes in the span and others not.
    fn splits(&self, from: usize, to: usize) -> bool {
        if to <= self.from() || self.to() <= from {
            return false;
        }
        let all = self.covers(from, to);
        match self.bytes(from.max(self.from()), to.min(self.to())) {
            Bytes::InSpan(..) => !all,
            Bytes::InSteps(..) => false,
            Bytes::InBoth => true,
        }
    }
}

#[derive(Default)]
struct Homes {
    list: Vec<Home>,
    bare: Vec<Bare>,
    /// The steps (by `wrap_id`) that hold a part of one: what one address of such a step gets says nothing about the next.
    steps: std::collections::HashSet<u64>,
}

static HOMES: RwLock<Option<Homes>> = RwLock::new(None);

/// `WINMAC_M4_VIS_ALIAS_HOME`, in MiB, 256 without it: a longer buffer has a home only if it is asked for as a whole, as every
/// step under a span is wired. 0 leaves them out (they are there with `WINMAC_M4_VIS_ALIAS=3` alone).
fn longest_home() -> usize {
    static LONGEST: OnceLock<usize> = OnceLock::new();
    *LONGEST.get_or_init(|| std::env::var("WINMAC_M4_VIS_ALIAS_HOME").ok().and_then(|v| v.trim().parse::<usize>().ok()).map_or(256, |mib| mib.min(4096)) << 20)
}

#[inline]
fn homes_on() -> bool {
    super::given::on() && longest_home() != 0
}

/// Buffers of the title's with a span as their one address, and their bytes.
pub(crate) fn homes() -> (usize, usize) {
    let homes = HOMES.read().unwrap_or_else(|e| e.into_inner());
    let all = homes.iter().flat_map(|h| &h.list).filter(|h| h.span.is_some());
    all.fold((0, 0), |(n, bytes), h| (n + 1, bytes + h.to - h.from))
}

/// Bytes in no buffer of the title's (or in one made there later) that have a span as their one address.
pub(crate) fn bare_homes() -> usize {
    let homes = HOMES.read().unwrap_or_else(|e| e.into_inner());
    homes.iter().flat_map(|h| &h.bare).map(|b| b.to() - b.from() - b.apart.iter().map(|&(from, to)| to - from).sum::<usize>()).sum()
}

/// Whether a span may be the one address of what lies in `w`: a commit's own buffer. With `WINMAC_METAL_ALIAS_OWN` also a view
/// of physical pages: the title shows such pages at one place after the other in its alias pool, and there it has memory of
/// its own then. (Pages it does show twice have the section's address at the other place, and [`super::given`] knows of both.)
fn takes_home(w: &Wrap) -> bool {
    w.owned || super::poolheap::own()
}

/// For the log (`WINMAC_METAL_ALIAS_OWN`): of the title's buffers in `[from, to)`, the bytes that work was given for reading, and
/// by buffer (start, length) how many of these no work was ever given for writing. Such a buffer may count on what another one
/// left on its pages, and with memory of its own it does not get that.
pub(crate) fn unwritten(from: usize, to: usize) -> (u64, Vec<(u64, u64, u64)>) {
    const ROW: u64 = 16 << 10;
    let buffers = crate::shadow::buffers_between(from as u64, to as u64);
    // (start, end, GPU address now), in order. The locks are held for this alone: behind a thread that waits to wrap memory
    // wait all that record.
    let (steps, spans): (Vec<(u64, u64, u64)>, Vec<(u64, u64, u64)>) = {
        let map = WRAPS.read().unwrap_or_else(|e| e.into_inner());
        let spans = SPANS.read().unwrap_or_else(|e| e.into_inner());
        let place = |s: usize, len: usize, w: &Wrap| w.current_gpu().map(|gpu| (s as u64, (s + len) as u64, gpu));
        (
            map.iter().filter(|&(&s, w)| s < to && from < s + w.len).filter_map(|(&s, w)| place(s, w.len, w)).collect(),
            spans.iter().filter(|&(&(s, l), _)| s < to && from < s + l).filter_map(|(&(s, l), w)| place(s, l, w)).collect(),
        )
    };
    let (mut read, mut missing) = (0, Vec::new());
    for (start, end) in buffers {
        let its: Vec<_> = spans.iter().filter(|&&(s, e, _)| s < end && start < e).collect();
        let (mut at, mut none) = (start, 0);
        while at < end {
            let next = end.min((at / ROW + 1) * ROW);
            let step = steps[..steps.partition_point(|s| s.0 <= at)].last();
            let places = step.into_iter().chain(its.iter().copied()).filter(|&&(s, e, _)| s <= at && at < e);
            let (given, unwritten) = super::given::uses_of(places.map(|&(s, _, gpu)| gpu + (at - s)), next - at);
            read += given;
            none += unwritten;
            at = next;
        }
        if none != 0 {
            missing.push((start, end - start, none));
        }
    }
    (read, missing)
}

/// The steps `[from, to)` runs over, if they are several that follow each other and all [`takes_home`]: the first one's start
/// and the last one's end.
fn steps_under(map: &BTreeMap<usize, Wrap>, from: usize, to: usize) -> Option<(usize, usize)> {
    let (&first, w) = map.range(..=from).next_back().filter(|&(&s, w)| from - s < w.len && takes_home(w))?;
    let mut end = first + w.len;
    if end >= to {
        return None;
    }
    while end < to {
        end += map.get(&end).filter(|w| takes_home(w))?.len;
    }
    Some((first, end))
}

/// Notes that whole steps are no answer for the steps in `[start, end)` any more.
fn mind_steps(homes: &mut Homes, map: &BTreeMap<usize, Wrap>, start: usize, end: usize) {
    homes.steps.extend(map.range(start..end).map(|(_, w)| w.wrap_id));
}

/// The title has a buffer `[start, start + len)`. If it runs over a step's edge, what is kept of its steps is asked again: the
/// first lookup in it gives it its home.
pub(crate) fn buffer_made(start: u64, len: u64) {
    if !homes_on() || start == 0 || len == 0 {
        return;
    }
    let (from, to) = (start as usize, (start as usize).saturating_add(len as usize));
    // A buffer has one address: with some of its bytes outside a home for memory in no buffer, or with the steps there, it has theirs.
    if HOMES.read().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|h| h.bare.iter().any(|b| b.splits(from, to))) {
        if let Some(homes) = HOMES.write().unwrap_or_else(|e| e.into_inner()).as_mut() {
            for b in homes.bare.iter_mut().filter(|b| b.splits(from, to)) {
                b.set_apart(from, to);
            }
        }
        MOVE_EPOCH.fetch_add(1, Ordering::AcqRel);
    }
    if len > longest_home() as u64 {
        return;
    }
    let map = WRAPS.read().unwrap_or_else(|e| e.into_inner());
    let Some((first, end)) = steps_under(&map, from, to) else { return };
    let mut homes = HOMES.write().unwrap_or_else(|e| e.into_inner());
    let homes = homes.get_or_insert_with(Homes::default);
    let has_one = |b: &Bare| b.covers(from, to) && matches!(b.bytes(from, to), Bytes::InSpan(..));
    if homes.list.iter().any(|h| h.from <= from && to <= h.to) || homes.bare.iter().any(has_one) {
        return;
    }
    homes.list.push(Home { from, to, span: None });
    mind_steps(homes, &map, first, end);
    MOVE_EPOCH.fetch_add(1, Ordering::AcqRel);
}

/// Steps were made for `[at, at + len)`: the title may have its buffers there already.
fn steps_made(at: usize, len: usize) {
    if !homes_on() {
        return;
    }
    let edges: Vec<usize> = {
        let map = WRAPS.read().unwrap_or_else(|e| e.into_inner());
        map.range(at..=at + len).map(|(&start, _)| start).collect()
    };
    for edge in edges {
        if let Some((start, len)) = crate::shadow::buffer_holding(edge as u64 - 1, 2) {
            buffer_made(start, len);
        }
    }
}

/// The title's buffer at `start` is gone. A home with a span stays: whatever is there next is found in it too.
pub(crate) fn buffer_gone(start: u64, len: u64) {
    if !homes_on() {
        return;
    }
    let its = |h: &Home| h.span.is_none() && (h.from, h.to) == (start as usize, start as usize + len as usize);
    let known = HOMES.read().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|homes| homes.list.iter().any(its));
    if known && let Some(homes) = HOMES.write().unwrap_or_else(|e| e.into_inner()).as_mut() {
        homes.list.retain(|h| !its(h));
    }
}

/// The span `id` is gone, and the homes it was.
fn gone_home(id: u64) {
    if !homes_on() {
        return;
    }
    if let Some(homes) = HOMES.write().unwrap_or_else(|e| e.into_inner()).as_mut() {
        homes.list.retain(|h| h.span.is_none_or(|(_, span)| span != id));
        homes.bare.retain(|b| b.span.1 != id);
    }
}

/// Where `va` is in the span at `key`.
fn place_in_span(key: (usize, usize), va: usize) -> Option<Place> {
    let spans = SPANS.read().unwrap_or_else(|e| e.into_inner());
    let w = spans.get(&key)?;
    let offset = va.checked_sub(key.0).filter(|&o| o < w.len)?;
    Some(Place {
        handle: w.handle,
        offset: (w.base_offset + offset) as u64,
        wrap_offset: offset as u64,
        gpu: w.gpu + offset as u64,
        left: w.len - offset,
        id: w.id,
        wrap_id: w.wrap_id,
    })
}

/// Makes the span `p` (the place of `va` in it) the home of `[from, to)`, if it is a buffer of its own that holds all of it.
/// Under `WRAPS`' lock (`map`).
fn adopt(map: &BTreeMap<usize, Wrap>, from: usize, to: usize, va: usize, p: &Place) {
    let start = va - p.wrap_offset as usize;
    let key = (start, p.wrap_offset as usize + p.left);
    if start > from || to > start + key.1 || steps_under(map, from, to).is_none() {
        return;
    }
    let mut homes = HOMES.write().unwrap_or_else(|e| e.into_inner());
    let homes = homes.get_or_insert_with(Homes::default);
    if homes.list.iter().any(|h| h.span.is_some() && h.from <= from && to <= h.to) {
        return;
    }
    {
        let mut spans = SPANS.write().unwrap_or_else(|e| e.into_inner());
        let Some(w) = spans.get_mut(&key).filter(|w| w.owned && w.wrap_id == p.wrap_id) else { return };
        if w.id.is_none() {
            w.id = super::pages::add_pair(w.gpu, w.len as u64);
        }
    }
    homes.list.retain(|h| h.span.is_some() || (h.from, h.to) != (from, to));
    homes.list.push(Home { from, to, span: Some((key, p.wrap_id)) });
    mind_steps(homes, map, key.0, key.0 + key.1);
    MOVE_EPOCH.fetch_add(1, Ordering::AcqRel);
}

/// The span root view `va`, in none of the title's buffers, was found in at `p`, if it is to be the home of the memory there and is
/// not yet: its place in [`SPANS`]. Under `WRAPS`' lock (`map`).
fn bare_wanted(map: &BTreeMap<usize, Wrap>, va: usize, p: &Place) -> Option<(usize, usize)> {
    let key = (va - p.wrap_offset as usize, p.wrap_offset as usize + p.left);
    let (from, to) = (key.0, key.0 + key.1);
    let has_one = |h: &Homes| h.bare.iter().any(|b| b.covers(from, to));
    if map.get(&from).is_some_and(|w| w.len >= key.1) || HOMES.read().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(has_one) {
        return None;
    }
    steps_under(map, from, to)?;
    let spans = SPANS.read().unwrap_or_else(|e| e.into_inner());
    spans.get(&key).filter(|w| w.owned && w.wrap_id == p.wrap_id).map(|_| key)
}

/// Makes the span `id` at `key` in [`SPANS`] the home of the memory it covers ([`Bare`]). Not under `WRAPS`' lock: the title's
/// buffers are looked up before it. (One made meanwhile may have been given a step's address: then it has two, and
/// [`super::given`] knows.)
fn adopt_bare(key: (usize, usize), id: u64) {
    let (from, to) = (key.0, key.0 + key.1);
    let mut bare = Bare { span: (key, id), apart: Vec::new() };
    for (start, end) in crate::shadow::buffers_over(from as u64, to as u64) {
        bare.set_apart(start as usize, end as usize);
    }
    let map = WRAPS.read().unwrap_or_else(|e| e.into_inner());
    let mut homes = HOMES.write().unwrap_or_else(|e| e.into_inner());
    let homes = homes.get_or_insert_with(Homes::default);
    let there = SPANS.read().unwrap_or_else(|e| e.into_inner()).get(&key).is_some_and(|w| w.wrap_id == id);
    if !there || homes.bare.iter().any(|b| b.covers(from, to)) {
        return;
    }
    homes.bare.push(bare);
    mind_steps(homes, &map, from, to);
    MOVE_EPOCH.fetch_add(1, Ordering::AcqRel);
}

/// Where the `len` bytes at `va`, of the title's buffer `buffer`, are, if the step that holds `va` does not say it alone: at
/// the buffer's home (made, if it has none yet), or in the step, beside one. With the addresses the answer holds for. Under
/// `WRAPS`' lock (`map`).
fn home(map: &BTreeMap<usize, Wrap>, va: usize, len: usize, buffer: Option<(u64, u64)>) -> Option<(Place, (u64, u64))> {
    let (&first, w) = map.range(..=va).next_back().filter(|&(&s, w)| va - s < w.len && takes_home(w))?;
    let end = va.checked_add(len.max(1))?;
    let (from, to) = match buffer {
        Some((start, len)) if len <= longest_home() as u64 => (start as usize, (start + len) as usize),
        _ => (va, end),
    };
    let crosses = from < first || to > first + w.len;
    // Beside homes, the addresses up to the next one on either side have the same answer.
    let (mut clear_from, mut clear_to) = (first, first + w.len);
    // The buffer over an edge that is to have its home now: this one, or one it is a part of.
    let mut meant = (crosses && buffer.is_some_and(|(_, len)| len <= longest_home() as u64)).then_some((from, to));
    let mut bare = false;
    let (known, minded) = {
        let homes = HOMES.read().unwrap_or_else(|e| e.into_inner());
        let minded = homes.as_ref().is_some_and(|h| h.steps.contains(&w.wrap_id));
        if !crosses && !minded {
            return None;
        }
        // The oldest: the answer stays the same when others come.
        let mut oldest: Option<((usize, usize), u64)> = None;
        for h in homes.as_ref().map_or(&[][..], |h| &h.list) {
            if h.from <= from && to <= h.to {
                match h.span {
                    Some(span) if oldest.is_none_or(|(_, id)| span.1 < id) => oldest = Some(span),
                    Some(_) => {}
                    None => meant = meant.or(Some((h.from, h.to))),
                }
            } else if h.to <= from {
                clear_from = clear_from.max(h.to);
            } else if h.from >= to {
                clear_to = clear_to.min(h.from);
            } else {
                // One that holds a part of it.
                (clear_from, clear_to) = (from, to);
            }
        }
        // Memory in no buffer, and what was made there since. The oldest here too: they are in order.
        for b in homes.as_ref().map_or(&[][..], |h| &h.bare).iter().take_while(|_| oldest.is_none()) {
            if b.covers(from, to) {
                match b.bytes(from, to) {
                    Bytes::InSpan(start, end) => {
                        (bare, meant, oldest) = (true, None, Some(b.span));
                        (clear_from, clear_to) = (clear_from.max(start), clear_to.min(end));
                    }
                    Bytes::InSteps(start, end) => (clear_from, clear_to) = (clear_from.max(start), clear_to.min(end)),
                    Bytes::InBoth => (clear_from, clear_to) = (from, to),
                }
                break;
            } else if b.to() <= from {
                clear_from = clear_from.max(b.to());
            } else if b.from() >= to {
                clear_to = clear_to.min(b.from());
            } else {
                (clear_from, clear_to) = (from, to);
            }
        }
        (oldest, minded)
    };
    let clear = (clear_from.min(from) as u64, clear_to.max(to) as u64);
    let found = match known {
        Some((key, _)) => place_in_span(key, va),
        None if let Some((start, end)) = meant => {
            let Some((run_start, run_end)) = steps_under(map, start, end) else {
                // Not all of it is mapped, and it stays with the steps. Where others in this one are found, that does not say.
                let p = find(map, va).filter(|p| minded && p.left >= len)?;
                return Some((p, (from.max(first) as u64, to.min(first + w.len) as u64)));
            };
            let p = span_for_root_view(map, start, run_start, run_end, run_start)?;
            adopt(map, start, end, start, &p);
            place_in_span((start - p.wrap_offset as usize, p.wrap_offset as usize + p.left), va)
        }
        None if crosses => None,
        None => {
            let p = find(map, va)?;
            return Some((p, clear));
        }
    }?;
    (found.left >= len).then_some((found, if bare { clear } else { (from as u64, to as u64) }))
}

enum RunPlan {
    Legacy,
    MachVmSingleSlice {
        section: Arc<MachVmSection>,
        slice_idx: usize,
        first_slice_off: usize,
        notes: Vec<(u64, usize, usize)>,
        end: usize,
    },
    MachVmCrossSlice {
        sections: Vec<Arc<MachVmSection>>,
        notes: Vec<(u64, usize, usize)>,
        end: usize,
    },
}

/// Inspects wraps in `[run_start, run_end)` WITHOUT materializing any
/// `MachVmSection` slices so cross-slice / scattered spans never wire
/// unnecessary slice `MTLBuffer`s.
fn classify_run(map: &BTreeMap<usize, Wrap>, run_start: usize, run_end: usize) -> RunPlan {
    let mut cur = run_start;
    let mut any_mach_vm = false;
    let mut all_single_same = true;
    let mut first_mv: Option<(Arc<MachVmSection>, usize, usize)> = None;
    let mut expected_off = 0usize;
    let mut sections: Vec<Arc<MachVmSection>> = Vec::new();
    let mut notes: Vec<(u64, usize, usize)> = Vec::new();
    while cur < run_end {
        let Some(w) = map.get(&cur) else { break };
        if let Some(b) = w.backing.as_ref()
            && let Some((sec, slice_idx, slice_off, is_single)) = b.mach_vm_info()
        {
            any_mach_vm = true;
            let mv_off = slice_idx * sec.slice_bytes() + slice_off;
            notes.push((sec.id(), mv_off, w.len));
            if !sections.iter().any(|s| s.id() == sec.id()) {
                sections.push(sec.clone());
            }
            if !is_single {
                all_single_same = false;
            } else if let Some((ref fsec, fslice, _)) = first_mv {
                if sec.id() != fsec.id() || slice_idx != fslice || slice_off != expected_off {
                    all_single_same = false;
                }
                expected_off = slice_off + w.len;
            } else {
                first_mv = Some((sec.clone(), slice_idx, slice_off));
                expected_off = slice_off + w.len;
            }
        } else {
            all_single_same = false;
        }
        cur += w.len;
    }
    if !any_mach_vm {
        RunPlan::Legacy
    } else if all_single_same && let Some((section, slice_idx, first_slice_off)) = first_mv {
        RunPlan::MachVmSingleSlice {
            section,
            slice_idx,
            first_slice_off,
            notes,
            end: cur,
        }
    } else {
        RunPlan::MachVmCrossSlice { sections, notes, end: cur }
    }
}

/// Finds or builds a span covering `[va, run_end)` with an allocated heap pair
/// id, extending backward to contiguous wraps down to `lo_limit` so all root
/// views in the same chunk share one span. Under `WRAPS`' read lock (`map`).
fn span_for_root_view(map: &BTreeMap<usize, Wrap>, va: usize, first: usize, run_end: usize, lo_limit: usize) -> Option<Place> {
    let place_of = |start: usize, w: &Wrap| {
        let offset = va - start;
        Place {
            handle: w.handle,
            offset: (w.base_offset + offset) as u64,
            wrap_offset: offset as u64,
            gpu: w.gpu + offset as u64,
            left: w.len - offset,
            id: w.id,
            wrap_id: w.wrap_id,
        }
    };
    let find_key = |spans: &BTreeMap<(usize, usize), Wrap>, end: usize| -> Option<(usize, usize)> {
        let max_len = SPAN_MAX.load(Ordering::Relaxed) as usize;
        if end.saturating_sub(va) > max_len {
            return None;
        }
        let lowest = end.saturating_sub(max_len);
        spans.range((lowest, 0)..=(va, usize::MAX)).rev().find(|&(&(s, l), _)| s + l >= end).map(|(&k, _)| k)
    };
    // Read fast path: existing span already covers `[va, run_end)`.
    let need_pair_upgrade = {
        let spans = SPANS.read().unwrap_or_else(|e| e.into_inner());
        if let Some(key) = find_key(&spans, run_end) {
            let w = &spans[&key];
            if w.id.is_some() {
                return Some(place_of(key.0, w));
            }
            true
        } else {
            false
        }
    };
    if need_pair_upgrade {
        let mut spans = SPANS.write().unwrap_or_else(|e| e.into_inner());
        if let Some(key) = find_key(&spans, run_end) {
            let w = spans.get_mut(&key).unwrap();
            if w.id.is_none() {
                w.id = super::pages::add_pair(w.gpu, w.len as u64);
            }
            return Some(place_of(key.0, w));
        }
    }
    // Extend backward to contiguous wraps down to `lo_limit` so nearby meshes
    // share one span.
    let mut run_start = first;
    while run_start > lo_limit {
        let Some((&prev_start, prev)) = map.range(..run_start).next_back() else { break };
        if prev_start + prev.len != run_start || prev_start < lo_limit {
            break;
        }
        run_start = prev_start;
    }
    let (mut wrap, new_handle, cur) = match classify_run(map, run_start, run_end) {
        RunPlan::MachVmSingleSlice { section, slice_idx, first_slice_off, notes, end } => {
            if end <= va {
                return None;
            }
            let slice_w = section.materialize_slice(slice_idx)?;
            for (sid, off, len) in notes {
                alias_pool_census_note_gpu_mach_vm(sid, off, len);
            }
            (
                Wrap {
                    len: end - run_start,
                    handle: slice_w.handle,
                    base_offset: first_slice_off,
                    gpu: slice_w.gpu + first_slice_off as u64,
                    id: None,
                    wrap_id: next_wrap_id(),
                    owned: false,
                    touched: AtomicBool::new(true),
                    lazy: AtomicBool::new(false),
                    backing: None,
                    census_gpu_noted: AtomicBool::new(true),
                },
                None,
                end,
            )
        }
        RunPlan::MachVmCrossSlice { sections, notes, end } => {
            if end <= va {
                return None;
            }
            let run_len = end - run_start;
            let m = super::metal()?;
            crate::pager::span_made(va, end - va, run_start, run_len);
            note_span_made(run_signature(map, run_start, end), run_len);
            let made = wrap_writable(m, run_start, run_len, false)?;
            for sec in &sections {
                alias_pool_census_note_slice_wrap(sec.id());
            }
            register_mach_vm_handles(made.handle, sections);
            for (sid, off, len) in notes {
                alias_pool_census_note_gpu_mach_vm(sid, off, len);
            }
            (
                Wrap {
                    len: run_len,
                    handle: made.handle,
                    base_offset: 0,
                    gpu: made.gpu,
                    id: None,
                    wrap_id: next_wrap_id(),
                    owned: true,
                    touched: AtomicBool::new(true),
                    lazy: AtomicBool::new(false),
                    backing: None,
                    census_gpu_noted: AtomicBool::new(true),
                },
                Some((m, made.handle)),
                end,
            )
        }
        RunPlan::Legacy => {
            let first_wrap = map.get(&run_start)?;
            let (first_handle, first_gpu) = first_wrap.used_resolved()?;
            let first_base = first_wrap.base_offset;
            let mut same_section = !first_wrap.owned && first_handle != 0;
            let mut next_base = first_base + first_wrap.len;
            let mut cur = run_start + first_wrap.len;
            while cur < run_end {
                let Some(next) = map.get(&cur) else { break };
                let Some((next_handle, _)) = next.used_resolved() else { break };
                if next.owned || next_handle != first_handle || next.base_offset != next_base {
                    same_section = false;
                }
                next_base = next.base_offset + next.len;
                cur += next.len;
            }
            let run_len = cur - run_start;
            if cur <= va {
                return None;
            }
            if same_section {
                if alias_pool_census_on() {
                    alias_pool_census_note_gpu_buffer(first_handle, first_base, run_len);
                }
                (
                    Wrap {
                        len: run_len,
                        handle: first_handle,
                        base_offset: first_base,
                        gpu: first_gpu,
                        id: None,
                        wrap_id: next_wrap_id(),
                        owned: false,
                        touched: AtomicBool::new(true),
                        lazy: AtomicBool::new(false),
                        backing: None,
                        census_gpu_noted: AtomicBool::new(true),
                    },
                    None,
                    cur,
                )
            } else {
                let m = super::metal()?;
                // mac (`WINMAC_PAGER_ARENA`): a span over steps, said (the first of them).
                crate::pager::span_made(va, cur - va, run_start, run_len);
                note_span_made(run_signature(map, run_start, cur), run_len);
                let made = wrap_writable(m, run_start, run_len, false)?;
                (
                    Wrap {
                        len: run_len,
                        handle: made.handle,
                        base_offset: 0,
                        gpu: made.gpu,
                        id: None,
                        wrap_id: next_wrap_id(),
                        owned: true,
                        touched: AtomicBool::new(true),
                        lazy: AtomicBool::new(false),
                        backing: None,
                        census_gpu_noted: AtomicBool::new(true),
                    },
                    Some((m, made.handle)),
                    cur,
                )
            }
        }
    };
    let run_len = cur - run_start;
    let existing = {
        let mut spans = SPANS.write().unwrap_or_else(|e| e.into_inner());
        if let Some(key) = find_key(&spans, cur) {
            let w = spans.get_mut(&key).unwrap();
            if w.id.is_none() {
                w.id = super::pages::add_pair(w.gpu, w.len as u64);
            }
            Some(place_of(key.0, w))
        } else if let Some(w) = spans.get_mut(&(run_start, run_len)) {
            if w.id.is_none() {
                w.id = super::pages::add_pair(w.gpu, w.len as u64);
            }
            Some(place_of(run_start, w))
        } else {
            wrap.id = super::pages::add_pair(wrap.gpu, run_len as u64);
            SPAN_MAX.fetch_max(run_len as u64, Ordering::Relaxed);
            let p = place_of(run_start, &wrap);
            if wrap.owned {
                super::one_address::shown_twice(wrap.wrap_id, pieces(map, run_start, run_start + run_len));
                super::given::shown_twice(wrap.wrap_id, wrap.gpu, pieces_given(map, run_start, run_start + run_len));
            }
            spans.insert((run_start, run_len), wrap);
            SPAN_EPOCH.fetch_add(1, Ordering::Release);
            return Some(p);
        }
    };
    if let Some((m, handle)) = new_handle {
        m.release(handle);
        release_mach_vm_handles(handle);
    }
    existing
}

/// mac, diagnostics (`WINMAC_METAL_HITCH_MS`): the physical pages a run of
/// wraps `[start, end)` shows, as a number: the sequence of each wrap's
/// buffer, offset in it and length. Two runs with the same number show the
/// same pages in the same order, wherever they are mapped.
fn run_signature(map: &BTreeMap<usize, Wrap>, start: usize, end: usize) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for (&at, w) in map.range(start..end) {
        let handle = w.current_handle().unwrap_or(at as u64);
        for word in [handle, w.base_offset as u64, w.len as u64] {
            h = (h ^ word).wrapping_mul(0x0000_0100_0000_01b3);
            h ^= h >> 29;
        }
    }
    h
}

/// mac, diagnostics: spans made as buffers of their own, by whether a span
/// over the same physical pages ([`run_signature`]) was made before in this
/// run: never; within 8 frames; within 120; longer ago. Calls and bytes,
/// since the last [`take_span_counts`]. Sizes how much a store of spans kept
/// by their pages would save: each one made is an allocation the residency
/// set takes in, and each one let go one it gives up.
static SPAN_SEEN: Mutex<Option<std::collections::HashMap<u64, u64>>> = Mutex::new(None);
static SPANS_MADE: [[AtomicU64; 2]; 4] = [const { [const { AtomicU64::new(0) }; 2] }; 4];

fn note_span_made(signature: u64, len: usize) {
    let frame = crate::frame::current();
    let mut seen = SPAN_SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let before = seen.get_or_insert_with(Default::default).insert(signature, frame);
    let kind = match before.map(|at| frame.saturating_sub(at)) {
        None => 0,
        Some(0..=8) => 1,
        Some(9..=120) => 2,
        Some(_) => 3,
    };
    SPANS_MADE[kind][0].fetch_add(1, Ordering::Relaxed);
    SPANS_MADE[kind][1].fetch_add(len as u64, Ordering::Relaxed);
}

/// [`SPANS_MADE`], taken: `(calls, bytes)` for spans over pages never spanned
/// before, spanned within 8 frames, within 120, and longer ago.
pub(crate) fn take_span_counts() -> [(u64, u64); 4] {
    std::array::from_fn(|i| (SPANS_MADE[i][0].swap(0, Ordering::Relaxed), SPANS_MADE[i][1].swap(0, Ordering::Relaxed)))
}

/// Spans: one wrap over a run of adjacent wraps, made for ranges that cross
/// wraps (the title's GPU heaps are physical pages the runtime maps one
/// 64 KiB view at a time, each its own wrap, so a buffer there spans many;
/// Metal takes one wrap over adjacent mapped views). Keyed by `(start, len)`
/// so a longer span from the same start never orphans a shorter one;
/// released with the first of their wraps that goes. Changed under `WRAPS`'
/// lock.
static SPANS: RwLock<BTreeMap<(usize, usize), Wrap>> = RwLock::new(BTreeMap::new());
/// The longest span made: one starting further below an address cannot hold it.
static SPAN_MAX: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Default)]
struct CachedWrap {
    start: u64,
    end: u64,
    base_offset: u64,
    base_gpu: u64,
    handle: Handle,
    id: Option<u32>,
    wrap_id: u64,
}

fn persist_wrap_cache() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_PERSIST_WRAP_CACHE"))
}

struct WrapCache {
    active: u32,
    next: usize,
    epoch: u64,
    entries: [CachedWrap; 16],
}

impl WrapCache {
    const fn new() -> Self {
        Self {
            active: 0,
            next: 0,
            epoch: 0,
            entries: [CachedWrap {
                start: 0,
                end: 0,
                base_offset: 0,
                base_gpu: 0,
                handle: 0,
                id: None,
                wrap_id: 0,
            }; 16],
        }
    }
}

thread_local! {
    static WRAP_CACHE: std::cell::RefCell<WrapCache> = const { std::cell::RefCell::new(WrapCache::new()) };
}

/// `WINMAC_METAL_PUMP_WRAP_CACHE=1` (off unless
/// set). A pump looks every address of a batch's commands up in the wraps,
/// each lookup taking the wraps' lock; with the switch it keeps
/// the thread's cache of the last wraps found ([`WrapCacheGuard`]) for the
/// batch, as the heap slots' sync does, under the `BUILDING` it reads anyway.
pub(crate) fn pump_wrap_cache() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_METAL_PUMP_WRAP_CACHE");
        if on {
            tracing::info!("WINMAC_METAL_PUMP_WRAP_CACHE=1: a batch of submissions resolves its addresses with the thread's wrap cache");
        }
        on
    })
}

/// Scoped guard activating the thread-local 8-entry wrap translation cache.
/// Caller MUST hold `BUILDING.read()` for the entire lifetime of this guard
/// (drop this guard before dropping `BUILDING.read()`).
pub(crate) struct WrapCacheGuard;

impl WrapCacheGuard {
    pub(crate) fn enter() -> Self {
        let persist = persist_wrap_cache();
        WRAP_CACHE.with(|c| {
            let mut c = c.borrow_mut();
            if c.active == 0 {
                if persist {
                    let now = move_epoch();
                    if c.epoch != now {
                        c.epoch = now;
                        c.next = 0;
                        for e in &mut c.entries {
                            e.end = 0;
                        }
                    }
                } else {
                    c.next = 0;
                    for e in &mut c.entries {
                        e.end = 0;
                    }
                }
            }
            c.active += 1;
        });
        Self
    }
}

impl Drop for WrapCacheGuard {
    fn drop(&mut self) {
        let persist = persist_wrap_cache();
        WRAP_CACHE.with(|c| {
            let mut c = c.borrow_mut();
            c.active = c.active.saturating_sub(1);
            if !persist && c.active == 0 {
                for e in &mut c.entries {
                    e.end = 0;
                }
            }
        });
    }
}

/// The first address in `[va, va + len)` no wrap
/// holds, found by walking from the wrap holding `va` to the wrap that
/// starts where it ends, and so on; `None` where wraps hold all of it.
/// Where a view of the range is cut short, this is the page a wrap must
/// arrive on for the view to be made whole.
pub(crate) fn first_gap(va: u64, len: u64) -> Option<u64> {
    let map = WRAPS.read().unwrap_or_else(|e| e.into_inner());
    let end = va.saturating_add(len);
    let mut at = va;
    while at < end {
        match map.range(..=at as usize).next_back() {
            Some((&start, w)) if (at as usize) - start < w.len => at = (start + w.len) as u64,
            _ => return Some(at),
        }
    }
    None
}

/// The place of `va`, if it is in a wrap; `len` bytes from it lie in one
/// wrap, or in a span made over the run of adjacent wraps holding them
/// (else counted in [`crossings`], and the place in the first wrap given).
/// When called inside [`collecting`], pins the returned wrap while holding
/// `WRAPS`' read lock so a concurrent `unwrap` cannot bury it first.
pub(crate) fn translate(va: u64, len: u64) -> Option<Place> {
    translate_checked(va, len).map(|(p, _)| p)
}

/// Like [`translate`], also reporting whether the returned `Place` is a single
/// contiguous wrap (safe to range-cache for smaller sub-ranges while
/// `move_epoch` is unchanged) rather than a multi-wrap span.
pub(crate) fn translate_checked(va: u64, len: u64) -> Option<(Place, bool)> {
    translate_checked_source(va, len).map(|(p, is_single, _)| (p, is_single))
}

/// mac (`WINMAC_SLOT_DIRECT`): the place of `[va, va + len)` where one of the wraps this thread found last
/// ([`WrapCacheGuard`]) holds all of it, pinned as [`translate`] pins it; `None` for anything [`translate`] would have
/// to look up. An object that is `pinned` already is not pinned again.
#[inline]
pub(crate) fn translate_held(va: u64, len: u64, pinned: super::Handle) -> Option<Place> {
    let hit = WRAP_CACHE.with(|c| {
        let c = c.borrow();
        if c.active == 0 {
            return None;
        }
        // mac (`WINMAC_FIND_KEPT`): the thread's wraps by page. The slot builders' lock is held: the epoch stands.
        if super::kept::on() {
            return super::kept::wrap(va, len, move_epoch()).filter(|&(_, whole)| whole).map(|(p, _)| p);
        }
        let end_need = va.checked_add(len.max(1))?;
        let limit = if persist_wrap_cache() { 16 } else { 8 };
        let e = c.entries[..limit].iter().find(|e| va >= e.start && end_need <= e.end)?;
        let d = va - e.start;
        Some(Place {
            handle: e.handle,
            offset: e.base_offset + d,
            wrap_offset: d,
            gpu: e.base_gpu + d,
            left: (e.end - va) as usize,
            id: e.id,
            wrap_id: e.wrap_id,
        })
    })?;
    if hit.wrap_id == 0 || hit.handle == 0 {
        return None;
    }
    if hit.handle != pinned {
        collect(hit.handle);
    }
    Some(hit)
}

/// mac (`WINMAC_SLOT_RUN`): counts `n` lookups of address 0 that [`translate`] was spared.
pub(crate) fn count_misses(n: u64) {
    MISSES.fetch_add(n, Ordering::Relaxed);
}

/// The wraps and spans that are `handle` now: start and length, and whether it is a span.
#[cfg(test)]
pub(crate) fn where_for_test(handle: super::Handle) -> Vec<(usize, usize, bool)> {
    let wraps = WRAPS.read().unwrap_or_else(|e| e.into_inner());
    let spans = SPANS.read().unwrap_or_else(|e| e.into_inner());
    wraps
        .iter()
        .filter(|(_, w)| w.handle == handle)
        .map(|(&at, w)| (at, w.len, false))
        .chain(spans.iter().filter(|(_, w)| w.handle == handle).map(|(&(at, _), w)| (at, w.len, true)))
        .collect()
}

/// Where a stream's words or its argument bytes name title memory, by a wrap's or a span's buffer with the offset behind it or by a
/// GPU address in one, that has no mark there ([`super::given`]): the word, or the 8 bytes of the arguments, and the GPU address.
#[cfg(test)]
pub(crate) fn not_noted(words: &[u64], bytes: &[u128]) -> Vec<(&'static str, usize, u64)> {
    let of = |w: &Wrap| (w.handle, w.base_offset as u64, w.gpu, w.len as u64);
    let mut all: Vec<(super::Handle, u64, u64, u64)> = WRAPS.read().unwrap_or_else(|e| e.into_inner()).values().map(of).collect();
    all.extend(SPANS.read().unwrap_or_else(|e| e.into_inner()).values().map(of));
    all.retain(|w| w.0 != 0 && w.2 != 0);
    let addressed = |gpu: u64| all.iter().any(|w| (w.2..w.2 + w.3).contains(&gpu)).then_some(gpu);
    let mut found = Vec::new();
    for (k, &word) in words.iter().enumerate() {
        let next = words.get(k + 1).copied().unwrap_or(0);
        let placed = all.iter().find(|w| w.0 == word && (w.1..w.1 + w.3).contains(&next)).map(|w| w.2 + next - w.1);
        found.extend(placed.or_else(|| addressed(word)).map(|gpu| ("word", k, gpu)));
    }
    let halves = bytes.iter().flat_map(|&unit| [unit as u64, (unit >> 64) as u64]);
    found.extend(halves.enumerate().filter_map(|(k, half)| Some(("argument", k, addressed(half)?))));
    found.retain(|&(.., gpu)| !super::given::marked(gpu));
    found
}

/// From here on nobody was given any title memory that has a buffer now.
#[cfg(test)]
pub(crate) fn forget_marks() {
    let of = |w: &Wrap| (w.gpu, w.len as u64);
    let mut all: Vec<(u64, u64)> = WRAPS.read().unwrap_or_else(|e| e.into_inner()).values().map(of).collect();
    all.extend(SPANS.read().unwrap_or_else(|e| e.into_inner()).values().map(of));
    all.into_iter().filter(|w| w.0 != 0).for_each(|(gpu, len)| super::given::fresh(gpu, len));
}

/// Like [`translate_checked`], also returning `from_tls` as the 3rd tuple field:
/// `true` on a thread-local `WRAP_CACHE` hit, `false` on a `WRAPS.read()` tree lookup.
pub(crate) fn translate_checked_source(va: u64, len: u64) -> Option<(Place, bool, bool)> {
    if va == 0 {
        MISSES.fetch_add(1, Ordering::Relaxed);
        note_miss();
        return None;
    }
    let persist = persist_wrap_cache();
    let keep = super::kept::on();
    if !keep && let Some(hit) = WRAP_CACHE.with(|c| {
        let c = c.borrow();
        if c.active == 0 {
            return None;
        }
        let end_need = va.checked_add(len.max(1))?;
        let limit = if persist { 16 } else { 8 };
        for e in &c.entries[..limit] {
            if e.end != 0 && va >= e.start && end_need <= e.end {
                let d = va - e.start;
                return Some(Place {
                    handle: e.handle,
                    offset: e.base_offset + d,
                    wrap_offset: d,
                    gpu: e.base_gpu + d,
                    left: (e.end - va) as usize,
                    id: e.id,
                    wrap_id: e.wrap_id,
                });
            }
        }
        None
    }) {
        collect(hit.handle);
        return Some((hit, true, true));
    }
    // mac (`WINMAC_FIND_KEPT`): the thread's wraps by page instead; pinned, and only then known to be there still.
    let epoch = if keep { move_epoch() } else { 0 };
    if keep && let Some((hit, whole)) = super::kept::wrap(va, len, epoch) {
        collect(hit.handle);
        if move_epoch() == epoch {
            return Some((hit, whole, true));
        }
    }
    let buffer = if homes_on() { crate::shadow::buffer_holding(va, len) } else { None };
    let map = WRAPS.read().unwrap_or_else(|e| e.into_inner());
    if homes_on()
        && let Some((p, part)) = home(&map, va as usize, len as usize, buffer)
    {
        collect(p.handle);
        if keep {
            super::kept::keep_part(va, &p, part, epoch);
        }
        return Some((p, false, false));
    }
    let place = find(&map, va as usize);
    let mut is_single = true;
    let found = match place {
        Some(p) if (p.left as u64) < len => match span(&map, va as usize, len as usize) {
            Some(span) => {
                is_single = false;
                if homes_on() {
                    adopt(&map, va as usize, va as usize + len as usize, va as usize, &span);
                }
                Some(span)
            }
            None => {
                CROSSINGS.fetch_add(1, Ordering::Relaxed);
                note_miss();
                place
            }
        },
        None => {
            MISSES.fetch_add(1, Ordering::Relaxed);
            note_miss();
            None
        }
        other => other,
    };
    if let Some(p) = found {
        collect(p.handle);
        if is_single && (p.left as u64) >= len && p.wrap_offset <= va && p.wrap_offset <= p.offset && p.wrap_offset <= p.gpu {
            if keep {
                super::kept::keep_wrap(va, &p, epoch);
                return Some((p, true, false));
            }
            WRAP_CACHE.with(|c| {
                let mut c = c.borrow_mut();
                if c.active > 0 {
                    let start = va - p.wrap_offset;
                    let end = va.saturating_add(p.left as u64);
                    let idx = c.next;
                    c.entries[idx] = CachedWrap {
                        start,
                        end,
                        base_offset: p.offset - p.wrap_offset,
                        base_gpu: p.gpu - p.wrap_offset,
                        handle: p.handle,
                        id: p.id,
                        wrap_id: p.wrap_id,
                    };
                    c.next = (idx + 1) & if persist { 15 } else { 7 };
                }
            });
        }
    }
    found.map(|p| (p, is_single, false))
}

/// A span holding `[va, va + len)`: one made already, else one made now
/// over the run of adjacent wraps from the one holding `va` (`None` where a
/// gap breaks the run, or Metal refuses it). Under `WRAPS`' lock (`map`).
fn span(map: &BTreeMap<usize, Wrap>, va: usize, len: usize) -> Option<Place> {
    let end = va.checked_add(len)?;
    let find_span = |spans: &BTreeMap<(usize, usize), Wrap>| -> Option<Place> {
        let max_len = SPAN_MAX.load(Ordering::Relaxed) as usize;
        if len > max_len {
            return None;
        }
        let lowest = end.saturating_sub(max_len);
        let (&(start, _), w) = spans.range((lowest, 0)..=(va, usize::MAX)).rev().find(|&(&(s, l), _)| s + l >= end)?;
        let offset = va - start;
        Some(Place {
            handle: w.handle,
            offset: (w.base_offset + offset) as u64,
            wrap_offset: offset as u64,
            gpu: w.gpu + offset as u64,
            left: w.len - offset,
            id: w.id,
            wrap_id: w.wrap_id,
        })
    };
    {
        let spans = SPANS.read().unwrap_or_else(|e| e.into_inner());
        if let Some(p) = find_span(&spans) {
            return Some(p);
        }
    }
    // The run: wraps each starting where the last ended, up to `end`.
    let (&first, w) = map.range(..=va).next_back()?;
    let mut run_end = first + w.len;
    while run_end < end {
        match map.get(&run_end) {
            Some(next) => run_end += next.len,
            None => return None,
        }
    }
    let run_len = run_end - first;
    // Fast path: all views in the run are consecutive slices of the same
    // physical-section `MTLBuffer` (or same `MachVmSection` slice). Record a
    // virtual span (zero extra Metal wrap, zero residency churn) so unmapping
    // any constituent view still invalidates slots/typed views made from it.
    let (wrap, new_handle) = match classify_run(map, first, run_end) {
        RunPlan::MachVmSingleSlice { section, slice_idx, first_slice_off, notes, end: _ } => {
            let slice_w = section.materialize_slice(slice_idx)?;
            for (sid, off, l) in notes {
                alias_pool_census_note_gpu_mach_vm(sid, off, l);
            }
            (
                Wrap {
                    len: run_len,
                    handle: slice_w.handle,
                    base_offset: first_slice_off,
                    gpu: slice_w.gpu + first_slice_off as u64,
                    id: None,
                    wrap_id: next_wrap_id(),
                    owned: false,
                    touched: AtomicBool::new(true),
                    lazy: AtomicBool::new(false),
                    backing: None,
                    census_gpu_noted: AtomicBool::new(true),
                },
                None,
            )
        }
        RunPlan::MachVmCrossSlice { sections, notes, end: _ } => {
            let m = super::metal()?;
            crate::pager::span_made(va, len, first, run_len);
            note_span_made(run_signature(map, first, run_end), run_len);
            let made = wrap_writable(m, first, run_len, false)?;
            for sec in &sections {
                alias_pool_census_note_slice_wrap(sec.id());
            }
            register_mach_vm_handles(made.handle, sections);
            for (sid, off, l) in notes {
                alias_pool_census_note_gpu_mach_vm(sid, off, l);
            }
            (
                Wrap {
                    len: run_len,
                    handle: made.handle,
                    base_offset: 0,
                    gpu: made.gpu,
                    id: None,
                    wrap_id: next_wrap_id(),
                    owned: true,
                    touched: AtomicBool::new(true),
                    lazy: AtomicBool::new(false),
                    backing: None,
                    census_gpu_noted: AtomicBool::new(true),
                },
                Some((m, made.handle)),
            )
        }
        RunPlan::Legacy => {
            let (first_handle, first_gpu) = w.used_resolved()?;
            let first_base = w.base_offset;
            let mut same_section = !w.owned && first_handle != 0;
            let mut next_base = w.base_offset + w.len;
            let mut cur = first + w.len;
            while cur < end {
                let next = map.get(&cur)?;
                let (next_handle, _) = next.used_resolved()?;
                if next.owned || next_handle != first_handle || next.base_offset != next_base {
                    same_section = false;
                }
                next_base = next.base_offset + next.len;
                cur += next.len;
            }
            if same_section {
                if alias_pool_census_on() {
                    alias_pool_census_note_gpu_buffer(first_handle, first_base, run_len);
                }
                (
                    Wrap {
                        len: run_len,
                        handle: first_handle,
                        base_offset: first_base,
                        gpu: first_gpu,
                        id: None,
                        wrap_id: next_wrap_id(),
                        owned: false,
                        touched: AtomicBool::new(true),
                        lazy: AtomicBool::new(false),
                        backing: None,
                        census_gpu_noted: AtomicBool::new(true),
                    },
                    None,
                )
            } else {
                let m = super::metal()?;
                // mac (`WINMAC_PAGER_ARENA`): a span over steps of the pager's arena, said (the first of them).
                crate::pager::span_made(va, len, first, run_len);
                note_span_made(run_signature(map, first, run_end), run_len);
                let made = wrap_writable(m, first, run_len, false)?;
                (
                    Wrap {
                        len: run_len,
                        handle: made.handle,
                        base_offset: 0,
                        gpu: made.gpu,
                        id: None,
                        wrap_id: next_wrap_id(),
                        owned: true,
                        touched: AtomicBool::new(true),
                        lazy: AtomicBool::new(false),
                        backing: None,
                        census_gpu_noted: AtomicBool::new(true),
                    },
                    Some((m, made.handle)),
                )
            }
        }
    };
    let (w_handle, w_base, w_gpu, w_len, w_wrap_id) = (wrap.handle, wrap.base_offset, wrap.gpu, wrap.len, wrap.wrap_id);
    let existing = {
        let mut spans = SPANS.write().unwrap_or_else(|e| e.into_inner());
        if let Some(p) = find_span(&spans) {
            Some(p)
        } else if let Some(w) = spans.get(&(first, run_len)) {
            let offset = va - first;
            Some(Place {
                handle: w.handle,
                offset: (w.base_offset + offset) as u64,
                wrap_offset: offset as u64,
                gpu: w.gpu + offset as u64,
                left: w.len - offset,
                id: None,
                wrap_id: w.wrap_id,
            })
        } else {
            SPAN_MAX.fetch_max(run_len as u64, Ordering::Relaxed);
            if wrap.owned {
                super::one_address::shown_twice(wrap.wrap_id, pieces(map, first, first + run_len));
                super::given::shown_twice(wrap.wrap_id, wrap.gpu, pieces_given(map, first, first + run_len));
            }
            spans.insert((first, run_len), wrap);
            SPAN_EPOCH.fetch_add(1, Ordering::Release);
            None
        }
    };
    if let Some(p) = existing {
        // Another thread raced and inserted a covering span first; nobody
        // has seen `made.handle` yet, so release it immediately.
        if let Some((m, handle)) = new_handle {
            m.release(handle);
            release_mach_vm_handles(handle);
        }
        return Some(p);
    }
    let offset = va - first;
    Some(Place {
        handle: w_handle,
        offset: (w_base + offset) as u64,
        wrap_offset: offset as u64,
        gpu: w_gpu + offset as u64,
        left: w_len - offset,
        id: None,
        wrap_id: w_wrap_id,
    })
}

/// `WINMAC_METAL_WRAP_FAST=1` (off unless set). A
/// wrap that overlaps none there is releases and changes no wrap, so it does
/// not need [`BUILDING`] for writing: it is added under the wraps' own lock.
/// Every wrap took `BUILDING` for writing, and every heap slot built on a
/// recording thread takes it for reading: while the world streams in (300
/// wraps a second) each recording thread stood 7 ms of a 49 ms frame waiting
/// to read it in `MetalHeap::sync_changed`, a third of the time it had work.
/// A slot that looked for the wrap just before it was added and missed is
/// made again by `wraps_arrived`, or by its own look at the wraps' epoch
/// after it noted the miss.
fn wrap_fast() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_METAL_WRAP_FAST");
        if on {
            tracing::info!("WINMAC_METAL_WRAP_FAST=1: a wrap that overlaps no other is added without the slot builders' lock");
        }
        on
    })
}

/// Whether a wrap of `map` holds a byte of `[at, at + len)`.
fn has_overlap(map: &BTreeMap<usize, Wrap>, at: usize, len: usize) -> bool {
    let end = at.saturating_add(len);
    map.range(at..end).next().is_some() || map.range(..at).next_back().is_some_and(|(&start, w)| start + w.len > at)
}

/// Registers a mapped physical-page view `[at, at + len)` backed by slice
/// `base_offset..base_offset + len` of an already-resident shared Metal buffer
/// `handle` (`gpu` is the slice's GPU address). No `newBufferWithBytesNoCopy`
/// call and no residency-set mutation occur.
pub(crate) fn wrap_slice(at: usize, len: usize, handle: Handle, base_offset: usize, gpu: u64) {
    if super::metal().is_none() || len == 0 || handle == 0 {
        return;
    }
    alias_pool_census_note_mapped(CensusKey::Buffer(handle), base_offset, len);
    let mut fast = wrap_fast();
    loop {
        // mac: without the slot builders' lock while the range overlaps no wrap ([`wrap_fast`]).
        let _building = (!fast).then(|| BUILDING.write().unwrap_or_else(|e| e.into_inner()));
        let mut map = WRAPS.write().unwrap_or_else(|e| e.into_inner());
        if map
            .get(&at)
            .is_some_and(|w| w.len == len && w.handle == handle && w.base_offset == base_offset && w.gpu == gpu)
        {
            return;
        }
        if fast && has_overlap(&map, at, len) {
            // Wraps to release: with the lock, from the start.
            fast = false;
            continue;
        }
        let removed = if fast { Removed::default() } else { remove_in(&mut map, at, len) };
        if !removed.is_empty() {
            drop(map);
            drop(_building);
            finish_removed(removed);
            continue;
        }
        let adj_touched = map.range(..at).next_back().is_some_and(|(&s, w)| s + w.len == at && w.touched.load(Ordering::Acquire))
            || map.get(&at.saturating_add(len)).is_some_and(|w| w.touched.load(Ordering::Acquire));
        // mac (`WINMAC_METAL_ALIAS_LAZY`): a view of a section whose buffer is not resident yet.
        let lazy = section_waits(handle);
        let id = super::pages::added(at as u64, len as u64, gpu, lazy.then_some(handle));
        map.insert(
            at,
            Wrap {
                len,
                handle,
                base_offset,
                gpu,
                id,
                wrap_id: next_wrap_id(),
                owned: false,
                touched: AtomicBool::new(false),
                lazy: AtomicBool::new(lazy),
                backing: None,
                census_gpu_noted: AtomicBool::new(false),
            },
        );
        WRAPPED.fetch_add(len as u64, Ordering::Relaxed);
        WRAP_EPOCH.fetch_add(1, Ordering::Release);
        if adj_touched {
            MOVE_EPOCH.fetch_add(1, Ordering::AcqRel);
        }
        WRAPS_MADE[4][0].fetch_add(1, Ordering::Relaxed);
        WRAPS_MADE[4][1].fetch_add(len as u64, Ordering::Relaxed);
        super::one_address::placed(handle, base_offset, len);
        super::given::placed(gpu, len as u64);
        drop(map);
        drop(_building);
        crate::descriptor::metal::wraps_arrived(at as u64, len as u64);
        return;
    }
}

/// Registers a mapped physical-page view `[at, at + len)` backed by a lazy
/// `MachVmSection` (`WINMAC_METAL_ALIAS_MACH_VM=1`) at byte offset
/// `base_offset..base_offset + len`. Zero `newBufferWithBytesNoCopy:` calls
/// occur until the first GPU lookup or page-table exposure.
pub(crate) fn wrap_mach_vm_slice(at: usize, len: usize, section: Arc<MachVmSection>, base_offset: usize) {
    if super::metal().is_none() || len == 0 {
        return;
    }
    if super::given::on() {
        // (Which buffers show these pages, and where, is known only once each is made.)
        super::given::distrust("mapped pages whose buffers are made late", 0);
    }
    let sid = section.id();
    alias_pool_census_note_mapped(CensusKey::MachVm(sid), base_offset, len);
    let sb = section.slice_bytes();
    let first_slice = base_offset / sb;
    let last_slice = (base_offset + len - 1) / sb;
    let single_slice = first_slice == last_slice;
    let slice_off = base_offset % sb;
    let mut fast = wrap_fast();
    loop {
        let _building = (!fast).then(|| BUILDING.write().unwrap_or_else(|e| e.into_inner()));
        let mut map = WRAPS.write().unwrap_or_else(|e| e.into_inner());
        if map.get(&at).is_some_and(|w| {
            w.len == len
                && w.backing
                    .as_ref()
                    .and_then(|b| b.mach_vm_offset())
                    .is_some_and(|(s, off)| s.id() == sid && off == base_offset)
        }) {
            return;
        }
        if fast && has_overlap(&map, at, len) {
            fast = false;
            continue;
        }
        let removed = if fast { Removed::default() } else { remove_in(&mut map, at, len) };
        if !removed.is_empty() {
            drop(map);
            drop(_building);
            finish_removed(removed);
            continue;
        }
        let adj_touched = map
            .range(..at)
            .next_back()
            .is_some_and(|(&s, w)| s + w.len == at && w.is_gpu_touched())
            || map.get(&at.saturating_add(len)).is_some_and(Wrap::is_gpu_touched);
        let (backing, owned, wrap_base_off) = if single_slice {
            (
                Arc::new(LazyBacking::new_mach_vm_single_slice(
                    section.clone(),
                    first_slice,
                    slice_off,
                    len,
                )),
                false,
                slice_off,
            )
        } else {
            (
                Arc::new(LazyBacking::new_mach_vm_cross_slice(
                    section.clone(),
                    base_offset,
                    len,
                )),
                true,
                0,
            )
        };
        let id = super::pages::added_lazy(at as u64, len as u64, backing.clone());
        map.insert(
            at,
            Wrap {
                len,
                handle: 0,
                base_offset: wrap_base_off,
                gpu: 0,
                id,
                wrap_id: next_wrap_id(),
                owned,
                touched: AtomicBool::new(false),
                lazy: AtomicBool::new(true),
                backing: Some(backing),
                census_gpu_noted: AtomicBool::new(true),
            },
        );
        WRAPPED.fetch_add(len as u64, Ordering::Relaxed);
        WRAP_EPOCH.fetch_add(1, Ordering::Release);
        if adj_touched {
            MOVE_EPOCH.fetch_add(1, Ordering::AcqRel);
        }
        WRAPS_MADE[4][0].fetch_add(1, Ordering::Relaxed);
        WRAPS_MADE[4][1].fetch_add(len as u64, Ordering::Relaxed);
        drop(map);
        drop(_building);
        crate::descriptor::metal::wraps_arrived(at as u64, len as u64);
        return;
    }
}

/// mac, diagnostics: wraps made that are buffers of their own (each one an
/// allocation added to the residency set), by who asked: the title's commits
/// (`crate::title_memory_committed`), mapped views of physical pages that
/// are not slices of a Metal-backed section (`crate::physical_runs::mapped`),
/// the lists' own memory, others; calls and bytes, since the last
/// [`take_wrap_counts`]. And the mapped views that are slices (no allocation).
static WRAPS_MADE: [[AtomicU64; 2]; 5] = [const { [const { AtomicU64::new(0) }; 2] }; 5];

/// [`WRAPS_MADE`], taken: `(calls, bytes)` for commits, mapped views, lists,
/// others and slices.
pub(crate) fn take_wrap_counts() -> [(u64, u64); 5] {
    std::array::from_fn(|i| (WRAPS_MADE[i][0].swap(0, Ordering::Relaxed), WRAPS_MADE[i][1].swap(0, Ordering::Relaxed)))
}

/// Wraps `len` bytes of committed memory at `at` (page-aligned), unless a
/// wrap already starts there with that length. Ranges overlapping older
/// wraps replace them (the memory was released and committed again).
#[track_caller]
pub(crate) fn wrap(at: usize, len: usize) {
    let Some(m) = super::metal() else { return };
    if len == 0 {
        return;
    }
    let asked = std::panic::Location::caller().file();
    let who = if asked.ends_with("lib.rs") {
        0
    } else if asked.ends_with("physical_runs.rs") {
        1
    } else if asked.contains("list") {
        2
    } else {
        3
    };
    // mac: a large commit of the title's as steps that are resident once
    // used (`lazy_residency`).
    if who == 0 && len >= LAZY_MIN && lazy_residency() {
        SPLIT.lock().unwrap_or_else(|e| e.into_inner()).insert(at, len);
        for (from, bytes) in steps_of_commit(at, len, lazy_step()) {
            wrap_range(m, from, bytes, who, true);
        }
        return;
    }
    wrap_range(m, at, len, who, false);
}

/// mac (`WINMAC_PAGER_ARENA`, `crate::pager`): a step of the pager's arena,
/// committed just now, wrapped; with `lazy` as a step of a large commit is:
/// not resident until used, where `WINMAC_METAL_LAZY_RESIDENCY` is on.
pub(crate) fn wrap_step(at: usize, len: usize, lazy: bool) {
    let Some(m) = super::metal() else { return };
    wrap_range(m, at, len, 0, lazy && lazy_residency());
}

/// mac (`WINMAC_METAL_ALIAS_OWN`, [`super::poolheap::own`]): the title's alias pool `[at, at + len)`, committed whole, as steps
/// that are resident once used, like those of a large commit ([`wrap`]), whatever `WINMAC_METAL_LAZY_RESIDENCY` says: most of
/// it is never used.
pub(crate) fn wrap_own(at: usize, len: usize) {
    let Some(m) = super::metal() else { return };
    const STEP: usize = 4 << 20;
    SPLIT.lock().unwrap_or_else(|e| e.into_inner()).insert(at, len);
    for (from, bytes) in steps_of_commit(at, len, STEP) {
        wrap_range(m, from, bytes, 0, true);
    }
}

/// The wraps in `[at, at + len)`, by start and length: for tests.
pub(crate) fn wraps_in(at: usize, len: usize) -> Vec<(usize, usize)> {
    let map = WRAPS.read().unwrap_or_else(|e| e.into_inner());
    map.range(..at + len).filter(|&(&s, w)| s + w.len > at).map(|(&s, w)| (s, w.len)).collect()
}

/// mac: for a fault's report ([`crate::fault_report`]): whether the GPU can reach the title address `va` (`None`: the tables
/// are in use right now). It can where a buffer over it is resident, and one of the title's own pages is from its first use on.
/// A view of a physical section counts as reached: the section may be resident for another view.
pub(crate) fn gpu_reaches(va: usize) -> Option<bool> {
    let (wraps, spans) = (crate::fault_report::free(WRAPS.try_read())?, crate::fault_report::free(SPANS.try_read())?);
    let holds = |at: usize, w: &Wrap| va.wrapping_sub(at) < w.len;
    let unused = |w: &Wrap| w.owned && w.is_lazy_unresident() && w.backing.as_ref().is_none_or(|b| b.is_lazy_step());
    let wrapped = wraps.range(..=va).next_back().is_some_and(|(&at, w)| holds(at, w) && !unused(w));
    Some(wrapped || spans.iter().any(|(&(at, _), w)| holds(at, w)))
}

/// mac (`crate::pager`): whether the wrap that starts at `at` is one, and
/// its buffer still not resident (nothing has handed it to GPU work).
pub(crate) fn step_waits(at: usize) -> bool {
    WRAPS.read().unwrap_or_else(|e| e.into_inner()).get(&at).is_some_and(Wrap::is_lazy_unresident)
}

/// [`wrap`]'s one range; `lazy`: its buffer is not resident until used.
fn wrap_range(m: &super::Metal, at: usize, len: usize, who: usize, lazy: bool) {
    let mut fast = wrap_fast();
    loop {
        // mac: without the slot builders' lock while the range overlaps no wrap ([`wrap_fast`]).
        let _building = (!fast).then(|| BUILDING.write().unwrap_or_else(|e| e.into_inner()));
        let mut map = WRAPS.write().unwrap_or_else(|e| e.into_inner());
        if map.get(&at).is_some_and(|w| w.len == len) {
            return;
        }
        if fast && has_overlap(&map, at, len) {
            // Wraps to release: with the lock, from the start.
            fast = false;
            continue;
        }
        // Remove any overlapping wraps before waiting for the GPU so no new
        // submission or heap mirror can pick them up while we drain.
        let removed = if fast { Removed::default() } else { remove_in(&mut map, at, len) };
        if !removed.is_empty() {
            drop(map);
            drop(_building);
            finish_removed(removed);
            continue;
        }
        if lazy && lazy_mat_on() {
            let adj_touched = map
                .range(..at)
                .next_back()
                .is_some_and(|(&s, prev)| s + prev.len == at && prev.is_gpu_touched())
                || map.get(&at.saturating_add(len)).is_some_and(Wrap::is_gpu_touched);
            LAZY[0].fetch_add(1, Ordering::Relaxed);
            LAZY[3].fetch_add(len as u64, Ordering::Relaxed);
            let backing = Arc::new(LazyBacking::new(at, len));
            let id = super::pages::added_lazy(at as u64, len as u64, backing.clone());
            map.insert(
                at,
                Wrap {
                    len,
                    handle: 0,
                    base_offset: 0,
                    gpu: 0,
                    id,
                    wrap_id: next_wrap_id(),
                    owned: true,
                    touched: AtomicBool::new(false),
                    lazy: AtomicBool::new(true),
                    backing: Some(backing),
                    census_gpu_noted: AtomicBool::new(false),
                },
            );
            WRAPPED.fetch_add(len as u64, Ordering::Relaxed);
            WRAP_EPOCH.fetch_add(1, Ordering::Release);
            if adj_touched {
                MOVE_EPOCH.fetch_add(1, Ordering::AcqRel);
            }
            WRAPS_MADE[who][0].fetch_add(1, Ordering::Relaxed);
            WRAPS_MADE[who][1].fetch_add(len as u64, Ordering::Relaxed);
            drop(map);
            drop(_building);
            crate::descriptor::metal::wraps_arrived(at as u64, len as u64);
            return;
        }
        let wrapped = match wrap_writable(m, at, len, lazy) {
            Some(w) => {
                let adj_touched = map.range(..at).next_back().is_some_and(|(&s, prev)| s + prev.len == at && prev.touched.load(Ordering::Acquire))
                    || map.get(&at.saturating_add(len)).is_some_and(|next| next.touched.load(Ordering::Acquire));
                if lazy {
                    LAZY[0].fetch_add(1, Ordering::Relaxed);
                    LAZY[3].fetch_add(len as u64, Ordering::Relaxed);
                }
                let id = super::pages::added(at as u64, len as u64, w.gpu, lazy.then_some(w.handle));
                let wrap_id = next_wrap_id();
                if who == 1 {
                    // A view of pages the title may see elsewhere too, each view with a buffer of its own.
                    super::one_address::shown_twice(wrap_id, std::iter::once((w.handle, 0, len)));
                    // (Which other views show the same pages is not known here. No title has had one so far.)
                    if super::given::on() {
                        super::given::distrust("a mapped view with a buffer of its own", w.gpu);
                    }
                }
                map.insert(
                    at,
                    Wrap {
                        len,
                        handle: w.handle,
                        base_offset: 0,
                        gpu: w.gpu,
                        id,
                        wrap_id,
                        owned: true,
                        touched: AtomicBool::new(false),
                        lazy: AtomicBool::new(lazy),
                        backing: None,
                        census_gpu_noted: AtomicBool::new(false),
                    },
                );
                WRAPPED.fetch_add(len as u64, Ordering::Relaxed);
                WRAP_EPOCH.fetch_add(1, Ordering::Release);
                if adj_touched {
                    MOVE_EPOCH.fetch_add(1, Ordering::AcqRel);
                }
                WRAPS_MADE[who][0].fetch_add(1, Ordering::Relaxed);
                WRAPS_MADE[who][1].fetch_add(len as u64, Ordering::Relaxed);
                true
            }
            None => {
                if REFUSED.fetch_add(1, Ordering::Relaxed) == 0 {
                    tracing::warn!(at = format_args!("{at:#x}"), len, "metal: title memory could not be wrapped");
                }
                false
            }
        };
        drop(map);
        drop(_building);
        if wrapped {
            steps_made(at, len);
            crate::descriptor::metal::wraps_arrived(at as u64, len as u64);
        }
        return;
    }
}

/// Releases every wrap that overlaps `[at, at + len)` (`len` 0: the wrap
/// starting at `at`). Before the memory is released or unmapped.
///
/// The GPU runs behind the title: work submitted before the title unmaps
/// memory may not have run yet, and it reaches the memory's physical pages
/// through the wrap, which the title may map elsewhere next for its own
/// data. So everything submitted runs first. On the D3D12 path such writes
/// land in copies of title memory instead.
/// Materializes any unmaterialized `LazyBacking` steps overlapping `[at, at + len)`
/// as deferred (unresident) `MTLBuffer`s right before `mach_vm_remap` overwrites
/// sub-pages with `IOGPU` memory (`crate::alias`), so `newBufferWithBytesNoCopy:`
/// runs while `[step_va, step_va + step_len)` is still homogeneous anonymous VM
/// (100% identical to stock `wrap_deferred` timing, `0` refused wraps).
pub(crate) fn pre_remap_materialize(at: usize, len: usize) {
    if len == 0 || super::metal().is_none() {
        return;
    }
    let end = at.saturating_add(len);
    let backings: Vec<Arc<LazyBacking>> = {
        let map = WRAPS.read().unwrap_or_else(|e| e.into_inner());
        map.range(..end)
            .rev()
            .take_while(|&(&start, w)| start + w.len > at)
            .filter_map(|(_, w)| {
                let b = w.backing.as_ref()?;
                (b.is_lazy_step() && b.whole.get().is_none()).then(|| b.clone())
            })
            .collect()
    };
    for b in backings {
        let _ = b.materialize_deferred_pre_remap();
    }
}

/// Runs `body` over `[at, at + len)` with every committed page temporarily writable so Metal
/// maps the pages read-write in the GPU MMU even when the write watch currently guards them
/// read-only. When `guard_watch` is `true`, synchronizes with `watch::keep_writable_for_wrap`
/// first so `VirtualQuery` never captures watch's `PAGE_READONLY` and never slams
/// `PAGE_READONLY` back onto live concurrent `watch::writing` or fault-opened pages on restore.
pub(crate) fn with_writable_pages<T>(at: usize, len: usize, guard_watch: bool, body: impl FnOnce() -> T) -> T {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READWRITE, PAGE_READWRITE, VirtualProtect, VirtualQuery,
    };
    let _keep_rw = if guard_watch {
        Some(crate::watch::keep_writable_for_wrap(at, len))
    } else {
        None
    };
    let end = at.saturating_add(len);
    let mut changed = Vec::new();
    let mut here = at;
    while here < end {
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a query of our own address space.
        if unsafe { VirtualQuery(here as *const _, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) } == 0 {
            break;
        }
        let region_end = (info.BaseAddress as usize + info.RegionSize).min(end);
        if info.State == MEM_COMMIT && info.Protect != PAGE_READWRITE && info.Protect != PAGE_EXECUTE_READWRITE {
            let mut old = 0;
            // SAFETY: committed title memory, given its protection back below.
            if unsafe { VirtualProtect(here as *const _, region_end - here, PAGE_READWRITE, &mut old) } != 0 {
                changed.push((here, region_end - here, old));
            }
        }
        here = region_end.max(here + 1);
    }
    let out = body();
    // Every `watch`-guarded page was already opened to `PAGE_READWRITE` by `_keep_rw` before
    // `VirtualQuery` above (and held in `g.busy` so `watch::take` cannot re-protect it), so
    // `changed` is empty for watch-managed memory and this loop only restores non-watch protections.
    for (from, bytes, old) in changed {
        let mut was = 0;
        // SAFETY: as above.
        unsafe { VirtualProtect(from as *const _, bytes, old, &mut was) };
        // Any CPU write that landed while the page was temporarily read-write
        // did not fault into `watch`; mark trackers over the range dirty.
        crate::watch::notify_written(from, bytes);
    }
    out
}

/// Wraps `[at, at + len)` of title memory for the GPU with every page
/// temporarily writable so Metal maps the pages read-write in the GPU MMU
/// even when the write watch currently guards them read-only.
fn wrap_writable(m: &super::Metal, at: usize, len: usize, lazy: bool) -> Option<super::Wrapped> {
    with_writable_pages(at, len, true, || {
        if lazy { m.wrap_deferred(at as *const u8, len) } else { m.wrap(at as *const u8, len) }
    })
    .inspect(|made| super::given::fresh(made.gpu, len as u64))
}

/// Taken shared while a heap slot is built from title memory (the wrap
/// found, its texture buffer made or reused, the slot noted as made from
/// it: `descriptor::metal`), and exclusively before wraps are released, so
/// that a release cannot fall between those steps. One did: it left a slot
/// with a texture buffer whose buffer had left the residency set, and the
/// GPU faulted on it (deterministic per run, never alone in a test).
pub(crate) static BUILDING: super::gate::Gate = super::gate::Gate::new();

/// Whether `[at, at + len)` is wholly covered by one or more contiguous live
/// wraps in `map`, without marking any wrap as GPU-touched (`Wrap::used`).
fn wraps_cover(map: &BTreeMap<usize, Wrap>, at: usize, len: usize) -> bool {
    if len == 0 {
        return true;
    }
    let Some(end) = at.checked_add(len) else {
        return false;
    };
    let Some((&first, w)) = map.range(..=at).next_back() else {
        return false;
    };
    if at - first >= w.len {
        return false;
    }
    let Some(mut run_end) = first.checked_add(w.len) else {
        return false;
    };
    if run_end >= end {
        return true;
    }
    for (&next_start, next_w) in map.range(run_end..end) {
        if next_start != run_end {
            return false;
        }
        let Some(next_end) = next_start.checked_add(next_w.len) else {
            return false;
        };
        run_end = next_end;
        if run_end >= end {
            return true;
        }
    }
    false
}

/// Runs `f` with a raw pointer to `[at, at + len)` while holding [`BUILDING`]'s
/// read lock when `[at, at + len)` is wholly covered by one or more contiguous
/// live wraps in [`WRAPS`].
///
/// Every unmap/decommit/detach path (`unwrap`, `unwrap_deferred`,
/// `unwrap_deferred_batch`) takes `BUILDING.write()` and removes the wrap(s)
/// from `WRAPS` before detaching or freeing the virtual pages, so `[at, at + len)`
/// stays mapped and readable for the duration of `f` with zero kernel syscalls.
/// Callers must access the pointer via raw unaligned/copy reads rather than
/// creating `&[u8]` references, because title CPU threads may concurrently
/// mutate neighboring bytes in the same wrap.
pub(crate) fn with_wrapped_ptr<R>(at: usize, len: usize, f: impl FnOnce(*const u8, usize) -> R) -> Option<R> {
    if len == 0 {
        return Some(f(std::ptr::NonNull::<u8>::dangling().as_ptr(), 0));
    }
    at.checked_add(len)?;
    let _building = BUILDING.read().unwrap_or_else(|e| e.into_inner());
    {
        let map = WRAPS.read().unwrap_or_else(|e| e.into_inner());
        if !wraps_cover(&map, at, len) {
            return None;
        }
    }
    Some(f(at as *const u8, len))
}

/// Metal objects over title memory that went (wraps, spans, their texture
/// buffers), with the frame they went in: lists the title recorded before
/// and submits after may still name them (copies, root views, vertex and
/// index buffers, indirect arguments take their GPU addresses when
/// recorded), so they are released only a few frames on, once the GPU has
/// run everything submitted by then.
static GRAVE: Mutex<VecDeque<(u64, Gone)>> = Mutex::new(VecDeque::new());

/// What [`GRAVE`] keeps: a Metal object, or memory of ours to free.
enum Gone {
    Object(super::Handle),
    Memory(usize),
}

/// Frames a gone object waits before its release.
const GRAVE_FRAMES: u64 = 4;

/// Releases `handle` once no list may still name it ([`GRAVE`]).
pub(crate) fn bury(handle: super::Handle) {
    if handle == 0 {
        return;
    }
    // Named by a recorded segment or in-flight submission: released once none does.
    {
        let mut state = PIN_STATE.lock().unwrap_or_else(|e| e.into_inner());
        let state = state.get_or_insert_with(PinState::default);
        if state.counts.contains_key(&handle) {
            state.buried.insert(handle);
            return;
        }
    }
    GRAVE.lock().unwrap_or_else(|e| e.into_inner()).push_back((crate::frame::current(), Gone::Object(handle)));
}

/// Releases a texture buffer view over title memory once no list may still name it.
pub(crate) fn bury_view(handle: super::Handle) {
    bury(handle);
}

/// Releases a wrap or span once no list may still name it.
fn bury_wrap(w: &Wrap) {
    if let Some(h) = w.current_handle() {
        bury(h);
    }
}

/// Frees memory of ours at `at` (a `VirtualAlloc`) once no list may still
/// read it, as [`bury`] releases objects.
pub(crate) fn bury_memory(at: *mut u8) {
    GRAVE.lock().unwrap_or_else(|e| e.into_inner()).push_back((crate::frame::current(), Gone::Memory(at as usize)));
}

fn metal_fast_pins() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("WINMAC_METAL_FAST_PINS"))
}

#[derive(Default)]
struct PinHandleHasher(u64);

impl std::hash::Hasher for PinHandleHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
        }
    }

    #[inline]
    fn write_u64(&mut self, n: u64) {
        self.0 = (n ^ (n >> 29)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

type PinBuildHasher = std::hash::BuildHasherDefault<PinHandleHasher>;

enum PinCounts {
    Std(std::collections::HashMap<super::Handle, u32>),
    Fast(std::collections::HashMap<super::Handle, u32, PinBuildHasher>),
}

impl Default for PinCounts {
    fn default() -> Self {
        if metal_fast_pins() {
            Self::Fast(std::collections::HashMap::with_hasher(Default::default()))
        } else {
            Self::Std(std::collections::HashMap::new())
        }
    }
}

impl PinCounts {
    #[inline]
    fn contains_key(&self, h: &super::Handle) -> bool {
        match self {
            Self::Std(m) => m.contains_key(h),
            Self::Fast(m) => m.contains_key(h),
        }
    }

    #[inline]
    fn inc(&mut self, h: super::Handle) {
        match self {
            Self::Std(m) => *m.entry(h).or_default() += 1,
            Self::Fast(m) => *m.entry(h).or_default() += 1,
        }
    }

    #[inline]
    fn dec_removed(&mut self, h: &super::Handle) -> bool {
        match self {
            Self::Std(m) => {
                if let Some(n) = m.get_mut(h) {
                    *n -= 1;
                    if *n == 0 {
                        m.remove(h);
                        return true;
                    }
                }
                false
            }
            Self::Fast(m) => {
                if let Some(n) = m.get_mut(h) {
                    *n -= 1;
                    if *n == 0 {
                        m.remove(h);
                        return true;
                    }
                }
                false
            }
        }
    }

    #[inline]
    fn len(&self) -> usize {
        match self {
            Self::Std(m) => m.len(),
            Self::Fast(m) => m.len(),
        }
    }
}

enum PinSet {
    Std(std::collections::HashSet<super::Handle>),
    Fast(std::collections::HashSet<super::Handle, PinBuildHasher>),
}

enum PinSetDrain<'a> {
    Std(std::collections::hash_set::Drain<'a, super::Handle>),
    Fast(std::collections::hash_set::Drain<'a, super::Handle>),
}

impl Iterator for PinSetDrain<'_> {
    type Item = super::Handle;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Std(d) => d.next(),
            Self::Fast(d) => d.next(),
        }
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        match self {
            Self::Std(d) => d.size_hint(),
            Self::Fast(d) => d.size_hint(),
        }
    }
}

impl Default for PinSet {
    fn default() -> Self {
        if metal_fast_pins() {
            Self::Fast(std::collections::HashSet::with_hasher(Default::default()))
        } else {
            Self::Std(std::collections::HashSet::new())
        }
    }
}

impl PinSet {
    #[inline]
    fn is_empty(&self) -> bool {
        match self {
            Self::Std(s) => s.is_empty(),
            Self::Fast(s) => s.is_empty(),
        }
    }

    #[inline]
    fn insert(&mut self, h: super::Handle) -> bool {
        match self {
            Self::Std(s) => s.insert(h),
            Self::Fast(s) => s.insert(h),
        }
    }

    #[inline]
    fn remove(&mut self, h: &super::Handle) -> bool {
        match self {
            Self::Std(s) => s.remove(h),
            Self::Fast(s) => s.remove(h),
        }
    }

    #[inline]
    fn drain(&mut self) -> PinSetDrain<'_> {
        match self {
            Self::Std(s) => PinSetDrain::Std(s.drain()),
            Self::Fast(s) => PinSetDrain::Fast(s.drain()),
        }
    }

    #[inline]
    fn len(&self) -> usize {
        match self {
            Self::Std(s) => s.len(),
            Self::Fast(s) => s.len(),
        }
    }
}

/// Objects lists or in-flight submissions still name, under one lock so
/// `bury`, `Pins::drop` and `reap` cannot race between pin counts and the
/// buried set.
#[derive(Default)]
struct PinState {
    counts: PinCounts,
    buried: PinSet,
}

static PIN_STATE: Mutex<Option<PinState>> = Mutex::new(None);

/// The objects one recorded segment or in-flight submission names (wraps
/// and spans), each pinned once until dropped.
#[derive(Default)]
pub(crate) struct Pins {
    handles: PinSet,
    /// True if any `translate` / `translate_root_view` missed or crossed a gap
    /// during this `collecting` scope.
    pub(crate) had_miss: bool,
    /// mac: as `had_miss`, but for what heap slots show ([`of_slots`]).
    pub(crate) own_miss: bool,
    /// mac: the thread makes heap slots now ([`of_slots`]).
    slots: bool,
}

impl Pins {
    /// Merges pins already acquired in `other` into `self`, releasing
    /// duplicate pin counts.
    pub(crate) fn extend_from(&mut self, mut other: Pins) {
        self.had_miss |= other.had_miss;
        self.own_miss |= other.own_miss;
        if other.handles.is_empty() {
            return;
        }
        let mut duplicates = Vec::new();
        for h in other.handles.drain() {
            if !self.handles.insert(h) {
                duplicates.push(h);
            }
        }
        if !duplicates.is_empty() {
            unpin_handles(duplicates);
        }
    }
}

fn unpin_handles(handles: impl IntoIterator<Item = super::Handle>) {
    let mut to_grave = Vec::new();
    {
        let mut state = PIN_STATE.lock().unwrap_or_else(|e| e.into_inner());
        let state = state.get_or_insert_with(PinState::default);
        for h in handles {
            if state.counts.dec_removed(&h) && state.buried.remove(&h) {
                to_grave.push(h);
            }
        }
    }
    if to_grave.is_empty() {
        return;
    }
    let frame = crate::frame::current();
    let mut grave = GRAVE.lock().unwrap_or_else(|e| e.into_inner());
    for h in to_grave {
        grave.push_back((frame, Gone::Object(h)));
    }
}

#[cfg(any(test, feature = "slotprobe"))]
impl Pins {
    /// The handles pinned, in order.
    pub(crate) fn handles(&self) -> Vec<super::Handle> {
        let mut all: Vec<super::Handle> = match &self.handles {
            PinSet::Std(s) => s.iter().copied().collect(),
            PinSet::Fast(s) => s.iter().copied().collect(),
        };
        all.sort_unstable();
        all
    }
}

impl Drop for Pins {
    fn drop(&mut self) {
        if !self.handles.is_empty() {
            unpin_handles(self.handles.drain());
        }
    }
}

thread_local! {
    /// Wraps `translate` pinned while a list records or resolves (`collecting`).
    static SINK: std::cell::RefCell<Option<Pins>> = const { std::cell::RefCell::new(None) };
}

/// Runs `f`, returning with its result the wraps and spans `translate`
/// found and pinned meanwhile on this thread.
pub(crate) fn collecting<R>(f: impl FnOnce() -> R) -> (R, Pins) {
    let mut pins = Pins::default();
    let r = collecting_into(&mut pins, f);
    (r, pins)
}

/// Runs `f`, pinning wraps and spans `translate` finds directly into `pins`
/// so handles already pinned by the current segment skip `PIN_STATE` entirely.
pub(crate) fn collecting_into<R>(pins: &mut Pins, f: impl FnOnce() -> R) -> R {
    struct Guard<'a> {
        dst: &'a mut Pins,
        outer: Option<Pins>,
    }
    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            if let Some(p) = SINK.with(|s| std::mem::replace(&mut *s.borrow_mut(), self.outer.take())) {
                *self.dst = p;
            }
        }
    }
    let taken = std::mem::take(pins);
    let outer = SINK.with(|s| s.borrow_mut().replace(taken));
    let _guard = Guard { dst: pins, outer };
    f()
}

fn note_miss() {
    SINK.with(|s| {
        if let Some(pins) = s.borrow_mut().as_mut() {
            pins.had_miss = true;
            pins.own_miss |= !pins.slots;
        }
    });
}

/// mac (`WINMAC_SLOT_LATE`): runs `f`, which makes heap slots: an address it does not find is what a slot shows, not one
/// that a command recorded meanwhile names ([`Pins::own_miss`]).
pub(crate) fn of_slots<R>(f: impl FnOnce() -> R) -> R {
    if crate::descriptor::metal::late_set() == crate::descriptor::metal::Late::Off {
        return f();
    }
    let slots = |on: bool| SINK.with(|s| s.borrow_mut().as_mut().map(|pins| std::mem::replace(&mut pins.slots, on)));
    let before = slots(true);
    let r = f();
    if let Some(before) = before {
        slots(before);
    }
    r
}

/// Returns `true` if this thread is currently inside [`collecting`] / [`collecting_into`].
#[inline]
pub(crate) fn is_collecting() -> bool {
    SINK.with(|s| s.borrow().is_some())
}

/// mac: pins `handle` as [`translate`] does when it finds it (a slot written from a kept buffer entry, which skips
/// the lookup).
pub(crate) fn pin(handle: super::Handle) {
    collect(handle);
}

fn collect(handle: super::Handle) {
    if handle == 0 {
        return;
    }
    SINK.with(|s| {
        if let Some(pins) = s.borrow_mut().as_mut()
            && pins.handles.insert(handle)
        {
            let mut state = PIN_STATE.lock().unwrap_or_else(|e| e.into_inner());
            let state = state.get_or_insert_with(PinState::default);
            state.counts.inc(handle);
        }
    });
}

/// Each present's frame and the serial submitted by then, oldest first.
static PRESENTS: Mutex<VecDeque<(u64, u64)>> = Mutex::new(VecDeque::new());

/// Page-table ids removed from unmapped wraps whose GPU work has not yet
/// completed: freed once their submission token has finished on the GPU so no
/// in-flight shader can read a reused pair slot.
static DEFERRED_IDS: Mutex<VecDeque<(u64, Vec<u32>)>> = Mutex::new(VecDeque::new());

fn drain_deferred_ids() {
    super::queue::advance_finished_tokens();
    let mut ready = Vec::new();
    {
        let mut q = DEFERRED_IDS.lock().unwrap_or_else(|e| e.into_inner());
        while q.front().is_some_and(|(token, _)| super::queue::token_finished(*token)) {
            if let Some((_, ids)) = q.pop_front() {
                ready.extend(ids);
            }
        }
    }
    if !ready.is_empty() {
        super::pages::free_ids(&ready);
    }
}

/// The newest frame all of whose submitted work the GPU has run, as [`reap`]
/// last found it (0 before any has).
static FINISHED: AtomicU64 = AtomicU64::new(0);

/// The newest frame all of whose submitted work the GPU has run: what was
/// submitted in it or before it (an upload, say) has been done, and any list
/// that has not run yet was submitted after it.
pub(crate) fn finished_frame() -> u64 {
    FINISHED.load(Ordering::Relaxed)
}

/// Once a frame: releases what went [`GRAVE_FRAMES`] frames or more before
/// a frame whose submitted work the GPU has run (it runs frames behind:
/// waiting for all of it to be done, the grave never emptied).
pub(crate) fn reap(frame: u64, last_serial: u64) {
    // mac (`WINMAC_METAL_GOVERNOR`): the device's memory, looked at once a frame; past its target the pass runs
    // without waiting for its turn.
    let for_target = super::governor::look(frame) | super::tight::frame(frame);
    if (frame.is_multiple_of(15) || for_target) && frame > 0 {
        super::texture::evict_unused(frame);
    }
    let Some(m) = super::metal() else { return };
    let done = m.completed();
    drain_deferred_ids();
    // The newest present whose work has all run.
    let mut finished = None;
    {
        let mut presents = PRESENTS.lock().unwrap_or_else(|e| e.into_inner());
        presents.push_back((frame, last_serial));
        while presents.front().is_some_and(|&(_, serial)| serial <= done) {
            finished = presents.pop_front().map(|(f, _)| f);
        }
    }
    let Some(finished) = finished else { return };
    FINISHED.store(finished, Ordering::Relaxed);
    if cold_reap_on() && should_run_cold_reap(frame, COLD_REAP_DONE.load(Ordering::Acquire)) {
        reap_cold_steps(m, frame);
    }
    let mut popped = Vec::new();
    {
        let mut grave = GRAVE.lock().unwrap_or_else(|e| e.into_inner());
        while grave.front().is_some_and(|&(at, _)| at + GRAVE_FRAMES <= finished) {
            if let Some((_, item)) = grave.pop_front() {
                popped.push(item);
            }
        }
    }
    if popped.is_empty() {
        return;
    }
    let mut objects = Vec::new();
    let mut memories = Vec::new();
    for item in popped {
        match item {
            Gone::Object(h) => objects.push(h),
            Gone::Memory(at) => memories.push(at),
        }
    }
    // Never release a handle that is still pinned; move it to `buried` so
    // it returns to the grave once its last pin drops.
    if !objects.is_empty() {
        let mut state = PIN_STATE.lock().unwrap_or_else(|e| e.into_inner());
        let state = state.get_or_insert_with(PinState::default);
        objects.retain(|&h| {
            if state.counts.contains_key(&h) {
                state.buried.insert(h);
                false
            } else {
                true
            }
        });
    }
    if !objects.is_empty() {
        let mut seen = RESIDENT_BY_PAGES.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(set) = seen.as_mut() {
            for &handle in &objects {
                set.remove(&handle);
            }
        }
    }
    for handle in objects {
        m.release(handle);
        release_mach_vm_handles(handle);
    }
    for at in memories {
        // SAFETY: memory of ours, no longer read.
        unsafe { windows_sys::Win32::System::Memory::VirtualFree(at as *mut _, 0, windows_sys::Win32::System::Memory::MEM_RELEASE) };
    }
}

/// Pure eligibility predicate for post-boot cold 32 MiB wrap-step reaping (`WINMAC_WRAP_COLD_REAP=1`).
fn is_cold_reap_candidate(
    w: &Wrap,
    resident_by_pages: bool,
    pinned: bool,
    has_span: bool,
    skipped: bool,
) -> bool {
    w.owned
        && w.base_offset == 0
        && (w.len == LAZY_STEP || w.len == lazy_step())
        && w.handle != 0
        && w.backing.is_none()
        && !w.touched.load(Ordering::Acquire)
        && w.lazy.load(Ordering::Acquire)
        && !resident_by_pages
        && !pinned
        && !has_span
        && !skipped
}

fn spans_overlap(spans: &BTreeMap<(usize, usize), Wrap>, at: usize, len: usize) -> bool {
    let end = at.saturating_add(len.max(1));
    spans.range(..(end, 0)).any(|(&(s, l), _)| s.saturating_add(l) > at)
}

#[derive(Debug, PartialEq, Eq)]
enum ColdReapOutcome {
    Skipped,
    Reaped { old_handle: Handle },
    RestoredExposed,
}

/// Transitions a single verified cold 32 MiB `Wrap` at `at` from an eager unresident `MTLBuffer`
/// to an on-demand `LazyBacking` via atomic [`super::pages::replace_if_unexposed`], returning
/// the old `MTLBuffer` handle to bury outside `WRAPS`' lock. Must be called under
/// `BUILDING.write()` + `WRAPS.write()`.
fn transition_cold_step_in_map(
    map: &mut BTreeMap<usize, Wrap>,
    at: usize,
    expected_handle: Handle,
    expected_wrap_id: u64,
    has_span: bool,
    pinned: bool,
    resident_by_pages: bool,
) -> ColdReapOutcome {
    let Some(w) = map.get_mut(&at) else {
        return ColdReapOutcome::Skipped;
    };
    if w.handle != expected_handle
        || w.wrap_id != expected_wrap_id
        || !is_cold_reap_candidate(w, resident_by_pages, pinned, has_span, false)
    {
        return ColdReapOutcome::Skipped;
    }
    let backing = Arc::new(LazyBacking::new_cold_reaped(at, w.len));
    if let Some(id) = w.id
        && !super::pages::replace_if_unexposed(id, backing.clone())
    {
        // Concurrent `pages::cover` exposed a page of this step; `pages::replace_if_unexposed`
        // left `OWNERS` and every live view-heap table completely untouched (zero GPU zero-window).
        w.lazy.store(false, Ordering::Release);
        return ColdReapOutcome::RestoredExposed;
    }
    let old_handle = w.handle;
    w.handle = 0;
    w.gpu = 0;
    w.backing = Some(backing);
    w.lazy.store(true, Ordering::Release);
    ColdReapOutcome::Reaped { old_handle }
}

/// Scans up to [`COLD_REAP_BATCH_MAX`] untouched, unresident 32 MiB wrap steps, verifies each
/// outside all locks via `m.wrap_probe_single_vm` (`mach_vm_region_recurse`), and transitions
/// verified steps to `LazyBacking` under `BUILDING.write()` -> `WRAPS.write()`, burying their
/// old `MTLBuffer` handles outside all locks.
fn reap_cold_steps(m: &super::Metal, frame: u64) {
    if COLD_REAP_DONE.load(Ordering::Acquire) || frame >= COLD_REAP_END_FRAME {
        COLD_REAP_DONE.store(true, Ordering::Release);
        return;
    }
    let note_done = |batch_steps: usize| {
        if finish_cold_reap_sweep(batch_steps, frame, &COLD_REAP_EMPTY_STREAK, &COLD_REAP_DONE) {
            tracing::info!(
                frame,
                total_steps = COLD_REAP_STATS[0].load(Ordering::Relaxed),
                reaped_mib = COLD_REAP_STATS[1].load(Ordering::Relaxed) >> 20,
                probe_rejected = COLD_REAP_STATS[2].load(Ordering::Relaxed),
                rewrapped = COLD_REAP_STATS[3].load(Ordering::Relaxed),
                "WINMAC_WRAP_COLD_REAP: boot reap complete; auto-stopped (0 locks during gameplay)"
            );
        }
    };
    // Pass 1: read-only candidate scan (lock order: WRAPS -> SPANS -> PIN_STATE -> RESIDENT_BY_PAGES -> COLD_REAP_SKIPPED).
    let mut candidates: Vec<(usize, usize, Handle, u64)> = Vec::new();
    {
        let map = WRAPS.read().unwrap_or_else(|e| e.into_inner());
        let spans = SPANS.read().unwrap_or_else(|e| e.into_inner());
        let pins = PIN_STATE.lock().unwrap_or_else(|e| e.into_inner());
        let res_pages = RESIDENT_BY_PAGES.lock().unwrap_or_else(|e| e.into_inner());
        let skipped = COLD_REAP_SKIPPED.lock().unwrap_or_else(|e| e.into_inner());
        for (&at, w) in map.iter() {
            let is_skipped = skipped.as_ref().is_some_and(|s| s.contains(&w.wrap_id));
            let is_res_pages = res_pages.as_ref().is_some_and(|s| s.contains(&w.handle));
            let is_pinned = pins.as_ref().is_some_and(|s| s.counts.contains_key(&w.handle));
            // The spans are looked through only for a step that is one otherwise.
            if is_cold_reap_candidate(w, is_res_pages, is_pinned, false, is_skipped) && !spans_overlap(&spans, at, w.len) {
                candidates.push((at, w.len, w.handle, w.wrap_id));
                if candidates.len() >= COLD_REAP_BATCH_MAX * (LAZY_STEP / lazy_step()) {
                    break;
                }
            }
        }
    }
    if candidates.is_empty() {
        note_done(0);
        return;
    }

    // Pass 2: probe Mach VM object homogeneity strictly outside all Rust locks.
    let mut verified: Vec<(usize, usize, Handle, u64)> = Vec::new();
    let mut rejected: Vec<u64> = Vec::new();
    for (at, len, handle, wrap_id) in candidates {
        if m.wrap_probe_single_vm(at as *const u8, len) {
            verified.push((at, len, handle, wrap_id));
        } else {
            rejected.push(wrap_id);
        }
    }
    if !rejected.is_empty() {
        COLD_REAP_STATS[2].fetch_add(rejected.len() as u64, Ordering::Relaxed);
        let mut skipped = COLD_REAP_SKIPPED.lock().unwrap_or_else(|e| e.into_inner());
        let set = skipped.get_or_insert_with(std::collections::HashSet::new);
        for wid in rejected {
            set.insert(wid);
        }
    }
    if verified.is_empty() {
        note_done(0);
        return;
    }

    // Pass 3: commit transitions under BUILDING.write() -> WRAPS.write().
    let mut to_bury: Vec<(Handle, usize)> = Vec::new();
    {
        let _building = BUILDING.write().unwrap_or_else(|e| e.into_inner());
        let mut map = WRAPS.write().unwrap_or_else(|e| e.into_inner());
        for (at, len, expected_handle, expected_wrap_id) in verified {
            let has_span = {
                let spans = SPANS.read().unwrap_or_else(|e| e.into_inner());
                spans_overlap(&spans, at, len)
            };
            let pinned = {
                let pins = PIN_STATE.lock().unwrap_or_else(|e| e.into_inner());
                pins.as_ref().is_some_and(|s| s.counts.contains_key(&expected_handle))
            };
            let resident_by_pages = {
                let res_pages = RESIDENT_BY_PAGES.lock().unwrap_or_else(|e| e.into_inner());
                res_pages.as_ref().is_some_and(|s| s.contains(&expected_handle))
            };
            if let ColdReapOutcome::Reaped { old_handle } = transition_cold_step_in_map(
                &mut map,
                at,
                expected_handle,
                expected_wrap_id,
                has_span,
                pinned,
                resident_by_pages,
            ) {
                to_bury.push((old_handle, len));
            }
        }
    }

    // Pass 4: bury old handles strictly outside all locks.
    if !to_bury.is_empty() {
        let mut batch_bytes = 0u64;
        for (h, len) in &to_bury {
            bury(*h);
            batch_bytes += *len as u64;
        }
        let total_steps = COLD_REAP_STATS[0].fetch_add(to_bury.len() as u64, Ordering::Relaxed) + to_bury.len() as u64;
        let total_bytes = COLD_REAP_STATS[1].fetch_add(batch_bytes, Ordering::Relaxed) + batch_bytes;
        tracing::info!(
            frame,
            batch_steps = to_bury.len(),
            total_steps,
            reaped_mib = total_bytes >> 20,
            probe_rejected = COLD_REAP_STATS[2].load(Ordering::Relaxed),
            rewrapped = COLD_REAP_STATS[3].load(Ordering::Relaxed),
            "WINMAC_WRAP_COLD_REAP: reaped untouched cold 32 MiB wrap steps"
        );
    }
    note_done(to_bury.len());
}

/// Waits for the GPU to finish the work submitted so far, however long it
/// takes: the title reuses unmapped pages for its own data, so work still
/// to run there would write over it. Stops early only once the GPU has failed
/// a command buffer since it began (a queue in an error state may not move),
/// and not at all with `WINMAC_M4_ERHOLUNG` ([`gives_up`]).
fn wait_for_gpu() {
    wait_for_serial(super::queue::pending_token());
}

/// Whether a wait that began after an error, `waited` ago, ends although the
/// GPU has not finished; `another`: one more error was counted meanwhile. Not
/// when the title goes on after an error (`WINMAC_M4_ERHOLUNG`): the GPU goes
/// on too and would write over the pages later. A submission that fails counts
/// as finished, and the bridge ends a process whose GPU stands still.
fn gives_up(goes_on: bool, another: bool, waited: std::time::Duration) -> bool {
    !goes_on && (another || waited > std::time::Duration::from_millis(200))
}

/// Waits until the GPU has finished submission token `token` (with the same
/// error-state bailout as [`wait_for_gpu`]).
pub(crate) fn wait_for_serial(token: u64) {
    if crate::rc_xmem() {
        let _ = wait_for_page_completion(token);
        return;
    }
    let Some(serial) = super::queue::serial_for_token(token) else { return };
    let Some(m) = super::metal() else { return };
    if m.completed() >= serial {
        super::queue::advance_finished_tokens();
        return;
    }
    let (started, errors, goes_on) = (std::time::Instant::now(), m.errors(), super::recovery::on());
    while m.completed() < serial {
        if m.errors() > 0 {
            // Once Metal enters an error state, encodeSignalEvent does not fire
            // on ignored command buffers even though completion handlers still
            // advance `m.completed()`. Avoid stalling 2 s per unmap.
            std::thread::sleep(std::time::Duration::from_millis(1));
            if gives_up(goes_on, m.errors() != errors, started.elapsed()) {
                break;
            }
            continue;
        }
        if m.wait(serial, std::time::Duration::from_secs(2)) >= serial {
            break;
        }
        if m.errors() != errors && !goes_on {
            break;
        }
        // A submission that never finishes holds this thread, and with it
        // The title, for good and without a word: say so while waiting.
        let waited = started.elapsed().as_secs();
        if waited >= 4 && waited % 10 < 2 {
            tracing::warn!(
                serial,
                completed = m.completed(),
                seconds = waited,
                "metal: an unmapping is still waiting for the GPU to finish a submission"
            );
        }
    }
    super::queue::advance_finished_tokens();
    let waited = started.elapsed();
    if waited > std::time::Duration::from_secs(2) {
        static SAID: AtomicU64 = AtomicU64::new(0);
        if SAID.fetch_add(1, Ordering::Relaxed) < 10 {
            tracing::warn!(ms = waited.as_secs_f64() * 1e3, "metal: an unmapping waited over 2 s for the GPU");
        }
    }
}

/// Call::Wait and the completion word are separate observations. A successful
/// wait can precede publication of the CPU word. A timeout alone proves nothing.
pub(crate) fn wait_for_page_completion(token: u64) -> bool {
    let Some(serial) = super::queue::serial_for_token(token) else {
        return super::queue::token_finished(token);
    };
    let Some(m) = super::metal() else { return false };
    if m.completed() >= serial {
        super::queue::advance_finished_tokens();
        return true;
    }
    let mut signalled = false;
    let (started, errors, goes_on) = (std::time::Instant::now(), m.errors(), super::recovery::on());
    while m.completed() < serial {
        if m.errors() > 0 {
            // Once Metal enters an error state, encodeSignalEvent does not fire
            // on ignored command buffers even though completion handlers still
            // advance `m.completed()`. Avoid stalling 2 s per unmap.
            std::thread::sleep(std::time::Duration::from_millis(1));
            if gives_up(goes_on, m.errors() != errors, started.elapsed()) {
                break;
            }
            continue;
        }
        if m.wait(serial, std::time::Duration::from_secs(2)) >= serial {
            signalled = true;
            break;
        }
        if m.errors() != errors && !goes_on {
            break;
        }
        // A submission that never finishes holds this thread, and with it
        // The title, for good and without a word: say so while waiting.
        let waited = started.elapsed().as_secs();
        if waited >= 4 && waited % 10 < 2 {
            tracing::warn!(
                serial,
                completed = m.completed(),
                seconds = waited,
                "metal: an unmapping is still waiting for the GPU to finish a submission"
            );
        }
    }
    super::queue::advance_finished_tokens();
    let waited = started.elapsed();
    if waited > std::time::Duration::from_secs(2) {
        static SAID: AtomicU64 = AtomicU64::new(0);
        if SAID.fetch_add(1, Ordering::Relaxed) < 10 {
            tracing::warn!(ms = waited.as_secs_f64() * 1e3, "metal: an unmapping waited over 2 s for the GPU");
        }
    }
    signalled || m.completed() >= serial
}

#[derive(Default)]
struct Removed {
    any_unmapped: bool,
    /// True if any removed wrap or span was ever handed out via `translate`
    /// or exposed in a page table, so in-flight GPU work may still access its
    /// physical pages or page-table id.
    needs_wait: bool,
    wraps: Vec<Wrap>,
    ids: Vec<u32>,
    views: Vec<Handle>,
}

impl Removed {
    fn is_empty(&self) -> bool {
        !self.any_unmapped && self.wraps.is_empty() && self.ids.is_empty() && self.views.is_empty()
    }
}

/// mac: GPU waits on unmapping title memory, for the frame summary: (waits,
/// ns waited). In a 2026-12-04 city run on a 24 GB M5 Pro there were none.
static UNMAP_WAITS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// (waits, ms waited) since the last call.
pub(crate) fn take_unmap_waits() -> (u64, f64) {
    (UNMAP_WAITS[0].swap(0, Ordering::Relaxed), UNMAP_WAITS[1].swap(0, Ordering::Relaxed) as f64 / 1e6)
}

fn finish_removed(removed: Removed) {
    // Wait for every command buffer submitted before removal only when a
    // removed wrap/span was ever exposed to GPU work (`translate` or page table).
    // Wraps that were never referenced by the GPU (e.g. CPU-detiled textures
    // and unused streaming pages) cannot be touched by in-flight commands.
    if removed.needs_wait {
        let started = std::time::Instant::now();
        wait_for_gpu();
        UNMAP_WAITS[0].fetch_add(1, Ordering::Relaxed);
        UNMAP_WAITS[1].fetch_add(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
    }
    super::pages::free_ids(&removed.ids);
    for v in removed.views {
        bury_view(v);
    }
    for w in &removed.wraps {
        bury_wrap(w);
    }
}

pub(crate) fn unwrap(at: usize, len: usize) {
    if super::metal().is_none() {
        return;
    }
    let removed = {
        let _building = BUILDING.write().unwrap_or_else(|e| e.into_inner());
        let mut map = WRAPS.write().unwrap_or_else(|e| e.into_inner());
        let len = if len == 0 { whole(&map, at) } else { len };
        remove_in(&mut map, at, len)
    };
    if !removed.is_empty() {
        // The title gives the pages to other data once its unmapping returns:
        // remove first so no newly submitted work can resolve them, then drain
        // everything already submitted before returning.
        finish_removed(removed);
    }
}

/// Unmaps a physical-section-backed view without draining the GPU pipeline:
/// its backing `MetalPhysicalHeap` buffer stays live and resident until freed,
/// page-table ids are deferred until in-flight work finishes, and the caller
/// records the returned serial so any later reuse of the same physical page
/// waits only if that serial is still running.
pub(crate) fn unwrap_deferred(at: usize, len: usize) -> Option<u64> {
    super::metal()?;
    let removed = {
        let _building = BUILDING.write().unwrap_or_else(|e| e.into_inner());
        let mut map = WRAPS.write().unwrap_or_else(|e| e.into_inner());
        let len = if len == 0 { whole(&map, at) } else { len };
        remove_in(&mut map, at, len)
    };
    finish_deferred(removed)
}

/// `WINMAC_METAL_UNMAP_BATCH=1` (off unless set). An
/// `XMemUnmap` over many physical-page views (the title's GPU heaps are mapped
/// one 64 KiB view at a time) released each view by itself, taking
/// [`BUILDING`], the wraps and the spans for writing once a view; every heap
/// slot built on a recording thread and every submission reads `BUILDING`.
/// With the switch the views of one unmap are joined into runs and released
/// in one hold of the three ([`unwrap_deferred_batch`]).
pub(crate) fn unmap_batch() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = crate::switch::on("WINMAC_METAL_UNMAP_BATCH");
        if on {
            tracing::info!("WINMAC_METAL_UNMAP_BATCH=1: the views of one unmap are released in one hold of the slot builders' lock");
        }
        on
    })
}

/// The ranges `(start, length)` sorted and joined where they touch or
/// overlap; a length of 0 counts as 1.
fn coalesce_ranges(ranges: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut intervals: Vec<(usize, usize)> = ranges
        .iter()
        .filter_map(|&(at, len)| {
            let end = at.saturating_add(len.max(1));
            (end > at).then_some((at, end))
        })
        .collect();
    intervals.sort_unstable_by_key(|&(s, _)| s);
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(intervals.len());
    for (s, e) in intervals {
        match merged.last_mut() {
            Some((_, last_e)) if s <= *last_e => *last_e = (*last_e).max(e),
            _ => merged.push((s, e)),
        }
    }
    merged.into_iter().map(|(s, e)| (s, e - s)).collect()
}

/// [`unwrap_deferred`] of every range of `ranges` (each with its length) in
/// one hold of `BUILDING`, the wraps and the spans: the serial to wait for
/// if any of them needs one.
pub(crate) fn unwrap_deferred_batch(ranges: &[(usize, usize)]) -> Option<u64> {
    if let [(at, len)] = *ranges {
        return unwrap_deferred(at, len);
    }
    if ranges.is_empty() {
        return None;
    }
    super::metal()?;
    let runs = coalesce_ranges(ranges);
    let removed = {
        let _building = BUILDING.write().unwrap_or_else(|e| e.into_inner());
        let mut map = WRAPS.write().unwrap_or_else(|e| e.into_inner());
        remove_ranges_in(&mut map, &runs)
    };
    finish_deferred(removed)
}

/// What [`unwrap_deferred`] does with what it took out, outside the locks:
/// the serial to wait for, if in-flight GPU work may still use any of it.
fn finish_deferred(removed: Removed) -> Option<u64> {
    if removed.is_empty() {
        return None;
    }
    let wait_token = if removed.needs_wait {
        // Lock-free FIFO token: never stalls the streaming thread on `flush_submits()`.
        let token = super::queue::pending_token();
        if super::queue::token_finished(token) {
            super::pages::free_ids(&removed.ids);
            None
        } else {
            if !removed.ids.is_empty() {
                DEFERRED_IDS.lock().unwrap_or_else(|e| e.into_inner()).push_back((token, removed.ids));
            }
            Some(token)
        }
    } else {
        super::pages::free_ids(&removed.ids);
        None
    };
    for v in removed.views {
        bury_view(v);
    }
    for w in &removed.wraps {
        bury_wrap(w);
    }
    wait_token
}

/// What a release that names only the start `at` releases: the commit
/// wrapped as steps that began there (which is forgotten), else the wrap
/// starting there.
fn whole(map: &BTreeMap<usize, Wrap>, at: usize) -> usize {
    SPLIT.lock().unwrap_or_else(|e| e.into_inner()).remove(&at).unwrap_or_else(|| map.get(&at).map_or(1, |w| w.len))
}

fn remove_in(map: &mut BTreeMap<usize, Wrap>, at: usize, len: usize) -> Removed {
    remove_ranges_in(map, &[(at, len)])
}

/// [`remove_in`] of every range `(start, length)` of `ranges`, in their
/// order, the spans' lock taken once.
fn remove_ranges_in(map: &mut BTreeMap<usize, Wrap>, ranges: &[(usize, usize)]) -> Removed {
    let mut removed = Removed::default();
    // Spans over any of it go first (with their typed views).
    {
        let mut spans = SPANS.write().unwrap_or_else(|e| e.into_inner());
        for &(at, len) in ranges {
            let end = at.saturating_add(len.max(1));
            let gone: Vec<(usize, usize)> = spans.range(..(end, 0)).filter(|&(&(s, l), _)| s + l > at).map(|(&k, _)| k).collect();
            for key in gone {
                if let Some(w) = spans.remove(&key) {
                    removed.any_unmapped = true;
                    removed.needs_wait = true;
                    if let Some(id) = w.id
                        && super::pages::unmap_pair(id)
                    {
                        removed.ids.push(id);
                    }
                    removed.views.extend(crate::descriptor::metal::wrap_gone(w.wrap_id));
                    if w.owned {
                        super::one_address::shown_once(w.wrap_id);
                        given_gone(&w);
                        super::given::shown_once(w.wrap_id);
                        gone_home(w.wrap_id);
                        removed.wraps.push(w);
                    }
                }
            }
        }
    }
    for &(at, len) in ranges {
        // Wraps never overlap: walking back from the end, the ones that reach
        // past `at` come first, and the first that ends before it ends the run.
        let end = at.saturating_add(len);
        let overlapping: Vec<usize> =
            map.range(..end).rev().take_while(|&(&start, w)| start + w.len > at).map(|(&start, _)| start).collect();
        for start in overlapping {
            if let Some(w) = map.remove(&start) {
                removed.any_unmapped = true;
                let mut exposed = false;
                if let Some(id) = w.id {
                    let left = &*map;
                    let (live, was_exposed) =
                        super::pages::unmap(id, start as u64, w.len as u64, |lo, hi| most_of(left, lo as usize, hi as usize));
                    if live {
                        removed.ids.push(id);
                    }
                    exposed = was_exposed;
                }
                let views = crate::descriptor::metal::wrap_gone(w.wrap_id);
                let touched = w.is_gpu_touched();
                if touched || exposed || !views.is_empty() {
                    removed.needs_wait = true;
                }
                removed.views.extend(views);
                let w_len = w.len;
                let w_wid = w.wrap_id;
                if w.owned {
                    super::one_address::shown_once(w_wid);
                    given_gone(&w);
                    removed.wraps.push(w);
                }
                if cold_reap_on() {
                    let mut skipped = COLD_REAP_SKIPPED.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(set) = skipped.as_mut() {
                        set.remove(&w_wid);
                    }
                }
                WRAPPED.fetch_sub(w_len as u64, Ordering::Relaxed);
            }
        }
    }
    if removed.needs_wait {
        MOVE_EPOCH.fetch_add(1, Ordering::AcqRel);
    }
    removed
}

/// The wrap holding most of `[lo, hi)`: its page-table id and the bytes it
/// holds there.
fn most_of(map: &BTreeMap<usize, Wrap>, lo: usize, hi: usize) -> Option<(u32, u32)> {
    map.range(..hi)
        .rev()
        .take_while(|&(&start, w)| start + w.len > lo)
        .filter_map(|(&start, w)| Some((w.id?, ((start + w.len).min(hi) - start.max(lo)) as u32)))
        .max_by_key(|&(_, bytes)| bytes)
}

/// (bytes wrapped now, wraps, wraps refused, ranges past their wrap,
/// lookups outside every wrap) so far.
/// mac: objects waiting for release, for the frame summary: (pinned by a
/// list or submission, gone but still pinned, in the grave). Buried or grave
/// counts that only grow mean objects are never released.
pub(crate) fn held() -> (usize, usize, usize) {
    let (pinned, buried) = PIN_STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map_or((0, 0), |s| (s.counts.len(), s.buried.len()));
    (pinned, buried, GRAVE.lock().unwrap_or_else(|e| e.into_inner()).len())
}

/// mac: what is wrapped now, as (count, bytes): buffers of their own over
/// title memory, slices of a physical section's buffer, and spans that are
/// buffers of their own over views of sections (the same pages a second
/// time). For the line `WINMAC_METAL_HITCH_MS` adds to the frame summary.
pub(crate) fn wrapped_by_kind() -> [(usize, usize); 4] {
    let mut kinds = [(0, 0); 4];
    for w in WRAPS.read().unwrap_or_else(|e| e.into_inner()).values() {
        let kind = usize::from(!w.owned);
        kinds[kind] = (kinds[kind].0 + 1, kinds[kind].1 + w.len);
    }
    for w in SPANS.read().unwrap_or_else(|e| e.into_inner()).values() {
        let kind = if w.owned { 2 } else { 3 };
        kinds[kind] = (kinds[kind].0 + 1, kinds[kind].1 + w.len);
    }
    kinds
}

/// mac: the title memory wrapped as buffers of their own, (address, bytes).
pub(crate) fn own_ranges() -> Vec<(usize, usize)> {
    WRAPS.read().unwrap_or_else(|e| e.into_inner()).iter().filter(|(_, w)| w.owned).map(|(&at, w)| (at, w.len)).collect()
}

/// mac, diagnostics (`WINMAC_METAL_ZERO_SCAN=2`): every 1500 frames from frame 2500 on, how much of the title memory that
/// is wired for the GPU in buffers of its own is zero, most of it never written (a wired page exists, touched or not), and
/// how much of that would not be wired in smaller steps: the zero blocks of 1, 4, 8 and 16 MiB. Only resident wraps are
/// read, whose pages exist already, so the reading makes none.
fn resident_zero_scan(frame: u64) {
    static NEXT: AtomicU64 = AtomicU64::new(2500);
    static BUSY: AtomicBool = AtomicBool::new(false);
    if frame < NEXT.load(Ordering::Relaxed) || BUSY.swap(true, Ordering::Relaxed) {
        return;
    }
    NEXT.store(frame + 1500, Ordering::Relaxed);
    let split: Vec<(usize, usize)> =
        SPLIT.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(&at, &len)| (at, at + len)).collect();
    // Steps resident because a page of theirs was named in the page tables, no list handed them.
    let named = RESIDENT_BY_PAGES.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default();
    // Address, bytes, whether it is a step of a large commit, whether GPU work was handed it.
    let wraps: Vec<(usize, usize, bool, bool)> = WRAPS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .filter(|(_, w)| w.owned && w.current_handle().is_some_and(|h| !w.is_lazy_unresident() || named.contains(&h)))
        .map(|(&at, w)| (at, w.len, split.iter().any(|&(from, to)| at >= from && at < to), w.touched.load(Ordering::Relaxed)))
        .collect();
    let scan = move || {
        const HOST_PAGE: usize = 16 << 10;
        const MIB: usize = 1 << 20;
        let mut page = vec![0u8; HOST_PAGE];
        let kinds = [
            ("steps of large commits, handed to lists", true, true),
            ("steps of large commits, named in the page tables only", true, false),
            ("smaller commits, handed to lists", false, true),
            ("smaller commits, handed to no list", false, false),
        ];
        for (name, step, used) in kinds {
            let began = std::time::Instant::now();
            let (mut count, mut bytes, mut zero, mut unread, mut blocks) = (0usize, 0usize, 0usize, 0usize, [0usize; 4]);
            for &(at, len, ..) in wraps.iter().filter(|w| (w.2, w.3) == (step, used)) {
                count += 1;
                bytes += len;
                let mut clear = Vec::with_capacity(len.div_ceil(MIB));
                for from in (0..len).step_by(MIB) {
                    let mut all = true;
                    for offset in (from..(from + MIB).min(len)).step_by(HOST_PAGE) {
                        let read = crate::host::read_into((at + offset) as *const u8, &mut page);
                        if read && page.iter().all(|&b| b == 0) {
                            zero += HOST_PAGE;
                        } else {
                            all = false;
                            unread += if read { 0 } else { HOST_PAGE };
                        }
                    }
                    clear.push(all);
                }
                for (sum, size) in blocks.iter_mut().zip([1, 4, 8, 16]) {
                    *sum += clear.chunks_exact(size).filter(|c| c.iter().all(|&z| z)).count() * size;
                }
            }
            tracing::info!(
                frame,
                count,
                mib = bytes / MIB,
                zero_mib = zero / MIB,
                unread_mib = unread / MIB,
                zero_mib_in_blocks_of_1_4_8_16_mib = ?blocks,
                seconds = format_args!("{:.1}", began.elapsed().as_secs_f64()),
                "metal zero scan (WINMAC_METAL_ZERO_SCAN=2): resident wraps of title memory, {name}"
            );
        }
        BUSY.store(false, Ordering::Relaxed);
    };
    if std::thread::Builder::new().name("winmac zero scan".into()).spawn(scan).is_err() {
        BUSY.store(false, Ordering::Relaxed);
    }
}

/// mac, diagnostics (`WINMAC_METAL_ZERO_SCAN=1`, off unless set): once, late
/// in a run, how much of the title memory that is wired for the GPU has
/// never been written: 16 KiB pages that are all zero, in the physical
/// sections and in the wraps that are buffers of their own. Both are wired
/// whole, touched or not. Read through the kernel, on a thread of its own.
pub(crate) fn zero_scan(frame: u64) {
    static RESIDENT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *RESIDENT.get_or_init(|| std::env::var("WINMAC_METAL_ZERO_SCAN").as_deref() == Ok("2")) {
        return resident_zero_scan(frame);
    }
    static DONE: AtomicBool = AtomicBool::new(false);
    if frame < 2500 || std::env::var_os("WINMAC_METAL_ZERO_SCAN").is_none() || DONE.swap(true, Ordering::Relaxed) {
        return;
    }
    let sections = crate::alias::metal_physical_ranges();
    let own = own_ranges();
    let _ = std::thread::Builder::new().name("winmac zero scan".into()).spawn(move || {
        const HOST_PAGE: usize = 16 << 10;
        let count = |ranges: &[(usize, usize)]| {
            let mut page = vec![0u8; HOST_PAGE];
            let (mut pages, mut zero, mut unread) = (0u64, 0u64, 0u64);
            for &(at, len) in ranges {
                for offset in (0..len).step_by(HOST_PAGE) {
                    pages += 1;
                    if !crate::host::read_into((at + offset) as *const u8, &mut page) {
                        unread += 1;
                    } else if page.iter().all(|&b| b == 0) {
                        zero += 1;
                    }
                }
            }
            (pages, zero, unread)
        };
        let mib = |pages: u64| pages * HOST_PAGE as u64 >> 20;
        for (name, ranges) in [("the physical sections", &sections), ("wraps that are buffers of their own", &own)] {
            let began = std::time::Instant::now();
            let (pages, zero, unread) = count(ranges);
            tracing::info!(
                frame,
                ranges = ranges.len(),
                mib = mib(pages),
                zero_mib = mib(zero),
                unread_mib = mib(unread),
                seconds = format_args!("{:.1}", began.elapsed().as_secs_f64()),
                "metal zero scan (WINMAC_METAL_ZERO_SCAN): pages that are all zero in {name}"
            );
        }
        // The larger wraps one by one: which commits are mostly untouched.
        let mut large: Vec<(usize, usize)> = own.iter().copied().filter(|&(_, len)| len >= 64 << 20).collect();
        large.sort_by_key(|&(_, len)| std::cmp::Reverse(len));
        for (at, len) in large.into_iter().take(12) {
            let (pages, zero, unread) = count(&[(at, len)]);
            // Where the written pages lie: MiB written in each 32 MiB of the wrap.
            let map: Vec<String> = (0..len)
                .step_by(32 << 20)
                .map(|offset| {
                    let (pages, zero, unread) = count(&[(at + offset, (len - offset).min(32 << 20))]);
                    mib(pages - zero - unread).to_string()
                })
                .collect();
            tracing::info!(
                at = format_args!("{at:#x}"),
                mib = mib(pages),
                zero_mib = mib(zero),
                unread_mib = mib(unread),
                written_by_32_mib = map.join(" "),
                "metal zero scan: one wrap of its own"
            );
        }
        for &(at, len) in &sections {
            let map: Vec<String> = (0..len)
                .step_by(32 << 20)
                .map(|offset| {
                    let (pages, zero, unread) = count(&[(at + offset, (len - offset).min(32 << 20))]);
                    mib(pages - zero - unread).to_string()
                })
                .collect();
            tracing::info!(mib = len >> 20, written_by_32_mib = map.join(" "), "metal zero scan: one physical section");
        }
    });
}

pub(crate) fn counts() -> (u64, usize, u64, u64, u64) {
    let wraps = WRAPS.read().unwrap_or_else(|e| e.into_inner()).len();
    (
        WRAPPED.load(Ordering::Relaxed),
        wraps,
        REFUSED.load(Ordering::Relaxed),
        CROSSINGS.load(Ordering::Relaxed),
        MISSES.load(Ordering::Relaxed),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wait_after_an_error_is_cut_short_unless_the_title_goes_on() {
        let ms = std::time::Duration::from_millis;
        assert!(!gives_up(false, false, ms(200)) && gives_up(false, false, ms(201)) && gives_up(false, true, ms(0)));
        assert!(!gives_up(true, false, ms(60_000)) && !gives_up(true, true, ms(60_000)));
    }

    /// `WINMAC_METAL_LAZY_STEP_MB`: powers of two up to 32, anything else the 32 there always were; the steps cover a commit
    /// without a gap, and as many bytes lie in the ones a range touches as the range needs, rounded to their length.
    #[test]
    fn the_steps_of_a_large_commit_cover_it_whatever_their_length() {
        for (asked, mib) in [(None, 32), (Some("4"), 4), (Some(" 1 "), 1), (Some("32"), 32), (Some("0"), 32), (Some("3"), 32), (Some("64"), 32), (Some("x"), 32)] {
            assert_eq!(lazy_step_of(asked), mib << 20, "{asked:?}");
        }
        let (at, len) = (0x40_0001_0000usize, (201 << 20) + 0x1_0000);
        let old: Vec<(usize, usize)> =
            (at..at + len).step_by(LAZY_STEP).map(|from| (from, (at + len - from).min(LAZY_STEP))).collect();
        assert_eq!(steps_of_commit(at, len, LAZY_STEP).collect::<Vec<_>>(), old);
        for mib in [1usize, 2, 4, 8, 16, 32] {
            let steps: Vec<(usize, usize)> = steps_of_commit(at, len, mib << 20).collect();
            assert_eq!((steps[0].0, steps.iter().map(|s| s.1).sum::<usize>()), (at, len));
            assert!(steps.windows(2).all(|w| w[0].0 + w[0].1 == w[1].0));
            // 1.75 MiB across an edge of 32 MiB: two steps, 64 MiB with the old length.
            let (from, bytes) = (at + LAZY_STEP - (1 << 20), 0x1c_0000);
            let held: usize = steps.iter().filter(|s| s.0 < from + bytes && s.0 + s.1 > from).map(|s| s.1).sum();
            assert_eq!(held, if mib == 1 { 2 << 20 } else { 2 * mib << 20 }, "{mib}");
        }
    }

    fn map(wraps: &[(usize, usize, u64)]) -> BTreeMap<usize, Wrap> {
        wraps
            .iter()
            .map(|&(at, len, gpu)| {
                (
                    at,
                    Wrap {
                        len,
                        handle: at as u64,
                        base_offset: 0,
                        gpu,
                        id: Some(at as u32 >> 16),
                        wrap_id: at as u64,
                        owned: true,
                        touched: AtomicBool::new(false),
                        lazy: AtomicBool::new(false),
                        backing: None,
                        census_gpu_noted: AtomicBool::new(false),
                    },
                )
            })
            .collect()
    }

    /// What a fault's report says of an address (`crate::fault_report`): a step of the title's memory is within the GPU's reach
    /// once something has used it, and while the tables are in use the report does not wait for them.
    #[test]
    fn a_fault_report_says_whether_the_gpu_can_reach_an_address() {
        const AT: usize = 0x5e57_0000_0000;
        const LEN: usize = 0x1_0000;
        let wrap = |owned, lazy| Wrap {
            len: LEN,
            handle: 0,
            base_offset: 0,
            gpu: 0,
            id: None,
            wrap_id: 0,
            owned,
            touched: AtomicBool::new(false),
            lazy: AtomicBool::new(lazy),
            backing: None,
            census_gpu_noted: AtomicBool::new(false),
        };
        let table = || WRAPS.write().unwrap_or_else(|e| e.into_inner());
        // A step nothing has used, one in use, a view of a physical section.
        table().extend([(AT, wrap(true, true)), (AT + LEN, wrap(true, false)), (AT + 2 * LEN, wrap(false, false))]);
        // Other tests have the table for moments.
        let reached = |at| std::iter::repeat_with(|| gpu_reaches(at)).flatten().next().unwrap();
        assert_eq!([AT - 1, AT, AT + LEN - 1].map(reached), [false; 3]);
        assert_eq!([AT + LEN, AT + 2 * LEN - 1, AT + 2 * LEN, AT + 3 * LEN - 1].map(reached), [true; 4]);
        assert!(!reached(AT + 3 * LEN));
        let said = |at| crate::fault_report::at(at).unwrap();
        let known = |at| std::iter::repeat_with(|| said(at)).find(|t| !t.contains("busy right now")).unwrap();
        assert_eq!((known(AT).as_str(), known(AT + LEN).as_str()), ("the GPU cannot reach it", "the GPU can reach it"));
        let mut held = table();
        assert_eq!(said(AT), "whether the GPU can reach it is not known (busy right now)");
        held.retain(|at, _| !(AT..AT + 3 * LEN).contains(at));
        drop(held);
        let stands = crate::fault_report::state();
        assert!(stands[0].starts_with("pictures: ") && stands[0].ends_with(" command buffers of the GPU ended in an error"), "{stands:?}");
    }

    /// The views of one unmap are joined into runs.
    #[test]
    fn ranges_that_touch_or_overlap_are_joined() {
        let out = coalesce_ranges(&[
            (0x3_0000, 0x1_0000),
            (0x1_0000, 0x1_0000),
            (0x2_0000, 0x1_0000),
            (0x8_0000, 0x2_0000),
            (0x9_0000, 0x2_0000),
        ]);
        assert_eq!(out, vec![(0x1_0000, 0x3_0000), (0x8_0000, 0x3_0000)]);
        assert_eq!(coalesce_ranges(&[(0x5_0000, 0)]), vec![(0x5_0000, 1)], "a length of 0 counts as 1");
        assert_eq!(coalesce_ranges(&[(usize::MAX, 0x1_0000)]), vec![], "nothing past the address space");
        assert!(coalesce_ranges(&[]).is_empty());
    }

    #[test]
    fn an_address_finds_its_wrap_its_offset_and_what_is_left() {
        let m = map(&[(0x1_0000, 0x2_0000, 0x9000_0000), (0x5_0000, 0x1_0000, 0x7000_0000)]);
        assert_eq!(
            find(&m, 0x1_8000),
            Some(Place {
                handle: 0x1_0000,
                offset: 0x8000,
                wrap_offset: 0x8000,
                gpu: 0x9000_8000,
                left: 0x1_8000,
                id: Some(1),
                wrap_id: 0x1_0000,
            })
        );
        assert_eq!(find(&m, 0x5_0000).map(|p| p.gpu), Some(0x7000_0000));
        assert_eq!(find(&m, 0x3_0000), None, "past the first wrap's end");
        assert_eq!(find(&m, 0x8000), None, "before every wrap");
    }

    #[test]
    fn a_page_goes_to_the_wrap_holding_most_of_it() {
        let m = map(&[(0x1_0000, 0x1_8000, 0), (0x2_c000, 0x4000, 0), (0x3_0000, 0x1_0000, 0)]);
        assert_eq!(most_of(&m, 0x2_0000, 0x3_0000), Some((0x1, 0x8000)), "32 KiB of the page beats 16 KiB");
        assert_eq!(most_of(&m, 0x3_0000, 0x4_0000), Some((0x3, 0x1_0000)));
        assert_eq!(most_of(&m, 0x5_0000, 0x6_0000), None);
    }

    #[test]
    fn wraps_cover_handles_single_and_contiguous_wraps_without_touching() {
        let m = map(&[
            (0x10_0000, 0x1_0000, 0),
            (0x11_0000, 0x1_0000, 0),
            (0x12_0000, 0x1_0000, 0),
            (0x14_0000, 0x1_0000, 0),
        ]);
        assert!(wraps_cover(&m, 0x0, 0));
        assert!(wraps_cover(&m, 0x10_0000, 0x1_0000), "exact single wrap");
        assert!(wraps_cover(&m, 0x10_4000, 0x8000), "sub-slice inside single wrap");
        assert!(wraps_cover(&m, 0x10_4000, 0x2_8000), "contiguous 3-wrap run");
        assert!(!wraps_cover(&m, 0x0f_fff0, 0x20), "starts before first wrap");
        assert!(!wraps_cover(&m, 0x12_0000, 0x2_0000), "crosses unmapped 64 KiB gap at 0x13_0000");
        assert!(!wraps_cover(&m, 0x14_0000, 0x1_0001), "extends 1 byte past last wrap");
        assert!(!wraps_cover(&m, usize::MAX - 7, 16), "overflow rejected");
        for w in m.values() {
            assert!(!w.touched.load(Ordering::Relaxed), "CPU wrap probe must not mark wrap GPU-touched");
        }
    }

    #[test]
    fn with_wrapped_ptr_reads_live_wrapped_bytes_and_misses_once_removed() {
        let buf = Box::new([0x5au8; 4096]);
        let base = buf.as_ptr() as usize;
        {
            let _b = BUILDING.write().unwrap_or_else(|e| e.into_inner());
            let mut wraps = WRAPS.write().unwrap_or_else(|e| e.into_inner());
            wraps.insert(
                base,
                Wrap {
                    len: 2048,
                    handle: 0,
                    base_offset: 0,
                    gpu: 0,
                    id: None,
                    wrap_id: 0,
                    owned: false,
                    touched: AtomicBool::new(false),
                    lazy: AtomicBool::new(false),
                    backing: None,
                    census_gpu_noted: AtomicBool::new(false),
                },
            );
            wraps.insert(
                base + 2048,
                Wrap {
                    len: 2048,
                    handle: 0,
                    base_offset: 2048,
                    gpu: 0,
                    id: None,
                    wrap_id: 0,
                    owned: false,
                    touched: AtomicBool::new(false),
                    lazy: AtomicBool::new(false),
                    backing: None,
                    census_gpu_noted: AtomicBool::new(false),
                },
            );
        }
        let got = with_wrapped_ptr(base + 1024, 2048, |ptr, n| {
            assert_eq!(n, 2048);
            // SAFETY: `[base + 1024, base + 3072)` lies inside `buf`.
            unsafe { ptr.add(1024).cast::<u64>().read_unaligned() }
        });
        assert_eq!(got, Some(0x5a5a_5a5a_5a5a_5a5a));
        assert!(with_wrapped_ptr(base + 2048, 2049, |_, _| ()).is_none());

        {
            let _b = BUILDING.write().unwrap_or_else(|e| e.into_inner());
            let mut wraps = WRAPS.write().unwrap_or_else(|e| e.into_inner());
            wraps.remove(&base);
            wraps.remove(&(base + 2048));
        }
        assert!(with_wrapped_ptr(base, 64, |_, _| ()).is_none());
        drop(buf);
    }

    #[test]
    fn a_longer_span_from_the_same_start_does_not_orphan_the_shorter_one() {
        let name = "a_longer_span_from_the_same_start_does_not_orphan_the_shorter_one";
        if super::super::metal().is_none() {
            println!("SKIPPED {name}: no Metal bridge");
            return;
        }
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        // SAFETY: three contiguous 64 KiB pages we wrap separately.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 3 << 16, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        assert_ne!(base, 0);
        for k in 0..3 {
            wrap(base + (k << 16), 1 << 16);
        }
        let short = translate(base as u64, 2 << 16).expect("2-page span");
        let long = translate(base as u64, 3 << 16).expect("3-page span");
        assert_ne!(short.handle, long.handle, "longer range made a second span");
        {
            let spans = SPANS.read().unwrap_or_else(|e| e.into_inner());
            assert!(spans.contains_key(&(base, 2 << 16)), "shorter span stays tracked");
            assert!(spans.contains_key(&(base, 3 << 16)), "longer span is tracked");
        }
        unwrap(base, 3 << 16);
        {
            let spans = SPANS.read().unwrap_or_else(|e| e.into_inner());
            assert!(!spans.contains_key(&(base, 2 << 16)), "shorter span removed on unwrap");
            assert!(!spans.contains_key(&(base, 3 << 16)), "longer span removed on unwrap");
        }
        // SAFETY: ours, no longer used.
        unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };
    }

    /// A list's index buffer over two wraps, drawn from an index on that lies in the second: looked up again it is in that
    /// wrap's own buffer, and where it was recorded it is shown until the span goes. So is a root view another span has too.
    #[test]
    fn an_address_is_shown_where_it_was_recorded_until_that_goes() {
        let name = "an_address_is_shown_where_it_was_recorded_until_that_goes";
        if super::super::metal().is_none() {
            println!("SKIPPED {name}: no Metal bridge");
            return;
        }
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        // SAFETY: three contiguous 64 KiB pages we wrap separately.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 3 << 16, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        assert_ne!(base, 0);
        for k in 0..3 {
            wrap(base + (k << 16), 1 << 16);
        }
        let (buffer, skip) = (base as u64 + 0x100, 0x1_0000u64);
        let place = translate(buffer, 0x1_8000).expect("a span");
        let mut stream = super::super::Stream::default();
        stream.fill(place.handle, place.offset + skip, 0x8000, 0);
        stream.fix_place(0, 1, buffer + skip, 0x8000);
        let (words, bytes) = stream.resolved(|va, len, _| resolve(va, len)).expect("the second page's wrap has it whole");
        assert_eq!(stream.first_gone(&words, &bytes, shown), None);
        // (The place of a byte beside it is not its place.)
        assert!(shown(buffer + skip, &|p| (p.0, p.1) == (place.handle, place.offset + skip)));
        assert!(!shown(buffer + skip + 1, &|p| (p.0, p.1) == (place.handle, place.offset + skip)));
        // The first page goes, and the span with it: the second page's wrap stands.
        unwrap(base, 1 << 16);
        assert!(translate(buffer + skip, 0x8000).is_some());
        let gone = stream.first_gone(&words, &bytes, shown).expect("gone");
        assert_eq!((gone.0, gone.1, gone.2[0]), (buffer + skip, 0x8000, [place.handle, place.offset + skip]));
        unwrap(base + (1 << 16), 2 << 16);
        // SAFETY: ours, no longer used.
        unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };
    }

    /// `WINMAC_M4_VIS_ALIAS=3`: whatever is asked for of a buffer over a step's edge, and of one inside it, is at one address,
    /// from the first question on; what lies beside it stays where it was.
    #[test]
    fn a_buffer_over_an_edge_has_one_address() {
        let name = "a_buffer_over_an_edge_has_one_address";
        if super::super::metal().is_none() {
            println!("SKIPPED {name}: no Metal bridge");
            return;
        }
        use super::super::given;
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        let _one = given::alone();
        // SAFETY: four contiguous 64 KiB pages we wrap separately.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 4 << 16, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        assert_ne!(base, 0);
        for k in 0..4 {
            wrap(base + (k << 16), 1 << 16);
        }
        let va = |at: u64| base as u64 + at;
        let one = |at: u64, len: u64| {
            let p = translate(va(at), len).expect("wrapped");
            assert!(p.left as u64 >= len);
            p
        };
        // Beside: at the start of the first step, and in the last one.
        let (low, high) = (one(0x1000, 0x1000), one(0x3_4000, 0x100));
        let before = homes();
        // Over the first edge, and a smaller one inside it that is not over any.
        let (long, short) = ((va(0x8000), 0x1_0000u64), (va(0x9000), 0x200u64));
        let (long_id, short_id) = (0x7001_0000usize, 0x7002_0000usize);
        crate::shadow::register(long_id, long.0, long.1);
        buffer_made(long.0, long.1);
        crate::shadow::register(short_id, short.0, short.1);
        let first = one(0x9010, 0x10);
        assert_eq!(homes(), (before.0 + 1, before.1 + 0x1_0000));
        assert_ne!(first.handle, low.handle);
        for (at, len) in [(0x8000, 0x1_0000), (0x8000, 4), (0xfff0, 0x20), (0x1_0000, 0x100), (0x1_7ffc, 4), (0x9000, 0x200)] {
            for _ in 0..2 {
                let p = one(at, len);
                assert_eq!((p.handle, p.gpu), (first.handle, first.gpu + at - 0x9010), "{at:#x}");
            }
            let p = translate_root_view(va(at)).expect("a root view");
            assert_eq!((p.handle, p.gpu, p.id.is_some()), (first.handle, first.gpu + at - 0x9010, true), "root {at:#x}");
        }
        assert_eq!((one(0x1000, 0x1000), one(0x3_4000, 0x100)), (low, high));
        assert_eq!((one(0, 0x8000).handle, one(0x7ffc, 4).handle, one(0x1_8000, 0x8000).handle != first.handle), (low.handle, low.handle, true));
        // Only what was given through both addresses clashes: nothing here, until somebody writes through the step.
        given::mark(first.gpu, 0x10, given::Use::ViewWrites);
        given::mark(one(0x9010, 0x10).gpu, 0x10, given::Use::Counts);
        assert_eq!(clashes(long.0, long.1), 0);
        let step = low.gpu - 0x1000;
        given::mark(step + 0x9010, 0x10, given::Use::Counts);
        assert_eq!((clashes(long.0, long.1), clashes(short.0, short.1)), (given::why::CLASH, given::why::CLASH));
        assert_eq!((clashes(va(0x9200), 0x100), clashes(va(0x2_0000), 0x2_0000), clashes(va(0x3_0000), 0x2_0000)), (0, 0, given::why::UNKNOWN));
        // A step nobody wrote through goes, then one more, and the home with it: what was written through the home is waited for.
        given::gone_since();
        unwrap(base + (3 << 16), 1 << 16);
        assert!(!given::gone_since());
        unwrap(base + (1 << 16), 1 << 16);
        assert!(given::gone_since());
        assert_eq!(homes(), before);
        assert_eq!(one(0x9010, 0x10).gpu, step + 0x9010);
        // So is what was written through the first step itself, once that goes.
        given::mark(low.gpu, 0x10, given::Use::To);
        unwrap(base, 1 << 16);
        assert!(given::gone_since());
        crate::shadow::unregister(short_id, short.0);
        crate::shadow::unregister(long_id, long.0);
        unwrap(base, 4 << 16);
        // SAFETY: ours, no longer used.
        unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };
    }

    /// `WINMAC_M4_VIS_ALIAS=3`: bytes over a step's edge that no title buffer is known for get a span of their own when they are asked
    /// for. Both addresses are known to be of the same bytes, no new buffer begins with old marks, and what was said of a barrier is
    /// asked again.
    #[test]
    fn a_span_nobody_has_as_a_home_is_a_second_address() {
        let name = "a_span_nobody_has_as_a_home_is_a_second_address";
        if super::super::metal().is_none() {
            println!("SKIPPED {name}: no Metal bridge");
            return;
        }
        use super::super::given;
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        let _one = given::alone();
        // SAFETY: three contiguous 64 KiB pages we wrap separately.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 3 << 16, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        assert_ne!(base, 0);
        let va = |at: u64| base as u64 + at;
        for k in 0..3u64 {
            let wiped = given::wiped();
            wrap(va(k << 16) as usize, 1 << 16);
            assert_eq!(given::wiped(), wiped + 1, "step {k}");
        }
        let asked = |at: u64, len: u64| given::buffer(va(at), len);
        let (first, second) = (translate(va(0x8000), 0x100).expect("a step"), translate(va(0x1_0000), 0x100).expect("a step"));
        // One copy goes over the first edge, a program's view over the second.
        for (k, from) in [0xff00u64, 0x1_ff00].into_iter().enumerate() {
            let wiped = given::wiped();
            let over = translate(va(from), 0x200).expect("both sides are wrapped");
            assert!(over.left >= 0x200 && ![first.handle, second.handle].contains(&over.handle));
            assert_eq!(given::wiped(), wiped + 1);
            given::mark(over.gpu, 0x200, if k == 0 { given::Use::To } else { given::Use::View });
        }
        assert_eq!((asked(0, 0x3_0000), given::none()), (0, true));
        // Read where the copy wrote, and written where the view reads: each time by a step's own address.
        given::mark(first.gpu + 0x7f00, 0x10, given::Use::Counts);
        assert_eq!([asked(0xff00, 0x100), asked(0, 0xff00), asked(0x1_0000, 0x1_0000)], [given::why::CLASH, 0, 0]);
        given::mark(second.gpu + 0xff00, 0x10, given::Use::ViewWrites);
        assert_eq!([asked(0x1_0000, 0x1_0000), asked(0x1_0000, 0xff00), asked(0x2_0000, 0x1_0000)], [given::why::CLASH, 0, 0]);
        unwrap(base, 3 << 16);
        assert!(given::none());
        // SAFETY: ours, no longer used.
        unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };
    }

    #[test]
    fn bytes_beside_buffers_have_one_answer() {
        let mut b = Bare { span: ((0x100, 0x100), 7), apart: Vec::new() };
        assert_eq!(b.bytes(0x110, 0x120), Bytes::InSpan(0x100, 0x200));
        b.set_apart(0x80, 0x100);
        b.set_apart(0x200, 0x300);
        assert!(b.apart.is_empty(), "beside it");
        for (from, to) in [(0x180, 0x190), (0x120, 0x130), (0x190, 0x1a0), (0x80, 0x108), (0x1f8, 0x300), (0x128, 0x130)] {
            b.set_apart(from, to);
        }
        assert_eq!(b.apart, [(0x100, 0x108), (0x120, 0x130), (0x180, 0x1a0), (0x1f8, 0x200)]);
        assert_eq!(b.bytes(0x100, 0x108), Bytes::InSteps(0x100, 0x108));
        assert_eq!((b.bytes(0x108, 0x109), b.bytes(0x11f, 0x120)), (Bytes::InSpan(0x108, 0x120), Bytes::InSpan(0x108, 0x120)));
        assert_eq!((b.bytes(0x188, 0x198), b.bytes(0x1a0, 0x1f8)), (Bytes::InSteps(0x180, 0x1a0), Bytes::InSpan(0x1a0, 0x1f8)));
        assert_eq!((b.bytes(0x11f, 0x121), b.bytes(0x12f, 0x131), b.bytes(0x110, 0x140)), (Bytes::InBoth, Bytes::InBoth, Bytes::InBoth));
        // Buffers made later: one in the span and one with the steps have one address, one over an end of either not.
        let split = |from, to| b.splits(from, to);
        assert!(!split(0x140, 0x150) && !split(0x120, 0x128) && !split(0x20, 0x100) && !split(0x200, 0x210) && !split(0x80, 0x108));
        assert!(split(0x12f, 0x131) && split(0x110, 0x140) && split(0x100, 0x200));
        b.set_apart(0x100, 0x200);
        assert_eq!(b.apart, [(0x100, 0x200)]);
    }

    /// Four contiguous 64 KiB pages, wrapped one by one but for those from `wrapped` on; none without the Metal bridge.
    fn four_steps(name: &str, wrapped: usize) -> Option<usize> {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
        if super::super::metal().is_none() {
            println!("SKIPPED {name}: no Metal bridge");
            return None;
        }
        // SAFETY: new memory.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 4 << 16, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        assert_ne!(base, 0);
        for k in 0..wrapped {
            wrap(base + (k << 16), 1 << 16);
        }
        Some(base)
    }

    fn free_steps(base: usize) {
        unwrap(base, 4 << 16);
        // SAFETY: of `four_steps`, no longer used.
        unsafe { windows_sys::Win32::System::Memory::VirtualFree(base as *mut _, 0, windows_sys::Win32::System::Memory::MEM_RELEASE) };
    }

    /// A copy of the title's to `at`, as a list records it.
    fn copied_to(at: u64, len: u64) -> Place {
        let p = translate(at, len).expect("wrapped");
        assert!(p.left as u64 >= len);
        super::super::given::mark(p.gpu, len, super::super::given::Use::To);
        p
    }

    /// A program's root view of `at`.
    fn seen_from(at: u64) -> Place {
        let p = translate_root_view(at).expect("wrapped");
        mark_root_view(at, p.gpu, super::super::given::Use::Root);
        p
    }

    /// Runs `test` without and with `WINMAC_FIND_KEPT=1`: what a thread keeps of an answer must go when the answer does.
    fn kept_or_not(test: fn()) {
        for kept in [false, true] {
            super::super::kept::FORCED.set(Some(kept));
            test();
        }
        super::super::kept::FORCED.set(None);
    }

    /// What a player's Mac did all the time: a program has a root view of memory in no buffer, through a span over several steps, and
    /// the title copies to addresses behind it, elsewhere each time.
    #[test]
    fn copies_behind_a_root_view_in_no_buffer_have_its_address() {
        kept_or_not(copies_behind_a_root_view);
    }

    fn copies_behind_a_root_view() {
        use super::super::given;
        let _one = given::alone();
        let Some(base) = four_steps("copies_behind_a_root_view_in_no_buffer_have_its_address", 4) else { return };
        let va = |at: u64| base as u64 + at;
        // One of the title's buffers is in there already, and a view of it was made.
        let (own, own_id) = ((va(0x1_4000), 0x2000u64), 0x7003_0000usize);
        crate::shadow::register(own_id, own.0, own.1);
        let before = translate(own.0 + 0x100, 0x100).expect("wrapped");
        given::mark(before.gpu, 0x100, given::Use::View);
        let steps: Vec<u64> = (0..4).map(|k| translate(va(k << 16), 1).expect("wrapped").gpu).collect();

        let root = seen_from(va(0x2080));
        assert!(root.id.is_some() && root.left == (4 << 16) - 0x2080);
        assert!(steps.iter().enumerate().all(|(k, &gpu)| root.gpu - 0x2080 + ((k as u64) << 16) != gpu), "a span of its own");
        seen_from(va(0x1_6000));
        let (changed, moved) = (given::changed(), move_epoch());
        for round in 0..64u64 {
            // Copies here and there, some of them over an edge between two steps.
            for at in [0x2100 + round * 0x100, 0x1_6000 + round * 0x340, 0x2_ff80 + (round & 1) * 0x40, 0x3_8000 + round * 0x80] {
                let p = copied_to(va(at), 0x100);
                assert_eq!((p.handle, p.gpu), (root.handle, root.gpu - 0x2080 + at), "{round}: {at:#x}");
            }
            assert_eq!(seen_from(va(0x2080)), root);
            assert_eq!(seen_from(va(0x1_6000)).handle, root.handle);
            // The buffer has the address it had, whoever asks.
            assert_eq!(translate(own.0 + 0x100, 0x100), Some(before));
            assert_eq!(copied_to(own.0 + 0x100, 0x100).gpu, before.gpu);
        }
        assert!(given::no_clash(), "all of it has one address");
        assert_eq!((clashes(va(0), 4 << 16), given::changed(), move_epoch()), (0, changed, moved));
        // A buffer over an edge, made later, is there too; so is one inside a step, and what was copied there before is not
        // written through another address than it is read through.
        for (id, at, len) in [(0x7004_0000usize, 0x1_f000u64, 0x2000u64), (0x7005_0000, 0x3_8000, 0x1000)] {
            crate::shadow::register(id, va(at), len);
            let p = translate(va(at) + 0x80, 0x100).expect("wrapped");
            assert_eq!((p.handle, p.gpu), (root.handle, root.gpu - 0x2080 + at + 0x80));
            given::mark(p.gpu, 0x100, given::Use::View);
            crate::shadow::unregister(id, va(at));
        }
        assert!(given::no_clash());
        assert_eq!(move_epoch(), moved);
        // One over an end of the buffer that was there first has the steps' address, all of it.
        let (half, half_id) = ((va(0x1_5000), 0x3000u64), 0x7006_0000usize);
        crate::shadow::register(half_id, half.0, half.1);
        assert_ne!(move_epoch(), moved);
        for at in [0x1_5000, 0x1_7f00] {
            assert_eq!(translate(va(at), 0x100).expect("wrapped").gpu, steps[1] + at - 0x1_0000);
        }
        crate::shadow::unregister(half_id, half.0);
        assert_eq!(translate(va(0x1_7f00), 0x100).expect("wrapped").gpu, steps[1] + 0x7f00);
        assert_eq!(translate(va(0x1_8000), 0x100).expect("wrapped").gpu, root.gpu - 0x2080 + 0x1_8000);
        // A page goes, and the span with it: the steps' own addresses again, and what was written through the span is waited for.
        given::gone_since();
        unwrap(base + (3 << 16), 1 << 16);
        assert!(given::gone_since());
        for k in 0..3 {
            assert_eq!(translate(va((k << 16) + 0x2100), 0x100).expect("wrapped").gpu, steps[k as usize] + 0x2100);
        }
        assert!(translate(va(0x3_0000), 1).is_none());
        crate::shadow::unregister(own_id, own.0);
        free_steps(base);
    }

    /// What was given before the span was, and two spans over the same memory: there the bytes do have two addresses, and are known to.
    #[test]
    fn what_a_root_view_in_no_buffer_came_too_late_for_is_known_to_clash() {
        kept_or_not(what_a_root_view_came_too_late_for);
    }

    fn what_a_root_view_came_too_late_for() {
        use super::super::given;
        let _one = given::alone();
        let Some(base) = four_steps("what_a_root_view_in_no_buffer_came_too_late_for_is_known_to_clash", 2) else { return };
        let va = |at: u64| base as u64 + at;
        // A view in a heap, that nobody makes again.
        let view = translate(va(0x1_2000), 0x100).expect("wrapped");
        given::mark(view.gpu, 0x100, given::Use::View);
        let first = seen_from(va(0x80));
        assert_eq!(first.left, (2 << 16) - 0x80);
        assert!(given::no_clash(), "both only read");
        // A copy beside it, and one to what it shows.
        copied_to(va(0x1_3000), 0x100);
        assert!(given::no_clash());
        assert_eq!(copied_to(va(0x1_2000), 0x100).handle, first.handle);
        assert_eq!((clashes(va(0x1_2000), 0x100), clashes(va(0x1_2100), 0x1000), clashes(va(0), 0x1_2000)), (given::why::CLASH, 0, 0));
        // More memory behind: a root view reaches on into it, through a longer span. What the first one covers stays there.
        for k in 2..4 {
            wrap(base + (k << 16), 1 << 16);
        }
        let second = seen_from(va(0x80));
        assert_eq!(second.left, (4 << 16) - 0x80);
        assert_ne!(second.handle, first.handle);
        let gpu = |p: &Place, at: u64| p.gpu - 0x80 + at;
        let changed = given::changed();
        assert_eq!(copied_to(va(0x2_4000), 0x100).gpu, gpu(&second, 0x2_4000));
        assert_eq!(copied_to(va(0x1_ff80), 0x100).gpu, gpu(&second, 0x1_ff80), "over the first one's end");
        assert_eq!(clashes(va(0x2_4000), 0x100), 0);
        assert_eq!(copied_to(va(0x8000), 0x100).gpu, gpu(&first, 0x8000));
        assert!(given::changed() != changed && clashes(va(0x8000), 0x100) == given::why::CLASH, "the second one's program may read it");
        // With the step that is under both go their addresses.
        unwrap(base, 1 << 16);
        assert_eq!(translate(va(0x1_2000), 0x100).expect("wrapped").gpu, view.gpu);
        assert_eq!(clashes(va(0x1_2000), 0x2_0000), 0);
        free_steps(base);
    }

    /// What happened on the Macs of players after 1 to 28 minutes: the indices of a mesh are the last thing in a step of the pager's
    /// arena, and the reserve behind them runs over the edge. Then both steps had another address from the next root view on, and
    /// what had been given before still had the old one.
    #[test]
    fn packed_indices_at_the_end_of_a_step_leave_both_steps_their_one_address() {
        kept_or_not(packed_indices_at_the_end_of_a_step);
    }

    fn packed_indices_at_the_end_of_a_step() {
        use super::super::given;
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        const STEP: usize = 32 << 20;
        if super::super::metal().is_none() {
            println!("SKIPPED packed_indices_at_the_end_of_a_step_leave_both_steps_their_one_address: no Metal bridge");
            return;
        }
        let _one = given::alone();
        // SAFETY: new memory.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 2 * STEP, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        assert_ne!(base, 0);
        let arena = crate::pager::tests::arena_at(base, 2 * STEP);
        for k in 0..2 {
            wrap(base + k * STEP, STEP);
        }
        let va = |at: usize| (base + at) as u64;
        // The next step begins with something a program writes.
        let written = translate(va(STEP), 0x4000).expect("wrapped");
        given::mark(written.gpu, 0x4000, given::Use::ViewWrites);
        // One block record, nine triangles, 24 indices: they end where the step does.
        let ib = va(STEP - 0x70);
        // SAFETY: ours.
        unsafe { (ib as *mut [u32; 7]).write([1, 9, 0, 0, 0, 0, 0]) };
        let len = crate::bvh::packed_indices(ib);
        assert_eq!(len, 12 + 16 + 36 + 260);
        let read = |len: u64| {
            let p = translate(ib, len).expect("wrapped");
            assert!(p.left as u64 >= len);
            given::mark(p.gpu, len, given::Use::Rays);
            p
        };
        let step = translate(va(0), 1).expect("wrapped").gpu;
        let its = crate::rt::in_its_step(ib, len);
        assert_eq!(its, 0x70, "all of it, and not the reserve");
        assert_eq!(read(its).gpu, step + (STEP - 0x70) as u64);
        // A program that traces rays reads the same indices through a root view.
        assert_eq!(seen_from(ib).gpu, step + (STEP - 0x70) as u64);
        assert_eq!(seen_from(va(STEP + 0x100)).gpu, written.gpu + 0x100);
        assert_eq!(translate(va(STEP + 0x8000), 0x100).expect("wrapped").gpu, written.gpu + 0x8000);
        assert!(given::no_clash() && given::none());
        // With the reserve, as before: a buffer over both steps, and a barrier about everything needs the option from then on.
        assert_ne!(read(len).gpu, step + (STEP - 0x70) as u64);
        assert!(!given::none());
        seen_from(ib);
        assert_ne!(translate(va(STEP + 0x8000), 0x100).expect("wrapped").gpu, written.gpu + 0x8000);
        drop(arena);
        unwrap(base, 2 * STEP);
        // SAFETY: ours, no longer used.
        unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };
    }

    /// The last step before a gap: no other follows it, so the step alone would do for a root view there. One of the title's buffers
    /// lies between it and the root view the span was made for.
    #[test]
    fn a_root_view_in_the_last_step_before_a_gap_has_the_address_of_the_copies() {
        kept_or_not(a_root_view_in_the_last_step);
    }

    fn a_root_view_in_the_last_step() {
        use super::super::given;
        let _one = given::alone();
        let Some(base) = four_steps("a_root_view_in_the_last_step_before_a_gap_has_the_address_of_the_copies", 4) else { return };
        let va = |at: u64| base as u64 + at;
        let (own, own_id) = (va(0x1_4000), 0x7007_0000usize);
        crate::shadow::register(own_id, own, 0x1000);
        let root = seen_from(va(0x80));
        for at in [0x1_8000u64, 0x2_8000, 0x3_4000, 0x3_8000, 0x3_fff0] {
            let copy = copied_to(va(at), 0x10);
            assert_eq!((copy.handle, copy.gpu), (root.handle, root.gpu - 0x80 + at), "{at:#x}");
            for _ in 0..2 {
                let seen = seen_from(va(at));
                assert_eq!((seen.gpu, seen.left as u64, seen.id), (copy.gpu, 0x4_0000 - at, root.id), "{at:#x}");
            }
        }
        // One that writes: were it at another address than the copies, every barrier about everything would need the option.
        let writes = translate_root_view(va(0x3_c000)).expect("wrapped");
        mark_root_view(va(0x3_c000), writes.gpu, given::Use::RootWrites);
        copied_to(va(0x3_c000), 0x100);
        assert!(given::no_clash() && given::none());
        // Memory comes behind it: the home does not reach as far as there is any now, and the view does.
        unwrap(base + (3 << 16), 1 << 16);
        let (root, short) = (seen_from(va(0x80)), seen_from(va(0x2_0080)));
        assert_eq!((short.handle, short.left), (root.handle, 0x1_0000 - 0x80));
        wrap(base + (3 << 16), 1 << 16);
        assert_eq!(seen_from(va(0x2_0080)).left, 0x2_0000 - 0x80);
        crate::shadow::unregister(own_id, own);
        free_steps(base);
    }

    /// A span goes with one of its steps, and is the home of nothing from then on: the next one there is a home of its own.
    #[test]
    fn a_home_in_no_buffer_goes_with_its_span() {
        kept_or_not(a_home_goes_with_its_span);
    }

    fn a_home_goes_with_its_span() {
        use super::super::given;
        let _one = given::alone();
        let Some(base) = four_steps("a_home_in_no_buffer_goes_with_its_span", 4) else { return };
        let va = |at: u64| base as u64 + at;
        let before = bare_homes();
        let first = seen_from(va(0x80));
        assert_eq!((bare_homes(), copied_to(va(0x1_8000), 0x100).handle), (before + (4 << 16), first.handle));
        unwrap(base + (3 << 16), 1 << 16);
        assert_eq!(bare_homes(), before);
        // A shorter one, and after that one as long as the first.
        for steps in [3usize, 4] {
            if steps == 4 {
                unwrap(base + (2 << 16), 1 << 16);
                assert_eq!(bare_homes(), before);
                wrap(base + (2 << 16), 1 << 16);
                wrap(base + (3 << 16), 1 << 16);
            }
            let root = seen_from(va(0x80));
            assert_eq!((root.left, bare_homes()), ((steps << 16) - 0x80, before + (steps << 16)));
            for at in [0x1_8000u64, 0x2_1000, ((steps as u64) << 16) - 0x100] {
                let copy = copied_to(va(at), 0x100);
                assert_eq!((copy.handle, copy.gpu), (root.handle, root.gpu - 0x80 + at), "{steps} steps: {at:#x}");
            }
            assert!(given::no_clash(), "{steps} steps");
        }
        free_steps(base);
        assert_eq!(bare_homes(), before);
    }

    /// Buffers of the title's that begin before the span: what it covers of them stays where their views were made, be they short or
    /// long.
    #[test]
    fn a_buffer_that_begins_before_a_root_views_span_keeps_its_address() {
        kept_or_not(a_buffer_that_begins_before_a_span);
    }

    fn a_buffer_that_begins_before_a_span() {
        use super::super::given;
        // (The long one is only registered: nothing of the memory ahead of the steps is looked at.)
        for (ahead, id) in [(0x2000u64, 0x7008_0000usize), (4 << 20, 0x7009_0000)] {
            let _one = given::alone();
            let Some(base) = four_steps("a_buffer_that_begins_before_a_root_views_span_keeps_its_address", 4) else { return };
            unwrap(base, 1 << 16);
            let va = |at: u64| base as u64 + at;
            let own = va(0x1_0000) - ahead;
            crate::shadow::register(id, own, ahead + 0x4000);
            let view = translate(va(0x1_1000), 0x100).expect("wrapped");
            given::mark(view.gpu, 0x100, given::Use::View);
            let root = seen_from(va(0x1_8000));
            assert_ne!(root.handle, view.handle);
            assert_eq!(copied_to(va(0x1_1000), 0x100), view, "{ahead:#x} ahead");
            assert_eq!(copied_to(va(0x1_4000), 0x100).gpu, root.gpu - 0x4000, "right behind it");
            // The buffer goes, and its view stays in a heap.
            crate::shadow::unregister(id, own);
            assert_eq!(copied_to(va(0x1_1000), 0x100), view, "{ahead:#x} ahead, gone");
            assert_eq!(copied_to(va(0x1_4000), 0x100).gpu, root.gpu - 0x4000);
            assert!(given::no_clash(), "{ahead:#x} ahead");
            free_steps(base);
        }
    }

    #[test]
    fn metal_physical_heap_remaps_slices_coalesces_virtual_spans_and_isolates_unmaps() {
        let name = "metal_physical_heap_remaps_slices_coalesces_virtual_spans_and_isolates_unmaps";
        let Some(m) = super::super::metal() else {
            println!("SKIPPED {name}: no Metal bridge");
            return;
        };
        if !crate::watch::rosetta() {
            println!("SKIPPED {name}: requires Rosetta mach_vm_remap");
            return;
        }
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        const PAGE: usize = 64 << 10;
        let heap = crate::alias::MetalPhysicalHeap::new(4 * PAGE).expect("MetalPhysicalHeap");
        // SAFETY: fresh 4-page VA range to remap onto `heap`.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 4 * PAGE, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        assert_ne!(base, 0);
        // SAFETY: fresh output buffer to receive GPU blit.
        let dst = unsafe { VirtualAlloc(std::ptr::null(), 4 * PAGE, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        assert_ne!(dst, 0);
        wrap(dst, 4 * PAGE);

        for k in 0..4 {
            // SAFETY: `base + k * PAGE` is our committed view, `heap` outlives it.
            assert!(unsafe { heap.alias_view(base + k * PAGE, k * PAGE, PAGE) }, "alias_view page {k}");
            let (handle, off, gpu) = heap.slice(k * PAGE);
            wrap_slice(base + k * PAGE, PAGE, handle, off, gpu);
            // Write distinct sentinel into each page through title VA.
            // SAFETY: inside `base`.
            unsafe { ((base + k * PAGE) as *mut u32).write_volatile(0xa500_0000 | k as u32) };
        }

        // Translating across all 4 contiguous slices of one section must coalesce
        // into a virtual span without creating a new Metal buffer wrap.
        let whole = translate(base as u64, (4 * PAGE) as u64).expect("coalesced virtual span");
        assert!(
            SPANS.read().unwrap().get(&(base, 4 * PAGE)).is_some_and(|w| !w.owned),
            "virtual span must not create an owned Metal span"
        );
        let (sec_handle, _, sec_gpu) = heap.slice(0);
        assert_eq!(whole.handle, sec_handle);
        assert_eq!(whole.offset, 0);
        assert_eq!(whole.gpu, sec_gpu);
        assert_eq!(whole.left, 4 * PAGE);

        // GPU blit from the coalesced virtual span must see CPU writes across all 4 pages.
        let dst_place = translate(dst as u64, (4 * PAGE) as u64).expect("dst wrap");
        let mut s = super::super::Stream::default();
        s.copy((whole.handle, whole.offset), (dst_place.handle, dst_place.offset), (4 * PAGE) as u64);
        let serial = m.submit(&mut s).expect("submit blit");
        assert!(m.wait(serial, std::time::Duration::from_secs(5)) >= serial);
        for k in 0..4 {
            // SAFETY: inside `dst`, GPU finished.
            let got = unsafe { ((dst + k * PAGE) as *const u32).read_volatile() };
            assert_eq!(got, 0xa500_0000 | k as u32, "page {k} GPU readback mismatch");
        }

        // Unmapping page 0 must remove page 0 and the virtual span, while leaving
        // page 1..3 intact and still readable on the GPU.
        let p1_before = translate((base + PAGE) as u64, PAGE as u64).expect("page 1 before");
        unwrap(base, PAGE);
        assert!(translate(base as u64, PAGE as u64).is_none(), "page 0 unmapped");
        let p1_after = translate((base + PAGE) as u64, PAGE as u64).expect("page 1 stays mapped");
        assert_eq!(p1_after.wrap_id, p1_before.wrap_id, "page 1 wrap_id preserved");
        assert_eq!(p1_after.offset, PAGE as u64);
        assert_eq!(p1_after.wrap_offset, 0, "slice wrap_offset is relative to slice start, not section");

        // Detaching page 0 via `metal_detach_view` replaces it with zeroed private
        // pages without disturbing the backing Metal heap or sibling page 1.
        // SAFETY: `base..base + PAGE` is inside our committed allocation.
        assert!(unsafe { crate::alias::metal_detach_view(base, PAGE) }, "metal_detach_view");
        // SAFETY: `base`, `base + PAGE`, and `heap.cpu_address()` are live readable memory.
        unsafe {
            assert_eq!((base as *const u32).read_volatile(), 0, "detached page is zeroed");
            (base as *mut u32).write_volatile(0xdead_beef);
            assert_eq!((heap.cpu_address() as *const u32).read_volatile(), 0xa500_0000, "heap isolated after detach");
            assert_eq!(((base + PAGE) as *const u32).read_volatile(), 0xa500_0001, "sibling page still aliased");
        }

        unwrap(base + PAGE, 3 * PAGE);
        unwrap(dst, 4 * PAGE);
        drop(heap);
        // SAFETY: ours, no longer used.
        unsafe {
            VirtualFree(base as *mut _, 0, MEM_RELEASE);
            VirtualFree(dst as *mut _, 0, MEM_RELEASE);
        }
    }

    /// `WINMAC_METAL_ALIAS_OWN`: the title's pool is wrapped once, in steps nothing is wired of before it is used. A buffer over
    /// two of them has one address. What was read there and never written is counted where it is now, also in a step whose Metal
    /// buffer went and came again. All of it goes with the reservation, and the next one there has buffers over its own memory.
    #[test]
    fn the_pools_own_memory_is_wrapped_once_and_goes_with_its_reservation() {
        let name = "the_pools_own_memory_is_wrapped_once_and_goes_with_its_reservation";
        let Some(m) = super::super::metal() else {
            println!("SKIPPED {name}: no Metal bridge");
            return;
        };
        use super::super::{given, poolheap};
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        const STEP: usize = 4 << 20;
        const LEN: usize = 3 * STEP + (3 << 16);
        let _one = given::alone();
        poolheap::OWN_HERE.set(Some(true));
        let commit = |at: usize| unsafe { VirtualAlloc(at as *const _, LEN, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        let reserve = |at: usize, len: usize| {
            poolheap::reservation(at, len, 0x2040_2000, 0x23, 0x2404, false);
            poolheap::own_reserved(at, len);
        };
        let base = commit(0);
        assert_ne!(base, 0);
        let steps = || -> Vec<(usize, usize, bool)> {
            let map = WRAPS.read().unwrap_or_else(|e| e.into_inner());
            map.range(base..base + LEN).map(|(&at, w)| (at - base, w.len, w.is_lazy_unresident())).collect()
        };
        let before = homes();
        reserve(base, LEN);
        assert_eq!(steps(), [(0, STEP, true), (STEP, STEP, true), (2 * STEP, STEP, true), (3 * STEP, 3 << 16, true)]);

        // Over the first edge: one address for whatever is asked, and only the steps under it are used.
        let over = ((base + STEP - 0x2_0000) as u64, 0x4_0000u64);
        crate::shadow::register(0x7003_0000, over.0, over.1);
        let p = translate(over.0 + 0x100, 4).expect("wrapped");
        let q = translate((base + STEP) as u64, 0x100).expect("wrapped");
        assert_eq!((q.handle, q.gpu), (p.handle, p.gpu + 0x1_ff00));
        assert_eq!(homes(), (before.0 + 1, before.1 + 0x4_0000));
        assert_eq!(steps().iter().map(|s| s.2).collect::<Vec<_>>(), [false, false, true, true]);
        given::mark(p.gpu, 0x1000, given::Use::To);
        given::mark(p.gpu, 0x1200, given::Use::View);

        // In the first step alone, written and read whole; and in the third one, whose buffer goes unused and comes again.
        let (low, far) = ((base as u64 + 0x1_0000, 0x2_0000u64), ((base + 2 * STEP) as u64 + 0x8000, 0x8000u64));
        crate::shadow::register(0x7003_1000, low.0, low.1);
        crate::shadow::register(0x7003_2000, far.0, far.1);
        let at_low = translate(low.0, low.1).expect("wrapped").gpu;
        given::mark(at_low, low.1, given::Use::To);
        given::mark(at_low, low.1, given::Use::View);
        assert_eq!(unwritten(base, base + LEN), (0x2_1200, vec![(over.0, over.1, 0x200)]));
        // (As [`transition_cold_step_in_map`] does it where `WINMAC_METAL_LAZY_STEP_MB` is 4.)
        let old = {
            let mut map = WRAPS.write().unwrap_or_else(|e| e.into_inner());
            let w = map.get_mut(&(base + 2 * STEP)).expect("a step");
            let backing = Arc::new(LazyBacking::new_cold_reaped(base + 2 * STEP, STEP));
            assert!(w.id.is_none_or(|id| super::super::pages::replace_if_unexposed(id, backing.clone())));
            (w.gpu, w.backing) = (0, Some(backing));
            std::mem::take(&mut w.handle)
        };
        bury(old);
        assert_eq!(unwritten(base, base + LEN).0, 0x2_1200);
        given::mark(translate(far.0, 0x800).expect("wrapped again").gpu, 0x800, given::Use::View);
        assert_eq!(unwritten(base, base + LEN), (0x2_1a00, vec![(over.0, over.1, 0x200), (far.0, far.1, 0x800)]));

        // Given back while the title still has its buffers: no step, no span, no home.
        unwrap(base, 0);
        poolheap::own_released(base);
        assert!(steps().is_empty() && translate(low.0, 4).is_none() && !poolheap::own_at(base, 1 << 16));
        assert!(!spans_overlap(&SPANS.read().unwrap_or_else(|e| e.into_inner()), base, LEN));
        assert_eq!(homes(), before);
        for (id, at) in [(0x7003_0000, over.0), (0x7003_1000, low.0), (0x7003_2000, far.0)] {
            crate::shadow::unregister(id, at);
        }
        // SAFETY: ours, no longer used.
        unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };

        // A shorter pool at the same addresses, if they are given again: what the GPU reads there is what is there now.
        if commit(base) == base {
            reserve(base, STEP + (1 << 16));
            assert_eq!(steps(), [(0, STEP, true), (STEP, 1 << 16, true)]);
            // Nobody has read there yet, whatever was read at the GPU's addresses it may have again.
            crate::shadow::register(0x7003_3000, low.0, low.1);
            translate(low.0, low.1).expect("wrapped");
            assert_eq!(unwritten(base, base + LEN), (0, vec![]));
            crate::shadow::unregister(0x7003_3000, low.0);
            let words = |at: usize| at as *mut u32;
            // SAFETY: committed above, and used by nobody else.
            unsafe { words(base + STEP).write_volatile(0x0bad_cafe) };
            let (from, to) = (translate((base + STEP) as u64, 4).expect("wrapped"), translate(base as u64 + 0x100, 4).expect("wrapped"));
            let mut s = super::super::Stream::default();
            s.copy((from.handle, from.offset), (to.handle, to.offset), 4);
            let serial = m.submit(&mut s).expect("submitted");
            assert!(m.wait(serial, std::time::Duration::from_secs(5)) >= serial);
            // SAFETY: as above, and the GPU has finished.
            assert_eq!(unsafe { words(base + 0x100).read_volatile() }, 0x0bad_cafe);
            unwrap(base, 0);
            poolheap::own_released(base);
            assert!(steps().is_empty());
            // SAFETY: ours, no longer used.
            unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };
        } else {
            println!("{name}: the addresses were not given again");
        }
        poolheap::reservation(base, LEN, 0, 0, 0, false);
        poolheap::OWN_HERE.set(None);
    }

    /// A new buffer has none of the marks of the one that was at its GPU address before.
    #[test]
    fn a_buffer_at_a_used_address_begins_without_marks() {
        let name = "a_buffer_at_a_used_address_begins_without_marks";
        let Some(m) = super::super::metal() else {
            println!("SKIPPED {name}: no Metal bridge");
            return;
        };
        use super::super::given;
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        const LEN: usize = 1 << 20;
        let _one = given::alone();
        // SAFETY: fresh pages.
        let at = unsafe { VirtualAlloc(std::ptr::null(), LEN, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        assert_ne!(at, 0);
        let mut had = std::collections::HashSet::new();
        let again = (0..16)
            .filter(|_| {
                let made = wrap_writable(m, at, LEN, true).expect("wrapped");
                assert_eq!(given::uses_of(std::iter::once(made.gpu), 0x1000), (0, 0));
                given::mark(made.gpu, 0x1000, given::Use::View);
                m.release(made.handle);
                !had.insert(made.gpu)
            })
            .count();
        if again == 0 {
            println!("{name}: no address was given again");
        }
        // SAFETY: ours, no longer used.
        unsafe { VirtualFree(at as *mut _, 0, MEM_RELEASE) };
    }

    /// `WINMAC_METAL_ALIAS_OWN`: elsewhere the title may show pages of a section side by side that do not follow each other in it.
    /// A buffer over them has a span then, and with the switch that is its one address, not the section's at one time and the
    /// span's at another. Pages that do follow each other need none.
    #[test]
    fn a_buffer_over_views_of_pages_has_one_address_with_the_pools_own_memory() {
        let name = "a_buffer_over_views_of_pages_has_one_address_with_the_pools_own_memory";
        if super::super::metal().is_none() || !crate::watch::rosetta() {
            println!("SKIPPED {name}: no Metal bridge, or no Rosetta mach_vm_remap");
            return;
        }
        use super::super::{given, poolheap};
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        const PAGE: usize = 64 << 10;
        let _one = given::alone();
        let heap = crate::alias::MetalPhysicalHeap::new(4 * PAGE).expect("MetalPhysicalHeap");
        for own in [false, true] {
            poolheap::OWN_HERE.set(Some(own));
            // SAFETY: fresh pages to remap onto `heap`.
            let base = unsafe { VirtualAlloc(std::ptr::null(), 5 * PAGE, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
            assert_ne!(base, 0);
            for (view, page) in [(0, 0), (1, 2), (3, 2), (4, 3)] {
                // SAFETY: `base + view * PAGE` is our committed view, `heap` outlives it.
                assert!(unsafe { heap.alias_view(base + view * PAGE, page * PAGE, PAGE) });
                let (handle, off, gpu) = heap.slice(page * PAGE);
                wrap_slice(base + view * PAGE, PAGE, handle, off, gpu);
            }
            let ones = [(0x7004_0000usize, base as u64), (0x7004_1000, (base + 3 * PAGE) as u64)];
            for (id, at) in ones {
                crate::shadow::register(id, at, 2 * PAGE as u64);
            }
            let before = homes().0;
            for ((_, at), apart) in ones.into_iter().zip([true, false]) {
                // Over the edge, then in either page alone.
                let whole = translate(at, 2 * PAGE as u64).expect("wrapped");
                let same = [0x10, PAGE as u64 + 0x10].map(|k| translate(at + k, 4).expect("wrapped").gpu == whole.gpu + k);
                assert_eq!(same, [own || !apart; 2], "own {own}, apart {apart}");
            }
            assert_eq!(homes().0 - before, usize::from(own));
            for (id, at) in ones {
                crate::shadow::unregister(id, at);
            }
            unwrap(base, 5 * PAGE);
            assert_eq!(homes().0, before);
            // SAFETY: ours, no longer used.
            unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };
        }
        poolheap::OWN_HERE.set(None);
    }

    /// Two pages of a section that do not follow each other in it, seen side by side: a span over them is a buffer of its own,
    /// so both pages have a second address then, also where the title sees one of them alone. A third page never has.
    #[test]
    fn a_page_under_a_span_of_its_own_has_two_addresses_wherever_the_title_sees_it() {
        use super::super::one_address::{changed, on, why};
        let name = "a_page_under_a_span_of_its_own_has_two_addresses_wherever_the_title_sees_it";
        if super::super::metal().is_none() || !crate::watch::rosetta() {
            println!("SKIPPED {name}: no Metal bridge, or no Rosetta mach_vm_remap");
            return;
        }
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};
        const PAGE: usize = 64 << 10;
        let heap = crate::alias::MetalPhysicalHeap::new(4 * PAGE).expect("MetalPhysicalHeap");
        // SAFETY: fresh pages to remap onto `heap`.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 8 * PAGE, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as usize;
        assert_ne!(base, 0);
        let show = |view: usize, page: usize| {
            // SAFETY: `base + view * PAGE` is our committed view, `heap` outlives it.
            assert!(unsafe { heap.alias_view(base + view * PAGE, page * PAGE, PAGE) }, "alias_view page {page}");
            let (handle, off, gpu) = heap.slice(page * PAGE);
            wrap_slice(base + view * PAGE, PAGE, handle, off, gpu);
        };
        // Side by side: pages 0 and 2, then a gap, pages 2 and 3, a gap, and page 1.
        for (view, page) in [(0, 0), (1, 2), (3, 2), (4, 3), (6, 1)] {
            show(view, page);
        }
        let ask = |view: usize, pages: usize| second_address((base + view * PAGE) as u64 + 16, (pages * PAGE) as u64 - 32);
        assert_eq!([ask(0, 1), ask(1, 1), ask(3, 1), ask(3, 2), ask(6, 1)], [0; 5]);
        assert_eq!([ask(0, 2), ask(6, 2), ask(2, 1), ask(1, 2)], [why::UNKNOWN; 4]);
        // Pages 2 and 3 follow each other in the section: their span is no buffer of its own.
        translate((base + 3 * PAGE) as u64, 2 * PAGE as u64).expect("a span of the section");
        assert_eq!(ask(3, 2), 0);
        let before = changed();
        translate(base as u64, 2 * PAGE as u64).expect("a span with a buffer of its own");
        assert_eq!([ask(0, 1), ask(1, 1), ask(0, 2)], [why::TWICE; 3]);
        assert_eq!(ask(6, 1), 0);
        // The other windows are looked after only with the switch.
        let elsewhere = if on() { why::TWICE } else { 0 };
        assert_eq!([ask(3, 1), ask(3, 2)], [elsewhere; 2]);
        assert_eq!(ask(4, 1), 0);
        let made = changed();
        assert!(!on() || made > before);
        // Page 0 is seen at one more place. (Other tests may do the same beside this one, so the count is only a lower bound.)
        show(7, 0);
        assert_eq!(ask(7, 1), elsewhere);
        assert!(!on() || changed() > made);
        // The span goes with one of its pages; page 2 has one address again.
        let made = changed();
        unwrap(base, PAGE);
        assert_eq!([ask(1, 1), ask(3, 1), ask(3, 2), ask(7, 1)], [0; 4]);
        assert!(!on() || changed() > made);
        unwrap(base, 8 * PAGE);
        drop(heap);
        // SAFETY: ours, no longer used.
        unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };
    }

    #[test]
    fn lazy_backing_wrap_tracks_unmaterialized_and_materialized_state_without_burying_zero() {
        let grave_before = GRAVE.lock().unwrap_or_else(|e| e.into_inner()).len();
        let unmat = Wrap {
            len: LAZY_STEP,
            handle: 0,
            base_offset: 0,
            gpu: 0,
            id: None,
            wrap_id: 9001,
            owned: true,
            touched: AtomicBool::new(false),
            lazy: AtomicBool::new(true),
            backing: Some(Arc::new(LazyBacking::new(0x4000_0000, LAZY_STEP))),
            census_gpu_noted: AtomicBool::new(false),
        };
        assert_eq!(unmat.current_handle(), None);
        assert!(unmat.is_lazy_unresident());
        assert!(!unmat.is_gpu_touched());
        // Burying an unused unmaterialized LazyStep must never enqueue `Gone::Object(0)`.
        bury_wrap(&unmat);
        bury(0);
        collect(0);
        assert_eq!(GRAVE.lock().unwrap_or_else(|e| e.into_inner()).len(), grave_before);

        // Pre-remap deferred materialization sets `handle`/`gpu` while keeping `is_lazy_unresident() == true`.
        // Use a real deferred 4 KiB wrap when the Metal bridge is live so `make_resident` never sees a fake handle.
        let (real_va, real_wrap) = if let Some(metal) = super::super::metal() {
            // SAFETY: standalone 4 KiB test page released at the end of this test.
            let va = unsafe {
                windows_sys::Win32::System::Memory::VirtualAlloc(
                    std::ptr::null(),
                    4096,
                    windows_sys::Win32::System::Memory::MEM_RESERVE
                        | windows_sys::Win32::System::Memory::MEM_COMMIT,
                    windows_sys::Win32::System::Memory::PAGE_READWRITE,
                )
            } as usize;
            let w = metal.wrap_deferred(va as *const u8, 4096).expect("wrap_deferred(4 KiB)");
            (Some((metal, va)), w)
        } else {
            (None, super::super::Wrapped { handle: 0xfeed_beef, gpu: 0x8_4200_0000 })
        };
        let pre_remap = Wrap {
            len: LAZY_STEP,
            handle: 0,
            base_offset: 0,
            gpu: 0,
            id: None,
            wrap_id: 9002,
            owned: true,
            touched: AtomicBool::new(false),
            lazy: AtomicBool::new(true),
            backing: Some(Arc::new(LazyBacking::new_synthetic_for_test(
                0x4200_0000,
                LAZY_STEP,
                Some(real_wrap),
                false,
            ))),
            census_gpu_noted: AtomicBool::new(false),
        };
        assert_eq!(pre_remap.current_handle(), Some(real_wrap.handle));
        assert!(pre_remap.is_lazy_unresident(), "deferred pre-remap buffer is still unresident");
        assert!(!pre_remap.is_gpu_touched());

        let mut m = BTreeMap::new();
        m.insert(0x4200_0000, pre_remap);
        let p = find(&m, 0x4200_1000).expect("resolved synthetic LazyBacking");
        assert_eq!(p.handle, real_wrap.handle);
        assert_eq!(p.gpu, real_wrap.gpu + 0x1000);
        assert_eq!(p.offset, 0x1000);
        let w_after = &m[&0x4200_0000];
        assert!(!w_after.is_lazy_unresident(), "resident after first GPU lookup");
        assert!(w_after.is_gpu_touched());
        if let Some((metal, va)) = real_va {
            metal.release(real_wrap.handle);
            // SAFETY: paired with VirtualAlloc above after handle release.
            unsafe {
                windows_sys::Win32::System::Memory::VirtualFree(
                    va as *mut _,
                    0,
                    windows_sys::Win32::System::Memory::MEM_RELEASE,
                );
            }
        }
    }

    #[test]
    fn single_owned_or_zero_handle_wrap_never_masquerades_as_same_section_in_span_for_root_view() {
        let mut m = BTreeMap::new();
        m.insert(
            0x5000_0000,
            Wrap {
                len: 0x1_0000,
                handle: 0,
                base_offset: 0,
                gpu: 0,
                id: None,
                wrap_id: 9003,
                owned: true,
                touched: AtomicBool::new(false),
                lazy: AtomicBool::new(true),
                backing: Some(Arc::new(LazyBacking::new(0x5000_0000, 0x1_0000))),
                census_gpu_noted: AtomicBool::new(false),
            },
        );
        // Without a Metal bridge, unmaterialized LazyBacking returns `None` cleanly instead of
        // forging a bogus `same_section` virtual span with `handle == 0` / `gpu == 0`.
        if super::super::metal().is_none() {
            assert_eq!(span_for_root_view(&m, 0x5000_1000, 0x5000_0000, 0x5001_0000, 0x5000_0000), None);
            assert_eq!(span(&m, 0x5000_1000, 0x2000), None);
        }
    }

    #[test]
    fn cold_reap_candidate_policy_rejects_touched_resident_aliased_or_non_step_wraps() {
        let make_wrap = |len: usize, handle: Handle, base_offset: usize, owned: bool, touched: bool, lazy: bool, has_backing: bool| Wrap {
            len,
            handle,
            base_offset,
            gpu: 0x9_0000_0000,
            id: None,
            wrap_id: 77_001,
            owned,
            touched: AtomicBool::new(touched),
            lazy: AtomicBool::new(lazy),
            backing: has_backing.then(|| Arc::new(LazyBacking::new(0x6000_0000, len))),
            census_gpu_noted: AtomicBool::new(false),
        };

        // Untouched, unresident (`lazy`), owned, standalone 32 MiB step -> eligible.
        let clean = make_wrap(LAZY_STEP, 0xABCD, 0, true, false, true, false);
        assert!(is_cold_reap_candidate(&clean, false, false, false, false));

        // Any violation disqualifies reaping.
        assert!(!is_cold_reap_candidate(&clean, true, false, false, false), "resident_by_pages");
        assert!(!is_cold_reap_candidate(&clean, false, true, false, false), "pinned");
        assert!(!is_cold_reap_candidate(&clean, false, false, true, false), "overlapping span");
        assert!(!is_cold_reap_candidate(&clean, false, false, false, true), "previously probe-rejected");
        assert!(!is_cold_reap_candidate(&make_wrap(LAZY_STEP, 0xABCD, 0, true, true, true, false), false, false, false, false), "touched");
        assert!(!is_cold_reap_candidate(&make_wrap(LAZY_STEP, 0xABCD, 0, true, false, false, false), false, false, false, false), "not lazy");
        assert!(!is_cold_reap_candidate(&make_wrap(LAZY_STEP, 0xABCD, 0, false, false, true, false), false, false, false, false), "not owned (section slice)");
        assert!(!is_cold_reap_candidate(&make_wrap(LAZY_STEP, 0xABCD, 4096, true, false, true, false), false, false, false, false), "non-zero base_offset");
        assert!(!is_cold_reap_candidate(&make_wrap(LAZY_STEP / 2, 0xABCD, 0, true, false, true, false), false, false, false, false), "non-32-MiB step");
        assert!(!is_cold_reap_candidate(&make_wrap(LAZY_STEP, 0, 0, true, false, true, false), false, false, false, false), "zero handle");
        assert!(!is_cold_reap_candidate(&make_wrap(LAZY_STEP, 0xABCD, 0, true, false, true, true), false, false, false, false), "already LazyBacking");
    }

    #[test]
    fn cold_reap_transitions_unexposed_step_to_lazy_backing_and_preserves_exposed_step() {
        // Use high synthetic title VAs disjoint from other tests in `pages::OWNERS`.
        let at_cold = 0x79_0000_0000usize;
        let at_race = 0x79_0400_0000usize;
        let old_handle_cold = 0xCAFE_0001u64;
        let old_handle_race = 0xCAFE_0002u64;

        let id_cold = super::super::pages::added(at_cold as u64, LAZY_STEP as u64, 0xA_0000_0000, Some(old_handle_cold));
        let id_race = super::super::pages::added(at_race as u64, LAZY_STEP as u64, 0xA_0400_0000, Some(old_handle_race));
        let mut m = BTreeMap::new();
        m.insert(
            at_cold,
            Wrap {
                len: LAZY_STEP,
                handle: old_handle_cold,
                base_offset: 0,
                gpu: 0xA_0000_0000,
                id: id_cold,
                wrap_id: 88_001,
                owned: true,
                touched: AtomicBool::new(false),
                lazy: AtomicBool::new(true),
                backing: None,
                census_gpu_noted: AtomicBool::new(false),
            },
        );
        m.insert(
            at_race,
            Wrap {
                len: LAZY_STEP,
                handle: old_handle_race,
                base_offset: 0,
                gpu: 0xA_0400_0000,
                id: id_race,
                wrap_id: 88_002,
                owned: true,
                touched: AtomicBool::new(false),
                lazy: AtomicBool::new(true),
                backing: None,
                census_gpu_noted: AtomicBool::new(false),
            },
        );

        // 1. Stale `wrap_id` or `handle` is safely skipped without mutating the map.
        assert_eq!(
            transition_cold_step_in_map(&mut m, at_cold, old_handle_cold, 99_999, false, false, false),
            ColdReapOutcome::Skipped
        );

        // 2. Unexposed cold step transitions cleanly to `LazyBacking` (`from_cold_reap = true`,
        //    `handle = 0`, `gpu = 0`, `lazy = true`) and returns `old_handle_cold` for burial.
        assert_eq!(
            transition_cold_step_in_map(&mut m, at_cold, old_handle_cold, 88_001, false, false, false),
            ColdReapOutcome::Reaped { old_handle: old_handle_cold }
        );
        let reaped = m.get(&at_cold).expect("reaped wrap remains tracked in WRAPS");
        assert_eq!(reaped.handle, 0);
        assert_eq!(reaped.gpu, 0);
        assert!(reaped.is_lazy_unresident());
        assert!(!reaped.is_gpu_touched());
        assert_eq!(reaped.current_handle(), None);
        assert!(reaped.backing.as_ref().is_some_and(|b| b.is_from_cold_reap()));
        assert_eq!(reaped.id, id_cold, "page-table id preserved in-place with zero ID churn");

        // 3. Simulate the 1-in-a-million race where `pages::name_buffer` exposes a page of `at_race`
        //    right before `transition_cold_step_in_map` runs: must leave `pages::OWNERS` and `id_race`
        //    100% untouched (zero live GPU zero-window) and NOT reap!
        super::super::pages::name_buffer(at_race as u64, 1 << 16);
        let race_outcome = transition_cold_step_in_map(&mut m, at_race, old_handle_race, 88_002, false, false, false);
        assert_eq!(race_outcome, ColdReapOutcome::RestoredExposed);
        let kept = m.get(&at_race).expect("raced wrap stays live");
        assert_eq!(kept.handle, old_handle_race);
        assert_eq!(kept.id, id_race, "exposed wrap keeps original page-table id untouched");
        assert!(!kept.is_lazy_unresident(), "raced wrap marked non-lazy");
        assert!(kept.backing.is_none());

        // Clean up synthetic `pages::OWNERS` entries so other tests see clean state.
        super::super::pages::buffer_released(at_race as u64, 1 << 16);
        if let Some(w) = m.remove(&at_cold)
            && let Some(id) = w.id
        {
            let (live, _) = super::super::pages::unmap(id, at_cold as u64, LAZY_STEP as u64, |_, _| None);
            if live {
                super::super::pages::free_ids(&[id]);
            }
        }
        if let Some(w) = m.remove(&at_race)
            && let Some(id) = w.id
        {
            let (live, _) = super::super::pages::unmap(id, at_race as u64, LAZY_STEP as u64, |_, _| None);
            if live {
                super::super::pages::free_ids(&[id]);
            }
        }
        if let Some(set) = RESIDENT_BY_PAGES.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            set.remove(&old_handle_race);
        }
    }

    #[test]
    fn cold_reap_boot_window_and_empty_streak_auto_stop_permanently() {
        // Window & cadence checks.
        assert!(!should_run_cold_reap(1470, false), "before start frame");
        assert!(!should_run_cold_reap(1501, false), "off cadence");
        assert!(should_run_cold_reap(1500, false), "at start frame");
        assert!(should_run_cold_reap(2370, false), "old v4.9 last tick (2370) is now well inside the window");
        assert!(should_run_cold_reap(2400, false), "old v4.9 hard cap (2400) no longer stops reaping");
        assert!(should_run_cold_reap(3480, false), "late boot tick inside the widened window");
        assert!(should_run_cold_reap(3570, false), "last cadence tick inside window");
        assert!(!should_run_cold_reap(3600, false), "hard cap at END_FRAME");
        assert!(!should_run_cold_reap(3630, false), "never runs past END_FRAME");
        assert!(!should_run_cold_reap(5400, false), "never runs during late driving");
        assert!(!should_run_cold_reap(1530, true), "auto-stopped latch suppresses all further sweeps");

        // 10 consecutive empty sweeps latch `done = true`, while any non-empty sweep resets streak.
        let streak = AtomicU64::new(0);
        let done = AtomicBool::new(false);
        assert!(!finish_cold_reap_sweep(8, 1500, &streak, &done));
        assert!(!done.load(Ordering::Acquire));
        assert!(!finish_cold_reap_sweep(0, 1530, &streak, &done));
        assert_eq!(streak.load(Ordering::Relaxed), 1);
        assert!(!finish_cold_reap_sweep(4, 1560, &streak, &done), "non-empty sweep resets streak");
        assert_eq!(streak.load(Ordering::Relaxed), 0);
        let mut frame = 1590;
        for i in 1..COLD_REAP_MAX_EMPTY_STREAK {
            assert!(!finish_cold_reap_sweep(0, frame, &streak, &done), "empty sweep {i} of 10 must not auto-stop");
            assert_eq!(streak.load(Ordering::Relaxed), i);
            assert!(!done.load(Ordering::Acquire));
            frame += COLD_REAP_CADENCE_FRAMES;
        }
        assert_eq!(streak.load(Ordering::Relaxed), 9, "9 consecutive empty sweeps: still reaping");
        assert!(finish_cold_reap_sweep(0, frame, &streak, &done), "10th consecutive empty sweep auto-stops");
        assert!(done.load(Ordering::Acquire));

        // A non-empty sweep after 9 empties resets the streak (no premature stop).
        let streak3 = AtomicU64::new(0);
        let done3 = AtomicBool::new(false);
        for k in 0..9u64 {
            assert!(!finish_cold_reap_sweep(0, 1500 + k * COLD_REAP_CADENCE_FRAMES, &streak3, &done3));
        }
        assert!(!finish_cold_reap_sweep(2, 1770, &streak3, &done3));
        assert_eq!(streak3.load(Ordering::Relaxed), 0);
        assert!(!done3.load(Ordering::Acquire));

        // Final cadence tick (`3570`) latches `done = true` even when `batch_steps > 0`; `3540` does not.
        let streak2 = AtomicU64::new(0);
        let done2 = AtomicBool::new(false);
        assert!(!finish_cold_reap_sweep(8, 3540, &streak2, &done2));
        assert!(!done2.load(Ordering::Acquire));
        assert!(finish_cold_reap_sweep(8, 3570, &streak2, &done2));
        assert!(done2.load(Ordering::Acquire));
    }

    #[test]
    fn pin_handle_hasher_mixes_high_bits() {
        // PinHandleHasher mixes high bits into low bits.
        use std::hash::Hasher;
        let mut h1 = PinHandleHasher::default();
        h1.write_u64(0x0000_0001_0000_0010);
        let mut h2 = PinHandleHasher::default();
        h2.write_u64(0x0000_0002_0000_0010);
        assert_ne!(h1.finish(), h2.finish());
    }
}
