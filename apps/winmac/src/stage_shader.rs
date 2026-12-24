//! Optional cache-only pass for the active Metal shader options.
//! "all" selects every unique container. "I/N" partitions by the first
//! byte of its content hash so a shared machine can release the slot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Selection {
    pub(crate) index: u16,
    pub(crate) total: u16,
}
impl Selection {
    pub(crate) fn accepts(self, byte: u8) -> bool {
        self.total > 0 && u16::from(byte) % self.total == self.index
    }
}
pub(crate) fn select(
    value: Option<&str>,
    metal: bool,
    pipelines: bool,
    scope: Option<&str>,
    key_list: bool,
) -> Result<Option<Selection>, &'static str> {
    let Some(text) = value else { return Ok(None) };
    if !metal || key_list {
        return Err("Metal translation needs a Metal profile without a key listing");
    }
    let choice = if text == "all" {
        Selection { index: 0, total: 1 }
    } else {
        let (i, n) = text.split_once('/').ok_or("expected all or I/N")?;
        let number = |x: &str| {
            if x.is_empty() || x.len() > 3 || !x.bytes().all(|c| c.is_ascii_digit()) {
                return Err("invalid bucket");
            }
            x.parse::<u16>().map_err(|_| "invalid bucket")
        };
        let index = number(i)?;
        let total = number(n)?;
        if !(2..=256).contains(&total) || !total.is_power_of_two() || index >= total {
            return Err("I/N needs 0 <= I < N and N a power of two from 2 to 256");
        }
        Selection { index, total }
    };
    if pipelines {
        if choice.total != 1 || !matches!(scope, Some("recent" | "all")) {
            return Err(
                "a combined pass needs all shaders followed by recent or all Metal pipelines",
            );
        }
    } else if scope.is_some() {
        return Err("pipeline selection without --pipelines");
    }
    Ok(Some(choice))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disabled_keeps_existing_selection() {
        assert_eq!(select(None, false, false, None, false).unwrap(), None);
        assert_eq!(select(None, true, true, Some("all"), false).unwrap(), None);
        assert_eq!(select(None, true, true, None, true).unwrap(), None);
    }
    #[test]
    fn all_includes_every_byte() {
        let s = select(Some("all"), true, false, None, false)
            .unwrap()
            .unwrap();
        assert!((0..=u8::MAX).all(|n| s.accepts(n)));
    }
    #[test]
    fn partitions_are_disjoint_and_complete() {
        for total in [2, 4, 8, 16, 32, 64, 128, 256] {
            let v: Vec<_> = (0..total)
                .map(|i| {
                    select(Some(&format!("{i}/{total}")), true, false, None, false)
                        .unwrap()
                        .unwrap()
                })
                .collect();
            for byte in 0..=u8::MAX {
                assert_eq!(v.iter().filter(|s| s.accepts(byte)).count(), 1);
            }
        }
    }
    #[test]
    fn rejects_bad_commands() {
        for s in [
            "", "all ", "ALL", "0/0", "0/1", "2/2", "0/3", "-1/8", "3/4/2", "0/512", "0040/64",
            "3/",
        ] {
            assert!(select(Some(s), true, false, None, false).is_err());
        }
    }
    #[test]
    fn no_mixed_or_partial_combination() {
        for scope in [None, Some("all"), Some("recent"), Some("part")] {
            assert!(select(Some("0/2"), true, true, scope, false).is_err());
        }
        assert!(select(Some("all"), true, true, None, false).is_err());
        assert!(select(Some("all"), true, true, Some("part"), false).is_err());
        assert!(select(Some("all"), true, false, Some("all"), false).is_err());
    }
    #[test]
    fn explicit_metal_and_no_diagnostics_collision() {
        assert!(select(Some("all"), false, false, None, false).is_err());
        assert!(select(Some("all"), true, true, Some("all"), true).is_err());
        for v in ["all", "recent"] {
            assert!(
                select(Some("all"), true, true, Some(v), false)
                    .unwrap()
                    .is_some()
            );
        }
    }
}
