// Which of the pack's pipelines `WINMAC_WARM_METAL` makes (tools/shader-werkstatt).
// The host library's own index is not touched. Only `winmac translate` reads this.
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Scope {
    Complete,
    History,
    Subset(BTreeSet<String>),
}
pub(super) fn parse(scope: &str, list: Option<&str>) -> Result<Scope, &'static str> {
    match (scope, list) {
        ("all", None) => Ok(Scope::Complete),
        ("recent", None) => Ok(Scope::History),
        ("part", Some(text)) => {
            let mut out = BTreeSet::new();
            for key in text.lines() {
                if key.len() != 32
                    || !key
                        .bytes()
                        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
                    || !out.insert(key.to_owned())
                {
                    return Err("invalid or duplicate preparation key");
                }
            }
            if out.is_empty() || out.len() > 8192 {
                return Err("empty or oversized preparation list");
            }
            Ok(Scope::Subset(out))
        }
        _ => Err("expected all, recent, or part with a list"),
    }
}

pub(super) fn select<T>(
    scope: &Scope,
    jobs: BTreeMap<String, T>,
    early: impl Fn(&str) -> bool,
) -> Result<Vec<(String, T)>, &'static str> {
    if let Scope::Subset(list) = scope {
        if !list.iter().all(|key| jobs.contains_key(key)) {
            return Err("preparation list does not belong to this package");
        }
    }
    let out: Vec<_> = jobs
        .into_iter()
        .filter(|(k, _)| match scope {
            Scope::Complete => true,
            Scope::History => early(k),
            Scope::Subset(list) => list.contains(k),
        })
        .collect();
    if out.is_empty() {
        return Err("no matching pipeline descriptions");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn jobs() -> BTreeMap<String, usize> {
        (0..5).map(|i| (format!("{i:032x}"), i)).collect()
    }
    #[test]
    fn complete_set() {
        let v = select(&parse("all", None).unwrap(), jobs(), |_| false).unwrap();
        assert_eq!(v.len(), 5);
    }
    #[test]
    fn history_only() {
        let v = select(&parse("recent", None).unwrap(), jobs(), |s| {
            s.ends_with('3')
        })
        .unwrap();
        assert_eq!(v[0].1, 3);
        assert_eq!(v.len(), 1);
    }
    #[test]
    fn empty_history_is_not_all() {
        assert!(select(&Scope::History, jobs(), |_| false).is_err());
    }
    #[test]
    fn chosen_keys_are_unique_and_sorted() {
        let list = format!("{:032x}\r\n{:032x}\n", 4, 1);
        let v = select(&parse("part", Some(&list)).unwrap(), jobs(), |_| true).unwrap();
        assert_eq!(v.iter().map(|x| x.1).collect::<Vec<_>>(), [1, 4]);
    }
    #[test]
    fn missing_record() {
        let list = format!("{:032x}\n{:032x}", 8, 2);
        assert!(select(&parse("part", Some(&list)).unwrap(), jobs(), |_| true).is_err());
    }
    #[test]
    fn rejects_mixed_modes() {
        assert!(parse("part", None).is_err());
        assert!(parse("all", Some("")).is_err());
        assert!(parse("recent", Some("")).is_err());
        assert!(parse("unknown", None).is_err());
    }
    #[test]
    fn invalid_lists() {
        for s in [
            "".to_owned(),
            "x".repeat(32),
            "F".repeat(32),
            "1".repeat(31),
            "1".repeat(33),
            "f".repeat(32) + "\n\n",
            "a".repeat(32) + "\n" + &"a".repeat(32),
        ] {
            assert!(parse("part", Some(&s)).is_err());
        }
    }
    #[test]
    fn bounded_subset() {
        let list = (0..8192).map(|n| format!("{n:032x}\n")).collect::<String>();
        assert!(parse("part", Some(&list)).is_ok());
        assert!(parse("part", Some(&(list + &"e".repeat(32)))).is_err());
    }
}
