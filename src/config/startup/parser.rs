use serde::de::IgnoredAny;

use super::{
    Command, ConsoleInput, ConvarMode, PlayersToken, ResourceCommand, StartupCommand,
    private_convar,
};
use crate::config::VOICE_ADMIN_PASSWORD;

pub(super) fn license_arguments(name: &str, args: &[&str]) -> Option<usize> {
    let (key, count) = if ["set", "seta", "sets", "setr"]
        .iter()
        .any(|verb| name.eq_ignore_ascii_case(verb))
    {
        (*args.first()?, 2)
    } else {
        (name, 1)
    };
    (args.len() >= count && key.eq_ignore_ascii_case("sv_licenseKey")).then_some(count)
}

pub(super) fn parse_command(name: &str, args: &[&str], raw: Option<&str>) -> Option<Command> {
    if let Some(count) = license_arguments(name, args) {
        return Some(Command::License(args[count - 1].to_owned().into()));
    }
    let mut lower = name.to_ascii_lowercase();
    if lower == "seta" {
        lower = "set".into();
    }
    if let ("set", [key, secret]) = (lower.as_str(), args)
        && key.eq_ignore_ascii_case("sv_tebexSecret")
    {
        return Some(Command::Tebex((*secret).to_owned().into()));
    }
    if let ("set", [name, value]) = (lower.as_str(), args)
        && name.eq_ignore_ascii_case("rcon_password")
    {
        return Some(Command::Action(StartupCommand::RconPassword(
            PlayersToken::new(value),
        )));
    }
    if let ("set", &[name, value]) | (name, &[value]) = (lower.as_str(), args)
        && name.eq_ignore_ascii_case(VOICE_ADMIN_PASSWORD)
    {
        return Some(Command::Action(StartupCommand::VoiceAdminPassword(
            PlayersToken::new(value),
        )));
    }
    if let ("set", [name, value]) = (lower.as_str(), args)
        && name.eq_ignore_ascii_case("sv_playersToken")
    {
        return Some(Command::Action(StartupCommand::PlayersToken(
            PlayersToken::new(value),
        )));
    }
    if let ("set", [name, value]) = (lower.as_str(), args)
        && let Some(field) = crate::metrics::Credentials::field(name)
    {
        return Some(Command::Action(StartupCommand::PerfCredentials(
            crate::metrics::CredentialUpdate::new(field, value),
        )));
    }
    if let ("set", [name, value]) = (lower.as_str(), args)
        && name.eq_ignore_ascii_case("sv_profileDataToken")
    {
        return Some(Command::Action(StartupCommand::ProfileToken(
            PlayersToken::new(value),
        )));
    }
    if let [value] = args
        && matches!(lower.as_str(), "sv_master1" | "sv_master2" | "sv_master3")
        && value.is_empty()
    {
        return Some(Command::Action(StartupCommand::Set {
            name: lower,
            value: (*value).to_owned(),
            mode: ConvarMode::Plain,
        }));
    }
    let (wanted, early) = match lower.as_str() {
        "set" | "setr" | "sets" => (2, true),
        "exec" => (1, true),
        "endpoint_add_tcp" | "endpoint_add_udp" => (1, false),
        command if let Some(count) = ResourceCommand::argument_count(command) => (count, false),
        _ => {
            if private_convar(name) {
                return None;
            }
            return Some(Command::Action(match args {
                [caller, operation, target] if lower == "add_filesystem_permission" => {
                    StartupCommand::FilePermission(
                        [caller, operation, target].map(|value| (*value).to_owned()),
                    )
                }
                [_] => StartupCommand::Assign(ConsoleInput::from_args(name, args, raw)),
                _ => StartupCommand::Console(ConsoleInput::from_args(name, args, raw)),
            }));
        }
    };
    if args.len() != wanted {
        return Some(Command::Action(StartupCommand::Notice {
            message: format!(
                "Argument count mismatch (passed {}, wanted {wanted})",
                args.len()
            ),
            early,
        }));
    }
    let action = match lower.as_str() {
        "exec" => return Some(Command::Exec(args[0].to_owned())),
        "endpoint_add_tcp" | "endpoint_add_udp" => StartupCommand::Endpoint {
            tcp: lower == "endpoint_add_tcp",
            address: args[0].to_owned(),
        },
        command if ResourceCommand::argument_count(command).is_some() => {
            StartupCommand::Console(ConsoleInput::from_args(name, args, raw))
        }
        _ if private_convar(args[0]) || args[0].contains('\0') => return None,
        _ => StartupCommand::Set {
            name: args[0].to_owned(),
            value: args[1].to_owned(),
            mode: match lower.as_str() {
                "sets" => ConvarMode::ServerInfo,
                "setr" => ConvarMode::Replicated,
                _ => ConvarMode::Plain,
            },
        },
    };
    Some(Command::Action(action))
}

fn json_prefix(text: &str) -> Option<usize> {
    if !text.starts_with(['[', '{']) {
        return None;
    }
    let mut values = serde_json::Deserializer::from_str(text).into_iter::<IgnoredAny>();
    values.next()?.ok()?;
    Some(values.byte_offset())
}

pub(super) fn split_commands(mut line: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        line = line.trim_start_matches(['\r', '\n']);
        if line.is_empty() {
            return None;
        }
        let mut quoted = false;
        let mut end = 0;
        while let Some(&next) = line.as_bytes().get(end) {
            if matches!(next, b'\r' | b'\n') {
                break;
            }
            if !quoted && (end == 0 || line.as_bytes()[end - 1] <= b' ') {
                let rest = &line[end..];
                if next == b'#' || rest.starts_with("//") {
                    end += rest.find(['\r', '\n']).unwrap_or(rest.len());
                    break;
                }
                if let Some(length) = json_prefix(rest) {
                    end += length;
                    continue;
                }
            }
            if next == b'"' && !(quoted && line.as_bytes()[end - 1] == b'\\') {
                quoted = !quoted;
            } else if next == b';' && !quoted {
                break;
            }
            end += 1;
        }
        let command = &line[..end];
        line = line.get(end + 1..).unwrap_or_default();
        Some(command)
    })
}

pub(super) fn tokenize(mut command: &str) -> Vec<String> {
    let mut args = Vec::new();
    loop {
        command = command.trim_start_matches(|c| c <= ' ');
        if command.is_empty() || command.starts_with("//") || command.starts_with('#') {
            return args;
        }
        if let Some(comment) = command.strip_prefix("/*") {
            let Some((_, rest)) = comment.split_once("*/") else {
                return args;
            };
            command = rest;
            continue;
        }
        if let Some(quoted) = command.strip_prefix('"') {
            let (argument, rest) = quoted_argument(quoted);
            args.push(argument);
            command = rest;
        } else {
            let end = json_prefix(command).unwrap_or_else(|| {
                command
                    .find(|c| c <= ' ' || c == '"')
                    .unwrap_or(command.len())
            });
            args.push(command[..end].to_owned());
            command = &command[end..];
        }
    }
}

fn quoted_argument(mut text: &str) -> (String, &str) {
    let mut value = String::new();
    while let Some((part, rest)) = text.split_once('"') {
        if let Some(unescaped) = part.strip_suffix('\\') {
            value.push_str(unescaped);
            value.push('"');
            text = rest;
        } else {
            value.push_str(part);
            return (value, rest);
        }
    }
    value.push_str(text);
    (value, "")
}
