use std::{
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::Result;
use serde::{Deserialize, Serialize};

pub(crate) const RATE_LIMITED: &str = "HTTP 429";
const FILE: &str = "cfx-retry.json";
const FIRST: Duration = Duration::from_secs(60);
const LONGEST: Duration = Duration::from_secs(15 * 60);

pub(crate) fn delay(failures: u32) -> Duration {
    (FIRST * (1 << failures.min(4))).min(LONGEST)
}

fn now() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

#[derive(Default, Deserialize, Serialize)]
struct Pause {
    failures: u32,
    until: u64,
}

impl Pause {
    fn load(root: &Path) -> Self {
        std::fs::read(root.join(FILE))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok())
            .filter(|pause| Duration::from_secs(pause.until) + LONGEST > now())
            .unwrap_or_default()
    }

    fn remaining(&self) -> Duration {
        Duration::from_secs(self.until)
            .saturating_sub(now())
            .min(LONGEST)
    }

    fn extend(root: &Path) -> Duration {
        let failures = Self::load(root).failures;
        let delay = delay(failures);
        let pause = Self {
            failures: failures.saturating_add(1),
            until: (now() + delay).as_secs(),
        };
        let saved = serde_json::to_vec(&pause)
            .map_err(std::io::Error::other)
            .and_then(|bytes| std::fs::write(root.join(FILE), bytes));
        if let Err(error) = saved {
            crate::console::error!("Could not save {FILE}: {error}");
        }
        delay
    }
}

pub(super) fn launch<T>(
    root: &Path,
    wait: impl Fn(Duration),
    mut start: impl FnMut() -> Result<T>,
) -> Result<T> {
    let mut pause = Pause::load(root).remaining();
    loop {
        if !pause.is_zero() {
            crate::console::error!(
                "Cfx limits license checks right now ({RATE_LIMITED}). The server checks again in {} seconds and then starts by itself.",
                pause.as_secs().max(1)
            );
            wait(pause);
        }
        match start() {
            Err(error) if format!("{error:#}").contains(RATE_LIMITED) => {
                pause = Pause::extend(root);
            }
            result => {
                let _ = std::fs::remove_file(root.join(FILE));
                return result;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[test]
    fn a_limited_license_check_waits_longer_each_time_and_survives_a_restart() {
        let root = tempfile::tempdir().unwrap();
        let waits = RefCell::new(Vec::new());
        let wait = |pause: Duration| waits.borrow_mut().push(pause.as_secs());
        let mut replies = [RATE_LIMITED; 6].into_iter();
        let started = launch(root.path(), wait, || {
            replies
                .next()
                .map_or(Ok("started"), |reason| anyhow::bail!("Cfx said {reason}"))
        });
        assert_eq!(started.unwrap(), "started");
        assert_eq!(waits.take(), [60, 120, 240, 480, 900, 900]);
        assert!(!root.path().join(FILE).exists());

        assert_eq!(Pause::extend(root.path()), FIRST);
        launch(root.path(), wait, || Ok(())).unwrap();
        assert!(matches!(waits.take()[..], [55..=60]));

        let refused = launch(root.path(), wait, || -> Result<()> {
            anyhow::bail!("The specified key does not exist.")
        });
        assert!(refused.is_err());
        assert!(waits.take().is_empty());
    }

    #[test]
    fn a_broken_or_old_pause_file_never_blocks_the_start() {
        let root = tempfile::tempdir().unwrap();
        for text in ["", "{}", r#"{"failures":9,"until":1}"#] {
            std::fs::write(root.path().join(FILE), text).unwrap();
            assert!(Pause::load(root.path()).remaining().is_zero());
        }
        let far = r#"{"failures":4294967295,"until":4000000000}"#;
        std::fs::write(root.path().join(FILE), far).unwrap();
        assert_eq!(Pause::load(root.path()).remaining(), LONGEST);
        assert_eq!(Pause::extend(root.path()), LONGEST);
    }
}
