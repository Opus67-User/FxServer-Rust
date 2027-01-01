#![cfg_attr(target_os = "linux", allow(dead_code))]

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;

#[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
pub(super) mod windows;

#[cfg(target_os = "linux")]
pub(super) mod linux;

#[cfg(any(
    target_os = "linux",
    all(target_os = "windows", target_arch = "x86_64", target_env = "msvc")
))]
mod packages;

#[cfg(any(
    target_os = "linux",
    all(target_os = "windows", target_arch = "x86_64", target_env = "msvc")
))]
mod requests;

#[derive(Deserialize)]
struct Manifest {
    name: String,
    version: String,
    provides: Vec<String>,
    dependencies: Vec<String>,
    #[serde(rename = "shouldAutoInstance", default = "automatic")]
    automatic: bool,
}

fn automatic() -> bool {
    true
}

struct Capability {
    name: String,
    version: [u32; 4],
}

impl Capability {
    fn parse(value: &str) -> Result<Self> {
        let mut version = [0; 4];
        let name = match value.split_once('[') {
            None => value,
            Some((name, suffix)) => {
                let digits = suffix.strip_suffix(']').context("unterminated version")?;
                for (i, part) in digits.split('.').enumerate() {
                    *version.get_mut(i).context("too many version fields")? = part.parse()?;
                }
                name
            }
        };
        ensure!(
            name.split(':').all(|part| !part.is_empty()
                && part
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))),
            "invalid component ID {value:?}"
        );
        Ok(Self {
            name: name.into(),
            version,
        })
    }

    fn accepts(&self, provider: &Capability) -> bool {
        provider.version >= self.version
            && (provider.name == self.name
                || provider
                    .name
                    .strip_prefix(&self.name)
                    .is_some_and(|rest| rest.starts_with(':')))
    }
}

struct Component {
    manifest: Manifest,
    capabilities: Vec<Capability>,
}

impl Component {
    fn from_manifest(expected: &str, data: &[u8]) -> Result<Self> {
        let manifest: Manifest = serde_json::from_slice(data.strip_suffix(&[0]).unwrap_or(data))?;
        ensure!(
            manifest.name == expected,
            "component identity mismatch for {expected}"
        );
        let mut capabilities = vec![Capability::parse(&format!(
            "{}[{}]",
            manifest.name, manifest.version
        ))?];
        for alias in &manifest.provides {
            capabilities.push(Capability::parse(alias)?);
        }
        Ok(Self {
            manifest,
            capabilities,
        })
    }
}

fn require_manual_server(catalog: &[Component]) -> Result<()> {
    let mut servers = catalog
        .iter()
        .filter(|component| component.manifest.name == "citizen:server:main");
    let server = servers
        .next()
        .context("missing citizen:server:main manifest")?;
    ensure!(
        servers.next().is_none(),
        "duplicate citizen:server:main manifest"
    );
    ensure!(
        !server.manifest.automatic,
        "refusing automatic native game server creation"
    );
    Ok(())
}

fn plan<'a>(catalog: &'a [Component], target: &str) -> Result<Vec<&'a str>> {
    let root = ["fx[2]", "game:gta_ny[1.0.7.0]", "platform:windows"].map(Capability::parse);
    let root = root.into_iter().collect::<Result<Vec<_>>>()?;
    let mut edges = vec![Vec::new(); catalog.len()];
    for (i, component) in catalog.iter().enumerate() {
        for dependency in &component.manifest.dependencies {
            let needed = Capability::parse(dependency)?;
            if root.iter().any(|id| needed.accepts(id)) {
                continue;
            }
            if let Some(provider) = catalog
                .iter()
                .position(|candidate| candidate.capabilities.iter().any(|id| needed.accepts(id)))
            {
                edges[i].push(provider);
            } else if !matches!(needed.name.split(':').next(), Some("vendor" | "legitimacy")) {
                bail!("{} needs {dependency}", component.manifest.name);
            }
        }
    }

    fn visit(index: usize, edges: &[Vec<usize>], visited: &mut [bool], order: &mut Vec<usize>) {
        if std::mem::replace(&mut visited[index], true) {
            return;
        }
        for &next in &edges[index] {
            visit(next, edges, visited, order);
        }
        order.push(index);
    }

    let start = catalog
        .iter()
        .position(|c| c.manifest.name == target)
        .with_context(|| format!("missing component {target}"))?;
    let mut order = Vec::new();
    visit(start, &edges, &mut vec![false; catalog.len()], &mut order);
    Ok(order
        .into_iter()
        .map(|index| &catalog[index].manifest)
        .filter(|m| m.automatic)
        .map(|m| m.name.as_str())
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn component(name: &str, dependencies: &[&str]) -> Component {
        let manifest = serde_json::json!({"name":name,"version":"0.1.0","provides":[],"dependencies":dependencies});
        Component::from_manifest(name, manifest.to_string().as_bytes()).unwrap()
    }

    #[test]
    fn requires_one_manual_server_entry_before_loading_executable_code() {
        let manual = || {
            let mut item = component("citizen:server:main", &[]);
            item.manifest.automatic = false;
            item
        };
        assert!(require_manual_server(&[]).is_err());
        assert!(require_manual_server(&[component("citizen:server:main", &[])]).is_err());
        assert!(require_manual_server(&[manual(), manual()]).is_err());
        assert!(require_manual_server(&[manual()]).is_ok());
    }

    #[test]
    fn resolves_shared_providers_before_dependents_once() -> Result<()> {
        let mut provider = component("scripting:server", &["fx[2]", "vendor:tbb"]);
        provider
            .capabilities
            .push(Capability::parse("alternate[2.0]")?);
        let graph = [
            component("target", &["lua", "impl"]),
            component("impl", &["alternate[2]"]),
            component("lua", &["scripting[0.1]", "platform:windows"]),
            provider,
            component("unrelated", &[]),
        ];
        assert_eq!(
            plan(&graph, "target")?,
            ["scripting:server", "lua", "impl", "target"]
        );
        Ok(())
    }

    #[test]
    fn rejects_missing_or_incompatible_components() {
        for dep in ["fx[3]", "net[0.1.1]", "ne", "net[1.2.3.4.5]", "net["] {
            assert!(
                plan(
                    &[component("target", &[dep]), component("net:base", &[])],
                    "target"
                )
                .is_err()
            );
        }
        assert!(plan(&[], "absent").is_err());
    }

    #[test]
    fn checks_identity_and_manual_instances() -> Result<()> {
        let bytes = br#"{"name":"manual","version":"1","dependencies":["auto"],"provides":[],"shouldAutoInstance":false}"#;
        assert!(Component::from_manifest("other", bytes).is_err());
        let graph = [
            Component::from_manifest("manual", bytes)?,
            component("auto", &["manual"]),
        ];
        assert_eq!(plan(&graph, "manual")?, ["auto"]);
        Ok(())
    }
}
