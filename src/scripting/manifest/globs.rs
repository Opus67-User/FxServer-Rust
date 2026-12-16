use std::{
    collections::{BTreeSet, HashSet},
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};

const MAX_PATTERN_BYTES: usize = 4096;
const MAX_MATCHES: usize = 4096;
const MAX_DEPTH: usize = 256;
const MAX_WORK: usize = 100_000;

pub(super) fn expand(root: &Path, pattern: &str) -> Result<Vec<PathBuf>> {
    ensure!(
        pattern.len() <= MAX_PATTERN_BYTES,
        "script glob is too long"
    );
    let pattern = pattern
        .split(['/', '\\'])
        .filter(|segment| *segment != ".")
        .collect::<Vec<_>>()
        .join("/");
    let mut expansion = Expansion {
        root: root
            .canonicalize()
            .context("could not resolve resource directory")?,
        visited: HashSet::new(),
        matches: BTreeSet::new(),
        remaining: MAX_WORK,
    };
    expansion.visit("", &pattern, 0, None)?;
    Ok(expansion.matches.into_iter().map(PathBuf::from).collect())
}

struct Expansion<'pattern> {
    root: PathBuf,
    visited: HashSet<(String, &'pattern str)>,
    matches: BTreeSet<String>,
    remaining: usize,
}

impl<'pattern> Expansion<'pattern> {
    fn visit(
        &mut self,
        directory: &str,
        pattern: &'pattern str,
        depth: usize,
        cached: Option<&[fs::DirEntry]>,
    ) -> Result<()> {
        if pattern.is_empty() {
            return Ok(());
        }
        ensure!(depth <= MAX_DEPTH, "script glob exceeded depth {MAX_DEPTH}");
        self.consume_work()?;

        let first_star = pattern.find('*').unwrap_or(pattern.len());
        let (prefix, mask) = pattern[..first_star]
            .rfind('/')
            .map_or(("", pattern), |separator| {
                (&pattern[..separator], &pattern[separator + 1..])
            });
        let parent = relative_path(directory, prefix);
        if !self.visited.insert((parent.clone(), mask)) || (cfg!(windows) && prefix.contains('?')) {
            return Ok(());
        }
        let listing;
        let entries = if let Some(entries) = cached.filter(|_| prefix.is_empty()) {
            entries
        } else {
            let Some(entries) = self.read_directory(&parent)? else {
                return Ok(());
            };
            if !mask.starts_with("**") {
                for entry in entries {
                    self.consume_work()?;
                    self.match_entry(&parent, mask, &entry?, depth)?;
                }
                return Ok(());
            }
            listing = entries
                .take(self.remaining + 1)
                .collect::<std::io::Result<Vec<_>>>()?;
            &listing
        };
        if let Some(suffix) = mask.strip_prefix("**") {
            self.remaining = self
                .remaining
                .checked_sub(entries.len())
                .context("script glob traversal limit exceeded")?;
            if !suffix.starts_with('/') {
                self.visit(&parent, &mask[1..], depth + 1, Some(entries))?;
            }
            self.visit(
                &parent,
                suffix.trim_start_matches('/'),
                depth + 1,
                Some(entries),
            )?;
            for entry in entries {
                if entry.file_type()?.is_dir()
                    && let Some(name) = entry.file_name().to_str()
                {
                    self.visit(&relative_path(&parent, name), mask, depth + 1, None)?;
                }
            }
        } else {
            for entry in entries {
                self.consume_work()?;
                self.match_entry(&parent, mask, entry, depth)?;
            }
        }
        Ok(())
    }

    fn read_directory(&self, parent: &str) -> Result<Option<fs::ReadDir>> {
        let path = self.root.join(parent);
        let resolved = match path.canonicalize() {
            Ok(path) => path,
            Err(error)
                if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
            {
                return Ok(None);
            }
            Err(error) => {
                return Err(error).with_context(|| {
                    format!("could not resolve script directory {}", path.display())
                });
            }
        };
        ensure!(
            resolved.starts_with(&self.root),
            "glob directory is outside the resource directory"
        );
        let entries = match fs::read_dir(&resolved) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotADirectory => return Ok(None),
            Err(error) => {
                return Err(error).with_context(|| {
                    format!("could not read script directory {}", resolved.display())
                });
            }
        };

        Ok(Some(entries))
    }

    fn match_entry(
        &mut self,
        directory: &str,
        mask: &'pattern str,
        entry: &fs::DirEntry,
        depth: usize,
    ) -> Result<()> {
        let (basename, suffix) = mask
            .split_once('/')
            .map_or((mask.as_bytes(), ""), |(basename, suffix)| {
                (&basename.as_bytes()[..basename.len() - 1], suffix)
            });

        let filename = entry.file_name();
        let Some(filename) = filename.to_str() else {
            return Ok(());
        };
        if !wildcard_matches(basename, filename.as_bytes()) {
            return Ok(());
        }
        let file_type = entry.file_type()?;
        if suffix.is_empty() && file_type.is_file() {
            self.matches.insert(relative_path(directory, filename));
            ensure!(
                self.matches.len() <= MAX_MATCHES,
                "script glob matched more than {MAX_MATCHES} files"
            );
        } else if !suffix.is_empty() && file_type.is_dir() {
            self.visit(&relative_path(directory, filename), suffix, depth + 1, None)?;
        }
        Ok(())
    }

    fn consume_work(&mut self) -> Result<()> {
        self.remaining = self
            .remaining
            .checked_sub(1)
            .context("script glob traversal limit exceeded")?;
        Ok(())
    }
}

fn relative_path(directory: &str, name: &str) -> String {
    match (directory.is_empty(), name.is_empty()) {
        (true, _) => name.to_owned(),
        (_, true) => directory.to_owned(),
        _ => format!("{directory}/{name}"),
    }
}

fn wildcard_matches(pattern: &[u8], value: &[u8]) -> bool {
    let mut token = 0;
    let mut offset = 0;
    let mut next_after_star = None;
    while offset < value.len() {
        match pattern.get(token) {
            Some(b'*') => {
                token += 1;
                next_after_star = Some((token, offset));
            }
            Some(&byte) if byte == b'?' || byte == value[offset] => {
                token += 1;
                offset += 1;
            }
            _ => match &mut next_after_star {
                Some((after_star, consumed)) => {
                    *consumed += 1;
                    token = *after_star;
                    offset = *consumed;
                }
                None => return false,
            },
        }
    }
    pattern[token..].iter().all(|&byte| byte == b'*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recursive_glob_skips_empty_names_and_charges_every_directory() -> Result<()> {
        let root = tempfile::tempdir()?;
        fs::create_dir_all(root.path().join("a/b"))?;
        for name in ["z.lua", "a/c.lua", "a/b/d.lua", "ignored.txt"] {
            fs::write(root.path().join(name), "")?;
        }
        let expected = ["a/b/d.lua", "a/c.lua", "z.lua"].map(PathBuf::from);
        assert_eq!(expand(root.path(), "**/*.lua")?, expected);

        let run = |remaining| {
            let mut expansion = Expansion {
                root: root.path().canonicalize()?,
                visited: HashSet::new(),
                matches: BTreeSet::new(),
                remaining,
            };
            expansion.visit("", "**/*.lua", 0, None)?;
            Ok::<_, anyhow::Error>((expansion.visited.len(), expansion.remaining))
        };
        let work = 2 * (3 + 6);
        assert_eq!(run(work)?, (6, 0));
        assert_eq!(
            run(work - 1).unwrap_err().to_string(),
            "script glob traversal limit exceeded"
        );
        Ok(())
    }

    #[test]
    #[ignore = "creates 40,001 files"]
    fn recursive_glob_finds_one_script_among_40000_unrelated_files() -> Result<()> {
        let root = tempfile::tempdir()?;
        for index in 1..=40_000 {
            fs::write(root.path().join(format!("{index}.txt")), "")?;
        }
        fs::write(root.path().join("one.lua"), "")?;
        assert_eq!(expand(root.path(), "**/*.lua")?, [PathBuf::from("one.lua")]);
        Ok(())
    }
}
