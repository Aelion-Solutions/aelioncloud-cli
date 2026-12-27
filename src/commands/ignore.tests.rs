use super::{
    collect_local_files, collect_local_files_with_limits, glob_match, CollectLimits, IgnoreMatcher,
    IGNORE_FILE_NAME,
};
use std::fs;
use std::time::Instant;
use tempfile::tempdir;

#[test]
fn glob_match_supports_wildcards_and_doublestar() {
    assert!(glob_match("*.log", "latest.log"));
    assert!(!glob_match("*.log", "logs/latest.log"));
    assert!(glob_match("logs/*.log", "logs/latest.log"));
    assert!(glob_match("logs/**/*.log", "logs/2026/latest.log"));
    assert!(glob_match("logs/**/*.log", "logs/latest.log"));
    assert!(glob_match("config?.yml", "config1.yml"));
    assert!(!glob_match("config?.yml", "config12.yml"));
    assert!(!glob_match("a?b", "a/b"));
    assert!(glob_match("**/cache/**", "a/b/cache/x.bin"));
    assert!(glob_match("cache/**", "cache/file.dat"));
}

#[test]
fn ignore_matcher_handles_comments_dirs_anchored_and_negation() {
    let rules = "\
# comment
*.log
logs/
/root-only.txt
!important.log
plugins/*.tmp
";
    let matcher = IgnoreMatcher::from_str(rules);

    assert!(matcher.is_ignored(".git", true));
    assert!(matcher.is_ignored(".git/config", false));
    assert!(matcher.is_ignored(IGNORE_FILE_NAME, false));
    assert!(!matcher.is_ignored("", false));

    assert!(matcher.is_ignored("server.log", false));
    assert!(matcher.is_ignored("sub/server.log", false));
    assert!(!matcher.is_ignored("important.log", false));
    assert!(matcher.is_ignored("logs", true));
    assert!(matcher.is_ignored("logs/latest.txt", false));
    assert!(matcher.is_ignored("root-only.txt", false));
    assert!(!matcher.is_ignored("sub/root-only.txt", false));
    assert!(matcher.is_ignored("plugins/a.tmp", false));
    assert!(!matcher.is_ignored("plugins/a.jar", false));
}

#[test]
fn collect_local_files_respects_aelionignore_and_skips_git() {
    let dir = tempdir().unwrap();
    fs::create_dir_all(dir.path().join(".git")).unwrap();
    fs::write(dir.path().join(".git/HEAD"), "ref: refs/heads/main").unwrap();
    fs::create_dir_all(dir.path().join("logs")).unwrap();
    fs::write(dir.path().join("logs/latest.log"), "log").unwrap();
    fs::create_dir_all(dir.path().join("plugins")).unwrap();
    fs::write(dir.path().join("plugins/core.jar"), b"jar").unwrap();
    fs::write(dir.path().join("plugins/debug.tmp"), b"tmp").unwrap();
    fs::write(dir.path().join("server.properties"), "motd=hi").unwrap();
    fs::write(
        dir.path().join(IGNORE_FILE_NAME),
        "logs/\n*.tmp\n# keep core\n",
    )
    .unwrap();

    let files = collect_local_files(dir.path()).unwrap();
    let rels: Vec<&str> = files.iter().map(|f| f.rel_path.as_str()).collect();
    assert_eq!(rels, vec!["plugins/core.jar", "server.properties"]);
}

#[test]
fn collect_local_files_rejects_missing_or_non_dir() {
    let dir = tempdir().unwrap();
    let missing = dir.path().join("does-not-exist");
    assert!(collect_local_files(&missing).is_err());

    let file = dir.path().join("plain.txt");
    fs::write(&file, "x").unwrap();
    assert!(collect_local_files(&file).is_err());
}

#[test]
fn glob_match_is_polynomial_on_adversarial_patterns() {
    let start = Instant::now();
    let adversarial_text = "a".repeat(100);
    assert!(!glob_match("a*a*a*a*a*a*a*a*a*a*a*b", &adversarial_text));

    let adversarial_dirs = "a/".repeat(50);
    assert!(!glob_match(
        "**/**/**/**/**/**/**/**/**/**/b",
        &adversarial_dirs
    ));

    let elapsed = start.elapsed();
    assert!(
        elapsed.as_millis() < 50,
        "glob_match took too long on adversarial inputs: {:?}",
        elapsed
    );
}

#[test]
fn collect_local_files_enforces_depth_file_count_and_size_bounds() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("a.txt"), "12345").unwrap();
    fs::write(dir.path().join("b.txt"), "12345").unwrap();

    // Max file count enforced
    let too_many = collect_local_files_with_limits(
        dir.path(),
        CollectLimits {
            max_depth: 10,
            max_files: 1,
            max_total_bytes: 1024,
        },
    );
    assert!(too_many.is_err());

    // Max total bytes enforced
    let too_big = collect_local_files_with_limits(
        dir.path(),
        CollectLimits {
            max_depth: 10,
            max_files: 10,
            max_total_bytes: 8,
        },
    );
    assert!(too_big.is_err());

    // Max depth enforced
    let deep = dir.path().join("d1").join("d2").join("d3");
    fs::create_dir_all(&deep).unwrap();
    fs::write(deep.join("leaf.txt"), "x").unwrap();
    let too_deep = collect_local_files_with_limits(
        dir.path(),
        CollectLimits {
            max_depth: 2,
            max_files: 100,
            max_total_bytes: 1024,
        },
    );
    assert!(too_deep.is_err());

    #[cfg(unix)]
    {
        let sym_dir = tempdir().unwrap();
        let target = sym_dir.path().join("target.txt");
        fs::write(&target, "hi").unwrap();
        std::os::unix::fs::symlink(&target, sym_dir.path().join("link.txt")).unwrap();
        assert!(collect_local_files(sym_dir.path()).is_err());
    }
}
