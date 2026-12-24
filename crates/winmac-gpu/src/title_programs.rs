//! What some switches need to know of the title's compute programs and of the console's pipeline syncs: `[compute]` and
//! `[console_sync]` of the user's title profile, which `apps/winmac` gives here at start. None of it is part of WinMac:
//! without a profile (or a section) every list is empty and every mask zero, and the switches that use them change
//! nothing.
//!
//! Given once, before the first shader is translated; until then (and in a process that gives none, such as a test) the
//! lists are empty.

use std::sync::OnceLock;

/// The lists. A program is named by its debug name, as its container carries it, or by how that begins; a hash is one
/// of 16 hex digits, as `shader translated` lines print it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lists {
    /// Programs whose dispatches of one epoch write buffers of their own (`WINMAC_M4_EARLY_COMPUTE_OPT`).
    pub early: Vec<String>,
    /// More of them: names that begin with the first and hold one of the others.
    pub early_within: Vec<String>,
    /// `WINMAC_M4_MID_COMPUTE_OPT`: first and second tier. `WINMAC_M4_IND_COMPUTE_OPT`: indirect producers (third) and
    /// the direct programs that read them (fourth).
    pub tiers: [Vec<String>; 4],
    /// Programs `WINMAC_M5_LOCKSTEP_BAR_FUSE=2` applies to, and those `=3` adds.
    pub bar_fuse: Vec<String>,
    pub bar_fuse_more: Vec<String>,
    /// Hashes `WINMAC_M5_FC_CHAIN` applies to.
    pub fc_chain: Vec<String>,
    /// Hashes a full barrier is recorded after where `WINMAC_METAL_BARRIER_AFTER_PIPES` is not set.
    pub barrier_after: Vec<String>,
    /// Flags of a console pipeline sync that only renew caches Apple GPUs keep whole by themselves: of either sync, and
    /// of the one at the top of the pipe (which waits for no work).
    pub sync_cache_only: u32,
    pub sync_top_cache_only: u32,
}

static GIVEN: OnceLock<Lists> = OnceLock::new();

/// Makes `lists` this process's. Once: a later call is ignored (said).
pub fn give(lists: Lists) {
    if GIVEN.set(lists).is_err() {
        tracing::warn!("title programs given twice: the first stay");
    }
}

/// The lists given, else empty ones.
#[inline]
pub(crate) fn lists() -> &'static Lists {
    static NONE: Lists = Lists {
        early: Vec::new(),
        early_within: Vec::new(),
        tiers: [const { Vec::new() }; 4],
        bar_fuse: Vec::new(),
        bar_fuse_more: Vec::new(),
        fc_chain: Vec::new(),
        barrier_after: Vec::new(),
        sync_cache_only: 0,
        sync_top_cache_only: 0,
    };
    GIVEN.get().unwrap_or(&NONE)
}

fn begins(list: &[String], name: &str) -> bool {
    list.iter().any(|p| !p.is_empty() && name.starts_with(p.as_str()))
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
impl Lists {
    /// Whether the compute program `name` needs no barrier of its own between the dispatches of one epoch.
    pub(crate) fn is_early(&self, name: &str) -> bool {
        begins(&self.early, name)
            || matches!(&self.early_within[..], [first, any @ ..]
                if !first.is_empty() && name.starts_with(first.as_str()) && any.iter().any(|a| !a.is_empty() && name.contains(a.as_str())))
    }

    /// The tier `name` is in (1 to 4), or 0.
    pub(crate) fn tier(&self, name: &str) -> u8 {
        self.tiers.iter().position(|t| begins(t, name)).map_or(0, |i| i as u8 + 1)
    }

    /// Whether `WINMAC_M5_LOCKSTEP_BAR_FUSE=mode` applies to `name` by its lists (from 2 on).
    pub(crate) fn fuses_barriers(&self, mode: u8, name: &str) -> bool {
        (mode >= 2 && begins(&self.bar_fuse, name)) || (mode >= 3 && begins(&self.bar_fuse_more, name))
    }

    /// Whether `WINMAC_M5_FC_CHAIN` applies to the program of `hash`.
    pub(crate) fn chains_flushes(&self, hash: &str) -> bool {
        hash.len() == 16 && self.fc_chain.iter().any(|h| h == hash)
    }

    /// Whether a console pipeline sync with `flags` does nothing on Apple GPUs.
    #[inline]
    pub(crate) fn sync_is_noop(&self, flags: u32) -> bool {
        flags & !self.sync_cache_only == 0
    }

    /// The same of the sync at the top of the pipe.
    #[inline]
    pub(crate) fn sync_top_is_noop(&self, flags: u32) -> bool {
        flags & !self.sync_top_cache_only == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    // Invented names, hashes and flags.
    fn some() -> Lists {
        Lists {
            early: names(&["CS_Alpha", "CS_BetaMove_"]),
            early_within: names(&["CS_", "Knead_", "Fold_"]),
            tiers: [names(&["CS_Cull_", "CS_Clear_"]), names(&["CS_Late_"]), names(&["CS_Herd_"]), names(&["CS_Sort_"])],
            bar_fuse: names(&["CS_Cluster"]),
            bar_fuse_more: names(&["CS_MaskThin"]),
            fc_chain: names(&["0011223344556677"]),
            barrier_after: names(&["8899aabbccddeeff"]),
            sync_cache_only: 0x0500,
            sync_top_cache_only: 0x0f00,
        }
    }

    #[test]
    fn without_a_profile_nothing_applies() {
        let none = Lists::default();
        for name in ["", "CS_Alpha", "CS_Cull_Any", "CS_Knead_0"] {
            assert!(!none.is_early(name));
            assert_eq!(none.tier(name), 0);
            assert!((0..=3).all(|mode| !none.fuses_barriers(mode, name)));
        }
        assert!(!none.chains_flushes("0011223344556677") && !none.chains_flushes(""));
        // A sync without flags asks for nothing.
        assert!(none.sync_is_noop(0) && none.sync_top_is_noop(0));
        assert!((0..32).all(|bit| !none.sync_is_noop(1 << bit) && !none.sync_top_is_noop(1 << bit)));
        assert_eq!(*lists(), none);
    }

    #[test]
    fn programs_are_named_by_how_they_begin() {
        let l = some();
        for name in ["CS_Alpha", "CS_AlphaMore_1", "CS_BetaMove_2", "CS_MyKnead_0", "CS_Fold_7"] {
            assert!(l.is_early(name), "{name}");
        }
        for name in ["CS_BetaMove", "CSx_Alpha", "Knead_0", "PS_Fold_7", "CS_Knead"] {
            assert!(!l.is_early(name), "{name}");
        }
        let tiers = [("CS_Cull_A", 1), ("CS_Clear_B", 1), ("CS_Late_", 2), ("CS_Herd_1", 3), ("CS_Sort_1", 4), ("CS_Culled", 0)];
        for (name, tier) in tiers {
            assert_eq!(l.tier(name), tier, "{name}");
        }
    }

    #[test]
    fn barrier_fusion_follows_its_mode() {
        let l = some();
        for mode in 0..=3 {
            assert_eq!(l.fuses_barriers(mode, "CS_ClusterOf"), mode >= 2);
            assert_eq!(l.fuses_barriers(mode, "CS_MaskThin_1"), mode == 3);
            assert!(!l.fuses_barriers(mode, "CS_Cull_A"));
        }
    }

    #[test]
    fn hashes_are_named_whole() {
        let l = some();
        assert!(l.chains_flushes("0011223344556677"));
        for hash in ["00112233", "0011223344556678", "00112233445566771", ""] {
            assert!(!l.chains_flushes(hash), "{hash}");
        }
    }

    #[test]
    fn only_syncs_of_named_flags_do_nothing() {
        let l = some();
        for flags in 0..=0xffff_u32 {
            assert_eq!(l.sync_is_noop(flags), flags & !0x0500 == 0);
            assert_eq!(l.sync_top_is_noop(flags), flags & !0x0f00 == 0);
        }
        assert!(!l.sync_is_noop(0x8000_0500) && !l.sync_top_is_noop(0x8000_0f00));
    }

    #[test]
    fn an_empty_name_names_nothing() {
        let l = Lists { early: names(&[""]), early_within: names(&["", ""]), tiers: [names(&[""]), Vec::new(), Vec::new(), Vec::new()], ..Lists::default() };
        assert!(!l.is_early("CS_Alpha"));
        assert_eq!(l.tier("CS_Alpha"), 0);
    }
}
