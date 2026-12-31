use std::{
    collections::BTreeSet,
    sync::{
        LazyLock, PoisonError, RwLock,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Action {
    None,
    NoPrint,
    DevOnly,
    Drop,
}

impl Action {
    fn parse(name: &str) -> Self {
        match name.to_ascii_lowercase().as_str() {
            "noprint" => Self::NoPrint,
            "devonly" => Self::DevOnly,
            "drop" => Self::Drop,
            _ => Self::None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::NoPrint => "noprint",
            Self::DevOnly => "devonly",
            Self::Drop => "drop",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Visibility {
    Shown,
    ListenersOnly,
    Dropped,
}

#[derive(Default)]
struct Filters(BTreeSet<(String, Action)>);

static DEVELOPER: AtomicBool = AtomicBool::new(false);
static FILTERS: LazyLock<RwLock<Filters>> = LazyLock::new(|| {
    let forwarded = ("forward:*/*".to_owned(), Action::NoPrint);
    RwLock::new(Filters(BTreeSet::from([forwarded])))
});

pub(crate) fn set_developer(enabled: bool) {
    DEVELOPER.store(enabled, Ordering::Relaxed);
}

pub(crate) fn add(pattern: &str, action: &str) {
    let filter = (pattern.to_owned(), Action::parse(action));
    let mut filters = FILTERS.write().unwrap_or_else(PoisonError::into_inner);
    filters.0.insert(filter);
}

pub(crate) fn remove(pattern: &str, action: &str) {
    let filter = (pattern.to_owned(), Action::parse(action));
    let mut filters = FILTERS.write().unwrap_or_else(PoisonError::into_inner);
    filters.0.remove(&filter);
}

pub(crate) fn list() -> Vec<String> {
    let filters = FILTERS.read().unwrap_or_else(PoisonError::into_inner);
    let entries = filters.0.iter();
    entries
        .map(|(pattern, action)| format!("  {pattern}: {}\n", action.name()))
        .collect()
}

pub(crate) fn visibility(channel: &str) -> Visibility {
    let filters = FILTERS.read().unwrap_or_else(PoisonError::into_inner);
    filters.visibility(channel, DEVELOPER.load(Ordering::Relaxed))
}

impl Filters {
    fn visibility(&self, channel: &str, developer: bool) -> Visibility {
        let mut result = Visibility::Shown;
        for (_, action) in self.0.iter().filter(|(filter, _)| matches(filter, channel)) {
            match action {
                Action::Drop => return Visibility::Dropped,
                Action::DevOnly if !developer => return Visibility::Dropped,
                Action::NoPrint => result = Visibility::ListenersOnly,
                Action::None | Action::DevOnly => {}
            }
        }
        result
    }
}

fn matches(filter: &str, channel: &str) -> bool {
    filter
        .split([' ', '+'])
        .any(|pattern| wildcard(pattern.as_bytes(), channel.as_bytes()))
}

fn wildcard(pattern: &[u8], text: &[u8]) -> bool {
    let (mut at, mut read) = (0, 0);
    let mut retry = None;
    while read < text.len() {
        match pattern.get(at) {
            Some(b'*') => {
                at += 1;
                retry = Some((at, read));
            }
            Some(expected) if expected.eq_ignore_ascii_case(&text[read]) => {
                at += 1;
                read += 1;
            }
            _ => {
                let Some((star, from)) = retry else {
                    return false;
                };
                (at, read) = (star, from + 1);
                retry = Some((star, from + 1));
            }
        }
    }
    pattern[at..].iter().all(|&byte| byte == b'*')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filters(entries: &[(&str, &str)]) -> Filters {
        let entry =
            |(pattern, action): &(&str, &str)| ((*pattern).to_owned(), Action::parse(action));
        Filters(entries.iter().map(entry).collect())
    }

    fn shown(entries: &[(&str, &str)], channel: &str) -> Visibility {
        filters(entries).visibility(channel, false)
    }

    #[test]
    fn filters_combine_like_the_original() {
        assert_eq!(shown(&[], "script:a"), Visibility::Shown);
        for pattern in [
            "script:a",
            "SCRIPT:*",
            "*",
            "x script:a",
            "x+*:a",
            "s*i*t:a*",
        ] {
            assert_eq!(
                shown(&[(pattern, "noprint")], "script:a"),
                Visibility::ListenersOnly,
                "{pattern}"
            );
        }
        for pattern in [
            "script",
            "script:a.",
            "script:.",
            "",
            "?cript:a",
            "script:ab",
        ] {
            assert_eq!(shown(&[(pattern, "drop")], "script:a"), Visibility::Shown);
        }
        let both = [("script:*", "noprint"), ("script:a", "DROP")];
        assert_eq!(shown(&both, "script:a"), Visibility::Dropped);
        assert_eq!(shown(&both, "script:b"), Visibility::ListenersOnly);
        assert_eq!(shown(&[("*", "other")], "cmd"), Visibility::Shown);
        let developer = filters(&[("net", "devonly")]);
        assert_eq!(developer.visibility("net", false), Visibility::Dropped);
        assert_eq!(developer.visibility("net", true), Visibility::Shown);
    }
}
