use std::{fs, path::Path};

use anyhow::{Context, Result, bail};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NetworkMode {
    Local,
    Online,
    OnlineWithDashboard,
}

impl NetworkMode {
    pub(crate) fn load(root: &Path) -> Result<Option<Self>> {
        let path = root.join("network-mode.txt");
        if !path.try_exists()? {
            return Ok(None);
        }
        let value =
            fs::read_to_string(&path).with_context(|| format!("Cannot read {}", path.display()))?;
        Ok(Some(match value.trim() {
            "local" => Self::Local,
            "online" => Self::Online,
            "online-txadmin" => Self::OnlineWithDashboard,
            _ => bail!("Invalid network mode in {}", path.display()),
        }))
    }
}
