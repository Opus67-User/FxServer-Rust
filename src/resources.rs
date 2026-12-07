mod registry_order;

use std::{
    collections::{BTreeMap, VecDeque, btree_map::Entry},
    fs, io,
    path::{Path, PathBuf},
    rc::Rc,
};

use anyhow::{Context, Result, ensure};

use crate::{
    config::ServerConfig,
    scripting::manifest::{self, Manifest},
};

pub(crate) use self::registry_order::RegistryOrder;

#[derive(Debug)]
pub(crate) struct ResourceCatalog {
    resources: BTreeMap<String, Rc<ResourceDefinition>>,
    pub(crate) registry_order: RegistryOrder,
    discovery_names: Vec<String>,
}

#[derive(Debug)]
pub(crate) struct ResourceDefinition {
    pub(crate) root: PathBuf,
    pub(crate) metadata: Manifest,
    pub(crate) display_path: String,
    pub(crate) categories: Vec<String>,
    pub(crate) system: bool,
}

impl ResourceCatalog {
    #[cfg(test)]
    pub(crate) fn discover(root: &Path) -> Result<Self> {
        Self::discover_with_chat(root, None, true)
    }

    pub(crate) fn from_config(config: &ServerConfig) -> Result<Self> {
        Self::discover_with_chat(
            &config.resources_dir,
            config.system_resources_dir.as_deref(),
            config.use_system_chat(),
        )
    }

    fn discover_with_chat(
        root: &Path,
        system_root: Option<&Path>,
        use_system_chat: bool,
    ) -> Result<Self> {
        let root = std::path::absolute(root).context("could not resolve resources directory")?;
        let system_root = if let Some(path) = system_root {
            ensure!(
                path.is_dir(),
                "system_resources_dir is not a directory: {}",
                path.display()
            );
            Some(
                std::path::absolute(path)
                    .context("could not resolve system resources directory")?,
            )
        } else {
            root.parent()
                .map(|parent| parent.join("citizen").join("system_resources"))
        };
        let mut order = RegistryOrder::new();
        let mut catalog = Self {
            resources: BTreeMap::new(),
            registry_order: RegistryOrder::new(),
            discovery_names: Vec::new(),
        };
        catalog.scan(&root, false, use_system_chat, &mut order)?;
        if let Some(system_root) = system_root {
            catalog.scan(&system_root, true, use_system_chat, &mut order)?;
        }
        catalog.registry_order = order;
        Ok(catalog)
    }

    pub(crate) fn resource(&self, name: &str) -> Option<&Rc<ResourceDefinition>> {
        self.resources.get(name)
    }

    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.resources.keys().map(String::as_str)
    }

    #[cfg(test)]
    pub(crate) fn registry_names(&self) -> impl Iterator<Item = &str> {
        self.registry_order.names()
    }

    pub(crate) fn discovery_names(&self) -> impl Iterator<Item = &str> {
        self.discovery_names.iter().map(String::as_str)
    }

    fn scan(
        &mut self,
        root: &Path,
        system_root: bool,
        use_system_chat: bool,
        order: &mut RegistryOrder,
    ) -> Result<()> {
        let mut categories = VecDeque::from([root.to_path_buf()]);
        let mut seen = BTreeMap::<String, PathBuf>::new();

        while let Some(category) = categories.pop_front() {
            let entries = match fs::read_dir(&category) {
                Ok(entries) => entries,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => {
                    return Err(error).with_context(|| {
                        format!("could not read resource directory {}", category.display())
                    });
                }
            };
            for entry in entries {
                let entry = entry.with_context(|| {
                    format!(
                        "could not read an entry in resource directory {}",
                        category.display()
                    )
                })?;
                let path = entry.path();
                let file_type = entry.file_type().with_context(|| {
                    format!("could not inspect resource entry {}", path.display())
                })?;
                if !file_type.is_dir() {
                    continue;
                }
                let Ok(name) = entry.file_name().into_string() else {
                    continue;
                };
                if name.starts_with('.') || name.eq_ignore_ascii_case("txadmin") {
                    continue;
                }
                if name.starts_with('[') && name.ends_with(']') {
                    if find_manifest(&path)?.is_some() {
                        eprintln!("resource category {name:?} contains a manifest");
                    }
                    categories.push_back(path);
                    continue;
                }
                if (name == "chat" && use_system_chat != system_root)
                    || (matches!(name.as_str(), "yarn" | "webpack") && !system_root)
                {
                    continue;
                }
                match seen.entry(name.clone()) {
                    Entry::Vacant(entry) => {
                        entry.insert(path.clone());
                    }
                    Entry::Occupied(entry) => {
                        eprintln!(
                            "duplicate resource name {:?}: keeping {}, ignoring {}",
                            name,
                            entry.get().display(),
                            path.display()
                        );
                        continue;
                    }
                }

                if self.resources.remove(&name).is_some() {
                    order.remove(&name);
                    self.discovery_names.retain(|entry| entry != &name);
                }
                order.insert(name.clone());
                let Some(manifest) = find_manifest(&path)? else {
                    order.remove(&name);
                    continue;
                };
                match Self::load_resource(root, &path, &manifest, system_root) {
                    Ok(resource) => {
                        self.discovery_names.push(name.clone());
                        self.resources.insert(name, Rc::new(resource));
                    }
                    Err(error) => {
                        order.remove(&name);
                        eprintln!("resource {name:?} failed to load: {error:#}");
                    }
                }
            }
        }
        Ok(())
    }

    fn load_resource(
        scan_root: &Path,
        path: &Path,
        manifest: &Path,
        system: bool,
    ) -> Result<ResourceDefinition> {
        let root = path
            .canonicalize()
            .with_context(|| format!("could not resolve resource directory {}", path.display()))?;
        let manifest = manifest
            .canonicalize()
            .with_context(|| format!("could not resolve manifest {}", manifest.display()))?;
        ensure!(
            manifest.starts_with(&root),
            "manifest is outside the resource directory"
        );
        let scan_path = scan_root.to_string_lossy().replace('\\', "/");
        let relative = path.strip_prefix(scan_root)?;
        let categories = relative
            .parent()
            .into_iter()
            .flat_map(Path::components)
            .map(|component| component.as_os_str().to_string_lossy().into_owned())
            .collect();
        let display_path = format!(
            "{}//{}",
            scan_path.trim_end_matches('/'),
            relative.to_string_lossy().replace('\\', "/")
        );
        Ok(ResourceDefinition {
            root,
            metadata: manifest::read(&manifest)?,
            display_path,
            categories,
            system,
        })
    }
}

fn find_manifest(directory: &Path) -> Result<Option<PathBuf>> {
    for filename in ["fxmanifest.lua", "__resource.lua"] {
        let path = directory.join(filename);
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_file() => return Ok(Some(path)),
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| {
                    format!("could not inspect resource manifest {}", path.display())
                });
            }
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::ResourceCatalog;

    #[test]
    fn finds_sorted_resources_in_categories_only() {
        let root = tempfile::tempdir().unwrap();
        write_manifest(root.path(), "zeta/fxmanifest.lua");
        write_manifest(root.path(), "zeta/__resource.lua");
        write_manifest(root.path(), "zeta/[nested]/ignored/fxmanifest.lua");
        write_manifest(root.path(), "[local]/fxmanifest.lua");
        write_manifest(root.path(), "[local]/[nested]/alpha/__resource.lua");
        write_manifest(root.path(), "ordinary-folder/ignored/fxmanifest.lua");
        write_manifest(root.path(), ".hidden/fxmanifest.lua");
        write_manifest(root.path(), "txADMIN/fxmanifest.lua");
        fs::create_dir_all(root.path().join("invalid/fxmanifest.lua")).unwrap();

        let catalog = ResourceCatalog::discover(root.path()).unwrap();
        assert!(catalog.names().eq(["alpha", "zeta"]));
        assert!(
            catalog
                .resource("alpha")
                .unwrap()
                .metadata
                .entries(b"is_cfxv2")
                .is_empty()
        );
        assert_eq!(
            catalog
                .resource("zeta")
                .unwrap()
                .metadata
                .entries(b"is_cfxv2"),
            [b"true".to_vec()]
        );
    }

    #[test]
    fn keeps_the_first_duplicate_in_breadth_first_scan_order() {
        let root = tempfile::tempdir().unwrap();
        write_manifest(root.path(), "[one]/[nested]/shared/fxmanifest.lua");
        write_manifest(root.path(), "[two]/shared/__resource.lua");

        let catalog = ResourceCatalog::discover(root.path()).unwrap();
        assert!(catalog.names().eq(["shared"]));
        assert!(
            catalog
                .resource("shared")
                .unwrap()
                .root
                .ends_with("[two]/shared")
        );
    }

    #[test]
    fn scans_system_resources_after_the_local_registry() {
        let temp = tempfile::tempdir().unwrap();
        let local = temp.path().join("resources");
        let system = temp.path().join("citizen").join("system_resources");
        for resource in ["native_parity", "chat", "webpack", "yarn"] {
            write_manifest(&local, &format!("{resource}/fxmanifest.lua"));
        }
        for resource in ["chat", "monitor", "webpack", "yarn"] {
            write_manifest(&system, &format!("{resource}/fxmanifest.lua"));
        }
        let catalog = ResourceCatalog::discover(&local).unwrap();
        assert!(
            catalog
                .names()
                .eq(["chat", "monitor", "native_parity", "webpack", "yarn"])
        );
        assert_eq!(catalog.registry_names().next(), Some("native_parity"));
        assert!(
            catalog
                .resource("chat")
                .unwrap()
                .root
                .starts_with(system.canonicalize().unwrap())
        );

        let catalog = ResourceCatalog::discover_with_chat(&local, None, false).unwrap();
        assert!(
            catalog
                .resource("chat")
                .unwrap()
                .root
                .starts_with(local.canonicalize().unwrap())
        );
    }

    #[cfg(unix)]
    #[test]
    fn skips_symlinked_directories_and_manifests() {
        use std::os::unix::fs::symlink;

        let root = tempfile::tempdir().unwrap();
        let external = tempfile::tempdir().unwrap();
        write_manifest(external.path(), "resource/fxmanifest.lua");
        symlink(external.path(), root.path().join("[external]")).unwrap();
        symlink(external.path().join("resource"), root.path().join("link")).unwrap();
        fs::create_dir(root.path().join("manifest-link")).unwrap();
        symlink(
            external.path().join("resource/fxmanifest.lua"),
            root.path().join("manifest-link/fxmanifest.lua"),
        )
        .unwrap();

        assert!(
            ResourceCatalog::discover(root.path())
                .unwrap()
                .names()
                .next()
                .is_none()
        );
    }

    fn write_manifest(root: &Path, location: &str) {
        let manifest = root.join(location);
        fs::create_dir_all(manifest.parent().unwrap()).unwrap();
        fs::write(manifest, "").unwrap();
    }
}
