// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 bobaknabe (https://github.com/TheHandsomeShr3k). Additional terms: NOTICE
//! mac: before and after which compute calls a full barrier goes that the title does not ask for. The rules alone, without Metal and the switches
//! (`super::metal`), so that their tests run everywhere.

/// `super::metal`'s handle of a pipeline.
type Handle = u64;

/// Whether `list` names the compute program `cs`: hashes of 16 hex digits, parted by commas.
pub(super) fn named_in(list: &str, cs: u64) -> bool {
    cs != 0 && list.split(',').map(str::trim).any(|s| s.len() == 16 && u64::from_str_radix(s, 16) == Ok(cs))
}

/// The next `before` of `super::metal::ordered_at_change`, after the call `now`, with a barrier right before it or not.
pub(crate) fn called(before: (Handle, bool), now: (Handle, bool), barrier: bool) -> (Handle, bool) {
    (now.0, now.1 && (barrier || before.1))
}

pub(super) fn changed(before: (Handle, bool), now: (Handle, bool)) -> bool {
    before.0 != now.0 && !(before.1 && now.1)
}

/// Whether compute steps wait for the title's barriers alone (`WINMAC_METAL_SERIAL_COMPUTE=0`) and nothing says after which programs the title
/// forgets one, for example because the title profile that says so was refused. Without any, the picture turned white. A barrier after every call
/// would do too, but took a third of the frames.
pub(super) fn by_change(serial: Option<&str>, lists: &[String]) -> bool {
    serial == Some("0") && lists.iter().all(|list| list.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_programs_are_named_by_whole_hashes() {
        // Invented hashes.
        let list = "0123456789abcdef, FEDCBA9876543210,,76543210";
        assert!(named_in(list, 0x0123_4567_89ab_cdef) && named_in(list, 0xfedc_ba98_7654_3210));
        for cs in [0, 0x7654_3210, 0x0123_4567_89ab_cdee, u64::MAX] {
            assert!(!named_in(list, cs), "{cs:x}");
        }
        assert!(!named_in("", 1) && !named_in("0000000000000000", 0));
    }

    #[test]
    fn without_a_list_a_direct_call_of_another_program_waits() {
        let (none, named) = (["", " "].map(String::from), ["", "0123456789abcdef"].map(String::from));
        assert!(by_change(Some("0"), &none) && !by_change(Some("0"), &named));
        for serial in [None, Some("1"), Some("direct"), Some("pipeline")] {
            assert!(!by_change(serial, &none), "{serial:?}");
        }
        assert!(changed((0, false), (2, true)) && changed((1, false), (2, false)) && changed((1, true), (2, false)) && changed((1, false), (2, true)));
        assert!(!changed((2, false), (2, false)) && !changed((1, true), (2, true)));
        // An indirect call never waits here. So one that needs no barrier, after one that does, does not hide that one from the next direct call.
        assert_eq!(called((1, false), (2, true), false), (2, false));
        assert_eq!((called((1, false), (2, true), true), called((1, true), (2, true), false), called((1, true), (2, false), true)), ((2, true), (2, true), (2, false)));
    }
}
