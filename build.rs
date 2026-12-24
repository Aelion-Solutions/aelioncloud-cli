use std::path::PathBuf;

const CLI_SDK_SCHEMA_FILES: &[&str] = &[
    "CliApiErrorEnvelope.schema.json",
    "CliLoginRequest.schema.json",
    "CliLoginResponse.schema.json",
    "CliUser.schema.json",
    "CliServer.schema.json",
    "CliNode.schema.json",
    "CliNodeHealth.schema.json",
    "CliPublicHealth.schema.json",
    "CliDetailedHealth.schema.json",
];

// Default Ed25519 public key used to verify `SHA256SUMS.txt.sig` during `aecli update`.
// Override at build time via `AELION_RELEASE_PUBKEY` (32-byte raw Ed25519 public key in base64
// or 64-char hex, or an SPKI DER base64/PEM public key).
// While set to this placeholder, `aecli update` fails closed unless `--allow-unsigned` is passed.
const DEFAULT_RELEASE_PUBKEY: &str = "UNCONFIGURED";

fn main() {
    validate_cli_sdk_schemas();

    let profile = std::env::var("PROFILE").unwrap_or_else(|_| "unknown".to_string());
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".to_string());
    let rustc_version = std::process::Command::new(rustc)
        .arg("--version")
        .output()
        .ok()
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "rustc (unknown)".to_string());

    let build_version = resolve_build_version();
    let release_pubkey = resolve_release_pubkey();
    println!("cargo:rustc-env=AELION_BUILD_VERSION={}", build_version);
    println!("cargo:rustc-env=AELION_RELEASE_TYPE={}", profile);
    println!("cargo:rustc-env=AELION_RUSTC_VERSION={}", rustc_version);
    println!("cargo:rustc-env=AELION_RELEASE_PUBKEY={}", release_pubkey);
    println!("cargo:rerun-if-env-changed=AECLI_VERSION");
    println!("cargo:rerun-if-env-changed=AELION_VERSION");
    println!("cargo:rerun-if-env-changed=AELION_RELEASE_PUBKEY");
    println!("cargo:rerun-if-changed=.git/HEAD");
    println!("cargo:rerun-if-changed=.git/refs");
}

fn resolve_release_pubkey() -> String {
    let raw = std::env::var("AELION_RELEASE_PUBKEY").unwrap_or_default();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return DEFAULT_RELEASE_PUBKEY.to_string();
    }

    // Normalize PEM / multi-line values into a single line because `cargo:rustc-env`
    // does not support embedded newlines.
    let single_line: String = trimmed
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with("-----"))
        .collect();

    if single_line.is_empty() {
        DEFAULT_RELEASE_PUBKEY.to_string()
    } else {
        single_line
    }
}

fn resolve_build_version() -> String {
    for key in ["AECLI_VERSION", "AELION_VERSION"] {
        if let Ok(val) = std::env::var(key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }

    let fallback = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".to_string());
    let mut parts = fallback.trim_start_matches('v').split('.');
    let (Some(major), Some(minor)) = (parts.next(), parts.next()) else {
        return fallback;
    };
    let major_minor = format!("{}.{}", major, minor);

    let is_shallow = git_stdout(&["rev-parse", "--is-shallow-repository"]);
    if is_shallow.as_deref() != Some("false") {
        return fallback;
    }

    let base_tag = format!("refs/tags/v{}.0", major_minor);
    let has_base = std::process::Command::new("git")
        .args(["rev-parse", "--verify", "--quiet", &base_tag])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);

    let count = if has_base {
        git_stdout(&["rev-list", "--count", &format!("{}..HEAD", base_tag)])
    } else {
        git_stdout(&["rev-list", "--count", "HEAD"])
    };

    match count {
        Some(n) if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) => {
            format!("{}.{}", major_minor, n)
        }
        _ => fallback,
    }
}

fn git_stdout(args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("git").args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8(out.stdout).ok()?.trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

fn validate_cli_sdk_schemas() {
    let manifest_dir =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is not set"));
    let local_schema_dir = manifest_dir.join("schemas/cli-sdk");

    println!("cargo:rerun-if-changed={}", local_schema_dir.display());

    for file_name in CLI_SDK_SCHEMA_FILES {
        let schema_path = local_schema_dir.join(file_name);
        if !schema_path.is_file() {
            panic!(
                "missing CLI SDK schema {}; vendor schema snapshots with `scripts\\sync-cli-sdk.ps1 -Repo <repo> -Ref <tag-or-sha>` or `scripts\\sync-cli-sdk.ps1 -Repo <local-repo> -Worktree`, or `scripts/sync-cli-sdk.sh --repo <repo> --ref <tag-or-sha>` or `scripts/sync-cli-sdk.sh --repo <local-repo> --worktree` before building the CLI",
                schema_path.display()
            );
        }
    }
}
