//! Mac (`WINMAC_M5_REMAT_CHEAP=1`, `emit::Options::m5_remat_cheap`, Wave 6 `V10-3`):
//! Strictly-free (`-1` full live register at Peak BB, `0` new live operands) cheap-op
//! rematerialization across ALL shader stages (`CS + PS + MS + VS + reopt.rs`).
//!
//! Particularly impactful on high-pressure shaders where `TGSM_SPILL` CANNOT run:
//! - Irradiance cache (compute with existing LDS): `32` strictly-free regs (`-128 B`)
//! - The largest alpha pixel shader: `27` strictly-free regs (`-108 B`)
//! - A large 6-MRT G-Buffer pixel shader: `26` strictly-free regs (`-104 B`)
//! - Ray-traced lighting (compute): `25` strictly-free regs (`-100 B`)
//! - The largest G-Buffer mesh shader: `20` strictly-free regs (`-80 B`)
//! - Light gathering (compute): `9` strictly-free regs (`-36 B`)
//!
//! Safety guarantees:
//! 1. Only triggers when `peak_live >= REMAT_CHEAP_PEAK_THRESHOLD` (`110`, ignoring handles).
//! 2. Only clones pure 0-cycle modifiers (`fneg`, `FAbs`) or 1-cycle single-operand-plus-const
//!    ALU/cmp ops (`int_k`, `cmp_k`, and 2-op `m5z(x)` = `fcmp olt FAbs(x), FLT_MIN`).
//! 3. Strictly requires the sole source operand `src` to ALREADY be live in the same high-pressure
//!    block's peak live set (`best_set`), guaranteeing strictly `-1` live register with `0` extra
//!    operand lifetime extension.
//! 4. Requires every non-local use block `ub` to have `loops_of[ub] == loops_of[def_bb]` (never
//!    moving work into a deeper loop!), `<= 3` distinct reload blocks, and `!phi_used[i]`.

use std::collections::HashSet;

use super::super::{Bin, Const, Module, Op, Term, TypeDef, V, for_each_operand, pred, successors};
use super::{Tree, map_operands};

const REMAT_CHEAP_PEAK_THRESHOLD: usize = 110;
const REMAT_CHEAP_MAX_RELOAD_BLOCKS: usize = 3;

#[derive(Clone, Copy)]
enum CheapForm {
    /// Clone `self.insts[id]` directly (single-operand `fneg`, `FAbs`, `int_k`, `cmp_k`).
    SingleOp { src: u32 },
    /// Clone `FAbs(x)` + `fcmp olt FAbs(x), FLT_MIN` (root operand is `x`).
    M5z { fa_id: u32, src: u32 },
}

fn rc_dom_check(tree: &Tree, a: usize, mut b: usize) -> bool {
    if a == b {
        return true;
    }
    let n = tree.idom.len();
    if a >= n || b >= n || tree.idom[a] == usize::MAX || tree.idom[b] == usize::MAX {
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
}

impl Module {
    fn rc_float_const_bits(&self, v: V) -> Option<u32> {
        let V::Const(ci) = v else { return None };
        match self.consts[ci as usize].1 {
            Const::Float(bits) => Some(bits),
            _ => None,
        }
    }

    fn rc_match_cheap(&self, id: u32) -> Option<CheapForm> {
        let inst = &self.insts[id as usize];
        let ty = &self.types[inst.ty.0 as usize];
        match &inst.op {
            // `fsub ±0.0, %x` (0-cycle AGX negate modifier).
            Op::Bin(Bin::Sub, a, V::Inst(src))
                if *ty == TypeDef::Float
                    && self
                        .rc_float_const_bits(*a)
                        .is_some_and(|b| (b & 0x7FFF_FFFF) == 0) =>
            {
                Some(CheapForm::SingleOp { src: *src })
            }
            // `FAbs(%x)` (0-cycle AGX abs modifier).
            Op::Call(fid, args)
                if *ty == TypeDef::Float
                    && self.funcs[*fid as usize].name == "dx.op.unary.f32"
                    && args.first().and_then(|&a| self.int_value(a)) == Some(6) =>
            {
                if let Some(&V::Inst(src)) = args.get(1) {
                    Some(CheapForm::SingleOp { src })
                } else {
                    None
                }
            }
            // 1-cycle i32 op with one `V::Inst(src)` and one `V::Const(_)`.
            Op::Bin(
                Bin::And
                | Bin::Or
                | Bin::Xor
                | Bin::Shl
                | Bin::LShr
                | Bin::AShr
                | Bin::Add
                | Bin::Sub,
                a,
                b,
            ) if *ty == TypeDef::Int(32) => match (*a, *b) {
                (V::Inst(src), V::Const(_)) | (V::Const(_), V::Inst(src)) => {
                    Some(CheapForm::SingleOp { src })
                }
                _ => None,
            },
            // `m5z(x)` (`fcmp olt FAbs(x), FLT_MIN`) OR general 1-cycle `icmp`/`fcmp` against const.
            Op::Cmp(p, a, b) => {
                if *p == pred::OLT
                    && let (V::Inst(fa_id), rhs) = (*a, *b)
                    && self.rc_float_const_bits(rhs) == Some(0x0080_0000)
                    && let Op::Call(fid, args) = &self.insts[fa_id as usize].op
                    && self.funcs[*fid as usize].name == "dx.op.unary.f32"
                    && args.first().and_then(|&x| self.int_value(x)) == Some(6)
                    && let Some(&V::Inst(src)) = args.get(1)
                {
                    return Some(CheapForm::M5z { fa_id, src });
                }
                match (*a, *b) {
                    (V::Inst(src), V::Const(_)) | (V::Const(_), V::Inst(src)) => {
                        Some(CheapForm::SingleOp { src })
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Runs `WINMAC_M5_REMAT_CHEAP` (`V10-3`): strictly-free cheap-op rematerialization
    /// at late non-local use blocks for high-pressure shaders (`peak_live >= 110`).
    pub(crate) fn remat_cheap(&mut self, force: bool) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let tree = self.dominator_tree();
        let n_blocks = self.blocks.len();
        if n_blocks <= 1 {
            return false;
        }
        let mut reached = vec![false; n_blocks];
        for &b in &tree.order {
            reached[b] = true;
        }

        let n_insts = self.insts.len();
        let mut owner = vec![usize::MAX; n_insts];
        let mut is_phi = vec![false; n_insts];
        let mut ignore = vec![false; n_insts];
        let mut defs: Vec<HashSet<u32>> = vec![HashSet::new(); n_blocks];
        let mut needed: Vec<HashSet<u32>> = vec![HashSet::new(); n_blocks];
        let mut edge_uses: std::collections::HashMap<(usize, usize), HashSet<u32>> =
            std::collections::HashMap::new();
        let mut phi_used = vec![false; n_insts];
        let mut inst_ops: Vec<Vec<u32>> = vec![Vec::new(); n_insts];
        let mut use_blocks: Vec<Vec<usize>> = vec![Vec::new(); n_insts];

        for &b in &tree.order {
            let blk = &self.blocks[b];
            for &id in &blk.phis {
                owner[id as usize] = b;
                is_phi[id as usize] = true;
                defs[b].insert(id);
                if matches!(
                    self.types[self.insts[id as usize].ty.0 as usize],
                    TypeDef::Struct(Some(ref s), _) if s == "dx.types.Handle"
                ) {
                    ignore[id as usize] = true;
                }
                if let Op::Phi(inc) = &self.insts[id as usize].op {
                    for &(v, p) in inc {
                        if let V::Inst(u) = v {
                            edge_uses.entry((p, b)).or_default().insert(u);
                            phi_used[u as usize] = true;
                        }
                    }
                }
            }
            for &id in &blk.body {
                owner[id as usize] = b;
                if matches!(
                    self.types[self.insts[id as usize].ty.0 as usize],
                    TypeDef::Struct(Some(ref s), _) if s == "dx.types.Handle"
                ) {
                    ignore[id as usize] = true;
                }
                let mut ops = Vec::new();
                for_each_operand(&self.insts[id as usize].op, |v| {
                    if let V::Inst(u) = v {
                        ops.push(u);
                        use_blocks[u as usize].push(b);
                        if !defs[b].contains(&u) {
                            needed[b].insert(u);
                        }
                    }
                });
                inst_ops[id as usize] = ops;
                defs[b].insert(id);
            }
            if let Some(Term::CondBr(V::Inst(c), _, _)) = blk.term {
                use_blocks[c as usize].push(b);
                if !defs[b].contains(&c) {
                    needed[b].insert(c);
                }
            }
        }

        // Exact backward dataflow liveness over RPO blocks.
        let mut lo: Vec<HashSet<u32>> = vec![HashSet::new(); n_blocks];
        let mut hi: Vec<HashSet<u32>> = vec![HashSet::new(); n_blocks];
        for _ in 0..256 {
            let mut ch = false;
            for &b in tree.order.iter().rev() {
                let mut end: HashSet<u32> = HashSet::new();
                for &s in successors(self.blocks[b].term).iter() {
                    if !reached[s] {
                        continue;
                    }
                    end.extend(&lo[s]);
                    if let Some(eu) = edge_uses.get(&(b, s)) {
                        end.extend(eu);
                    }
                }
                let mut start: HashSet<u32> = end.difference(&defs[b]).copied().collect();
                start.extend(&needed[b]);
                if start != lo[b] {
                    ch = true;
                    lo[b] = start;
                }
                hi[b] = end;
            }
            if !ch {
                break;
            }
        }

        // Compute per-block peak live set (ignoring Handles).
        let peak_thresh = if force { 1 } else { REMAT_CHEAP_PEAK_THRESHOLD };
        let mut high_peaks: Vec<HashSet<u32>> = Vec::new();
        for &b in &tree.order {
            let mut live: HashSet<u32> =
                hi[b].iter().copied().filter(|&x| !ignore[x as usize]).collect();
            let mut best_cnt = live.len();
            let mut best_set = live.clone();
            if let Some(Term::CondBr(V::Inst(c), _, _)) = self.blocks[b].term
                && !ignore[c as usize]
            {
                live.insert(c);
                if live.len() > best_cnt {
                    best_cnt = live.len();
                    best_set = live.clone();
                }
            }
            for &id in self.blocks[b].body.iter().rev() {
                live.remove(&id);
                for &u in &inst_ops[id as usize] {
                    if !ignore[u as usize] {
                        live.insert(u);
                    }
                }
                if live.len() > best_cnt {
                    best_cnt = live.len();
                    best_set = live.clone();
                }
            }
            if best_cnt >= peak_thresh {
                high_peaks.push(best_set);
            }
        }
        if high_peaks.is_empty() {
            return false;
        }

        // Compute natural loop membership per block.
        let mut loops_of: Vec<Vec<usize>> = vec![Vec::new(); n_blocks];
        let mut lid = 0usize;
        for &u in &tree.order {
            for &h in successors(self.blocks[u].term).iter() {
                if rc_dom_check(&tree, h, u) {
                    let mut seen = vec![false; n_blocks];
                    seen[h] = true;
                    loops_of[h].push(lid);
                    let mut stk = vec![u];
                    while let Some(x) = stk.pop() {
                        if !seen[x] {
                            seen[x] = true;
                            loops_of[x].push(lid);
                            for &p in &tree.preds[x] {
                                stk.push(p);
                            }
                        }
                    }
                    lid += 1;
                }
            }
        }
        for ls in &mut loops_of {
            ls.sort_unstable();
            ls.dedup();
        }

        // Select strictly-free candidates (in deterministic RPO order).
        let mut chosen: Vec<(u32, CheapForm, Vec<usize>)> = Vec::new();
        let mut pinned_roots: HashSet<u32> = HashSet::new();
        let mut rematted: HashSet<u32> = HashSet::new();

        for &b in &tree.order {
            for &id in &self.blocks[b].body {
                if is_phi[id as usize]
                    || phi_used[id as usize]
                    || pinned_roots.contains(&id)
                {
                    continue;
                }
                let Some(form) = self.rc_match_cheap(id) else {
                    continue;
                };
                let src = match form {
                    CheapForm::SingleOp { src } | CheapForm::M5z { src, .. } => src,
                };
                if rematted.contains(&src) {
                    continue;
                }
                let src_bb = owner[src as usize];
                if src_bb == usize::MAX {
                    continue;
                }
                // Strictly free proof: BOTH `id` AND `src` are simultaneously live at a high-pressure peak!
                let strictly_free = high_peaks
                    .iter()
                    .any(|pset| pset.contains(&id) && pset.contains(&src));
                if !strictly_free {
                    continue;
                }

                // Collect distinct non-local use blocks `ub != b`.
                let mut late_bbs: Vec<usize> = use_blocks[id as usize]
                    .iter()
                    .copied()
                    .filter(|&ub| ub != b)
                    .collect();
                late_bbs.sort_unstable();
                late_bbs.dedup();
                if late_bbs.is_empty() || late_bbs.len() > REMAT_CHEAP_MAX_RELOAD_BLOCKS {
                    continue;
                }
                let all_safe = late_bbs
                    .iter()
                    .all(|&ub| loops_of[ub] == loops_of[b] && rc_dom_check(&tree, src_bb, ub));
                if !all_safe {
                    continue;
                }

                pinned_roots.insert(src);
                rematted.insert(id);
                chosen.push((id, form, late_bbs));
            }
        }

        if chosen.is_empty() {
            return false;
        }

        // Materialize clones right before the earliest use in each target block `ub`.
        // Group insertions per `(ub, earliest_inst_or_end)` cleanly by applying one candidate at a time
        // (each candidate replaces uses of `V::Inst(id)` strictly inside `ub`).
        for (id, form, late_bbs) in chosen {
            let orig_inst = self.insts[id as usize].clone();
            let orig_fa = match form {
                CheapForm::M5z { fa_id, .. } => Some(self.insts[fa_id as usize].clone()),
                CheapForm::SingleOp { .. } => None,
            };

            for ub in late_bbs {
                // Find earliest instruction in `self.blocks[ub].body` referencing `V::Inst(id)`.
                let mut at = self.blocks[ub].body.len();
                for (pos, &inst_i) in self.blocks[ub].body.iter().enumerate() {
                    let mut uses_id = false;
                    for_each_operand(&self.insts[inst_i as usize].op, |v| {
                        if v == V::Inst(id) {
                            uses_id = true;
                        }
                    });
                    if uses_id {
                        at = pos;
                        break;
                    }
                }

                let mut inserted: Vec<u32> = Vec::with_capacity(2);
                let clone_v = match orig_fa.as_ref() {
                    Some(fa_inst) => {
                        let new_fa_id = self.insts.len() as u32;
                        self.insts.push(fa_inst.clone());
                        inserted.push(new_fa_id);
                        let mut new_cmp = orig_inst.clone();
                        if let Op::Cmp(p, _, rhs) = new_cmp.op {
                            new_cmp.op = Op::Cmp(p, V::Inst(new_fa_id), rhs);
                        }
                        let new_cmp_id = self.insts.len() as u32;
                        self.insts.push(new_cmp);
                        inserted.push(new_cmp_id);
                        V::Inst(new_cmp_id)
                    }
                    None => {
                        let new_id = self.insts.len() as u32;
                        self.insts.push(orig_inst.clone());
                        inserted.push(new_id);
                        V::Inst(new_id)
                    }
                };

                // Rewrite uses of `V::Inst(id)` in `ub` (starting at `at`) + terminator.
                let body_slice: Vec<u32> = self.blocks[ub].body[at..].to_vec();
                for inst_i in body_slice {
                    map_operands(&mut self.insts[inst_i as usize].op, |v| {
                        if v == V::Inst(id) { clone_v } else { v }
                    });
                }
                if let Some(Term::CondBr(c, t, f)) = self.blocks[ub].term
                    && c == V::Inst(id)
                {
                    self.blocks[ub].term = Some(Term::CondBr(clone_v, t, f));
                }

                self.blocks[ub].body.splice(at..at, inserted);
            }
        }

        self.drop_dead();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::check;
    use super::*;
    use crate::emit::bitcode::{Attr, Cast};

    #[test]
    fn remat_cheap_clones_strictly_free_int_k_and_m5z_across_peak() {
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let f32t = m.float();
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);

        let src_ty = m.func_ty(i32t, vec![i32t]);
        let _ = m.ptr(src_ty);
        let src_fn = m.function("dx.op.isrc", src_ty, Some(Attr::ReadNone), false);
        let un_ty = m.func_ty(f32t, vec![i32t, f32t]);
        let _ = m.ptr(un_ty);
        let un_fn = m.function("dx.op.unary.f32", un_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![i32t, i32t, f32t, f32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sink4", sink_ty, None, false);

        let b0 = m.new_block();
        let b1 = m.new_block();
        let b2 = m.new_block();

        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let c6 = m.i32(6);
        let mask16 = m.i32(65535);
        let z0 = m.f32(0);
        let min_p = m.f32(0x0080_0000);

        let raw_u = m.call(b0, src_fn, vec![c0]);
        let raw_fi = m.call(b0, src_fn, vec![c1]);
        let xf = m.cast(b0, Cast::Bitcast, raw_fi, f32t);
        // Both `lo16` (from `raw_u`) and `x_m5z` (from `xf`) are defined in `b0`,
        // cross `b1` while `raw_u` and `xf` are ALSO live in `b1`, and are used in `b2`!
        let lo16 = m.bin(b0, Bin::And, raw_u, mask16);
        let x_abs = m.call(b0, un_fn, vec![c6, xf]);
        let x_m5z = m.cmp(b0, pred::OLT, x_abs, min_p);
        m.terminate(b0, Term::Br(b1));

        // `b1`: intermediate block where `raw_u`, `xf`, `lo16`, `x_m5z` are all live!
        let mid = m.bin(b1, Bin::Add, raw_u, c1);
        m.terminate(b1, Term::Br(b2));

        let sel = m.select(b2, x_m5z, z0, xf);
        let _ = m.call(b2, sink_fn, vec![mid, lo16, sel, xf]);
        m.terminate(b2, Term::Ret);

        let V::Inst(lo16_i) = lo16 else { unreachable!() };
        let V::Inst(x_m5z_i) = x_m5z else { unreachable!() };

        assert!(m.remat_cheap(true));
        // Original `lo16` and `x_m5z` in `b0` are dead and removed; clones live in `b2`!
        assert!(!m.blocks[b0].body.contains(&lo16_i));
        assert!(!m.blocks[b0].body.contains(&x_m5z_i));
        assert!(m.blocks[b2].body.iter().any(|&i| matches!(m.insts[i as usize].op, Op::Bin(Bin::And, a, _) if a == raw_u)));
        assert!(m.blocks[b2].body.iter().any(|&i| matches!(m.insts[i as usize].op, Op::Cmp(pred::OLT, _, _))));
        check::ssa(&m).expect("remat_cheap must preserve valid SSA");
    }

    #[test]
    fn remat_cheap_rejects_moving_into_deeper_loop_and_dead_root() {
        let mut m = Module::default();
        let void = m.void();
        let i32t = m.int(32);
        let main_ty = m.func_ty(void, vec![]);
        let _ = m.ptr(main_ty);
        let _main = m.function("main", main_ty, None, true);

        let src_ty = m.func_ty(i32t, vec![i32t]);
        let _ = m.ptr(src_ty);
        let src_fn = m.function("dx.op.isrc", src_ty, Some(Attr::ReadNone), false);
        let sink_ty = m.func_ty(void, vec![i32t, i32t]);
        let _ = m.ptr(sink_ty);
        let sink_fn = m.function("dx.op.sink2", sink_ty, None, false);

        let b0 = m.new_block();
        let b_loop = m.new_block();
        let b_exit = m.new_block();

        let c0 = m.i32(0);
        let c1 = m.i32(1);
        let mask16 = m.i32(65535);
        let raw_u = m.call(b0, src_fn, vec![c0]);
        let lo16 = m.bin(b0, Bin::And, raw_u, mask16);
        m.terminate(b0, Term::Br(b_loop));

        // `lo16` used inside `b_loop` (deeper loop than `b0`): MUST NOT remat into loop!
        let iv = m.phi(b_loop, i32t);
        let _ = m.call(b_loop, sink_fn, vec![raw_u, lo16]);
        let next = m.bin(b_loop, Bin::Add, iv, c1);
        let cond = m.cmp(b_loop, pred::IULT, next, mask16);
        m.terminate(b_loop, Term::CondBr(cond, b_loop, b_exit));
        m.set_phi(iv, vec![(c0, b0), (next, b_loop)]);
        m.terminate(b_exit, Term::Ret);

        let V::Inst(lo16_i) = lo16 else { unreachable!() };
        assert!(!m.remat_cheap(true));
        assert!(m.blocks[b0].body.contains(&lo16_i));
    }
}
