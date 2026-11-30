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
    expansion.visit("", &pattern, 0)?;
    Ok(expansion.matches.into_iter().map(PathBuf::from).collect())
}

struct Expansion<'pattern> {
    root: PathBuf,
    visited: HashSet<(String, &'pattern str)>,
    matches: BTreeSet<String>,
    remaining: usize,
}

impl<'pattern> Expansion<'pattern> {
    fn visit(&mut self, directory: &str, pattern: &'pattern str, depth: usize) -> Result<()> {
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
        let path = self.root.join(&parent);
        let resolved = match path.canonicalize() {
            Ok(path) => path,
            Err(error)
                if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) =>
            {
                return Ok(());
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
            Err(error) if error.kind() == ErrorKind::NotADirectory => return Ok(()),
            Err(error) => {
                return Err(error).with_context(|| {
                    format!("could not read script directory {}", resolved.display())
                });
            }
        };

        if let Some(suffix) = mask.strip_prefix("**") {
            self.visit(&parent, &mask[1..], depth + 1)?;
            self.visit(&parent, suffix.trim_start_matches('/'), depth + 1)?;
            for entry in entries {
                self.consume_work()?;
                let entry = entry?;
                if entry.file_type()?.is_dir()
                    && let Some(name) = entry.file_name().to_str()
                {
                    self.visit(&relative_path(&parent, name), mask, depth + 1)?;
                }
            }
        } else {
            self.match_entries(&parent, mask, entries, depth)?;
        }
        Ok(())
    }

    fn match_entries(
        &mut self,
        directory: &str,
        mask: &'pattern str,
        entries: fs::ReadDir,
        depth: usize,
    ) -> Result<()> {
        let (basename, suffix) = mask
            .split_once('/')
            .map_or((mask.as_bytes(), ""), |(basename, suffix)| {
                (&basename.as_bytes()[..basename.len() - 1], suffix)
            });
        for entry in entries {
            self.consume_work()?;
            let entry = entry?;
            let filename = entry.file_name();
            let Some(filename) = filename.to_str() else {
                continue;
            };
            if !wildcard_matches(basename, filename.as_bytes()) {
                continue;
            }
            let file_type = entry.file_type()?;
            if suffix.is_empty() && file_type.is_file() {
                self.matches.insert(relative_path(directory, filename));
                ensure!(
                    self.matches.len() <= MAX_MATCHES,
                    "script glob matched more than {MAX_MATCHES} files"
                );
            } else if !suffix.is_empty() && file_type.is_dir() {
                self.visit(&relative_path(directory, filename), suffix, depth + 1)?;
            }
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
