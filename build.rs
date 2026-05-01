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

    println!("cargo:rustc-env=AELION_RELEASE_TYPE={}", profile);
    println!("cargo:rustc-env=AELION_RUSTC_VERSION={}", rustc_version);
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
