use std::{
    path::{Component, Path},
    process::{Command, Stdio},
};

use anyhow::{Context, Result, ensure};

use crate::{config::ServerConfig, resources::ResourceCatalog};

const BUILDER: &str = include_str!("../../tools/build_resource.cjs");

pub(super) fn run(catalog: &ResourceCatalog, config: &ServerConfig) -> Result<()> {
    for (name, build) in &config.trusted_builds {
        let node = config
            .node_executable
            .as_ref()
            .context("trusted_builds requires node_executable")?;
        let resource = catalog
            .resource(name)
            .with_context(|| format!("trusted build resource {name:?} not found"))?;
        ensure!(
            build.directory.is_absolute()
                && build.system_resources.is_absolute()
                && build.system_resources.is_dir()
                && build.directory.canonicalize()? == resource.root.canonicalize()?
                && build
                    .directory
                    .file_name()
                    .is_some_and(|file| file == name.as_str()),
            "trusted build directory mismatch for {name:?}"
        );
        let declared = resource.metadata.entries(b"webpack_config");
        ensure!(
            !build.configs.is_empty()
                && declared
                    .iter()
                    .map(Vec::as_slice)
                    .eq(build.configs.iter().map(String::as_bytes)),
            "webpack_config differs from trusted list for {name:?}"
        );
        let root = build.directory.canonicalize()?;
        let resources = config.resources_dir.canonicalize()?;
        let relative = build
            .directory
            .strip_prefix(std::path::absolute(&config.resources_dir)?)
            .context("trusted build directory must be under resources_dir")?;
        ensure!(
            relative
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
                && resources.join(relative) == root,
            "trusted build directory cannot be redirected for {name:?}"
        );
        for file in &build.configs {
            let path = Path::new(file);
            ensure!(
                path.components()
                    .all(|part| matches!(part, Component::Normal(_))),
                "invalid trusted build path for {name:?}"
            );
            let resolved = super::resolve_file(&root, &root.join(path))?;
            ensure!(
                resolved.is_file() && resolved == root.join(path),
                "invalid trusted build file for {name:?}"
            );
        }
        let mut command = Command::new(node);
        command
            .current_dir(&config.server_root)
            .stdin(Stdio::null())
            .env_clear()
            .args(["-e", BUILDER, "--", "build_resource.cjs"])
            .arg(&build.system_resources)
            .arg(&build.directory)
            .args(&build.configs);
        for key in [
            "SystemRoot",
            "WINDIR",
            "ComSpec",
            "PATH",
            "TEMP",
            "TMP",
            "PATHEXT",
        ] {
            if let Some(value) = std::env::var_os(key) {
                command.env(key, value);
            }
        }
        let status = command
            .status()
            .with_context(|| format!("launching trusted build for {name:?}"))?;
        ensure!(
            status.success(),
            "trusted build failed for {name:?} ({status})"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn requires_explicit_build_approval_and_exact_manifest_inputs() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let resource = root.join("resources/demo");
        fs::create_dir_all(&resource)?;
        let manifest = resource.join("fxmanifest.lua");
        fs::write(
            &manifest,
            "fx_version 'cerulean'\ngame 'gta5'\nwebpack_config 'unapproved.js'\n",
        )?;
        let catalog = ResourceCatalog::discover(&root.join("resources"))?;
        run(&catalog, &ServerConfig::default())?;
        let config_path = root.join("server.toml");
        let node = root.join("disabled-node");
        fs::write(&node, "")?;
        fs::write(
            &config_path,
            format!(
                "node_executable='{}'\n[trusted_builds.demo]\ndirectory='{}'\nsystem_resources='{}'\nconfigs=['webpack.config.js']\n",
                node.display(),
                resource.display(),
                root.display()
            ),
        )?;
        let mut config = ServerConfig::load(&config_path)?;
        let error = run(&catalog, &config).unwrap_err();
        assert!(
            error.to_string().contains("differs from trusted list"),
            "{error:#}"
        );
        let build = config.trusted_builds.get_mut("demo").unwrap();
        build.directory = root.to_path_buf();
        let error = run(&catalog, &config).unwrap_err();
        assert!(
            error.to_string().contains("directory mismatch"),
            "{error:#}"
        );
        fs::write(
            &manifest,
            "fx_version 'cerulean'\ngame 'gta5'\nwebpack_config '../other.js'\n",
        )?;
        let catalog = ResourceCatalog::discover(&root.join("resources"))?;
        let build = config.trusted_builds.get_mut("demo").unwrap();
        build.directory = resource;
        build.configs = vec!["../other.js".into()];
        let error = run(&catalog, &config).unwrap_err();
        assert!(
            error.to_string().contains("invalid trusted build path"),
            "{error:#}"
        );
        Ok(())
    }
}
