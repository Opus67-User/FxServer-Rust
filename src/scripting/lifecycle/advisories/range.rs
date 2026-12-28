use std::cmp::Ordering;

pub(super) const MAX_EXPRESSION: usize = 1024;
const MAX_COMPARATORS: usize = 256;
const OPERATORS: [&str; 9] = ["<", "<=", ">", ">=", "=", "==", "~", "~>", "^"];
const PRERELEASE_TAGS: [&str; 10] = [
    "alpha",
    "a",
    "beta",
    "b",
    "rc",
    "pre",
    "prerelease",
    "preview",
    "dev",
    "snapshot",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Match {
    NotAffected,
    Affected,
    Unknown,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Version {
    components: Vec<u64>,
    prerelease: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Any,
    Equal,
    Literal,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
}

#[derive(Clone, Debug)]
struct Comparator {
    op: Op,
    version: Version,
    literal: String,
}

#[derive(Debug)]
pub(super) struct VersionRange(Vec<Vec<Comparator>>);

struct Partial {
    components: Vec<u64>,
    prerelease: Vec<String>,
    wildcard: bool,
}

struct Token<'a> {
    op: &'a str,
    value: &'a str,
    hyphen: bool,
}

pub(super) fn trim(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c'])
}

pub(super) fn strip_version_prefix(text: &str) -> &str {
    text.strip_prefix(['v', 'V'])
        .filter(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or(text)
}

fn number(text: &str) -> Option<u64> {
    (!text.is_empty() && text.len() <= 18 && text.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

fn is_wildcard(text: &str) -> bool {
    matches!(text, "x" | "X" | "*")
}

fn is_hash(text: &str) -> bool {
    (7..=64).contains(&text.len())
        && text.bytes().all(|byte| byte.is_ascii_hexdigit())
        && !text.bytes().all(|byte| byte.is_ascii_digit())
}

fn literal_matches(advisory: &str, version: &str) -> bool {
    if advisory.eq_ignore_ascii_case(version) {
        return true;
    }
    let shorter = advisory.len().min(version.len());
    is_hash(advisory)
        && is_hash(version)
        && advisory[..shorter].eq_ignore_ascii_case(&version[..shorter])
}

fn identifiers(text: &str) -> Option<Vec<String>> {
    text.split('.')
        .map(|piece| {
            (!piece.is_empty()
                && piece
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-'))
            .then(|| piece.to_owned())
        })
        .collect()
}

impl Partial {
    fn parse(text: &str) -> Option<Self> {
        let mut text = strip_version_prefix(trim(text));
        if text.is_empty() {
            return None;
        }
        let mut partial = Self {
            components: Vec::new(),
            prerelease: Vec::new(),
            wildcard: is_wildcard(text),
        };
        if partial.wildcard {
            return Some(partial);
        }
        if let Some((version, build)) = text.split_once('+') {
            identifiers(build)?;
            text = version;
        }
        let core = match text.split_once('-') {
            Some((core, prerelease)) => {
                partial.prerelease = identifiers(prerelease)?;
                core
            }
            None => text,
        };
        if core.split('.').count() > 16 {
            return None;
        }
        for piece in core.split('.') {
            if is_wildcard(piece) {
                partial.wildcard = true;
            } else if partial.wildcard {
                return None;
            } else {
                partial.components.push(number(piece)?);
            }
        }
        (!partial.wildcard || partial.prerelease.is_empty()).then_some(partial)
    }

    fn version(&self) -> Version {
        Version {
            components: if self.components.is_empty() {
                vec![0]
            } else {
                self.components.clone()
            },
            prerelease: self.prerelease.clone(),
        }
    }
}

impl Version {
    pub(super) fn parse(text: &str) -> Option<Self> {
        let partial = Partial::parse(text)?;
        (!partial.wildcard && !partial.components.is_empty()).then(|| partial.version())
    }

    fn upper_bound(prefix: &[u64]) -> Self {
        let mut components = prefix.to_vec();
        match components.last_mut() {
            Some(last) => *last += 1,
            None => components.push(u64::MAX),
        }
        Self {
            components,
            prerelease: vec!["0".to_owned()],
        }
    }

    fn compare(&self, other: &Self) -> Ordering {
        for index in 0..self.components.len().max(other.components.len()) {
            let component = |version: &Self| version.components.get(index).copied().unwrap_or(0);
            let order = component(self).cmp(&component(other));
            if order.is_ne() {
                return order;
            }
        }
        if self.prerelease.is_empty() != other.prerelease.is_empty() {
            return self.prerelease.is_empty().cmp(&other.prerelease.is_empty());
        }
        self.prerelease
            .iter()
            .zip(&other.prerelease)
            .map(|(a, b)| match (number(a), number(b)) {
                (Some(a), Some(b)) => a.cmp(&b),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => a.cmp(b),
            })
            .find(|order| order.is_ne())
            .unwrap_or_else(|| self.prerelease.len().cmp(&other.prerelease.len()))
    }
}

impl Comparator {
    fn new(op: Op, version: Version) -> Self {
        Self {
            op,
            version,
            literal: String::new(),
        }
    }

    fn any() -> Self {
        Self::new(Op::Any, Version::default())
    }

    fn matches(&self, raw: &str, version: Option<&Version>) -> Match {
        let affected = match (self.op, version) {
            (Op::Any, _) => true,
            (Op::Literal, _) | (Op::Equal, None) => literal_matches(&self.literal, raw),
            (_, None) => return Match::Unknown,
            (op, Some(version)) => {
                let order = version.compare(&self.version);
                match op {
                    Op::Less => order.is_lt(),
                    Op::LessEqual => order.is_le(),
                    Op::Greater => order.is_gt(),
                    Op::GreaterEqual => order.is_ge(),
                    Op::Any | Op::Equal | Op::Literal => order.is_eq(),
                }
            }
        };
        if affected {
            Match::Affected
        } else {
            Match::NotAffected
        }
    }
}

fn expand(op: &str, partial: &Partial) -> Vec<Comparator> {
    let components = &partial.components;
    let from = || Comparator::new(Op::GreaterEqual, partial.version());
    let below = |prefix: &[u64]| Comparator::new(Op::Less, Version::upper_bound(prefix));
    match op {
        "~" | "~>" | "^" if components.is_empty() => vec![Comparator::any()],
        "~" | "~>" => vec![from(), below(&components[..components.len().min(2)])],
        "^" => {
            let end = components
                .iter()
                .position(|&component| component != 0)
                .map_or(components.len(), |index| index + 1);
            vec![from(), below(&components[..end])]
        }
        "" | "=" | "==" if !partial.wildcard => {
            vec![Comparator::new(Op::Equal, partial.version())]
        }
        "" | "=" | "==" if components.is_empty() => vec![Comparator::any()],
        "" | "=" | "==" => vec![from(), below(components)],
        "<" | ">" if partial.wildcard && components.is_empty() => vec![Comparator::new(
            Op::Less,
            Version {
                components: vec![0],
                prerelease: vec!["0".to_owned()],
            },
        )],
        _ if partial.wildcard && components.is_empty() => vec![Comparator::any()],
        ">" if partial.wildcard => vec![Comparator::new(
            Op::GreaterEqual,
            Version::upper_bound(components),
        )],
        "<" if partial.wildcard => vec![Comparator::new(
            Op::Less,
            Version {
                prerelease: vec!["0".to_owned()],
                ..partial.version()
            },
        )],
        "<=" if partial.wildcard => vec![below(components)],
        "<" => vec![Comparator::new(Op::Less, partial.version())],
        "<=" => vec![Comparator::new(Op::LessEqual, partial.version())],
        ">" => vec![Comparator::new(Op::Greater, partial.version())],
        _ => vec![from()],
    }
}

fn check_literal(text: &str) -> Result<(), String> {
    let invalid = text
        .chars()
        .find(|&c| !c.is_ascii_alphanumeric() && !matches!(c, '.' | '-' | '_' | '+'));
    match invalid {
        Some(',') => Err(format!(
            "unexpected ',' in '{text}' (use '||' to separate versions)"
        )),
        Some(character) => Err(format!("unexpected character '{character}' in '{text}'")),
        None if strip_version_prefix(text)
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'.' | b'x' | b'X' | b'*')) =>
        {
            Err(format!("invalid version '{text}'"))
        }
        None => Ok(()),
    }
}

fn tokenize(text: &str) -> Result<Vec<Token<'_>>, String> {
    let is_operator = |c: char| matches!(c, '<' | '>' | '=' | '~' | '^');
    let is_space = |c: char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c');
    let mut rest = text.trim_start_matches(is_space);
    let mut tokens = Vec::new();
    while !rest.is_empty() {
        let (op, tail) = rest.split_at(rest.find(|c| !is_operator(c)).unwrap_or(rest.len()));
        if !op.is_empty() && !OPERATORS.contains(&op) {
            return Err(format!("unknown operator '{op}'"));
        }
        let tail = tail.trim_start_matches(is_space);
        let end = tail
            .find(|c| is_space(c) || is_operator(c))
            .unwrap_or(tail.len());
        let (value, tail) = tail.split_at(end);
        let hyphen = op.is_empty() && value == "-";
        if value.is_empty() {
            return Err(format!("operator '{op}' is missing a version"));
        }
        tokens.push(Token { op, value, hyphen });
        if tokens.len() > MAX_COMPARATORS {
            return Err("too many comparators".to_owned());
        }
        rest = tail.trim_start_matches(is_space);
    }
    Ok(tokens)
}

fn hyphen_range(lower: &Token<'_>, upper: &Token<'_>) -> Result<Vec<Comparator>, String> {
    if !lower.op.is_empty() || !upper.op.is_empty() || upper.hyphen {
        return Err("invalid hyphen range".to_owned());
    }
    let (Some(from), Some(to)) = (Partial::parse(lower.value), Partial::parse(upper.value)) else {
        return Err(format!(
            "invalid version in hyphen range '{} - {}'",
            lower.value, upper.value
        ));
    };
    let mut comparators = Vec::new();
    if !from.components.is_empty() {
        comparators.push(Comparator::new(Op::GreaterEqual, from.version()));
    }
    if !to.wildcard {
        comparators.push(Comparator::new(Op::LessEqual, to.version()));
    } else if !to.components.is_empty() {
        comparators.push(Comparator::new(
            Op::Less,
            Version::upper_bound(&to.components),
        ));
    }
    if comparators.is_empty() {
        comparators.push(Comparator::any());
    }
    Ok(comparators)
}

fn comparator_set(text: &str) -> Result<Vec<Comparator>, String> {
    let tokens = tokenize(text)?;
    let mut set = Vec::new();
    let mut rest = tokens.as_slice();
    while let [token, tail @ ..] = rest {
        if token.hyphen {
            return Err("unexpected '-'".to_owned());
        }
        if let [Token { hyphen: true, .. }, upper, after @ ..] = tail {
            set.extend(hyphen_range(token, upper)?);
            rest = after;
            continue;
        }
        rest = tail;
        let Some(partial) = Partial::parse(token.value) else {
            if !matches!(token.op, "" | "=" | "==") {
                return Err(format!(
                    "'{}{}' uses a range operator with a non-numeric version",
                    token.op, token.value
                ));
            }
            check_literal(token.value)?;
            set.push(Comparator {
                literal: token.value.to_owned(),
                ..Comparator::new(Op::Literal, Version::default())
            });
            continue;
        };
        set.extend(
            expand(token.op, &partial)
                .into_iter()
                .map(|mut comparator| {
                    if comparator.op == Op::Equal {
                        token.value.clone_into(&mut comparator.literal);
                    }
                    comparator
                }),
        );
    }
    let count = |matching: fn(Op) -> bool| set.iter().filter(|c| matching(c.op)).count();
    let exact = count(|op| matches!(op, Op::Equal | Op::Literal));
    if exact > 1 || (exact == 1 && set.len() > 1 && count(|op| op == Op::Literal) > 0) {
        return Err(format!(
            "'{}' combines multiple exact versions (use '||' to separate versions)",
            trim(text)
        ));
    }
    Ok(set)
}

impl VersionRange {
    pub(super) fn parse(text: &str) -> Result<Self, String> {
        if text.len() > MAX_EXPRESSION {
            return Err("expression is too long".to_owned());
        }
        if trim(text).is_empty() {
            return Err("no affected versions specified (use '*' for all versions)".to_owned());
        }
        if text
            .split(|c| c != '|')
            .any(|bars| !bars.is_empty() && bars.len() != 2)
        {
            return Err("unexpected '|' (use '||' to separate versions)".to_owned());
        }
        let mut sets = Vec::new();
        for part in text.split("||") {
            if trim(part).is_empty() {
                return Err("empty alternative in '||' expression".to_owned());
            }
            sets.push(comparator_set(part)?);
            if sets.iter().map(Vec::len).sum::<usize>() > MAX_COMPARATORS {
                return Err("too many comparators".to_owned());
            }
        }
        Ok(Self(sets))
    }

    pub(super) fn matches_all(&self) -> bool {
        self.0
            .iter()
            .any(|set| set.iter().all(|comparator| comparator.op == Op::Any))
    }

    pub(super) fn matches(&self, version: Option<&str>) -> Match {
        if self.matches_all() {
            return Match::Affected;
        }
        let Some(raw) = version.map(trim).filter(|version| !version.is_empty()) else {
            return Match::Unknown;
        };
        let (version, ambiguous) = loose_version(raw);
        let mut result = Match::NotAffected;
        for set in &self.0 {
            let mut decision = Match::Affected;
            for comparator in set {
                match comparator_match(comparator, raw, version.as_ref(), ambiguous) {
                    Match::NotAffected => {
                        decision = Match::NotAffected;
                        break;
                    }
                    Match::Unknown => decision = Match::Unknown,
                    Match::Affected => {}
                }
            }
            match decision {
                Match::Affected => return Match::Affected,
                Match::Unknown => result = Match::Unknown,
                Match::NotAffected => {}
            }
        }
        result
    }
}

fn comparator_match(
    comparator: &Comparator,
    raw: &str,
    version: Option<&Version>,
    ambiguous: bool,
) -> Match {
    let result = comparator.matches(raw, version);
    let Some(version) =
        version.filter(|_| ambiguous && !matches!(comparator.op, Op::Any | Op::Literal))
    else {
        return result;
    };
    let release = Version {
        components: version.components.clone(),
        prerelease: Vec::new(),
    };
    let mut patched = release.clone();
    let width = patched
        .components
        .len()
        .max(comparator.version.components.len());
    patched.components.resize(width, 0);
    patched.components.push(1);
    if [release, patched]
        .iter()
        .any(|version| comparator.matches(raw, Some(version)) != result)
    {
        return Match::Unknown;
    }
    result
}

fn resource_version(text: &str) -> Option<Version> {
    if let Some(version) = Version::parse(text) {
        return Some(version);
    }
    if is_hash(text) {
        return None;
    }
    let text = strip_version_prefix(text);
    let bytes = text.as_bytes();
    let digit = |index: usize| bytes.get(index).is_some_and(u8::is_ascii_digit);
    let mut end = 0;
    while digit(end) || (bytes.get(end) == Some(&b'.') && digit(end + 1)) {
        end += 1;
    }
    let (core, suffix) = text.split_at(end);
    if core.is_empty()
        || (!core.contains('.') && suffix.starts_with(|c: char| c.is_ascii_alphanumeric()))
    {
        return None;
    }
    let mut version = Version::parse(core)?;
    version.prerelease = suffix
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|identifier| !identifier.is_empty())
        .map(str::to_owned)
        .collect();
    Some(version)
}

fn is_prerelease_tag(identifier: &str) -> bool {
    let name = identifier.trim_end_matches(|c: char| c.is_ascii_digit());
    PRERELEASE_TAGS
        .iter()
        .any(|tag| tag.eq_ignore_ascii_case(name))
}

fn loose_version(text: &str) -> (Option<Version>, bool) {
    let version = resource_version(text);
    let ambiguous = version.as_ref().is_some_and(|version| {
        let numeric_prerelease = Version::parse(text).is_some()
            && version.prerelease.first().is_some_and(|first| first == "0")
            && version
                .prerelease
                .iter()
                .all(|identifier| identifier.bytes().all(|byte| byte.is_ascii_digit()));
        !numeric_prerelease
            && version
                .prerelease
                .first()
                .is_some_and(|first| !is_prerelease_tag(first))
    });
    (version, ambiguous)
}

pub(super) fn strip_archive_suffix(name: &str) -> &str {
    for suffix in ["-main", "-master"] {
        if let Some(name) = name
            .strip_suffix(suffix)
            .filter(|stripped| !stripped.is_empty())
        {
            return name;
        }
    }
    if let Some((stripped, tail)) = name.rsplit_once('-') {
        let tail = strip_version_prefix(tail);
        if !stripped.is_empty()
            && tail.starts_with(|c: char| c.is_ascii_digit())
            && tail.contains('.')
            && Version::parse(tail).is_some()
        {
            return stripped;
        }
    }
    name
}

#[cfg(test)]
mod tests;
