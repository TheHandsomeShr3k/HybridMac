//! Mac (`WINMAC_M5_RAW_COALESCE_V2=1`, `emit::Options::m5_raw_coalesce_v2`):
//! Wave 7 `W7-2` generalized contiguous read-only `dx.op.rawBufferLoad.{f32,i32}`
//! coalescing & same-offset deduplication across Compute, Mesh, Pixel, and Vertex stages.
//!
//! Extends `wide_window_v2` to capture the scalar RO bursts left behind in:
//! - City skinning & cloth (people, what they wear, and the motion of
//!   soft and of rigid parts),
//! - Nighttime shadow masks, and
//! - Nighttime/Daytime shadow & G-Buffer Mesh shaders (`402/1,643` scalar `RBLd`s in top-20 MS).
//!
//! Key 0-ULP extensions beyond `wide_window_v2`:
//! 1. Canonical algebraic byte-address decomposition in `Z/2^32Z`: handles constant byte
//!    offsets (`0, 4, 8, 12`), distributive scaled element indexing (`Shl(Add(i, k), s)`,
//!    `Mul(Add(i, k), 4|8|12|16)`), associative/commutative `Add(a, b)` canonicalization
//!    (`add(C, base)` == `add(base, C)`), and bit-disjoint `Or(x, C)`.
//! 2. Widened RO-safe inter-load window (`MAX_STEP_GAP = 48`, `MAX_SPAN = 64`) bridging
//!    unpack/conversion ALU between consecutive word loads without exploding register lifetimes.
//! 3. Same-offset RO load deduplication + placement flexibility (hoist to earliest load OR
//!    keep in-place when all earlier extracts follow `first_inst`).
//!
//! Strict safety invariants:
//! - Strictly read-only SRV handles (`is_ro_annotated_handle`: `(p0 & 0x1000) == 0`).
//! - Strictly contiguous word runs (`off, off+4, ...`, max 4 dwords / `mask=15`, zero gap reads).
//! - Zero intervening side-effecting ops or `dx.op.barrier`.
//! - Exact 32-bit unsigned non-wrap proof via `u32_bounds_with_threads` (or `checked_add` for
//!   constant / structured offsets).

use std::collections::{HashMap, HashSet};

use super::super::{Bin, Module, Op, Term, V, for_each_operand};
use super::Effect;

/// Maximum per-step instruction distance between consecutive contiguous RO loads.
const MAX_STEP_GAP: usize = 48;
/// Maximum total instruction span for a merged 2..=4 dword RO burst (bounds reg pressure).
const MAX_SPAN: usize = 64;

/// Canonical structural key for a runtime byte address after peeling constant `Z/2^32Z` offsets.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum AddrKey {
    /// Pure constant byte offset (`base == 0`).
    ConstZero,
    /// Arbitrary SSA value.
    Val(u32),
    /// Scaled `(val << shift)` (`1 <= shift <= 4`).
    Shl(u32, u32),
    /// Scaled `(val * stride)` (`stride` in `{4, 8, 12, 16}`).
    Mul(u32, u32),
    /// Commutative sum of two canonical non-zero terms (`lo <= hi`).
    Sum(Box<AddrKey>, Box<AddrKey>),
}

impl Module {
    /// Decomposes byte address `a` into `(AddrKey, u32_const_offset)` in `Z/2^32Z` (depth <= 4).
    fn decompose_byte_addr(
        &self,
        a: V,
        threads: Option<[u32; 3]>,
        depth: u8,
    ) -> Option<(AddrKey, u32)> {
        if let Some(c) = self.int_value(a) {
            return Some((AddrKey::ConstZero, c as u32));
        }
        let V::Inst(idx) = a else {
            return None;
        };
        if depth == 0 {
            return Some((AddrKey::Val(idx), 0));
        }
        match self.insts[idx as usize].op {
            Op::Bin(Bin::Add, x, y) => {
                let (kx, ox) = self.decompose_byte_addr(x, threads, depth - 1)?;
                let (ky, oy) = self.decompose_byte_addr(y, threads, depth - 1)?;
                let off = ox.wrapping_add(oy);
                let key = match (kx, ky) {
                    (AddrKey::ConstZero, k) | (k, AddrKey::ConstZero) => k,
                    (a_k, b_k) => {
                        if a_k <= b_k {
                            AddrKey::Sum(Box::new(a_k), Box::new(b_k))
                        } else {
                            AddrKey::Sum(Box::new(b_k), Box::new(a_k))
                        }
                    }
                };
                Some((key, off))
            }
            Op::Bin(Bin::Or, x, y) => {
                if let Some(c) = self.int_value(y) {
                    let c = c as u32;
                    if (self.u32_bounds_with_threads(x, threads).1 & c) == c {
                        let (kx, ox) = self.decompose_byte_addr(x, threads, depth - 1)?;
                        return Some((kx, ox.wrapping_add(c)));
                    }
                }
                if let Some(c) = self.int_value(x) {
                    let c = c as u32;
                    if (self.u32_bounds_with_threads(y, threads).1 & c) == c {
                        let (ky, oy) = self.decompose_byte_addr(y, threads, depth - 1)?;
                        return Some((ky, oy.wrapping_add(c)));
                    }
                }
                Some((AddrKey::Val(idx), 0))
            }
            Op::Bin(Bin::Shl, x, sh_v) => {
                if let Some(sh) = self
                    .int_value(sh_v)
                    .filter(|&s| (1..=4).contains(&s))
                    .map(|s| s as u32)
                    && let Some((kx, ox)) = self.decompose_byte_addr(x, threads, depth - 1)
                {
                    match kx {
                        AddrKey::ConstZero => {
                            return Some((AddrKey::ConstZero, ox.wrapping_shl(sh)));
                        }
                        AddrKey::Val(vi) => {
                            return Some((AddrKey::Shl(vi, sh), ox.wrapping_shl(sh)));
                        }
                        _ => {}
                    }
                }
                Some((AddrKey::Val(idx), 0))
            }
            Op::Bin(Bin::Mul, x, y) => {
                let pair = if let Some(m) = self.int_value(y) {
                    Some((x, m))
                } else if let Some(m) = self.int_value(x) {
                    Some((y, m))
                } else {
                    None
                };
                if let Some((base_v, stride)) = pair
                    && matches!(stride, 4 | 8 | 12 | 16)
                    && let Some((kb, ob)) = self.decompose_byte_addr(base_v, threads, depth - 1)
                {
                    let su = stride as u32;
                    match kb {
                        AddrKey::ConstZero => {
                            return Some((AddrKey::ConstZero, ob.wrapping_mul(su)));
                        }
                        AddrKey::Val(vi) => {
                            return Some((AddrKey::Mul(vi, su), ob.wrapping_mul(su)));
                        }
                        _ => {}
                    }
                }
                Some((AddrKey::Val(idx), 0))
            }
            _ => Some((AddrKey::Val(idx), 0)),
        }
    }

    /// Runs `WINMAC_M5_RAW_COALESCE_V2=1` (`W7-2`): generalized contiguous RO `rawBufferLoad`
    /// coalescing & same-offset deduplication.
    pub(crate) fn raw_coalesce_v2(&mut self, threads: Option<[u32; 3]>) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let effects = self.effects();
        let reached = self.reached();

        let mut ro_handles: HashSet<V> = HashSet::new();
        for i in 0..self.insts.len() {
            let v = V::Inst(i as u32);
            if self.is_ro_annotated_handle(v) {
                ro_handles.insert(v);
            }
        }
        if ro_handles.is_empty() {
            return false;
        }

        let mut users: Vec<Vec<u32>> = vec![Vec::new(); self.insts.len()];
        let mut term_used: Vec<bool> = vec![false; self.insts.len()];
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &i in blk.phis.iter().chain(&blk.body) {
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Inst(u) = v {
                        users[u as usize].push(i);
                    }
                });
            }
            if let Some(Term::CondBr(V::Inst(c), ..)) = blk.term {
                term_used[c as usize] = true;
            }
        }

        struct LoadItem {
            off: u32,
            lanes: u32,
            addr: V,
            inst: u32,
            extracts: Vec<(u32, u32)>,
        }
        struct CoalesceRewrite {
            block: usize,
            first_inst: u32,
            hoist_before: Option<u32>,
            new_mask: u8,
            redirects: Vec<(u32, u32)>,
        }

        let mut rewrites: Vec<CoalesceRewrite> = Vec::new();
        let mut dedup_redirects: Vec<(u32, u32, u32)> = Vec::new();
        let mut claimed: HashSet<u32> = HashSet::new();

        let is_blocking = |m: &Self, effects: &[Effect], mid: u32| -> bool {
            m.has_effect(effects, mid)
                || matches!(
                    &m.insts[mid as usize].op,
                    Op::Call(f, _) if m.funcs[*f as usize].name == "dx.op.barrier"
                )
        };

        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] || blk.body.len() < 2 {
                continue;
            }
            let mut pos_of: HashMap<u32, usize> = HashMap::with_capacity(blk.body.len());
            for (pos, &i) in blk.body.iter().enumerate() {
                pos_of.insert(i, pos);
            }

            // Key: `(func_id, handle, canonical_base, is_struct)`
            let mut groups: HashMap<(u32, V, AddrKey, bool), Vec<LoadItem>> = HashMap::new();
            for &i in &blk.body {
                let Op::Call(f, args) = &self.insts[i as usize].op else {
                    continue;
                };
                if args.len() != 6 || self.int_value(args[0]) != Some(139) {
                    continue;
                }
                let fname = self.funcs[*f as usize].name.as_str();
                if fname != "dx.op.rawBufferLoad.f32" && fname != "dx.op.rawBufferLoad.i32" {
                    continue;
                }
                let (h, addr, elem_off, mask_v, align_v) =
                    (args[1], args[2], args[3], args[4], args[5]);
                let lanes = match self.int_value(mask_v) {
                    Some(1) => 1u32,
                    Some(3) => 2u32,
                    Some(7) => 3u32,
                    _ => continue,
                };
                if self.int_value(align_v) != Some(4) || !ro_handles.contains(&h) {
                    continue;
                }
                let (key, off, is_struct) = if self.is_undef(elem_off) {
                    let Some((k, o)) = self.decompose_byte_addr(addr, threads, 4) else {
                        continue;
                    };
                    (k, o, false)
                } else if let Some(eo) = self.int_value(elem_off).and_then(|v| u32::try_from(v).ok()) {
                    let Some((k, o)) = self.decompose_byte_addr(addr, threads, 2) else {
                        continue;
                    };
                    if o != 0 {
                        continue;
                    }
                    (k, eo, true)
                } else {
                    continue;
                };
                if term_used[i as usize] || users[i as usize].is_empty() {
                    continue;
                }
                let mut extracts = Vec::with_capacity(users[i as usize].len());
                let mut ok_users = true;
                for &u in &users[i as usize] {
                    if let Op::Extract(V::Inst(src), lane) = self.insts[u as usize].op
                        && src == i
                        && lane < lanes
                    {
                        extracts.push((u, lane));
                    } else {
                        ok_users = false;
                        break;
                    }
                }
                if !ok_users {
                    continue;
                }
                groups
                    .entry((*f, h, key, is_struct))
                    .or_default()
                    .push(LoadItem {
                        off,
                        lanes,
                        addr,
                        inst: i,
                        extracts,
                    });
            }

            for ((_, _, key, is_struct), items) in groups {
                if items.len() < 2 {
                    continue;
                }
                let is_const_addr = !is_struct && key == AddrKey::ConstZero;
                let mut by_off: HashMap<u32, LoadItem> = HashMap::new();
                for it in items {
                    if let Some(prev) = by_off.get_mut(&it.off) {
                        // Deduplicate identical-offset RO loads when `prev` precedes `it`,
                        // covers all lanes of `it`, and no effect/barrier sits between them.
                        let p0 = pos_of[&prev.inst];
                        let p1 = pos_of[&it.inst];
                        if p0 < p1
                            && it.lanes <= prev.lanes
                            && p1 - p0 <= MAX_SPAN
                            && !blk.body[p0 + 1..p1]
                                .iter()
                                .any(|&mid| is_blocking(self, &effects, mid))
                        {
                            for &(u, lane) in &it.extracts {
                                dedup_redirects.push((u, prev.inst, lane));
                                prev.extracts.push((u, lane));
                            }
                        }
                    } else {
                        by_off.insert(it.off, it);
                    }
                }

                let mut offs: Vec<u32> = by_off.keys().copied().collect();
                offs.sort_unstable();

                let mut idx = 0usize;
                while idx < offs.len() {
                    let first_o = offs[idx];
                    let first_it = &by_off[&first_o];
                    let mut run: Vec<u32> = vec![first_o];
                    let mut total_lanes = first_it.lanes;
                    let mut min_p = pos_of[&first_it.inst];
                    let mut max_p = min_p;
                    let mut prev_p = min_p;

                    let mut next_idx = idx + 1;
                    while total_lanes < 4 && next_idx < offs.len() {
                        let next_o = offs[next_idx];
                        let want_o = total_lanes
                            .checked_mul(4)
                            .and_then(|d| first_o.checked_add(d));
                        if want_o != Some(next_o) {
                            break;
                        }
                        let next_it = &by_off[&next_o];
                        if total_lanes + next_it.lanes > 4 {
                            break;
                        }
                        let p_next = pos_of[&next_it.inst];
                        let cand_min = min_p.min(p_next);
                        let cand_max = max_p.max(p_next);
                        if p_next.abs_diff(prev_p) > MAX_STEP_GAP || cand_max - cand_min > MAX_SPAN {
                            break;
                        }
                        if blk.body[cand_min + 1..cand_max]
                            .iter()
                            .any(|&mid| is_blocking(self, &effects, mid))
                        {
                            break;
                        }
                        run.push(next_o);
                        total_lanes += next_it.lanes;
                        min_p = cand_min;
                        max_p = cand_max;
                        prev_p = p_next;
                        next_idx += 1;
                    }

                    if run.len() >= 2 && total_lanes <= 4 {
                        let safe_lanes = if is_struct || is_const_addr {
                            if (total_lanes - 1)
                                .checked_mul(4)
                                .and_then(|d| first_o.checked_add(d))
                                .is_some()
                            {
                                total_lanes
                            } else {
                                0
                            }
                        } else {
                            let (ub0, kz0, ko0) =
                                self.u32_bounds_with_threads(first_it.addr, threads);
                            let k_low = (!(kz0 | ko0)).trailing_zeros();
                            let mut ub = ub0;
                            if k_low > 0 {
                                let lm = if k_low == 32 {
                                    u32::MAX
                                } else {
                                    (1u32 << k_low) - 1
                                };
                                let z = lm & !(ko0 & lm);
                                ub = ub.min(!z);
                            }
                            (((1u64 << 32) - u64::from(ub)) / 4).min(u64::from(total_lanes)) as u32
                        };

                        let mut fit_run: Vec<u32> = Vec::new();
                        let mut fit_lanes = 0u32;
                        for &o in &run {
                            let it = &by_off[&o];
                            if fit_lanes + it.lanes <= safe_lanes {
                                fit_run.push(o);
                                fit_lanes += it.lanes;
                            } else {
                                break;
                            }
                        }

                        if fit_run.len() >= 2
                            && fit_run.iter().all(|o| !claimed.contains(&by_off[o].inst))
                        {
                            let first_inst = first_it.inst;
                            let first_pos = pos_of[&first_inst];
                            let (earliest_pos, earliest_inst) = fit_run
                                .iter()
                                .map(|o| {
                                    let id = by_off[o].inst;
                                    (pos_of[&id], id)
                                })
                                .min_by_key(|&(p, _)| p)
                                .unwrap();

                            // Placement check:
                            // A) `first_inst` is already earliest -> keep in place.
                            // B) All operands of `first_inst` precede `earliest_pos` -> hoist before `earliest_inst`.
                            // C) Every Extract user of merged loads in `b` appears strictly after `first_pos` -> keep in place.
                            let placement = if first_pos == earliest_pos {
                                Some(None)
                            } else if let Op::Call(_, args) = &self.insts[first_inst as usize].op
                                && args.iter().all(|&opnd| {
                                    if let V::Inst(oid) = opnd {
                                        pos_of.get(&oid).is_none_or(|&op| op < earliest_pos)
                                    } else {
                                        true
                                    }
                                })
                            {
                                Some(Some(earliest_inst))
                            } else if fit_run.iter().skip(1).all(|o| {
                                by_off[o].extracts.iter().all(|&(u, _)| {
                                    pos_of.get(&u).is_none_or(|&up| up > first_pos)
                                })
                            }) {
                                Some(None)
                            } else {
                                None
                            };

                            if let Some(hoist_before) = placement {
                                let mut redirects = Vec::new();
                                let mut lane_base = first_it.lanes;
                                for &o in fit_run.iter().skip(1) {
                                    let it = &by_off[&o];
                                    for &(u, orig_lane) in &it.extracts {
                                        redirects.push((u, lane_base + orig_lane));
                                    }
                                    lane_base += it.lanes;
                                }
                                for &o in &fit_run {
                                    claimed.insert(by_off[&o].inst);
                                }
                                rewrites.push(CoalesceRewrite {
                                    block: b,
                                    first_inst,
                                    hoist_before,
                                    new_mask: (1u8 << fit_lanes) - 1,
                                    redirects,
                                });
                                idx += fit_run.len();
                                continue;
                            }
                        }
                    }
                    idx += 1;
                }
            }
        }

        if rewrites.is_empty() && dedup_redirects.is_empty() {
            return false;
        }
        for (u, target, lane) in dedup_redirects {
            self.insts[u as usize].op = Op::Extract(V::Inst(target), lane);
        }
        for rw in rewrites {
            let mask_v = self.i8(rw.new_mask);
            if let Op::Call(_, args) = &mut self.insts[rw.first_inst as usize].op {
                args[4] = mask_v;
            }
            if let Some(anchor) = rw.hoist_before {
                let body = &mut self.blocks[rw.block].body;
                if let Some(cur_pos) = body.iter().position(|&id| id == rw.first_inst) {
                    body.remove(cur_pos);
                    if let Some(anchor_pos) = body.iter().position(|&id| id == anchor) {
                        body.insert(anchor_pos, rw.first_inst);
                    } else {
                        body.push(rw.first_inst);
                    }
                }
            }
            for (u, lane) in rw.redirects {
                self.insts[u as usize].op = Op::Extract(V::Inst(rw.first_inst), lane);
            }
        }
        self.drop_dead();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emit::bitcode::{Attr, TypeDef};

    fn setup_ro_and_uav(m: &mut Module, b: usize) -> (V, V, V, V, V) {
        let i8t = m.int(8);
        let i1t = m.int(1);
        let i32t = m.int(32);
        let f32t = m.float();
        let void = m.void();
        let i8p = m.ptr(i8t); let handle = m.named_struct("dx.types.Handle", vec![i8p]);
        let props = m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
        let resret = m.named_struct("dx.types.ResRet.f32", vec![f32t, f32t, f32t, f32t, i32t]);

        let heap_ty = m.func_ty(handle, vec![i32t, i32t, i1t, i1t]);
        let _ = m.ptr(heap_ty);
        let heap_fn = m.function("dx.op.createHandleFromHeap", heap_ty, Some(Attr::ReadNone), false);
        let ann_ty = m.func_ty(handle, vec![i32t, handle, props]);
        let _ = m.ptr(ann_ty);
        let ann_fn = m.function("dx.op.annotateHandle", ann_ty, Some(Attr::ReadNone), false);
        let load_ty = m.func_ty(resret, vec![i32t, handle, i32t, i32t, i8t, i32t]);
        let _ = m.ptr(load_ty);
        let load_fn = m.function("dx.op.rawBufferLoad.f32", load_ty, Some(Attr::ReadOnly), false);
        let store_ty = m.func_ty(void, vec![i32t, handle, i32t, i32t, f32t, f32t, f32t, f32t, i8t, i32t]);
        let _ = m.ptr(store_ty);
        let store_fn = m.function("dx.op.rawBufferStore.f32", store_ty, None, false);
        let tid_ty = m.func_ty(i32t, vec![i32t, i32t]);
        let _ = m.ptr(tid_ty);
        let tid_fn = m.function("dx.op.threadId.i32", tid_ty, Some(Attr::ReadNone), false);

        let c218 = m.i32(218);
        let c216 = m.i32(216);
        let c0 = m.i32(0);
        let no = m.bool(false);
        let raw_h = m.call(b, heap_fn, vec![c218, c0, no, no]);
        let ro_p0 = m.i32(11); // raw buffer SRV (bit 0x1000 clear)
        let uav_p0 = m.i32(0x100B); // raw buffer UAV (bit 0x1000 set)
        let ro_props = m.aggregate(props, &[ro_p0, c0]);
        let uav_props = m.aggregate(props, &[uav_p0, c0]);
        let ro_h = m.call(b, ann_fn, vec![c216, raw_h, ro_props]);
        let uav_h = m.call(b, ann_fn, vec![c216, raw_h, uav_props]);
        let _ = TypeDef::Float;
        (ro_h, uav_h, load_fn, store_fn, tid_fn)
    }

    #[test]
    fn raw_coalesce_v2_merges_const_offsets_and_distributive_shl_across_wide_gap() {
        let mut m = Module::default();
        let b0 = m.new_block();
        let i32t = m.int(32);
        let (ro_h, uav_h, load_fn, store_fn, tid_fn) = setup_ro_and_uav(&mut m, b0);

        let c139 = m.i32(139);
        let c140 = m.i32(140);
        let c93 = m.i32(93);
        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c2 = m.i32(2);
        let c3 = m.i32(3);
        let c4 = m.i32(4);
        let c8 = m.i32(8);
        let c12 = m.i32(12);
        let u = m.undef(i32t);
        let m1 = m.i8(1);
        let m15 = m.i8(15);

        // 1. Constant byte offsets 0, 4, 8, 12 -> merged into 1 mask=15 load!
        let lc0 = m.call(b0, load_fn, vec![c139, ro_h, c0, u, m1, c4]);
        let ec0 = m.extract(b0, lc0, 0);
        let lc4 = m.call(b0, load_fn, vec![c139, ro_h, c4, u, m1, c4]);
        let ec4 = m.extract(b0, lc4, 0);
        let lc8 = m.call(b0, load_fn, vec![c139, ro_h, c8, u, m1, c4]);
        let ec8 = m.extract(b0, lc8, 0);
        let lc12 = m.call(b0, load_fn, vec![c139, ro_h, c12, u, m1, c4]);
        let ec12 = m.extract(b0, lc12, 0);

        // 2. Distributive `Add(base, Shl(Add(idx, k), 2))` & commutative `Add(Shl(Add(idx, k), 2), base)`
        //    with 20 intervening pure ALU ops (> wide_window_v2's max_gap=8, <= MAX_STEP_GAP=48).
        let tid = m.call(b0, tid_fn, vec![c93, c0]);
        let mask16 = m.i32(0xFFFF);
        let idx = m.bin(b0, Bin::And, tid, mask16);
        let base = m.i32(256);
        let s0 = m.bin(b0, Bin::Shl, idx, c2);
        let a0 = m.bin(b0, Bin::Add, base, s0);
        let ld0 = m.call(b0, load_fn, vec![c139, ro_h, a0, u, m1, c4]);
        let e0 = m.extract(b0, ld0, 0);

        let mut pad = idx;
        for _ in 0..20 {
            pad = m.bin(b0, Bin::Add, pad, c1);
        }
        let idx1 = m.bin(b0, Bin::Add, idx, c1);
        let s1 = m.bin(b0, Bin::Shl, idx1, c2);
        // Reversed operand order (`s1 + base` instead of `base + s1`)!
        let a1 = m.bin(b0, Bin::Add, s1, base);
        let ld1 = m.call(b0, load_fn, vec![c139, ro_h, a1, u, m1, c4]);
        let e1 = m.extract(b0, ld1, 0);

        let idx2 = m.bin(b0, Bin::Add, idx, c2);
        let s2 = m.bin(b0, Bin::Shl, idx2, c2);
        let a2 = m.bin(b0, Bin::Add, base, s2);
        let ld2 = m.call(b0, load_fn, vec![c139, ro_h, a2, u, m1, c4]);
        let e2 = m.extract(b0, ld2, 0);

        let idx3 = m.bin(b0, Bin::Add, idx, c3);
        let s3 = m.bin(b0, Bin::Shl, idx3, c2);
        let a3 = m.bin(b0, Bin::Add, s3, base);
        let ld3 = m.call(b0, load_fn, vec![c139, ro_h, a3, u, m1, c4]);
        let e3 = m.extract(b0, ld3, 0);

        let _ = m.call(b0, store_fn, vec![c140, uav_h, c0, u, ec0, ec4, ec8, ec12, m15, c4]);
        let _ = m.call(b0, store_fn, vec![c140, uav_h, pad, u, e0, e1, e2, e3, m15, c4]);
        m.terminate(b0, Term::Ret);

        let V::Inst(lc0_i) = lc0 else { unreachable!() };
        let V::Inst(lc4_i) = lc4 else { unreachable!() };
        let V::Inst(ld0_i) = ld0 else { unreachable!() };
        let V::Inst(ld3_i) = ld3 else { unreachable!() };

        assert!(m.raw_coalesce_v2(Some([32, 1, 1])));
        assert!(m.blocks[0].body.contains(&lc0_i));
        assert!(!m.blocks[0].body.contains(&lc4_i));
        assert!(m.blocks[0].body.contains(&ld0_i));
        assert!(!m.blocks[0].body.contains(&ld3_i));
        if let Op::Call(_, args) = &m.insts[lc0_i as usize].op {
            assert_eq!(m.int_value(args[4]), Some(15));
        } else {
            panic!("expected call");
        }
        if let Op::Call(_, args) = &m.insts[ld0_i as usize].op {
            assert_eq!(m.int_value(args[4]), Some(15));
        } else {
            panic!("expected call");
        }
    }

    #[test]
    fn raw_coalesce_v2_blocks_uav_handles_and_intervening_stores() {
        let mut m = Module::default();
        let b0 = m.new_block();
        let i32t = m.int(32);
        let (ro_h, uav_h, load_fn, store_fn, _) = setup_ro_and_uav(&mut m, b0);

        let c139 = m.i32(139);
        let c140 = m.i32(140);
        let c0 = m.i32(0);
        let c4 = m.i32(4);
        let u = m.undef(i32t);
        let m1 = m.i8(1);
        let m15 = m.i8(15);

        // UAV handle loads MUST NOT coalesce.
        let lu0 = m.call(b0, load_fn, vec![c139, uav_h, c0, u, m1, c4]);
        let eu0 = m.extract(b0, lu0, 0);
        let lu4 = m.call(b0, load_fn, vec![c139, uav_h, c4, u, m1, c4]);
        let eu4 = m.extract(b0, lu4, 0);

        // RO loads separated by a UAV store MUST NOT coalesce.
        let lr0 = m.call(b0, load_fn, vec![c139, ro_h, c0, u, m1, c4]);
        let er0 = m.extract(b0, lr0, 0);
        let _ = m.call(b0, store_fn, vec![c140, uav_h, c0, u, eu0, eu4, er0, er0, m15, c4]);
        let lr4 = m.call(b0, load_fn, vec![c139, ro_h, c4, u, m1, c4]);
        let er4 = m.extract(b0, lr4, 0);
        let _ = m.call(b0, store_fn, vec![c140, uav_h, c4, u, er0, er4, er0, er4, m15, c4]);
        m.terminate(b0, Term::Ret);

        assert!(!m.raw_coalesce_v2(Some([32, 1, 1])));
    }
}
