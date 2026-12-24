#!/bin/sh
# Official installer for Aelion Cloud CLI (aecli) on Linux and macOS.
#
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/Aelion-Solutions/aelioncloud-cli/main/scripts/install.sh | sh
#
# Environment variables:
#   AECLI_VERSION       Pin a specific release tag (e.g. v0.1.42 or 0.1.42). Defaults to latest.
#   AECLI_INSTALL_DIR   Destination directory. Defaults to /usr/local/bin (root) or ~/.local/bin.
#   AECLI_REPO          GitHub repo slug. Defaults to Aelion-Solutions/aelioncloud-cli.

set -eu

REPO="${AECLI_REPO:-Aelion-Solutions/aelioncloud-cli}"
GITHUB_API="${AECLI_GITHUB_API:-https://api.github.com}"
DOWNLOAD_BASE="${AECLI_DOWNLOAD_BASE:-https://github.com/${REPO}/releases/download}"

log() {
  printf '%s\n' "$*"
}

fail() {
  printf 'error: %s\n' "$*" >&2
  exit 1
}

need_cmd() {
  command -v "$1" >/dev/null 2>&1 || fail "required command '$1' was not found in PATH"
}

fetch_to_stdout() {
  url="$1"
  if command -v curl >/dev/null 2>&1; then
    case "$url" in
      https://*) curl -fsSL --proto '=https' --tlsv1.2 -H "User-Agent: aecli-installer" -H "Accept: application/vnd.github+json" "$url" ;;
      *) curl -fsSL -H "User-Agent: aecli-installer" -H "Accept: application/vnd.github+json" "$url" ;;
    esac
  elif command -v wget >/dev/null 2>&1; then
    wget -qO- --header="User-Agent: aecli-installer" --header="Accept: application/vnd.github+json" "$url"
  else
    fail "curl or wget is required to download aecli"
  fi
}

download_file() {
  url="$1"
  dest="$2"
  if command -v curl >/dev/null 2>&1; then
    case "$url" in
      https://*) curl -fsSL --proto '=https' --tlsv1.2 -H "User-Agent: aecli-installer" -o "$dest" "$url" ;;
      *) curl -fsSL -H "User-Agent: aecli-installer" -o "$dest" "$url" ;;
    esac
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "$dest" --header="User-Agent: aecli-installer" "$url"
  else
    fail "curl or wget is required to download aecli"
  fi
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
  if [ -n "${AECLI_VERSION:-}" ]; then
    raw="$AECLI_VERSION"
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
  need_cmd tar
  need_cmd awk
  need_cmd sed
  need_cmd mktemp

  platform="$(detect_platform)"
  tag="$(resolve_tag)"
  archive="aecli-${tag}-${platform}.tar.gz"

  if [ -n "${AECLI_INSTALL_DIR:-}" ]; then
    install_dir="$AECLI_INSTALL_DIR"
  elif [ "$(id -u)" -eq 0 ]; then
    install_dir="/usr/local/bin"
  else
    install_dir="${HOME}/.local/bin"
  fi

  tmpdir="$(mktemp -d)"
  trap 'rm -rf "$tmpdir"' EXIT INT TERM

  archive_url="${DOWNLOAD_BASE}/${tag}/${archive}"
  sums_url="${DOWNLOAD_BASE}/${tag}/SHA256SUMS.txt"

  log "Installing aecli ${tag} (${platform})..."
  download_file "$sums_url" "${tmpdir}/SHA256SUMS.txt"
  download_file "$archive_url" "${tmpdir}/${archive}"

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

  # Reject archives containing absolute paths or path traversal entries.
  tar -tzf "${tmpdir}/${archive}" > "${tmpdir}/entries.txt"
  while IFS= read -r entry; do
    case "$entry" in
      /*|*../*|*/..|..|*:*)
        fail "refusing archive with unsafe entry path '${entry}'"
        ;;
    esac
  done < "${tmpdir}/entries.txt"

  mkdir -p "${tmpdir}/extract"
  tar -xzf "${tmpdir}/${archive}" -C "${tmpdir}/extract"

  bin_src=""
  if [ -f "${tmpdir}/extract/aecli" ] && [ ! -L "${tmpdir}/extract/aecli" ]; then
    bin_src="${tmpdir}/extract/aecli"
  else
    fail "expected regular binary 'aecli' was not found in ${archive}"
  fi

  mkdir -p "$install_dir"
  staged="${install_dir}/.aecli.tmp.$$"
  cp "$bin_src" "$staged"
  chmod 0755 "$staged"
  mv -f "$staged" "${install_dir}/aecli"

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
