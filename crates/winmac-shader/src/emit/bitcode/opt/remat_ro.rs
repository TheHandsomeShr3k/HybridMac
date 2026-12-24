//! Mac (`WINMAC_M5_REMAT_RO`, `emit::Options::m5_remat_ro`):
//! Distant-use read-only constant-offset `dx.op.rawBufferLoad.{f32,i32}`
//! rematerialization with exact single-lane `mask=1` narrowing.
//!
//! Exact inverse of loop-invariant load hoisting: on Apple M5 Pro AGX,
//! hoisting constant-buffer loads before large nested loops (as in
//! light gathering and a cache for light from the sky) pins dozens of
//! dwords in temp registers across hundreds of blocks, forcing 400-592 B of
//! per-thread stack spills. Rematerializing only the lane(s) needed right
//! before first use in distant basic blocks trades thread-private stack spill
//! traffic for SIMD-uniform L1C/constant reads (-96..-128 B spills, 0 extra ALU).
//!
//! Soundness invariants:
//! - Only RO `RawBuffer` SRVs (`(p0 & 0x1000) == 0 && (p0 & 0xFF) == 11`) or
//!   bridge-immutable `host_tables` at constant byte offsets.
//! - Backward-BFS alias guard: skips any target block reachable from `def_bb`
//!   across a buffer store, device atomic, or UAV-sync barrier (`mode & 2 != 0`).
//!   (`textureStore` to typed 2D/3D textures and TGSM-only `barrier(80, 9)` do
//!   not alias `RawBuffer` SRVs.)
//! - Checked 32-bit offset math (`checked_mul` + `checked_add`) and
//!   `align = orig_align.min(4)` when narrowing to `mask=1`.
//! - Mode 1 (`auto`) gates on `annotateHandle_count < 120 && has_loops`,
//!   automatically targeting `UReg < 256` loop-heavy spill shaders (`Gather`,
//!   `SkyRad`, `ShadowTC`, `IrrVerif`) while excluding `UReg=256`-saturated
//!   `CS_RaytracingResolve` (168-209 handles).

use std::collections::{HashMap, HashSet, VecDeque};

use super::super::{Const, Inst, Module, Op, Term, V, for_each_operand, successors};
use super::map_operands;

const MIN_SPAN_INSTS: usize = 200;
const MAX_CLONES_PER_LOAD: usize = 16;
const AUTO_MAX_HANDLES: usize = 120;
/// Mode 3 (`P9-V5.3`) loop-free `const_off` remat thresholds for `>= 120`-handle shaders
/// (`CS_RaytracingResolve`): strictly 0 extra loads inside loops!
const LOOPFREE_MIN_SPAN_INSTS: usize = 4_000;
const LOOPFREE_MAX_CLONES: usize = 2;
/// Mode 4 (`P10`) non-looping Giant Pixel Shader (`>= 8,000` live insts) remat thresholds
/// (`rawBufferLoad` + strictly immutable `cbufferLoadLegacy`).
const GIANT_PS_MIN_LIVE_INSTS: usize = 8_000;
const GIANT_PS_MIN_SPAN_INSTS: usize = 2_500;
const GIANT_PS_MAX_CLONES: usize = 2;

impl Module {
    /// Whether `v` is an `annotateHandle` for a read-only `RawBuffer` SRV
    /// (`(p0 & 0x1000) == 0 && (p0 & 0xFF) == 11`) or in `host_tables`.
    pub(super) fn is_ro_raw_srv(&self, v: V) -> bool {
        if self.host_tables.contains(&v) {
            return true;
        }
        let V::Inst(i) = v else { return false };
        let Op::Call(f, args) = &self.insts[i as usize].op else {
            return false;
        };
        if self.funcs[*f as usize].name != "dx.op.annotateHandle" || args.len() != 3 {
            return false;
        }
        let V::Const(ci) = args[2] else { return false };
        let Const::Aggregate(fields) = &self.consts[ci as usize].1 else {
            return false;
        };
        let Some(&p0_id) = fields.first() else {
            return false;
        };
        matches!(
            self.consts[p0_id as usize].1,
            Const::Int(p0) if (p0 as u32 & 0x1000) == 0 && (p0 as u32 & 0xFF) == 11
        )
    }

    /// Whether instruction `i` can write or synchronize device buffer memory
    /// (potentially aliasing a RawBuffer SRV). Typed `textureStore` and
    /// TGSM-only `dx.op.barrier(80, 9)` (no UAV memory bit `2`) return `false`.
    pub(super) fn may_write_buffer_mem(&self, i: u32) -> bool {
        let Op::Call(f, args) = &self.insts[i as usize].op else {
            return false;
        };
        let name = self.funcs[*f as usize].name.as_str();
        if name.starts_with("dx.op.rawBufferStore")
            || name.starts_with("dx.op.bufferStore")
            || name.starts_with("dx.op.atomicBinOp")
            || name.starts_with("dx.op.atomicCompareExchange")
            || name.starts_with("dx.op.bufferUpdateCounter")
        {
            return true;
        }
        if name == "dx.op.barrier"
            && let Some(&mode_v) = args.get(1)
        {
            // Bit 2 (UAV_MEMORY) synchronizes device buffer memory across threads.
            return self.int_value(mode_v).is_none_or(|m| (m as u32 & 2) != 0);
        }
        false
    }

    /// Rematerializes distant-BB uses of read-only constant-offset
    /// `dx.op.rawBufferLoad.{f32,i32}` calls (and strictly immutable
    /// `dx.op.cbufferLoadLegacy.{f32,i32}` in Mode 4 on Giant Pixel Shaders).
    /// `mode`: `0` off, `1` auto (`handle_count < 120 && has_loops`), `2` force-all,
    /// `3` (`P9-V5.3`) auto + loop-free `const_off` remat for `>= 120`-handle shaders,
    /// `4` (`P10`) mode 3 + non-looping Giant Pixel Shader (`live_insts >= 8_000`) remat.
    pub(crate) fn remat_ro(&mut self, mode: u8, is_pixel: bool) -> bool {
        if mode == 0 || self.blocks.is_empty() {
            return false;
        }
        let tree = self.dominator_tree();
        let n_blocks = self.blocks.len();

        let dominates = |a: usize, mut b: usize| -> bool {
            if a == b {
                return true;
            }
            if a >= n_blocks
                || b >= n_blocks
                || tree.idom[a] == usize::MAX
                || tree.idom[b] == usize::MAX
            {
                return false;
            }
            while b != a && b != 0 {
                let p = tree.idom[b];
                if p == usize::MAX || p == b {
                    return false;
                }
                b = p;
            }
            b == a
        };

        let has_loops = tree.order.iter().any(|&b| {
            successors(self.blocks[b].term)
                .iter()
                .any(|&s| dominates(s, b))
        });

        // Count annotateHandle calls and build RO RawBuffer SRV handle set.
        let mut handle_count = 0usize;
        let mut ro_handles: HashSet<V> = HashSet::new();
        for (i, inst) in self.insts.iter().enumerate() {
            if let Op::Call(f, _) = &inst.op
                && self.funcs[*f as usize].name == "dx.op.annotateHandle"
            {
                handle_count += 1;
            }
            let v = V::Inst(i as u32);
            if self.is_ro_raw_srv(v) {
                ro_handles.insert(v);
            }
        }
        let live_insts: usize = tree
            .order
            .iter()
            .map(|&b| self.blocks[b].phis.len() + self.blocks[b].body.len())
            .sum();
        let giant_ps_no_loop =
            mode >= 4 && is_pixel && !has_loops && live_insts >= GIANT_PS_MIN_LIVE_INSTS;
        let loop_free_high_handle = mode >= 3 && handle_count >= AUTO_MAX_HANDLES && !giant_ps_no_loop;
        if mode == 1 && (handle_count >= AUTO_MAX_HANDLES || !has_loops) {
            return false;
        }
        if mode == 3 && handle_count < AUTO_MAX_HANDLES && !has_loops {
            return false;
        }
        if mode >= 4 && !giant_ps_no_loop && handle_count < AUTO_MAX_HANDLES && !has_loops {
            return false;
        }
        if ro_handles.is_empty() && !giant_ps_no_loop {
            return false;
        }

        // For Mode 3/4 on `>= 120`-handle shaders, compute natural loop blocks so we strictly
        // NEVER rematerialize a load into any loop body (`0` extra in-loop device loads!).
        let mut in_loop = vec![false; n_blocks];
        if loop_free_high_handle {
            for &u in &tree.order {
                for &h in successors(self.blocks[u].term).iter() {
                    if dominates(h, u) {
                        let mut seen = vec![false; n_blocks];
                        seen[h] = true;
                        in_loop[h] = true;
                        let mut stk = vec![u];
                        while let Some(x) = stk.pop() {
                            if !seen[x] {
                                seen[x] = true;
                                in_loop[x] = true;
                                for &p in &tree.preds[x] {
                                    stk.push(p);
                                }
                            }
                        }
                    }
                }
            }
        }
        let min_span = if giant_ps_no_loop {
            GIANT_PS_MIN_SPAN_INSTS
        } else if loop_free_high_handle {
            LOOPFREE_MIN_SPAN_INSTS
        } else {
            MIN_SPAN_INSTS
        };
        let max_clones = if giant_ps_no_loop {
            GIANT_PS_MAX_CLONES
        } else if loop_free_high_handle {
            LOOPFREE_MAX_CLONES
        } else {
            MAX_CLONES_PER_LOAD
        };

        // Linear positions, defining block per inst, user lists, and per-block buffer write flags.
        let mut def_bb = vec![usize::MAX; self.insts.len()];
        let mut def_pos = vec![0usize; self.insts.len()];
        let mut lin = vec![0usize; self.insts.len()];
        let mut users: Vec<Vec<u32>> = vec![Vec::new(); self.insts.len()];
        let mut is_phi = vec![false; self.insts.len()];
        let mut term_used = vec![false; self.insts.len()];
        let mut blk_has_buf_write = vec![false; n_blocks];
        let mut first_buf_write_pos = vec![usize::MAX; n_blocks];
        let mut last_buf_write_pos = vec![0usize; n_blocks];

        let mut cursor = 0usize;
        for &b in &tree.order {
            let blk = &self.blocks[b];
            for &p in &blk.phis {
                def_bb[p as usize] = b;
                is_phi[p as usize] = true;
                lin[p as usize] = cursor;
                cursor += 1;
                for_each_operand(&self.insts[p as usize].op, |v| {
                    if let V::Inst(u) = v {
                        users[u as usize].push(p);
                    }
                });
            }
            for (pos, &i) in blk.body.iter().enumerate() {
                def_bb[i as usize] = b;
                def_pos[i as usize] = pos;
                lin[i as usize] = cursor;
                cursor += 1;
                if self.may_write_buffer_mem(i) {
                    blk_has_buf_write[b] = true;
                    if first_buf_write_pos[b] == usize::MAX {
                        first_buf_write_pos[b] = pos;
                    }
                    last_buf_write_pos[b] = pos;
                }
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

        // Backward BFS alias check: can any buffer write occur on any path from
        // (def_b, load_pos) to (target_b, insert_pos)?
        let has_intervening_buf_write =
            |def_b: usize, load_pos: usize, target_b: usize, insert_pos: usize| -> bool {
                // In target_b before insert_pos
                if blk_has_buf_write[target_b] && first_buf_write_pos[target_b] < insert_pos {
                    return true;
                }
                // In def_b after load_pos
                if blk_has_buf_write[def_b] && last_buf_write_pos[def_b] > load_pos {
                    return true;
                }
                // Walk predecessors backward from target_b stopping at def_b.
                // Any intermediate block (including target_b itself if reached via a
                // loop backedge!) must have no buffer write.
                let mut seen = vec![false; n_blocks];
                let mut q = VecDeque::new();
                for &p in &tree.preds[target_b] {
                    if p != def_b && !seen[p] {
                        seen[p] = true;
                        q.push_back(p);
                    }
                }
                while let Some(cur) = q.pop_front() {
                    if blk_has_buf_write[cur] {
                        return true;
                    }
                    for &p in &tree.preds[cur] {
                        if p != def_b && !seen[p] {
                            seen[p] = true;
                            q.push_back(p);
                        }
                    }
                }
                false
            };

        // Plan all rematerializations before mutating blocks/insts.
        struct ClonePlan {
            target_b: usize,
            insert_pos: usize,
            func_id: u32,
            load_ty: super::super::Ty,
            args: Vec<V>,
            narrow_addr_u32: Option<u32>,
            narrow_align_u32: u32,
            // (orig_extract_inst, lane, consumer_insts_in_target_b)
            lane_users: Vec<(u32, u32, Vec<u32>)>,
        }
        let mut plans: Vec<ClonePlan> = Vec::new();

        for &bi in &tree.order {
            if loop_free_high_handle && in_loop[bi] {
                continue;
            }
            let body_snapshot = self.blocks[bi].body.clone();
            for (lpos, &vid) in body_snapshot.iter().enumerate() {
                let Op::Call(f, args) = &self.insts[vid as usize].op else {
                    continue;
                };
                let fname = self.funcs[*f as usize].name.as_str();
                let is_cbuf = giant_ps_no_loop
                    && args.len() == 3
                    && (fname == "dx.op.cbufferLoadLegacy.f32"
                        || fname == "dx.op.cbufferLoadLegacy.i32")
                    && self.int_value(args[0]) == Some(59)
                    && self.int_value(args[2]).is_some();
                let is_raw = args.len() == 6
                    && (fname == "dx.op.rawBufferLoad.f32" || fname == "dx.op.rawBufferLoad.i32")
                    && self.int_value(args[0]) == Some(139);
                if !is_cbuf && !is_raw {
                    continue;
                }
                let (h_v, orig_addr_u32, orig_align_u32, orig_is_raw, is_immutable) = if is_cbuf {
                    // Constant buffers are strictly immutable (`Effect::Pure`): no buffer-write aliasing!
                    (args[1], 0u32, 4u32, false, true)
                } else {
                    let (h_v, addr_v, elem_off_v, align_v) = (args[1], args[2], args[3], args[5]);
                    if !ro_handles.contains(&h_v) {
                        continue;
                    }
                    let Some(orig_addr_i64) = self.int_value(addr_v) else {
                        continue;
                    };
                    (
                        h_v,
                        orig_addr_i64 as u32,
                        self.int_value(align_v).unwrap_or(4) as u32,
                        self.is_undef(elem_off_v),
                        self.host_tables.contains(&h_v),
                    )
                };
                if term_used[vid as usize] || users[vid as usize].is_empty() {
                    continue;
                }
                let exts = &users[vid as usize];
                let all_exts = exts.iter().all(|&er| {
                    matches!(self.insts[er as usize].op, Op::Extract(V::Inst(src), _) if src == vid)
                });
                if !all_exts {
                    continue;
                }
                let h_bb = match h_v {
                    V::Inst(hi) => def_bb[hi as usize],
                    _ => 0,
                };
                if h_bb == usize::MAX {
                    continue;
                }
                let dp = lin[vid as usize];
                let is_host_table = is_immutable;

                // Group distant consumers by target block.
                let mut by_tb: HashMap<usize, Vec<(u32, u32, u32)>> = HashMap::new();
                for &er in exts {
                    let Op::Extract(_, lane) = self.insts[er as usize].op else {
                        unreachable!()
                    };
                    for &u2 in &users[er as usize] {
                        let ub = def_bb[u2 as usize];
                        if ub == usize::MAX || ub == bi || is_phi[u2 as usize] {
                            continue;
                        }
                        if loop_free_high_handle && in_loop[ub] {
                            continue;
                        }
                        if lin[u2 as usize].abs_diff(dp) < min_span {
                            continue;
                        }
                        if !dominates(h_bb, ub) {
                            continue;
                        }
                        by_tb.entry(ub).or_default().push((er, lane, u2));
                    }
                }
                if by_tb.is_empty() || by_tb.len() > max_clones {
                    continue;
                }

                // Deterministic target-block order.
                let mut tbs: Vec<usize> = by_tb.keys().copied().collect();
                tbs.sort_unstable();
                for tb in tbs {
                    let triples = &by_tb[&tb];
                    let insert_pos = triples
                        .iter()
                        .map(|&(_, _, u2)| def_pos[u2 as usize])
                        .min()
                        .unwrap_or(0);
                    if !is_host_table && has_intervening_buf_write(bi, lpos, tb, insert_pos) {
                        continue;
                    }
                    let mut by_er: HashMap<u32, (u32, Vec<u32>)> = HashMap::new();
                    for &(er, lane, u2) in triples {
                        by_er.entry(er).or_insert_with(|| (lane, Vec::new())).1.push(u2);
                    }
                    let mut lane_users: Vec<(u32, u32, Vec<u32>)> = by_er
                        .into_iter()
                        .map(|(er, (ln, mut us))| {
                            us.sort_unstable();
                            us.dedup();
                            (er, ln, us)
                        })
                        .collect();
                    lane_users.sort_unstable_by_key(|&(er, ln, _)| (ln, er));

                    let unique_lanes: HashSet<u32> =
                        lane_users.iter().map(|&(_, ln, _)| ln).collect();
                    let narrow_addr_u32 = if unique_lanes.len() == 1 && orig_is_raw {
                        let ln = *unique_lanes.iter().next().unwrap();
                        ln.checked_mul(4).and_then(|d| orig_addr_u32.checked_add(d))
                    } else {
                        None
                    };

                    plans.push(ClonePlan {
                        target_b: tb,
                        insert_pos,
                        func_id: *f,
                        load_ty: self.insts[vid as usize].ty,
                        args: args.clone(),
                        narrow_addr_u32,
                        narrow_align_u32: orig_align_u32.min(4),
                        lane_users,
                    });
                }
            }
        }

        if plans.is_empty() {
            return false;
        }

        // Apply plans grouped by target block, inserting from highest insert_pos
        // downward so earlier insert_pos indices remain valid!
        let mut by_block: HashMap<usize, Vec<ClonePlan>> = HashMap::new();
        for plan in plans {
            by_block.entry(plan.target_b).or_default().push(plan);
        }
        let mut block_ids: Vec<usize> = by_block.keys().copied().collect();
        block_ids.sort_unstable();

        for tb in block_ids {
            let mut bplans = by_block.remove(&tb).unwrap();
            bplans.sort_by(|a, b| b.insert_pos.cmp(&a.insert_pos));
            for plan in bplans {
                let mut new_args = plan.args;
                let narrowed = if let Some(addr_u32) = plan.narrow_addr_u32 {
                    new_args[2] = self.i32(addr_u32);
                    new_args[4] = self.i8(1);
                    new_args[5] = self.i32(plan.narrow_align_u32);
                    true
                } else {
                    false
                };

                let new_ld_id = self.insts.len() as u32;
                self.insts.push(Inst {
                    ty: plan.load_ty,
                    op: Op::Call(plan.func_id, new_args),
                });
                let mut new_ids = vec![new_ld_id];

                let mut lane_ext: HashMap<u32, V> = HashMap::new();
                for (orig_er, lane, consumers) in plan.lane_users {
                    let ext_lane = if narrowed { 0 } else { lane };
                    let new_ev = *lane_ext.entry(ext_lane).or_insert_with(|| {
                        let ev_ty = self.insts[orig_er as usize].ty;
                        let ev_id = self.insts.len() as u32;
                        self.insts.push(Inst {
                            ty: ev_ty,
                            op: Op::Extract(V::Inst(new_ld_id), ext_lane),
                        });
                        new_ids.push(ev_id);
                        V::Inst(ev_id)
                    });
                    for u2 in consumers {
                        map_operands(&mut self.insts[u2 as usize].op, |v| {
                            if v == V::Inst(orig_er) { new_ev } else { v }
                        });
                    }
                }

                let ip = plan.insert_pos.min(self.blocks[tb].body.len());
                self.blocks[tb].body.splice(ip..ip, new_ids);
            }
        }

        self.drop_dead();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{Attr, Bin, Module, Op, Term, V, pred};

    fn make_loop_remat_module(
        orig_addr: u32,
        orig_align: u32,
        lane: u32,
        with_buf_write: bool,
        with_tex_write: bool,
    ) -> (Module, usize, u32) {
        let mut m = Module::default();
        let i8t = m.int(8);
        let i32t = m.int(32);
        let f32t = m.float();
        let void = m.void();
        let i8p = m.ptr(i8t);
        let handle_ty = m.named_struct("dx.types.Handle", vec![i8p]);
        let props_ty = m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
        let res_ret = m.named_struct("dx.types.ResRet.f32", vec![f32t, f32t, f32t, f32t, i32t]);
        let ann_ty = m.func_ty(handle_ty, vec![i32t, handle_ty, props_ty]);
        let _ = m.ptr(ann_ty);
        let ann_fn = m.function("dx.op.annotateHandle", ann_ty, Some(Attr::ReadNone), false);
        let raw_ty = m.func_ty(res_ret, vec![i32t, handle_ty, i32t, i32t, i8t, i32t]);
        let _ = m.ptr(raw_ty);
        let raw_fn = m.function("dx.op.rawBufferLoad.f32", raw_ty, Some(Attr::ReadOnly), false);
        let rstore_ty = m.func_ty(
            void,
            vec![i32t, handle_ty, i32t, i32t, f32t, f32t, f32t, f32t, i8t, i32t],
        );
        let _ = m.ptr(rstore_ty);
        let rstore_fn = m.function("dx.op.rawBufferStore.f32", rstore_ty, None, false);
        let tstore_ty = m.func_ty(
            void,
            vec![i32t, handle_ty, i32t, i32t, i32t, f32t, f32t, f32t, f32t, i8t],
        );
        let _ = m.ptr(tstore_ty);
        let tstore_fn = m.function("dx.op.textureStore.f32", tstore_ty, None, false);

        let b0 = m.new_block();
        let b_loop = m.new_block();
        let b_exit = m.new_block();

        let raw_h = m.undef(handle_ty);
        let p0 = m.i32(11);
        let p1 = m.i32(0);
        let props = m.aggregate(props_ty, &[p0, p1]);
        let c216 = m.i32(216);
        let h = m.call(b0, ann_fn, vec![c216, raw_h, props]);

        let c139 = m.i32(139);
        let addr = m.i32(orig_addr);
        let u = m.undef(i32t);
        let m15 = m.i8(15);
        let al = m.i32(orig_align);
        let ld = m.call(b0, raw_fn, vec![c139, h, addr, u, m15, al]);
        let ex = m.extract(b0, ld, lane);

        // Pad b0 with >200 pure instructions so span >= MIN_SPAN_INSTS
        let mut x = m.i32(0);
        let one = m.i32(1);
        for _ in 0..220 {
            x = m.bin(b0, Bin::Add, x, one);
        }

        let uav_p0 = m.i32(0x100B);
        let uav_props = m.aggregate(props_ty, &[uav_p0, p1]);
        let uav_h = m.call(b0, ann_fn, vec![c216, raw_h, uav_props]);
        let f0 = m.f32(0);
        if with_buf_write {
            let c140 = m.i32(140);
            let m1 = m.i8(1);
            let al4 = m.i32(4);
            let _ = m.call(b0, rstore_fn, vec![c140, uav_h, x, u, f0, f0, f0, f0, m1, al4]);
        }
        if with_tex_write {
            let c67 = m.i32(67);
            let m15 = m.i8(15);
            let _ = m.call(b0, tstore_fn, vec![c67, uav_h, x, x, u, f0, f0, f0, f0, m15]);
        }
        m.terminate(b0, Term::Br(b_loop));

        // Loop block uses `ex`
        let iv = m.phi(b_loop, i32t);
        let next_iv = m.bin(b_loop, Bin::Add, iv, one);
        let c67 = m.i32(67);
        let _ = m.call(b_loop, tstore_fn, vec![c67, uav_h, iv, x, u, ex, f0, f0, f0, m15]);
        let lim = m.i32(8);
        let cond = m.cmp(b_loop, pred::IULT, next_iv, lim);
        m.terminate(b_loop, Term::CondBr(cond, b_loop, b_exit));
        let c0 = m.i32(0);
        m.set_phi(iv, vec![(c0, b0), (next_iv, b_loop)]);

        m.terminate(b_exit, Term::Ret);
        let V::Inst(ld_id) = ld else { unreachable!() };
        (m, b_loop, ld_id)
    }

    #[test]
    fn remat_ro_narrows_mask1_and_clamps_align() {
        let (mut m, b_loop, orig_ld) = make_loop_remat_module(64, 16, 2, false, true);
        assert!(m.remat_ro(1, false));
        assert!(!m.blocks[0].body.contains(&orig_ld));
        let cloned = m.blocks[b_loop]
            .body
            .iter()
            .copied()
            .find(|&i| matches!(&m.insts[i as usize].op, Op::Call(f, _) if m.funcs[*f as usize].name == "dx.op.rawBufferLoad.f32"))
            .expect("expected rematerialized load in loop");
        let Op::Call(_, args) = &m.insts[cloned as usize].op else {
            unreachable!()
        };
        assert_eq!(m.int_value(args[2]), Some(72)); // 64 + 4*2
        assert_eq!(m.int_value(args[4]), Some(1)); // narrowed to mask=1
        assert_eq!(m.int_value(args[5]), Some(4)); // align clamped 16 -> 4
    }

    #[test]
    fn remat_ro_checked_add_avoids_u32_wrap() {
        // 0xFFFF_FFFC + 4*1 would wrap to 0: must NOT narrow!
        let (mut m, b_loop, _) = make_loop_remat_module(0xFFFF_FFFC, 4, 1, false, false);
        assert!(m.remat_ro(1, false));
        let cloned = m.blocks[b_loop]
            .body
            .iter()
            .copied()
            .find(|&i| matches!(&m.insts[i as usize].op, Op::Call(f, _) if m.funcs[*f as usize].name == "dx.op.rawBufferLoad.f32"))
            .expect("expected fallback full-mask clone");
        let Op::Call(_, args) = &m.insts[cloned as usize].op else {
            unreachable!()
        };
        assert_eq!(m.int_value(args[2]).map(|x| x as u32), Some(0xFFFF_FFFC));
        assert_eq!(m.int_value(args[4]), Some(15));
    }

    #[test]
    fn remat_ro_skips_across_intervening_buffer_write() {
        let (mut m, _, orig_ld) = make_loop_remat_module(64, 16, 1, true, false);
        assert!(!m.remat_ro(1, false));
        assert!(m.blocks[0].body.contains(&orig_ld));
    }

    #[test]
    fn remat_ro_mode4_rematerializes_cbuffer_in_giant_nonlooping_pixel_shader() {
        let mut m = Module::default();
        let i8t = m.int(8);
        let i32t = m.int(32);
        let f32t = m.float();
        let void = m.void();
        let i8p = m.ptr(i8t);
        let handle_ty = m.named_struct("dx.types.Handle", vec![i8p]);
        let props_ty = m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
        let cb_ret = m.named_struct("dx.types.CBufRet.f32", vec![f32t, f32t, f32t, f32t]);
        let ann_ty = m.func_ty(handle_ty, vec![i32t, handle_ty, props_ty]);
        let _ = m.ptr(ann_ty);
        let ann_fn = m.function("dx.op.annotateHandle", ann_ty, Some(Attr::ReadNone), false);
        let cb_ty = m.func_ty(cb_ret, vec![i32t, handle_ty, i32t]);
        let _ = m.ptr(cb_ty);
        let cb_fn = m.function("dx.op.cbufferLoadLegacy.f32", cb_ty, Some(Attr::ReadOnly), false);
        let sink_ty = m.func_ty(void, vec![f32t, i32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sink2", sink_ty, None, false);

        let b0 = m.new_block();
        let b1 = m.new_block();
        let raw_h = m.undef(handle_ty);
        let p0 = m.i32(13);
        let p1 = m.i32(65536);
        let props = m.aggregate(props_ty, &[p0, p1]);
        let c216 = m.i32(216);
        let h = m.call(b0, ann_fn, vec![c216, raw_h, props]);
        let c59 = m.i32(59);
        let row3 = m.i32(3);
        let cb = m.call(b0, cb_fn, vec![c59, h, row3]);
        let V::Inst(orig_cb) = cb else { unreachable!() };
        let ex = m.extract(b0, cb, 2);

        // Pad b0 to >= 8,000 live insts (Giant PS without loops).
        let mut x = m.i32(0);
        let one = m.i32(1);
        for _ in 0..8_100 {
            x = m.bin(b0, Bin::Add, x, one);
        }
        m.terminate(b0, Term::Br(b1));

        let _ = m.call(b1, sink_fn, vec![ex, x]);
        m.terminate(b1, Term::Ret);

        // Mode 3 must NOT touch non-looping PS; Mode 4 MUST rematerialize into b1.
        assert!(!m.remat_ro(3, true));
        assert!(m.remat_ro(4, true));
        assert!(!m.blocks[b0].body.contains(&orig_cb));
        let has_cb_in_b1 = m.blocks[b1].body.iter().any(|&i| {
            matches!(&m.insts[i as usize].op, Op::Call(f, _) if m.funcs[*f as usize].name == "dx.op.cbufferLoadLegacy.f32")
        });
        assert!(has_cb_in_b1);
    }
}
