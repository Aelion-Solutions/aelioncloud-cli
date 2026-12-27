#!/bin/sh
# Official installer for Aelion Cloud CLI (aecli) on Linux and macOS.
#
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/Aelion-Solutions/aelioncloud-cli/main/scripts/install.sh | sh
#   curl -fsSL https://raw.githubusercontent.com/Aelion-Solutions/aelioncloud-cli/main/scripts/install.sh | sh -s -- --version v0.1.59
#
# Options:
#   --version <tag>       Pin a specific release tag (e.g. v0.1.59 or 0.1.59). Defaults to latest.
#   --install-dir <dir>   Destination directory. Defaults to /usr/local/bin (root) or ~/.local/bin.
#   --allow-unsigned      Allow install when SHA256SUMS.txt.sig is missing or no Ed25519 verifier
#                         is installed (SHA256 is still enforced; invalid signatures always fail).
#   -h, --help            Show this help message.
#
# Environment variables:
#   AECLI_VERSION         Pin a specific release tag (overridden by --version).
#   AECLI_INSTALL_DIR     Destination directory (overridden by --install-dir).
#   AECLI_ALLOW_UNSIGNED  Set to 1/true to enable --allow-unsigned.
#   AECLI_REPO            GitHub repo slug. Defaults to Aelion-Solutions/aelioncloud-cli.
#   AECLI_RELEASE_PUBKEY  Override embedded Ed25519 release public key (raw 32-byte base64/SPKI/PEM).

set -eu

REPO="${AECLI_REPO:-Aelion-Solutions/aelioncloud-cli}"
GITHUB_API="${AECLI_GITHUB_API:-https://api.github.com}"
DOWNLOAD_BASE="${AECLI_DOWNLOAD_BASE:-https://github.com/${REPO}/releases/download}"
DEFAULT_RELEASE_PUBKEY="nxs46zrzWzGhUhfYgmpK3wUgBXNTp/iYLNUt0JWZmyw="
if [ "${AECLI_RELEASE_PUBKEY+set}" = "set" ]; then
  RELEASE_PUBKEY="${AECLI_RELEASE_PUBKEY}"
else
  RELEASE_PUBKEY="${DEFAULT_RELEASE_PUBKEY}"
fi

VERSION="${AECLI_VERSION:-}"
INSTALL_DIR="${AECLI_INSTALL_DIR:-}"
ALLOW_UNSIGNED=0
case "${AECLI_ALLOW_UNSIGNED:-}" in
  1|true|TRUE|yes|YES) ALLOW_UNSIGNED=1 ;;
esac

MAX_META_BYTES=4194304
MAX_SUMS_BYTES=1048576
MAX_SIG_BYTES=16384
MAX_BINARY_BYTES=268435456
MAX_DECOMPRESSED_BYTES=285212672
MAX_ARCHIVE_ENTRIES=1024
MAX_REDIRECTS=10

log() {
  printf '%s\n' "$*"
}

warn() {
  printf 'warn: %s\n' "$*" >&2
}

fail() {
  printf 'error: %s\n' "$*" >&2
  exit 1
}

usage() {
  cat <<'EOF'
Official installer for Aelion Cloud CLI (aecli).

Usage:
  install.sh [--version <tag>] [--install-dir <dir>] [--allow-unsigned]

Options:
  --version <tag>       Pin a specific release tag (e.g. v0.1.59).
  --install-dir <dir>   Target installation directory.
  --allow-unsigned      Allow missing signature or missing Ed25519 verifier (invalid signatures always fail).
  -h, --help            Show this help message.
EOF
}

parse_args() {
  while [ $# -gt 0 ]; do
    case "$1" in
      --version)
        [ $# -ge 2 ] || fail "--version requires a value"
        VERSION="$2"
        shift 2
        ;;
      --version=*)
        VERSION="${1#--version=}"
        shift
        ;;
      --install-dir)
        [ $# -ge 2 ] || fail "--install-dir requires a value"
        INSTALL_DIR="$2"
        shift 2
        ;;
      --install-dir=*)
        INSTALL_DIR="${1#--install-dir=}"
        shift
        ;;
      --allow-unsigned)
        ALLOW_UNSIGNED=1
        shift
        ;;
      -h|--help)
        usage
        exit 0
        ;;
      *)
        fail "unknown option '$1' (run with --help for usage)"
        ;;
    esac
  done
}

need_cmd() {
  command -v "$1" >/dev/null 2>&1 || fail "required command '$1' was not found in PATH"
}

require_safe_url() {
  url="$1"
  # Reject control characters, whitespace, or userinfo (@) in the URL authority
  # (e.g. http://localhost:@evil.com would otherwise bypass naive prefix matching).
  case "$url" in
    *[[:space:]]*|*[[:cntrl:]]*)
      fail "refusing malformed URL '${url}'"
      ;;
  esac
  authority="${url#*://}"
  authority="${authority%%/*}"
  authority="${authority%%\?*}"
  authority="${authority%%#*}"
  case "$authority" in
    ""|*@*)
      fail "refusing URL with missing host or embedded userinfo '${url}'"
      ;;
  esac
  if printf '%s' "$url" | grep -Eq '^https://[^/@[:space:]]+(/.*)?$'; then
    return 0
  fi
  if printf '%s' "$url" | grep -Eq '^http://(localhost|127\.0\.0\.1|\[::1\])(:[0-9]+)?(/.*)?$'; then
    return 0
  fi
  fail "refusing insecure URL '${url}' (HTTPS is required)"
}

check_file_size_limit() {
  file="$1"
  max_bytes="$2"
  label="$3"
  actual_size="$(wc -c < "$file" | tr -d '[:space:]')"
  if [ "$actual_size" -gt "$max_bytes" ]; then
    rm -f "$file"
    fail "download rejected: '${label}' (${actual_size} bytes) exceeds safety limit (${max_bytes} bytes)"
  fi
}

fetch_to_stdout() {
  url="$1"
  max_bytes="${2:-$MAX_META_BYTES}"
  require_safe_url "$url"
  if command -v curl >/dev/null 2>&1; then
    case "$url" in
      https://*)
        curl -fsSL --proto '=https' --proto-redir '=https' --tlsv1.2 --max-redirs "$MAX_REDIRECTS" --connect-timeout 15 --max-time 120 --max-filesize "$max_bytes" -H "User-Agent: aecli-installer" -H "Accept: application/vnd.github+json" -- "$url"
        ;;
      *)
        curl -fsSL --proto '=http,https' --proto-redir '=http,https' --max-redirs "$MAX_REDIRECTS" --connect-timeout 15 --max-time 120 --max-filesize "$max_bytes" -H "User-Agent: aecli-installer" -H "Accept: application/vnd.github+json" -- "$url"
        ;;
    esac
  elif command -v wget >/dev/null 2>&1; then
    case "$url" in
      https://*)
        wget --https-only --secure-protocol=TLSv1_2 --max-redirect="$MAX_REDIRECTS" --timeout=120 -qO- --header="User-Agent: aecli-installer" --header="Accept: application/vnd.github+json" -- "$url"
        ;;
      *)
        wget --max-redirect="$MAX_REDIRECTS" --timeout=120 -qO- --header="User-Agent: aecli-installer" --header="Accept: application/vnd.github+json" -- "$url"
        ;;
    esac
  else
    fail "curl or wget is required to download aecli"
  fi
}

download_file() {
  url="$1"
  dest="$2"
  max_bytes="${3:-$MAX_BINARY_BYTES}"
  require_safe_url "$url"
  if command -v curl >/dev/null 2>&1; then
    case "$url" in
      https://*)
        curl -fsSL --proto '=https' --proto-redir '=https' --tlsv1.2 --max-redirs "$MAX_REDIRECTS" --connect-timeout 15 --max-time 120 --max-filesize "$max_bytes" -H "User-Agent: aecli-installer" -o "$dest" -- "$url"
        ;;
      *)
        curl -fsSL --proto '=http,https' --proto-redir '=http,https' --max-redirs "$MAX_REDIRECTS" --connect-timeout 15 --max-time 120 --max-filesize "$max_bytes" -H "User-Agent: aecli-installer" -o "$dest" -- "$url"
        ;;
    esac
  elif command -v wget >/dev/null 2>&1; then
    case "$url" in
      https://*)
        wget --https-only --secure-protocol=TLSv1_2 --max-redirect="$MAX_REDIRECTS" --timeout=120 -qO "$dest" --header="User-Agent: aecli-installer" -- "$url"
        ;;
      *)
        wget --max-redirect="$MAX_REDIRECTS" --timeout=120 -qO "$dest" --header="User-Agent: aecli-installer" -- "$url"
        ;;
    esac
  else
    fail "curl or wget is required to download aecli"
  fi
  check_file_size_limit "$dest" "$max_bytes" "$url"
}

# Downloads SHA256SUMS.txt.sig and returns:
#   0 -> signature downloaded (HTTP 2xx)
#   2 -> signature explicitly absent (HTTP 404)
#   1 -> any other HTTP or transport error (must ALWAYS fail closed)
download_signature_checked() {
  url="$1"
  dest="$2"
  work_dir="$3"
  require_safe_url "$url"
  if command -v curl >/dev/null 2>&1; then
    http_code=""
    case "$url" in
      https://*)
        http_code="$(curl -sSL --proto '=https' --proto-redir '=https' --tlsv1.2 --max-redirs "$MAX_REDIRECTS" --connect-timeout 15 --max-time 120 --max-filesize "$MAX_SIG_BYTES" -H "User-Agent: aecli-installer" -o "$dest" -w '%{http_code}' -- "$url" 2>/dev/null)" || return 1
        ;;
      *)
        http_code="$(curl -sSL --proto '=http,https' --proto-redir '=http,https' --max-redirs "$MAX_REDIRECTS" --connect-timeout 15 --max-time 120 --max-filesize "$MAX_SIG_BYTES" -H "User-Agent: aecli-installer" -o "$dest" -w '%{http_code}' -- "$url" 2>/dev/null)" || return 1
        ;;
    esac
    case "$http_code" in
      2[0-9][0-9])
        check_file_size_limit "$dest" "$MAX_SIG_BYTES" "$url"
        return 0
        ;;
      404)
        rm -f "$dest"
        return 2
        ;;
      *)
        rm -f "$dest"
        return 1
        ;;
    esac
  elif command -v wget >/dev/null 2>&1; then
    hdr_file="${work_dir}/sig-headers.txt"
    rm -f "$hdr_file"
    wget_rc=0
    case "$url" in
      https://*)
        wget --https-only --secure-protocol=TLSv1_2 --max-redirect="$MAX_REDIRECTS" --timeout=120 --server-response -qO "$dest" --header="User-Agent: aecli-installer" -- "$url" 2>"$hdr_file" || wget_rc=$?
        ;;
      *)
        wget --max-redirect="$MAX_REDIRECTS" --timeout=120 --server-response -qO "$dest" --header="User-Agent: aecli-installer" -- "$url" 2>"$hdr_file" || wget_rc=$?
        ;;
    esac
    if [ "$wget_rc" -eq 0 ]; then
      check_file_size_limit "$dest" "$MAX_SIG_BYTES" "$url"
      return 0
    fi
    last_status="$(awk '/^  HTTP\/[0-9.]+ [0-9]+/ { code = $2 } END { print code }' "$hdr_file" 2>/dev/null)"
    rm -f "$dest"
    if [ "$last_status" = "404" ]; then
      return 2
    fi
    return 1
  else
    fail "curl or wget is required to download aecli"
  fi
}

base64_decode() {
  if printf 'QQ==' | base64 -d >/dev/null 2>&1; then
    base64 -d
  elif printf 'QQ==' | base64 -D >/dev/null 2>&1; then
    base64 -D
  elif command -v openssl >/dev/null 2>&1; then
    openssl base64 -d -A
  else
    fail "no base64 decoder found (need base64 or openssl)"
  fi
}

base64_encode() {
  if command -v base64 >/dev/null 2>&1; then
    base64 | tr -d '\r\n'
  elif command -v openssl >/dev/null 2>&1; then
    openssl base64 -A
  else
    fail "no base64 encoder found (need base64 or openssl)"
  fi
}

prepare_pubkey_pem() {
  raw_key="$1"
  work_dir="$2"
  out_pem="$3"

  compact="$(printf '%s' "$raw_key" | tr -d '[:space:]')"
  if [ -z "$compact" ] || [ "$compact" = "UNCONFIGURED" ]; then
    fail "Ed25519 release public key is empty or unconfigured; refusing unverified install"
  fi

  case "$raw_key" in
    *"-----BEGIN"*)
      printf '%s\n' "$raw_key" > "$out_pem"
      return 0
      ;;
  esac

  printf '%s' "$compact" | base64_decode > "${work_dir}/pub.bin" 2>/dev/null \
    || fail "failed to base64-decode Ed25519 release public key"
  raw_len="$(wc -c < "${work_dir}/pub.bin" | tr -d '[:space:]')"

  if [ "$raw_len" -eq 32 ]; then
    # Wrap raw 32-byte Ed25519 key with RFC 8410 SPKI DER prefix:
    # 30 2a 30 05 06 03 2b 65 70 03 21 00
    {
      printf '\060\052\060\005\006\003\053\145\160\003\041\000'
      cat "${work_dir}/pub.bin"
    } > "${work_dir}/pub.der"
  elif [ "$raw_len" -eq 44 ]; then
    cp "${work_dir}/pub.bin" "${work_dir}/pub.der"
  else
    fail "invalid Ed25519 release public key length (${raw_len} bytes; expected 32 raw or 44 SPKI DER)"
  fi

  {
    printf '%s\n' '-----BEGIN PUBLIC KEY-----'
    base64_encode < "${work_dir}/pub.der" | fold -w 64
    printf '\n%s\n' '-----END PUBLIC KEY-----'
  } > "$out_pem"
}

prepare_raw_sig() {
  sig_file="$1"
  out_raw="$2"

  sig_size="$(wc -c < "$sig_file" | tr -d '[:space:]')"
  if [ "$sig_size" -eq 64 ]; then
    cp "$sig_file" "$out_raw"
    return 0
  fi

  tr -d '[:space:]' < "$sig_file" | base64_decode > "$out_raw" 2>/dev/null \
    || fail "failed to base64-decode SHA256SUMS.txt.sig"
  sig_size="$(wc -c < "$out_raw" | tr -d '[:space:]')"
  [ "$sig_size" -eq 64 ] || fail "invalid Ed25519 signature length in SHA256SUMS.txt.sig (${sig_size} bytes; expected 64)"
}

verify_ed25519_signature() {
  sums_file="$1"
  sig_file="$2"
  work_dir="$3"

  pub_pem="${work_dir}/release-pub.pem"
  sig_raw="${work_dir}/SHA256SUMS.txt.sig.raw"
  prepare_pubkey_pem "$RELEASE_PUBKEY" "$work_dir" "$pub_pem"
  prepare_raw_sig "$sig_file" "$sig_raw"

  if command -v openssl >/dev/null 2>&1; then
    err_file="${work_dir}/openssl-verify.err"
    if openssl pkeyutl -verify -pubin -inkey "$pub_pem" -rawin -in "$sums_file" -sigfile "$sig_raw" >/dev/null 2>"$err_file"; then
      log "Verified Ed25519 signature on SHA256SUMS.txt (openssl)"
      return 0
    fi
    if ! grep -Eqi '(unknown option|unrecognized|not supported|unsupported|invalid option)' "$err_file"; then
      fail "Ed25519 signature verification FAILED for SHA256SUMS.txt! Refusing tampered or untrusted release."
    fi
  fi

  if command -v python3 >/dev/null 2>&1 && python3 -c 'import cryptography' >/dev/null 2>&1; then
    if python3 - "$pub_pem" "$sums_file" "$sig_raw" <<'PY'
import sys
from cryptography.hazmat.primitives.serialization import load_pem_public_key

pub = load_pem_public_key(open(sys.argv[1], "rb").read())
payload = open(sys.argv[2], "rb").read()
sig = open(sys.argv[3], "rb").read()
pub.verify(sig, payload)
PY
    then
      log "Verified Ed25519 signature on SHA256SUMS.txt (python3)"
      return 0
    fi
    fail "Ed25519 signature verification FAILED for SHA256SUMS.txt! Refusing tampered or untrusted release."
  fi

  if command -v node >/dev/null 2>&1; then
    if node - "$pub_pem" "$sums_file" "$sig_raw" <<'JS'
const crypto = require('node:crypto');
const fs = require('node:fs');
const pub = crypto.createPublicKey(fs.readFileSync(process.argv[2], 'utf8'));
const ok = crypto.verify(null, fs.readFileSync(process.argv[3]), pub, fs.readFileSync(process.argv[4]));
process.exit(ok ? 0 : 1);
JS
    then
      log "Verified Ed25519 signature on SHA256SUMS.txt (node)"
      return 0
    fi
    fail "Ed25519 signature verification FAILED for SHA256SUMS.txt! Refusing tampered or untrusted release."
  fi

  if [ "$ALLOW_UNSIGNED" -eq 1 ]; then
    warn "No supported Ed25519 verifier (openssl with -rawin, python3+cryptography, or node) was found; continuing with SHA256 verification only because --allow-unsigned was set."
    return 0
  fi

  fail "cannot verify Ed25519 signature on SHA256SUMS.txt (install openssl, node, or python3-cryptography, or re-run with --allow-unsigned / AECLI_ALLOW_UNSIGNED=1 to verify SHA256 only)"
}

compute_sha256() {
  file="$1"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$file" | awk '{print tolower($1)}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$file" | awk '{print tolower($1)}'
  elif command -v openssl >/dev/null 2>&1; then
    openssl dgst -sha256 "$file" | awk '{print tolower($NF)}'
  else
    fail "no SHA256 tool found (need sha256sum, shasum, or openssl) — refusing unverified install"
  fi
}

validate_tar_archive() {
  archive_path="$1"
  work_dir="$2"

  # 1. Bound decompressed stream size before inspecting or extracting to prevent tar/gzip bombs.
  if command -v gzip >/dev/null 2>&1; then
    decomp_limit="$((MAX_DECOMPRESSED_BYTES + 1))"
    decomp_bytes="$(gzip -dc "$archive_path" 2>/dev/null | head -c "$decomp_limit" | wc -c | tr -d '[:space:]')"
    if [ -z "$decomp_bytes" ] || [ "$decomp_bytes" -eq 0 ]; then
      fail "refusing empty or corrupt gzip archive"
    fi
    if [ "$decomp_bytes" -gt "$MAX_DECOMPRESSED_BYTES" ]; then
      fail "refusing archive: decompressed stream exceeds safety limit (${MAX_DECOMPRESSED_BYTES} bytes)"
    fi
  fi

  # 2. Inspect detailed tar listing to reject symlinks, hardlinks (including BSD tar
  #    hardlinks whose mode starts with '-' and displays ' link to '), devices, FIFOs, and sockets.
  tar -tvzf "$archive_path" > "${work_dir}/entries-verbose.txt"
  entry_count=0
  while IFS= read -r line; do
    [ -n "$line" ] || continue
    entry_count="$((entry_count + 1))"
    if [ "$entry_count" -gt "$MAX_ARCHIVE_ENTRIES" ]; then
      fail "refusing archive: entry count exceeds safety limit (${MAX_ARCHIVE_ENTRIES})"
    fi
    first_char="$(printf '%s' "$line" | cut -c1)"
    case "$first_char" in
      -|d) ;;
      *)
        fail "refusing archive with unsafe non-regular entry type '${first_char}' (${line})"
        ;;
    esac
    case "$line" in
      *" link to "*|*" -> "*)
        fail "refusing archive with symlink or hardlink entry (${line})"
        ;;
    esac
  done < "${work_dir}/entries-verbose.txt"

  # 3. Reject archives containing absolute paths, backslashes, drive prefixes, or path traversal entries,
  #    and locate the single exact 'aecli' (or './aecli') entry to extract.
  tar -tzf "$archive_path" > "${work_dir}/entries.txt"
  matched_bin=""
  while IFS= read -r entry; do
    [ -n "$entry" ] || continue
    case "$entry" in
      /*|../*|*../*|*/..|..|*:*|*\\*)
        fail "refusing archive with unsafe entry path '${entry}'"
        ;;
    esac
    norm_entry="${entry#./}"
    if [ "$norm_entry" = "aecli" ]; then
      if [ -n "$matched_bin" ]; then
        fail "refusing archive with duplicate 'aecli' entries"
      fi
      matched_bin="$entry"
    fi
  done < "${work_dir}/entries.txt"

  [ -n "$matched_bin" ] || fail "expected binary 'aecli' was not found in archive"
  printf '%s' "$matched_bin" > "${work_dir}/matched-bin.txt"
}

detect_platform() {
  os_raw="$(uname -s)"
  arch_raw="$(uname -m)"

  case "$os_raw" in
    Linux) os="linux" ;;
    Darwin) os="macos" ;;
    *) fail "unsupported operating system '${os_raw}' (supported: Linux, macOS)" ;;
  esac

  case "$arch_raw" in
    x86_64|amd64) arch="x64" ;;
    aarch64|arm64) arch="arm64" ;;
    *) fail "unsupported architecture '${arch_raw}' (supported: x86_64/amd64, aarch64/arm64)" ;;
  esac

  printf '%s-%s' "$os" "$arch"
}

resolve_tag() {
  if [ -n "$VERSION" ]; then
    raw="$VERSION"
  else
    release_json="$(fetch_to_stdout "${GITHUB_API}/repos/${REPO}/releases/latest")"
    raw="$(printf '%s' "$release_json" | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n1)"
    [ -n "$raw" ] || fail "failed to determine latest release tag from GitHub API"
  fi

  case "$raw" in
    v*) tag="$raw" ;;
    *) tag="v${raw}" ;;
  esac

  if ! printf '%s' "$tag" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+([.-][0-9A-Za-z._-]+)?$'; then
    fail "invalid release tag '${tag}'"
  fi

  printf '%s' "$tag"
}

main() {
  parse_args "$@"

  if ! printf '%s' "$REPO" | grep -Eq '^[A-Za-z0-9._-]+/[A-Za-z0-9._-]+$'; then
    fail "invalid repository slug '${REPO}'"
  fi

  need_cmd tar
  need_cmd awk
  need_cmd sed
  need_cmd mktemp
  need_cmd cut
  need_cmd fold
  need_cmd tr
  need_cmd wc

  platform="$(detect_platform)"
  tag="$(resolve_tag)"
  archive="aecli-${tag}-${platform}.tar.gz"

  if [ -n "$INSTALL_DIR" ]; then
    install_dir="$INSTALL_DIR"
  elif [ "$(id -u)" -eq 0 ]; then
    install_dir="/usr/local/bin"
  else
    install_dir="${HOME}/.local/bin"
  fi

  umask 077
  tmpdir="$(mktemp -d)"
  chmod 0700 "$tmpdir"
  staged=""
  trap 'rm -rf "$tmpdir"; if [ -n "$staged" ]; then rm -f "$staged"; fi' EXIT INT TERM

  archive_url="${DOWNLOAD_BASE}/${tag}/${archive}"
  sums_url="${DOWNLOAD_BASE}/${tag}/SHA256SUMS.txt"
  sig_url="${DOWNLOAD_BASE}/${tag}/SHA256SUMS.txt.sig"

  log "Installing aecli ${tag} (${platform})..."
  download_file "$sums_url" "${tmpdir}/SHA256SUMS.txt" "$MAX_SUMS_BYTES"

  sig_rc=0
  download_signature_checked "$sig_url" "${tmpdir}/SHA256SUMS.txt.sig" "$tmpdir" || sig_rc=$?
  if [ "$sig_rc" -eq 0 ]; then
    verify_ed25519_signature "${tmpdir}/SHA256SUMS.txt" "${tmpdir}/SHA256SUMS.txt.sig" "$tmpdir"
  elif [ "$sig_rc" -eq 2 ] && [ "$ALLOW_UNSIGNED" -eq 1 ]; then
    warn "SHA256SUMS.txt.sig was not found (HTTP 404) for ${tag}; continuing with SHA256 verification only (--allow-unsigned)."
  elif [ "$sig_rc" -eq 2 ]; then
    fail "SHA256SUMS.txt.sig was not found (HTTP 404) for ${tag}; refusing unsigned install (re-run with --allow-unsigned or AECLI_ALLOW_UNSIGNED=1 to verify SHA256 only)"
  else
    fail "failed to download SHA256SUMS.txt.sig for ${tag} (non-404 HTTP or transport error); refusing unverified install"
  fi

  download_file "$archive_url" "${tmpdir}/${archive}" "$MAX_BINARY_BYTES"

  expected_sha="$(awk -v target="$archive" '
    {
      name = $2
      sub(/^\*/, "", name)
      sub(/^\.\//, "", name)
      if (name == target) {
        print tolower($1)
        exit
      }
    }
  ' "${tmpdir}/SHA256SUMS.txt")"

  if [ -z "$expected_sha" ] || ! printf '%s' "$expected_sha" | grep -Eq '^[0-9a-f]{64}$'; then
    fail "archive '${archive}' was not found with a valid SHA256 digest in SHA256SUMS.txt"
  fi

  actual_sha="$(compute_sha256 "${tmpdir}/${archive}")"
  if [ "$actual_sha" != "$expected_sha" ]; then
    fail "SHA256 mismatch for ${archive}: expected ${expected_sha}, got ${actual_sha}"
  fi
  log "Verified SHA256 (${actual_sha})"

  validate_tar_archive "${tmpdir}/${archive}" "$tmpdir"
  bin_entry="$(cat "${tmpdir}/matched-bin.txt")"

  mkdir -p "${tmpdir}/extract"
  chmod 0700 "${tmpdir}/extract"
  # Extract ONLY the single validated 'aecli' binary entry (never extract untrusted extra files).
  if tar --help 2>&1 | grep -q -- '--no-same-owner' && tar --help 2>&1 | grep -q -- '--no-same-permissions'; then
    tar --no-same-owner --no-same-permissions -xzf "${tmpdir}/${archive}" -C "${tmpdir}/extract" -- "$bin_entry"
  else
    tar -xzf "${tmpdir}/${archive}" -C "${tmpdir}/extract" -- "$bin_entry"
  fi

  if [ -n "$(find "${tmpdir}/extract" -type l 2>/dev/null)" ]; then
    fail "refusing archive containing symlinks after extraction"
  fi

  bin_src=""
  if [ -f "${tmpdir}/extract/aecli" ] && [ ! -L "${tmpdir}/extract/aecli" ]; then
    bin_src="${tmpdir}/extract/aecli"
  else
    fail "expected regular binary 'aecli' was not found in ${archive}"
  fi

  extracted_size="$(wc -c < "$bin_src" | tr -d '[:space:]')"
  if [ "$extracted_size" -le 0 ] || [ "$extracted_size" -gt "$MAX_BINARY_BYTES" ]; then
    fail "extracted binary 'aecli' size (${extracted_size} bytes) is outside allowed bounds"
  fi

  mkdir -p "$install_dir"
  staged="$(mktemp "${install_dir}/.aecli.tmp.XXXXXX")"
  cp "$bin_src" "$staged"
  chmod 0755 "$staged"
  mv -f "$staged" "${install_dir}/aecli"
  staged=""

  log "Installed aecli to ${install_dir}/aecli"
  if "${install_dir}/aecli" --version >/dev/null 2>&1; then
    log "Verified binary: $("${install_dir}/aecli" --version)"
  fi

  case ":${PATH}:" in
    *":${install_dir}:"*) ;;
    *)
      log ""
      log "Note: ${install_dir} is not currently in your PATH."
      log "Add the following line to your shell profile (~/.bashrc, ~/.zshrc, etc.):"
      log "  export PATH=\"${install_dir}:\$PATH\""
      ;;
  esac
}

main "$@"
