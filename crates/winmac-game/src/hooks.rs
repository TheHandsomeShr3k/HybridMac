//! The hooks we place in the title's own code: where each
//! function is, what its first instructions are (the signature a detour
//! checks before it writes, and what it moves), and what the function
//! means to us.

/// A title function to detour.
#[derive(Debug, Clone, Copy)]
pub struct Function {
    /// Its offset in the image.
    pub rva: usize,
    /// Its first whole instructions, five bytes or more: what the detour's
    /// jump displaces. None is a relative branch or a branch's target.
    pub entry: &'static [u8],
    /// Offsets in `entry` of the 32-bit displacements of RIP-relative
    /// operands.
    pub rip_relative: &'static [usize],
}

/// The hooks in the title's code.
#[derive(Debug, Clone, Copy)]
pub struct Hooks {
    /// `xmem_alloc_wc_256_or_break(size) -> address`: a
    /// block of ray-tracing structure memory from the write-combined heap. Its callers: the
    /// structure arena's block, each top level's block, the cube's and the quad's. Detoured
    /// with `bvh_free`, or neither is.
    pub bvh_alloc: Option<Function>,
    /// `xmem_free_bvh(memory)`: gives the memory of a ray-tracing structure back (to the
    /// structure arena when the arena's owns entry says it holds it, else to the
    /// write-combined heap); every caller delays it past the GPU's last use.
    pub bvh_free: Option<Function>,
    /// Offset in the image of `g_mem_bvh_arena_q`: the ray-tracing structure arena, an
    /// allocator object (null before it is made and after the device's end) whose vtable entry
    /// +0x48 takes (this, address) and returns, under a lock of the title's, the size of the
    /// range it handed out there, 0 for an address it did not hand out, and entry +0xC0 (this,
    /// address) whether the address lies in its block (`winmac_gpu::bvh`).
    pub bvh_arena: Option<usize>,
    /// Offset in the image of `g_mem_bvh_alloc_fail_count_q`: two qwords counting the title's
    /// failed allocations of structure memory.
    pub bvh_alloc_fail: Option<usize>,
    /// The title's crowd and traffic density getters, whose answers the density options scale
    /// (`winmac_hle::population`).
    pub population: Option<Population>,
    /// Where the title's start-up stores its world detail distance scale, which the draw
    /// distance option holds (`winmac_hle::population`).
    pub detail_scale: Option<ScaleStore>,
}

/// The title's density getters. Each returns a `f32` multiplier in `xmm0`; a detour runs the
/// getter as it was and multiplies its answer. Three are the crowd's (the share of the wanted
/// crowd that is active, the ambient density, the density at set places) and two the
/// traffic's (on the road, parked). A group is detoured whole or not at all.
#[derive(Debug, Clone, Copy)]
pub struct Population {
    /// The share of the wanted crowd that is active, `0..=1.0`.
    pub crowd_active: Function,
    /// The ambient crowd density (a leaf).
    pub crowd: Function,
    /// The crowd density at set places (a leaf).
    pub crowd_places: Function,
    /// The density of vehicles on the road (a leaf).
    pub traffic: Function,
    /// The density of parked vehicles (a leaf).
    pub traffic_parked: Function,
}

/// Code that stores a `f32` global through a RIP-relative operand: the global is found from
/// the code, where the code is what is written here.
#[derive(Debug, Clone, Copy)]
pub struct ScaleStore {
    /// The code's offset in the image.
    pub rva: usize,
    /// The code, up to the end of the instruction that stores the global.
    pub code: &'static [u8],
    /// Offset in `code` of that instruction's 32-bit displacement, its last four bytes.
    pub displacement: usize,
}

impl ScaleStore {
    /// The global's offset in the image, from `code` as read from the image.
    pub fn global(&self, code: &[u8]) -> Option<usize> {
        let d = code.get(self.displacement..self.displacement + 4)?;
        let d = i32::from_le_bytes([d[0], d[1], d[2], d[3]]) as i64;
        usize::try_from(self.rva as i64 + self.code.len() as i64 + d).ok()
    }
}

const HOOKS: Hooks = Hooks {
    // sub rsp, 28h; mov dl, 1.
    bvh_alloc: Some(Function { rva: 0x56A_BF90, entry: &[0x48, 0x83, 0xEC, 0x28, 0xB2, 0x01], rip_relative: &[] }),
    // A push and the frame's allocation.
    bvh_free: Some(Function { rva: 0xBF_AFB0, entry: &[0x56, 0x48, 0x83, 0xEC, 0x20], rip_relative: &[] }),
    bvh_arena: Some(0x842_0808),
    bvh_alloc_fail: Some(0x840_DB20),
    population: Some(Population {
        // sub rsp, 48h; vmovaps [rsp+30h], xmm7.
        crowd_active: Function {
            rva: 0x4_0580,
            entry: &[0x48, 0x83, 0xEC, 0x48, 0xC5, 0xF8, 0x29, 0x7C, 0x24, 0x30],
            rip_relative: &[],
        },
        // The four leaves each start with vmovss xmm0, [rip+disp32].
        crowd: Function { rva: 0x4ED_4F00, entry: &[0xC5, 0xFA, 0x10, 0x05, 0x78, 0x09, 0xF0, 0x01], rip_relative: &[4] },
        crowd_places: Function { rva: 0xE_9F40, entry: &[0xC5, 0xFA, 0x10, 0x05, 0x3C, 0xB9, 0xCE, 0x06], rip_relative: &[4] },
        traffic: Function { rva: 0x513_F300, entry: &[0xC5, 0xFA, 0x10, 0x05, 0x0C, 0x8A, 0x36, 0x05], rip_relative: &[4] },
        traffic_parked: Function { rva: 0x4F5_66A0, entry: &[0xC5, 0xFA, 0x10, 0x05, 0x78, 0x16, 0x55, 0x05], rip_relative: &[4] },
    }),
    // sub rsp, 28h; vbroadcastss xmm0, [rip+disp32]; vmovups [rip+disp32], xmm0.
    detail_scale: Some(ScaleStore {
        rva: 0x1DF_5040,
        code: &[
            0x48, 0x83, 0xEC, 0x28, 0xC4, 0xE2, 0x79, 0x18, 0x05, 0x8B, 0x1E, 0x1D, 0x04, 0xC5, 0xF8, 0x11, 0x05, 0xAB, 0x91,
            0x36, 0x08,
        ],
        displacement: 17,
    }),
};

/// The hooks. Each function's first instructions are compared before a detour is written, so they are
/// placed only where the executable matches them.
pub fn hooks() -> &'static Hooks {
    &HOOKS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_density_getters_can_be_detoured() {
        let p = hooks().population.expect("the density getters");
        assert!(p.crowd_active.rip_relative.is_empty());
        for f in [p.crowd, p.crowd_places, p.traffic, p.traffic_parked] {
            // vmovss xmm0, [rip+disp32].
            assert_eq!(f.entry[..4], [0xC5, 0xFA, 0x10, 0x05]);
            assert_eq!(f.rip_relative, [4]);
        }
        for f in [p.crowd_active, p.crowd, p.crowd_places, p.traffic, p.traffic_parked] {
            assert!(f.entry.len() >= 5, "a detour's jump needs five bytes");
            assert!(f.rip_relative.iter().all(|&at| at + 4 <= f.entry.len()));
        }
    }

    #[test]
    fn the_detail_scale_is_found_from_the_store() {
        let s = hooks().detail_scale.expect("the store");
        assert_eq!(s.displacement + 4, s.code.len(), "the store ends the code");
        // vmovups [rip+disp32], xmm0.
        assert_eq!(s.code[s.displacement - 4..s.displacement], [0xC5, 0xF8, 0x11, 0x05]);
        let at = s.global(s.code).expect("in the image");
        assert!(at > s.rva + s.code.len() && at % 4 == 0);
        assert_eq!(s.global(&s.code[..s.code.len() - 1]), None);
    }

    #[test]
    fn the_structure_memorys_hooks_can_be_detoured() {
        let hooks = hooks();
        let (alloc, free) = (hooks.bvh_alloc.expect("the structure memory's alloc"), hooks.bvh_free.expect("and free"));
        assert!(hooks.bvh_arena.is_some());
        for f in [alloc, free] {
            assert!(f.entry.len() >= 5, "a detour's jump needs five bytes");
            assert!(f.rip_relative.iter().all(|&at| at + 4 <= f.entry.len()));
        }
    }
}
