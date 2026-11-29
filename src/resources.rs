use std::{
    collections::{BTreeMap, btree_map::Entry},
    fs, io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};

#[derive(Debug)]
pub(crate) struct ResourceCatalog {
    manifests: BTreeMap<String, PathBuf>,
}

impl ResourceCatalog {
    pub(crate) fn discover(root: &Path) -> Result<Self> {
        let mut categories = vec![root.to_path_buf()];
        let mut manifests = BTreeMap::<String, PathBuf>::new();

        while let Some(category) = categories.pop() {
            let entries = fs::read_dir(&category).with_context(|| {
                format!("could not read resource directory {}", category.display())
            })?;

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

                let folder = entry.file_name();
                if let Some(manifest) = find_manifest(&path)? {
                    let name = folder.into_string().map_err(|_| {
                        anyhow::anyhow!("resource name is not UTF-8: {}", path.display())
                    })?;
                    match manifests.entry(name) {
                        Entry::Vacant(entry) => {
                            entry.insert(manifest);
                        }
                        Entry::Occupied(entry) => bail!(
                            "duplicate resource name {:?}: {} and {}",
                            entry.key(),
                            entry.get().display(),
                            manifest.display()
                        ),
                    }
                } else if folder
                    .to_str()
                    .is_some_and(|name| name.starts_with('[') && name.ends_with(']'))
                {
                    categories.push(path);
                }
            }
        }

        Ok(Self { manifests })
    }

    pub(crate) fn manifest(&self, name: &str) -> Option<&Path> {
        self.manifests.get(name).map(PathBuf::as_path)
    }

    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.manifests.keys().map(String::as_str)
    }
}

fn find_manifest(directory: &Path) -> Result<Option<PathBuf>> {
    // Prefer the current manifest format when both files exist.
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
        write_manifest(root.path(), "[local]/[nested]/alpha/__resource.lua");
        write_manifest(root.path(), "ordinary-folder/ignored/fxmanifest.lua");
        fs::create_dir_all(root.path().join("invalid/fxmanifest.lua")).unwrap();

        let catalog = ResourceCatalog::discover(root.path()).unwrap();
        assert!(catalog.names().eq(["alpha", "zeta"]));
        assert_eq!(
            catalog.manifests["alpha"],
            root.path().join("[local]/[nested]/alpha/__resource.lua")
        );
        assert_eq!(
            catalog.manifests["zeta"],
            root.path().join("zeta/fxmanifest.lua")
        );
    }

    #[test]
    fn reports_both_paths_for_duplicate_names() {
        let root = tempfile::tempdir().unwrap();
        write_manifest(root.path(), "[one]/shared/fxmanifest.lua");
        write_manifest(root.path(), "[two]/shared/__resource.lua");

        let message = ResourceCatalog::discover(root.path())
            .unwrap_err()
            .to_string();

        assert!(message.contains("duplicate resource name"));
        for (category, manifest) in [("[one]", "fxmanifest.lua"), ("[two]", "__resource.lua")] {
            let path = root.path().join(category).join("shared").join(manifest);
            assert!(message.contains(&path.display().to_string()));
        }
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
