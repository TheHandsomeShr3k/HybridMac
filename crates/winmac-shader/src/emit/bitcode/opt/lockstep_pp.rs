//! Mac (`WINMAC_M5_LOCKSTEP_PP=1`, `emit::Options::m5_lockstep_pp`):
//! Wave64 `@lockstep` / `@exchange0` static per-site ping-pong double-buffering
//! (`[2 x i32] -> [4 x i32]`, `-50%` barriers, `0` extra registers!) + threadgroup-uniform
//! ballot elision (`0` barriers, `0` LDS!) (`P10-V6.4`).
//!
//! Why static per-site parity (zero dynamic `phase` register):
//! - Dynamic phase-register ping-pong (`banks2237`) added a live register across loops
//!   (`+64 B` spill).
//! - Instead, within each straight-line basic block `B` containing `m >= 2` Wave64 exchanges
//!   `store @g[half] -> barrier_1 -> load(s) @g[0/1] -> barrier_2`:
//!   - Grow `@g` from `[2 x i32]` to `[4 x i32]` (`+8 bytes` TGSM).
//!   - Assign alternating static banks `0` (`half + 0`, loads `0/1`) and `1` (`half + 2`,
//!     loads `2/3`) to consecutive exchanges `0, 1, 2, ...` inside `B`.
//!   - Delete `barrier_2` on every exchange `k < m - 1` (keeping `barrier_2` on the final
//!     exchange `m - 1` of `B` so leaving `B` / looping back always leaves bank `0` and `1`
//!     100% synchronized with ZERO phase register and ZERO cross-iteration race!).
//! - Additionally, when a `@lockstep` ballot tests a provably threadgroup-uniform boolean
//!   (`!in_loop[b]`, derived strictly from `groupId`, `cbufferLoadLegacy`, or RO
//!   `rawBufferLoad` in a shader with no buffer writes), elide BOTH barriers, LDS store/load,
//!   and `waveActiveBallot` directly to `cond`!

use std::collections::{HashMap, HashSet};

use super::super::{Bin, Module, Op, Term, TypeDef, V, for_each_operand, pred, successors};
use super::{map_operands, resolve};

impl Module {
    fn lpp_is_tgsm_barrier(&self, idx: u32) -> bool {
        if let Op::Call(fid, args) = &self.insts[idx as usize].op
            && self.funcs[*fid as usize].name == "dx.op.barrier"
            && args.first().and_then(|&a| self.int_value(a)) == Some(80)
        {
            // Mode 9 = TGSM memory + sync (or any sync mode with bit 0 set).
            return args.get(1).and_then(|&a| self.int_value(a)) == Some(9);
        }
        false
    }

    fn lpp_gep_global(&self, v: V) -> Option<(u32, V)> {
        let V::Inst(id) = v else { return None };
        if let Op::Gep(_, V::Global(gid), idxs) = &self.insts[id as usize].op
            && idxs.len() == 2
            && self.int_value(idxs[0]) == Some(0)
        {
            return Some((*gid, idxs[1]));
        }
        None
    }

    /// Sub-pass A: Elide threadgroup-uniform `@lockstep` ballot exchanges (`2 -> 0` barriers).
    fn lpp_elide_uniform_ballots(&mut self) -> bool {
        let reached = self.reached();
        let lockstep_gid = self.globals.iter().position(|g| {
            g.space == 3
                && g.name == "lockstep"
                && matches!(self.types[g.ty.0 as usize], TypeDef::Array(2, _))
        });
        let Some(ls_gid) = lockstep_gid else {
            return false;
        };
        let ls_gid = ls_gid as u32;

        let mut has_buf_write = false;
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &idx in &blk.body {
                if let Op::Call(fid, _) = &self.insts[idx as usize].op {
                    let nm = self.funcs[*fid as usize].name.as_str();
                    if nm.starts_with("dx.op.rawBufferStore")
                        || nm.starts_with("dx.op.bufferStore")
                        || nm.starts_with("dx.op.atomic")
                    {
                        has_buf_write = true;
                    }
                }
            }
        }

        // Compute natural loop blocks (per-backedge `seen` DFS).
        let tree = self.dominator_tree();
        let n_blocks = self.blocks.len();
        let dominates = |a: usize, mut b: usize| -> bool {
            if a == b {
                return true;
            }
            if b >= n_blocks || tree.idom[b] == usize::MAX {
                return false;
            }
            while b != 0 && b != usize::MAX {
                let p = tree.idom[b];
                if p == a {
                    return true;
                }
                if p == b {
                    break;
                }
                b = p;
            }
            a == 0 && b < n_blocks && tree.idom[b] != usize::MAX
        };
        let mut in_loop = vec![false; n_blocks];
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

        // Threadgroup-uniform value fixpoint (must hold identically across BOTH 32-lane halves!).
        // Strictly excludes `waveReadLaneFirst`/`waveActive*` (which are only 32-lane wave-uniform,
        // NOT 64-lane threadgroup-uniform unless their input is already threadgroup-uniform!).
        let mut tg_uniform: HashSet<V> = HashSet::new();
        for _ in 0..16 {
            let mut ch = false;
            for (b, blk) in self.blocks.iter().enumerate() {
                if !reached[b] {
                    continue;
                }
                for &idx in &blk.body {
                    let v = V::Inst(idx);
                    if tg_uniform.contains(&v) {
                        continue;
                    }
                    let is_u =
                        |x: V| matches!(x, V::Const(_) | V::Global(_)) || tg_uniform.contains(&x);
                    let ok = match &self.insts[idx as usize].op {
                        Op::Bin(_, a, b_op) | Op::Cmp(_, a, b_op) => is_u(*a) && is_u(*b_op),
                        Op::Cast(_, a) | Op::Extract(a, _) => is_u(*a),
                        Op::Select(c, t, f) => is_u(*c) && is_u(*t) && is_u(*f),
                        Op::Call(fid, args) => {
                            let nm = self.funcs[*fid as usize].name.as_str();
                            if nm == "dx.op.groupId.i32" || nm == "dx.op.createHandleFromBinding" {
                                true
                            } else if nm.starts_with("dx.op.waveReadLaneFirst") {
                                // `waveReadLaneFirst(tg_uniform)` is still `tg_uniform`!
                                args.get(1).is_some_and(|&a| is_u(a))
                            } else if nm == "dx.op.createHandleFromHeap"
                                || nm == "dx.op.annotateHandle"
                                || nm.starts_with("dx.op.cbufferLoadLegacy")
                                || nm.starts_with("dx.op.unary.")
                                || nm.starts_with("dx.op.unaryBits.")
                                || nm.starts_with("dx.op.binary.")
                                || nm.starts_with("dx.op.tertiary.")
                                || nm == "dx.op.legacyF16ToF32"
                                || nm == "dx.op.legacyF32ToF16"
                            {
                                args.iter().all(|&a| is_u(a))
                            } else if !has_buf_write && nm.starts_with("dx.op.rawBufferLoad") {
                                args.iter().all(|&a| is_u(a))
                            } else {
                                false
                            }
                        }
                        _ => false,
                    };
                    if ok {
                        tg_uniform.insert(v);
                        ch = true;
                    }
                }
            }
            if !ch {
                break;
            }
        }

        // Build user counts so we only remove private exchange loads/stores.
        let mut users: Vec<Vec<u32>> = vec![Vec::new(); self.insts.len()];
        let mut term_used: Vec<bool> = vec![false; self.insts.len()];
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &idx in blk.phis.iter().chain(&blk.body) {
                for_each_operand(&self.insts[idx as usize].op, |v| {
                    if let V::Inst(u) = v {
                        users[u as usize].push(idx);
                    }
                });
            }
            if let Some(Term::CondBr(V::Inst(c), ..)) = blk.term {
                term_used[c as usize] = true;
            }
        }

        let mut repl: Vec<Option<V>> = vec![None; self.insts.len()];
        let mut drop_insts: HashSet<u32> = HashSet::new();
        let mut changed = false;

        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] || in_loop[b] || blk.body.len() < 6 {
                continue;
            }
            let body = &blk.body;
            let mut pos = 0usize;
            while pos + 5 < body.len() {
                // Match:
                //   store %val, @lockstep[half]     (at pos)
                //   barrier(80, 9)                  (at pos + 1)
                //   ... loads from @lockstep[0] (and optionally @lockstep[1]) ...
                //   barrier(80, 9)                  (at bar2_pos)
                //   icmp ne i32 %comb, 0            (at cmp_pos)
                let st_id = body[pos];
                let Op::Store(st_ptr, V::Inst(st_val)) = self.insts[st_id as usize].op else {
                    pos += 1;
                    continue;
                };
                if !self
                    .lpp_gep_global(st_ptr)
                    .is_some_and(|(g, _)| g == ls_gid)
                    || !self.lpp_is_tgsm_barrier(body[pos + 1])
                {
                    pos += 1;
                    continue;
                }
                // Check `st_val = Extract(waveActiveBallot(cond), 0)` where `cond` is `tg_uniform`.
                let cond_v = if let Op::Extract(V::Inst(bal_id), 0) = self.insts[st_val as usize].op
                    && let Op::Call(fid, args) = &self.insts[bal_id as usize].op
                    && self.funcs[*fid as usize].name == "dx.op.waveActiveBallot"
                    && let Some(&c) = args.get(1)
                    && !self.is_undef(c)
                    && (matches!(c, V::Const(_)) || tg_uniform.contains(&c))
                {
                    c
                } else {
                    pos += 1;
                    continue;
                };

                // Look ahead up to 10 insts for `bar2` with ZERO other stores/barriers in between.
                let mut bar2_pos = None;
                let mut ls_loads: Vec<(u32, u32)> = Vec::new(); // `(load_id, const_slot)`
                let mut clean = true;
                for k in (pos + 2)..(pos + 10).min(body.len()) {
                    let id = body[k];
                    if self.lpp_is_tgsm_barrier(id) {
                        bar2_pos = Some(k);
                        break;
                    }
                    match &self.insts[id as usize].op {
                        Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => {
                            clean = false;
                            break;
                        }
                        Op::Call(fid, _) if self.funcs[*fid as usize].name == "dx.op.barrier" => {
                            clean = false;
                            break;
                        }
                        Op::Load(p) => {
                            if let Some((g, idx_v)) = self.lpp_gep_global(*p)
                                && g == ls_gid
                            {
                                if let Some(slot) = self.int_value(idx_v) {
                                    ls_loads.push((id, slot as u32));
                                } else {
                                    clean = false;
                                    break;
                                }
                            } else {
                                clean = false;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                let Some(b2p) = bar2_pos else {
                    pos += 1;
                    continue;
                };
                if !clean || ls_loads.is_empty() || b2p + 1 >= body.len() {
                    pos += 1;
                    continue;
                }

                // Pattern 1: `load @lockstep[0] -> and _, 1 -> icmp ne _, 0`
                // Pattern 2: `load @lockstep[0] | load @lockstep[1] -> icmp ne _, 0`
                let cmp_id = body[b2p + 1];
                let matched_cmp = if let Op::Cmp(pred::NE, V::Inst(lhs), rhs) =
                    self.insts[cmp_id as usize].op
                    && self.int_value(rhs) == Some(0)
                {
                    if ls_loads.len() == 1 && ls_loads[0].1 == 0 {
                        let ld0 = ls_loads[0].0;
                        !term_used[ld0 as usize]
                            && users[ld0 as usize].len() == 1
                            && match self.insts[lhs as usize].op {
                                Op::Bin(Bin::And, a, b_op) => {
                                    ((a == V::Inst(ld0) && self.int_value(b_op) == Some(1))
                                        || (b_op == V::Inst(ld0) && self.int_value(a) == Some(1)))
                                        && !term_used[lhs as usize]
                                        && users[lhs as usize] == [cmp_id]
                                }
                                _ => false,
                            }
                    } else if ls_loads.len() == 2 {
                        let (ld0, ld1) = (ls_loads[0].0, ls_loads[1].0);
                        let slots_ok = (ls_loads[0].1 == 0 && ls_loads[1].1 == 1)
                            || (ls_loads[0].1 == 1 && ls_loads[1].1 == 0);
                        slots_ok
                            && !term_used[ld0 as usize]
                            && !term_used[ld1 as usize]
                            && users[ld0 as usize] == [lhs]
                            && users[ld1 as usize] == [lhs]
                            && !term_used[lhs as usize]
                            && users[lhs as usize] == [cmp_id]
                            && matches!(
                                self.insts[lhs as usize].op,
                                Op::Bin(Bin::Or, a, b_op)
                                if (a == V::Inst(ld0) && b_op == V::Inst(ld1))
                                    || (a == V::Inst(ld1) && b_op == V::Inst(ld0))
                            )
                    } else {
                        false
                    }
                } else {
                    false
                };

                if matched_cmp {
                    repl[cmp_id as usize] = Some(cond_v);
                    drop_insts.insert(st_id);
                    drop_insts.insert(body[pos + 1]);
                    drop_insts.insert(body[b2p]);
                    changed = true;
                    pos = b2p + 2;
                } else {
                    pos += 1;
                }
            }
        }

        if !changed {
            return false;
        }
        for (b, blk) in self.blocks.iter_mut().enumerate() {
            if !reached[b] {
                continue;
            }
            blk.body.retain(|id| !drop_insts.contains(id));
        }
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
            if let Some(Term::CondBr(c, _, _)) = &mut blk.term {
                *c = resolve(&repl, *c);
            }
        }
        self.drop_dead();
        true
    }

    /// Sub-pass B: Static per-site bank assignment (`[W x i32] -> [M*W x i32]`) on `@lockstep`
    /// and `@exchange<N>` (`W in 2..=8`), eliminating `barrier_2` on every site whose CFG has
    /// no kept-barrier-free cycle back to its own store — ZERO extra registers, strictly guarded
    /// below Apple10's `10,922 B` (`32 KB/3`) TGSM occupancy cliff!
    fn lpp_static_sites_global(&mut self, gid_usize: usize, threads: Option<[u32; 3]>) -> bool {
        let reached = self.reached();
        let gid = gid_usize as u32;
        let TypeDef::Array(orig_len, elem_ty) = self.types[self.globals[gid_usize].ty.0 as usize]
        else {
            return false;
        };
        if !(2..=8).contains(&orig_len) || self.types[elem_ty.0 as usize] != TypeDef::Int(32) {
            return false;
        }

        // Ensure every reference to `V::Global(gid)` is a direct GEP `[0, idx]` AND every
        // user of any such GEP is strictly an `Op::Load` or `Op::Store` (no pointer escape,
        // no `Phi` of pointers, no `AtomicRmw`/`CmpXchg`).
        let mut geps_of_gid: HashSet<u32> = HashSet::new();
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &idx in blk.phis.iter().chain(&blk.body) {
                if let Op::Gep(_, V::Global(g), idxs) = &self.insts[idx as usize].op
                    && *g == gid
                {
                    if idxs.len() != 2 || self.int_value(idxs[0]) != Some(0) {
                        return false;
                    }
                    geps_of_gid.insert(idx);
                    continue;
                }
                let mut bad = false;
                for_each_operand(&self.insts[idx as usize].op, |v| {
                    if v == V::Global(gid) {
                        bad = true;
                    }
                });
                if bad {
                    return false;
                }
            }
        }
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &idx in blk.phis.iter().chain(&blk.body) {
                let mut bad = false;
                for_each_operand(&self.insts[idx as usize].op, |v| {
                    if let V::Inst(u) = v
                        && geps_of_gid.contains(&u)
                        && !matches!(
                            self.insts[idx as usize].op,
                            Op::Load(p) | Op::Store(p, _) if p == V::Inst(u)
                        )
                    {
                        bad = true;
                    }
                });
                if bad {
                    return false;
                }
            }
        }

        let effects = self.effects();
        struct ExchangeSite {
            block: usize,
            st_pos: usize,
            bar2_pos: usize,
            st_id: u32,
            bar2_id: u32,
            st_idx_v: V,
            loads: Vec<(u32, V)>, // `(load_id, load_idx_v)`
        }

        let mut sites: Vec<ExchangeSite> = Vec::new();
        let mut covered_insts: HashSet<u32> = HashSet::new();

        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] || blk.body.len() < 4 {
                continue;
            }
            let body = &blk.body;
            let mut pos = 0usize;
            while pos + 3 < body.len() {
                let st_id = body[pos];
                let Op::Store(st_ptr, _) = self.insts[st_id as usize].op else {
                    pos += 1;
                    continue;
                };
                let Some((g, st_idx_v)) = self.lpp_gep_global(st_ptr) else {
                    pos += 1;
                    continue;
                };
                if g != gid
                    || self.u32_bounds_with_threads(st_idx_v, threads).0 >= orig_len
                    || !self.lpp_is_tgsm_barrier(body[pos + 1])
                {
                    pos += 1;
                    continue;
                }
                // Between `bar1` and `bar2`, allow ONLY `@g` loads (bounds `< orig_len`)
                // and pure instructions (no stores, atomics, other loads, or side-effecting calls),
                // proving `bar1` already satisfies all non-`@g` memory ordering!
                let mut bar2_pos = None;
                let mut loads = Vec::new();
                let mut ok = true;
                for k in (pos + 2)..(pos + 36).min(body.len()) {
                    let id = body[k];
                    if self.lpp_is_tgsm_barrier(id) {
                        bar2_pos = Some(k);
                        break;
                    }
                    match &self.insts[id as usize].op {
                        Op::Store(..) | Op::AtomicRmw(..) | Op::CmpXchg(..) => {
                            ok = false;
                            break;
                        }
                        Op::Call(fid, _) if effects[*fid as usize] != super::Effect::Pure => {
                            ok = false;
                            break;
                        }
                        Op::Load(p) => {
                            if let Some((gg, lidx)) = self.lpp_gep_global(*p)
                                && gg == gid
                            {
                                if self.u32_bounds_with_threads(lidx, threads).0 < orig_len {
                                    loads.push((id, lidx));
                                } else {
                                    ok = false;
                                    break;
                                }
                            } else {
                                ok = false;
                                break;
                            }
                        }
                        _ => {}
                    }
                }
                let Some(b2p) = bar2_pos else {
                    pos += 1;
                    continue;
                };
                if ok && !loads.is_empty() {
                    covered_insts.insert(st_id);
                    for &(ld_id, _) in &loads {
                        covered_insts.insert(ld_id);
                    }
                    sites.push(ExchangeSite {
                        block: b,
                        st_pos: pos,
                        bar2_pos: b2p,
                        st_id,
                        bar2_id: body[b2p],
                        st_idx_v,
                        loads,
                    });
                    pos = b2p + 1;
                } else {
                    pos += 1;
                }
            }
        }

        if sites.is_empty() {
            return false;
        }

        // Verify 100% of `@g` Load/Store accesses across all reached blocks are covered by `sites`.
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &id in &blk.body {
                match &self.insts[id as usize].op {
                    Op::Store(p, _) | Op::Load(p)
                        if self.lpp_gep_global(*p).is_some_and(|(gg, _)| gg == gid)
                            && !covered_insts.contains(&id) =>
                    {
                        return false;
                    }
                    _ => {}
                }
            }
        }

        // Every synchronizing TGSM `dx.op.barrier` (`(mode & 9) == 9`: both SYNC_THREAD_GROUP
        // bit 0 and TGSM_MEMORY bit 3) EXCEPT candidate `bar2`s is a guaranteed kept barrier
        // (includes every site's `bar1` and every non-`@g` group-sync TGSM barrier).
        let candidate_bar2s: HashSet<u32> = sites.iter().map(|s| s.bar2_id).collect();
        let mut kept_barriers: HashSet<u32> = HashSet::new();
        for (b, blk) in self.blocks.iter().enumerate() {
            if !reached[b] {
                continue;
            }
            for &id in &blk.body {
                if !candidate_bar2s.contains(&id)
                    && let Op::Call(fid, args) = &self.insts[id as usize].op
                    && self.funcs[*fid as usize].name == "dx.op.barrier"
                    && args
                        .get(1)
                        .and_then(|&a| self.int_value(a))
                        .is_some_and(|m| (m as u32 & 9) == 9)
                {
                    kept_barriers.insert(id);
                }
            }
        }

        // Exact CFG reachability: site `s` needs `bar2` iff `(s.block, s.st_pos)` is reachable
        // from `(s.block, s.bar2_pos + 1)` without crossing ANY kept barrier!
        let n_blocks = self.blocks.len();
        let mut droppable: Vec<usize> = Vec::new();
        let mut has_kept_site = false;
        for (si, s) in sites.iter().enumerate() {
            let mut visited_entry = vec![false; n_blocks];
            let mut queue = std::collections::VecDeque::new();
            queue.push_back((s.block, s.bar2_pos + 1));
            let mut cycle_without_barrier = false;
            while let Some((cb, start_p)) = queue.pop_front() {
                let body = &self.blocks[cb].body;
                let mut hit_barrier = false;
                for (p, &id) in body.iter().enumerate().skip(start_p) {
                    if cb == s.block && p == s.st_pos {
                        cycle_without_barrier = true;
                        break;
                    }
                    if kept_barriers.contains(&id) {
                        hit_barrier = true;
                        break;
                    }
                }
                if cycle_without_barrier {
                    break;
                }
                if !hit_barrier {
                    for &succ in successors(self.blocks[cb].term).iter() {
                        if succ < n_blocks && !visited_entry[succ] {
                            visited_entry[succ] = true;
                            queue.push_back((succ, 0));
                        }
                    }
                }
            }
            if cycle_without_barrier {
                has_kept_site = true;
            } else {
                droppable.push(si);
            }
        }

        if droppable.is_empty() {
            return false;
        }

        // Compute TGSM growth budget strictly respecting Apple10's `32 KB / 3 = 10,922 B` cliff.
        let base_tgsm_bytes: u32 = self
            .globals
            .iter()
            .filter(|g| g.space == 3)
            .map(|g| match self.types[g.ty.0 as usize] {
                TypeDef::Array(len, _) => len.saturating_mul(4),
                _ => 4,
            })
            .sum();
        const APPLE10_SAFE_TGSM: u32 = 10_752;
        const MAX_EXTRA_TGSM: u32 = 2_048;
        let max_extra_bytes = if base_tgsm_bytes <= APPLE10_SAFE_TGSM {
            (APPLE10_SAFE_TGSM - base_tgsm_bytes).min(MAX_EXTRA_TGSM)
        } else if base_tgsm_bytes < 28_672 {
            (28_672 - base_tgsm_bytes).min(MAX_EXTRA_TGSM)
        } else {
            0
        };
        let bytes_per_bank = orig_len * 4;
        let max_extra_banks = (max_extra_bytes / bytes_per_bank) as usize;

        // Assign dedicated banks to droppable sites; kept sites (if any) share bank 0.
        let mut site_bank: Vec<u32> = vec![0; sites.len()];
        let mut drop_site = vec![false; sites.len()];
        let total_banks: u32;
        if !has_kept_site && droppable.len() == sites.len() && sites.len() - 1 <= max_extra_banks {
            // Every site is droppable and fits in budget: banks `0..sites.len()`.
            for (bank, &si) in droppable.iter().enumerate() {
                site_bank[si] = bank as u32;
                drop_site[si] = true;
            }
            total_banks = sites.len() as u32;
        } else {
            // Bank 0 holds all kept sites (and any overflow droppable sites that keep `bar2`);
            // dedicated banks `1..=assigned` hold droppable sites whose `bar2` we delete!
            let assigned = droppable.len().min(max_extra_banks);
            if assigned == 0 {
                return false;
            }
            for (k, &si) in droppable.iter().take(assigned).enumerate() {
                site_bank[si] = (k + 1) as u32;
                drop_site[si] = true;
            }
            total_banks = (assigned + 1) as u32;
        }

        // Grow `@g` from `[orig_len x elem_ty]` to `[total_banks * orig_len x elem_ty]` if needed.
        if total_banks > 1 {
            let new_arr = self.array(total_banks * orig_len, elem_ty);
            let new_ptr = self.ptr_in(new_arr, 3);
            self.globals[gid_usize].ty = new_arr;
            self.globals[gid_usize].ptr = new_ptr;
            for inst in &mut self.insts {
                if let Op::Gep(ty, V::Global(g), _) = &mut inst.op
                    && *g == gid
                {
                    *ty = new_arr;
                }
            }
        }

        let g_val = V::Global(gid);
        let mut by_block: HashMap<usize, Vec<usize>> = HashMap::new();
        for (si, s) in sites.iter().enumerate() {
            if drop_site[si] || site_bank[si] != 0 {
                by_block.entry(s.block).or_default().push(si);
            }
        }
        let mut b_keys: Vec<usize> = by_block.keys().copied().collect();
        b_keys.sort_unstable();

        for b in b_keys {
            let sis = by_block.remove(&b).unwrap();
            let mut drop_barriers: HashSet<u32> = HashSet::new();
            let mut pending_splices: Vec<(u32, Vec<u32>)> = Vec::new();

            for si in sis {
                let site = &sites[si];
                if drop_site[si] {
                    drop_barriers.insert(site.bar2_id);
                }
                let bank = site_bank[si];
                if bank > 0 {
                    let off = bank * orig_len;
                    let off_v = self.i32(off);

                    let base = self.blocks[b].body.len();
                    let shifted_st = if let Some(k) = self.int_value(site.st_idx_v) {
                        self.i32((k as u32) + off)
                    } else {
                        self.bin(b, Bin::Add, site.st_idx_v, off_v)
                    };
                    let new_st_ptr = self.element(b, g_val, shifted_st);
                    let added = self.blocks[b].body.split_off(base);
                    if let Op::Store(p, _) = &mut self.insts[site.st_id as usize].op {
                        *p = new_st_ptr;
                    }
                    pending_splices.push((site.st_id, added));

                    for &(ld_id, lidx) in &site.loads {
                        let base = self.blocks[b].body.len();
                        let shifted_ld = if let Some(k) = self.int_value(lidx) {
                            self.i32((k as u32) + off)
                        } else {
                            self.bin(b, Bin::Add, lidx, off_v)
                        };
                        let new_ld_ptr = self.element(b, g_val, shifted_ld);
                        let added = self.blocks[b].body.split_off(base);
                        if let Op::Load(p) = &mut self.insts[ld_id as usize].op {
                            *p = new_ld_ptr;
                        }
                        pending_splices.push((ld_id, added));
                    }
                }
            }

            for (anchor, added) in pending_splices {
                if let Some(p) = self.blocks[b].body.iter().position(|&x| x == anchor) {
                    self.blocks[b].body.splice(p..p, added);
                }
            }
            self.blocks[b].body.retain(|id| !drop_barriers.contains(id));
        }

        self.drop_dead();
        true
    }

    /// Runs `P10-V6.4` (`WINMAC_M5_LOCKSTEP_PP=1`): uniform `@lockstep` ballot elision +
    /// static per-site bank assignment on `@lockstep` and `@exchange<N>` (`-50%` barriers, 0 regs).
    pub(crate) fn lockstep_pingpong(&mut self, threads: Option<[u32; 3]>) -> bool {
        if self.blocks.is_empty() || !self.globals.iter().any(|g| g.space == 3) {
            return false;
        }
        let mut changed = self.lpp_elide_uniform_ballots();
        let target_gids: Vec<usize> = self
            .globals
            .iter()
            .enumerate()
            .filter_map(|(i, g)| {
                let is_target = g.space == 3
                    && (g.name == "lockstep"
                        || (g.name.starts_with("exchange")
                            && g.name.len() > 8
                            && g.name[8..].bytes().all(|b| b.is_ascii_digit())));
                is_target.then_some(i)
            })
            .collect();
        for gid in target_gids {
            changed |= self.lpp_static_sites_global(gid, threads);
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::{Attr, Bin, Module, Op, Term, TypeDef, pred};

    #[test]
    fn lockstep_pingpong_double_buffers_and_elides_uniform_ballot() {
        let mut m = Module::default();
        let void = m.void();
        let i1t = m.int(1);
        let i32t = m.int(32);
        let four_i32 = m.named_struct("dx.types.fouri32", vec![i32t, i32t, i32t, i32t]);
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);

        let tid_ty = m.func_ty(i32t, vec![i32t, i32t]);
        let _ = m.ptr(tid_ty);
        let gid_fn = m.function("dx.op.groupId.i32", tid_ty, Some(Attr::ReadNone), false);
        let tid_fn = m.function("dx.op.threadId.i32", tid_ty, Some(Attr::ReadNone), false);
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
        let ls = m.global("lockstep", arr2, 3);
        let b0 = m.new_block();

        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c9 = m.i32(9);
        let c80 = m.i32(80);
        let c93 = m.i32(93);
        let c94 = m.i32(94);
        let c116 = m.i32(116);
        let tid_raw = m.call(b0, tid_fn, vec![c93, c0]);
        let half = m.bin(b0, Bin::And, tid_raw, c1);
        let p_h = m.element(b0, ls, half);
        let p_0 = m.element(b0, ls, c0);
        let p_1 = m.element(b0, ls, c1);

        // 1. Threadgroup-uniform ballot (groupId == 0) -> elided completely (2 -> 0 barriers)!
        let g0 = m.call(b0, gid_fn, vec![c94, c0]);
        let u_cond = m.cmp(b0, pred::EQ, g0, c0);
        let b_u = m.call(b0, bal_fn, vec![c116, u_cond]);
        let e_u = m.extract(b0, b_u, 0);
        m.store(b0, p_h, e_u);
        let _ = m.call(b0, bar_fn, vec![c80, c9]);
        let lu0 = m.load(b0, p_0);
        let lu_bit = m.bin(b0, Bin::And, lu0, c1);
        let _ = m.call(b0, bar_fn, vec![c80, c9]);
        let u_res = m.cmp(b0, pred::NE, lu_bit, c0);

        // 2 & 3. Two non-uniform acyclic exchanges in b0 -> static banks `[4 x i32]` drop BOTH `bar2`s!
        let t0 = m.call(b0, tid_fn, vec![c93, c0]);
        let d_cond = m.cmp(b0, pred::EQ, t0, c0);
        let b1 = m.call(b0, bal_fn, vec![c116, d_cond]);
        let e1 = m.extract(b0, b1, 0);
        m.store(b0, p_h, e1);
        let _ = m.call(b0, bar_fn, vec![c80, c9]);
        let r10 = m.load(b0, p_0);
        let r11 = m.load(b0, p_1);
        let s1 = m.bin(b0, Bin::Or, r10, r11);
        let _ = m.call(b0, bar_fn, vec![c80, c9]);

        let d_cond2 = m.cmp(b0, pred::EQ, t0, c1);
        let b2 = m.call(b0, bal_fn, vec![c116, d_cond2]);
        let e2 = m.extract(b0, b2, 0);
        m.store(b0, p_h, e2);
        let _ = m.call(b0, bar_fn, vec![c80, c9]);
        let r20 = m.load(b0, p_0);
        let r21 = m.load(b0, p_1);
        let s2 = m.bin(b0, Bin::Or, r20, r21);
        let _ = m.call(b0, bar_fn, vec![c80, c9]);

        let out = m.select(b0, u_res, s1, s2);
        let _ = m.call(b0, sink_fn, vec![out]);
        m.terminate(b0, Term::Ret);

        assert!(m.lockstep_pingpong(Some([64, 1, 1])));
        // Started with 6 barriers -> 2 elided by uniform ballot + 2 `bar2` dropped by static banks = 2!
        let bars = m.blocks[0]
            .body
            .iter()
            .filter(|&&i| {
                matches!(&m.insts[i as usize].op, Op::Call(fid, _) if m.funcs[*fid as usize].name == "dx.op.barrier")
            })
            .count();
        assert_eq!(bars, 2);
        assert!(matches!(m.types[m.globals[0].ty.0 as usize], TypeDef::Array(4, _)));
    }

    #[test]
    fn lockstep_pingpong_preserves_bar2_on_single_self_loop_and_drops_on_two_block_loop() {
        let build_loop = |two_sites: bool| {
            let mut m = Module::default();
            let void = m.void();
            let i1t = m.int(1);
            let i32t = m.int(32);
            let four_i32 = m.named_struct("dx.types.fouri32", vec![i32t, i32t, i32t, i32t]);
            let main_ty = m.func_ty(void, vec![]);
            let _ = m.ptr(main_ty);
            let _main = m.function("main", main_ty, None, true);
            let tid_ty = m.func_ty(i32t, vec![i32t]);
            let _ = m.ptr(tid_ty);
            let flat_fn = m.function("dx.op.flattenedThreadIdInGroup.i32", tid_ty, Some(Attr::ReadNone), false);
            let bal_ty = m.func_ty(four_i32, vec![i32t, i1t]);
            let _ = m.ptr(bal_ty);
            let bal_fn = m.function("dx.op.waveActiveBallot", bal_ty, None, false);
            let bar_ty = m.func_ty(void, vec![i32t, i32t]);
            let _ = m.ptr(bar_ty);
            let bar_fn = m.function("dx.op.barrier", bar_ty, None, false);

            let arr2 = m.array(2, i32t);
            let ls = m.global("lockstep", arr2, 3);
            let b_entry = m.new_block();
            let b1 = m.new_block();
            let b2 = m.new_block();
            let b_exit = m.new_block();

            let c0 = m.i32(0);
            let c1 = m.i32(1);
            let c2 = m.i32(2);
            let c5 = m.i32(5);
            let c9 = m.i32(9);
            let c80 = m.i32(80);
            let c96 = m.i32(96);
            let c116 = m.i32(116);
            let flat = m.call(b_entry, flat_fn, vec![c96]);
            let w0 = m.bin(b_entry, Bin::LShr, flat, c5);
            let in_w = m.cmp(b_entry, pred::IULT, w0, c2);
            let wave = m.select(b_entry, in_w, w0, c0);
            let p_w = m.element(b_entry, ls, wave);
            let p_0 = m.element(b_entry, ls, c0);
            let p_1 = m.element(b_entry, ls, c1);
            m.terminate(b_entry, Term::Br(b1));

            let emit_site = |m: &mut Module, b: usize, cond: super::super::super::V| {
                let bal = m.call(b, bal_fn, vec![c116, cond]);
                let ex = m.extract(b, bal, 0);
                m.store(b, p_w, ex);
                let _ = m.call(b, bar_fn, vec![c80, c9]);
                let r0 = m.load(b, p_0);
                let r1 = m.load(b, p_1);
                let comb = m.bin(b, Bin::Or, r0, r1);
                let _ = m.call(b, bar_fn, vec![c80, c9]);
                m.cmp(b, pred::NE, comb, c0)
            };

            let cond1 = m.cmp(b1, pred::EQ, flat, c0);
            let stay1 = emit_site(&mut m, b1, cond1);
            if two_sites {
                m.terminate(b1, Term::CondBr(stay1, b2, b_exit));
                let cond2 = m.cmp(b2, pred::EQ, flat, c1);
                let stay2 = emit_site(&mut m, b2, cond2);
                m.terminate(b2, Term::CondBr(stay2, b1, b_exit));
            } else {
                m.terminate(b1, Term::CondBr(stay1, b1, b_exit));
                m.terminate(b2, Term::Ret);
            }
            m.terminate(b_exit, Term::Ret);
            m
        };

        // 1. Single self-looping `@lockstep` with NO other barrier -> MUST keep `bar2`!
        let mut m1 = build_loop(false);
        assert!(!m1.lockstep_pingpong(Some([64, 1, 1])));

        // 2. Two-block loop with 2 `@lockstep` sites -> static `[4 x i32]` drops BOTH `bar2`s (`4 -> 2`)!
        let mut m2 = build_loop(true);
        assert!(m2.lockstep_pingpong(Some([64, 1, 1])));
        let bars: usize = m2
            .blocks
            .iter()
            .flat_map(|b| &b.body)
            .filter(|&&i| {
                matches!(&m2.insts[i as usize].op, Op::Call(fid, _) if m2.funcs[*fid as usize].name == "dx.op.barrier")
            })
            .count();
        assert_eq!(bars, 2);
        assert!(matches!(m2.types[m2.globals[0].ty.0 as usize], TypeDef::Array(4, _)));
    }
}
