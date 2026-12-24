//! Mac (`WINMAC_M5_MATERIAL_BALLOT=1`, `emit::Options::m5_material_ballot`):
//! Proof-carrying Wave64 `@lockstep` 26-step material-ladder collapse for `[8, 8, 1]`
//! compute shaders (those that sort screen tiles by material).
//!
//! Each matched 27-predecessor join represents a 26-stage serial material classification
//! ladder communicating through the reserved `@lockstep` `[2 x i32]` exchange scratchpad
//! (25 extra `waveActiveBallot` + 50 extra `barrier(80, 9)` + 434 `and i1` per ladder).
//!
//! Before mutating a single instruction, this pass:
//! 1. Verifies the `@lockstep` scratchpad obeys strict `Store(put) -> barrier -> Load(lo)
//!    -> Load(hi) -> barrier` discipline with zero cross-block state or aliasing/metadata escapes.
//! 2. Verifies the 5-bit masked material ID (`& 31`) and outer/inner lane guards dominate `entry`.
//! 3. Symbolically executes all 27 steps over BOTH inactive poison combinations and ALL 32
//!    material IDs (`0..=31`), proving monotonicity, early-exit constancy, and exact per-ID
//!    output values for every join phi (`1`-phi and `2`-phi joins alike).
//! 4. Proves zero values or metadata escape from the collapsed stages.
//!
//! Only after every check succeeds does it replace the 25 interior ballot/barrier stages with
//! a deduplicated 5-bit `select` mux tree in the first non-empty block (leaving the entry
//! ballot intact). Across the 4 ladders of one such shader this removes 100 wave ballots,
//! 200 threadgroup barriers, and 1,736 `and i1` instructions with 0-ULP bit-identity.

use std::collections::HashMap;

use super::super::{Attr, Bin, Cast, MdDef, Module, Op, Term, TypeDef, V, for_each_operand, pred};
use super::Tree;

type R<T> = Result<T, &'static str>;

fn check(ok: bool, why: &'static str) -> R<()> {
    if ok { Ok(()) } else { Err(why) }
}

fn op(m: &Module, v: V) -> R<&Op> {
    let V::Inst(i) = v else {
        return Err("b2_instruction");
    };
    Ok(&m.insts[i as usize].op)
}

fn width(m: &Module, v: V, n: u32) -> bool {
    m.types[m.type_of(v).0 as usize] == TypeDef::Int(n)
}

fn k(m: &Module, v: V, n: u64) -> bool {
    m.int_k(v) == Some((32, n))
}

fn call<'m>(m: &'m Module, v: V, name: &str, code: u64) -> R<&'m [V]> {
    let Op::Call(f, args) = op(m, v)? else {
        return Err("b2_call");
    };
    let fun = &m.funcs[*f as usize];
    check(
        !fun.body && fun.name == name && args.first().is_some_and(|&a| k(m, a, code)),
        "b2_builtin",
    )?;
    Ok(&args[1..])
}

fn fence(m: &Module, v: V) -> bool {
    matches!(op(m, v), Ok(Op::Call(f, _)) if m.funcs[*f as usize].attr == Some(Attr::NoDuplicate))
        && matches!(call(m, v, "dx.op.barrier", 80), Ok([mode]) if k(m, *mode, 9))
}

fn select(m: &Module, v: V) -> R<(V, V, V)> {
    let &Op::Select(g, a, b) = op(m, v)? else {
        return Err("b2_select");
    };
    Ok((g, a, b))
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Scratch {
    put: V,
    lo: V,
    hi: V,
}

struct Vote {
    arg: V,
    scratch: Scratch,
}

/// Match the exact 9-instruction `@lockstep` two-half ballot exchange terminating a stage:
/// `waveActiveBallot` -> `extractvalue 0` -> `store put` -> `barrier(80,9)` ->
/// `load lo` -> `load hi` -> `or` -> `barrier(80,9)` -> `icmp eq 0`.
fn split(m: &Module, body: &[u32], cond: V) -> R<(usize, Vote)> {
    let at = body.len().checked_sub(9).ok_or("b2_short")?;
    let v = |p: usize| V::Inst(body[at + p]);
    let &[arg] = call(m, v(0), "dx.op.waveActiveBallot", 116)? else {
        return Err("b2_ballot");
    };
    check(
        width(m, arg, 1)
            && matches!(op(m, v(0))?, Op::Call(f, _) if m.funcs[*f as usize].attr == Some(Attr::NoUnwind)),
        "b2_wave_type",
    )?;
    check(
        matches!(op(m, v(1))?, Op::Extract(src, 0) if *src == v(0)) && width(m, v(1), 32),
        "b2_extract",
    )?;
    let &Op::Store(put, data) = op(m, v(2))? else {
        return Err("b2_store");
    };
    check(data == v(1) && fence(m, v(3)), "b2_first_fence")?;
    let &Op::Load(lo) = op(m, v(4))? else {
        return Err("b2_load_lo");
    };
    let &Op::Load(hi) = op(m, v(5))? else {
        return Err("b2_load_hi");
    };
    check(
        matches!(op(m, v(6))?, Op::Bin(Bin::Or, a, b) if (*a == v(4) && *b == v(5)) || (*a == v(5) && *b == v(4)))
            && width(m, v(6), 32),
        "b2_or",
    )?;
    check(fence(m, v(7)), "b2_second_fence")?;
    check(
        v(8) == cond
            && matches!(op(m, v(8))?, Op::Cmp(pred::EQ, a, b) if (*a == v(6) && k(m, *b, 0)) || (k(m, *a, 0) && *b == v(6))),
        "b2_empty_cmp",
    )?;
    Ok((at, Vote { arg, scratch: Scratch { put, lo, hi } }))
}

/// Prove that the `@lockstep` scratchpad `[2 x i32]` global obeys strict single-block
/// `Store(put) -> barrier -> Load(lo) -> Load(hi) -> barrier` discipline everywhere in the
/// module with no aliasing pointer uses or metadata escapes.
fn lockstep_array(m: &Module, v: V) -> R<(V, V)> {
    let Op::Gep(a, g, ix) = op(m, v)? else {
        return Err("b2_pointer");
    };
    let &[z, i] = ix.as_slice() else {
        return Err("b2_indices");
    };
    let V::Global(j) = *g else {
        return Err("b2_global");
    };
    let gl = &m.globals[j as usize];
    check(
        gl.name == "lockstep" && gl.space == 3 && gl.init.is_none() && gl.ty == *a && k(m, z, 0),
        "b2_array",
    )?;
    check(
        matches!(m.types[a.0 as usize], TypeDef::Array(2, ty) if m.types[ty.0 as usize] == TypeDef::Int(32)),
        "b2_size",
    )?;
    Ok((*g, i))
}

fn verify_reserved(m: &Module, t: &Tree, s: Scratch) -> R<()> {
    let (base, slot) = lockstep_array(m, s.put)?;
    let (g0, lo) = lockstep_array(m, s.lo)?;
    let (g1, hi) = lockstep_array(m, s.hi)?;
    check(base == g0 && base == g1 && k(m, lo, 0) && k(m, hi, 1), "b2_offsets")?;
    let (ok, raw, z) = select(m, slot)?;
    check(
        k(m, z, 0) && matches!(op(m, ok)?, Op::Cmp(pred::IULT, a, b) if *a == raw && k(m, *b, 2)),
        "b2_clamp",
    )?;
    let &Op::Bin(Bin::LShr, lane, shift) = op(m, raw)? else {
        return Err("b2_slot");
    };
    let &Op::Bin(Bin::Add, origin, within) = op(m, lane)? else {
        return Err("b2_lane_id");
    };
    let &Op::Bin(Bin::And, first, mask) = op(m, origin)? else {
        return Err("b2_origin");
    };
    let &[tid] = call(m, first, "dx.op.waveReadLaneFirst.i32", 118)? else {
        return Err("b2_first");
    };
    check(
        k(m, shift, 5)
            && k(m, mask, 0xffff_ffe0)
            && call(m, within, "dx.op.waveGetLaneIndex", 111)?.is_empty()
            && call(m, tid, "dx.op.flattenedThreadIdInGroup.i32", 96)?.is_empty(),
        "b2_layout",
    )?;

    let protected = |x: V| x == base || x == s.put || x == s.lo || x == s.hi;
    for &b in &t.order {
        for &phi in &m.blocks[b].phis {
            let mut bad = false;
            for_each_operand(&m.insts[phi as usize].op, |x| bad |= protected(x));
            check(!bad, "b2_scratch_phi")?;
        }
        let mut state: u8 = 0;
        for &i in &m.blocks[b].body {
            let v = V::Inst(i);
            let item = &m.insts[i as usize].op;
            let mut touches = false;
            for_each_operand(item, |x| touches |= protected(x));
            if touches {
                match item {
                    Op::Gep(_, gb, _) if *gb == base && [s.put, s.lo, s.hi].contains(&v) => {}
                    Op::Store(p, x) if *p == s.put && !protected(*x) && state == 0 => {
                        state = 1;
                    }
                    Op::Load(p) if *p == s.lo && state == 2 => {
                        state = 3;
                    }
                    Op::Load(p) if *p == s.hi && state == 3 => {
                        state = 4;
                    }
                    _ => return Err("b2_alias_or_old_read"),
                }
            }
            if let Op::Call(f, _) = item
                && m.funcs[*f as usize].name == "dx.op.barrier"
            {
                check(fence(m, v), "b2_other_barrier")?;
                state = match state {
                    0 => 0,
                    1 => 2,
                    3 | 4 => 0,
                    _ => return Err("b2_exchange_order"),
                };
            }
        }
        check(state == 0, "b2_cross_block_scratch")?;
    }
    check(
        !m.mds.iter().any(|a| matches!(a, MdDef::Value(_, x) if protected(*x))),
        "b2_pointer_metadata",
    )
}

#[derive(Clone, Copy)]
struct Input {
    x: V,
    outer: V,
    inner: V,
    gate: V,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SavedKind {
    /// Constant `0` on the early exit edge (inactive lanes also yield `0`).
    ZeroConst,
    /// `select(gate, 0, stale)` — yields `0` on active lanes and `Saved(p)` on inactive lanes.
    GateZeroSelect,
    /// `select(gate, fptoui(_), 0)` (or any entry-dominating `i32` value kept symbolic).
    Opaque,
}

fn check_saved_kind(m: &Module, prefix: &[u32], gate: V, sv: V) -> R<SavedKind> {
    if k(m, sv, 0) {
        return Ok(SavedKind::ZeroConst);
    }
    check(width(m, sv, 32), "b2_saved_width")?;
    if let Ok((g2, z2, _)) = select(m, sv)
        && g2 == gate
        && k(m, z2, 0)
        && matches!(sv, V::Inst(i) if prefix.contains(&i))
    {
        return Ok(SavedKind::GateZeroSelect);
    }
    if let Ok((g2, raw, z2)) = select(m, sv)
        && g2 == gate
        && k(m, z2, 0)
        && matches!(op(m, raw), Ok(Op::Cast(Cast::FpToUi, _)))
        && matches!(sv, V::Inst(i) if prefix.contains(&i))
    {
        return Ok(SavedKind::Opaque);
    }
    Err("b2_saved_kind")
}

fn inputs(m: &Module, prefix: &[u32], first: V, saved_vals: &[V]) -> R<(Input, Vec<SavedKind>)> {
    let n = prefix.len().checked_sub(3).ok_or("b2_prefix")?;
    let (outer, f, mid) = select(m, first)?;
    let (inner, h, c) = select(m, mid)?;
    check(
        prefix[n..].iter().copied().map(V::Inst).eq([c, mid, first])
            && m.int_k(f) == Some((1, 0))
            && m.int_k(h) == Some((1, 0))
            && outer != inner,
        "b2_entry_masks",
    )?;
    let &Op::Cmp(pred::NE, z, x) = op(m, c)? else {
        return Err("b2_zero_test");
    };
    let (gate, masked, _) = select(m, x)?;
    let (a, b, neg) = select(m, gate)?;
    check(
        k(m, z, 0)
            && a == outer
            && b == f
            && matches!(op(m, neg)?, Op::Bin(Bin::Xor, u, v) if *u == inner && m.int_k(*v) == Some((1, 1))),
        "b2_gate",
    )?;
    let &Op::Bin(Bin::And, lim, raw_src) = op(m, masked)? else {
        return Err("b2_width");
    };
    let raw_ok = matches!(op(m, raw_src), Ok(Op::Cast(Cast::FpToUi, _)))
        || (matches!(select(m, raw_src), Ok((g2, r2, z2)) if g2 == gate && k(m, z2, 0) && matches!(op(m, r2), Ok(Op::Cast(Cast::FpToUi, _)))));
    check(
        k(m, lim, 31)
            && raw_ok
            && [x, masked, raw_src]
                .iter()
                .all(|v| width(m, *v, 32) && matches!(v, V::Inst(i) if prefix[..n].contains(i))),
        "b2_index",
    )?;
    check([gate, outer, inner].iter().all(|&v| width(m, v, 1)), "b2_guard_type")?;
    let mut kinds = Vec::with_capacity(saved_vals.len());
    for &sv in saved_vals {
        kinds.push(check_saved_kind(m, &prefix[..n], gate, sv)?);
    }
    Ok((Input { x, outer, inner, gate }, kinds))
}

struct Step {
    pure: Vec<u32>,
    arg: Option<V>,
    exits: Vec<V>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Value {
    Bit(bool),
    Word(u32),
    Saved(usize),
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutVal {
    Word(u32),
    Saved(usize),
}

fn value(m: &Module, known: &HashMap<V, Value>, v: V) -> R<Value> {
    if let Some(&val) = known.get(&v) {
        return Ok(val);
    }
    match m.int_k(v) {
        Some((1, x)) => Ok(Value::Bit(x != 0)),
        Some((32, x)) => Ok(Value::Word(x as u32)),
        _ => Err("b2_unknown_operand"),
    }
}

fn execute(
    m: &Module,
    steps: &[Step],
    u: Input,
    saved_vals: &[V],
    saved_kinds: &[SavedKind],
    index: Option<u32>,
    outer: Value,
    inner: Value,
) -> R<Vec<Value>> {
    use Value::*;
    let mut vals: HashMap<V, Value> = HashMap::with_capacity(600);
    vals.insert(u.outer, outer);
    vals.insert(u.inner, inner);
    for (p, (&sv, &kind)) in saved_vals.iter().zip(saved_kinds).enumerate() {
        if matches!(sv, V::Inst(_)) {
            let init = match kind {
                SavedKind::GateZeroSelect if index.is_some() => Word(0),
                _ => Saved(p),
            };
            vals.insert(sv, init);
        }
    }
    let mut empty: Option<Vec<Value>> = None;
    for stage in steps {
        for &i in &stage.pure {
            let d = V::Inst(i);
            let get = |v| value(m, &vals, v);
            let answer = match m.insts[i as usize].op {
                Op::Cmp(p, l, r) if (p == pred::NE || p == pred::EQ) && r == u.x => {
                    let Some((32, code)) = m.int_k(l) else {
                        return Err("b2_case");
                    };
                    if let Some(n) = index {
                        Bit((n == code as u32) == (p == pred::EQ))
                    } else {
                        Unknown
                    }
                }
                Op::Bin(Bin::And, l, r) if width(m, d, 1) => match (get(l)?, get(r)?) {
                    (Bit(a), Bit(b)) => Bit(a && b),
                    (Unknown, _) | (_, Unknown) => Unknown,
                    _ => return Err("b2_and_type"),
                },
                Op::Select(g, y, n) if width(m, d, 1) || width(m, d, 32) => {
                    let (yes, no) = (get(y)?, get(n)?);
                    match get(g)? {
                        Bit(true) => yes,
                        Bit(false) => no,
                        Unknown => Unknown,
                        _ => return Err("b2_condition"),
                    }
                }
                _ => return Err("b2_non_pure"),
            };
            check(vals.insert(d, answer).is_none(), "b2_duplicate")?;
        }
        let mut here = Vec::with_capacity(stage.exits.len());
        for &ev in &stage.exits {
            here.push(value(m, &vals, ev)?);
        }
        if let Some(ref known) = empty {
            check(known == &here, "b2_early_output")?;
        }
        match stage.arg {
            Some(p) => match value(m, &vals, p)? {
                Bit(false) => {
                    empty = Some(here);
                }
                Bit(true) => check(empty.is_none(), "b2_nonmonotone")?,
                _ => return Err("b2_indefinite_vote"),
            },
            None => return Ok(here),
        }
    }
    Err("b2_no_terminal")
}

fn build_tables(
    m: &Module,
    u: Input,
    saved_vals: &[V],
    saved_kinds: &[SavedKind],
    steps: &[Step],
) -> R<Vec<[OutVal; 32]>> {
    use Value::*;
    check(
        steps.len() == 27 && steps[..26].iter().all(|a| a.arg.is_some()) && steps[26].arg.is_none(),
        "b2_size_steps",
    )?;
    // Verify both inactive guard combinations preserve every phi's saved value regardless of stale ID.
    let expected_inactive: Vec<Value> = saved_kinds
        .iter()
        .enumerate()
        .map(|(p, &kind)| match kind {
            SavedKind::ZeroConst => Word(0),
            SavedKind::GateZeroSelect | SavedKind::Opaque => Saved(p),
        })
        .collect();
    for (a, b) in [(Bit(true), Unknown), (Bit(false), Bit(true))] {
        let got = execute(m, steps, u, saved_vals, saved_kinds, None, a, b)?;
        check(got == expected_inactive, "b2_inactive")?;
    }
    let mut tables = vec![[OutVal::Word(0); 32]; saved_vals.len()];
    for id in 0..32usize {
        let res = execute(
            m,
            steps,
            u,
            saved_vals,
            saved_kinds,
            Some(id as u32),
            Bit(false),
            Bit(false),
        )?;
        for (p, &val) in res.iter().enumerate() {
            tables[p][id] = match val {
                Word(w) => OutVal::Word(w),
                Saved(sp) if sp == p => OutVal::Saved(p),
                _ => return Err("b2_symbol"),
            };
        }
    }
    Ok(tables)
}

struct Rewrite {
    cont: usize,
    join: usize,
    phis: Vec<V>,
    saved_vals: Vec<V>,
    early: usize,
    remove: Vec<bool>,
    input: Input,
    tables: Vec<[OutVal; 32]>,
    scratch: Scratch,
}

fn incoming(m: &Module, phi: V, p: usize) -> R<V> {
    let Op::Phi(xs) = op(m, phi)? else {
        return Err("b2_phi");
    };
    let mut vals = xs.iter().filter(|z| z.1 == p);
    let val = vals.next().ok_or("b2_phi_missing")?.0;
    check(xs.len() == 27 && vals.next().is_none(), "b2_phi_pred")?;
    Ok(val)
}

fn early(m: &Module, t: &Tree, join: usize, mut prev: usize, mut b: usize, seen: &mut [bool]) -> R<usize> {
    for _ in 0..32 {
        if b == join {
            return Ok(prev);
        }
        let node = &m.blocks[b];
        check(
            b != 0 && !seen[b] && t.preds[b] == [prev] && node.phis.is_empty() && node.body.is_empty(),
            "b2_early_path",
        )?;
        seen[b] = true;
        let Some(Term::Br(to)) = node.term else {
            return Err("b2_exit_edge");
        };
        prev = b;
        b = to;
    }
    Err("b2_exit_depth")
}

fn prove_join(m: &Module, t: &Tree, join: usize) -> R<Rewrite> {
    let entry = t.children.iter().position(|v| v.contains(&join)).ok_or("b2_idom")?;
    let phis: Vec<V> = m.blocks[join].phis.iter().copied().map(V::Inst).collect();
    check((1..=2).contains(&phis.len()), "b2_phi_count")?;
    for &phi in &phis {
        check(width(m, phi, 32), "b2_phi_width")?;
    }
    let head = &m.blocks[entry];
    let Some(Term::CondBr(c, exit, cont)) = head.term else {
        return Err("b2_entry");
    };
    let (end, first) = split(m, &head.body, c)?;
    let mut kept = vec![false; m.blocks.len()];
    let early_pred = early(m, t, join, entry, exit, &mut kept)?;
    let mut saved_vals = Vec::with_capacity(phis.len());
    for &phi in &phis {
        saved_vals.push(incoming(m, phi, early_pred)?);
    }
    let (input, saved_kinds) = inputs(m, &head.body[..end], first.arg, &saved_vals)?;
    let mut steps = vec![Step {
        pure: head.body[end - 3..end].to_vec(),
        arg: Some(first.arg),
        exits: saved_vals.clone(),
    }];
    let mut remove = vec![false; m.blocks.len()];
    let mut before = entry;
    let mut next = cont;
    let mut used = vec![early_pred];
    let mut pending = Vec::new();
    for _ in 0..256 {
        let b = next;
        check(
            b != 0
                && b != join
                && b != entry
                && !kept[b]
                && !remove[b]
                && t.preds[b] == [before]
                && m.blocks[b].phis.is_empty(),
            "b2_unique_path",
        )?;
        remove[b] = true;
        let body = &m.blocks[b].body;
        match m.blocks[b].term {
            Some(Term::CondBr(cond, empty_b, more_b)) => {
                let (at, vote) = split(m, body, cond)?;
                check(vote.scratch == first.scratch, "b2_other_scratch")?;
                let pred_b = early(m, t, join, b, empty_b, &mut remove)?;
                let mut exits = Vec::with_capacity(phis.len());
                for &phi in &phis {
                    exits.push(incoming(m, phi, pred_b)?);
                }
                pending.extend_from_slice(&body[..at]);
                steps.push(Step {
                    pure: std::mem::take(&mut pending),
                    arg: Some(vote.arg),
                    exits,
                });
                used.push(pred_b);
                before = b;
                next = more_b;
            }
            Some(Term::Br(to)) => {
                pending.extend_from_slice(body);
                if to == join {
                    let mut exits = Vec::with_capacity(phis.len());
                    for &phi in &phis {
                        exits.push(incoming(m, phi, b)?);
                    }
                    steps.push(Step {
                        pure: std::mem::take(&mut pending),
                        arg: None,
                        exits,
                    });
                    used.push(b);
                    break;
                }
                before = b;
                next = to;
            }
            _ => return Err("b2_term"),
        }
    }
    check(used.len() == 27 && steps.len() == 27, "b2_stage_count")?;
    let mut preds_sorted = t.preds[join].clone();
    preds_sorted.sort_unstable();
    used.sort_unstable();
    check(preds_sorted == used, "b2_join_preds")?;

    // Verify no instruction defined inside the removed region escapes to outside blocks or metadata.
    let mut def_in_removed = vec![false; m.insts.len()];
    for (b, &yes) in remove.iter().enumerate() {
        if yes {
            for &i in &m.blocks[b].body {
                def_in_removed[i as usize] = true;
            }
        }
    }
    let inside = |v: V| matches!(v, V::Inst(i) if def_in_removed[i as usize]);
    for &b in &t.order {
        if remove[b] {
            continue;
        }
        if b != join {
            for &i in &m.blocks[b].phis {
                let mut escape = false;
                for_each_operand(&m.insts[i as usize].op, |x| escape |= inside(x));
                check(!escape, "b2_phi_escape")?;
            }
        }
        for &i in &m.blocks[b].body {
            let mut escape = false;
            for_each_operand(&m.insts[i as usize].op, |x| escape |= inside(x));
            check(!escape, "b2_value_escape")?;
        }
        if let Some(Term::CondBr(cv, _, _)) = m.blocks[b].term {
            check(!inside(cv), "b2_cond_escape")?;
        }
    }
    check(
        !m.mds.iter().any(|a| matches!(a, MdDef::Value(_, v) if inside(*v))),
        "b2_metadata_escape",
    )?;

    let tables = build_tables(m, input, &saved_vals, &saved_kinds, &steps)?;
    Ok(Rewrite {
        cont,
        join,
        phis,
        saved_vals,
        early: early_pred,
        remove,
        input,
        tables,
        scratch: first.scratch,
    })
}

fn install(m: &mut Module, d: Rewrite) {
    for (b, yes) in d.remove.into_iter().enumerate() {
        if yes {
            m.blocks[b].body.clear();
            m.blocks[b].phis.clear();
            m.blocks[b].term = Some(Term::Ret);
        }
    }
    let b = d.cont;
    let zero = m.i32(0);
    let safe = m.select(b, d.input.gate, d.input.x, zero);
    let mut bit_conds = [zero; 5];
    for bit in 0..5usize {
        let mask = m.i32(1u32 << bit);
        let part = m.bin(b, Bin::And, safe, mask);
        bit_conds[bit] = m.cmp(b, pred::NE, part, zero);
    }
    for (p, (&phi, &saved_v)) in d.phis.iter().zip(&d.saved_vals).enumerate() {
        let mut layer: Vec<V> = d.tables[p]
            .iter()
            .map(|&ov| match ov {
                OutVal::Word(w) => m.i32(w),
                OutVal::Saved(_) => saved_v,
            })
            .collect();
        for &on in &bit_conds {
            let mut next = Vec::with_capacity(layer.len() / 2);
            let mut pairs: HashMap<(V, V), V> = HashMap::new();
            for pair in layer.chunks_exact(2) {
                let v = if pair[0] == pair[1] {
                    pair[0]
                } else {
                    *pairs
                        .entry((pair[0], pair[1]))
                        .or_insert_with(|| m.select(b, on, pair[1], pair[0]))
                };
                next.push(v);
            }
            layer = next;
        }
        let word = if layer[0] == saved_v {
            saved_v
        } else {
            m.select(b, d.input.gate, layer[0], saved_v)
        };
        m.set_phi(phi, vec![(saved_v, d.early), (word, b)]);
    }
    m.terminate(b, Term::Br(d.join));
}

impl Module {
    /// Proof-carrying Wave64 `@lockstep` 26-step material-ladder collapse for `[8, 8, 1]`
    /// compute shaders (`WINMAC_M5_MATERIAL_BALLOT=1`). Returns `true` if at least one
    /// ladder was proven and collapsed.
    pub(crate) fn material_ballot_opt(&mut self, threads: Option<[u32; 3]>) -> bool {
        if threads != Some([8, 8, 1]) || self.blocks.is_empty() {
            return false;
        }
        let t = self.dominator_tree();
        let candidate_joins: Vec<usize> = t
            .order
            .iter()
            .copied()
            .filter(|&b| t.preds[b].len() == 27 && (1..=2).contains(&self.blocks[b].phis.len()))
            .collect();
        if candidate_joins.is_empty() {
            return false;
        }

        let mut verified_scratches: Vec<Scratch> = Vec::new();
        let mut claimed_blocks = vec![false; self.blocks.len()];
        let mut plan: Vec<Rewrite> = Vec::new();

        for join in candidate_joins {
            let Ok(rw) = prove_join(self, &t, join) else {
                continue;
            };
            if !verified_scratches.contains(&rw.scratch) {
                if verify_reserved(self, &t, rw.scratch).is_err() {
                    continue;
                }
                verified_scratches.push(rw.scratch);
            }
            // Ensure disjointness with any previously accepted ladder.
            if rw.remove.iter().enumerate().any(|(b, &yes)| yes && claimed_blocks[b])
                || claimed_blocks[rw.join]
                || claimed_blocks[rw.early]
            {
                continue;
            }
            for (b, &yes) in rw.remove.iter().enumerate() {
                if yes {
                    claimed_blocks[b] = true;
                }
            }
            claimed_blocks[rw.join] = true;
            plan.push(rw);
        }

        if plan.is_empty() {
            return false;
        }
        for rw in plan {
            install(self, rw);
        }
        self.drop_dead();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Value::*;

    fn tiny() -> (Module, Input, Vec<V>, Vec<SavedKind>, Vec<Step>) {
        let mut m = Module::default();
        let b = m.new_block();
        let zero = m.i32(0);
        let one = m.i32(1);
        let seven = m.i32(7);
        let no = m.bool(false);
        let outer = m.cmp(b, pred::EQ, zero, one);
        let inner = m.cmp(b, pred::EQ, one, zero);
        let gate = m.cmp(b, pred::NE, one, zero);
        let x = m.bin(b, Bin::Add, one, zero);
        let saved = m.select(b, gate, zero, seven);
        let u = Input { x, outer, inner, gate };
        let start = m.blocks[b].body.len();
        let c = m.cmp(b, pred::NE, zero, x);
        let q = m.select(b, inner, no, c);
        let arg = m.select(b, outer, no, q);
        let next = m.blocks[b].body.len();
        let y = m.select(b, arg, seven, saved);
        let ops = &m.blocks[b].body;
        let steps = vec![
            Step { pure: ops[start..next].to_vec(), arg: Some(arg), exits: vec![saved] },
            Step { pure: ops[next..].to_vec(), arg: None, exits: vec![y] },
        ];
        (m, u, vec![saved], vec![SavedKind::GateZeroSelect], steps)
    }

    #[test]
    fn material_ballot_finished_lane_and_masked_poison() {
        let (m, u, sv, sk, s) = tiny();
        assert_eq!(execute(&m, &s, u, &sv, &sk, Some(0), Bit(false), Bit(false)), Ok(vec![Word(0)]));
        assert_eq!(execute(&m, &s, u, &sv, &sk, Some(31), Bit(false), Bit(false)), Ok(vec![Word(7)]));
        assert_eq!(execute(&m, &s, u, &sv, &sk, None, Bit(true), Unknown), Ok(vec![Saved(0)]));
        assert_eq!(execute(&m, &s, u, &sv, &sk, None, Bit(false), Bit(true)), Ok(vec![Saved(0)]));
    }

    #[test]
    fn material_ballot_no_mutation_on_scope_or_mismatch() {
        let (mut m, _, _, _, _) = tiny();
        let snap = (m.insts.len(), m.blocks.len());
        assert!(!m.material_ballot_opt(Some([64, 1, 1])));
        assert!(!m.material_ballot_opt(None));
        assert!(!m.material_ballot_opt(Some([8, 8, 1])));
        assert_eq!(snap, (m.insts.len(), m.blocks.len()));
    }

    #[test]
    fn material_ballot_rejects_changed_exit_and_reactivation() {
        let (mut m, u, sv, sk, mut s) = tiny();
        let old = s[1].exits[0];
        s[1].exits[0] = m.i32(7);
        assert_eq!(
            execute(&m, &s, u, &sv, &sk, Some(0), Bit(false), Bit(false)),
            Err("b2_early_output")
        );
        s[1].exits[0] = old;
        s.insert(1, Step { pure: vec![], arg: Some(m.bool(true)), exits: vec![sv[0]] });
        assert_eq!(
            execute(&m, &s, u, &sv, &sk, Some(0), Bit(false), Bit(false)),
            Err("b2_nonmonotone")
        );
    }

    #[test]
    fn material_ballot_supports_two_phi_join_semantics() {
        let mut m = Module::default();
        let b = m.new_block();
        let zero = m.i32(0);
        let one = m.i32(1);
        let k26 = m.i32(26);
        let k135184 = m.i32(135_184);
        let no = m.bool(false);
        let outer = m.cmp(b, pred::EQ, zero, one);
        let inner = m.cmp(b, pred::EQ, one, zero);
        let gate = m.cmp(b, pred::NE, one, zero);
        let x = m.bin(b, Bin::Add, one, zero);
        let saved_opaque = m.select(b, gate, x, zero);
        let u = Input { x, outer, inner, gate };

        let start = m.blocks[b].body.len();
        let c = m.cmp(b, pred::NE, k26, x);
        let q = m.select(b, inner, no, c);
        let arg = m.select(b, outer, no, q);
        let next = m.blocks[b].body.len();
        let aux_out = m.select(b, arg, k135184, saved_opaque);
        let main_out = m.select(b, arg, one, zero);
        let ops = &m.blocks[b].body;
        let steps = vec![
            Step { pure: ops[start..next].to_vec(), arg: Some(arg), exits: vec![saved_opaque, zero] },
            Step { pure: ops[next..].to_vec(), arg: None, exits: vec![aux_out, main_out] },
        ];
        let sv = vec![saved_opaque, zero];
        let sk = vec![SavedKind::Opaque, SavedKind::ZeroConst];
        // id == 26 stops at step 0 -> aux stays Saved(0), main stays 0.
        assert_eq!(
            execute(&m, &steps, u, &sv, &sk, Some(26), Bit(false), Bit(false)),
            Ok(vec![Saved(0), Word(0)])
        );
        // id == 27 continues -> aux becomes 135184, main becomes 1.
        assert_eq!(
            execute(&m, &steps, u, &sv, &sk, Some(27), Bit(false), Bit(false)),
            Ok(vec![Word(135_184), Word(1)])
        );
        // Inactive lane preserves Saved(0) and 0.
        assert_eq!(
            execute(&m, &steps, u, &sv, &sk, None, Bit(true), Unknown),
            Ok(vec![Saved(0), Word(0)])
        );
    }
}
