use std::collections::BTreeMap;

use super::Administration;
use crate::{
    config::{POOL_SIZES, StartupState, console_decimal_prefix},
    server::registration::download,
};

const FIVEM: &str = "https://gss.cfx-services.net/v1/public/pool-size-limits/fivem";
const REDM: &str = "https://gss.cfx-services.net/v1/public/pool-size-limits/redm";

type Sizes = BTreeMap<String, u32>;

#[derive(Default)]
pub(super) struct PoolSizes {
    limits: Option<(&'static str, Sizes)>,
    requests: Sizes,
}

fn amount(input: &str) -> Option<u32> {
    let digits = console_decimal_prefix(input.as_bytes())?;
    if let Some(magnitude) = digits.strip_prefix('-') {
        Some(magnitude.parse::<u64>().ok()?.wrapping_neg() as u32)
    } else {
        Some(digits.parse::<u64>().ok()? as u32)
    }
}

impl PoolSizes {
    fn validate(
        &mut self,
        url: &'static str,
        pool: &str,
        size: u32,
        fetch: impl FnOnce(&str) -> Option<Vec<u8>>,
    ) -> Result<(), String> {
        if self
            .limits
            .as_ref()
            .is_none_or(|(cached, _)| *cached != url)
        {
            self.limits = fetch(url)
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .map(|limits| (url, limits));
        }
        let Some((_, limits)) = &self.limits else {
            return Err("could not load pool size limits from cfx server, pool size changes can not be validated and therefore are not allowed".into());
        };
        let Some(limit) = limits.get(pool) else {
            return Err(format!("it is not allowed to change size of pool {pool}"));
        };
        if size > *limit {
            return Err(format!(
                "requested size increase {size} for pool {pool} exceeds allowed limit of {limit}"
            ));
        }
        Ok(())
    }
}

impl Administration {
    pub(super) fn increase_pool_size(&self, pool: &str, input: &str, caller: Option<&str>) {
        let Some(size) = amount(input) else {
            self.diagnostic(&format!("Could not convert argument 1 ({input}) to int\n"));
            return;
        };
        let url = if StartupState::read(&self.state)
            .text_convar("gamename")
            .eq_ignore_ascii_case("gta5")
        {
            FIVEM
        } else {
            REDM
        };
        let validation = self
            .pools
            .borrow_mut()
            .validate(url, pool, size, |url| download(url, None));
        if let Err(reason) = validation {
            if amount(&StartupState::read(&self.state).text_convar("moo")) != Some(31337) {
                self.diagnostic(&format!(
                    "Requested pool size increase is invalid: {reason}\n."
                ));
                return;
            }
            self.diagnostic(&format!("Pool size increase validation failed: {reason}. However the \"moo 31337\" is set, so the validation error will be ignored. Unexpected problems may occur. Only use it for debugging purposes. If pool size limits change is needed - reach out to CFX team.\n"));
        }
        let encoded = {
            let mut pools = self.pools.borrow_mut();
            pools.requests.insert(pool.into(), size);
            serde_json::to_vec(&pools.requests)
                .expect("pool sizes contain only strings and integers")
        };
        let changed = {
            let mut state = StartupState::write(&self.state);
            state
                .set_convar(POOL_SIZES.as_bytes(), &encoded)
                .filter(|name| state.can_read_convar(caller, name))
        };
        if let Some(name) = changed {
            self.listeners.notify(&self.references, caller, &name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ConsoleInput, ServerConfig};

    #[test]
    fn console_numbers_use_unsigned_decimal_prefix_and_low_word() {
        assert_eq!(amount(" +123tail"), Some(123));
        assert_eq!(amount("-1"), Some(u32::MAX));
        assert_eq!(amount("4294967297"), Some(1));
        assert_eq!(amount("18446744073709551615"), Some(u32::MAX));
        assert_eq!(amount("18446744073709551616"), None);
        assert_eq!(amount("++5"), None);
    }

    #[test]
    fn failed_limits_retry_and_title_changes_invalidate_cache() {
        let mut pools = PoolSizes::default();
        for response in [
            None,
            Some(b"[]".to_vec()),
            Some(br#"{"Object":-1}"#.to_vec()),
        ] {
            assert!(
                pools
                    .validate(FIVEM, "Object", 1, |_| response)
                    .unwrap_err()
                    .contains("could not load")
            );
        }
        pools
            .validate(FIVEM, "Object", 2, |url| {
                assert_eq!(url, FIVEM);
                Some(br#"{"Object":2}"#.to_vec())
            })
            .unwrap();
        pools.validate(FIVEM, "Object", 1, |_| panic!()).unwrap();
        assert!(pools.validate(REDM, "Object", 1, |_| None).is_err());
        assert!(
            pools
                .validate(REDM, "Object", 1, |url| {
                    assert_eq!(url, REDM);
                    Some(b"{}".to_vec())
                })
                .unwrap_err()
                .contains("not allowed")
        );
    }

    #[test]
    fn console_publishes_only_valid_changes_to_server_info() {
        let state = StartupState::new(&ServerConfig::default());
        let admin = Administration::new(
            state.clone(),
            None,
            None,
            Default::default(),
            Default::default(),
            false,
        );
        admin.pools.borrow_mut().limits = Some((
            FIVEM,
            Sizes::from([("Object".into(), 2), ("Building".into(), 10)]),
        ));
        let run = |command| {
            admin.player_output.replace(Some(String::new()));
            admin.terminal(ConsoleInput::single(command).unwrap());
            admin.player_output.take().unwrap()
        };
        let published = || StartupState::read(&state).server_info()[POOL_SIZES].clone();
        assert_eq!(published(), "");
        assert_eq!(
            run("increase_pool_size Object"),
            "Argument count mismatch (passed 1, wanted 2)\n"
        );
        assert_eq!(
            run("increase_pool_size Object bad"),
            "Could not convert argument 1 (bad) to int\n"
        );
        assert_eq!(run("INCREASE_POOL_SIZE Object 2"), "");
        assert_eq!(published(), r#"{"Object":2}"#);
        assert_eq!(run("increase_pool_size Building 5"), "");
        assert_eq!(run("increase_pool_size Object 0"), "");
        let revision = StartupState::read(&state).status_revision();
        assert_eq!(run("increase_pool_size Object 0"), "");
        assert!(run("increase_pool_size object 1").contains("not allowed"));
        assert!(run("increase_pool_size Object 3").contains("exceeds allowed limit of 2"));
        run("setr SV_poolSizesIncrease bad");
        assert_eq!(published(), r#"{"Building":5,"Object":0}"#);
        assert_eq!(StartupState::read(&state).status_revision(), revision);
        assert!(StartupState::read(&state).replicated_convars().is_empty());
        run("set moo 31337");
        assert!(run("increase_pool_size Object 3").contains("validation error will be ignored"));
        assert_eq!(published(), r#"{"Building":5,"Object":3}"#);
    }
}
