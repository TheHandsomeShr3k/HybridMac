//! A predicated register write must keep the previous value for inactive
//! lanes only if some consumer can see it. Limit reasoning to a single
//! block, a small intersection of predicates, and scalar, total operations.
//! Memory, wave, derivative and control inputs always need every lane.
use super::{Bin, Cast, Module, Op, Term, V, for_each_operand, map_operands, resolve};

#[derive(Clone, Copy, Default)]
struct Required([Option<(V, bool)>; 3]);
impl Required {
    fn holds(self, cond: V) -> Option<bool> {
        self.0.iter().flatten().find(|p| p.0 == cond).map(|p| p.1)
    }
    fn plus(mut self, cond: V, yes: bool) -> Self {
        if self.holds(cond).is_none() {
            if let Some(slot) = self.0.iter_mut().find(|v| v.is_none()) {
                *slot = Some((cond, yes));
            } else {
                // Forgetting an outer condition can only restrict optimization.
                self.0.rotate_left(1);
                self.0[2] = Some((cond, yes));
            }
        }
        self
    }
    fn add_use(&mut self, other: Self) {
        for slot in &mut self.0 {
            if slot.is_some() && !other.0.contains(slot) {
                *slot = None;
            }
        }
    }
}

fn demand(table: &mut [Option<Required>], v: V, facts: Required) {
    if let V::Inst(i) = v {
        match &mut table[i as usize] {
            Some(known) => known.add_use(facts),
            blank => *blank = Some(facts),
        }
    }
}

impl Module {
    pub(super) fn remove_unobserved_arms(&mut self) -> usize {
        let n = self.insts.len();
        let live = self.live();
        let mut owners = vec![usize::MAX; n];
        let mut need = vec![None; n];
        let all = Required::default();
        for (b, block) in self.blocks.iter().enumerate() {
            for &i in &block.body {
                owners[i as usize] = b;
            }
        }
        // Unconditional uses must be known before walking any block.
        for (b, block) in self.blocks.iter().enumerate() {
            if let Some(Term::CondBr(v, ..)) = block.term {
                demand(&mut need, v, all);
            }
            for &i in &block.phis {
                for_each_operand(&self.insts[i as usize].op, |v| demand(&mut need, v, all));
            }
            for &i in &block.body {
                if !live[i as usize] {
                    continue;
                }
                for_each_operand(&self.insts[i as usize].op, |v| {
                    if let V::Inst(j) = v
                        && owners[j as usize] != b
                    {
                        demand(&mut need, v, all);
                    }
                });
            }
        }
        let mut repl = vec![None; n];
        let mut count = 0;
        for block in &self.blocks {
            for &i in block.body.iter().rev() {
                let idx = i as usize;
                if !live[idx] {
                    continue;
                }
                let facts = need[idx].unwrap_or(all);
                let op = &self.insts[idx].op;
                match *op {
                    Op::Select(test, a, b) => {
                        if let Some(on) = facts.holds(test) {
                            let keep = if on { a } else { b };
                            repl[idx] = Some(keep);
                            count += 1;
                            demand(&mut need, keep, facts);
                        } else {
                            demand(&mut need, test, facts);
                            demand(&mut need, a, facts.plus(test, true));
                            demand(&mut need, b, facts.plus(test, false));
                        }
                    }
                    Op::Cmp(..)
                    | Op::Bin(Bin::Add | Bin::Sub | Bin::Mul | Bin::And | Bin::Or | Bin::Xor, ..)
                    | Op::Cast(
                        Cast::Bitcast
                        | Cast::Trunc
                        | Cast::ZExt
                        | Cast::SExt
                        | Cast::SiToFp
                        | Cast::UiToFp
                        | Cast::FpTrunc,
                        _,
                    ) => for_each_operand(op, |v| demand(&mut need, v, facts)),
                    Op::Bin(Bin::AShr | Bin::LShr | Bin::Shl, x, distance) => {
                        demand(&mut need, x, facts);
                        demand(&mut need, distance, all);
                    }
                    Op::Call(f, ref args)
                        if matches!(
                            self.funcs[f as usize].name.as_str(),
                            "dx.op.binary.f32"
                                | "dx.op.tertiary.f32"
                                | "dx.op.binary.i32"
                                | "dx.op.legacyF16ToF32"
                                | "dx.op.legacyF32ToF16"
                        ) =>
                    {
                        for &v in args {
                            demand(&mut need, v, facts);
                        }
                    }
                    _ => for_each_operand(op, |v| demand(&mut need, v, all)),
                }
            }
        }
        if count > 0 {
            for inst in &mut self.insts {
                map_operands(&mut inst.op, |v| resolve(&repl, v));
            }
        }
        count
    }
}
