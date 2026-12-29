mod registry_order;
mod startup;

#[cfg(test)]
mod cold_manifest_tests;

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
    startup_profile::Stage,
};

pub(crate) use self::registry_order::RegistryOrder;
use self::startup::Lookup;
pub(crate) use self::startup::StartupCatalog;

#[derive(Debug)]
pub(crate) struct ResourceCatalog {
    resources: BTreeMap<String, Rc<ResourceDefinition>>,
    pub(crate) registry_order: RegistryOrder,
    discovery_names: Vec<String>,
}

pub(crate) struct ScanMessage {
    pub(crate) kind: &'static str,
    pub(crate) resource: String,
    pub(crate) identifier: &'static str,
    pub(crate) args: Vec<String>,
    pub(crate) message: String,
}

pub(crate) struct ResourceScan {
    pub(crate) resources: BTreeMap<String, ResourceDefinition>,
    pub(crate) messages: Vec<ScanMessage>,
}

#[derive(Clone, Debug)]
pub(crate) struct ResourceDefinition {
    pub(crate) root: PathBuf,
    pub(crate) metadata: Manifest,
    pub(crate) display_path: String,
    pub(crate) categories: Vec<String>,
    pub(crate) system: bool,
    fingerprint: Option<(PathBuf, [u8; 32])>,
}

pub(crate) struct ResourceSources {
    root: PathBuf,
    system_root: Option<PathBuf>,
    system_chat: bool,
}

impl ResourceSources {
    pub(crate) fn new(config: &ServerConfig) -> Self {
        Self {
            root: config.resources_dir.clone(),
            system_root: config.system_resources_dir.clone(),
            system_chat: config.use_system_chat(),
        }
    }
}

impl ResourceCatalog {
    #[cfg(test)]
    pub(crate) fn discover(root: &Path) -> Result<Self> {
        Self::discover_with_chat(root, None, true, None)
    }

    pub(crate) fn from_config(config: &ServerConfig) -> Result<Self> {
        Self::discover_with_chat(
            &config.resources_dir,
            config.system_resources_dir.as_deref(),
            config.use_system_chat(),
            None,
        )
    }

    pub(crate) fn refreshed(
        sources: &ResourceSources,
        lookup: impl Fn(&str) -> Option<Rc<ResourceDefinition>>,
    ) -> Result<Self> {
        Self::discover_with_chat(
            &sources.root,
            sources.system_root.as_deref(),
            sources.system_chat,
            Some(&lookup),
        )
    }

    fn discover_with_chat(
        root: &Path,
        system_root: Option<&Path>,
        use_system_chat: bool,
        discovery: Lookup<'_>,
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
        let mut catalog = Self {
            resources: BTreeMap::new(),
            registry_order: RegistryOrder::new(),
            discovery_names: Vec::new(),
        };
        catalog.scan(&root, false, use_system_chat, discovery, None)?;
        if let Some(system_root) = system_root {
            catalog.scan(&system_root, true, use_system_chat, discovery, None)?;
        }
        Ok(catalog)
    }

    pub(crate) fn scan_subtree(root: &Path) -> Result<ResourceScan> {
        let mut catalog = Self {
            resources: BTreeMap::new(),
            registry_order: RegistryOrder::new(),
            discovery_names: Vec::new(),
        };
        let mut messages = Vec::new();
        catalog.scan(root, false, false, None, Some(&mut messages))?;
        let resources = catalog
            .resources
            .into_iter()
            .map(|(name, definition)| {
                (
                    name,
                    Rc::into_inner(definition).expect("isolated resource catalog"),
                )
            })
            .collect();
        Ok(ResourceScan {
            resources,
            messages,
        })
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
        discovery: Lookup<'_>,
        mut messages: Option<&mut Vec<ScanMessage>>,
    ) -> Result<()> {
        let mut categories = VecDeque::from([root.to_path_buf()]);
        let mut seen = BTreeMap::<String, PathBuf>::new();
        let mut inspected = 0usize;
        let mut metadata_bytes = 0usize;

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
                if messages.is_some() {
                    inspected += 1;
                    ensure!(inspected <= 1024, "resource scan entry limit exceeded");
                }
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
                if messages.is_some() && !path.canonicalize()?.starts_with(root) {
                    continue;
                }
                if name.starts_with('[') && name.ends_with(']') {
                    if find_manifest(&path)?.is_some() {
                        crate::console::error!("resource category {name:?} contains a manifest");
                        if let Some(messages) = &mut messages {
                            messages.push(ScanMessage {
                                kind: "warning",
                                resource: name[1..name.len() - 1].to_owned(),
                                identifier: "category_manifest",
                                args: vec![name.clone()],
                                message: format!("{name} is a category, but has a resource manifest (if this is meant to be a resource, don't use [] around the name)"),
                            });
                        }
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
                        crate::console::error!(
                            "duplicate resource name {:?}: keeping {}, ignoring {}",
                            name,
                            entry.get().display(),
                            path.display()
                        );
                        if let Some(messages) = &mut messages {
                            let used = entry.get().display().to_string();
                            let duplicate = path.display().to_string();
                            messages.push(ScanMessage {
                                kind: "warning",
                                resource: name.clone(),
                                identifier: "duplicate_resource",
                                message: format!("{name} exists in more than one place ({used} is used, the duplicate is {duplicate})"),
                                args: vec![duplicate, used],
                            });
                        }
                        continue;
                    }
                }

                let discovery_timer = Stage::Discovery.start(&name);
                if self.resources.remove(&name).is_some() {
                    self.registry_order.remove(&name);
                    self.discovery_names.retain(|entry| entry != &name);
                }
                self.registry_order.insert(name.clone());
                let Some(manifest) = find_manifest(&path)? else {
                    if let Some(timer) = discovery_timer {
                        timer.cancel();
                    }
                    self.registry_order.remove(&name);
                    continue;
                };
                match Self::load_resource(root, &path, &manifest, system_root, &name, discovery) {
                    Ok(resource) => {
                        if messages.is_some() {
                            metadata_bytes += resource
                                .metadata
                                .all_entries()
                                .map(|(key, values)| {
                                    key.len() + values.iter().map(Vec::len).sum::<usize>()
                                })
                                .sum::<usize>();
                            ensure!(
                                metadata_bytes <= 4 * 1024 * 1024,
                                "resource scan metadata limit exceeded"
                            );
                        }
                        if let Some(messages) = &mut messages
                            && manifest
                                .file_name()
                                .is_some_and(|name| name == "__resource.lua")
                        {
                            messages.push(ScanMessage {
                                kind: "warning",
                                resource: name.clone(),
                                identifier: "outdated_manifest",
                                args: Vec::new(),
                                message: format!("{name} has an outdated manifest (__resource.lua instead of fxmanifest.lua)"),
                            });
                        }
                        self.discovery_names.push(name.clone());
                        drop(discovery_timer);
                        self.resources.insert(name, resource);
                    }
                    Err(error) => {
                        self.registry_order.remove(&name);
                        crate::console::line(
                            &format!("script:{name}"),
                            format_args!("resource {name:?} failed to load: {error:#}"),
                            true,
                        );
                        if let Some(messages) = &mut messages {
                            let detail = format!("{error:#}");
                            messages.push(ScanMessage {
                                kind: "error",
                                resource: name.clone(),
                                identifier: "load_failed",
                                message: format!("{name} failed to load: {detail}"),
                                args: vec![detail],
                            });
                        }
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
        name: &str,
        discovery: Lookup<'_>,
    ) -> Result<Rc<ResourceDefinition>> {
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
        let _timer = Stage::Manifest.start(name);
        let source = manifest::source(&manifest)?;
        let fingerprint = startup::fingerprint(&manifest, &source);
        if fingerprint.is_some()
            && let Some(resource) = discovery.and_then(|lookup| lookup(name))
            && resource.fingerprint == fingerprint
            && resource.root == root
            && resource.system == system
            && resource.display_path == display_path
            && resource.categories == categories
        {
            return Ok(resource);
        }
        let metadata = manifest::evaluate(&manifest, source, fingerprint.is_some())?;
        Ok(Rc::new(ResourceDefinition {
            fingerprint,
            root,
            metadata,
            display_path,
            categories,
            system,
        }))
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

        let catalog = ResourceCatalog::discover_with_chat(&local, None, false, None).unwrap();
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
