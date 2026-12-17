use std::collections::{BTreeSet, HashMap};

use crate::config::{SharedStartupState, StartupState, console_decimal};

use super::Manifest;

const REFERENCE_SERVER_BUILD: i32 = 38790;
const REDM_WARNING: &str = "I acknowledge that this is a prerelease build of RedM, and I am aware my resources *will* become incompatible once RedM ships.";
const NO_DETAILS: &str = "no details specified";

pub(in crate::scripting) struct Admission {
    onesync: bool,
    state: SharedStartupState,
    native_supported: fn(u64) -> bool,
}

impl Admission {
    pub(in crate::scripting) fn new(
        onesync: bool,
        state: &SharedStartupState,
        native_supported: fn(u64) -> bool,
    ) -> Self {
        Self {
            onesync,
            state: state.clone(),
            native_supported,
        }
    }

    pub(in crate::scripting) fn manifest_errors(
        &self,
        name: &str,
        metadata: &Manifest,
    ) -> Vec<String> {
        let current = StartupState::read(&self.state).game_name();
        if metadata.entries(b"is_cfxv2").is_empty() {
            if current == "rdr3" {
                return vec![format!(
                    "Resource {name} is not using CitizenFXv2 manifest. This is not allowed for the current game ({current})."
                )];
            }
            return Vec::new();
        }

        let games = metadata.entries(b"game");
        let common = games.iter().any(|game| game == b"common");
        let supported = games.iter().any(|game| game == current.as_bytes());
        let mut errors = Vec::new();
        if common && supported {
            errors.push(format!(
                "Resource {name} specifies both `common` and a specific game. This is considered ill-formed."
            ));
        } else if !common && !supported {
            errors.push(format!(
                "Resource {name} does not support the current game ({current})."
            ));
        }
        let version = metadata.entries(b"fx_version").first().map(Vec::as_slice);
        if !matches!(version, Some(b"adamant" | b"bodacious" | b"cerulean")) {
            errors.push(format!(
                "Resource {name} does not specify an `fx_version` in fxmanifest.lua."
            ));
        }
        if current == "rdr3"
            && supported
            && metadata.entries(b"rdr3_warning").first().map(Vec::as_slice)
                != Some(REDM_WARNING.as_bytes())
        {
            errors.push(format!("Resource {name} does not contain the RedM pre-release warning in fxmanifest.lua.\nPlease add ^2rdr3_warning '{REDM_WARNING}'^3 to fxmanifest.lua in this resource."));
        }
        errors
    }

    pub(in crate::scripting) fn dependency<'a>(
        &self,
        entry: &'a [u8],
    ) -> Result<Option<&'a str>, String> {
        let entry = std::str::from_utf8(entry).map_err(|_| {
            if entry.starts_with(b"/") {
                "constraint syntax error".to_owned()
            } else {
                format!("invalid dependency name {}", String::from_utf8_lossy(entry))
            }
        })?;
        let Some(constraint) = entry.strip_prefix('/') else {
            return Ok(Some(entry));
        };
        let (key, value) = match constraint.split_once(':') {
            Some((key, value)) if valid_constraint_part(key) && valid_constraint_part(value) => {
                (key, Some(value))
            }
            None if valid_constraint_part(constraint) => (constraint, None),
            _ => return Err("constraint syntax error".to_owned()),
        };
        let error = match (key, value) {
            ("server", value) => {
                let minimum = value
                    .and_then(|value| console_decimal(value.as_bytes()))
                    .unwrap_or_default();
                if minimum <= REFERENCE_SERVER_BUILD {
                    return Ok(None);
                }
                return Err(format!("server needs to be {minimum} or higher"));
            }
            ("assetpacks", None) => return Ok(None),
            ("onesync", _) if self.onesync => return Ok(None),
            ("onesync", _) => "OneSync needs to be enabled".to_owned(),
            ("gameBuild", value) => {
                let current =
                    game_build(&StartupState::read(&self.state).text_convar("sv_enforceGameBuild"));
                match (value.and_then(game_build), current) {
                    (Some(minimum), Some(current)) if current != 0 && current >= minimum => {
                        return Ok(None);
                    }
                    (Some(minimum), Some(current)) if current != 0 => format!(
                        "sv_enforceGameBuild needs to be at least {minimum} (current is {current})"
                    ),
                    _ => NO_DETAILS.to_owned(),
                }
            }
            ("native", value) => match value.and_then(native_hash) {
                Some(hash) if (self.native_supported)(hash) => return Ok(None),
                Some(hash) => format!("native 0x{hash:X} isn't supported"),
                None => NO_DETAILS.to_owned(),
            },
            _ => return Err(format!("constraint '{key}' is unknown")),
        };
        Err(match value {
            Some(value) => format!("{key}({value}): ^1{error}^7"),
            None => format!("{key}: ^1{error}^7"),
        })
    }
}

fn valid_constraint_part(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'_' | b'-'))
}

fn game_build(value: &str) -> Option<i32> {
    if let Ok(number) = value.parse::<i32>()
        && number.to_string() == value
    {
        return Some(number);
    }
    let shorthand;
    let value = if value.starts_with("xm") && value.len() == 4 {
        shorthand = format!("christmas20{}", &value[2..]);
        &shorthand
    } else if value.starts_with('h') && value.len() == 2 {
        shorthand = format!("heist{}", &value[1..]);
        &shorthand
    } else {
        value
    };
    let value = value.strip_prefix("mp").unwrap_or(value);
    match value.to_ascii_lowercase().as_str() {
        "christmas2018" => Some(1604),
        "sum" => Some(2060),
        "heist4" => Some(2189),
        "tuner" => Some(2372),
        "security" => Some(2545),
        "g9ec" => Some(2612),
        "sum2" => Some(2699),
        "christmas3" => Some(2802),
        "2023_01" => Some(2944),
        "2023_02" => Some(3095),
        "2024_01" => Some(3258),
        "2024_02" => Some(3407),
        "2025_01" => Some(3570),
        "2025_02" => Some(3751),
        "2026_patch_01" => Some(3788),
        "2026_01" => Some(3889),
        _ => None,
    }
}

fn native_hash(value: &str) -> Option<u64> {
    let number = value
        .strip_prefix("0x")
        .filter(|number| !number.is_empty())?;
    let (number, negative) = number
        .strip_prefix('-')
        .map_or((number, false), |number| (number, true));
    let number = number
        .strip_prefix("0x")
        .or_else(|| number.strip_prefix("0X"))
        .unwrap_or(number);
    let digits = number.bytes().take_while(u8::is_ascii_hexdigit).count();
    if digits == 0 {
        return Some(0);
    }
    let Ok(hash) = u64::from_str_radix(&number[..digits], 16) else {
        return Some(u64::MAX);
    };
    Some(if negative { hash.wrapping_neg() } else { hash })
}

#[derive(Default)]
struct DependencyIndex {
    dependants: HashMap<String, BTreeSet<String>>,
    providers: HashMap<String, BTreeSet<String>>,
}

impl DependencyIndex {
    fn record(&mut self, provider: &str, dependant: &str) {
        if provider != dependant
            && self
                .dependants
                .entry(provider.to_owned())
                .or_default()
                .insert(dependant.to_owned())
        {
            self.providers
                .entry(dependant.to_owned())
                .or_default()
                .insert(provider.to_owned());
        }
    }

    fn take(&mut self, provider: &str) -> Vec<String> {
        let Some(dependants) = self.dependants.remove(provider) else {
            return Vec::new();
        };
        for dependant in &dependants {
            Self::unlink(&mut self.providers, dependant, provider);
        }
        dependants.into_iter().collect()
    }

    fn remove(&mut self, dependant: &str) {
        if let Some(providers) = self.providers.remove(dependant) {
            for provider in providers {
                Self::unlink(&mut self.dependants, &provider, dependant);
            }
        }
    }

    fn unlink(index: &mut HashMap<String, BTreeSet<String>>, key: &str, value: &str) {
        if let Some(names) = index.get_mut(key) {
            names.remove(value);
            if names.is_empty() {
                index.remove(key);
            }
        }
    }
}

#[derive(Default)]
pub(in crate::scripting) struct Dependencies {
    active: DependencyIndex,
    pending: DependencyIndex,
}

impl Dependencies {
    pub(in crate::scripting) fn record(&mut self, provider: &str, dependant: &str) {
        self.active.record(provider, dependant);
    }

    pub(in crate::scripting) fn record_pending(&mut self, provider: &str, dependant: &str) {
        self.pending.record(provider, dependant);
    }

    pub(in crate::scripting) fn any_dependant(
        &self,
        provider: &str,
        mut matches: impl FnMut(&str) -> bool,
    ) -> bool {
        let mut seen = std::collections::HashSet::from([provider]);
        let mut pending = vec![provider];
        while let Some(name) = pending.pop() {
            for dependant in self.active.dependants.get(name).into_iter().flatten() {
                if seen.insert(dependant.as_str()) {
                    if matches(dependant) {
                        return true;
                    }
                    pending.push(dependant);
                }
            }
        }
        false
    }

    pub(in crate::scripting) fn take_dependants(&mut self, provider: &str) -> Vec<String> {
        self.active.take(provider)
    }

    pub(in crate::scripting) fn take_pending(&mut self, provider: &str) -> Vec<String> {
        self.pending.take(provider)
    }

    pub(in crate::scripting) fn remove_dependant(&mut self, name: &str) {
        self.active.remove(name);
    }

    pub(in crate::scripting) fn remove_pending(&mut self, name: &str) {
        self.pending.remove(name);
    }
}

#[cfg(test)]
mod tests {
    use crate::config::ServerConfig;
    use std::fs;

    use anyhow::Result;

    use super::*;
    use crate::scripting::{manifest, natives::supports_hash};
    #[test]
    fn redm_requires_v2_and_the_first_warning_for_explicit_support() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let config: ServerConfig = toml::from_str("[convars]\ngamename = 'rdr3'")?;
        let admission = Admission::new(false, &StartupState::new(&config), supports_hash);
        let path = directory.path().join("fxmanifest.lua");
        let check = |body: &str| -> Result<Vec<String>> {
            fs::write(&path, format!("fx_version 'cerulean'\n{body}"))?;
            Ok(admission.manifest_errors("probe", &manifest::read(&path)?))
        };
        assert!(check("game 'common'")?.is_empty());
        assert!(check("game 'gta5'")?[0].contains("current game (rdr3)"));
        assert!(check("game 'rdr3'")?[0].contains(REDM_WARNING));
        assert!(
            check(&format!(
                "games {{'gta5', 'rdr3'}}\nrdr3_warning '{REDM_WARNING}'"
            ))?
            .is_empty()
        );
        assert_eq!(
            check(&format!(
                "games {{'common', 'rdr3'}}\nrdr3_warning 'bad'\nrdr3_warning '{REDM_WARNING}'"
            ))?
            .len(),
            2
        );
        let legacy = directory.path().join("__resource.lua");
        fs::write(&legacy, "game 'rdr3'")?;
        assert!(
            admission.manifest_errors("probe", &manifest::read(&legacy)?)[0]
                .contains("CitizenFXv2")
        );
        Ok(())
    }

    #[test]
    fn validates_current_game_and_fxv2_version_without_filtering_discovery() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let config = ServerConfig::default();
        let admission = Admission::new(
            config.local_onesync,
            &StartupState::new(&config),
            supports_hash,
        );
        for (contents, expected) in [
            ("fx_version 'adamant'\ngame 'gta5'", vec![]),
            ("fx_version 'bodacious'\ngame 'common'", vec![]),
            ("fx_version 'cerulean'\ngames {'rdr3', 'gta5'}", vec![]),
            ("fx_version 'cerulean'\ngames {'common', 'rdr3'}", vec![]),
            (
                "fx_version 'cerulean'\ngames {'common', 'gta5'}",
                vec![
                    "Resource probe specifies both `common` and a specific game. This is considered ill-formed.",
                ],
            ),
            (
                "fx_version 'unknown'\ngame 'rdr3'",
                vec![
                    "Resource probe does not support the current game (gta5).",
                    "Resource probe does not specify an `fx_version` in fxmanifest.lua.",
                ],
            ),
            (
                "game 'gta5'",
                vec!["Resource probe does not specify an `fx_version` in fxmanifest.lua."],
            ),
            (
                "fx_version 'cerulean'",
                vec!["Resource probe does not support the current game (gta5)."],
            ),
        ] {
            let path = directory.path().join("fxmanifest.lua");
            fs::write(&path, contents)?;
            assert_eq!(
                admission.manifest_errors("probe", &manifest::read(&path)?),
                expected
            );
        }

        let legacy = directory.path().join("__resource.lua");
        fs::write(&legacy, "game 'rdr3'")?;
        assert!(
            admission
                .manifest_errors("probe", &manifest::read(&legacy)?)
                .is_empty()
        );
        Ok(())
    }

    #[test]
    fn checks_server_onesync_build_and_native_constraints() {
        let mut config = ServerConfig::default();
        let state = StartupState::new(&config);
        let admission = Admission::new(config.local_onesync, &state, supports_hash);
        for (entry, expected) in [
            ("provider_alias", Ok(Some("provider_alias"))),
            ("/server", Ok(None)),
            ("/server:38790", Ok(None)),
            ("/server:38791", Err("server needs to be 38791 or higher")),
            ("/onesync", Err("onesync: ^1OneSync needs to be enabled^7")),
            ("/gameBuild:mp2026_01", Ok(None)),
            (
                "/gameBuild:3890",
                Err(
                    "gameBuild(3890): ^1sv_enforceGameBuild needs to be at least 3890 (current is 3889)^7",
                ),
            ),
            (
                "/gameBuild:unknown",
                Err("gameBuild(unknown): ^1no details specified^7"),
            ),
            ("/native:0x98EFF6F1", Ok(None)),
            ("/native:0x98efF6f1-suffix", Ok(None)),
            (
                "/native:0xdeadbeef",
                Err("native(0xdeadbeef): ^1native 0xDEADBEEF isn't supported^7"),
            ),
            (
                "/native:0X98EFF6F1",
                Err("native(0X98EFF6F1): ^1no details specified^7"),
            ),
            ("/server:", Err("constraint syntax error")),
            ("/Server:100", Err("constraint 'Server' is unknown")),
        ] {
            assert_eq!(
                admission.dependency(entry.as_bytes()),
                expected.map_err(str::to_owned),
                "{entry}"
            );
        }

        config.local_onesync = true;
        assert_eq!(
            Admission::new(config.local_onesync, &state, supports_hash).dependency(b"/onesync"),
            Ok(None)
        );
        StartupState::write(&state).set_convar(b"sv_enforceGameBuild", b"h4");
        assert_eq!(admission.dependency(b"/gameBuild:2189"), Ok(None));
        assert!(admission.dependency(b"/gameBuild:2190").is_err());
    }

    #[test]
    fn reads_dependency_forms_and_tracks_resolved_names_in_stock_order() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let path = directory.path().join("fxmanifest.lua");
        fs::write(
            &path,
            "dependencies { 'two', 'three' }\ndependency 'one'\nprovide 'alias'",
        )?;
        let metadata = manifest::read(&path)?;
        assert_eq!(
            metadata.dependencies().collect::<Vec<_>>(),
            [b"one".as_slice(), b"two".as_slice(), b"three".as_slice()]
        );

        let mut dependencies = Dependencies::default();
        dependencies.record("actual_provider", "zulu");
        dependencies.record("actual_provider", "alfa");
        dependencies.record("actual_provider", "alfa");
        dependencies.record("actual_provider", "former_dependant");
        dependencies.record("actual_provider", "actual_provider");
        dependencies.record_pending("actual_provider", "waiting");
        dependencies.record_pending("another_provider", "former_dependant");
        dependencies.record_pending("another_provider", "explicitly_stopped");
        dependencies.remove_dependant("former_dependant");
        dependencies.remove_pending("explicitly_stopped");
        assert!(dependencies.take_dependants("alias").is_empty());
        assert_eq!(
            dependencies.take_dependants("actual_provider"),
            ["alfa", "zulu"]
        );
        assert!(dependencies.take_dependants("actual_provider").is_empty());
        assert_eq!(dependencies.take_pending("actual_provider"), ["waiting"]);
        assert_eq!(
            dependencies.take_pending("another_provider"),
            ["former_dependant"]
        );
        Ok(())
    }
}

#[cfg(test)]
#[path = "dependency_pair_tests.rs"]
mod dependency_pair_tests;
