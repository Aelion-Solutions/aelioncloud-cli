use crate::error::{CliError, Result};
use std::fs;
use std::path::{Path, PathBuf};

pub const IGNORE_FILE_NAME: &str = ".aelionignore";

#[derive(Debug, Clone)]
struct IgnoreRule {
    pattern: String,
    negated: bool,
    dir_only: bool,
    anchored: bool,
    has_slash: bool,
}

#[derive(Debug, Clone, Default)]
pub struct IgnoreMatcher {
    rules: Vec<IgnoreRule>,
}

impl IgnoreMatcher {
    pub fn from_dir(root: &Path) -> Result<Self> {
        let ignore_path = root.join(IGNORE_FILE_NAME);
        if !ignore_path.is_file() {
            return Ok(Self::default());
        }
        let content = fs::read_to_string(&ignore_path)?;
        Ok(Self::from_str(&content))
    }

    pub fn from_str(content: &str) -> Self {
        let mut rules = Vec::new();
        for raw_line in content.lines() {
            let trimmed = raw_line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let (negated, rest) = if let Some(stripped) = trimmed.strip_prefix('!') {
                (true, stripped)
            } else {
                (false, trimmed)
            };
            let rest = rest.trim();
            if rest.is_empty() {
                continue;
            }
            let dir_only = rest.ends_with('/');
            let rest = rest.trim_end_matches('/');
            let (anchored, rest) = if let Some(stripped) = rest.strip_prefix('/') {
                (true, stripped)
            } else {
                (false, rest)
            };
            if rest.is_empty() {
                continue;
            }
            let has_slash = rest.contains('/');
            rules.push(IgnoreRule {
                pattern: rest.to_string(),
                negated,
                dir_only,
                anchored,
                has_slash,
            });
        }
        Self { rules }
    }

    pub fn is_ignored(&self, rel_path: &str, is_dir: bool) -> bool {
        let normalized = rel_path.trim_start_matches('/').trim_end_matches('/');
        if normalized.is_empty() {
            return false;
        }

        // Always ignore .git directory and anything inside it.
        if normalized == ".git" || normalized.starts_with(".git/") {
            return true;
        }
        // Always ignore .aelionignore itself from packaged/diffed template files.
        if normalized == IGNORE_FILE_NAME {
            return true;
        }

        let mut ignored = false;
        for rule in &self.rules {
            if rule_matches(rule, normalized, is_dir) {
                ignored = !rule.negated;
            }
        }
        ignored
    }
}

fn rule_matches(rule: &IgnoreRule, rel_path: &str, is_dir: bool) -> bool {
    if rule.dir_only {
        if is_dir && match_target(rule, rel_path) {
            return true;
        }
        // Also match files inside an ignored directory.
        let parts: Vec<&str> = rel_path.split('/').collect();
        for i in 1..parts.len() {
            let prefix = parts[..i].join("/");
            if match_target(rule, &prefix) {
                return true;
            }
        }
        return false;
    }

    match_target(rule, rel_path)
}

fn match_target(rule: &IgnoreRule, rel_path: &str) -> bool {
    if rule.anchored || rule.has_slash {
        glob_match(&rule.pattern, rel_path)
    } else {
        let basename = rel_path.rsplit('/').next().unwrap_or(rel_path);
        glob_match(&rule.pattern, basename) || glob_match(&rule.pattern, rel_path)
    }
}

/// Glob matcher supporting `*` (non-slash), `**` (any including `/`), and `?` (single non-slash).
pub(crate) fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    glob_match_slice(&p, &t)
}

fn glob_match_slice(p: &[char], t: &[char]) -> bool {
    let mut pi = 0;
    let mut ti = 0;
    let mut star_pi: Option<usize> = None;
    let mut star_ti = 0;

    while ti < t.len() {
        if pi + 1 < p.len() && p[pi] == '*' && p[pi + 1] == '*' {
            // Skip consecutive '*' and optional following '/'
            let mut next_pi = pi + 2;
            while next_pi < p.len() && p[next_pi] == '*' {
                next_pi += 1;
            }
            if next_pi < p.len() && p[next_pi] == '/' {
                // `**/` can match zero or more path segments.
                if glob_match_slice(&p[next_pi + 1..], &t[ti..]) {
                    return true;
                }
                if t[ti] == '/' && glob_match_slice(&p[next_pi + 1..], &t[ti + 1..]) {
                    return true;
                }
            } else if glob_match_slice(&p[next_pi..], &t[ti..]) {
                return true;
            }
            ti += 1;
            continue;
        }

        if pi < p.len() && p[pi] == '*' {
            star_pi = Some(pi);
            star_ti = ti;
            pi += 1;
        } else if pi < p.len() && ((p[pi] == '?' && t[ti] != '/') || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if let Some(sp) = star_pi {
            if t[star_ti] == '/' {
                return false;
            }
            star_ti += 1;
            ti = star_ti;
            pi = sp + 1;
        } else {
            return false;
        }
    }

    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }

    pi == p.len()
}

#[derive(Debug, Clone)]
pub struct LocalFileEntry {
    pub rel_path: String,
    pub full_path: PathBuf,
    pub size: u64,
}

/// Collects regular files under `root` respecting `.aelionignore`, skipping `.git` and symlinks.
pub fn collect_local_files(root: &Path) -> Result<Vec<LocalFileEntry>> {
    if !root.exists() {
        return Err(CliError::Config(format!(
            "Directory not found: {}",
            root.display()
        )));
    }
    if !root.is_dir() {
        return Err(CliError::Config(format!(
            "Path is not a directory: {}",
            root.display()
        )));
    }

    let matcher = IgnoreMatcher::from_dir(root)?;
    let mut entries = Vec::new();
    walk_dir(root, root, &matcher, &mut entries)?;
    entries.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    Ok(entries)
}

fn walk_dir(
    root: &Path,
    current: &Path,
    matcher: &IgnoreMatcher,
    out: &mut Vec<LocalFileEntry>,
) -> Result<()> {
    let mut dir_entries: Vec<fs::DirEntry> = Vec::new();
    for entry in fs::read_dir(current)? {
        dir_entries.push(entry?);
    }
    dir_entries.sort_by_key(|e| e.file_name());

    for entry in dir_entries {
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() {
            continue;
        }

        let rel = path
            .strip_prefix(root)
            .map_err(|err| CliError::Config(format!("Failed to compute relative path: {}", err)))?;
        let rel_path = rel
            .components()
            .filter_map(|c| c.as_os_str().to_str())
            .collect::<Vec<_>>()
            .join("/");

        if rel_path.is_empty() {
            continue;
        }

        let is_dir = meta.is_dir();
        if matcher.is_ignored(&rel_path, is_dir) {
            continue;
        }

        if is_dir {
            walk_dir(root, &path, matcher, out)?;
        } else if meta.is_file() {
            out.push(LocalFileEntry {
                rel_path,
                full_path: path,
                size: meta.len(),
            });
        }
    }

    Ok(())
}

#[cfg(test)]
#[path = "ignore.tests.rs"]
mod tests;
