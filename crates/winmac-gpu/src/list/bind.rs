//! mac: a stage's root arguments filled in by its pipeline's plan (`WINMAC_BIND_PLAN=1`, `crate::pipeline::plan`) and its
//! tables' slots mirrored in one run (`WINMAC_SLOT_RUN=1`, `crate::descriptor::metal::run`). Both off unless set.

use winmac_shader::emit::root::ParamKind;
use winmac_shader::emit::{ROOT_SRV_VIEW, ROOT_UAV_VIEW, ROOT_VIEW_OFFSET};

use super::lean::Lean;
use super::*;
use crate::descriptor::metal::run::{self, Run, Span};
use crate::metal::stream::ArgFix;
use crate::pipeline::metal::MetalPipeline;
use crate::pipeline::plan::{self, Fill, Mode, Ours, StagePlan, Word};

/// Stages made both ways with `WINMAC_BIND_PLAN=check`, and how many of them differed, since the last line.
static CHECKED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The line of `WINMAC_BIND_PLAN=check` with the frame summary.
pub(crate) fn check_log() {
    if plan::mode() == Mode::Check {
        let [checked, wrong] = [0, 1].map(|k| CHECKED[k].swap(0, Ordering::Relaxed));
        tracing::info!("metal bind plan (WINMAC_BIND_PLAN=check): {checked} stages made both ways since the last line, {wrong} differed");
    }
}

/// The table root parameter `slot` names, and the heap it lies in: its span and its handle.
#[inline]
fn table_at(roots: &[Root], spans: &[Option<Span<'static>>; 2], slot: u8) -> Option<(Span<'static>, u64)> {
    let &Root::Table(handle) = roots.get(usize::from(slot))? else { return None };
    spans.iter().flatten().find(|s| handle >= s.0 && handle < s.1).map(|s| (*s, handle))
}

#[inline]
fn put4(out: &mut [u8], at: u32, value: u32) {
    let at = at as usize;
    out[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

#[inline]
fn put8(out: &mut [u8], at: u32, value: u64) {
    let at = at as usize;
    out[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

impl Recording {
    /// Stage `stage`'s root arguments into `out` and `arg_fixes` (cleared and
    /// reused by the caller to avoid per-draw/dispatch heap allocations).
    pub(super) fn arguments_into(&mut self, p: &MetalPipeline, stage: usize, compute: bool, out: &mut Vec<u8>, arg_fixes: &mut ArgFixes) -> bool {
        let _timed = crate::descriptor::metal::StageTimed::start();
        let mode = plan::mode();
        if mode == Mode::Off {
            return self.arguments_walked(p, stage, compute, out, arg_fixes);
        }
        let Some(plan) = p.plan(stage) else {
            return self.arguments_walked(p, stage, compute, out, arg_fixes);
        };
        let depth_before = self.pending_twin_uses.len();
        self.arguments_planned(p, stage, plan, compute, out, arg_fixes);
        if mode == Mode::Check {
            return self.arguments_checked(p, stage, compute, out, arg_fixes, depth_before);
        }
        true
    }

    /// What the plan gave, against what going through everything gives; the latter is used.
    #[cold]
    #[inline(never)]
    fn arguments_checked(&mut self, p: &MetalPipeline, stage: usize, compute: bool, out: &mut Vec<u8>, arg_fixes: &mut ArgFixes, depth_before: usize) -> bool {
        let shown = |list: &[(Arc<MetalTexture>, bool)]| {
            let mut all: Vec<(usize, bool)> = list.iter().map(|(t, unordered)| (Arc::as_ptr(t) as usize, *unordered)).collect();
            all.sort_unstable();
            all.dedup();
            all
        };
        let depth = shown(&self.pending_twin_uses[depth_before..]);
        self.pending_twin_uses.truncate(depth_before);
        let (bytes, fixes) = (out.clone(), arg_fixes.clone());
        let ok = self.arguments_walked(p, stage, compute, out, arg_fixes);
        CHECKED[0].fetch_add(1, Ordering::Relaxed);
        if !ok || bytes != *out || fixes != *arg_fixes || depth != shown(&self.pending_twin_uses[depth_before..]) {
            static SAID: AtomicU64 = AtomicU64::new(0);
            CHECKED[1].fetch_add(1, Ordering::Relaxed);
            if SAID.fetch_add(1, Ordering::Relaxed) < 20 {
                tracing::warn!(
                    hash = %p.stages[stage].0.hash,
                    compute,
                    ok,
                    first = ?bytes.iter().zip(out.iter()).position(|(a, b)| a != b),
                    lengths = ?(bytes.len(), out.len()),
                    fixes = fixes == *arg_fixes,
                    depth = ?(depth, shown(&self.pending_twin_uses[depth_before..])),
                    "WINMAC_BIND_PLAN=check: a plan gives other root arguments"
                );
            }
        }
        ok
    }

    /// [`Recording::arguments_walked`] by the stage's plan: the same bytes and fixes, in the same order.
    fn arguments_planned(&mut self, p: &MetalPipeline, stage: usize, plan: &StagePlan, compute: bool, out: &mut Vec<u8>, arg_fixes: &mut ArgFixes) {
        out.clear();
        arg_fixes.clear();
        out.extend_from_slice(&plan.bytes);
        let roots = usize::from(compute);
        if stage == 0 && run::on() {
            // The slots all stages of the draw name are gone through after this.
            for plan in (0..p.stages.len()).filter_map(|stage| p.plan(stage)) {
                for table in &plan.tables {
                    if let Some((span, handle)) = table_at(&self.roots[roots], &self.heap_spans, table.slot) {
                        run::ahead(span, handle, &plan.offsets[table.from as usize..table.to as usize]);
                    }
                }
            }
        }
        for fill in &plan.fills {
            match *fill {
                Fill::Begin => self.arg_places.clear(),
                Fill::Word { at, slot, word } => match (word, self.roots[roots].get(usize::from(slot))) {
                    (Word::Constants { dword, count }, Some(Root::Constants(c))) => {
                        let from = c.get(dword as usize..).unwrap_or(&[]);
                        let to = out[at as usize..].as_chunks_mut::<4>().0;
                        for (to, from) in to.iter_mut().zip(from).take(count as usize) {
                            *to = from.to_le_bytes();
                        }
                    }
                    (Word::Table, Some(&Root::Table(handle))) => {
                        let from = match self.heap_spans[0] {
                            Some((start, end, _, _)) if handle >= start && handle < end => Some(start),
                            _ => self.heap_of(handle).map(|(start, _)| start),
                        };
                        put4(out, at, from.map_or(0, |start| (handle - start) as u32));
                    }
                    (Word::Low, Some(&Root::View(address))) => {
                        // The shader reads title memory there through the page table: named, as the D3D12 path makes
                        // sure a copy holds it.
                        if address != 0 {
                            crate::metal::pages::name_covered(address, 1);
                        }
                        put4(out, at, address as u32);
                    }
                    (Word::High, Some(&Root::View(address))) => put4(out, at, (address >> 32) as u32),
                    (Word::Offset | Word::Srv | Word::Uav, Some(&Root::View(address))) => {
                        let place = if address != 0 { self.arg_place(address) } else { None };
                        let dword = match word {
                            Word::Offset => ROOT_VIEW_OFFSET,
                            Word::Srv => ROOT_SRV_VIEW,
                            _ => ROOT_UAV_VIEW,
                        };
                        put4(out, at, self.root_view_value(dword, place).unwrap_or(0));
                        if address != 0 {
                            let byte = at as usize;
                            if word == Word::Offset {
                                arg_fixes.push(ArgFix::WrapOffset { byte, va: address });
                            } else if let Some(first) = self.view_twin().and_then(|tw| tw.pair_first()) {
                                arg_fixes.push(ArgFix::PairIndex { byte, va: address, first, uav: word == Word::Uav });
                            }
                        }
                    }
                    (Word::Threads { dword }, _) => put4(out, at, self.thread_counts.get(dword as usize).copied().unwrap_or(0)),
                    (Word::Seconds, _) => put4(out, at, crate::exposure_rate::step_bits()),
                    // A root parameter of another kind, or never set: 0.
                    _ => {}
                },
                Fill::View { at, slot, kind } => {
                    let address = match self.roots[roots].get(usize::from(slot)) {
                        Some(&Root::View(address)) => address,
                        _ => 0,
                    };
                    let gpu = self.root_view_gpu(&p.stages[stage].0.hash, address, kind, at, arg_fixes);
                    put8(out, at, gpu);
                }
                Fill::Ours { at, what } => {
                    let twin = self.view_twin();
                    let gpu = match what {
                        Ours::Strides => twin.and_then(|t| t.strides()),
                        Ours::Pages => twin.and_then(|t| t.memory()).map(|(table, _)| table),
                        Ours::Addresses => twin.and_then(|t| t.memory()).map(|(_, addresses)| addresses),
                        Ours::Marks => twin.and_then(|t| t.marks()),
                        Ours::Bitmap => crate::metal::pages::bitmap(),
                        Ours::Writes => crate::metal::pages::view_writes(),
                    };
                    put8(out, at, gpu.unwrap_or(0));
                }
            }
        }
        if !plan.tables.is_empty() {
            self.tables_into(p, stage, compute, Some(plan));
        }
    }

    /// Where root view `address` (not 0) is, looked up once a stage.
    fn arg_place(&mut self, address: u64) -> Option<crate::metal::memory::Place> {
        if let Some(&(_, place)) = self.arg_places.iter().find(|&&(a, _)| a == address) {
            return place;
        }
        crate::metal::pages::name_covered(address, 1);
        let place = self.translate_root_view_cached(address);
        self.arg_places.push((address, place));
        place
    }

    /// The GPU address of root view `address` of kind `kind`, at byte `at` of the arguments (looked up again at
    /// submission: `arg_fixes`); ours for none.
    #[inline]
    fn root_view_gpu(&mut self, hash: &str, address: u64, kind: ParamKind, at: u32, arg_fixes: &mut ArgFixes) -> u64 {
        let mode = lean::mode();
        if mode == Lean::Off || address == 0 {
            return self.root_view_sought(hash, address, kind, at, arg_fixes).0;
        }
        let buffers = crate::shadow::lookup_epoch();
        let kept = self.root_rows.get(address, kind, buffers);
        if let Some((len, gpu)) = kept
            && !self.lean.probes(mode)
        {
            self.lean.kept += 1;
            arg_fixes.push(ArgFix::Gpu { byte: at as usize, va: address, len });
            return gpu;
        }
        let (gpu, found) = self.root_view_sought(hash, address, kind, at, arg_fixes);
        if let Some(kept) = kept {
            self.lean.kept += 1;
            // (Another thread may have changed the title's buffers since.)
            if found != Some(kept.0) || kept.1 != gpu {
                self.root_view_differs(address, kind, buffers, kept, (found, gpu));
            }
        } else {
            self.lean.sought += 1;
        }
        if let Some(len) = found {
            self.root_rows.keep(address, kind, buffers, len, gpu);
        }
        gpu
    }

    /// A kept root view is not where it is found now (`WINMAC_DRAW_LEAN=check`, or one looked at again).
    #[cold]
    #[inline(never)]
    fn root_view_differs(&mut self, address: u64, kind: ParamKind, buffers: u64, kept: (u64, u64), found: (Option<u64>, u64)) {
        if crate::shadow::lookup_epoch() != buffers {
            return;
        }
        self.lean.wrong += 1;
        static SAID: AtomicU64 = AtomicU64::new(0);
        if SAID.fetch_add(1, Ordering::Relaxed) < 20 {
            tracing::warn!(address = format_args!("{address:#x}"), ?kind, ?kept, ?found, "WINMAC_DRAW_LEAN: a kept root view is elsewhere");
        }
    }

    /// [`Recording::root_view_gpu`] by looking everything up; with it the view's length, where one wrap has all of it.
    fn root_view_sought(&mut self, hash: &str, address: u64, kind: ParamKind, at: u32, arg_fixes: &mut ArgFixes) -> (u64, Option<u64>) {
        let ours = || crate::metal::pages::no_memory(kind == ParamKind::Uav).unwrap_or(0);
        if address == 0 {
            root_view_note(hash, 2, 0, 0, 0);
            return (ours(), None);
        }
        let (fallback, cap): (u64, u64) = if kind == ParamKind::Cbv { (1 << 16, 1 << 16) } else { (1 << 20, 256 << 20) };
        let len = crate::shadow::buffer_holding(address, 1).map_or(fallback, |(start, len)| (start + len - address).clamp(4, cap));
        crate::metal::pages::name_covered(address, len);
        arg_fixes.push(ArgFix::Gpu { byte: at as usize, va: address, len });
        match self.translate_in_one(address, len) {
            Some((p, in_one)) => {
                if (p.left as u64) < len {
                    root_view_note(hash, 1, address, len, p.left as u64);
                }
                (p.gpu, (in_one && p.left as u64 >= len).then_some(len))
            }
            None => {
                root_view_note(hash, 0, address, len, 0);
                (ours(), None)
            }
        }
    }

    /// Mirrors the slots stage `stage` names in its tables where their records changed, and records the depth textures
    /// and `crate::texback` views they show.
    pub(super) fn tables_into(&mut self, p: &MetalPipeline, stage: usize, compute: bool, plan: Option<&StagePlan>) {
        let (shader, visibility) = &p.stages[stage];
        if let Some(plan) = plan
            && lean::mode() != Lean::Off
            && run::on()
            && self.pending_uav_discards.is_empty()
        {
            // (A stage with a plan is translated.)
            return self.tables_run(plan, compute);
        }
        let Some(translated) = shader.translated() else { return };
        // Discards waiting for a use are looked for slot by slot.
        if !run::on() || !self.pending_uav_discards.is_empty() {
            return self.tables_walked(translated, &shader.hash, *visibility, compute);
        }
        let mut depth = std::mem::take(&mut self.pending_twin_uses);
        let mut run = Run::new(&mut depth);
        let span = |slot: u8| table_at(&self.roots[usize::from(compute)], &self.heap_spans, slot);
        match plan {
            Some(plan) => {
                for table in &plan.tables {
                    if let Some((span, handle)) = span(table.slot) {
                        run.table(span, handle, &plan.offsets[table.from as usize..table.to as usize]);
                    }
                }
            }
            None => {
                for u in translated.used.iter().filter(|u| u.root == RootType::Table) {
                    if let Some((span, handle)) = span(u.slot) {
                        run.table(span, handle, &[u.table_offset_dwords * 4]);
                    }
                }
            }
        }
        let texback = run.finish();
        self.pending_twin_uses = depth;
        for resource in texback {
            self.note_texback(resource);
        }
    }

    /// [`Recording::tables_into`] by `plan` in one run.
    #[inline]
    fn tables_run(&mut self, plan: &StagePlan, compute: bool) {
        let mut depth = std::mem::take(&mut self.pending_twin_uses);
        let mut run = Run::new(&mut depth);
        for table in &plan.tables {
            if let Some((span, handle)) = table_at(&self.roots[usize::from(compute)], &self.heap_spans, table.slot) {
                run.table(span, handle, &plan.offsets[table.from as usize..table.to as usize]);
            }
        }
        let texback = run.finish();
        self.pending_twin_uses = depth;
        for resource in texback {
            self.note_texback(resource);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pipeline::{Shader, Translated};
    use winmac_shader::UsedResource;
    use winmac_shader::emit::{HostShader, StaticSampler, USER_DISPATCH_THREADS, USER_FRAME_SECONDS, UserData, VIEW_STRIDES};
    use winmac_shader::native::{HwStage, ResourceType};
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};

    const BLOCK: u64 = 2 << 20;
    const BLOCKS: u64 = 12;
    /// Slots of the title's view heap, 32 bytes each.
    const SLOTS: u32 = 8192;

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }

        fn below(&mut self, n: u64) -> u64 {
            self.next() % n
        }

        fn of<T: Copy>(&mut self, list: &[T]) -> T {
            list[self.below(list.len() as u64) as usize]
        }

        /// `n` different numbers below `below`, from the least.
        fn some(&mut self, n: u64, below: u64) -> Vec<u8> {
            let mut all: Vec<u8> = (0..n).map(|_| self.below(below) as u8).collect();
            all.sort_unstable();
            all.dedup();
            all
        }
    }

    /// Committed memory, never freed.
    fn memory(bytes: u64) -> u64 {
        for base in [0x21_0000_0000u64, 0x29_0000_0000, 0x31_0000_0000, 0x41_0000_0000, 0] {
            // SAFETY: a fresh allocation.
            let at = unsafe { VirtualAlloc(base as *const _, bytes as usize, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE) } as u64;
            if at != 0 && at + bytes < 1 << 40 {
                return at;
            }
        }
        panic!("no memory below 1 TiB");
    }

    fn bare() -> HostShader {
        HostShader {
            stage: HwStage::Vs,
            dxil: Vec::new(),
            user_data: Vec::new(),
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: Vec::new(),
            root_srvs: Vec::new(),
            root_uavs: Vec::new(),
            root_srv_bytes: Vec::new(),
            memory: false,
            memory_writes: false,
            view_addresses: false,
            heap: false,
            heap_writes: false,
            view_marks: false,
            host_reads: Default::default(),
        }
    }

    fn named(slot: u8, offset: u32) -> UsedResource {
        UsedResource { kind: ResourceType::Srv, root: RootType::Table, table_offset_dwords: offset, lower_bound: 0, stride: 0, dwords: 8, user_data: 0, slot }
    }

    /// A stage that reads its root arguments in every way there is, in any mixture.
    fn stage(rng: &mut Rng) -> Translated {
        let mut host = bare();
        let words = rng.below(4) * rng.below(9);
        let mut at: Vec<u32> = (0..32).collect();
        for k in (1..at.len()).rev() {
            at.swap(k, rng.below(k as u64 + 1) as usize);
        }
        let mut words_left = words as usize;
        while words_left > 0 {
            words_left -= 1;
            let slot = rng.below(20) as u8;
            let Some(index) = at.pop() else { break };
            let mut word = |index, root, dword| host.user_data.push(UserData { index, slot, root, dword });
            match rng.below(12) {
                // A run of constants, as compilers lay them out.
                0..=2 => {
                    let first = rng.below(12) as u32;
                    for k in 0..1 + rng.below(5) as u32 {
                        if k == 0 || at.iter().position(|&a| a == index + k).map(|p| at.swap_remove(p)).is_some() {
                            word(index + k, RootType::Constants, first + k);
                        } else {
                            break;
                        }
                    }
                }
                3..=5 => word(index, RootType::Table, 0),
                6 => word(index, RootType::Descriptor, rng.below(2) as u32),
                7 => word(index, RootType::Descriptor, ROOT_SRV_VIEW),
                8 => word(index, RootType::Descriptor, ROOT_UAV_VIEW),
                9 => word(index, RootType::Descriptor, ROOT_VIEW_OFFSET),
                10 => word(index, RootType::Other(if rng.below(2) == 0 { USER_DISPATCH_THREADS } else { USER_FRAME_SECONDS }), rng.below(4) as u32),
                _ => word(index, rng.of(&[RootType::ResourceHeap, RootType::SamplerHeap, RootType::Other(77), RootType::Descriptor]), 9),
            }
        }
        if rng.below(30) == 0
            && let Some(&twice) = host.user_data.last()
        {
            // A word written twice has no plan.
            host.user_data.push(UserData { root: RootType::Constants, dword: 0, slot: 1, ..twice });
        }
        let some = |rng: &mut Rng| {
            let n = rng.below(4);
            rng.some(n, 20)
        };
        (host.root_cbvs, host.root_srvs, host.root_uavs) = (some(rng), some(rng), some(rng));
        if rng.below(3) == 0 {
            host.root_srvs.push(VIEW_STRIDES);
        }
        if rng.below(20) == 0 {
            // A replaced program's table lists have no plan.
            host.root_srvs.push(crate::shader_replace::SLOT_TABLES);
        }
        (host.memory, host.memory_writes) = (rng.below(2) == 0, rng.below(3) == 0);
        (host.view_addresses, host.view_marks) = (rng.below(3) == 0, rng.below(6) == 0);
        for _ in 0..rng.below(3) {
            host.static_samplers.push(StaticSampler {
                filter: 0x15,
                address: [1; 3],
                mip_lod_bias: 0.0,
                max_anisotropy: 1,
                comparison: 1,
                border: 0,
                min_lod: 0.0,
                max_lod: 12.0,
            });
        }
        let used = (0..rng.below(3) * rng.below(12)).map(|_| named(rng.below(20) as u8, rng.below(24) as u32 * 8)).chain([UsedResource { root: RootType::Constants, ..named(0, 0) }]).collect();
        Translated { host, packed: None, used, format: false }
    }

    /// The title's memory, some of it wrapped, and its view heap with a twin.
    struct World {
        title: u64,
        heap: u64,
        twin: &'static crate::descriptor::metal::MetalHeap,
        deep: Vec<Arc<MetalTexture>>,
    }

    impl World {
        fn new() -> World {
            let title = memory(BLOCKS * BLOCK);
            for b in (0..BLOCKS).filter(|b| b % 4 != 3) {
                crate::metal::memory::wrap((title + b * BLOCK) as usize, BLOCK as usize);
            }
            let heap = memory(u64::from(SLOTS) * 32);
            let twin = Box::leak(Box::new(crate::descriptor::metal::MetalHeap::new(false, SLOTS).expect("a heap")));
            World { title, heap, twin, deep: (0..4).filter_map(|_| crate::metal::texture::for_test()).collect() }
        }

        /// An address in the title's memory, often one of a few, sometimes where no wrap is or none.
        fn address(&self, rng: &mut Rng) -> u64 {
            match rng.below(12) {
                0 => 0,
                1 => self.title + rng.below(BLOCKS) * BLOCK + BLOCK - 256,
                2..=5 => self.title + rng.below(4) * 0x1_0000,
                _ => self.title + (rng.below(BLOCKS * BLOCK) & !15),
            }
        }

        fn root(&self, rng: &mut Rng) -> Root {
            match rng.below(8) {
                0 => Root::None,
                1..=3 => Root::Table(match rng.below(20) {
                    0 => self.heap - 64,
                    1 => self.heap + u64::from(SLOTS - 3) * 32,
                    2 => 0x1000,
                    _ => self.heap + rng.below(u64::from(SLOTS - 32)) * 32,
                }),
                4 | 5 => Root::Constants((0..rng.below(20)).map(|_| rng.next() as u32).collect()),
                _ => Root::View(self.address(rng)),
            }
        }

        /// New records in most slots the stage's tables name, chosen by `choice`; some of the others show a depth
        /// texture. The slots.
        fn write(&self, rng: &mut Rng, choice: &mut Rng, t: &Translated, roots: &[Root]) -> Vec<(u32, u64)> {
            let mut all = Vec::new();
            for u in t.used.iter().filter(|u| u.root == RootType::Table) {
                let Some(&Root::Table(handle)) = roots.get(usize::from(u.slot)) else { continue };
                let at = handle + u64::from(u.table_offset_dwords) * 4;
                if handle < self.heap || handle >= self.heap + u64::from(SLOTS) * 32 || at >= self.heap + u64::from(SLOTS) * 32 {
                    continue;
                }
                let index = ((at - self.heap) / 32) as u32;
                if choice.below(4) > 0 {
                    let va = self.title + (rng.below(3 * BLOCK - 0x1_0000) & !255);
                    let desc = [va as u32, (va >> 32) as u32, 256 * (1 + rng.below(8) as u32), 0];
                    crate::descriptor::create_cbv(std::ptr::null_mut(), &desc, at);
                } else if choice.below(3) == 0 && !self.twin.needs_mirror(index, at) {
                    self.twin.show_depth_for_test(index, self.deep[index as usize % self.deep.len()].clone(), index & 8 != 0);
                }
                all.push((index, at));
            }
            all
        }

        fn recording(&self, compute: bool, roots: &[Root], threads: [u32; 3]) -> Recording {
            let mut r = Recording { heap_spans: [Some((self.heap, self.heap + u64::from(SLOTS) * 32, 32, self.twin)), None], thread_counts: threads, ..Default::default() };
            r.roots[usize::from(compute)] = roots.iter().map(copied).collect();
            r
        }
    }

    fn copied(r: &Root) -> Root {
        match r {
            Root::None => Root::None,
            Root::Table(h) => Root::Table(*h),
            Root::Constants(c) => Root::Constants(c.clone()),
            Root::View(a) => Root::View(*a),
        }
    }

    /// Runs `f` with the switches of the way a stage was always gone through, or of the new ones.
    fn way<R>(new: bool, f: impl FnOnce() -> R) -> R {
        let before = (
            plan::FORCED.replace(Some(if new { Mode::On } else { Mode::Off })),
            run::FORCED.replace(Some(new)),
            crate::metal::kept::FORCED.replace(Some(new)),
        );
        let r = f();
        plan::FORCED.set(before.0);
        run::FORCED.set(before.1);
        crate::metal::kept::FORCED.set(before.2);
        r
    }

    /// Root arguments, fixes, pins and slots are the same by the plan and by going through everything, for pipelines and
    /// roots of every kind, and with one recording that goes on.
    #[test]
    fn a_stages_plan_gives_the_arguments_its_walk_gives() {
        if crate::metal::metal().is_none() {
            return;
        }
        let world = World::new();
        let rng = &mut Rng(9);
        let (mut planned, mut walked, mut words, mut fixes_n, mut slots_n, mut deep_n) = (0, 0, 0, 0, 0, 0);
        for case in 0..2500 {
            let compute = rng.below(3) == 0;
            let mut stages = vec![(Shader::for_test("vertex", stage(rng)), if compute { Visibility::All } else { Visibility::Vertex })];
            if !compute && rng.below(3) > 0 {
                stages.push((Shader::for_test("pixel", stage(rng)), Visibility::Pixel));
            }
            let p = MetalPipeline::for_test(compute, stages, vec![0x55_0000_0100 + case, 0x66_0000_0200 + case]);
            let mut roots: Vec<Root> = (0..rng.below(21)).map(|_| world.root(rng)).collect();
            let threads = std::array::from_fn(|_| rng.below(100) as u32);
            let [mut old, mut new, mut lean] = [(); 3].map(|()| world.recording(compute, &roots, threads));
            for _ in 0..3 {
                for k in 0..p.stages.len() {
                    let t = p.stages[k].0.translated().unwrap();
                    // Both ways find the same slots changed, by other records.
                    let choice = rng.next();
                    let mut go = |r: &mut Recording, by_plan: bool, rng: &mut Rng| {
                        let slots = world.write(rng, &mut Rng(choice), t, &roots);
                        let (mut out, mut fixes) = (vec![0xee; 7], vec![ArgFix::Gpu { byte: 1, va: 2, len: 3 }]);
                        let (ok, pins) = way(by_plan, || crate::metal::memory::collecting(|| r.arguments_into(&p, k, compute, &mut out, &mut fixes)));
                        assert!(ok);
                        for &(index, at) in &slots {
                            assert!(!world.twin.needs_mirror(index, at), "slot {index} is not as its record says");
                        }
                        let depth: Vec<(usize, bool)> = r.pending_twin_uses.drain(..).map(|(t, u)| (Arc::as_ptr(&t) as usize, u)).collect();
                        slots_n += slots.len();
                        (out, fixes, depth, pins)
                    };
                    let a = go(&mut old, false, rng);
                    let b = go(&mut new, true, rng);
                    assert_eq!(a.0, b.0, "case {case} stage {k}: other bytes");
                    assert_eq!(a.1, b.1, "case {case} stage {k}: other fixes");
                    assert_eq!(a.2, b.2, "case {case} stage {k}: other depth textures");
                    if slots_free(t, &roots) {
                        assert_eq!(a.3.handles(), b.3.handles(), "case {case} stage {k}: other pins");
                        assert_eq!((a.3.had_miss, a.3.own_miss), (b.3.had_miss, b.3.own_miss), "case {case} stage {k}: other misses");
                    }
                    // `WINMAC_DRAW_LEAN` gives the same as well.
                    let before = lean::FORCED.replace(Some(if case & 1 == 0 { Lean::On } else { Lean::Check }));
                    let c = go(&mut lean, true, rng);
                    lean::FORCED.set(before);
                    assert_eq!((&a.0, &a.1, &a.2), (&c.0, &c.1, &c.2), "case {case} stage {k}: other arguments by the lean way");
                    if slots_free(t, &roots) {
                        assert_eq!((b.3.handles(), b.3.had_miss, b.3.own_miss), (c.3.handles(), c.3.had_miss, c.3.own_miss), "case {case} stage {k}: other pins by the lean way");
                    }
                    if p.plan(k).is_some() { planned += 1 } else { walked += 1 }
                    (words, fixes_n, deep_n) = (words + a.0.len() / 4, fixes_n + a.1.len(), deep_n + a.2.len());
                }
                // Some of the roots change before the next draw.
                for _ in 0..rng.below(4) {
                    if !roots.is_empty() {
                        let k = rng.below(roots.len() as u64) as usize;
                        roots[k] = world.root(rng);
                    }
                }
                for r in [&mut old, &mut new, &mut lean] {
                    r.roots[usize::from(compute)] = roots.iter().map(copied).collect();
                }
            }
        }
        println!("{planned} Stufen nach Plan, {walked} ohne Plan; {words} Worte, {fixes_n} spaeter zu setzende, {slots_n} Plaetze, {deep_n} mit Tiefentextur");
        assert!(planned > 5 * walked && walked > 100 && fixes_n > 5000 && slots_n > 5000 && deep_n > 500);
    }

    /// Whether the stage names no slot of the heap, so that what it pins is its root views' alone.
    fn slots_free(t: &Translated, roots: &[Root]) -> bool {
        !t.used.iter().any(|u| u.root == RootType::Table && matches!(roots.get(usize::from(u.slot)), Some(Root::Table(_))))
    }

    /// `WINMAC_BIND_PLAN=check` finds no difference, and finds one that is there.
    #[test]
    fn the_check_sees_a_wrong_plan() {
        if crate::metal::metal().is_none() {
            return;
        }
        let world = World::new();
        let mut host = bare();
        host.user_data = vec![UserData { index: 0, slot: 0, root: RootType::Constants, dword: 0 }];
        let p = MetalPipeline::for_test(true, vec![(Shader::for_test("compute", Translated { host, packed: None, used: Vec::new(), format: false }), Visibility::All)], vec![0]);
        let roots = [Root::Constants(vec![0x1234_5678, 9])];
        let mut r = world.recording(true, &roots, [1; 3]);
        let (mut out, mut fixes) = (Vec::new(), Vec::new());
        plan::FORCED.set(Some(Mode::Check));
        let before = CHECKED[1].load(Ordering::Relaxed);
        assert!(r.arguments_into(&p, 0, true, &mut out, &mut fixes));
        assert_eq!(out[..4], 0x1234_5678u32.to_le_bytes());
        assert_eq!(CHECKED[1].load(Ordering::Relaxed), before);
        out[0] ^= 1;
        assert!(r.arguments_checked(&p, 0, true, &mut out, &mut fixes, 0));
        assert_eq!(CHECKED[1].load(Ordering::Relaxed), before + 1);
        assert_eq!(out[..4], 0x1234_5678u32.to_le_bytes(), "the walk's arguments are used");
        plan::FORCED.set(None);
    }

    /// How long a stage's arguments take both ways (`--ignored --nocapture`): the plan alone, with what is kept of
    /// addresses, and with the slots of its tables, eight new ones a stage.
    #[test]
    #[ignore = "a measurement"]
    fn how_long_a_stage_takes() {
        if crate::metal::metal().is_none() {
            return;
        }
        let world = World::new();
        let rng = &mut Rng(5);
        let mut kinds = Vec::new();
        for k in 0..64u32 {
            let mut host = bare();
            let word = |index, slot, root, dword| UserData { index, slot, root, dword };
            // Three tables, four constants, two root views read through the heap, one's address.
            host.user_data = vec![
                word(0, 0, RootType::Table, 0),
                word(1, 1, RootType::Table, 0),
                word(2, 2, RootType::Table, 0),
                word(3, 3, RootType::Constants, 0),
                word(4, 3, RootType::Constants, 1),
                word(5, 3, RootType::Constants, 2),
                word(6, 3, RootType::Constants, 3),
                word(7, 4, RootType::Descriptor, ROOT_VIEW_OFFSET),
                word(8, 4, RootType::Descriptor, ROOT_SRV_VIEW),
                word(9, 5, RootType::Descriptor, ROOT_VIEW_OFFSET),
                word(10, 5, RootType::Descriptor, ROOT_SRV_VIEW),
            ];
            host.root_cbvs = vec![6, 7];
            host.root_srvs = vec![VIEW_STRIDES];
            (host.memory, host.memory_writes, host.view_addresses) = (true, true, k % 2 == 0);
            let used = (0..12).map(|n| named((n / 4) as u8, n % 4 * 8)).collect();
            kinds.push(MetalPipeline::for_test(false, vec![(Shader::for_test("vertex", Translated { host, packed: None, used, format: false }), Visibility::Vertex)], vec![0x55_0000_0100]));
        }
        // As many as the heap has slots for: each stage names slots of its own.
        const DRAWS: usize = 640;
        const ROUNDS: usize = 101;
        println!("ns je Stufe (11 Nutzerworte, 2 Wurzelkonstanten, 12 Tabellenplaetze), Median und beste von {ROUNDS} Runden zu {DRAWS} Stufen");
        for (name, fresh) in [("ohne neue Plaetze", 0u64), ("mit 8 neuen Plaetzen", 8)] {
            let ways: [(&str, [bool; 3]); 4] =
                [("alt", [false; 3]), ("Plan", [true, false, false]), ("Plan, Adressen", [true, false, true]), ("Plan, Adressen, Lauf", [true; 3])];
            let mut took: Vec<Vec<f64>> = vec![Vec::new(); ways.len()];
            let mut recordings = ways.map(|_| world.recording(false, &[], [1; 3]));
            for round in 0..ROUNDS + 4 {
                for (n, (_, [by_plan, by_run, kept])) in ways.iter().enumerate() {
                    let draws: Vec<Vec<Root>> = (0..DRAWS)
                        .map(|d| {
                            let first = (d as u64 * 12) % u64::from(SLOTS - 16);
                            let table = |t: u64| Root::Table(world.heap + (first + t * 4) * 32);
                            let near = |rng: &mut Rng| Root::View(world.title + rng.below(3) * BLOCK + (rng.below(BLOCK - 0x1_0000) & !255));
                            for s in 0..fresh {
                                let va = world.title + (rng.below(3 * BLOCK - 0x1_0000) & !255);
                                crate::descriptor::create_cbv(std::ptr::null_mut(), &[va as u32, (va >> 32) as u32, 256, 0], world.heap + (first + s) * 32);
                            }
                            vec![table(0), table(1), table(2), Root::Constants(vec![1, 2, 3, d as u32]), near(rng), near(rng), near(rng), near(rng)]
                        })
                        .collect();
                    plan::FORCED.set(Some(if *by_plan { Mode::On } else { Mode::Off }));
                    run::FORCED.set(Some(*by_run));
                    crate::metal::kept::FORCED.set(Some(*kept));
                    let r = &mut recordings[n];
                    let (mut out, mut fixes) = (Vec::new(), Vec::new());
                    let begin = std::time::Instant::now();
                    let ((), pins) = crate::metal::memory::collecting(|| {
                        for (d, roots) in draws.into_iter().enumerate() {
                            r.roots[0] = roots;
                            assert!(r.arguments_into(&kinds[d % kinds.len()], 0, false, &mut out, &mut fixes));
                        }
                    });
                    let ns = begin.elapsed().as_nanos() as f64 / DRAWS as f64;
                    drop(pins);
                    if round >= 4 {
                        took[n].push(ns);
                    }
                }
            }
            for ((way, _), mut t) in ways.iter().zip(took) {
                t.sort_by(f64::total_cmp);
                println!("{name:<22} {way:<22} {:7.1} ({:7.1})", t[t.len() / 2], t[0]);
            }
        }
        plan::FORCED.set(None);
        run::FORCED.set(None);
        crate::metal::kept::FORCED.set(None);
    }

    include!("bank.rs");
    include!("targets.rs");
}
