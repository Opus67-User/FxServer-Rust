use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

pub(crate) fn discover(root: &Path) -> Result<Vec<String>> {
    let mut categories = vec![root.to_path_buf()];
    let mut resources = BTreeMap::<String, PathBuf>::new();

    while let Some(category) = categories.pop() {
        let entries = fs::read_dir(&category)
            .with_context(|| format!("could not read resource directory {}", category.display()))?;

        for entry in entries {
            let entry = entry.with_context(|| {
                format!(
                    "could not read an entry in resource directory {}",
                    category.display()
                )
            })?;
            let path = entry.path();
            let file_type = entry
                .file_type()
                .with_context(|| format!("could not inspect resource entry {}", path.display()))?;
            if !file_type.is_dir() {
                continue;
            }

            let folder = entry.file_name();
            if is_manifest(&path.join("fxmanifest.lua"))?
                || is_manifest(&path.join("__resource.lua"))?
            {
                let name = folder.into_string().map_err(|_| {
                    anyhow::anyhow!("resource name is not UTF-8: {}", path.display())
                })?;
                if let Some(previous) = resources.get(&name) {
                    bail!(
                        "duplicate resource name {name:?}: {} and {}",
                        previous.display(),
                        path.display()
                    );
                }
                resources.insert(name, path);
            } else if folder
                .to_str()
                .is_some_and(|name| name.starts_with('[') && name.ends_with(']'))
            {
                categories.push(path);
            }
        }
    }

    Ok(resources.into_keys().collect())
}

fn is_manifest(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => Ok(metadata.is_file()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error)
            .with_context(|| format!("could not inspect resource manifest {}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::discover;

    #[test]
    fn finds_sorted_resources_in_categories_only() {
        let root = tempfile::tempdir().unwrap();
        write_manifest(root.path(), "zeta/fxmanifest.lua");
        write_manifest(root.path(), "zeta/[nested]/ignored/fxmanifest.lua");
        write_manifest(root.path(), "[local]/[nested]/alpha/__resource.lua");
        write_manifest(root.path(), "ordinary-folder/ignored/fxmanifest.lua");
        fs::create_dir_all(root.path().join("invalid/fxmanifest.lua")).unwrap();

        assert_eq!(discover(root.path()).unwrap(), vec!["alpha", "zeta"]);
    }

    #[test]
    fn reports_both_paths_for_duplicate_names() {
        let root = tempfile::tempdir().unwrap();
        write_manifest(root.path(), "[one]/shared/fxmanifest.lua");
        write_manifest(root.path(), "[two]/shared/fxmanifest.lua");

        let message = discover(root.path()).unwrap_err().to_string();

        assert!(message.contains("duplicate resource name"));
        for category in ["[one]", "[two]"] {
            let path = root.path().join(category).join("shared");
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

        assert!(discover(root.path()).unwrap().is_empty());
    }

    fn write_manifest(root: &Path, location: &str) {
        let manifest = root.join(location);
        fs::create_dir_all(manifest.parent().unwrap()).unwrap();
        fs::write(manifest, "").unwrap();
    }
}
