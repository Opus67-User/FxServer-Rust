use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    path::Path,
};

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

use crate::escrow::{MAX_FILE, read_packet, write_packet};

mod assets;

pub(super) trait Bridge {
    fn invoke(&mut self, request: &Value, bytes: &mut Vec<u8>) -> Result<Value>;
}

pub(super) struct Runtime<B> {
    bridge: B,
    packages: BTreeMap<String, assets::Package>,
    grants: BTreeMap<String, BTreeSet<(String, String)>>,
}

impl<B: Bridge> Runtime<B> {
    pub(super) fn new(bridge: B) -> Self {
        Self {
            bridge,
            packages: BTreeMap::new(),
            grants: BTreeMap::new(),
        }
    }

    pub(super) fn serve(&mut self, requests: &mut File) -> Result<()> {
        loop {
            let data = read_packet(requests, 8 * 1024 * 1024)?;
            let (header, bytes) = self
                .dispatch(serde_json::from_slice(&data)?)
                .unwrap_or_default();
            write_packet(requests, &serde_json::to_vec(&header)?)?;
            write_packet(requests, &bytes)?;
        }
    }

    fn dispatch(&mut self, input: Value) -> Result<(Value, Vec<u8>)> {
        let name = input["name"].as_str().unwrap_or_default();
        let token = input["token"].as_str().unwrap_or_default();
        match input["op"].as_str() {
            Some("stage") => {
                let source = input["source"].as_str().context("missing directory")?;
                ensure!(!self.packages.contains_key(name), "resource already active");
                let imports = serde_json::from_value(input["imports"].clone())?;
                let staged = assets::stage(
                    Path::new(source),
                    name,
                    Path::new("assets"),
                    input["protected"] == true,
                    input["lua"] == true,
                    &self.packages,
                    &imports,
                );
                let (package, metadata) = match staged {
                    Ok(staged) => staged,
                    Err(error) => return Ok((json!({"error": format!("{error:#}")}), Vec::new())),
                };
                let folder = std::env::current_dir()?
                    .join("assets")
                    .join(package.folder()?);
                self.packages.insert(name.into(), package);
                Ok((json!({"folder": folder, "metadata": metadata}), Vec::new()))
            }
            Some("unstage") => {
                self.packages.remove(name);
                for files in self.grants.values_mut() {
                    files.retain(|(n, _)| n != name);
                }
                Ok((Value::Bool(true), Vec::new()))
            }
            Some("client") => {
                let result = self.bridge.invoke(&input, &mut Vec::new())?;
                if input["fields"]["method"] == "getConfiguration" && result.get("error").is_none()
                {
                    let entries = result["resources"]
                        .as_array()
                        .context("missing client configuration")?;
                    let requested: BTreeSet<_> = input["fields"]["resources"]
                        .as_str()
                        .context("missing requested resources")?
                        .split(';')
                        .collect();
                    let mut pending = BTreeSet::new();
                    let mut included = BTreeSet::new();
                    for entry in entries {
                        let name = entry["name"].as_str().context("missing resource name")?;
                        ensure!(
                            included.insert(name),
                            "duplicate resource in Cfx configuration"
                        );
                        let package = self
                            .packages
                            .get(name)
                            .context("unknown protected resource")?;
                        for group in ["files", "streamFiles"] {
                            let files =
                                entry[group].as_object().context("missing resource files")?;
                            for file in files.keys() {
                                ensure!(
                                    package.files.contains_key(file),
                                    "unexpected protected file"
                                );
                                pending.insert((name.into(), file.clone()));
                            }
                        }
                    }
                    ensure!(
                        !token.is_empty() && requested == included,
                        "incomplete Cfx configuration"
                    );
                    self.grants.entry(token.into()).or_default().extend(pending);
                }
                Ok((result, Vec::new()))
            }
            Some("download") => {
                let file = input["file"].as_str().context("missing file name")?;
                ensure!(
                    self.grants
                        .get(token)
                        .is_some_and(|files| files.contains(&(name.into(), file.into()))),
                    "no Cfx configuration for request"
                );
                let path = self
                    .packages
                    .get(name)
                    .and_then(|p| p.files.get(file))
                    .context("missing file")?;
                let mut bytes = assets::read(path, MAX_FILE)?;
                let request = json!({"op":"filter","name":name,"file":file,"token":token,"port":input["port"]});
                ensure!(
                    self.bridge.invoke(&request, &mut bytes)? == true,
                    "file rejected"
                );
                Ok((Value::Bool(true), bytes))
            }
            Some("release") => {
                self.grants.remove(token);
                Ok((self.bridge.invoke(&input, &mut Vec::new())?, Vec::new()))
            }
            _ => anyhow::bail!("unsupported Cfx resource operation"),
        }
    }
}
