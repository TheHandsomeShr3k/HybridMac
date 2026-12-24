//! Mac (`WINMAC_M5_WIDE_WINDOW`, `emit::Options::m5_wide_window`):
//! Window-guarded coalescing of consecutive runtime-indexed read-only scalar
//! `dx.op.rawBufferLoad.{f32,i32}` calls within the same basic block.
//!
//! Only merges loads that lie within `<= max_gap` instructions of each other
//! (default 8 on M5 Pro), with no intervening write/atomic/barrier and with
//! `Module::u32_bounds` proving the widened vector load cannot wrap 32-bit
//! unsigned byte addressing. Restricting the merge window avoids stretching
//! lane live-ranges across intervening ALU/texture ops (preventing register
//! spill regressions on register-saturated shaders).
//!
//! Caller (`winmac-gpu`) gates activation on Apple 10 bounds-checks-OFF
//! (`RAW-BOUNDS.md`: when Metal bounds checks are active, partial-OOB vector
//! loads diverge from scalar loads).

use std::collections::{HashMap, HashSet};

use super::super::{Bin, Const, Module, Op, TypeDef, V, for_each_operand};
use super::{map_operands, resolve};

impl Module {
    /// Whether `v` is an `annotateHandle` whose `ResourceProperties.p0` has
    /// the UAV bit (`0x1000`) clear (strictly read-only SRV).
    pub(super) fn is_ro_annotated_handle(&self, v: V) -> bool {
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
        matches!(self.consts[p0_id as usize].1, Const::Int(p0) if (p0 as u32 & 0x1000) == 0)
    }

    /// Splits a runtime byte address `a` into `(base, const_offset)` where
    /// `a == base + const_offset` (or `base | const_offset` with disjoint bits).
    /// Returns `None` if `a` is itself a constant (constant-offset loads are
    /// already handled by lowering / `REMAT_RO`).
    fn split_runtime_addr(&self, a: V) -> Option<(V, u32)> {
        if self.int_value(a).is_some() {
            return None;
        }
        if let V::Inst(idx) = a
            && let Op::Bin(op, x, y) = self.insts[idx as usize].op
        {
            match op {
                Bin::Add => {
                    if let Some(c) = self.int_value(y) {
                        return Some((x, c as u32));
                    }
                    if let Some(c) = self.int_value(x) {
                        return Some((y, c as u32));
                    }
                }
                Bin::Or => {
                    if let Some(c) = self.int_value(y) {
                        let c = c as u32;
                        if (self.u32_bounds(x).1 & c) == c {
                            return Some((x, c));
                        }
                    }
                    if let Some(c) = self.int_value(x) {
                        let c = c as u32;
                        if (self.u32_bounds(y).1 & c) == c {
                            return Some((y, c));
                        }
                    }
                }
                _ => {}
            }
        }
        Some((a, 0))
    }

    /// Coalesces consecutive runtime-indexed RO `mask=1, align=4`
    /// `dx.op.rawBufferLoad.{f32,i32}` calls within `<= max_gap` instructions
    /// in the same basic block.
    pub(crate) fn wide_window(&mut self, max_gap: u8) -> bool {
        if max_gap == 0 || self.blocks.is_empty() {
            return false;
        }
        let max_gap = usize::from(max_gap);
        let effects = self.effects();
        let reached = self.reached();

        // Collect all read-only annotated handles and build per-inst user lists.
        let mut ro_handles: HashSet<V> = HashSet::new();
        for (i, _) in self.insts.iter().enumerate() {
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
            if let Some(super::super::Term::CondBr(V::Inst(c), ..)) = blk.term {
                term_used[c as usize] = true;
            }
        }

        // Pre-create i8 mask constants 2..=4 only when needed.
        let mut changed = false;
        let mut rewrites: Vec<(u32, u8, Vec<(u32, u32)>)> = Vec::new();

        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] || blk.body.len() < 2 {
                continue;
            }
            let mut pos_of: HashMap<u32, usize> = HashMap::with_capacity(blk.body.len());
            for (pos, &i) in blk.body.iter().enumerate() {
                pos_of.insert(i, pos);
            }

            // (func_id, handle, base) -> Vec<(offset, addr, load_inst, extract_users)>
            type Item = (u32, V, u32, Vec<u32>);
            let mut groups: HashMap<(u32, V, V), Vec<Item>> = HashMap::new();

            for &i in &blk.body {
                let Op::Call(f, args) = &self.insts[i as usize].op else {
                    continue;
                };
                if args.len() != 6 {
                    continue;
                }
                let fname = self.funcs[*f as usize].name.as_str();
                if fname != "dx.op.rawBufferLoad.f32" && fname != "dx.op.rawBufferLoad.i32" {
                    continue;
                }
                if self.int_value(args[0]) != Some(139) {
                    continue;
                }
                let (h, addr, elem_off, mask_v, align_v) =
                    (args[1], args[2], args[3], args[4], args[5]);
                if self.int_value(mask_v) != Some(1)
                    || self.int_value(align_v) != Some(4)
                    || !self.is_undef(elem_off)
                    || !ro_handles.contains(&h)
                {
                    continue;
                }
                let Some((base, off)) = self.split_runtime_addr(addr) else {
                    continue;
                };
                if term_used[i as usize] || users[i as usize].is_empty() {
                    continue;
                }
                let ok_users = users[i as usize].iter().all(|&u| {
                    matches!(self.insts[u as usize].op, Op::Extract(V::Inst(src), 0) if src == i)
                });
                if !ok_users {
                    continue;
                }
                groups
                    .entry((*f, h, base))
                    .or_default()
                    .push((off, addr, i, users[i as usize].clone()));
            }

            for items in groups.into_values() {
                if items.len() < 2 {
                    continue;
                }
                let mut by_off: HashMap<u32, (V, u32, Vec<u32>)> = HashMap::new();
                for (off, addr, inst, us) in items {
                    by_off.entry(off).or_insert((addr, inst, us));
                }
                let mut offs: Vec<u32> = by_off.keys().copied().collect();
                offs.sort_unstable();

                let mut idx = 0usize;
                while idx < offs.len() {
                    let mut run = vec![offs[idx]];
                    let p0 = pos_of[&by_off[&offs[idx]].1];
                    while run.len() < 4 && idx + run.len() < offs.len() {
                        let next_off = offs[idx + run.len()];
                        if run.last().copied().and_then(|o| o.checked_add(4)) != Some(next_off) {
                            break;
                        }
                        let p_next = pos_of[&by_off[&next_off].1];
                        if p_next.abs_diff(p0) > max_gap {
                            break;
                        }
                        let (lo_p, hi_p) = (p0.min(p_next), p0.max(p_next));
                        let blocked = blk.body[lo_p + 1..hi_p].iter().any(|&mid| {
                            self.has_effect(&effects, mid)
                                || matches!(
                                    &self.insts[mid as usize].op,
                                    Op::Call(f, _) if self.funcs[*f as usize].name == "dx.op.barrier"
                                )
                        });
                        if blocked {
                            break;
                        }
                        run.push(next_off);
                    }

                    if run.len() >= 2 {
                        let (start_addr, first_inst, _) = &by_off[&run[0]];
                        let (ub0, kz0, ko0) = self.u32_bounds(*start_addr);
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
                        let safe = (((1u64 << 32) - u64::from(ub)) / 4)
                            .min(run.len() as u64) as usize;
                        if safe >= 2 {
                            let first_pos = pos_of[first_inst];
                            let earliest = run[..safe]
                                .iter()
                                .map(|o| pos_of[&by_off[o].1])
                                .min()
                                .unwrap_or(first_pos);
                            if first_pos == earliest {
                                let mut redirects = Vec::new();
                                for (lane, o) in run[..safe].iter().enumerate().skip(1) {
                                    for &u in &by_off[o].2 {
                                        redirects.push((u, lane as u32));
                                    }
                                }
                                rewrites.push((*first_inst, (1u8 << safe) - 1, redirects));
                                idx += safe;
                                continue;
                            }
                        }
                    }
                    idx += 1;
                }
            }
        }

        if rewrites.is_empty() {
            return false;
        }
        for (first_inst, new_mask, redirects) in rewrites {
            let mask_v = self.i8(new_mask);
            if let Op::Call(_, args) = &mut self.insts[first_inst as usize].op {
                args[4] = mask_v;
            }
            for (u, lane) in redirects {
                self.insts[u as usize].op = Op::Extract(V::Inst(first_inst), lane);
            }
            changed = true;
        }
        if changed {
            self.drop_dead();
        }
        changed
    }

    /// Recursive runtime address split (`P10-V6.2`, depth <= 4): peels nested `Add(x, c)` and
    /// bit-disjoint `Or(x, c)` so nonzero-offset `x2/x4/x8/x16` loads share one canonical `base`.
    pub(super) fn split_runtime_addr_v2(&self, mut a: V, threads: Option<[u32; 3]>) -> Option<(V, u32)> {
        if self.int_value(a).is_some() {
            return None;
        }
        let mut total_off = 0u32;
        for _ in 0..4 {
            let V::Inst(idx) = a else { break };
            match self.insts[idx as usize].op {
                Op::Bin(Bin::Add, x, y) => {
                    if let Some(c) = self.int_value(y) {
                        total_off = total_off.wrapping_add(c as u32);
                        a = x;
                        continue;
                    }
                    if let Some(c) = self.int_value(x) {
                        total_off = total_off.wrapping_add(c as u32);
                        a = y;
                        continue;
                    }
                }
                Op::Bin(Bin::Or, x, y) => {
                    if let Some(c) = self.int_value(y) {
                        let c = c as u32;
                        if (self.u32_bounds_with_threads(x, threads).1 & c) == c {
                            total_off = total_off.wrapping_add(c);
                            a = x;
                            continue;
                        }
                    }
                    if let Some(c) = self.int_value(x) {
                        let c = c as u32;
                        if (self.u32_bounds_with_threads(y, threads).1 & c) == c {
                            total_off = total_off.wrapping_add(c);
                            a = y;
                            continue;
                        }
                    }
                }
                _ => break,
            }
            break;
        }
        Some((a, total_off))
    }

    /// Modular `Z/2^32Z` affine constant folding + `LShr(Shl(x, k), k)` (`v_mad_u32_u24`)
    /// narrowing (`P10-V6.2`), preserving `u32_bounds` and exposing canonical `base + off`.
    fn fold_affine_and_u24(&mut self, threads: Option<[u32; 3]>) -> bool {
        let reached = self.reached();
        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut changed = false;

        for b in 0..self.blocks.len() {
            if !reached[b] {
                continue;
            }
            let body = self.blocks[b].body.clone();
            for i in body {
                if self.types[self.insts[i as usize].ty.0 as usize] != TypeDef::Int(32) {
                    continue;
                }
                match self.insts[i as usize].op {
                    Op::Bin(Bin::Add, a, b_op) => {
                        let (inner, c2) = if let Some(c) = self.int_value(b_op) {
                            (a, c as u32)
                        } else if let Some(c) = self.int_value(a) {
                            (b_op, c as u32)
                        } else {
                            continue;
                        };
                        if let V::Inst(ai) = inner
                            && let Op::Bin(Bin::Add, x, y) = self.insts[ai as usize].op
                        {
                            let inner_pair = if let Some(c1) = self.int_value(y) {
                                Some((x, c1 as u32))
                            } else if let Some(c1) = self.int_value(x) {
                                Some((y, c1 as u32))
                            } else {
                                None
                            };
                            if let Some((base_x, c1)) = inner_pair {
                                let sum = c1.wrapping_add(c2);
                                if sum == 0 {
                                    repl[i as usize] = Some(base_x);
                                } else {
                                    let sum_v = self.i32(sum);
                                    self.insts[i as usize].op = Op::Bin(Bin::Add, base_x, sum_v);
                                }
                                changed = true;
                            }
                        }
                    }
                    Op::Bin(Bin::LShr, V::Inst(si), sh_v) => {
                        if let Some(k) = self.int_value(sh_v).map(|v| v as u32).filter(|&k| k > 0 && k < 32)
                            && let Op::Bin(Bin::Shl, x, sh2) = self.insts[si as usize].op
                            && self.int_value(sh2).map(|v| v as u32) == Some(k)
                        {
                            let m = (1u32 << (32 - k)) - 1;
                            if self.u32_bounds_with_threads(x, threads).0 <= m {
                                repl[i as usize] = Some(x);
                            } else {
                                let mv = self.i32(m);
                                self.insts[i as usize].op = Op::Bin(Bin::And, x, mv);
                            }
                            changed = true;
                        }
                    }
                    _ => {}
                }
            }
        }

        if changed {
            if repl.iter().any(Option::is_some) {
                for (b, blk) in self.blocks.iter().enumerate() {
                    if !reached[b] {
                        continue;
                    }
                    for &idx in blk.phis.iter().chain(&blk.body) {
                        map_operands(&mut self.insts[idx as usize].op, |v| resolve(&repl, v));
                    }
                }
                for (b, blk) in self.blocks.iter_mut().enumerate() {
                    if !reached[b] {
                        continue;
                    }
                    if let Some(super::super::Term::CondBr(c, _, _)) = &mut blk.term {
                        *c = resolve(&repl, *c);
                    }
                }
            }
            self.drop_dead();
        }
        changed
    }

    /// `P10-V6.2` (`WINMAC_M5_ADDR_WIDE_V2=1`): Extended window-guarded coalescing of RO
    /// `dx.op.rawBufferLoad.{f32,i32}` calls with:
    /// 1. Modular affine `(x+c1)+c2` folding + `LShr(Shl(x, k), k)` `u24` narrowing.
    /// 2. Recursive `split_runtime_addr_v2` (fixing `x2`/`x4` nonzero-offset splitting).
    /// 3. Mixed-mask coalescing (`mask=1|3|7` + `mask=1` -> `mask=7|15`).
    /// 4. Reverse-order dominator-safe hoisting (`+8` before `+0`) + per-step gap.
    /// 5. Structured-buffer constant `elem_off` coalescing (`c, c+4, c+8, c+12`).
    pub(crate) fn wide_window_v2(&mut self, max_gap: u8, threads: Option<[u32; 3]>) -> bool {
        if max_gap == 0 || self.blocks.is_empty() {
            return false;
        }
        let mut changed = self.fold_affine_and_u24(threads);
        let max_gap = usize::from(max_gap);
        let effects = self.effects();
        let reached = self.reached();

        let mut ro_handles: HashSet<V> = HashSet::new();
        for (i, _) in self.insts.iter().enumerate() {
            let v = V::Inst(i as u32);
            if self.is_ro_annotated_handle(v) {
                ro_handles.insert(v);
            }
        }
        if ro_handles.is_empty() {
            return changed;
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
            if let Some(super::super::Term::CondBr(V::Inst(c), ..)) = blk.term {
                term_used[c as usize] = true;
            }
        }

        struct LoadItem {
            off: u32,
            lanes: u32,
            addr: V,
            inst: u32,
            /// `(extract_user_id, original_lane)`
            extracts: Vec<(u32, u32)>,
        }
        struct WideRewrite {
            block: usize,
            first_inst: u32,
            hoist_before: Option<u32>,
            new_mask: u8,
            redirects: Vec<(u32, u32)>,
        }
        let mut rewrites: Vec<WideRewrite> = Vec::new();
        let mut claimed: HashSet<u32> = HashSet::new();

        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] || blk.body.len() < 2 {
                continue;
            }
            let mut pos_of: HashMap<u32, usize> = HashMap::with_capacity(blk.body.len());
            for (pos, &i) in blk.body.iter().enumerate() {
                pos_of.insert(i, pos);
            }

            // Key: `(func_id, handle, base_v, is_struct)`
            let mut groups: HashMap<(u32, V, V, bool), Vec<LoadItem>> = HashMap::new();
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
                let (base, off, is_struct) = if self.is_undef(elem_off) {
                    let Some((base, off)) = self.split_runtime_addr_v2(addr, threads) else {
                        continue;
                    };
                    (base, off, false)
                } else if let Some(eo) = self.int_value(elem_off) {
                    (addr, eo as u32, true)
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
                    .entry((*f, h, base, is_struct))
                    .or_default()
                    .push(LoadItem {
                        off,
                        lanes,
                        addr,
                        inst: i,
                        extracts,
                    });
            }

            for ((_, _, _, is_struct), items) in groups {
                if items.len() < 2 {
                    continue;
                }
                let mut by_off: HashMap<u32, LoadItem> = HashMap::new();
                for it in items {
                    by_off.entry(it.off).or_insert(it);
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
                        let want_o = first_o.checked_add(total_lanes * 4);
                        if want_o != Some(next_o) {
                            break;
                        }
                        let next_it = &by_off[&next_o];
                        if total_lanes + next_it.lanes > 4 {
                            break;
                        }
                        let p_next = pos_of[&next_it.inst];
                        // Per-step gap check (`<= max_gap`) instead of cumulative distance from p0.
                        if p_next.abs_diff(prev_p) > max_gap {
                            break;
                        }
                        let cand_min = min_p.min(p_next);
                        let cand_max = max_p.max(p_next);
                        let blocked = blk.body[cand_min + 1..cand_max].iter().any(|&mid| {
                            self.has_effect(&effects, mid)
                                || matches!(
                                    &self.insts[mid as usize].op,
                                    Op::Call(f, _) if self.funcs[*f as usize].name == "dx.op.barrier"
                                )
                        });
                        if blocked {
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
                        let safe_lanes = if is_struct {
                            if first_o.checked_add((total_lanes - 1) * 4).is_some() {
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

                        // Trim `run` to fit `safe_lanes`.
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

                            // Allow reverse-order merge (`+8` before `+0`) iff all operands of
                            // `first_inst` are defined strictly before `earliest_pos` (or dominate `b`).
                            let can_place = if first_pos == earliest_pos {
                                true
                            } else if let Op::Call(_, args) = &self.insts[first_inst as usize].op {
                                args.iter().all(|&opnd| {
                                    if let V::Inst(oid) = opnd {
                                        pos_of.get(&oid).is_none_or(|&op| op < earliest_pos)
                                    } else {
                                        true
                                    }
                                })
                            } else {
                                false
                            };

                            if can_place {
                                let mut redirects = Vec::new();
                                let mut lane_base = first_it.lanes;
                                for &o in fit_run.iter().skip(1) {
                                    let it = &by_off[&o];
                                    for &(u, l) in &it.extracts {
                                        redirects.push((u, lane_base + l));
                                    }
                                    lane_base += it.lanes;
                                }
                                for &o in &fit_run {
                                    claimed.insert(by_off[&o].inst);
                                }
                                rewrites.push(WideRewrite {
                                    block: b,
                                    first_inst,
                                    hoist_before: (first_pos != earliest_pos).then_some(earliest_inst),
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

        if rewrites.is_empty() {
            return changed;
        }
        for rw in rewrites {
            let mask_v = self.i8(rw.new_mask);
            if let Op::Call(_, args) = &mut self.insts[rw.first_inst as usize].op {
                args[4] = mask_v;
            }
            if let Some(target_inst) = rw.hoist_before {
                let body = &mut self.blocks[rw.block].body;
                if let (Some(cur_p), Some(dst_p)) = (
                    body.iter().position(|&x| x == rw.first_inst),
                    body.iter().position(|&x| x == target_inst),
                ) && cur_p > dst_p
                {
                    body.remove(cur_p);
                    body.insert(dst_p, rw.first_inst);
                }
            }
            for (u, lane) in rw.redirects {
                self.insts[u as usize].op = Op::Extract(V::Inst(rw.first_inst), lane);
            }
            changed = true;
        }
        if changed {
            self.drop_dead();
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{Attr, Bin, Module, Op, Term, V};

    fn make_ro_raw_module(gap_nops: usize, use_unproven_addr: bool) -> (Module, u32, u32) {
        let mut m = Module::default();
        let i8t = m.int(8);
        let i32t = m.int(32);
        let f32t = m.float();
        let i8p = m.ptr(i8t);
        let handle_ty = m.named_struct("dx.types.Handle", vec![i8p]);
        let props_ty = m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
        let res_ret = m.named_struct("dx.types.ResRet.f32", vec![f32t, f32t, f32t, f32t, i32t]);
        let tid_ty = m.func_ty(i32t, vec![i32t, i32t]);
        let _ = m.ptr(tid_ty);
        let tid_fn = m.function("dx.op.threadId.i32", tid_ty, Some(Attr::ReadNone), false);
        let ann_ty = m.func_ty(handle_ty, vec![i32t, handle_ty, props_ty]);
        let _ = m.ptr(ann_ty);
        let ann_fn = m.function("dx.op.annotateHandle", ann_ty, Some(Attr::ReadNone), false);
        let raw_ty = m.func_ty(res_ret, vec![i32t, handle_ty, i32t, i32t, i8t, i32t]);
        let _ = m.ptr(raw_ty);
        let raw_fn = m.function("dx.op.rawBufferLoad.f32", raw_ty, Some(Attr::ReadOnly), false);
        let void_t = m.void();
        let store_ty = m.func_ty(
            void_t,
            vec![i32t, handle_ty, i32t, i32t, f32t, f32t, f32t, f32t, i8t, i32t],
        );
        let _ = m.ptr(store_ty);
        let store_fn = m.function("dx.op.rawBufferStore.f32", store_ty, None, false);

        let b0 = m.new_block();
        let c93 = m.i32(93);
        let c0 = m.i32(0);
        let tid = m.call(b0, tid_fn, vec![c93, c0]);
        let base = if use_unproven_addr {
            tid
        } else {
            let mask = m.i32(0xFFFF);
            let clamped = m.bin(b0, Bin::And, tid, mask);
            let four = m.i32(4);
            m.bin(b0, Bin::Shl, clamped, four)
        };

        let raw_h = m.undef(handle_ty);
        let p0 = m.i32(11);
        let p1 = m.i32(0);
        let props = m.aggregate(props_ty, &[p0, p1]);
        let c216 = m.i32(216);
        let h = m.call(b0, ann_fn, vec![c216, raw_h, props]);

        let c139 = m.i32(139);
        let u = m.undef(i32t);
        let m1 = m.i8(1);
        let al4 = m.i32(4);
        let ld0 = m.call(b0, raw_fn, vec![c139, h, base, u, m1, al4]);
        let e0 = m.extract(b0, ld0, 0);

        // Intervening pure instructions to test max_gap window
        let mut cur = tid;
        let one = m.i32(1);
        for _ in 0..gap_nops {
            cur = m.bin(b0, Bin::Add, cur, one);
        }
        let four = m.i32(4);
        let a1 = m.bin(b0, Bin::Add, base, four);
        let ld1 = m.call(b0, raw_fn, vec![c139, h, a1, u, m1, al4]);
        let e1 = m.extract(b0, ld1, 0);

        let uav_p0 = m.i32(0x100B);
        let uav_props = m.aggregate(props_ty, &[uav_p0, p1]);
        let uav_h = m.call(b0, ann_fn, vec![c216, raw_h, uav_props]);
        let c140 = m.i32(140);
        let m3 = m.i8(3);
        let f0 = m.f32(0);
        let _ = m.call(b0, store_fn, vec![c140, uav_h, cur, u, e0, e1, f0, f0, m3, al4]);
        m.terminate(b0, Term::Ret);
        let V::Inst(i0) = ld0 else { unreachable!() };
        let V::Inst(i1) = ld1 else { unreachable!() };
        (m, i0, i1)
    }

    #[test]
    fn wide_window_merges_within_gap_and_skips_beyond_gap() {
        let (mut m_close, ld0, ld1) = make_ro_raw_module(2, false);
        assert!(m_close.wide_window(8));
        assert!(m_close.blocks[0].body.contains(&ld0));
        assert!(!m_close.blocks[0].body.contains(&ld1));
        if let Op::Call(_, args) = &m_close.insts[ld0 as usize].op {
            assert_eq!(m_close.int_value(args[4]), Some(3));
        } else {
            panic!("expected call");
        }

        // Beyond max_gap=8: must NOT merge!
        let (mut m_far, f0, f1) = make_ro_raw_module(12, false);
        assert!(!m_far.wide_window(8));
        assert!(m_far.blocks[0].body.contains(&f0));
        assert!(m_far.blocks[0].body.contains(&f1));
    }

    #[test]
    fn wide_window_rejects_unproven_wrapping_address() {
        let (mut m, ld0, ld1) = make_ro_raw_module(0, true);
        assert!(!m.wide_window(8));
        assert!(m.blocks[0].body.contains(&ld0));
        assert!(m.blocks[0].body.contains(&ld1));
    }

    #[test]
    fn wide_window_v2_handles_nonzero_offset_mixed_masks_and_reverse_order() {
        let mut m = Module::default();
        let i8t = m.int(8);
        let i32t = m.int(32);
        let f32t = m.float();
        let i8p = m.ptr(i8t);
        let handle_ty = m.named_struct("dx.types.Handle", vec![i8p]);
        let props_ty = m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
        let res_ret = m.named_struct("dx.types.ResRet.f32", vec![f32t, f32t, f32t, f32t, i32t]);
        let tid_ty = m.func_ty(i32t, vec![i32t, i32t]);
        let _ = m.ptr(tid_ty);
        let tid_fn = m.function("dx.op.threadIdInGroup.i32", tid_ty, Some(Attr::ReadNone), false);
        let ann_ty = m.func_ty(handle_ty, vec![i32t, handle_ty, props_ty]);
        let _ = m.ptr(ann_ty);
        let ann_fn = m.function("dx.op.annotateHandle", ann_ty, Some(Attr::ReadNone), false);
        let raw_ty = m.func_ty(res_ret, vec![i32t, handle_ty, i32t, i32t, i8t, i32t]);
        let _ = m.ptr(raw_ty);
        let raw_fn = m.function("dx.op.rawBufferLoad.f32", raw_ty, Some(Attr::ReadOnly), false);
        let void_t = m.void();
        let store_ty = m.func_ty(
            void_t,
            vec![i32t, handle_ty, i32t, i32t, f32t, f32t, f32t, f32t, i8t, i32t],
        );
        let _ = m.ptr(store_ty);
        let store_fn = m.function("dx.op.rawBufferStore.f32", store_ty, None, false);

        let b0 = m.new_block();
        let c95 = m.i32(95);
        let c0 = m.i32(0);
        let c4 = m.i32(4);
        let c8 = m.i32(8);
        let c16 = m.i32(16);
        let c24 = m.i32(24);
        let c28 = m.i32(28);
        let tid = m.call(b0, tid_fn, vec![c95, c0]); // <= 31 under [32,1,1]
        // Emulate `v_mad_u32_u24` bit-clear `LShr(Shl(tid, 8), 8) << 4` + nonzero offset `+16`!
        let shl8 = m.bin(b0, Bin::Shl, tid, c8);
        let u24 = m.bin(b0, Bin::LShr, shl8, c8);
        let base = m.bin(b0, Bin::Shl, u24, c4);
        let addr16 = m.bin(b0, Bin::Add, base, c16);
        let addr24 = m.bin(b0, Bin::Add, base, c24);
        let c12 = m.i32(12);
        let addr28 = m.bin(b0, Bin::Add, addr16, c12); // nested Add(Add(base, 16), 12) = base + 28!

        let raw_h = m.undef(handle_ty);
        let p0 = m.i32(11);
        let p1 = m.i32(0);
        let props = m.aggregate(props_ty, &[p0, p1]);
        let c216 = m.i32(216);
        let h = m.call(b0, ann_fn, vec![c216, raw_h, props]);

        let c139 = m.i32(139);
        let u = m.undef(i32t);
        let m1 = m.i8(1);
        let m3 = m.i8(3);
        let al4 = m.i32(4);

        // Emit REVERSE order: `+24` (mask=1), `+16` (mask=3), `+28` (mask=1) -> should coalesce into 1 `mask=15` at `+16`!
        let ld24 = m.call(b0, raw_fn, vec![c139, h, addr24, u, m1, al4]);
        let e2 = m.extract(b0, ld24, 0);
        let ld16 = m.call(b0, raw_fn, vec![c139, h, addr16, u, m3, al4]);
        let e0 = m.extract(b0, ld16, 0);
        let e1 = m.extract(b0, ld16, 1);
        let ld28 = m.call(b0, raw_fn, vec![c139, h, addr28, u, m1, al4]);
        let e3 = m.extract(b0, ld28, 0);

        let uav_p0 = m.i32(0x100B);
        let uav_props = m.aggregate(props_ty, &[uav_p0, p1]);
        let uav_h = m.call(b0, ann_fn, vec![c216, raw_h, uav_props]);
        let c140 = m.i32(140);
        let m15 = m.i8(15);
        let _ = m.call(b0, store_fn, vec![c140, uav_h, c28, u, e0, e1, e2, e3, m15, al4]);
        m.terminate(b0, Term::Ret);

        let V::Inst(i16) = ld16 else { unreachable!() };
        let V::Inst(i24) = ld24 else { unreachable!() };
        let V::Inst(i28) = ld28 else { unreachable!() };
        assert!(m.wide_window_v2(8, Some([32, 1, 1])));
        assert!(m.blocks[0].body.contains(&i16));
        assert!(!m.blocks[0].body.contains(&i24));
        assert!(!m.blocks[0].body.contains(&i28));
        let Op::Call(_, args) = &m.insts[i16 as usize].op else {
            panic!("expected call");
        };
        assert_eq!(m.int_value(args[4]), Some(15));
        // Must have hoisted `i16` before `e2` so SSA dominance holds!
        let V::Inst(e2_id) = e2 else { unreachable!() };
        let p16 = m.blocks[0].body.iter().position(|&x| x == i16).unwrap();
        let pe2 = m.blocks[0].body.iter().position(|&x| x == e2_id).unwrap();
        assert!(p16 < pe2);
    }
}
