use super::{
    build_release_url, extract_binary_from_archive, find_expected_sha256, parse_verifying_key, run,
    run_with_runtime, validate_archive_entry_path, verify_ed25519_signature, SemVer,
    TargetPlatform, UpdateRuntime, EMBEDDED_RELEASE_PUBKEY, UPDATE_BASE_URL_ENV,
};
use crate::cli::UpdateArgs;
use crate::commands::test_support::{
    confirmed_test_context, dry_run_test_context, init_test_output, test_context,
};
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
