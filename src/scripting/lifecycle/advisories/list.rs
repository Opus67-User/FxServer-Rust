use std::{cmp::Reverse, collections::BTreeSet};

use serde_json::Value;

use super::range::{MAX_EXPRESSION, Match, VersionRange, strip_archive_suffix, trim};

const MAX_ADVISORIES: usize = 10_000;
const MAX_NAME: usize = 256;
const MAX_SUMMARY: usize = 1024;
const MAX_LINK: usize = 512;
const DAY: i64 = 24 * 60 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Severity {
    Unknown,
    Low,
    Medium,
    High,
    Critical,
}

#[derive(Debug)]
pub(super) struct Advisory {
    pub(super) id: String,
    pub(super) resource: String,
    pub(super) affected_versions: String,
    pub(super) range: Option<VersionRange>,
    pub(super) summary: String,
    pub(super) link: String,
    pub(super) severity: Severity,
    pub(super) created_at: String,
    pub(super) updated_at: String,
    pub(super) block_at: String,
    pub(super) created: Option<i64>,
    pub(super) explicit_block: Option<i64>,
}

#[derive(Debug, Default)]
pub(super) struct Advisories {
    pub(super) list: Vec<Advisory>,
    pub(super) warnings: Vec<String>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Resource {
    pub(super) name: String,
    pub(super) aliases: Vec<String>,
    pub(super) version: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reason {
    AllVersions,
    VersionAffected,
    VersionMissing,
    VersionIncomparable,
    InvalidRange,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Found<'a> {
    pub(super) advisory: &'a Advisory,
    pub(super) affected: bool,
    pub(super) reason: Reason,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Block<'a> {
    pub(super) advisory: &'a Advisory,
    pub(super) time: i64,
    pub(super) active: bool,
}

impl Severity {
    fn parse(text: &str) -> Self {
        match trim(text).to_ascii_lowercase().as_str() {
            "low" => Self::Low,
            "medium" | "moderate" => Self::Medium,
            "high" => Self::High,
            "critical" => Self::Critical,
            _ => Self::Unknown,
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Critical => "critical",
        }
    }

    pub(super) fn label(self) -> String {
        match self {
            Self::Unknown => "ADVISORY".to_owned(),
            severity => severity.name().to_ascii_uppercase(),
        }
    }

    pub(super) fn color(self) -> &'static str {
        match self {
            Self::Critical | Self::High => "^1",
            Self::Medium | Self::Unknown => "^3",
            Self::Low => "^5",
        }
    }
}

impl Advisory {
    pub(super) fn key(&self) -> String {
        if !self.id.is_empty() {
            return format!("id:{}:{}:{}", self.id, self.updated_at, self.block_at);
        }
        format!(
            "{}|{}|{}|{}|{}|{}",
            self.resource.to_ascii_lowercase(),
            self.affected_versions,
            self.severity.name(),
            self.created_at,
            self.updated_at,
            self.block_at
        )
    }

    pub(super) fn block_time(&self) -> Option<i64> {
        let delay = match self.severity {
            Severity::Critical => 7 * DAY,
            Severity::High => 30 * DAY,
            _ => return None,
        };
        self.explicit_block
            .or_else(|| Some(self.created?.saturating_add(delay)))
    }

    fn applies_to(&self, resource: &Resource) -> Option<(bool, Reason)> {
        let Some(range) = &self.range else {
            return Some((false, Reason::InvalidRange));
        };
        if range.matches_all() {
            return Some((true, Reason::AllVersions));
        }
        match range.matches(resource.version.as_deref()) {
            Match::NotAffected => None,
            Match::Affected => Some((true, Reason::VersionAffected)),
            Match::Unknown if resource.version.is_none() => Some((false, Reason::VersionMissing)),
            Match::Unknown => Some((false, Reason::VersionIncomparable)),
        }
    }
}

impl Resource {
    fn keys(&self) -> BTreeSet<String> {
        std::iter::once(self.name.as_str())
            .chain(self.aliases.iter().map(|alias| trim(alias)))
            .filter(|name| !name.is_empty())
            .flat_map(|name| {
                let name = name.to_ascii_lowercase();
                [strip_archive_suffix(&name).to_owned(), name]
            })
            .collect()
    }
}

impl Advisories {
    pub(super) fn matches(&self, resource: &Resource) -> Vec<Found<'_>> {
        let keys = resource.keys();
        let mut found: Vec<_> = self
            .list
            .iter()
            .filter(|advisory| keys.contains(&advisory.resource.to_ascii_lowercase()))
            .filter_map(|advisory| {
                let (affected, reason) = advisory.applies_to(resource)?;
                Some(Found {
                    advisory,
                    affected,
                    reason,
                })
            })
            .collect();
        found.sort_by_key(|found| Reverse((found.affected, found.advisory.severity)));
        found
    }

    pub(super) fn parse(text: &str) -> Result<Self, String> {
        let document: Value =
            serde_json::from_str(text).map_err(|error| format!("invalid JSON: {error}"))?;
        let entries = match &document {
            Value::Array(entries) => entries,
            Value::Object(fields) => match fields.get("advisories") {
                Some(Value::Array(entries)) => entries,
                Some(Value::Null) => return Ok(Self::default()),
                Some(_) => return Err("'advisories' is not an array".to_owned()),
                None => return Err("response is missing the 'advisories' field".to_owned()),
            },
            _ => return Err("response is not a JSON object".to_owned()),
        };
        let mut result = Self::default();
        for (index, entry) in entries.iter().enumerate() {
            if result.list.len() >= MAX_ADVISORIES {
                result.warnings.push(format!(
                    "too many advisories, ignoring everything after the first {MAX_ADVISORIES}"
                ));
                break;
            }
            match parse_entry(entry, &mut result.warnings) {
                Ok(advisory) => result.list.push(advisory),
                Err(problem) => result.warnings.push(format!("advisory #{index} {problem}")),
            }
        }
        Ok(result)
    }
}

fn parse_entry(entry: &Value, warnings: &mut Vec<String>) -> Result<Advisory, &'static str> {
    if !entry.is_object() {
        return Err("is not an object");
    }
    let field = |name: &str| match entry.get(name) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => String::new(),
    };
    let resource = trim(&field("resource_name")).to_owned();
    if resource.is_empty() {
        return Err("has no resource_name");
    }
    if resource.len() > MAX_NAME
        || resource.contains(' ')
        || sanitize(&resource, MAX_NAME) != resource
    {
        return Err("has an invalid resource_name");
    }
    let mut warn = |problem: String| warnings.push(format!("advisory for {resource} {problem}"));

    let created_at = sanitize(&field("created_at"), 64);
    let created = timestamp(&created_at);
    if !created_at.is_empty() && created.is_none() {
        warn(format!("has an invalid created_at '{created_at}'"));
    }
    let block_at = sanitize(&field("block_at"), 64);
    let explicit_block = timestamp(&block_at);
    if !block_at.is_empty() && explicit_block.is_none() {
        warn(format!("has an invalid block_at '{block_at}'"));
    }

    let affected = affected_versions(entry.get("affected_versions"));
    let affected_versions = affected
        .as_deref()
        .map(|text| sanitize(text, MAX_EXPRESSION))
        .unwrap_or_default();
    let range = affected
        .map_err(str::to_owned)
        .and_then(|text| VersionRange::parse(&text));
    if let Err(error) = &range {
        warn(format!(
            "has invalid affected_versions '{affected_versions}': {}",
            sanitize(error, MAX_EXPRESSION)
        ));
    }

    let mut link = trim(&field("link")).to_owned();
    if !link.is_empty() && !valid_link(&link) {
        warn("has an invalid link".to_owned());
        link.clear();
    }
    Ok(Advisory {
        id: sanitize(&field("id"), 64),
        summary: sanitize(&field("summary"), MAX_SUMMARY),
        severity: Severity::parse(&field("severity")),
        updated_at: sanitize(&field("updated_at"), 64),
        resource,
        affected_versions,
        range: range.ok(),
        link,
        created_at,
        block_at,
        created,
        explicit_block,
    })
}

fn affected_versions(value: Option<&Value>) -> Result<String, &'static str> {
    const INVALID: &str = "affected_versions has an invalid type";
    match value {
        None | Some(Value::Null) => Err("affected_versions is missing (use '*' for all versions)"),
        Some(Value::String(text)) => Ok(text.clone()),
        Some(Value::Number(number)) => Ok(number.to_string()),
        Some(Value::Array(pieces)) => Ok(pieces
            .iter()
            .map(|piece| piece.as_str().map(trim).ok_or(INVALID))
            .filter(|piece| piece != &Ok(""))
            .collect::<Result<Vec<_>, _>>()?
            .join(" || ")),
        Some(_) => Err(INVALID),
    }
}

fn valid_link(link: &str) -> bool {
    let lower = link.to_ascii_lowercase();
    (lower.starts_with("https://") || lower.starts_with("http://"))
        && link.len() <= MAX_LINK
        && link
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && byte != b'^')
}

pub(super) fn block<'a>(found: &[Found<'a>], now: i64) -> Option<Block<'a>> {
    found
        .iter()
        .filter(|found| found.affected)
        .filter_map(|found| {
            let time = found.advisory.block_time()?;
            Some(Block {
                advisory: found.advisory,
                time,
                active: now >= time,
            })
        })
        .min_by_key(|block| (!block.active, block.time))
}

pub(super) fn days_until(time: i64, now: i64) -> u64 {
    if time <= now {
        return 0;
    }
    time.abs_diff(now).div_ceil(DAY as u64)
}

pub(super) fn sanitize(text: &str, limit: usize) -> String {
    let mut output = String::new();
    for character in text.chars() {
        let control = matches!(character, '\0'..='\x1f' | '\x7f');
        if character.is_ascii_digit() && output.ends_with('^') {
            output.pop();
        } else if matches!(character, '\u{80}'..='\u{9f}') {
            continue;
        } else if control || character == ' ' {
            if !output.is_empty() && !output.ends_with(' ') {
                output.push(' ');
            }
        } else {
            output.push(character);
        }
    }
    output.truncate(trim(&output).len());
    if output.len() > limit {
        output.truncate(output.floor_char_boundary(limit));
        output.truncate(trim(&output).len());
        output.push_str("...");
    }
    output
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let of_era = days.rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let shifted = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    (year + era * 400 + i64::from(month <= 2), month, day)
}

pub(super) fn timestamp(text: &str) -> Option<i64> {
    struct Digits<'a>(&'a [u8]);
    impl Digits<'_> {
        fn number(&mut self, width: usize) -> Option<i64> {
            let (digits, rest) = self.0.split_at_checked(width)?;
            self.0 = rest;
            digits.iter().try_fold(0, |value, digit| {
                digit
                    .is_ascii_digit()
                    .then(|| value * 10 + i64::from(digit - b'0'))
            })
        }

        fn take(&mut self, wanted: &[u8]) -> Option<u8> {
            let (&first, rest) = self.0.split_first()?;
            wanted.contains(&first).then(|| {
                self.0 = rest;
                first
            })
        }
    }

    let text = trim(text);
    if text.len() > 64 {
        return None;
    }
    let mut input = Digits(text.as_bytes());
    let year = input.number(4)?;
    input.take(b"-")?;
    let month = input.number(2)?;
    input.take(b"-")?;
    let day = input.number(2)?;
    let (mut hour, mut minute, mut second, mut offset) = (0, 0, 0, 0);
    if input.take(b"Tt ").is_some() {
        hour = input.number(2)?;
        input.take(b":")?;
        minute = input.number(2)?;
        if input.take(b":").is_some() {
            second = input.number(2)?;
            if input.take(b".,").is_some() {
                input.number(1)?;
                while input.take(b"0123456789").is_some() {}
            }
        }
        if let Some(sign) = input.take(b"+-") {
            let hours = input.number(2)?;
            let minutes = if input.take(b":").is_some() || !input.0.is_empty() {
                input.number(2)?
            } else {
                0
            };
            if hours > 23 || minutes > 59 {
                return None;
            }
            offset = (hours * 60 + minutes) * if sign == b'-' { -60 } else { 60 };
        } else {
            input.take(b"Zz");
        }
    }
    if !input.0.is_empty()
        || year < 1970
        || !(1..=12).contains(&month)
        || !(1..=days_in_month(year, month)).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let time = (hour * 60 + minute) * 60 + second.min(59);
    Some(days_from_civil(year, month, day) * DAY + time - offset)
}

pub(super) fn format_timestamp(time: i64) -> String {
    if !(timestamp_limit(1400)..timestamp_limit(10_000)).contains(&time) {
        return format!("unix time {time}");
    }
    let (year, month, day) = civil_from_days(time.div_euclid(DAY));
    let minutes = time.rem_euclid(DAY) / 60;
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        minutes / 60,
        minutes % 60
    )
}

fn timestamp_limit(year: i64) -> i64 {
    days_from_civil(year, 1, 1) * DAY
}

#[cfg(test)]
mod tests;
