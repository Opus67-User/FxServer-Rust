use anyhow::{Context, Result, ensure};
use serde_json::Value;

use crate::config::{SharedStartupState, StartupState, console_decimal_prefix};

pub(crate) fn process(
    bytes: &[u8],
    state: &SharedStartupState,
    started: impl Fn(&str) -> bool,
    mut print: impl FnMut(&str),
) -> Result<()> {
    let blob: Value = serde_json::from_slice(bytes)?;
    let notices = blob.as_object().context("expected a notice object")?;
    for (name, notice) in notices {
        let enabled = notice["enabled"]
            .as_bool()
            .context("expected a notice enabled flag")?;
        let matches =
            enabled && matches_rule(&notice["rule"], 0, &StartupState::read(state), &started)?;
        if matches && let Some(lines) = notice["notice_lines"].as_array() {
            print(&format!("^1-- [server notice: {name}]^7\n"));
            for line in lines {
                let line = line.as_str().context("expected a notice line string")?;
                print(&format!("{line}\n"));
            }
        }
    }
    Ok(())
}

fn matches_rule(
    rule: &Value,
    depth: u8,
    state: &StartupState,
    started: &impl Fn(&str) -> bool,
) -> Result<bool> {
    ensure!(
        depth < 10,
        "Maximum nesting level for notice rules was exceeded"
    );
    let Some(op) = rule["op"].as_str() else {
        return Ok(false);
    };
    match op {
        "And" | "Or" => {
            let Some(rules) = rule["rules"].as_array() else {
                return Ok(false);
            };
            let all = op == "And";
            for child in rules {
                if matches_rule(child, depth + 1, state, started)? != all {
                    return Ok(!all);
                }
            }
            Ok(all)
        }
        "Not" if rule["rule"].is_object() => {
            Ok(!matches_rule(&rule["rule"], depth + 1, state, started)?)
        }
        "Contains" if rule["type"] == "StartedResourceList" => {
            Ok(rule["data"].as_str().is_some_and(started))
        }
        _ if rule["type"] == "ConVar" => Ok(rule["key"]
            .as_str()
            .is_some_and(|key| compare_convar(op, state.convar(key.as_bytes()), &rule["data"]))),
        _ => Ok(false),
    }
}

fn compare_convar(op: &str, current: Option<&[u8]>, data: &Value) -> bool {
    if op == "NullOrEmpty" {
        return current.is_none_or(<[u8]>::is_empty);
    }
    let Some(current) = current else {
        return false;
    };
    if let Some(text) = data.as_str() {
        return match op {
            "Contains" => {
                text.is_empty()
                    || current
                        .windows(text.len())
                        .any(|part| part == text.as_bytes())
            }
            "Equals" => current == text.as_bytes(),
            _ => false,
        };
    }
    let Some(number) = data
        .as_i64()
        .map(|number| number as i32)
        .or_else(|| data.as_u64().map(|number| number as i32))
    else {
        return false;
    };
    let current = console_decimal_prefix(current).map_or(0, |digits| {
        digits.parse::<i32>().unwrap_or_else(|_| {
            if digits.starts_with('-') {
                i32::MIN
            } else {
                i32::MAX
            }
        })
    });
    match op {
        "Equals" => current == number,
        "GreaterThan" => current > number,
        "GreaterThanOrEquals" => current >= number,
        "LessThan" => current < number,
        "LessThanOrEquals" => current <= number,
        _ => false,
    }
}
