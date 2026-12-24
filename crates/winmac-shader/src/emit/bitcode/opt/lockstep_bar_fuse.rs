//! Mac (`WINMAC_M5_LOCKSTEP_BAR_FUSE=1`, `emit::Options::m5_lockstep_bar_fuse`):
//! Wave64 `@exchange` / `@exchange<N>` / `@lockstep` 0-ULP barrier fusion,
//! same-BB `waveActiveBallot` + identical-exchange CSE, and CFG-proven
//! redundant post-load WAR barrier elision (`W7-1`).
//!
//! Why `lockstep_pingpong` (`#25`) leaves a large barrier storm untouched:
//! 1. `lpp_static_sites_global` only touches `[2..=8 x i32]` globals, skipping
//!    `@exchange` (`[128 x i32]` lane-exchange buffer) completely.
//! 2. `lower/exchange.rs` (`exchanged_lane` with `together == true`) already
//!    ping-pongs `@exchange[128]` across disjoint halves `[0..63]` and
//!    `[64..127]`, yet still emits an unconditional post-load WAR `barrier(9)`
//!    after every load even when the next store targets the opposite half or
//!    is separated by another barrier.
//! 3. Guest shaders of several kinds (shadow masks, culling of trees and
//!    props, sorting lights into clusters, lighting of particles)
//!    frequently emit back-to-back identical
//!    `waveActiveBallot(cond)` exchanges (`@exchange0` + `@exchange1`) followed
//!    by independent `@exchange[0..63]` and `@exchange[64..127]` broadcasts —
//!    up to 6 consecutive `dx.op.barrier(80, 9)`s in a single basic block that
//!    collapse mathematically into ONE `dx.op.barrier(80, 9)` with 0 extra
//!    TGSM bytes and 0 extra registers.
//!
//! Three strictly 0-ULP bit-exact sub-passes (compute shaders only):
//! - **Sub-pass 1 (`lbf_cse_same_bb_ballots_and_exchanges`):** CSE duplicate
//!   `dx.op.waveActiveBallot(116, cond)` + `Extract(_, field)` on identical
//!   `cond` within the same compute basic block (invariant active lanes, no
//!   `discard`), then collapse duplicate same-BB TGSM exchanges storing the
//!   exact same SSA value & base index whose target slot range has no external
//!   loads anywhere in the module.
//! - **Sub-pass 2 (`lbf_elide_redundant_war_barriers`):** One-at-a-time CFG
//!   reachability proof on pure store-free `dx.op.barrier(80, 9)`s: if no
//!   backward path (until another kept barrier) writes TGSM/UAVs, and no
//!   forward path (until another kept barrier) stores to any `(gid, [lo, hi])`
//!   overlapping the TGSM loads seen on backward paths, the barrier is
//!   provably redundant and removed immediately before testing the next.
//! - **Sub-pass 3 (`lbf_batch_same_bb_exchanges`):** Fixed-point merging of
//!   adjacent `dx.op.barrier(80, 9)` pairs `(B1, B2)` in the same basic block
//!   by hoisting `S_mid`'s pure/lane-op backward slice + clean TGSM stores
//!   before `B1` and deleting `B2`, strictly guarded by:
//!   (a) zero RAW dependency on `S_mid`'s loads (and no non-TGSM reads/writes),
//!   (b) disjoint `(gid, [lo, hi])` from `S_mid`'s loads,
//!   (c) backward CFG DFS from `B1` (with `B2` removed) finding zero aliasing
//!       TGSM loads/stores, and
//!   (d) forward CFG DFS from `B2` (with `B2` removed) finding zero aliasing
//!       TGSM stores against `S_mid`'s loads.

use std::collections::{HashMap, HashSet, VecDeque};

use super::super::{Bin, Module, Op, Term, TypeDef, V, for_each_operand, pred, successors};
use super::{Effect, map_operands, resolve};

/// Hard per-barrier DFS block-visit cap so pathological CFGs stay bounded.
const MAX_DFS_BLOCKS: usize = 512;

/// Inclusive unsigned 32-bit interval `[lo, hi]` for a TGSM element index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct IdxRange(u32, u32);

impl IdxRange {
    const ALL: Self = Self(0, u32::MAX);

    #[inline]
    fn overlaps(self, other: Self) -> bool {
        self.0 <= other.1 && other.0 <= self.1
    }
}

impl Module {
    /// Exact TGSM group-sync barrier (`dx.op.barrier(80, 9)`) eligible for
    /// fusion or WAR elision (never touches UAV-fencing barrier modes).
    #[inline]
    fn lbf_is_tgsm_barrier(&self, idx: u32) -> bool {
        if let Op::Call(fid, args) = &self.insts[idx as usize].op
            && self.funcs[*fid as usize].name == "dx.op.barrier"
            && args.first().and_then(|&a| self.int_value(a)) == Some(80)
        {
            return args.get(1).and_then(|&a| self.int_value(a)) == Some(9);
        }
        false
    }

    /// Any `dx.op.barrier` that synchronizes the threadgroup and fences TGSM
    /// (`(mode & 9) == 9`), acting as a kept synchronization boundary in CFG DFS.
    #[inline]
    fn lbf_is_sync_tgsm_barrier(&self, idx: u32) -> bool {
        if let Op::Call(fid, args) = &self.insts[idx as usize].op
            && self.funcs[*fid as usize].name == "dx.op.barrier"
            && args.first().and_then(|&a| self.int_value(a)) == Some(80)
        {
            return args
                .get(1)
                .and_then(|&a| self.int_value(a))
                .is_some_and(|m| (m as u32 & 9) == 9);
        }
        false
    }

    #[inline]
    fn lbf_is_any_barrier(&self, idx: u32) -> bool {
        matches!(
            &self.insts[idx as usize].op,
            Op::Call(fid, _) if self.funcs[*fid as usize].name == "dx.op.barrier"
        )
    }

    #[inline]
    fn lbf_is_discard(&self, idx: u32) -> bool {
        matches!(
            &self.insts[idx as usize].op,
            Op::Call(fid, _) if self.funcs[*fid as usize].name == "dx.op.discard"
        )
    }

    /// Returns `Some((gid, idx_v))` if `ptr` is a direct GEP `[0, idx_v]` on a
    /// global `gid`.
    #[inline]
    fn lbf_gep_global(&self, ptr: V) -> Option<(u32, V)> {
        let V::Inst(id) = ptr else { return None };
        if let Op::Gep(_, V::Global(gid), idxs) = &self.insts[id as usize].op
            && idxs.len() == 2
            && self.int_value(idxs[0]) == Some(0)
        {
            return Some((*gid, idxs[1]));
        }
        None
    }

    /// Identifies clean, non-escaping `[N x i32]` `addrspace(3)` TGSM globals:
    /// every reached reference is a direct `[0, idx]` GEP, and every user of
    /// those GEPs is strictly the pointer operand of `Op::Load` or `Op::Store`.
    fn lbf_clean_tgsm_globals(&self, reached: &[bool]) -> Vec<Option<u32>> {
        let n_globals = self.globals.len();
        let mut clean: Vec<Option<u32>> = self
            .globals
            .iter()
            .map(|g| {
                if g.space == 3
                    && let TypeDef::Array(len, elem_ty) = self.types[g.ty.0 as usize]
                    && len >= 2
                    && self.types[elem_ty.0 as usize] == TypeDef::Int(32)
                {
                    Some(len)
                } else {
                    None
                }
            })
            .collect();

        // Map GEP instruction -> owning TGSM global.
        let mut gep_owner: HashMap<u32, usize> = HashMap::new();
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &idx in blk.phis.iter().chain(&blk.body) {
                if let Op::Gep(_, V::Global(g), idxs) = &self.insts[idx as usize].op {
                    let gu = *g as usize;
                    if gu < n_globals && clean[gu].is_some() {
                        if idxs.len() == 2 && self.int_value(idxs[0]) == Some(0) {
                            gep_owner.insert(idx, gu);
                        } else {
                            clean[gu] = None;
                        }
                    }
                    // Still check index operands in case a global was passed as an index.
                    for &iv in idxs {
                        if let V::Global(og) = iv
                            && (og as usize) < n_globals
                        {
                            clean[og as usize] = None;
                        }
                    }
                    continue;
                }
                for_each_operand(&self.insts[idx as usize].op, |v| {
                    if let V::Global(g) = v
                        && (g as usize) < n_globals
                    {
                        clean[g as usize] = None;
                    }
                });
            }
            if let Some(Term::CondBr(V::Global(g), _, _)) = blk.term
                && (g as usize) < n_globals
            {
                clean[g as usize] = None;
            }
        }

        // Verify every user of a clean TGSM GEP is strictly `Load(p)` or `Store(p, val)`
        // (with `val != p`).
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &idx in blk.phis.iter().chain(&blk.body) {
                let op = &self.insts[idx as usize].op;
                match op {
                    Op::Load(p) => {
                        let _ = p;
                    }
                    Op::Store(_, val) => {
                        if let V::Inst(u) = val
                            && let Some(&gu) = gep_owner.get(u)
                        {
                            clean[gu] = None;
                        }
                    }
                    _ => {
                        for_each_operand(op, |v| {
                            if let V::Inst(u) = v
                                && let Some(&gu) = gep_owner.get(&u)
                            {
                                clean[gu] = None;
                            }
                        });
                    }
                }
            }
            if let Some(Term::CondBr(V::Inst(c), _, _)) = blk.term
                && let Some(&gu) = gep_owner.get(&c)
            {
                clean[gu] = None;
            }
        }

        clean
    }

    fn lbf_build_preds(&self, reached: &[bool]) -> Vec<Vec<usize>> {
        let n = self.blocks.len();
        let mut preds = vec![Vec::new(); n];
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &s in successors(blk.term).iter() {
                if s < n && reached[s] {
                    preds[s].push(b);
                }
            }
        }
        preds
    }

    /// Sound non-negative `i32` constant extraction (`0 <= k < 2^31`) so neither
    /// signed GEP offsets nor unsigned interval additions can wrap.
    #[inline]
    fn lbf_nonneg_i32(&self, v: V) -> Option<u32> {
        let k = self.int_value(v)?;
        if (0..0x8000_0000_i64).contains(&k) {
            Some(k as u32)
        } else {
            None
        }
    }

    /// Sound inclusive `[lo, hi]` interval for a TGSM GEP index `v`.
    /// Every runtime value `val` of `v` satisfies `lo <= val && val <= hi`.
    fn lbf_index_range(&self, v: V, threads: Option<[u32; 3]>) -> IdxRange {
        self.lbf_index_range_rec(v, threads, 8)
    }

    fn lbf_index_range_rec(&self, v: V, threads: Option<[u32; 3]>, depth: u32) -> IdxRange {
        if let Some(k) = self.lbf_nonneg_i32(v) {
            return IdxRange(k, k);
        }
        if depth == 0 {
            return IdxRange::ALL;
        }
        if let V::Inst(id) = v {
            match &self.insts[id as usize].op {
                &Op::Bin(Bin::Add, a, b) => {
                    if let Some(k) = self.lbf_nonneg_i32(b) {
                        let r = self.lbf_index_range_rec(a, threads, depth - 1);
                        if let Some(hi) = r.1.checked_add(k)
                            && hi < 0x8000_0000
                        {
                            return IdxRange(r.0 + k, hi);
                        }
                    } else if let Some(k) = self.lbf_nonneg_i32(a) {
                        let r = self.lbf_index_range_rec(b, threads, depth - 1);
                        if let Some(hi) = r.1.checked_add(k)
                            && hi < 0x8000_0000
                        {
                            return IdxRange(r.0 + k, hi);
                        }
                    }
                }
                &Op::Bin(Bin::Or, a, b) => {
                    if let Some(k) = self.lbf_nonneg_i32(b)
                        && (self.u32_bounds_with_threads(a, threads).1 & k) == k
                    {
                        let r = self.lbf_index_range_rec(a, threads, depth - 1);
                        if let Some(hi) = r.1.checked_add(k)
                            && hi < 0x8000_0000
                        {
                            return IdxRange(r.0 + k, hi);
                        }
                    } else if let Some(k) = self.lbf_nonneg_i32(a)
                        && (self.u32_bounds_with_threads(b, threads).1 & k) == k
                    {
                        let r = self.lbf_index_range_rec(b, threads, depth - 1);
                        if let Some(hi) = r.1.checked_add(k)
                            && hi < 0x8000_0000
                        {
                            return IdxRange(r.0 + k, hi);
                        }
                    }
                }
                &Op::Select(cond, t, f) => {
                    let mut tr = self.lbf_index_range_rec(t, threads, depth - 1);
                    let mut fr = self.lbf_index_range_rec(f, threads, depth - 1);
                    // Recognize `select(x <u K, x, fallback)` (`lower/exchange.rs:292-294`).
                    if let V::Inst(cid) = cond {
                        match &self.insts[cid as usize].op {
                            &Op::Cmp(pred::IULT, x, kv) if x == t => {
                                if let Some(k) = self.lbf_nonneg_i32(kv)
                                    && k > 0
                                {
                                    tr.1 = tr.1.min(k - 1);
                                }
                            }
                            &Op::Cmp(pred::IUGE, x, kv) if x == f => {
                                if let Some(k) = self.lbf_nonneg_i32(kv)
                                    && k > 0
                                {
                                    fr.1 = fr.1.min(k - 1);
                                }
                            }
                            _ => {}
                        }
                    }
                    if tr.0 <= tr.1 && fr.0 <= fr.1 {
                        return IdxRange(tr.0.min(fr.0), tr.1.max(fr.1));
                    }
                }
                _ => {}
            }
        }
        let (ub, _, ko) = self.u32_bounds_with_threads(v, threads);
        if ub < 0x8000_0000 {
            IdxRange(ko.min(ub), ub)
        } else {
            IdxRange::ALL
        }
    }

    /// Decomposes a TGSM GEP index into `(base_expr, const_offset)` for exact
    /// relative-slot equivalence across static bank assignments.
    fn lbf_decompose_idx(&self, v: V, threads: Option<[u32; 3]>) -> (Option<V>, u32) {
        self.lbf_decompose_idx_rec(v, threads, 4)
    }

    fn lbf_decompose_idx_rec(
        &self,
        v: V,
        threads: Option<[u32; 3]>,
        depth: u32,
    ) -> (Option<V>, u32) {
        if let Some(k) = self.lbf_nonneg_i32(v) {
            return (None, k);
        }
        if depth == 0 {
            return (Some(v), 0);
        }
        if let V::Inst(id) = v {
            match &self.insts[id as usize].op {
                &Op::Bin(Bin::Add, a, b) => {
                    if let Some(k) = self.lbf_nonneg_i32(b) {
                        let (base, off) = self.lbf_decompose_idx_rec(a, threads, depth - 1);
                        if let Some(sum) = off.checked_add(k)
                            && sum < 0x8000_0000
                        {
                            return (base, sum);
                        }
                    } else if let Some(k) = self.lbf_nonneg_i32(a) {
                        let (base, off) = self.lbf_decompose_idx_rec(b, threads, depth - 1);
                        if let Some(sum) = off.checked_add(k)
                            && sum < 0x8000_0000
                        {
                            return (base, sum);
                        }
                    }
                }
                &Op::Bin(Bin::Or, a, b) => {
                    if let Some(k) = self.lbf_nonneg_i32(b)
                        && (self.u32_bounds_with_threads(a, threads).1 & k) == k
                    {
                        let (base, off) = self.lbf_decompose_idx_rec(a, threads, depth - 1);
                        if let Some(sum) = off.checked_add(k)
                            && sum < 0x8000_0000
                        {
                            return (base, sum);
                        }
                    } else if let Some(k) = self.lbf_nonneg_i32(a)
                        && (self.u32_bounds_with_threads(b, threads).1 & k) == k
                    {
                        let (base, off) = self.lbf_decompose_idx_rec(b, threads, depth - 1);
                        if let Some(sum) = off.checked_add(k)
                            && sum < 0x8000_0000
                        {
                            return (base, sum);
                        }
                    }
                }
                _ => {}
            }
        }
        (Some(v), 0)
    }

    fn lbf_apply_repl(&mut self, reached: &[bool], repl: &[Option<V>], drop_insts: &HashSet<u32>) {
        if !drop_insts.is_empty() {
            for (b, blk) in self.blocks.iter_mut().enumerate() {
                if !reached[b] {
                    continue;
                }
                blk.body.retain(|id| !drop_insts.contains(id));
            }
        }
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &idx in blk.phis.iter().chain(&blk.body) {
                map_operands(&mut self.insts[idx as usize].op, |v| resolve(repl, v));
            }
        }
        for (b, blk) in self.blocks.iter_mut().enumerate() {
            if !reached[b] {
                continue;
            }
            if let Some(Term::CondBr(c, _, _)) = &mut blk.term {
                *c = resolve(repl, *c);
            }
        }
    }

    /// Sub-pass 1:
    /// (A) Same-BB `dx.op.waveActiveBallot(116, cond)` + `Extract(bal, field)` CSE.
    /// (B) Same-BB identical-value TGSM exchange CSE (e.g. `@exchange1` duplicating
    ///     `@exchange0` on the same ballot value): replaces every load of the
    ///     duplicate exchange with the dominating SSA load from the earlier exchange
    ///     and deletes the now-dead duplicate store (leaving its barrier for
    ///     Sub-pass 2 to prove safe to drop).
    fn lbf_cse_same_bb_ballots_and_exchanges(
        &mut self,
        reached: &[bool],
        clean_tgsm: &[Option<u32>],
        threads: Option<[u32; 3]>,
    ) -> bool {
        let mut changed = false;

        // --- Part 1A: Same-BB `waveActiveBallot` + `Extract` CSE ---
        {
            let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
            let mut any_1a = false;
            for (b, blk) in self.blocks.iter().enumerate() {
                if !reached[b] || blk.body.len() < 2 {
                    continue;
                }
                if blk.body.iter().any(|&id| self.lbf_is_discard(id)) {
                    continue;
                }
                let mut seen_ballot: HashMap<V, u32> = HashMap::new();
                let mut ballot_ids: HashSet<u32> = HashSet::new();
                let mut seen_extract: HashMap<(u32, u32), u32> = HashMap::new();
                for &id in &blk.body {
                    match &self.insts[id as usize].op {
                        Op::Call(fid, args)
                            if self.funcs[*fid as usize].name == "dx.op.waveActiveBallot"
                                && args.len() == 2
                                && self.int_value(args[0]) == Some(116)
                                && !self.is_undef(args[1]) =>
                        {
                            let cond = resolve(&repl, args[1]);
                            if let Some(&prev) = seen_ballot.get(&cond) {
                                repl[id as usize] = Some(V::Inst(prev));
                                any_1a = true;
                            } else {
                                seen_ballot.insert(cond, id);
                                ballot_ids.insert(id);
                            }
                        }
                        Op::Extract(src, field) => {
                            let rsrc = resolve(&repl, *src);
                            if let V::Inst(sid) = rsrc
                                && ballot_ids.contains(&sid)
                            {
                                if let Some(&prev) = seen_extract.get(&(sid, *field)) {
                                    repl[id as usize] = Some(V::Inst(prev));
                                    any_1a = true;
                                } else {
                                    seen_extract.insert((sid, *field), id);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            if any_1a {
                self.lbf_apply_repl(reached, &repl, &HashSet::new());
                self.drop_dead();
                changed = true;
            }
        }

        // --- Part 1B: Same-BB identical-value TGSM exchange CSE ---
        // Index all reached loads and stores per clean TGSM global so we can prove
        // in O(1) that a duplicate exchange's slot range has ZERO external loads or
        // stores anywhere in the module.
        let mut all_loads_by_gid: Vec<Vec<(u32, IdxRange)>> = vec![Vec::new(); self.globals.len()];
        let mut all_stores_by_gid: Vec<Vec<(u32, IdxRange)>> = vec![Vec::new(); self.globals.len()];
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &id in &blk.body {
                match &self.insts[id as usize].op {
                    &Op::Load(ptr) => {
                        if let Some((gid, idx_v)) = self.lbf_gep_global(ptr)
                            && (gid as usize) < clean_tgsm.len()
                            && clean_tgsm[gid as usize].is_some()
                        {
                            let r = self.lbf_index_range(idx_v, threads);
                            all_loads_by_gid[gid as usize].push((id, r));
                        }
                    }
                    &Op::Store(ptr, _) => {
                        if let Some((gid, idx_v)) = self.lbf_gep_global(ptr)
                            && (gid as usize) < clean_tgsm.len()
                            && clean_tgsm[gid as usize].is_some()
                        {
                            let r = self.lbf_index_range(idx_v, threads);
                            all_stores_by_gid[gid as usize].push((id, r));
                        }
                    }
                    _ => {}
                }
            }
        }

        #[derive(Clone)]
        struct ExchangeRec {
            val: V,
            st_base: Option<V>,
            rel_range: IdxRange,
            loads: Vec<(u32, usize, Option<V>, u32)>, // `(load_id, body_pos, rel_base, rel_off)`
        }

        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut drop_insts: HashSet<u32> = HashSet::new();
        let mut any_1b = false;

        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] || blk.body.len() < 4 {
                continue;
            }
            if blk.body.iter().any(|&id| self.lbf_is_discard(id)) {
                continue;
            }

            // Collect straight-line exchanges `(store -> sync barrier -> loads)` in `b`.
            let body = &blk.body;
            let mut completed: Vec<ExchangeRec> = Vec::new();
            let mut pos = 0usize;
            while pos + 2 < body.len() {
                let st_id = body[pos];
                let &Op::Store(st_ptr, st_val) = &self.insts[st_id as usize].op else {
                    pos += 1;
                    continue;
                };
                let Some((gid, st_idx)) = self.lbf_gep_global(st_ptr) else {
                    pos += 1;
                    continue;
                };
                if (gid as usize) >= clean_tgsm.len()
                    || clean_tgsm[gid as usize].is_none()
                    || self.is_undef(st_val)
                {
                    pos += 1;
                    continue;
                }
                let st_range = self.lbf_index_range(st_idx, threads);
                if st_range == IdxRange::ALL {
                    pos += 1;
                    continue;
                }
                let (st_base, st_bank) = self.lbf_decompose_idx(st_idx, threads);
                let (Some(rel_lo), Some(rel_hi)) = (
                    st_range.0.checked_sub(st_bank),
                    st_range.1.checked_sub(st_bank),
                ) else {
                    pos += 1;
                    continue;
                };
                let rel_range = IdxRange(rel_lo, rel_hi);

                // Find the next synchronizing TGSM barrier in `b` without any
                // intervening store to `(gid, st_range)` or other barrier.
                let mut bar_pos = None;
                let mut clean_pre = true;
                for (k, &id) in body.iter().enumerate().skip(pos + 1) {
                    if self.lbf_is_sync_tgsm_barrier(id) {
                        bar_pos = Some(k);
                        break;
                    }
                    if self.lbf_is_any_barrier(id) {
                        clean_pre = false;
                        break;
                    }
                    match &self.insts[id as usize].op {
                        &Op::Store(p, _) => {
                            if let Some((og, oi)) = self.lbf_gep_global(p)
                                && og == gid
                                && self.lbf_index_range(oi, threads).overlaps(st_range)
                            {
                                clean_pre = false;
                                break;
                            }
                        }
                        Op::AtomicRmw(..) | Op::CmpXchg(..) => {
                            clean_pre = false;
                            break;
                        }
                        _ => {}
                    }
                }
                let Some(bp) = bar_pos else {
                    pos += 1;
                    continue;
                };
                if !clean_pre {
                    pos += 1;
                    continue;
                }

                // Collect loads of `(gid, overlapping st_range)` after `bp` until
                // the next store to `(gid, st_range)` or end of block.
                let mut loads: Vec<(u32, usize, Option<V>, u32)> = Vec::new();
                let mut loads_ok = true;
                for (lpos, &id) in body.iter().enumerate().skip(bp + 1) {
                    match &self.insts[id as usize].op {
                        &Op::Store(p, _) => {
                            if let Some((og, oi)) = self.lbf_gep_global(p)
                                && og == gid
                                && self.lbf_index_range(oi, threads).overlaps(st_range)
                            {
                                break;
                            }
                        }
                        &Op::Load(p) => {
                            if let Some((og, oi)) = self.lbf_gep_global(p)
                                && og == gid
                                && self.lbf_index_range(oi, threads).overlaps(st_range)
                            {
                                let (lb, lo) = self.lbf_decompose_idx(oi, threads);
                                if let Some(rel) = lo.checked_sub(st_bank) {
                                    loads.push((id, lpos, lb, rel));
                                } else {
                                    loads_ok = false;
                                    break;
                                }
                            }
                        }
                        _ => {}
                    }
                }
                if !loads_ok || loads.is_empty() {
                    pos += 1;
                    continue;
                }

                // Require zero external stores aliasing `(gid, st_range)` anywhere in
                // the module for BOTH `prev` (gated on push into `completed`) and `cur`
                // so neither exchange can observe a prior leftover store on partial slots.
                let external_store = all_stores_by_gid[gid as usize]
                    .iter()
                    .any(|&(sid, sr)| sid != st_id && sr.overlaps(st_range));
                if external_store {
                    pos += 1;
                    continue;
                }

                // Check if an earlier sole-store exchange `prev` in `b` already
                // exchanged the exact same `(st_val, st_base, rel_range)` with
                // matching dominating relative load slots!
                let mut matched_prev: Option<Vec<(u32, u32)>> = None;
                for prev in &completed {
                    if prev.val != st_val
                        || prev.st_base != st_base
                        || prev.rel_range != rel_range
                    {
                        continue;
                    }
                    // Every load in `loads` must match a strictly earlier (dominating)
                    // load in `prev.loads` with the exact same relative `(base, offset)`.
                    let mut pairs = Vec::with_capacity(loads.len());
                    let mut all_found = true;
                    for &(ld2_id, ld2_pos, lb2, rel2) in &loads {
                        if let Some(&(ld1_id, _, _, _)) = prev.loads.iter().find(
                            |&&(_, ld1_pos, lb1, rel1)| {
                                ld1_pos < ld2_pos && lb1 == lb2 && rel1 == rel2
                            },
                        ) {
                            pairs.push((ld2_id, ld1_id));
                        } else {
                            all_found = false;
                            break;
                        }
                    }
                    if all_found {
                        matched_prev = Some(pairs);
                        break;
                    }
                }

                if let Some(pairs) = matched_prev {
                    // Soundness proof for deleting `st_id`: zero external stores (checked
                    // above for both `prev` and `cur`) AND zero reached loads outside
                    // `loads` aliasing `(gid, st_range)` anywhere in the module!
                    let load_set: HashSet<u32> = loads.iter().map(|&(id, _, _, _)| id).collect();
                    let external_load = all_loads_by_gid[gid as usize]
                        .iter()
                        .any(|&(lid, lr)| !load_set.contains(&lid) && lr.overlaps(st_range));
                    if !external_load {
                        for (ld2_id, ld1_id) in pairs {
                            repl[ld2_id as usize] = Some(V::Inst(ld1_id));
                        }
                        drop_insts.insert(st_id);
                        any_1b = true;
                        pos += 1;
                        continue;
                    }
                }

                completed.push(ExchangeRec {
                    val: st_val,
                    st_base,
                    rel_range,
                    loads,
                });
                pos += 1;
            }
        }

        if any_1b {
            self.lbf_apply_repl(reached, &repl, &drop_insts);
            self.drop_dead();
            changed = true;
        }
        changed
    }

    /// Sub-pass 2: One-at-a-time CFG-proven redundant post-load WAR / empty
    /// `dx.op.barrier(80, 9)` elision (0 extra TGSM bytes, 0 extra registers).
    fn lbf_elide_redundant_war_barriers(
        &mut self,
        reached: &[bool],
        preds: &[Vec<usize>],
        clean_tgsm: &[Option<u32>],
        effects: &[Effect],
        threads: Option<[u32; 3]>,
    ) -> bool {
        let n_blocks = self.blocks.len();
        let mut changed = false;

        for b in 0..n_blocks {
            if !reached[b] {
                continue;
            }
            let mut p = 0usize;
            while p < self.blocks[b].body.len() {
                let bw_id = self.blocks[b].body[p];
                if !self.lbf_is_tgsm_barrier(bw_id) {
                    p += 1;
                    continue;
                }

                // 1. Backward CFG DFS from `(b, p)` stopping at any OTHER kept
                //    synchronizing TGSM barrier (`id != bw_id`).
                let mut loads_before: Vec<(u32, IdxRange)> = Vec::new();
                let mut has_reads_before = false;
                let mut backward_ok = true;
                {
                    let mut visited_from_end = vec![false; n_blocks];
                    let mut visited_count = 0usize;
                    let mut queue: VecDeque<(usize, usize)> = VecDeque::new();
                    queue.push_back((b, p));

                    while let Some((cb, end_p)) = queue.pop_front() {
                        visited_count += 1;
                        if visited_count > MAX_DFS_BLOCKS {
                            backward_ok = false;
                            break;
                        }
                        let body = &self.blocks[cb].body;
                        let mut hit_barrier = false;
                        for &id in body[..end_p].iter().rev() {
                            if id != bw_id && self.lbf_is_sync_tgsm_barrier(id) {
                                hit_barrier = true;
                                break;
                            }
                            match &self.insts[id as usize].op {
                                Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => {
                                    backward_ok = false;
                                    break;
                                }
                                Op::Load(ptr) => {
                                    if let Some((gid, idx_v)) = self.lbf_gep_global(*ptr)
                                        && (gid as usize) < clean_tgsm.len()
                                        && clean_tgsm[gid as usize].is_some()
                                    {
                                        let r = self.lbf_index_range(idx_v, threads);
                                        if !loads_before.contains(&(gid, r)) {
                                            loads_before.push((gid, r));
                                        }
                                    } else {
                                        backward_ok = false;
                                        break;
                                    }
                                }
                                Op::Call(fid, _) => match effects[*fid as usize] {
                                    Effect::Writes if id != bw_id => {
                                        backward_ok = false;
                                        break;
                                    }
                                    Effect::Reads => {
                                        has_reads_before = true;
                                    }
                                    _ => {}
                                },
                                _ => {}
                            }
                        }
                        if !backward_ok {
                            break;
                        }
                        if !hit_barrier {
                            for &pr in &preds[cb] {
                                if !visited_from_end[pr] {
                                    visited_from_end[pr] = true;
                                    queue.push_back((pr, self.blocks[pr].body.len()));
                                }
                            }
                        }
                    }
                }

                if !backward_ok {
                    p += 1;
                    continue;
                }

                // 2. Forward CFG DFS from `(b, p + 1)` stopping at any OTHER kept
                //    synchronizing TGSM barrier (`id != bw_id`).
                let mut forward_ok = true;
                {
                    let mut visited_from_start = vec![false; n_blocks];
                    let mut visited_count = 0usize;
                    let mut queue: VecDeque<(usize, usize)> = VecDeque::new();
                    queue.push_back((b, p + 1));

                    while let Some((cb, start_p)) = queue.pop_front() {
                        visited_count += 1;
                        if visited_count > MAX_DFS_BLOCKS {
                            forward_ok = false;
                            break;
                        }
                        let body = &self.blocks[cb].body;
                        let mut hit_barrier = false;
                        for &id in &body[start_p..] {
                            if id != bw_id && self.lbf_is_sync_tgsm_barrier(id) {
                                hit_barrier = true;
                                break;
                            }
                            match &self.insts[id as usize].op {
                                Op::AtomicRmw(..) | Op::CmpXchg(..) => {
                                    forward_ok = false;
                                    break;
                                }
                                Op::Store(ptr, _) => {
                                    if let Some((gid, idx_v)) = self.lbf_gep_global(*ptr)
                                        && (gid as usize) < clean_tgsm.len()
                                        && clean_tgsm[gid as usize].is_some()
                                    {
                                        let r = self.lbf_index_range(idx_v, threads);
                                        if loads_before
                                            .iter()
                                            .any(|&(lg, lr)| lg == gid && lr.overlaps(r))
                                        {
                                            forward_ok = false;
                                            break;
                                        }
                                    } else {
                                        forward_ok = false;
                                        break;
                                    }
                                }
                                Op::Call(fid, _)
                                    if id != bw_id
                                        && effects[*fid as usize] == Effect::Writes
                                        && has_reads_before =>
                                {
                                    forward_ok = false;
                                    break;
                                }
                                _ => {}
                            }
                        }
                        if !forward_ok {
                            break;
                        }
                        if !hit_barrier {
                            for &s in successors(self.blocks[cb].term).iter() {
                                if s < n_blocks && reached[s] && !visited_from_start[s] {
                                    visited_from_start[s] = true;
                                    queue.push_back((s, 0));
                                }
                            }
                        }
                    }
                }

                if forward_ok {
                    // Remove immediately (one-at-a-time invariant!): subsequent
                    // candidates see `bw_id` is gone so two mutually-guarding
                    // WAR barriers can never both be removed.
                    self.blocks[b].body.remove(p);
                    changed = true;
                } else {
                    p += 1;
                }
            }
        }

        changed
    }

    fn lbf_is_cbuffer_load(&self, id: u32) -> bool {
        let Op::Call(fid, _) = &self.insts[id as usize].op else {
            return false;
        };
        let name = self.funcs[*fid as usize].name.as_str();
        name.starts_with("dx.op.cbufferLoad")
    }

    /// True iff `id` is a strictly read-only non-TGSM load (`cbufferLoad*`, `getDimensions`,
    /// or `rawBufferLoad`/`bufferLoad`/`textureLoad`/`sample*` on an RO-annotated SRV handle).
    /// `dx.op.barrier(80, 9)` synchronizes ONLY `addrspace(3)` TGSM memory, never immutable
    /// CBV/SRV memory — UAV reads (`!ro_handles.contains(&h)`) return `false`.
    fn lbf_is_ro_non_tgsm_read(&self, id: u32, ro_handles: &HashSet<V>) -> bool {
        let Op::Call(fid, args) = &self.insts[id as usize].op else {
            return false;
        };
        let name = self.funcs[*fid as usize].name.as_str();
        if name.starts_with("dx.op.cbufferLoad") {
            return true;
        }
        if name == "dx.op.getDimensions" {
            return args.get(1).is_some_and(|h| ro_handles.contains(h));
        }
        if name.starts_with("dx.op.rawBufferLoad")
            || name.starts_with("dx.op.bufferLoad")
            || name.starts_with("dx.op.textureLoad")
            || name.starts_with("dx.op.sample")
        {
            return args.get(1).is_some_and(|h| ro_handles.contains(h));
        }
        false
    }

    /// Sub-pass 3: Fixed-point merging of consecutive independent TGSM exchanges
    /// `(B1, B2)` within the same basic block into ONE shared `dx.op.barrier(80, 9)`.
    fn lbf_batch_same_bb_exchanges(
        &mut self,
        reached: &[bool],
        preds: &[Vec<usize>],
        clean_tgsm: &[Option<u32>],
        effects: &[Effect],
        threads: Option<[u32; 3]>,
        allow_ro_mid_reads: bool,
    ) -> bool {
        let mut ro_handles: HashSet<V> = HashSet::new();
        if allow_ro_mid_reads {
            for i in 0..self.insts.len() {
                let v = V::Inst(i as u32);
                if self.is_ro_annotated_handle(v) {
                    ro_handles.insert(v);
                }
            }
        }
        let n_blocks = self.blocks.len();
        let mut any_changed = false;

        for _ in 0..16 {
            let mut round_changed = false;

            for b in 0..n_blocks {
                if !reached[b] || self.blocks[b].body.len() < 4 {
                    continue;
                }
                if self.blocks[b]
                    .body
                    .iter()
                    .any(|&id| self.lbf_is_discard(id))
                {
                    continue;
                }

                loop {
                    let mut found_merge: Option<(usize, usize, u32, HashSet<u32>)> = None;
                    {
                        let body = &self.blocks[b].body;
                        let bar_positions: Vec<usize> = body
                            .iter()
                            .enumerate()
                            .filter_map(|(i, &id)| self.lbf_is_any_barrier(id).then_some(i))
                            .collect();
                        if bar_positions.len() < 2 {
                            break;
                        }

                        for w in bar_positions.windows(2) {
                            let (p1, p2) = (w[0], w[1]);
                            let (b1_id, b2_id) = (body[p1], body[p2]);
                            if !self.lbf_is_tgsm_barrier(b1_id)
                                || !self.lbf_is_tgsm_barrier(b2_id)
                            {
                                continue;
                            }
                            let s_mid = &body[p1 + 1..p2];
                            if s_mid.is_empty() {
                                continue;
                            }

                            // 1. Classify `S_mid` stores & loads; bail on any non-clean
                            //    memory access, atomic, or non-TGSM Read/Write call.
                            let mut stores_mid: Vec<(u32, u32, IdxRange)> = Vec::new();
                            let mut loads_mid: Vec<(u32, IdxRange)> = Vec::new();
                            let mut mid_ok = true;
                            for &id in s_mid {
                                match &self.insts[id as usize].op {
                                    Op::AtomicRmw(..) | Op::CmpXchg(..) => {
                                        mid_ok = false;
                                        break;
                                    }
                                    Op::Store(ptr, _) => {
                                        if let Some((gid, idx_v)) = self.lbf_gep_global(*ptr)
                                            && (gid as usize) < clean_tgsm.len()
                                            && clean_tgsm[gid as usize].is_some()
                                        {
                                            stores_mid.push((
                                                id,
                                                gid,
                                                self.lbf_index_range(idx_v, threads),
                                            ));
                                        } else {
                                            mid_ok = false;
                                            break;
                                        }
                                    }
                                    Op::Load(ptr) => {
                                        if let Some((gid, idx_v)) = self.lbf_gep_global(*ptr)
                                            && (gid as usize) < clean_tgsm.len()
                                            && clean_tgsm[gid as usize].is_some()
                                        {
                                            let r = self.lbf_index_range(idx_v, threads);
                                            if !loads_mid.contains(&(gid, r)) {
                                                loads_mid.push((gid, r));
                                            }
                                        } else {
                                            mid_ok = false;
                                            break;
                                        }
                                    }
                                    Op::Call(fid, _) => match effects[*fid as usize] {
                                        Effect::Pure | Effect::Lanes => {}
                                        Effect::Reads
                                            if allow_ro_mid_reads
                                                && self.lbf_is_ro_non_tgsm_read(id, &ro_handles) =>
                                        {
                                        }
                                        Effect::Reads | Effect::Writes => {
                                            mid_ok = false;
                                            break;
                                        }
                                    },
                                    _ => {}
                                }
                            }
                            if !mid_ok || stores_mid.is_empty() {
                                continue;
                            }

                            // 2. Mid-disjointness: hoisted stores must not overlap any
                            //    TGSM load in `S_mid`.
                            if loads_mid.iter().any(|&(lg, lr)| {
                                stores_mid
                                    .iter()
                                    .any(|&(_, wg, wr)| wg == lg && wr.overlaps(lr))
                            }) {
                                continue;
                            }

                            // 3. Backward slice `H ⊆ S_mid` of `stores_mid` must be
                            //    100% independent of all loads in `S_mid` (pure + Lanes
                            //    ops + clean TGSM stores only).
                            let mid_set: HashSet<u32> = s_mid.iter().copied().collect();
                            let mut hoist_set: HashSet<u32> = HashSet::new();
                            let mut work: Vec<u32> = Vec::with_capacity(stores_mid.len());
                            for &(sid, _, _) in &stores_mid {
                                if hoist_set.insert(sid) {
                                    work.push(sid);
                                }
                            }
                            let mut slice_ok = true;
                            while let Some(cur) = work.pop() {
                                for_each_operand(&self.insts[cur as usize].op, |v| {
                                    if !slice_ok {
                                        return;
                                    }
                                    if let V::Inst(u) = v
                                        && mid_set.contains(&u)
                                        && !hoist_set.contains(&u)
                                    {
                                        let hoistable = match &self.insts[u as usize].op {
                                            Op::Bin(..)
                                            | Op::Cast(..)
                                            | Op::Cmp(..)
                                            | Op::Select(..)
                                            | Op::Extract(..)
                                            | Op::Gep(..) => true,
                                            Op::Call(fid, _) => match effects[*fid as usize] {
                                                Effect::Pure | Effect::Lanes => true,
                                                Effect::Reads
                                                    if allow_ro_mid_reads
                                                        && self.lbf_is_cbuffer_load(u) =>
                                                {
                                                    true
                                                }
                                                _ => false,
                                            },
                                            _ => false,
                                        };
                                        if hoistable {
                                            hoist_set.insert(u);
                                            work.push(u);
                                        } else {
                                            slice_ok = false;
                                        }
                                    }
                                });
                                if !slice_ok {
                                    break;
                                }
                            }
                            if !slice_ok {
                                continue;
                            }

                            // 4. Backward CFG check from `(b, p1)` treating `b2_id` as
                            //    removed: zero loads/stores in `E_prev` may alias any
                            //    hoisted store `W_hoist`.
                            let mut back_ok = true;
                            {
                                let mut visited_from_end = vec![false; n_blocks];
                                let mut visited_count = 0usize;
                                let mut queue: VecDeque<(usize, usize)> = VecDeque::new();
                                queue.push_back((b, p1));

                                while let Some((cb, end_p)) = queue.pop_front() {
                                    visited_count += 1;
                                    if visited_count > MAX_DFS_BLOCKS {
                                        back_ok = false;
                                        break;
                                    }
                                    let cbody = &self.blocks[cb].body;
                                    let mut hit_barrier = false;
                                    for &id in cbody[..end_p].iter().rev() {
                                        if id != b2_id && self.lbf_is_sync_tgsm_barrier(id) {
                                            hit_barrier = true;
                                            break;
                                        }
                                        match &self.insts[id as usize].op {
                                            Op::AtomicRmw(..) | Op::CmpXchg(..) => {
                                                back_ok = false;
                                                break;
                                            }
                                            Op::Load(ptr) | Op::Store(ptr, _) => {
                                                if let Some((gid, idx_v)) =
                                                    self.lbf_gep_global(*ptr)
                                                    && (gid as usize) < clean_tgsm.len()
                                                    && clean_tgsm[gid as usize].is_some()
                                                {
                                                    let r = self.lbf_index_range(idx_v, threads);
                                                    if stores_mid.iter().any(|&(_, wg, wr)| {
                                                        wg == gid && wr.overlaps(r)
                                                    }) {
                                                        back_ok = false;
                                                        break;
                                                    }
                                                } else {
                                                    back_ok = false;
                                                    break;
                                                }
                                            }
                                            _ => {}
                                        }
                                    }
                                    if !back_ok {
                                        break;
                                    }
                                    if !hit_barrier {
                                        for &pr in &preds[cb] {
                                            if !visited_from_end[pr] {
                                                visited_from_end[pr] = true;
                                                queue.push_back((pr, self.blocks[pr].body.len()));
                                            }
                                        }
                                    }
                                }
                            }
                            if !back_ok {
                                continue;
                            }

                            // 5. Forward CFG check from `(b, p2 + 1)` treating `b2_id` as
                            //    removed: zero stores in `E_next` may alias `loads_mid`.
                            let mut fwd_ok = true;
                            if !loads_mid.is_empty() {
                                let mut visited_from_start = vec![false; n_blocks];
                                let mut visited_count = 0usize;
                                let mut queue: VecDeque<(usize, usize)> = VecDeque::new();
                                queue.push_back((b, p2 + 1));

                                while let Some((cb, start_p)) = queue.pop_front() {
                                    visited_count += 1;
                                    if visited_count > MAX_DFS_BLOCKS {
                                        fwd_ok = false;
                                        break;
                                    }
                                    let cbody = &self.blocks[cb].body;
                                    let mut hit_barrier = false;
                                    for &id in &cbody[start_p..] {
                                        if id != b2_id && self.lbf_is_sync_tgsm_barrier(id) {
                                            hit_barrier = true;
                                            break;
                                        }
                                        match &self.insts[id as usize].op {
                                            Op::AtomicRmw(..) | Op::CmpXchg(..) => {
                                                fwd_ok = false;
                                                break;
                                            }
                                            Op::Store(ptr, _) => {
                                                if let Some((gid, idx_v)) =
                                                    self.lbf_gep_global(*ptr)
                                                    && (gid as usize) < clean_tgsm.len()
                                                    && clean_tgsm[gid as usize].is_some()
                                                {
                                                    let r = self.lbf_index_range(idx_v, threads);
                                                    if loads_mid.iter().any(|&(lg, lr)| {
                                                        lg == gid && lr.overlaps(r)
                                                    }) {
                                                        fwd_ok = false;
                                                        break;
                                                    }
                                                } else {
                                                    fwd_ok = false;
                                                    break;
                                                }
                                            }
                                            _ => {}
                                        }
                                    }
                                    if !fwd_ok {
                                        break;
                                    }
                                    if !hit_barrier {
                                        for &s in successors(self.blocks[cb].term).iter() {
                                            if s < n_blocks
                                                && reached[s]
                                                && !visited_from_start[s]
                                            {
                                                visited_from_start[s] = true;
                                                queue.push_back((s, 0));
                                            }
                                        }
                                    }
                                }
                            }
                            if !fwd_ok {
                                continue;
                            }

                            found_merge = Some((p1, p2, b1_id, hoist_set));
                            break;
                        }
                    }

                    let Some((p1, p2, b1_id, hoist_set)) = found_merge else {
                        break;
                    };

                    // All 5 soundness proofs passed: hoist `hoist_set` before
                    // `b1_id` (preserving exact relative order) and delete `b2_id`.
                    let old_body = std::mem::take(&mut self.blocks[b].body);
                    let mut new_body = Vec::with_capacity(old_body.len() - 1);
                    new_body.extend_from_slice(&old_body[..p1]);
                    for &id in &old_body[p1 + 1..p2] {
                        if hoist_set.contains(&id) {
                            new_body.push(id);
                        }
                    }
                    new_body.push(b1_id);
                    for &id in &old_body[p1 + 1..p2] {
                        if !hoist_set.contains(&id) {
                            new_body.push(id);
                        }
                    }
                    new_body.extend_from_slice(&old_body[p2 + 1..]);
                    self.blocks[b].body = new_body;

                    round_changed = true;
                    any_changed = true;
                }
            }

            if !round_changed {
                break;
            }
        }

        any_changed
    }

    /// Runs `W7-1` (`WINMAC_M5_LOCKSTEP_BAR_FUSE=1`): same-BB `waveActiveBallot`
    /// & duplicate exchange CSE, CFG-proven redundant WAR barrier elision, and
    /// same-BB independent TGSM exchange barrier batching (`0` extra TGSM bytes,
    /// `0` extra registers, strictly 0-ULP bit-exact).
    pub(crate) fn lockstep_bar_fuse(&mut self, threads: Option<[u32; 3]>) -> bool {
        self.lockstep_bar_fuse_with_mode(threads, false)
    }

    /// Runs `W7-1 v2` (`WINMAC_M5_LOCKSTEP_BAR_FUSE=2|3` selective non-cull):
    /// when `allow_ro_mid_reads` is true, allows strictly read-only CBV/SRV
    /// loads to sit between merged `dx.op.barrier(80, 9)` pairs (never writes,
    /// UAV reads, or atomics), unlocking ~246 extra merges in `IrradianceCache`.
    pub(crate) fn lockstep_bar_fuse_with_mode(
        &mut self,
        threads: Option<[u32; 3]>,
        allow_ro_mid_reads: bool,
    ) -> bool {
        if self.blocks.is_empty() || !self.globals.iter().any(|g| g.space == 3) {
            return false;
        }
        let reached = self.reached();
        let has_tgsm_bar = self.blocks.iter().enumerate().any(|(b, blk)| {
            reached[b] && blk.body.iter().any(|&id| self.lbf_is_tgsm_barrier(id))
        });
        if !has_tgsm_bar {
            return false;
        }
        let effects = self.effects();
        let clean_tgsm = self.lbf_clean_tgsm_globals(&reached);
        let preds = self.lbf_build_preds(&reached);

        let mut changed = false;
        changed |= self.lbf_cse_same_bb_ballots_and_exchanges(&reached, &clean_tgsm, threads);
        changed |=
            self.lbf_elide_redundant_war_barriers(&reached, &preds, &clean_tgsm, &effects, threads);
        changed |= self.lbf_batch_same_bb_exchanges(
            &reached,
            &preds,
            &clean_tgsm,
            &effects,
            threads,
            allow_ro_mid_reads,
        );
        if changed {
            // Clean up any store-free/WAR barriers exposed after batching.
            self.lbf_elide_redundant_war_barriers(&reached, &preds, &clean_tgsm, &effects, threads);
            self.drop_dead();
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{Attr, Bin, Module, Op, Term, pred};
    use super::super::check;

    fn count_barriers(m: &Module) -> usize {
        m.blocks
            .iter()
            .flat_map(|b| &b.body)
            .filter(|&&i| {
                matches!(
                    &m.insts[i as usize].op,
                    Op::Call(fid, _) if m.funcs[*fid as usize].name == "dx.op.barrier"
                )
            })
            .count()
    }

    fn count_ballots(m: &Module) -> usize {
        m.blocks
            .iter()
            .flat_map(|b| &b.body)
            .filter(|&&i| {
                matches!(
                    &m.insts[i as usize].op,
                    Op::Call(fid, _) if m.funcs[*fid as usize].name == "dx.op.waveActiveBallot"
                )
            })
            .count()
    }

    /// A small synthetic block with the barriers a shadow-mask shader can have:
    /// - `@exchange0` + `@exchange1` running identical `waveActiveBallot(%cond)` (2 barriers)
    /// - `@exchange[0..63]` broadcast with `together == true` WAR `bar2` (2 barriers)
    /// - `@exchange[64..127]` broadcast with `together == true` WAR `bar2` (2 barriers)
    /// Total: **6 barriers -> 1 single `dx.op.barrier(80, 9)`**, **2 ballots -> 1**, 0 extra TGSM!
    #[test]
    fn collapses_six_barriers_in_shadow_mask_ballot_cse_batch_and_war_pattern() {
        let mut m = Module::default();
        let void = m.void();
        let i1t = m.int(1);
        let i32t = m.int(32);
        let four_i32 = m.named_struct("dx.types.fouri32", vec![i32t, i32t, i32t, i32t]);
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);

        let flat_ty = m.func_ty(i32t, vec![i32t]);
        let _ = m.ptr(flat_ty);
        let flat_fn = m.function(
            "dx.op.flattenedThreadIdInGroup.i32",
            flat_ty,
            Some(Attr::ReadNone),
            false,
        );
        let bal_ty = m.func_ty(four_i32, vec![i32t, i1t]);
        let _ = m.ptr(bal_ty);
        let bal_fn = m.function("dx.op.waveActiveBallot", bal_ty, None, false);
        let bar_ty = m.func_ty(void, vec![i32t, i32t]);
        let _ = m.ptr(bar_ty);
        let bar_fn = m.function("dx.op.barrier", bar_ty, None, false);
        let sink_ty = m.func_ty(void, vec![i32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sink1", sink_ty, None, false);

        let arr2 = m.array(2, i32t);
        let arr128 = m.array(128, i32t);
        let ex0 = m.global("exchange0", arr2, 3);
        let ex1 = m.global("exchange1", arr2, 3);
        let ex_lanes = m.global("exchange", arr128, 3);

        let b0 = m.new_block();
        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c2 = m.i32(2);
        let c5 = m.i32(5);
        let c7 = m.i32(7);
        let c9 = m.i32(9);
        let c13 = m.i32(13);
        let c63 = m.i32(63);
        let c64 = m.i32(64);
        let c80 = m.i32(80);
        let c96 = m.i32(96);
        let c116 = m.i32(116);

        let flat = m.call(b0, flat_fn, vec![c96]);
        let wave_raw = m.bin(b0, Bin::LShr, flat, c5);
        let wave_in = m.cmp(b0, pred::IULT, wave_raw, c2);
        let wave = m.select(b0, wave_in, wave_raw, c0);
        let cond = m.cmp(b0, pred::NE, flat, c0);
        // Two independent per-lane values computed before the exchanges (`%258`, `%256`).
        let v_a = m.bin(b0, Bin::Add, flat, c7);
        let v_b = m.bin(b0, Bin::Add, flat, c13);

        // Exchange #1 (`@exchange0` ballot -> barrier #1).
        let bal0 = m.call(b0, bal_fn, vec![c116, cond]);
        let lo0 = m.extract(b0, bal0, 0);
        let p_ex0_w = m.element(b0, ex0, wave);
        m.store(b0, p_ex0_w, lo0);
        let _ = m.call(b0, bar_fn, vec![c80, c9]);
        let p_ex0_0 = m.element(b0, ex0, c0);
        let p_ex0_1 = m.element(b0, ex0, c1);
        let r0_0 = m.load(b0, p_ex0_0);
        let r0_1 = m.load(b0, p_ex0_1);

        // Exchange #2 (`@exchange1` duplicate ballot on exact same `cond` -> barrier #2).
        let bal1 = m.call(b0, bal_fn, vec![c116, cond]);
        let lo1 = m.extract(b0, bal1, 0);
        let p_ex1_w = m.element(b0, ex1, wave);
        m.store(b0, p_ex1_w, lo1);
        let _ = m.call(b0, bar_fn, vec![c80, c9]);
        let p_ex1_0 = m.element(b0, ex1, c0);
        let p_ex1_1 = m.element(b0, ex1, c1);
        let r1_0 = m.load(b0, p_ex1_0);
        let r1_1 = m.load(b0, p_ex1_1);

        // Exchange #3 (`@exchange[0..63]` -> barrier #3 + WAR barrier #4).
        let in64 = m.cmp(b0, pred::IULT, flat, c64);
        let own0 = m.select(b0, in64, flat, c0);
        let p_l0_st = m.element(b0, ex_lanes, own0);
        m.store(b0, p_l0_st, v_a);
        let _ = m.call(b0, bar_fn, vec![c80, c9]);
        let lane0 = m.bin(b0, Bin::And, r0_0, c63);
        let p_l0_ld = m.element(b0, ex_lanes, lane0);
        let lv_a = m.load(b0, p_l0_ld);
        let _ = m.call(b0, bar_fn, vec![c80, c9]);

        // Exchange #4 (`@exchange[64..127]` -> barrier #5 + WAR barrier #6).
        let own1 = m.bin(b0, Bin::Add, own0, c64);
        let p_l1_st = m.element(b0, ex_lanes, own1);
        m.store(b0, p_l1_st, v_b);
        let _ = m.call(b0, bar_fn, vec![c80, c9]);
        let lane1_base = m.bin(b0, Bin::And, r1_1, c63);
        let lane1 = m.bin(b0, Bin::Add, lane1_base, c64);
        let p_l1_ld = m.element(b0, ex_lanes, lane1);
        let lv_b = m.load(b0, p_l1_ld);
        let _ = m.call(b0, bar_fn, vec![c80, c9]);

        let s0 = m.bin(b0, Bin::Or, r0_1, r1_0);
        let s1 = m.bin(b0, Bin::Add, lv_a, lv_b);
        let out = m.bin(b0, Bin::Xor, s0, s1);
        let _ = m.call(b0, sink_fn, vec![out]);
        m.terminate(b0, Term::Ret);

        assert_eq!(count_barriers(&m), 6);
        assert_eq!(count_ballots(&m), 2);
        assert_eq!(check::ssa(&m), Ok(()));
        assert!(m.lockstep_bar_fuse(Some([8, 8, 1])));
        assert_eq!(check::ssa(&m), Ok(()));
        assert_eq!(count_barriers(&m), 1);
        assert_eq!(count_ballots(&m), 1);
        // Verify exact barrier ordering: all 3 kept TGSM stores strictly precede
        // the single remaining barrier, and all 4 kept TGSM loads strictly follow it!
        let bar_pos = m.blocks[0]
            .body
            .iter()
            .position(|&i| {
                matches!(
                    &m.insts[i as usize].op,
                    Op::Call(fid, _) if m.funcs[*fid as usize].name == "dx.op.barrier"
                )
            })
            .expect("one barrier must remain");
        let store_positions: Vec<usize> = m.blocks[0]
            .body
            .iter()
            .enumerate()
            .filter_map(|(pos, &i)| {
                matches!(&m.insts[i as usize].op, Op::Store(..)).then_some(pos)
            })
            .collect();
        let load_positions: Vec<usize> = m.blocks[0]
            .body
            .iter()
            .enumerate()
            .filter_map(|(pos, &i)| matches!(&m.insts[i as usize].op, Op::Load(..)).then_some(pos))
            .collect();
        assert_eq!(store_positions.len(), 3);
        assert_eq!(load_positions.len(), 4);
        assert!(store_positions.iter().all(|&p| p < bar_pos));
        assert!(load_positions.iter().all(|&p| p > bar_pos));
        assert!(!m.write().is_empty());
        assert!(matches!(m.blocks[0].term, Some(Term::Ret)));
    }

    /// Soundness negative tests:
    /// 1. Dependent second exchange (`v2` depends on first exchange's TGSM load) MUST NOT batch.
    /// 2. Same-half `@exchange[0..63]` overwrite MUST NOT batch across `B1`.
    /// 3. Loop-carried WAR barrier guarding a backedge store to the SAME `(gid, bank)` MUST NOT elide.
    /// 4. Disjoint two-half loop (`[0..63]` then `[64..127]`) SAFELY drops both WAR `bar2`s (`4 -> 2`)
    ///    while keeping both RAW barriers!
    #[test]
    fn preserves_dependent_same_half_and_single_half_loop_war_barriers() {
        // Case 1 & 2: Dependent store + same-half overwrite in straight-line block.
        {
            let mut m = Module::default();
            let void = m.void();
            let i32t = m.int(32);
            let main_ty = m.func_ty(void, vec![]);
            let _ = m.ptr(main_ty);
            let _main = m.function("main", main_ty, None, true);
            let flat_ty = m.func_ty(i32t, vec![i32t]);
            let _ = m.ptr(flat_ty);
            let flat_fn = m.function(
                "dx.op.flattenedThreadIdInGroup.i32",
                flat_ty,
                Some(Attr::ReadNone),
                false,
            );
            let bar_ty = m.func_ty(void, vec![i32t, i32t]);
            let _ = m.ptr(bar_ty);
            let bar_fn = m.function("dx.op.barrier", bar_ty, None, false);
            let sink_ty = m.func_ty(void, vec![i32t]);
            let _ = m.ptr(sink_ty);
            let sink_fn = m.function("dx.op.sink1", sink_ty, None, false);

            let arr128 = m.array(128, i32t);
            let ex = m.global("exchange", arr128, 3);
            let b0 = m.new_block();

            let c0 = m.i32(0);
            let c1 = m.i32(1);
            let c9 = m.i32(9);
            let c64 = m.i32(64);
            let c80 = m.i32(80);
            let c96 = m.i32(96);

            let flat = m.call(b0, flat_fn, vec![c96]);
            let in64 = m.cmp(b0, pred::IULT, flat, c64);
            let own0 = m.select(b0, in64, flat, c0);
            let own1 = m.bin(b0, Bin::Add, own0, c64);

            // Exchange 1: `@exchange[0..63]`
            let p0 = m.element(b0, ex, own0);
            m.store(b0, p0, flat);
            let _ = m.call(b0, bar_fn, vec![c80, c9]);
            let ld0 = m.load(b0, p0);

            // Exchange 2: `@exchange[64..127]` stores `ld0 + 1` (RAW-dependent on `ld0`!).
            let dep_val = m.bin(b0, Bin::Add, ld0, c1);
            let p1 = m.element(b0, ex, own1);
            m.store(b0, p1, dep_val);
            let _ = m.call(b0, bar_fn, vec![c80, c9]);
            let ld1 = m.load(b0, p1);

            // Exchange 3: overwrites `@exchange[64..127]` (same half as Exchange 2!).
            // Requires a WAR barrier before storing to `[64..127]` again, plus a RAW barrier after.
            let _ = m.call(b0, bar_fn, vec![c80, c9]);
            m.store(b0, p1, flat);
            let _ = m.call(b0, bar_fn, vec![c80, c9]);
            let ld2 = m.load(b0, p1);

            let out = m.bin(b0, Bin::Add, ld1, ld2);
            let _ = m.call(b0, sink_fn, vec![out]);
            m.terminate(b0, Term::Ret);

            assert_eq!(count_barriers(&m), 4);
            assert!(!m.lockstep_bar_fuse(Some([64, 1, 1])));
            assert_eq!(count_barriers(&m), 4);
            assert_eq!(check::ssa(&m), Ok(()));
        }

        // Case 3: Single-half loop (`st[0..63] -> B1 -> ld[0..63] -> B2 -> loop`) MUST keep `B2`!
        let build_loop = |two_halves: bool| {
            let mut m = Module::default();
            let void = m.void();
            let i32t = m.int(32);
            let main_ty = m.func_ty(void, vec![]);
            let _ = m.ptr(main_ty);
            let _main = m.function("main", main_ty, None, true);
            let flat_ty = m.func_ty(i32t, vec![i32t]);
            let _ = m.ptr(flat_ty);
            let flat_fn = m.function(
                "dx.op.flattenedThreadIdInGroup.i32",
                flat_ty,
                Some(Attr::ReadNone),
                false,
            );
            let bar_ty = m.func_ty(void, vec![i32t, i32t]);
            let _ = m.ptr(bar_ty);
            let bar_fn = m.function("dx.op.barrier", bar_ty, None, false);

            let arr128 = m.array(128, i32t);
            let ex = m.global("exchange", arr128, 3);
            let b_entry = m.new_block();
            let b_loop = m.new_block();
            let b_exit = m.new_block();

            let c0 = m.i32(0);
            let c1 = m.i32(1);
            let c9 = m.i32(9);
            let c64 = m.i32(64);
            let c80 = m.i32(80);
            let c96 = m.i32(96);

            let flat = m.call(b_entry, flat_fn, vec![c96]);
            let in64 = m.cmp(b_entry, pred::IULT, flat, c64);
            let own0 = m.select(b_entry, in64, flat, c0);
            let own1 = m.bin(b_entry, Bin::Add, own0, c64);
            let p0 = m.element(b_entry, ex, own0);
            let p1 = m.element(b_entry, ex, own1);
            let p_ld0 = m.element(b_entry, ex, c0);
            let p_ld1 = m.element(b_entry, ex, c64);
            m.terminate(b_entry, Term::Br(b_loop));

            // Half 0 exchange.
            m.store(b_loop, p0, flat);
            let _ = m.call(b_loop, bar_fn, vec![c80, c9]);
            let r0 = m.load(b_loop, p_ld0);
            let _ = m.call(b_loop, bar_fn, vec![c80, c9]);

            let stay_val = if two_halves {
                // Half 1 exchange depending on `r0` (so batching cannot merge B1/B3,
                // isolating the disjoint-half loop WAR barrier elision test!).
                let v1 = m.bin(b_loop, Bin::Add, r0, c1);
                m.store(b_loop, p1, v1);
                let _ = m.call(b_loop, bar_fn, vec![c80, c9]);
                let r1 = m.load(b_loop, p_ld1);
                let _ = m.call(b_loop, bar_fn, vec![c80, c9]);
                r1
            } else {
                r0
            };
            let stay = m.cmp(b_loop, pred::NE, stay_val, c0);
            m.terminate(b_loop, Term::CondBr(stay, b_loop, b_exit));
            m.terminate(b_exit, Term::Ret);
            m
        };

        let mut m_single = build_loop(false);
        assert_eq!(count_barriers(&m_single), 2);
        assert!(!m_single.lockstep_bar_fuse(Some([64, 1, 1])));
        assert_eq!(count_barriers(&m_single), 2);
        assert_eq!(check::ssa(&m_single), Ok(()));

        // Case 4: Two disjoint halves in a loop -> drops BOTH WAR barriers (`4 -> 2`) safely!
        let mut m_two = build_loop(true);
        assert_eq!(count_barriers(&m_two), 4);
        assert!(m_two.lockstep_bar_fuse(Some([64, 1, 1])));
        assert_eq!(count_barriers(&m_two), 2);
        assert_eq!(check::ssa(&m_two), Ok(()));
    }

    /// Soundness negative test for Sub-pass 1B: if `prev` (`@exchange0`) has an
    /// earlier external store writing slot 1 (`store @exchange0[1], 42`), a later
    /// exchange on `@exchange1` using the same `(val, idx)` MUST NOT CSE onto
    /// `@exchange0` (whose slot 1 holds `42`, unlike `@exchange1[1]`).
    #[test]
    fn skips_cse_when_prev_exchange_has_external_store() {
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);
        let flat_ty = m.func_ty(i32t, vec![i32t]);
        let _ = m.ptr(flat_ty);
        let flat_fn = m.function(
            "dx.op.flattenedThreadIdInGroup.i32",
            flat_ty,
            Some(Attr::ReadNone),
            false,
        );
        let bar_ty = m.func_ty(void, vec![i32t, i32t]);
        let _ = m.ptr(bar_ty);
        let bar_fn = m.function("dx.op.barrier", bar_ty, None, false);
        let sink_ty = m.func_ty(void, vec![i32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sink1", sink_ty, None, false);

        let arr2 = m.array(2, i32t);
        let ex0 = m.global("exchange0", arr2, 3);
        let ex1 = m.global("exchange1", arr2, 3);
        let b0 = m.new_block();

        let c1 = m.i32(1);
        let c9 = m.i32(9);
        let c42 = m.i32(42);
        let c80 = m.i32(80);
        let c96 = m.i32(96);

        let flat = m.call(b0, flat_fn, vec![c96]);
        // Partial index `idx = flat & 1` (not guaranteed to overwrite slot 1 if
        // only even lanes match or if `ex0[1]` was pre-seeded with `42`).
        let idx = m.bin(b0, Bin::And, flat, c1);
        let p_ex0_1 = m.element(b0, ex0, c1);
        m.store(b0, p_ex0_1, c42);
        let _ = m.call(b0, bar_fn, vec![c80, c9]);

        // Exchange 1 on `@exchange0` (has external store `store @exchange0[1], 42`!).
        let p_ex0_i = m.element(b0, ex0, idx);
        m.store(b0, p_ex0_i, flat);
        let _ = m.call(b0, bar_fn, vec![c80, c9]);
        let r0 = m.load(b0, p_ex0_1);

        // Exchange 2 on `@exchange1` (zero external stores, same `(flat, idx)`).
        // Make `p_ex1_i` store depend on `r0` only via `ex1` so batching cannot
        // merge the two barriers, isolating Sub-pass 1B's `!prev_external_store`!
        let p_ex1_i = m.element(b0, ex1, idx);
        m.store(b0, p_ex1_i, flat);
        let _ = m.call(b0, bar_fn, vec![c80, c9]);
        let p_ex1_1 = m.element(b0, ex1, c1);
        let r1 = m.load(b0, p_ex1_1);

        let out = m.bin(b0, Bin::Add, r0, r1);
        let _ = m.call(b0, sink_fn, vec![out]);
        m.terminate(b0, Term::Ret);

        let before_ex1_stores = m.blocks[0]
            .body
            .iter()
            .filter(|&&i| {
                matches!(&m.insts[i as usize].op, Op::Store(p, _) if *p == p_ex1_i)
            })
            .count();
        assert_eq!(before_ex1_stores, 1);

        // Run pass (Sub-pass 3 may safely batch `@exchange1`'s independent store
        // with `@exchange0`'s barrier, which is sound, while Sub-pass 1B MUST keep
        // BOTH `@exchange1`'s store and its load `r1` distinct from `r0`!).
        let _ = m.lockstep_bar_fuse(Some([64, 1, 1]));
        assert_eq!(check::ssa(&m), Ok(()));
        let after_ex1_stores = m.blocks[0]
            .body
            .iter()
            .filter(|&&i| {
                matches!(&m.insts[i as usize].op, Op::Store(p, _) if *p == p_ex1_i)
            })
            .count();
        let after_ex1_loads = m.blocks[0]
            .body
            .iter()
            .filter(|&&i| matches!(&m.insts[i as usize].op, Op::Load(p) if *p == p_ex1_1))
            .count();
        assert_eq!(after_ex1_stores, 1);
        assert_eq!(after_ex1_loads, 1);
    }

    #[test]
    fn v2_batches_barriers_across_ro_reads_and_blocks_uav_reads() {
        let make_mod = |use_uav_read: bool| -> Module {
            let mut m = Module::default();
            let void = m.void();
            let i1t = m.int(1);
            let i8t = m.int(8);
            let i32t = m.int(32);
            let i8p = m.ptr(i8t);
            let handle = m.named_struct("dx.types.Handle", vec![i8p]);
            let props = m.named_struct("dx.types.ResourceProperties", vec![i32t, i32t]);
            let resret = m.named_struct("dx.types.ResRet.i32", vec![i32t, i32t, i32t, i32t, i32t]);
            let four_i32 = m.named_struct("dx.types.fouri32", vec![i32t, i32t, i32t, i32t]);
            let main_ty = m.func_ty(void, vec![]);
            let _ = m.ptr(main_ty);
            let _main = m.function("main", main_ty, None, true);

            let flat_ty = m.func_ty(i32t, vec![i32t]);
            let _ = m.ptr(flat_ty);
            let flat_fn = m.function("dx.op.flattenedThreadIdInGroup.i32", flat_ty, Some(Attr::ReadNone), false);
            let bal_ty = m.func_ty(four_i32, vec![i32t, i1t]);
            let _ = m.ptr(bal_ty);
            let bal_fn = m.function("dx.op.waveActiveBallot", bal_ty, None, false);
            let bar_ty = m.func_ty(void, vec![i32t, i32t]);
            let _ = m.ptr(bar_ty);
            let bar_fn = m.function("dx.op.barrier", bar_ty, None, false);
            let heap_ty = m.func_ty(handle, vec![i32t, i32t, i1t, i1t]);
            let _ = m.ptr(heap_ty);
            let heap_fn = m.function("dx.op.createHandleFromHeap", heap_ty, Some(Attr::ReadNone), false);
            let ann_ty = m.func_ty(handle, vec![i32t, handle, props]);
            let _ = m.ptr(ann_ty);
            let ann_fn = m.function("dx.op.annotateHandle", ann_ty, Some(Attr::ReadNone), false);
            let rbld_ty = m.func_ty(resret, vec![i32t, handle, i32t, i32t, i8t, i32t]);
            let _ = m.ptr(rbld_ty);
            let rbld_fn = m.function("dx.op.rawBufferLoad.i32", rbld_ty, Some(Attr::ReadOnly), false);
            let sink_ty = m.func_ty(void, vec![i32t]);
            let _ = m.ptr(sink_ty);
            let sink_fn = m.function("dx.op.sink1", sink_ty, None, false);

            let arr2 = m.array(2, i32t);
            let ex0 = m.global("exchange0", arr2, 3);
            let ex1 = m.global("exchange1", arr2, 3);

            let b0 = m.new_block();
            let c0 = m.i32(0);
            let c1 = m.i32(1);
            let c4 = m.i32(4);
            let c5 = m.i32(5);
            let c9 = m.i32(9);
            let c80 = m.i32(80);
            let c96 = m.i32(96);
            let c116 = m.i32(116);
            let c139 = m.i32(139);
            let c216 = m.i32(216);
            let c218 = m.i32(218);
            let m1 = m.i8(1);
            let no = m.bool(false);
            let u = m.undef(i32t);

            let tid = m.call(b0, flat_fn, vec![c96]);
            let wave = m.bin(b0, Bin::LShr, tid, c5);
            let cond0 = m.cmp(b0, pred::NE, tid, c0);
            let cond1 = m.cmp(b0, pred::NE, tid, c1);

            let raw_h = m.call(b0, heap_fn, vec![c218, c0, no, no]);
            let p0_val = m.i32(if use_uav_read { 0x100B } else { 11 });
            let h_props = m.aggregate(props, &[p0_val, c0]);
            let h = m.call(b0, ann_fn, vec![c216, raw_h, h_props]);

            // Exchange #1 on `@exchange0` -> barrier #1.
            let b0_v = m.call(b0, bal_fn, vec![c116, cond0]);
            let b0_w = m.extract(b0, b0_v, 0);
            let p_ex0 = m.element(b0, ex0, wave);
            m.store(b0, p_ex0, b0_w);
            let _ = m.call(b0, bar_fn, vec![c80, c9]);

            // Intervening read (RO SRV or UAV) between barrier #1 and barrier #2!
            let ld = m.call(b0, rbld_fn, vec![c139, h, c0, u, m1, c4]);
            let ld_x = m.extract(b0, ld, 0);

            // Exchange #2 on disjoint `@exchange1` -> barrier #2.
            let b1_v = m.call(b0, bal_fn, vec![c116, cond1]);
            let b1_w = m.extract(b0, b1_v, 0);
            let p_ex1 = m.element(b0, ex1, wave);
            m.store(b0, p_ex1, b1_w);
            let _ = m.call(b0, bar_fn, vec![c80, c9]);

            let p_r0 = m.element(b0, ex0, c0);
            let p_r1 = m.element(b0, ex1, c1);
            let r0 = m.load(b0, p_r0);
            let r1 = m.load(b0, p_r1);
            let s0 = m.bin(b0, Bin::Add, r0, r1);
            let s1 = m.bin(b0, Bin::Add, s0, ld_x);
            let _ = m.call(b0, sink_fn, vec![s1]);
            m.terminate(b0, Term::Ret);
            m
        };

        // v1 (`allow_ro_mid_reads = false`) leaves both barriers; v2 collapses 2 -> 1 across RO SRV read!
        let mut m_v1 = make_mod(false);
        assert!(!m_v1.lockstep_bar_fuse_with_mode(Some([64, 1, 1]), false));
        assert_eq!(count_barriers(&m_v1), 2);

        let mut m_v2 = make_mod(false);
        assert!(m_v2.lockstep_bar_fuse_with_mode(Some([64, 1, 1]), true));
        assert_eq!(count_barriers(&m_v2), 1);
        assert_eq!(check::ssa(&m_v2), Ok(()));

        // UAV read (`p0 = 0x100B`) MUST stay blocked even under v2!
        let mut m_uav = make_mod(true);
        assert!(!m_uav.lockstep_bar_fuse_with_mode(Some([64, 1, 1]), true));
        assert_eq!(count_barriers(&m_uav), 2);
    }
}
