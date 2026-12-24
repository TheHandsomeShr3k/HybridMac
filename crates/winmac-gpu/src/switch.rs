//! The `WINMAC_*` on/off switches (`WINMAC_D3D12_DEBUG=1` and its siblings).

use std::ffi::OsStr;

/// Whether a switch's value turns it on: it is set, and is not `0`.
///
/// A switch used to be on whenever its variable existed, so `WINMAC_D3D12_WARP=0` (typed to switch it off, or left
/// over from comparing two runs) still selected the software adapter. Any other value keeps the old meaning.
pub(crate) fn value_is_on(value: Option<&OsStr>) -> bool {
    value.is_some_and(|v| v != "0")
}

/// Whether the environment variable `name` switches something on.
pub(crate) fn on(name: &str) -> bool {
    value_is_on(std::env::var_os(name).as_deref())
}

/// Evaluates an individual Phase 10 memory/watch switch `specific`, falling back
/// to an optional `alias` switch (e.g. Bundle #5's `WINMAC_METAL_LAZY_MAT`) and
/// finally the umbrella `WINMAC_PHASE10_MEM_OPT` value when unset. An explicit
/// `=0` on the more specific switch overrides `=1` on the broader alias/umbrella.
pub(crate) fn phase10_alias_is_on(
    specific: Option<&OsStr>,
    alias: Option<&OsStr>,
    umbrella: Option<&OsStr>,
) -> bool {
    if let Some(v) = specific {
        return value_is_on(Some(v));
    }
    if let Some(v) = alias {
        return value_is_on(Some(v));
    }
    value_is_on(umbrella)
}

/// Whether Phase 10 switch `name` (or optional `alias`, or `WINMAC_PHASE10_MEM_OPT`) is on.
pub(crate) fn phase10_with_alias(name: &str, alias: Option<&str>) -> bool {
    phase10_alias_is_on(
        std::env::var_os(name).as_deref(),
        alias.and_then(std::env::var_os).as_deref(),
        std::env::var_os("WINMAC_PHASE10_MEM_OPT").as_deref(),
    )
}

#[cfg(test)]
mod tests {
    use super::{phase10_alias_is_on, value_is_on};
    use std::ffi::OsStr;

    #[test]
    fn phase10_switch_defaults_off_and_honors_specific_overrides() {
        assert!(!phase10_alias_is_on(None, None, None));
        assert!(!phase10_alias_is_on(None, None, Some(OsStr::new("0"))));
        assert!(phase10_alias_is_on(None, None, Some(OsStr::new("1"))));
        assert!(!phase10_alias_is_on(Some(OsStr::new("0")), None, Some(OsStr::new("1"))));
        assert!(phase10_alias_is_on(Some(OsStr::new("1")), None, Some(OsStr::new("0"))));
        assert!(phase10_alias_is_on(Some(OsStr::new("1")), None, None));
        assert!(phase10_alias_is_on(None, Some(OsStr::new("1")), None));
        assert!(!phase10_alias_is_on(None, Some(OsStr::new("0")), Some(OsStr::new("1"))));
        assert!(!phase10_alias_is_on(Some(OsStr::new("0")), Some(OsStr::new("1")), Some(OsStr::new("1"))));
    }

    #[test]
    fn unset_is_off() {
        assert!(!value_is_on(None));
    }

    #[test]
    fn zero_is_off() {
        assert!(!value_is_on(Some(OsStr::new("0"))));
    }

    #[test]
    fn one_is_on() {
        assert!(value_is_on(Some(OsStr::new("1"))));
    }

    #[test]
    fn other_values_keep_their_old_meaning() {
        // Documented as `=1`; anything else that was on before stays on: only `0` is new.
        for value in ["", "true", "yes", "2", "00", " 0", "0 "] {
            assert!(value_is_on(Some(OsStr::new(value))), "{value:?}");
        }
    }
}
