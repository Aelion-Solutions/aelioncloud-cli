use crate::error::{CliError, Result};
use std::fs;
use std::path::{Path, PathBuf};

pub const IGNORE_FILE_NAME: &str = ".aelionignore";
pub const MAX_IGNORE_FILE_BYTES: u64 = 1024 * 1024;
pub const MAX_WALK_DEPTH: usize = 64;
pub const MAX_COLLECTED_FILES: usize = 20_000;
pub const MAX_TOTAL_PACK_BYTES: u64 = 512 * 1024 * 1024;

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
        let meta = match fs::symlink_metadata(&ignore_path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => return Err(err.into()),
        };
        if meta.file_type().is_symlink() {
            return Err(CliError::Config(format!(
                "Refusing to read symlinked {} file: {}",
                IGNORE_FILE_NAME,
                ignore_path.display()
            )));
        }
        if !meta.is_file() {
            return Ok(Self::default());
        }
        if meta.len() > MAX_IGNORE_FILE_BYTES {
            return Err(CliError::Config(format!(
                "{} exceeds maximum allowed size ({} bytes)",
                IGNORE_FILE_NAME, MAX_IGNORE_FILE_BYTES
            )));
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GlobToken {
    DoubleStarSlash,
    DoubleStar,
    Star,
    Question,
    Literal(char),
}

fn tokenize_glob(pattern: &[char]) -> Vec<GlobToken> {
    let mut tokens = Vec::with_capacity(pattern.len());
    let mut i = 0;
    while i < pattern.len() {
        if pattern[i] == '*' {
            let mut stars = 1usize;
            while i + stars < pattern.len() && pattern[i + stars] == '*' {
                stars += 1;
            }
            if stars >= 2 {
                if i + stars < pattern.len() && pattern[i + stars] == '/' {
                    if tokens.last() != Some(&GlobToken::DoubleStarSlash) {
                        tokens.push(GlobToken::DoubleStarSlash);
                    }
                    i += stars + 1;
                } else {
                    if tokens.last() != Some(&GlobToken::DoubleStar) {
                        tokens.push(GlobToken::DoubleStar);
                    }
                    i += stars;
                }
            } else {
                if tokens.last() != Some(&GlobToken::Star) {
                    tokens.push(GlobToken::Star);
                }
                i += 1;
            }
        } else if pattern[i] == '?' {
            tokens.push(GlobToken::Question);
            i += 1;
        } else {
            tokens.push(GlobToken::Literal(pattern[i]));
            i += 1;
        }
    }
    tokens
}

/// Linear/DP O(n * m) glob matcher supporting `*` (non-slash), `**` (any including `/`),
/// `**/` (zero or more directory segments), and `?` (single non-slash).
pub(crate) fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let tokens = tokenize_glob(&p);
    let n = t.len();

    let mut prev = vec![false; n + 1];
    let mut curr = vec![false; n + 1];
    prev[0] = true;

    for token in tokens {
        curr.fill(false);
        match token {
            GlobToken::DoubleStarSlash => {
                // Matches zero characters OR any prefix ending at '/'.
                let mut seen = false;
                for j in 0..=n {
                    if j > 0 && t[j - 1] == '/' && seen {
                        curr[j] = true;
                    }
                    if prev[j] {
                        curr[j] = true;
                        seen = true;
                    }
                }
            }
            GlobToken::DoubleStar => {
                // Matches zero or more of any character (including '/').
                let mut seen = false;
                for j in 0..=n {
                    if prev[j] {
                        seen = true;
                    }
                    if seen {
                        curr[j] = true;
                    }
                }
            }
            GlobToken::Star => {
                // Matches zero or more non-'/' characters.
                let mut active = false;
                for j in 0..=n {
                    if prev[j] {
                        active = true;
                    }
                    if active {
                        curr[j] = true;
                    }
                    if j < n && t[j] == '/' {
                        active = false;
                    }
                }
            }
            GlobToken::Question => {
                for j in 0..n {
                    if prev[j] && t[j] != '/' {
                        curr[j + 1] = true;
                    }
                }
            }
            GlobToken::Literal(ch) => {
                for j in 0..n {
                    if prev[j] && t[j] == ch {
                        curr[j + 1] = true;
                    }
                }
            }
        }
        std::mem::swap(&mut prev, &mut curr);
    }

    prev[n]
}

#[derive(Debug, Clone)]
pub struct LocalFileEntry {
    pub rel_path: String,
    pub full_path: PathBuf,
    pub size: u64,
}

#[derive(Debug, Clone, Copy)]
pub struct CollectLimits {
    pub max_depth: usize,
    pub max_files: usize,
    pub max_total_bytes: u64,
}

impl Default for CollectLimits {
    fn default() -> Self {
        Self {
            max_depth: MAX_WALK_DEPTH,
            max_files: MAX_COLLECTED_FILES,
            max_total_bytes: MAX_TOTAL_PACK_BYTES,
        }
    }
}

/// Collects regular files under `root` respecting `.aelionignore`, rejecting symlinks and
/// non-UTF-8 paths, and bounding recursion depth, file count, and total size.
pub fn collect_local_files(root: &Path) -> Result<Vec<LocalFileEntry>> {
    collect_local_files_with_limits(root, CollectLimits::default())
}

pub fn collect_local_files_with_limits(
    root: &Path,
    limits: CollectLimits,
) -> Result<Vec<LocalFileEntry>> {
    let root_meta = match fs::symlink_metadata(root) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Err(CliError::Config(format!(
                "Directory not found: {}",
                root.display()
            )));
        }
        Err(err) => return Err(err.into()),
    };
    if root_meta.file_type().is_symlink() {
        return Err(CliError::Config(format!(
            "Refusing symlinked root directory: {}",
            root.display()
        )));
    }
    if !root_meta.is_dir() {
        return Err(CliError::Config(format!(
            "Path is not a directory: {}",
            root.display()
        )));
    }

    let matcher = IgnoreMatcher::from_dir(root)?;
    let mut entries = Vec::new();
    let mut total_bytes: u64 = 0;
    walk_dir(
        root,
        root,
        0,
        limits,
        &matcher,
        &mut entries,
        &mut total_bytes,
    )?;
    entries.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    Ok(entries)
}

fn rel_path_to_strict_utf8(rel: &Path) -> Result<String> {
    let mut segments = Vec::new();
    for component in rel.components() {
        match component {
            std::path::Component::Normal(os_seg) => {
                let seg = os_seg.to_str().ok_or_else(|| {
                    CliError::Config(format!(
                        "Refusing non-UTF-8 path segment under '{}'",
                        rel.display()
                    ))
                })?;
                if seg.is_empty() || seg == "." || seg == ".." || seg.contains('\0') {
                    return Err(CliError::Config(format!(
                        "Refusing unsafe path segment '{}'",
                        seg
                    )));
                }
                segments.push(seg);
            }
            std::path::Component::CurDir => {}
            _ => {
                return Err(CliError::Config(format!(
                    "Refusing unsafe relative path '{}'",
                    rel.display()
                )));
            }
        }
    }
    Ok(segments.join("/"))
}

fn walk_dir(
    root: &Path,
    current: &Path,
    depth: usize,
    limits: CollectLimits,
    matcher: &IgnoreMatcher,
    out: &mut Vec<LocalFileEntry>,
    total_bytes: &mut u64,
) -> Result<()> {
    if depth > limits.max_depth {
        return Err(CliError::Config(format!(
            "Directory recursion depth exceeds maximum allowed limit ({}) at '{}'",
            limits.max_depth,
            current.display()
        )));
    }

    let mut dir_entries: Vec<fs::DirEntry> = Vec::new();
    for entry in fs::read_dir(current)? {
        dir_entries.push(entry?);
    }
    dir_entries.sort_by_key(|e| e.file_name());

    for entry in dir_entries {
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        let rel = path
            .strip_prefix(root)
            .map_err(|err| CliError::Config(format!("Failed to compute relative path: {}", err)))?;
        let rel_path = rel_path_to_strict_utf8(rel)?;

        if rel_path.is_empty() {
            continue;
        }

        // Skip .git before symlink rejection so git-internal symlinks don't break deploys,
        // while rejecting all symlinks in deployable project paths.
        if rel_path == ".git" || rel_path.starts_with(".git/") {
            continue;
        }

        if meta.file_type().is_symlink() {
            return Err(CliError::Config(format!(
                "Refusing symlink in template directory: '{}'",
                rel_path
            )));
        }

        let is_dir = meta.is_dir();
        if matcher.is_ignored(&rel_path, is_dir) {
            continue;
        }

        if is_dir {
            walk_dir(root, &path, depth + 1, limits, matcher, out, total_bytes)?;
        } else if meta.is_file() {
            if out.len() >= limits.max_files {
                return Err(CliError::Config(format!(
                    "Template directory exceeds maximum allowed file count ({})",
                    limits.max_files
                )));
            }
            let file_size = meta.len();
            let next_total = total_bytes.saturating_add(file_size);
            if next_total > limits.max_total_bytes {
                return Err(CliError::Config(format!(
                    "Template directory exceeds maximum allowed total size ({} bytes)",
                    limits.max_total_bytes
                )));
            }
            *total_bytes = next_total;
            out.push(LocalFileEntry {
                rel_path,
                full_path: path,
                size: file_size,
            });
        }
    }

    Ok(())
}

#[cfg(test)]
#[path = "ignore.tests.rs"]
mod tests;
