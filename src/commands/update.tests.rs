use super::{
    build_http_client, build_http_client_with_timeouts, build_release_url,
    create_private_update_tempdir, download_bytes_bounded, download_to_temp_file_with_sha256,
    extract_binary_from_archive, extract_binary_from_archive_with_limits,
    extract_binary_from_file_to_staged, extract_binary_from_file_to_staged_with_limits,
    extract_binary_from_verified_file_to_staged, find_expected_sha256, is_loopback_host,
    normalize_tag, parse_verifying_key, replace_binary, replace_binary_shielded, run,
    run_with_runtime, validate_archive_entry_path, validate_download_url, verify_ed25519_signature,
    verify_sha256, verify_sha256_hex, PreReleaseIdent, SemVer, TargetPlatform, UpdateRuntime,
    EMBEDDED_RELEASE_PUBKEY, UPDATE_BASE_URL_ENV,
};
use crate::cli::{CommandContext, GlobalArgs, UpdateArgs};
use crate::commands::test_support::{
    confirmed_test_context, dry_run_test_context, init_test_output, test_context,
};
use crate::error::{CliError, EXIT_CODE_INTERRUPTED};
use crate::signal::{run_with_signal, SignalShield};
use base64::Engine;
use ed25519_dalek::{Signer, SigningKey};
use flate2::write::GzEncoder;
use flate2::Compression;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Cursor, Write};
use tempfile::tempdir;
use tokio::sync::Mutex;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

static ENV_MUTEX: Mutex<()> = Mutex::const_new(());

fn test_signing_key(seed_byte: u8) -> SigningKey {
    SigningKey::from_bytes(&[seed_byte; 32])
}

fn pubkey_base64(signing_key: &SigningKey) -> String {
    base64::engine::general_purpose::STANDARD.encode(signing_key.verifying_key().as_bytes())
}

fn sign_base64(signing_key: &SigningKey, payload: &[u8]) -> String {
    let sig = signing_key.sign(payload);
    format!(
        "{}\n",
        base64::engine::general_purpose::STANDARD.encode(sig.to_bytes())
    )
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn build_tar_gz(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let encoder = GzEncoder::new(Vec::new(), Compression::default());
    let mut builder = tar::Builder::new(encoder);
    for (name, data) in entries {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        builder.append_data(&mut header, *name, *data).unwrap();
    }
    let encoder = builder.into_inner().unwrap();
    encoder.finish().unwrap()
}

fn build_raw_tar_gz_entry(raw_name: &str, typeflag: u8, linkname: &str, data: &[u8]) -> Vec<u8> {
    let mut header = [0u8; 512];
    let name_bytes = raw_name.as_bytes();
    header[..name_bytes.len()].copy_from_slice(name_bytes);
    header[100..108].copy_from_slice(b"0000755\0");
    header[108..116].copy_from_slice(b"0000000\0");
    header[116..124].copy_from_slice(b"0000000\0");
    let size_oct = format!("{:011o}\0", data.len());
    header[124..136].copy_from_slice(size_oct.as_bytes());
    header[136..148].copy_from_slice(b"00000000000\0");
    header[148..156].copy_from_slice(b"        ");
    header[156] = typeflag;
    if !linkname.is_empty() {
        let link_bytes = linkname.as_bytes();
        header[157..157 + link_bytes.len()].copy_from_slice(link_bytes);
    }
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");

    let cksum: u32 = header.iter().map(|b| *b as u32).sum();
    let cksum_oct = format!("{:06o}\0 ", cksum);
    header[148..156].copy_from_slice(cksum_oct.as_bytes());

    let mut raw_tar = Vec::new();
    raw_tar.extend_from_slice(&header);
    raw_tar.extend_from_slice(data);
    let rem = data.len() % 512;
    if rem != 0 {
        raw_tar.resize(raw_tar.len() + (512 - rem), 0);
    }
    raw_tar.resize(raw_tar.len() + 1024, 0);

    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&raw_tar).unwrap();
    encoder.finish().unwrap()
}

fn build_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let cursor = Cursor::new(Vec::new());
    let mut writer = ZipWriter::new(cursor);
    let options = SimpleFileOptions::default();
    for (name, data) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn release_json(
    server_uri: &str,
    tag: &str,
    archive_name: &str,
    archive_len: usize,
    include_sig: bool,
) -> serde_json::Value {
    let mut assets = vec![
        json!({
            "name": archive_name,
            "browser_download_url": format!("{}/downloads/{}/{}", server_uri, tag, archive_name),
            "size": archive_len,
        }),
        json!({
            "name": "SHA256SUMS.txt",
            "browser_download_url": format!("{}/downloads/{}/SHA256SUMS.txt", server_uri, tag),
            "size": 128,
        }),
    ];
    if include_sig {
        assets.push(json!({
            "name": "SHA256SUMS.txt.sig",
            "browser_download_url": format!("{}/downloads/{}/SHA256SUMS.txt.sig", server_uri, tag),
            "size": 89,
        }));
    }
    json!({
        "tag_name": tag,
        "name": format!("Aelion Cloud CLI {}", tag),
        "html_url": format!("https://github.com/Aelion-Solutions/aelioncloud-cli/releases/tag/{}", tag),
        "published_at": "2026-12-24T12:00:00Z",
        "assets": assets,
    })
}

#[test]
fn semver_numeric_comparison_and_prerelease_precedence() {
    let v019 = SemVer::parse("0.1.9").unwrap();
    let v0110 = SemVer::parse("v0.1.10").unwrap();
    let v0142 = SemVer::parse("v0.1.42").unwrap();
    assert!(v019 < v0110);
    assert!(v0110 < v0142);

    let alpha1 = SemVer::parse("1.0.0-alpha.1").unwrap();
    let alpha2 = SemVer::parse("1.0.0-alpha.2").unwrap();
    let alpha10 = SemVer::parse("1.0.0-alpha.10").unwrap();
    let beta = SemVer::parse("1.0.0-beta.1").unwrap();
    let stable = SemVer::parse("1.0.0").unwrap();
    let stable_build = SemVer::parse("v1.0.0+build.123").unwrap();

    assert!(alpha1 < alpha2);
    assert!(alpha2 < alpha10);
    assert!(alpha10 < beta);
    assert!(beta < stable);
    assert_eq!(stable, stable_build);

    assert!(SemVer::parse("invalid").is_err());
    assert!(SemVer::parse("1.2").is_err());
    assert!(SemVer::parse("1.2.3.4").is_err());
    assert!(SemVer::parse("1.2.x").is_err());
}

#[test]
fn platform_mapping_and_release_url_builder() {
    let linux = TargetPlatform::from_os_arch("linux", "x86_64").unwrap();
    assert_eq!(
        linux.archive_name("v0.1.42"),
        "aecli-v0.1.42-linux-x64.tar.gz"
    );
    assert_eq!(linux.binary_name, "aecli");

    let linux_arm = TargetPlatform::from_os_arch("linux", "aarch64").unwrap();
    assert_eq!(
        linux_arm.archive_name("v0.1.42"),
        "aecli-v0.1.42-linux-arm64.tar.gz"
    );

    let win = TargetPlatform::from_os_arch("windows", "x86_64").unwrap();
    assert_eq!(win.archive_name("v0.1.42"), "aecli-v0.1.42-windows-x64.zip");
    assert_eq!(win.binary_name, "aecli.exe");

    let mac_arm = TargetPlatform::from_os_arch("macos", "aarch64").unwrap();
    assert_eq!(
        mac_arm.archive_name("v0.1.42"),
        "aecli-v0.1.42-macos-arm64.tar.gz"
    );

    let mac_x64 = TargetPlatform::from_os_arch("macos", "x86_64").unwrap();
    assert_eq!(
        mac_x64.archive_name("v0.1.42"),
        "aecli-v0.1.42-macos-x64.tar.gz"
    );

    assert!(TargetPlatform::from_os_arch("freebsd", "riscv64").is_err());

    assert_eq!(
        build_release_url("https://api.github.com/repos/org/repo", None).unwrap(),
        "https://api.github.com/repos/org/repo/releases/latest"
    );
    assert_eq!(
        build_release_url("https://api.github.com/repos/org/repo/releases", None).unwrap(),
        "https://api.github.com/repos/org/repo/releases/latest"
    );
    assert_eq!(
        build_release_url("http://127.0.0.1:8080", Some("0.1.42")).unwrap(),
        "http://127.0.0.1:8080/releases/tags/v0.1.42"
    );
    assert!(build_release_url("http://127.0.0.1:8080", Some("../evil")).is_err());
}

#[test]
fn pubkey_and_checksums_parsing() {
    let key = test_signing_key(7);
    let verifying_key = key.verifying_key();
    let raw_bytes = verifying_key.as_bytes();
    let b64 = base64::engine::general_purpose::STANDARD.encode(raw_bytes);
    let hex_key = hex::encode(raw_bytes);
    let mut spki = vec![
        0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
    ];
    spki.extend_from_slice(raw_bytes);
    let spki_b64 = base64::engine::general_purpose::STANDARD.encode(&spki);
    let pem = format!(
        "-----BEGIN PUBLIC KEY-----\n{}\n-----END PUBLIC KEY-----\n",
        spki_b64
    );

    assert_eq!(parse_verifying_key(&b64).unwrap(), key.verifying_key());
    assert_eq!(parse_verifying_key(&hex_key).unwrap(), key.verifying_key());
    assert_eq!(parse_verifying_key(&spki_b64).unwrap(), key.verifying_key());
    assert_eq!(parse_verifying_key(&pem).unwrap(), key.verifying_key());
    assert!(parse_verifying_key("UNCONFIGURED").is_err());
    assert!(parse_verifying_key("").is_err());
    assert!(parse_verifying_key("not-a-key").is_err());
    assert!(parse_verifying_key(EMBEDDED_RELEASE_PUBKEY).is_ok());

    let digest = "a".repeat(64);
    let sums = format!(
        "{}  aecli-v0.1.42-linux-x64.tar.gz\n{} *./aecli-v0.1.42-windows-x64.zip\n",
        digest, digest
    );
    assert_eq!(
        find_expected_sha256(sums.as_bytes(), "aecli-v0.1.42-linux-x64.tar.gz").unwrap(),
        digest
    );
    assert_eq!(
        find_expected_sha256(sums.as_bytes(), "aecli-v0.1.42-windows-x64.zip").unwrap(),
        digest
    );
    assert!(find_expected_sha256(sums.as_bytes(), "missing.tar.gz").is_err());

    let conflicting = format!(
        "{}  aecli-v0.1.42-linux-x64.tar.gz\n{}  aecli-v0.1.42-linux-x64.tar.gz\n",
        "a".repeat(64),
        "b".repeat(64)
    );
    assert!(
        find_expected_sha256(conflicting.as_bytes(), "aecli-v0.1.42-linux-x64.tar.gz").is_err()
    );
}

#[test]
fn path_traversal_validator_rejects_escape_vectors() {
    assert_eq!(validate_archive_entry_path("aecli").unwrap(), vec!["aecli"]);
    assert_eq!(
        validate_archive_entry_path("./aecli").unwrap(),
        vec!["aecli"]
    );
    assert!(validate_archive_entry_path("../aecli").is_err());
    assert!(validate_archive_entry_path("foo/../../aecli").is_err());
    assert!(validate_archive_entry_path("..\\aecli.exe").is_err());
    assert!(validate_archive_entry_path("/etc/passwd").is_err());
    assert!(validate_archive_entry_path("C:\\Windows\\evil.exe").is_err());
    assert!(validate_archive_entry_path("aecli\0.exe").is_err());
}

#[tokio::test]
async fn check_and_dry_run_do_not_download_or_modify_binary() {
    init_test_output();
    let server = MockServer::start().await;
    let platform = TargetPlatform::from_os_arch("linux", "x86_64").unwrap();
    let archive_name = platform.archive_name("v0.1.42");

    Mock::given(method("GET"))
        .and(path("/releases/latest"))
        .respond_with(ResponseTemplate::new(200).set_body_json(release_json(
            &server.uri(),
            "v0.1.42",
            &archive_name,
            1024,
            true,
        )))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path(format!("/downloads/v0.1.42/{}", archive_name)))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    let temp = tempdir().unwrap();
    let bin_path = temp.path().join("aecli");
    fs::write(&bin_path, b"original-binary").unwrap();
    let signing_key = test_signing_key(1);

    let runtime = UpdateRuntime {
        base_url: server.uri(),
        allow_http: true,
        current_version: "0.1.10".to_string(),
        release_pubkey: pubkey_base64(&signing_key),
        platform,
        target_binary_path: bin_path.clone(),
    };

    let ctx = test_context(server.uri(), temp.path().join("config.json"));
    run_with_runtime(
        &ctx,
        &UpdateArgs {
            check: true,
            version: None,
            allow_unsigned: false,
            ..Default::default()
        },
        &runtime,
    )
    .await
    .unwrap();

    let dry_ctx = dry_run_test_context(server.uri(), temp.path().join("config.json"));
    run_with_runtime(&dry_ctx, &UpdateArgs::default(), &runtime)
        .await
        .unwrap();

    assert_eq!(fs::read(&bin_path).unwrap(), b"original-binary");
}

#[tokio::test]
async fn skips_when_already_up_to_date_unless_version_pinned() {
    init_test_output();
    let server = MockServer::start().await;
    let platform = TargetPlatform::from_os_arch("linux", "x86_64").unwrap();
    let archive_name = platform.archive_name("v0.1.42");

    Mock::given(method("GET"))
        .and(path("/releases/latest"))
        .respond_with(ResponseTemplate::new(200).set_body_json(release_json(
            &server.uri(),
            "v0.1.42",
            &archive_name,
            512,
            true,
        )))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path(format!("/downloads/v0.1.42/{}", archive_name)))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&server)
        .await;

    let temp = tempdir().unwrap();
    let bin_path = temp.path().join("aecli");
    fs::write(&bin_path, b"v0.1.42-binary").unwrap();
    let signing_key = test_signing_key(2);

    let runtime = UpdateRuntime {
        base_url: server.uri(),
        allow_http: true,
        current_version: "0.1.42".to_string(),
        release_pubkey: pubkey_base64(&signing_key),
        platform,
        target_binary_path: bin_path.clone(),
    };

    let ctx = confirmed_test_context(server.uri(), temp.path().join("config.json"));
    run_with_runtime(&ctx, &UpdateArgs::default(), &runtime)
        .await
        .unwrap();

    assert_eq!(fs::read(&bin_path).unwrap(), b"v0.1.42-binary");
}

#[tokio::test]
async fn valid_signed_tar_gz_and_zip_updates_replace_binary() {
    init_test_output();

    // 1. Test .tar.gz update (Unix release format)
    {
        let server = MockServer::start().await;
        let platform = TargetPlatform::from_os_arch("linux", "x86_64").unwrap();
        let tag = "v0.2.0";
        let archive_name = platform.archive_name(tag);
        let new_binary = b"#!/bin/sh\necho aecli v0.2.0\n";
        let archive_bytes = build_tar_gz(&[
            ("./aecli", new_binary),
            ("./LICENSE", b"MIT"),
            ("./README.md", b"# aecli"),
        ]);
        let checksums = format!("{}  {}\n", sha256_hex(&archive_bytes), archive_name);
        let signing_key = test_signing_key(11);
        let signature = sign_base64(&signing_key, checksums.as_bytes());

        Mock::given(method("GET"))
            .and(path("/releases/latest"))
            .respond_with(ResponseTemplate::new(200).set_body_json(release_json(
                &server.uri(),
                tag,
                &archive_name,
                archive_bytes.len(),
                true,
            )))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/downloads/{}/SHA256SUMS.txt", tag)))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(checksums.into_bytes()))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/downloads/{}/SHA256SUMS.txt.sig", tag)))
            .respond_with(ResponseTemplate::new(200).set_body_string(signature))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/downloads/{}/{}", tag, archive_name)))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(archive_bytes))
            .mount(&server)
            .await;

        let temp = tempdir().unwrap();
        let bin_path = temp.path().join("aecli");
        fs::write(&bin_path, b"old-binary").unwrap();

        let runtime = UpdateRuntime {
            base_url: server.uri(),
            allow_http: true,
            current_version: "0.1.42".to_string(),
            release_pubkey: pubkey_base64(&signing_key),
            platform,
            target_binary_path: bin_path.clone(),
        };

        let ctx = confirmed_test_context(server.uri(), temp.path().join("config.json"));
        run_with_runtime(&ctx, &UpdateArgs::default(), &runtime)
            .await
            .unwrap();

        assert_eq!(fs::read(&bin_path).unwrap(), new_binary);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&bin_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o755);
        }
    }

    // 2. Test .zip update with pinned --version tag (Windows release format)
    {
        let server = MockServer::start().await;
        let platform = TargetPlatform::from_os_arch("windows", "x86_64").unwrap();
        let tag = "v0.1.36";
        let archive_name = platform.archive_name(tag);
        let new_binary = b"MZ-fake-windows-pe-v0.1.36";
        let archive_bytes = build_zip(&[
            ("aecli.exe", new_binary),
            ("LICENSE", b"MIT"),
            ("README.md", b"# aecli"),
        ]);
        let checksums = format!("{}  {}\n", sha256_hex(&archive_bytes), archive_name);
        let signing_key = test_signing_key(12);
        let signature = sign_base64(&signing_key, checksums.as_bytes());

        Mock::given(method("GET"))
            .and(path(format!("/releases/tags/{}", tag)))
            .respond_with(ResponseTemplate::new(200).set_body_json(release_json(
                &server.uri(),
                tag,
                &archive_name,
                archive_bytes.len(),
                true,
            )))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/downloads/{}/SHA256SUMS.txt", tag)))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(checksums.into_bytes()))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/downloads/{}/SHA256SUMS.txt.sig", tag)))
            .respond_with(ResponseTemplate::new(200).set_body_string(signature))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/downloads/{}/{}", tag, archive_name)))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(archive_bytes))
            .mount(&server)
            .await;

        let temp = tempdir().unwrap();
        let bin_path = temp.path().join("aecli.exe");
        fs::write(&bin_path, b"old-win-binary").unwrap();

        let runtime = UpdateRuntime {
            base_url: server.uri(),
            allow_http: true,
            current_version: "0.1.42".to_string(),
            release_pubkey: pubkey_base64(&signing_key),
            platform,
            target_binary_path: bin_path.clone(),
        };

        let ctx = confirmed_test_context(server.uri(), temp.path().join("config.json"));
        run_with_runtime(
            &ctx,
            &UpdateArgs {
                check: false,
                version: Some("0.1.36".to_string()),
                allow_unsigned: false,
                ..Default::default()
            },
            &runtime,
        )
        .await
        .unwrap();

        assert_eq!(fs::read(&bin_path).unwrap(), new_binary);
    }
}

#[tokio::test]
async fn tampered_signature_fails_closed_before_downloading_archive() {
    init_test_output();
    let server = MockServer::start().await;
    let platform = TargetPlatform::from_os_arch("linux", "x86_64").unwrap();
    let tag = "v0.2.0";
    let archive_name = platform.archive_name(tag);
    let archive_bytes = build_tar_gz(&[("aecli", b"new-binary")]);
    let checksums = format!("{}  {}\n", sha256_hex(&archive_bytes), archive_name);

    let trusted_key = test_signing_key(21);
    let wrong_key = test_signing_key(22);
    let bad_signature = sign_base64(&wrong_key, checksums.as_bytes());

    Mock::given(method("GET"))
        .and(path("/releases/latest"))
        .respond_with(ResponseTemplate::new(200).set_body_json(release_json(
            &server.uri(),
            tag,
            &archive_name,
            archive_bytes.len(),
            true,
        )))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/downloads/{}/SHA256SUMS.txt", tag)))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(checksums.clone().into_bytes()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/downloads/{}/SHA256SUMS.txt.sig", tag)))
        .respond_with(ResponseTemplate::new(200).set_body_string(bad_signature))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/downloads/{}/{}", tag, archive_name)))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(archive_bytes))
        .expect(0)
        .mount(&server)
        .await;

    let temp = tempdir().unwrap();
    let bin_path = temp.path().join("aecli");
    fs::write(&bin_path, b"original-binary").unwrap();

    let runtime = UpdateRuntime {
        base_url: server.uri(),
        allow_http: true,
        current_version: "0.1.42".to_string(),
        release_pubkey: pubkey_base64(&trusted_key),
        platform,
        target_binary_path: bin_path.clone(),
    };

    let ctx = confirmed_test_context(server.uri(), temp.path().join("config.json"));
    let err = run_with_runtime(&ctx, &UpdateArgs::default(), &runtime)
        .await
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("Ed25519 signature verification failed"),
        "unexpected error: {}",
        err
    );
    assert_eq!(fs::read(&bin_path).unwrap(), b"original-binary");

    // Also verify flipped-byte signature and modified SHA256SUMS.txt body fail verification.
    let valid_sig_b64 = sign_base64(&trusted_key, checksums.as_bytes());
    let mut sig_raw = base64::engine::general_purpose::STANDARD
        .decode(valid_sig_b64.trim())
        .unwrap();
    sig_raw[0] ^= 0xff;
    let flipped_sig_b64 = base64::engine::general_purpose::STANDARD.encode(&sig_raw);
    assert!(verify_ed25519_signature(
        &trusted_key.verifying_key(),
        checksums.as_bytes(),
        flipped_sig_b64.as_bytes(),
    )
    .is_err());

    let tampered_checksums = format!("{} ", checksums);
    assert!(verify_ed25519_signature(
        &trusted_key.verifying_key(),
        tampered_checksums.as_bytes(),
        valid_sig_b64.as_bytes(),
    )
    .is_err());
}

#[test]
fn node_sign_release_interop_vector_verifies_in_rust() {
    // Test vector generated by `node scripts/sign-release.mjs` using deterministic test seed 0x11*32.
    let pubkey = parse_verifying_key("0EqyMnQrtKs6E2i9RhXk5tAiSrcaAWuvhSCjMsl3hzc=").unwrap();
    let payload = b"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855  aecli-v0.1.42-linux-x64.tar.gz\n";
    let sig = b"+xEeI3nlToKXCq8tp1rJRMYmmK+CuawH+gfR/Qgsmo50pQEP3eYgZCsZwG1A5Ftf+feMnozlXSmj5rkwBQvZDQ==\n";
    verify_ed25519_signature(&pubkey, payload, sig).unwrap();
}

#[tokio::test]
async fn tampered_archive_sha256_is_rejected_even_with_allow_unsigned() {
    init_test_output();
    let server = MockServer::start().await;
    let platform = TargetPlatform::from_os_arch("linux", "x86_64").unwrap();
    let tag = "v0.2.0";
    let archive_name = platform.archive_name(tag);
    let good_archive = build_tar_gz(&[("aecli", b"legit-binary")]);
    let tampered_archive = build_tar_gz(&[("aecli", b"malicious-binary")]);
    let checksums = format!("{}  {}\n", sha256_hex(&good_archive), archive_name);
    let signing_key = test_signing_key(31);
    let signature = sign_base64(&signing_key, checksums.as_bytes());

    Mock::given(method("GET"))
        .and(path("/releases/latest"))
        .respond_with(ResponseTemplate::new(200).set_body_json(release_json(
            &server.uri(),
            tag,
            &archive_name,
            tampered_archive.len(),
            true,
        )))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/downloads/{}/SHA256SUMS.txt", tag)))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(checksums.into_bytes()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/downloads/{}/SHA256SUMS.txt.sig", tag)))
        .respond_with(ResponseTemplate::new(200).set_body_string(signature))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/downloads/{}/{}", tag, archive_name)))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(tampered_archive))
        .mount(&server)
        .await;

    let temp = tempdir().unwrap();
    let bin_path = temp.path().join("aecli");
    fs::write(&bin_path, b"original-binary").unwrap();

    let runtime = UpdateRuntime {
        base_url: server.uri(),
        allow_http: true,
        current_version: "0.1.42".to_string(),
        release_pubkey: pubkey_base64(&signing_key),
        platform,
        target_binary_path: bin_path.clone(),
    };

    let ctx = confirmed_test_context(server.uri(), temp.path().join("config.json"));
    let err_signed = run_with_runtime(&ctx, &UpdateArgs::default(), &runtime)
        .await
        .unwrap_err();
    assert!(err_signed.to_string().contains("SHA256 checksum mismatch"));

    let err_unsigned = run_with_runtime(
        &ctx,
        &UpdateArgs {
            check: false,
            version: None,
            allow_unsigned: true,
            ..Default::default()
        },
        &runtime,
    )
    .await
    .unwrap_err();
    assert!(err_unsigned
        .to_string()
        .contains("SHA256 checksum mismatch"));
    assert_eq!(fs::read(&bin_path).unwrap(), b"original-binary");
}

#[tokio::test]
async fn missing_signature_rejected_by_default_and_accepted_with_allow_unsigned() {
    init_test_output();
    let server = MockServer::start().await;
    let platform = TargetPlatform::from_os_arch("linux", "x86_64").unwrap();
    let tag = "v0.2.0";
    let archive_name = platform.archive_name(tag);
    let new_binary = b"unsigned-but-sha256-verified";
    let archive_bytes = build_tar_gz(&[("aecli", new_binary)]);
    let checksums = format!("{}  {}\n", sha256_hex(&archive_bytes), archive_name);
    let signing_key = test_signing_key(41);

    Mock::given(method("GET"))
        .and(path("/releases/latest"))
        .respond_with(ResponseTemplate::new(200).set_body_json(release_json(
            &server.uri(),
            tag,
            &archive_name,
            archive_bytes.len(),
            false,
        )))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/downloads/{}/SHA256SUMS.txt", tag)))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(checksums.into_bytes()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/downloads/{}/{}", tag, archive_name)))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(archive_bytes))
        .mount(&server)
        .await;

    let temp = tempdir().unwrap();
    let bin_path = temp.path().join("aecli");
    fs::write(&bin_path, b"original-binary").unwrap();

    let runtime = UpdateRuntime {
        base_url: server.uri(),
        allow_http: true,
        current_version: "0.1.42".to_string(),
        release_pubkey: pubkey_base64(&signing_key),
        platform,
        target_binary_path: bin_path.clone(),
    };

    let ctx = confirmed_test_context(server.uri(), temp.path().join("config.json"));
    let err = run_with_runtime(&ctx, &UpdateArgs::default(), &runtime)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("SHA256SUMS.txt.sig"));
    assert_eq!(fs::read(&bin_path).unwrap(), b"original-binary");

    run_with_runtime(
        &ctx,
        &UpdateArgs {
            check: false,
            version: None,
            allow_unsigned: true,
            ..Default::default()
        },
        &runtime,
    )
    .await
    .unwrap();
    assert_eq!(fs::read(&bin_path).unwrap(), new_binary);
}

#[tokio::test]
async fn unconfigured_pubkey_fails_closed_without_allow_unsigned() {
    init_test_output();
    let server = MockServer::start().await;
    let platform = TargetPlatform::from_os_arch("linux", "x86_64").unwrap();
    let tag = "v0.2.0";
    let archive_name = platform.archive_name(tag);
    let new_binary = b"updated-binary-unconfigured-key";
    let archive_bytes = build_tar_gz(&[("aecli", new_binary)]);
    let checksums = format!("{}  {}\n", sha256_hex(&archive_bytes), archive_name);
    let signing_key = test_signing_key(42);
    let signature = sign_base64(&signing_key, checksums.as_bytes());

    Mock::given(method("GET"))
        .and(path("/releases/latest"))
        .respond_with(ResponseTemplate::new(200).set_body_json(release_json(
            &server.uri(),
            tag,
            &archive_name,
            archive_bytes.len(),
            true,
        )))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/downloads/{}/SHA256SUMS.txt", tag)))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(checksums.into_bytes()))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/downloads/{}/SHA256SUMS.txt.sig", tag)))
        .respond_with(ResponseTemplate::new(200).set_body_string(signature))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/downloads/{}/{}", tag, archive_name)))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(archive_bytes))
        .mount(&server)
        .await;

    let temp = tempdir().unwrap();
    let bin_path = temp.path().join("aecli");
    fs::write(&bin_path, b"original-binary").unwrap();

    let runtime = UpdateRuntime {
        base_url: server.uri(),
        allow_http: true,
        current_version: "0.1.42".to_string(),
        release_pubkey: "UNCONFIGURED".to_string(),
        platform,
        target_binary_path: bin_path.clone(),
    };

    let ctx = confirmed_test_context(server.uri(), temp.path().join("config.json"));
    let err = run_with_runtime(&ctx, &UpdateArgs::default(), &runtime)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("not configured"));
    assert_eq!(fs::read(&bin_path).unwrap(), b"original-binary");

    run_with_runtime(
        &ctx,
        &UpdateArgs {
            check: false,
            version: None,
            allow_unsigned: true,
            ..Default::default()
        },
        &runtime,
    )
    .await
    .unwrap();
    assert_eq!(fs::read(&bin_path).unwrap(), new_binary);
}

#[tokio::test]
async fn path_traversal_archives_are_rejected_end_to_end() {
    init_test_output();

    // 1. Zip-slip archive (even with valid Ed25519 signature + SHA256)
    {
        let server = MockServer::start().await;
        let platform = TargetPlatform::from_os_arch("windows", "x86_64").unwrap();
        let tag = "v0.2.0";
        let archive_name = platform.archive_name(tag);
        let evil_zip = build_zip(&[("../aecli.exe", b"evil"), ("aecli.exe", b"also-here")]);
        let checksums = format!("{}  {}\n", sha256_hex(&evil_zip), archive_name);
        let signing_key = test_signing_key(51);
        let signature = sign_base64(&signing_key, checksums.as_bytes());

        Mock::given(method("GET"))
            .and(path("/releases/latest"))
            .respond_with(ResponseTemplate::new(200).set_body_json(release_json(
                &server.uri(),
                tag,
                &archive_name,
                evil_zip.len(),
                true,
            )))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/downloads/{}/SHA256SUMS.txt", tag)))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(checksums.into_bytes()))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/downloads/{}/SHA256SUMS.txt.sig", tag)))
            .respond_with(ResponseTemplate::new(200).set_body_string(signature))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/downloads/{}/{}", tag, archive_name)))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(evil_zip))
            .mount(&server)
            .await;

        let temp = tempdir().unwrap();
        let bin_path = temp.path().join("aecli.exe");
        fs::write(&bin_path, b"original-win").unwrap();

        let runtime = UpdateRuntime {
            base_url: server.uri(),
            allow_http: true,
            current_version: "0.1.42".to_string(),
            release_pubkey: pubkey_base64(&signing_key),
            platform,
            target_binary_path: bin_path.clone(),
        };

        let ctx = confirmed_test_context(server.uri(), temp.path().join("config.json"));
        let err = run_with_runtime(&ctx, &UpdateArgs::default(), &runtime)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("path traversal"));
        assert_eq!(fs::read(&bin_path).unwrap(), b"original-win");
    }

    // 2. Tar-slip, absolute path, and symlink entries in .tar.gz
    let linux = TargetPlatform::from_os_arch("linux", "x86_64").unwrap();
    let traversal_tar = build_raw_tar_gz_entry("../aecli", b'0', "", b"evil");
    let err = extract_binary_from_archive(&traversal_tar, linux).unwrap_err();
    assert!(err.to_string().contains("path traversal"));

    let abs_tar = build_raw_tar_gz_entry("/etc/passwd", b'0', "", b"evil");
    let err = extract_binary_from_archive(&abs_tar, linux).unwrap_err();
    assert!(err.to_string().contains("absolute path"));

    let symlink_tar = build_raw_tar_gz_entry("aecli", b'2', "/bin/sh", b"");
    let err = extract_binary_from_archive(&symlink_tar, linux).unwrap_err();
    assert!(err.to_string().contains("symlink"));
}

#[tokio::test]
async fn env_override_routes_run_to_wiremock_server() {
    init_test_output();
    let server = MockServer::start().await;
    let platform = TargetPlatform::current().unwrap();
    let archive_name = platform.archive_name("v9.9.9");

    Mock::given(method("GET"))
        .and(path("/releases/latest"))
        .respond_with(ResponseTemplate::new(200).set_body_json(release_json(
            &server.uri(),
            "v9.9.9",
            &archive_name,
            2048,
            false,
        )))
        .expect(1)
        .mount(&server)
        .await;

    let temp = tempdir().unwrap();
    let ctx = test_context(server.uri(), temp.path().join("config.json"));

    let result = {
        let _guard = ENV_MUTEX.lock().await;
        let previous = std::env::var(UPDATE_BASE_URL_ENV).ok();
        std::env::set_var(UPDATE_BASE_URL_ENV, server.uri());
        let res = run(
            &ctx,
            &UpdateArgs {
                check: true,
                version: None,
                allow_unsigned: false,
                ..Default::default()
            },
        )
        .await;
        match previous {
            Some(val) => std::env::set_var(UPDATE_BASE_URL_ENV, val),
            None => std::env::remove_var(UPDATE_BASE_URL_ENV),
        }
        res
    };

    result.unwrap();
}

fn human_context(host: String, config_path: std::path::PathBuf, yes: bool) -> CommandContext {
    CommandContext::new(GlobalArgs {
        host: Some(host),
        config: Some(config_path),
        json: false,
        quiet: false,
        no_color: true,
        yes,
        ..Default::default()
    })
}

fn build_zip_with_symlink(link_name: &str, target: &str) -> Vec<u8> {
    let cursor = Cursor::new(Vec::new());
    let mut writer = ZipWriter::new(cursor);
    writer
        .add_symlink(link_name, target, SimpleFileOptions::default())
        .unwrap();
    writer.finish().unwrap().into_inner()
}

fn build_zip_with_unix_mode(name: &str, data: &[u8], unix_mode: u16) -> Vec<u8> {
    let mut zip_bytes = build_zip(&[(name, data)]);
    // Patch the Central Directory header (signature PK\x01\x02):
    // byte +5 = version made by OS (3 = Unix), bytes +40..+42 = upper 16 bits of external attributes (Unix mode).
    let cd_pos = zip_bytes
        .windows(4)
        .position(|w| w == [0x50, 0x4b, 0x01, 0x02])
        .unwrap();
    zip_bytes[cd_pos + 5] = 3;
    let mode_le = unix_mode.to_le_bytes();
    zip_bytes[cd_pos + 40] = mode_le[0];
    zip_bytes[cd_pos + 41] = mode_le[1];
    zip_bytes
}

#[test]
fn embedded_release_pubkey_is_preserved_and_valid() {
    assert_eq!(
        EMBEDDED_RELEASE_PUBKEY,
        "nxs46zrzWzGhUhfYgmpK3wUgBXNTp/iYLNUt0JWZmyw="
    );
    assert!(parse_verifying_key(EMBEDDED_RELEASE_PUBKEY).is_ok());
}

#[test]
fn semver_display_prerelease_edge_cases_and_normalize_tag_validation() {
    let pre = SemVer::parse("V1.2.3-alpha.1.beta+meta").unwrap();
    assert_eq!(pre.to_string(), "1.2.3-alpha.1.beta");
    assert_eq!(SemVer::parse("1.2.3").unwrap().to_string(), "1.2.3");

    // PreReleaseIdent ordering: Numeric < AlphaNumeric
    assert!(PreReleaseIdent::Numeric(9) < PreReleaseIdent::AlphaNumeric("alpha".to_string()));
    assert!(PreReleaseIdent::AlphaNumeric("alpha".to_string()) > PreReleaseIdent::Numeric(9));
    assert!(
        PreReleaseIdent::AlphaNumeric("alpha".to_string())
            < PreReleaseIdent::AlphaNumeric("beta".to_string())
    );
    assert!(SemVer::parse("1.0.0-1").unwrap() < SemVer::parse("1.0.0-alpha").unwrap());
    assert!(SemVer::parse("1.0.0").unwrap() > SemVer::parse("1.0.0-rc.1").unwrap());

    // Error paths
    assert!(SemVer::parse("1.0.0-").is_err());
    assert!(SemVer::parse("1.0.0-alpha..1").is_err());
    assert!(SemVer::parse("1.0.0-alpha!").is_err());
    assert!(SemVer::parse("99999999999999999999999.0.0").is_err());
    assert!(SemVer::parse("1.0.0-99999999999999999999999").is_err());

    // normalize_tag cases
    assert_eq!(normalize_tag("v0.1.42").unwrap(), "v0.1.42");
    assert_eq!(normalize_tag("V0.1.42").unwrap(), "v0.1.42");
    assert_eq!(normalize_tag("0.1.42").unwrap(), "v0.1.42");
    for bad_tag in [
        "",
        "   ",
        ".",
        "v",
        "V",
        ".1.0",
        "-1.0",
        "../v1.0.0",
        "v1/2",
    ] {
        assert!(
            normalize_tag(bad_tag).is_err(),
            "expected normalize_tag to reject {:?}",
            bad_tag
        );
    }
}

#[test]
fn download_url_pubkey_signature_and_checksums_reject_malformed_inputs() {
    // URL scheme validation
    assert!(validate_download_url("https://github.com/org/repo/file.tar.gz", false).is_ok());
    assert!(validate_download_url("http://127.0.0.1:8080/file.tar.gz", true).is_ok());
    assert!(validate_download_url("http://localhost:8080/file.tar.gz", true).is_ok());
    assert!(validate_download_url("http://[::1]:8080/file.tar.gz", true).is_ok());
    assert!(validate_download_url("http://example.com/file.tar.gz", false).is_err());
    // Even with allow_http=true, non-loopback HTTP and embedded userinfo MUST be rejected
    assert!(validate_download_url("http://example.com/file.tar.gz", true).is_err());
    assert!(validate_download_url("http://10.0.0.1/file.tar.gz", true).is_err());
    assert!(validate_download_url("http://localhost:@evil.example/file.tar.gz", true).is_err());
    assert!(validate_download_url("https://user:pass@github.com/file.tar.gz", false).is_err());
    assert!(validate_download_url("ftp://example.com/file.tar.gz", true).is_err());
    assert!(validate_download_url("file:///etc/passwd", true).is_err());
    assert!(validate_download_url("not-a-url", true).is_err());

    // Pubkey parsing error branches
    assert!(parse_verifying_key("-----BEGIN PUBLIC KEY-----\n-----END PUBLIC KEY-----").is_err());
    let short_b64 = base64::engine::general_purpose::STANDARD.encode([1u8; 16]);
    assert!(parse_verifying_key(&short_b64).is_err());
    let bad_spki = base64::engine::general_purpose::STANDARD.encode([0u8; 44]);
    assert!(parse_verifying_key(&bad_spki).is_err());

    // Signature verification error branches
    let key = test_signing_key(77).verifying_key();
    assert!(verify_ed25519_signature(&key, b"payload", &[0xff, 0xfe]).is_err());
    assert!(verify_ed25519_signature(&key, b"payload", b"!!!not-base64!!!").is_err());
    let short_sig = base64::engine::general_purpose::STANDARD.encode([0u8; 32]);
    assert!(verify_ed25519_signature(&key, b"payload", short_sig.as_bytes()).is_err());

    // Checksums parsing error branches & duplicate identical entries
    assert!(find_expected_sha256(&[0xff, 0xfe], "a.tar.gz").is_err());
    assert!(find_expected_sha256(b"orphan-token-without-filename\n", "a.tar.gz").is_err());
    assert!(find_expected_sha256(b"shorthex  a.tar.gz\n", "a.tar.gz").is_err());
    let digest = "a".repeat(64);
    let with_comments = format!(
        "# comment line\n\n{}  a.tar.gz\n{}  ./a.tar.gz\n",
        digest, digest
    );
    assert_eq!(
        find_expected_sha256(with_comments.as_bytes(), "a.tar.gz").unwrap(),
        digest
    );

    // verify_sha256 error branches
    assert!(verify_sha256(b"hello", "not-hex").is_err());
    assert!(verify_sha256(b"hello", "abcd").is_err());
    assert!(verify_sha256(b"hello", &"0".repeat(64)).is_err());
}

#[test]
fn archive_extraction_blocks_bombs_links_devices_duplicates_and_corruption() {
    let linux = TargetPlatform::from_os_arch("linux", "x86_64").unwrap();
    let windows = TargetPlatform::from_os_arch("windows", "x86_64").unwrap();

    // 1. Tar.gz hardlink, FIFO, char device, block device
    let hardlink_tar = build_raw_tar_gz_entry("aecli", b'1', "other", b"");
    assert!(extract_binary_from_archive(&hardlink_tar, linux)
        .unwrap_err()
        .to_string()
        .contains("symlink/hardlink"));

    for typeflag in *b"346" {
        let dev_tar = build_raw_tar_gz_entry("devnode", typeflag, "", b"");
        assert!(extract_binary_from_archive(&dev_tar, linux)
            .unwrap_err()
            .to_string()
            .contains("special device/FIFO"));
    }

    // 2. Tar.gz decompression bomb via oversized decoy entry BEFORE binary
    let decoy = vec![0u8; 128 * 1024];
    let bomb_tar = build_tar_gz(&[("README.md", &decoy), ("aecli", b"bin")]);
    let bomb_err =
        extract_binary_from_archive_with_limits(&bomb_tar, linux, 16 * 1024, 32 * 1024, 16)
            .unwrap_err();
    assert!(
        bomb_err.to_string().contains("safety limit") || bomb_err.to_string().contains("Corrupt"),
        "unexpected bomb error: {}",
        bomb_err
    );

    // 3. Tar.gz oversized binary, excess entry count, duplicate binary, empty binary, missing binary, corrupt data
    let big_bin_tar = build_tar_gz(&[("aecli", &[b'A'; 4096])]);
    assert!(
        extract_binary_from_archive_with_limits(&big_bin_tar, linux, 1024, 65536, 16)
            .unwrap_err()
            .to_string()
            .contains("safety limit")
    );

    let many_tar = build_tar_gz(&[("a", b"1"), ("b", b"2"), ("aecli", b"bin")]);
    assert!(
        extract_binary_from_archive_with_limits(&many_tar, linux, 4096, 65536, 2)
            .unwrap_err()
            .to_string()
            .contains("entry count")
    );

    let dup_tar = build_tar_gz(&[("aecli", b"first"), ("./aecli", b"second")]);
    assert!(extract_binary_from_archive(&dup_tar, linux)
        .unwrap_err()
        .to_string()
        .contains("duplicate"));

    let empty_tar = build_tar_gz(&[("aecli", b"")]);
    assert!(extract_binary_from_archive(&empty_tar, linux)
        .unwrap_err()
        .to_string()
        .contains("empty"));

    let missing_tar = build_tar_gz(&[("README.md", b"docs")]);
    assert!(extract_binary_from_archive(&missing_tar, linux)
        .unwrap_err()
        .to_string()
        .contains("not found"));

    assert!(extract_binary_from_archive(b"not-a-gzip-stream", linux).is_err());

    // 4. Zip symlink, FIFO special file, oversized binary, excess entry count, duplicate, empty, missing, corrupt
    let symlink_zip = build_zip_with_symlink("aecli.exe", "/etc/passwd");
    assert!(extract_binary_from_archive(&symlink_zip, windows)
        .unwrap_err()
        .to_string()
        .contains("symlink"));

    let fifo_zip = build_zip_with_unix_mode("pipe", b"", 0o010644);
    assert!(extract_binary_from_archive(&fifo_zip, windows)
        .unwrap_err()
        .to_string()
        .contains("special file"));

    let big_zip = build_zip(&[("aecli.exe", &[b'Z'; 4096])]);
    assert!(
        extract_binary_from_archive_with_limits(&big_zip, windows, 1024, 65536, 16)
            .unwrap_err()
            .to_string()
            .contains("safety limit")
    );

    let many_zip = build_zip(&[("a", b"1"), ("b", b"2"), ("aecli.exe", b"bin")]);
    assert!(
        extract_binary_from_archive_with_limits(&many_zip, windows, 4096, 65536, 2)
            .unwrap_err()
            .to_string()
            .contains("entry count")
    );

    let dup_zip = build_zip(&[("aecli.exe", b"one"), ("./aecli.exe", b"two")]);
    assert!(extract_binary_from_archive(&dup_zip, windows)
        .unwrap_err()
        .to_string()
        .contains("duplicate"));

    let empty_zip = build_zip(&[("aecli.exe", b"")]);
    assert!(extract_binary_from_archive(&empty_zip, windows)
        .unwrap_err()
        .to_string()
        .contains("empty"));

    let missing_zip = build_zip(&[("README.md", b"docs")]);
    assert!(extract_binary_from_archive(&missing_zip, windows)
        .unwrap_err()
        .to_string()
        .contains("not found"));

    assert!(extract_binary_from_archive(b"not-a-zip", windows).is_err());

    // 5. Unsupported archive extension
    let unsupported = TargetPlatform {
        slug: "custom",
        archive_ext: "7z",
        binary_name: "aecli",
    };
    assert!(matches!(
        extract_binary_from_archive(b"data", unsupported),
        Err(CliError::Config(_))
    ));
}

#[test]
fn replace_binary_handles_fresh_install_stale_backup_and_invalid_targets() {
    let temp = tempdir().unwrap();

    // Fresh install (no pre-existing file)
    let fresh_path = temp.path().join("aecli-fresh.exe");
    replace_binary(&fresh_path, b"fresh-binary-v1").unwrap();
    assert_eq!(fs::read(&fresh_path).unwrap(), b"fresh-binary-v1");

    // Replacing existing binary (cleans up stale .old backup on Windows, atomic persist with 0o755 on Unix)
    let stale_old = temp.path().join("aecli-fresh.exe.old");
    fs::write(&stale_old, b"stale-old-backup").unwrap();
    replace_binary(&fresh_path, b"updated-binary-v2").unwrap();
    assert_eq!(fs::read(&fresh_path).unwrap(), b"updated-binary-v2");
    #[cfg(windows)]
    assert!(!stale_old.exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&fresh_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755);
    }

    // Target is a directory -> refused cleanly
    let dir_target = temp.path().join("subdir");
    fs::create_dir(&dir_target).unwrap();
    let err = replace_binary(&dir_target, b"binary").unwrap_err();
    assert!(err.to_string().contains("directory"));
    assert!(dir_target.is_dir());

    // Non-existent parent directory -> clean Config error
    let missing_parent = temp.path().join("does-not-exist").join("aecli");
    assert!(matches!(
        replace_binary(&missing_parent, b"binary"),
        Err(CliError::Config(_))
    ));
}

#[tokio::test]
async fn download_bytes_bounded_enforces_size_limit_http_status_and_redirect_limit() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/too-large"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![b'X'; 4096]))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/ok"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"small-body".to_vec()))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/missing"))
        .respond_with(ResponseTemplate::new(404).set_body_string("Not Found"))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/loop"))
        .respond_with(
            ResponseTemplate::new(302).insert_header("location", format!("{}/loop", server.uri())),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/bad-redirect-scheme"))
        .respond_with(
            ResponseTemplate::new(302).insert_header("location", "ftp://example.com/aecli.tar.gz"),
        )
        .mount(&server)
        .await;

    let client = build_http_client("0.1.0", true).unwrap();

    assert_eq!(
        download_bytes_bounded(&client, &format!("{}/ok", server.uri()), true, 1024)
            .await
            .unwrap(),
        b"small-body"
    );

    let err = download_bytes_bounded(&client, &format!("{}/too-large", server.uri()), true, 512)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("safety limit"));

    let err = download_bytes_bounded(&client, &format!("{}/missing", server.uri()), true, 1024)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("404"));

    let err = download_bytes_bounded(&client, &format!("{}/loop", server.uri()), true, 1024)
        .await
        .unwrap_err();
    assert!(matches!(err, CliError::Network(_)));

    let err = download_bytes_bounded(
        &client,
        &format!("{}/bad-redirect-scheme", server.uri()),
        true,
        1024,
    )
    .await
    .unwrap_err();
    assert!(matches!(err, CliError::Network(_)));

    // HTTPS-only client rejects http:// upfront
    let https_only = build_http_client("0.1.0", false).unwrap();
    let err = download_bytes_bounded(&https_only, &format!("{}/ok", server.uri()), false, 1024)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("insecure scheme"));
}

#[tokio::test]
async fn fetch_release_errors_missing_assets_and_human_output_branches() {
    init_test_output();
    let platform = TargetPlatform::from_os_arch("linux", "x86_64").unwrap();
    let temp = tempdir().unwrap();
    let bin_path = temp.path().join("aecli");
    fs::write(&bin_path, b"orig").unwrap();
    let signing_key = test_signing_key(88);

    // 1. GitHub API HTTP error branches (404, 403 rate limit, 403 forbidden, 429, 500, invalid JSON)
    for (status_code, body, expected_substr) in [
        (404u16, "Not Found", "404"),
        (403, "API rate limit exceeded", "rate limit"),
        (429, "rate limit exceeded", "rate limit"),
        (403, "Repository access blocked", "rejected"),
        (
            500,
            "Internal Server Error",
            "Failed to fetch release metadata",
        ),
        (200, "not-json", "Failed to parse GitHub release metadata"),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/releases/latest"))
            .respond_with(ResponseTemplate::new(status_code).set_body_string(body))
            .mount(&server)
            .await;

        let runtime = UpdateRuntime {
            base_url: server.uri(),
            allow_http: true,
            current_version: "0.1.0".to_string(),
            release_pubkey: pubkey_base64(&signing_key),
            platform,
            target_binary_path: bin_path.clone(),
        };
        let ctx = confirmed_test_context(server.uri(), temp.path().join("config.json"));
        let err = run_with_runtime(&ctx, &UpdateArgs::default(), &runtime)
            .await
            .unwrap_err();
        assert!(
            err.to_string().contains(expected_substr),
            "status {} expected {:?}, got {}",
            status_code,
            expected_substr,
            err
        );
    }

    // 2. Missing platform asset & missing SHA256SUMS.txt
    {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/releases/latest"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "tag_name": "v0.9.0",
                "assets": []
            })))
            .mount(&server)
            .await;
        let runtime = UpdateRuntime {
            base_url: server.uri(),
            allow_http: true,
            current_version: "0.1.0".to_string(),
            release_pubkey: pubkey_base64(&signing_key),
            platform,
            target_binary_path: bin_path.clone(),
        };
        let ctx = confirmed_test_context(server.uri(), temp.path().join("config.json"));
        let err = run_with_runtime(&ctx, &UpdateArgs::default(), &runtime)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("does not contain an archive"));

        // Human check summary with missing asset and unconfigured pubkey
        let unconf_runtime = UpdateRuntime {
            release_pubkey: "UNCONFIGURED".to_string(),
            ..runtime
        };
        let hctx = human_context(server.uri(), temp.path().join("config.json"), true);
        run_with_runtime(
            &hctx,
            &UpdateArgs {
                check: true,
                version: None,
                allow_unsigned: false,
                ..Default::default()
            },
            &unconf_runtime,
        )
        .await
        .unwrap();
    }

    {
        let server = MockServer::start().await;
        let archive_name = platform.archive_name("v0.9.0");
        Mock::given(method("GET"))
            .and(path("/releases/latest"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "tag_name": "v0.9.0",
                "assets": [{
                    "name": archive_name,
                    "browser_download_url": format!("{}/dl/{}", server.uri(), archive_name),
                    "size": 100
                }]
            })))
            .mount(&server)
            .await;
        let runtime = UpdateRuntime {
            base_url: server.uri(),
            allow_http: true,
            current_version: "0.1.0".to_string(),
            release_pubkey: pubkey_base64(&signing_key),
            platform,
            target_binary_path: bin_path.clone(),
        };
        let ctx = confirmed_test_context(server.uri(), temp.path().join("config.json"));
        let err = run_with_runtime(&ctx, &UpdateArgs::default(), &runtime)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("SHA256SUMS.txt"));
    }

    // 3. Human output for check (update available & up to date), dry-run up-to-date, and full human update (signed + tampered-sig with allow-unsigned)
    {
        let server = MockServer::start().await;
        let tag = "v0.5.0";
        let archive_name = platform.archive_name(tag);
        let new_binary = b"#!/bin/sh\necho v0.5.0\n";
        let archive_bytes = build_tar_gz(&[("aecli", new_binary)]);
        let checksums = format!("{}  {}\n", sha256_hex(&archive_bytes), archive_name);
        let valid_sig = sign_base64(&signing_key, checksums.as_bytes());

        Mock::given(method("GET"))
            .and(path("/releases/latest"))
            .respond_with(ResponseTemplate::new(200).set_body_json(release_json(
                &server.uri(),
                tag,
                &archive_name,
                archive_bytes.len(),
                true,
            )))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/downloads/{}/SHA256SUMS.txt", tag)))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(checksums.into_bytes()))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/downloads/{}/SHA256SUMS.txt.sig", tag)))
            .respond_with(ResponseTemplate::new(200).set_body_string(valid_sig))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/downloads/{}/{}", tag, archive_name)))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(archive_bytes))
            .mount(&server)
            .await;

        let runtime = UpdateRuntime {
            base_url: server.uri(),
            allow_http: true,
            current_version: "0.1.0".to_string(),
            release_pubkey: pubkey_base64(&signing_key),
            platform,
            target_binary_path: bin_path.clone(),
        };

        let hctx = human_context(server.uri(), temp.path().join("config.json"), true);
        // Human check (update available, signed, pubkey configured)
        run_with_runtime(
            &hctx,
            &UpdateArgs {
                check: true,
                version: None,
                allow_unsigned: false,
                ..Default::default()
            },
            &runtime,
        )
        .await
        .unwrap();

        // Quiet check suppresses summary output cleanly
        let quiet_ctx = CommandContext::new(GlobalArgs {
            host: Some(server.uri()),
            config: Some(temp.path().join("config.json")),
            json: false,
            quiet: true,
            no_color: true,
            yes: true,
            ..Default::default()
        });
        run_with_runtime(
            &quiet_ctx,
            &UpdateArgs {
                check: true,
                version: None,
                allow_unsigned: false,
                ..Default::default()
            },
            &runtime,
        )
        .await
        .unwrap();

        // Human signed update
        run_with_runtime(&hctx, &UpdateArgs::default(), &runtime)
            .await
            .unwrap();
        assert_eq!(fs::read(&bin_path).unwrap(), new_binary);

        // Up-to-date in human, dry-run, and check-human with unconfigured pubkey
        let up_to_date_runtime = UpdateRuntime {
            current_version: "0.5.0".to_string(),
            ..runtime.clone()
        };
        run_with_runtime(&hctx, &UpdateArgs::default(), &up_to_date_runtime)
            .await
            .unwrap();
        let dry_ctx = dry_run_test_context(server.uri(), temp.path().join("config.json"));
        run_with_runtime(&dry_ctx, &UpdateArgs::default(), &up_to_date_runtime)
            .await
            .unwrap();
        run_with_runtime(
            &hctx,
            &UpdateArgs {
                check: true,
                version: None,
                allow_unsigned: false,
                ..Default::default()
            },
            &UpdateRuntime {
                release_pubkey: "UNCONFIGURED".to_string(),
                ..up_to_date_runtime
            },
        )
        .await
        .unwrap();

        // Forged / wrong-key signature MUST STILL FAIL even when --allow-unsigned is passed!
        let wrong_key = test_signing_key(99);
        let rotated_runtime = UpdateRuntime {
            current_version: "0.1.0".to_string(),
            release_pubkey: pubkey_base64(&wrong_key),
            ..runtime.clone()
        };
        let forged_err = run_with_runtime(
            &hctx,
            &UpdateArgs {
                check: false,
                version: None,
                allow_unsigned: true,
                ..Default::default()
            },
            &rotated_runtime,
        )
        .await
        .unwrap_err();
        assert!(
            forged_err
                .to_string()
                .contains("Ed25519 signature verification failed"),
            "forged signature must never be swallowed by --allow-unsigned, got: {}",
            forged_err
        );

        // Non-interactive update without --yes fails loudly instead of silently cancelling
        let unconfirmed_ctx = human_context(server.uri(), temp.path().join("config.json"), false);
        let confirm_err = run_with_runtime(&unconfirmed_ctx, &UpdateArgs::default(), &runtime)
            .await
            .unwrap_err();
        assert!(matches!(confirm_err, CliError::Config(_)));
    }
}

#[tokio::test]
async fn env_override_rejects_invalid_url_and_disallowed_scheme() {
    init_test_output();
    let temp = tempdir().unwrap();
    let ctx = test_context(
        "https://panel.example.com".to_string(),
        temp.path().join("config.json"),
    );

    let _guard = ENV_MUTEX.lock().await;
    let previous = std::env::var(UPDATE_BASE_URL_ENV).ok();

    std::env::set_var(UPDATE_BASE_URL_ENV, "not-a-valid-url");
    let invalid_res = run(&ctx, &UpdateArgs::default()).await;

    std::env::set_var(UPDATE_BASE_URL_ENV, "ftp://releases.example.com");
    let scheme_res = run(&ctx, &UpdateArgs::default()).await;

    std::env::set_var(UPDATE_BASE_URL_ENV, "http://releases.example.com");
    let non_loopback_http_res = run(&ctx, &UpdateArgs::default()).await;

    match previous {
        Some(val) => std::env::set_var(UPDATE_BASE_URL_ENV, val),
        None => std::env::remove_var(UPDATE_BASE_URL_ENV),
    }

    assert!(matches!(invalid_res, Err(CliError::Config(_))));
    assert!(matches!(scheme_res, Err(CliError::Config(_))));
    assert!(matches!(non_loopback_http_res, Err(CliError::Config(_))));

    assert!(is_loopback_host(
        &reqwest::Url::parse("http://localhost:8080").unwrap()
    ));
    assert!(is_loopback_host(
        &reqwest::Url::parse("http://sub.localhost:8080").unwrap()
    ));
    assert!(is_loopback_host(
        &reqwest::Url::parse("http://127.0.0.1:8080").unwrap()
    ));
    assert!(is_loopback_host(
        &reqwest::Url::parse("http://[::1]:8080").unwrap()
    ));
    assert!(!is_loopback_host(
        &reqwest::Url::parse("http://example.com").unwrap()
    ));
    assert!(!is_loopback_host(
        &reqwest::Url::parse("data:text/plain,hello").unwrap()
    ));
}

#[tokio::test]
async fn update_http_client_enforces_timeouts_and_streaming_download_to_temp_file() {
    let server = MockServer::start().await;
    let payload: Vec<u8> = (0..131_072usize).map(|i| ((i * 7) % 251) as u8).collect();
    let expected_hash = sha256_hex(&payload);

    Mock::given(method("GET"))
        .and(path("/slow-asset"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(std::time::Duration::from_millis(250))
                .set_body_bytes(b"late".to_vec()),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/stream-asset"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(payload.clone()))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/missing-asset"))
        .respond_with(ResponseTemplate::new(404).set_body_string("Not Found"))
        .mount(&server)
        .await;

    // 1. Timeout enforcement on update HTTP client
    let short_timeout_client = build_http_client_with_timeouts(
        "0.1.0",
        true,
        std::time::Duration::from_millis(50),
        std::time::Duration::from_millis(50),
    )
    .unwrap();
    let timeout_err = download_to_temp_file_with_sha256(
        &short_timeout_client,
        &format!("{}/slow-asset", server.uri()),
        true,
        1024,
    )
    .await
    .unwrap_err();
    assert!(matches!(timeout_err, CliError::Network(_)));
    assert!(timeout_err.to_string().contains("timed out"));

    // 2. Streaming download to temp file computes exact SHA256, cleans up on drop, and enforces cap
    let client = build_http_client("0.1.0", true).unwrap();
    let (temp_path, actual_hash, written) = download_to_temp_file_with_sha256(
        &client,
        &format!("{}/stream-asset", server.uri()),
        true,
        1024 * 1024,
    )
    .await
    .unwrap();
    assert_eq!(written, payload.len() as u64);
    assert_eq!(actual_hash, expected_hash);
    assert_eq!(fs::read(&temp_path).unwrap(), payload);
    let tracked = temp_path.to_path_buf();
    drop(temp_path);
    assert!(!tracked.exists(), "TempPath must delete file on drop");

    let cap_err = download_to_temp_file_with_sha256(
        &client,
        &format!("{}/stream-asset", server.uri()),
        true,
        4096,
    )
    .await
    .unwrap_err();
    assert!(cap_err.to_string().contains("safety limit"));

    let err_404 = download_to_temp_file_with_sha256(
        &client,
        &format!("{}/missing-asset", server.uri()),
        true,
        1024,
    )
    .await
    .unwrap_err();
    assert!(err_404.to_string().contains("404"));

    // 3. verify_sha256_hex invalid actual hex/length branches
    assert!(verify_sha256_hex("not-hex", &"a".repeat(64)).is_err());
    assert!(verify_sha256_hex("abcd", &"a".repeat(64)).is_err());
}

#[tokio::test]
async fn streaming_extract_and_shielded_binary_swap_survive_ctrl_c_intact() {
    let temp = tempdir().unwrap();

    // 1. Streaming file-to-staged extraction for both tar.gz and zip
    let linux = TargetPlatform::from_os_arch("linux", "x86_64").unwrap();
    let new_linux_bin: Vec<u8> = (0..80_000usize).map(|i| (i % 251) as u8).collect();
    let tar_bytes = build_tar_gz(&[("aecli", &new_linux_bin)]);
    let tar_path = temp.path().join("release.tar.gz");
    fs::write(&tar_path, &tar_bytes).unwrap();

    let target_bin = temp.path().join("aecli");
    fs::write(&target_bin, b"old-aecli-binary").unwrap();

    let staged = extract_binary_from_file_to_staged(&tar_path, linux, &target_bin).unwrap();
    assert_eq!(fs::read(staged.path()).unwrap(), new_linux_bin);

    // Unsupported archive format error on file-to-staged path
    let unsupported = TargetPlatform {
        slug: "custom",
        archive_ext: "7z",
        binary_name: "aecli",
    };
    assert!(matches!(
        extract_binary_from_file_to_staged_with_limits(
            &tar_path,
            unsupported,
            &target_bin,
            1024,
            2048,
            16
        ),
        Err(CliError::Config(_))
    ));

    // 2. If Ctrl+C was already signaled before entering swap, replace_binary_shielded aborts
    //    without touching the existing binary.
    let pre_interrupted_shield = std::sync::Arc::new(SignalShield::new());
    pre_interrupted_shield.mark_interrupted();
    let err = replace_binary_shielded(target_bin.clone(), staged, &pre_interrupted_shield)
        .await
        .unwrap_err();
    assert!(matches!(err, CliError::Interrupted(_)));
    assert_eq!(err.exit_code_u8(), EXIT_CODE_INTERRUPTED);
    assert_eq!(fs::read(&target_bin).unwrap(), b"old-aecli-binary");

    // 3. When Ctrl+C fires while the binary swap critical section is active, run_with_signal
    //    waits for the atomic swap to complete so the binary on disk is NEVER half-swapped.
    let shield = std::sync::Arc::new(SignalShield::new());
    let shield_for_cmd = std::sync::Arc::clone(&shield);
    let staged_for_swap =
        extract_binary_from_file_to_staged(&tar_path, linux, &target_bin).unwrap();
    let target_for_cmd = target_bin.clone();

    let entered = std::sync::Arc::new(tokio::sync::Notify::new());
    let entered_clone = std::sync::Arc::clone(&entered);
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let (ctrl_c_tx, ctrl_c_rx) = tokio::sync::oneshot::channel::<()>();

    let cmd = async move {
        let outer_guard = shield_for_cmd.enter_owned();
        entered_clone.notify_one();
        tokio::task::spawn_blocking(move || {
            let _guard = outer_guard;
            let _ = release_rx.recv();
            super::replace_binary_from_staged(&target_for_cmd, staged_for_swap)
        })
        .await
        .map_err(|err| CliError::Config(err.to_string()))??;
        Ok(())
    };

    let driver = async move {
        entered.notified().await;
        let _ = ctrl_c_tx.send(());
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let _ = release_tx.send(());
    };
    let signal_fut = async move {
        let _ = ctrl_c_rx.await;
    };

    let (res, ()) = tokio::join!(run_with_signal(cmd, signal_fut, &shield), driver);
    let interrupted_err = res.unwrap_err();
    assert!(matches!(interrupted_err, CliError::Interrupted(_)));
    assert_eq!(interrupted_err.exit_code_u8(), EXIT_CODE_INTERRUPTED);
    assert_eq!(
        fs::read(&target_bin).unwrap(),
        new_linux_bin,
        "target binary must be completely replaced and never left missing after deferred Ctrl+C"
    );
}

#[tokio::test]
async fn fleet_update_validation_guards_work_offline() {
    let temp = tempdir().unwrap();
    let cfg = temp.path().join("config.json");
    let ctx = CommandContext::new(GlobalArgs {
        host: Some("http://127.0.0.1:1".to_string()),
        config: Some(cfg),
        json: true,
        quiet: true,
        no_color: true,
        ..Default::default()
    });

    // --all-nodes without --rolling is rejected
    let err = super::run_update_all_nodes(
        &ctx,
        &UpdateArgs {
            all_nodes: true,
            rolling: false,
            ..Default::default()
        },
        std::time::Duration::from_millis(5),
        std::time::Duration::from_secs(1),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, CliError::Config(_)));

    // Invalid channel rejected
    let err = super::run_check_all(
        &ctx,
        &UpdateArgs {
            check_all: true,
            channel: Some("alpha".to_string()),
            ..Default::default()
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, CliError::Config(_)));

    // --drain without fleet target rejected
    let err = super::run(
        &ctx,
        &UpdateArgs {
            drain: true,
            ..Default::default()
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, CliError::Config(_)));
}

#[tokio::test]
async fn fleet_update_check_all_node_all_nodes_and_panel_work_via_rest() {
    use crate::commands::test_support::{
        cleanup_config, save_authenticated_config, success_envelope,
    };
    use crate::config::AuthKind;

    init_test_output();
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/api/system/update-status"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(
            serde_json::json!({
                "currentVersion": "0.9.0",
                "latestVersion": "0.9.1",
                "updateAvailable": true,
                "channel": "stable",
                "nodes": [
                    {
                        "nodeId": "node_1",
                        "nodeName": "Node Alpha",
                        "status": "online",
                        "currentVersion": "0.9.0",
                        "latestVersion": "0.9.1",
                        "updateAvailable": true
                    }
                ]
            }),
        )))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/nodes/node_1/update"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(
            serde_json::json!({ "status": "updating", "nodeId": "node_1" }),
        )))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/api/nodes/node_1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(
            serde_json::json!({
                "id": "node_1",
                "name": "Node Alpha",
                "status": "online",
                "isConnected": true,
                "createdAt": "2026-05-01T10:00:00Z"
            }),
        )))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/api/system/update"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_envelope(
            serde_json::json!({ "status": "updating" }),
        )))
        .mount(&server)
        .await;

    let temp = tempdir().unwrap();
    let cfg = temp.path().join("config.json");
    save_authenticated_config(&cfg, &server.uri(), AuthKind::Jwt, "tok_fleet_upd");

    for (is_json, is_dry_run) in [(true, false), (false, true), (false, false)] {
        let ctx = CommandContext::new(GlobalArgs {
            host: Some(server.uri()),
            config: Some(cfg.clone()),
            json: is_json,
            quiet: true,
            no_color: true,
            dry_run: is_dry_run,
            ..Default::default()
        });

        super::run_check_all(
            &ctx,
            &UpdateArgs {
                check_all: true,
                channel: Some("stable".to_string()),
                ..Default::default()
            },
        )
        .await
        .unwrap();

        super::run_update_node(
            &ctx,
            &UpdateArgs {
                node: Some("node_1".to_string()),
                drain: true,
                channel: Some("stable".to_string()),
                ..Default::default()
            },
            "node_1",
        )
        .await
        .unwrap();

        super::run_update_all_nodes(
            &ctx,
            &UpdateArgs {
                all_nodes: true,
                rolling: true,
                drain: true,
                channel: Some("stable".to_string()),
                ..Default::default()
            },
            std::time::Duration::from_millis(5),
            std::time::Duration::from_secs(5),
        )
        .await
        .unwrap();

        super::run_update_panel(
            &ctx,
            &UpdateArgs {
                panel: true,
                channel: Some("stable".to_string()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    }

    cleanup_config(&cfg);
}

#[test]
fn verified_open_file_extraction_uses_private_tempdir_and_rejects_digest_mismatch() {
    let private_dir = create_private_update_tempdir().unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(private_dir.path())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o700);
    }

    let linux = TargetPlatform::from_os_arch("linux", "x86_64").unwrap();
    let payload = b"#!/bin/sh\necho verified-aecli\n";
    let tar_bytes = build_tar_gz(&[("aecli", payload)]);
    let expected_sha = sha256_hex(&tar_bytes);

    let archive_path = private_dir.path().join("release.tar.gz");
    fs::write(&archive_path, &tar_bytes).unwrap();
    let target_bin = private_dir.path().join("aecli");

    let open_file = fs::File::open(&archive_path).unwrap();
    let (staged, verified_sha) =
        extract_binary_from_verified_file_to_staged(open_file, &expected_sha, linux, &target_bin)
            .unwrap();
    assert_eq!(verified_sha, expected_sha);
    assert_eq!(fs::read(staged.path()).unwrap(), payload);

    // Mismatched expected SHA256 must fail before extracting anything
    let open_file_bad = fs::File::open(&archive_path).unwrap();
    let wrong_sha = "0".repeat(64);
    let err =
        extract_binary_from_verified_file_to_staged(open_file_bad, &wrong_sha, linux, &target_bin)
            .unwrap_err();
    assert!(
        err.to_string().to_ascii_lowercase().contains("sha256")
            || err.to_string().to_ascii_lowercase().contains("mismatch")
    );
}

#[test]
fn allow_http_loopback_validation_rejects_non_loopback_and_userinfo() {
    assert!(validate_download_url("http://127.0.0.1:9000/a.tar.gz", true).is_ok());
    assert!(validate_download_url("http://localhost:9000/a.tar.gz", true).is_ok());
    assert!(validate_download_url("http://[::1]:9000/a.tar.gz", true).is_ok());
    assert!(validate_download_url("https://github.com/org/repo/a.tar.gz", false).is_ok());
    assert!(validate_download_url("http://example.com/a.tar.gz", true).is_err());
    assert!(validate_download_url("http://192.168.1.5/a.tar.gz", true).is_err());
    assert!(validate_download_url("http://localhost:@evil.example/a.tar.gz", true).is_err());
    assert!(validate_download_url("https://user@github.com/org/repo/a.tar.gz", false).is_err());
}
