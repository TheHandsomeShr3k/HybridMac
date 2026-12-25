//! From a pack record's native programs to the shader containers a run
//! passes to the device.
//!
//! The pack holds native programs, the device gets containers, and a
//! pipeline is known by its containers. One program can be in several of
//! them, so the program alone does not say which one a run passes. A record
//! says it for its vertex, mesh or compute shader: it carries the hash the
//! shader databases store with that shader. (Several containers hold the
//! program of about one graphics record in seventeen, and for half of those
//! the first container is the wrong one.)

use std::collections::HashMap;

use crate::shaderpack::program_id;

/// The containers that hold each native program; `At` says where one is.
pub struct Containers<At> {
    holders: HashMap<[u8; 24], Vec<(At, Option<u64>)>>,
}

impl<At> Default for Containers<At> {
    fn default() -> Self {
        Containers {
            holders: HashMap::new(),
        }
    }
}

impl<At: Copy + Ord> Containers<At> {
    /// The container `at`, whose shader a database knows by `hash`, holds
    /// the native program with this [`program_id`].
    pub fn add(&mut self, program: [u8; 24], at: At, hash: Option<u64>) {
        self.holders.entry(program).or_default().push((at, hash));
    }

    /// Puts each program's containers in the order of their places, which
    /// does not depend on the order they were found in: a pipeline keeps its
    /// key from one start to the next.
    pub fn sort(&mut self) {
        for list in self.holders.values_mut() {
            list.sort_unstable();
            list.dedup();
        }
    }

    /// The container of a stage whose shader the record names by `hash`: the
    /// first that holds its program if no database has that hash for it.
    pub fn named(&self, code: &[u8], hash: u64) -> Option<At> {
        let list = self.holding(code);
        (list.iter().find(|&&(_, h)| h == Some(hash)))
            .or(list.first())
            .map(|&(at, _)| at)
    }

    /// Every container that holds a stage's program, for a stage the record
    /// does not name.
    pub fn all(&self, code: &[u8]) -> impl Iterator<Item = At> {
        self.holding(code).iter().map(|&(at, _)| at)
    }

    fn holding(&self, code: &[u8]) -> &[(At, Option<u64>)] {
        program_id(code)
            .and_then(|id| self.holders.get(&id))
            .map_or(&[], Vec::as_slice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A native program: the two instructions with its shader's hash, then
    /// other code.
    fn program(hash: u8, rest: &[u8]) -> Vec<u8> {
        let mut code = vec![0, 0, 0x80, 0xD5, hash, 0, 0, 0, hash, 0, 0, 0];
        code.extend_from_within(..);
        code.extend_from_slice(rest);
        code
    }

    fn id(hash: u8) -> [u8; 24] {
        program_id(&program(hash, &[])).unwrap()
    }

    #[test]
    fn a_record_names_its_first_shader() {
        let mut c = Containers::default();
        // As threads find them, in no order.
        c.add(id(1), 30, Some(0xC));
        c.add(id(1), 10, Some(0xA));
        c.add(id(1), 20, Some(0xB));
        c.add(id(2), 40, None);
        c.sort();
        let code = program(1, &[1, 2, 3]);
        assert_eq!(c.named(&code, 0xB), Some(20));
        assert_eq!(c.named(&code, 0xC), Some(30));
        // No database has this hash for the program: the first container.
        assert_eq!(c.named(&code, 0xD), Some(10));
        assert_eq!(c.named(&program(2, &[]), 0xA), Some(40));
        // The pixel shader has no name: all of them.
        assert_eq!(c.all(&code).collect::<Vec<_>>(), [10, 20, 30]);
    }

    #[test]
    fn unknown_programs_have_no_container() {
        let mut c = Containers::default();
        c.add(id(1), 1, Some(5));
        c.add(id(1), 1, Some(5));
        c.sort();
        assert_eq!(
            c.all(&program(1, &[])).count(),
            1,
            "one container, found twice"
        );
        assert_eq!(c.named(&program(3, &[]), 5), None);
        assert_eq!(c.all(&program(3, &[])).count(), 0);
        // Not a program: too short, or it starts with other instructions.
        assert_eq!(c.named(&[0; 12], 5), None);
        assert_eq!(c.named(&[0; 64], 5), None);
    }
}
