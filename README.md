# Aelion Cloud CLI (`aecli`)

[![CI](https://github.com/Aelion-Solutions/aelioncloud-cli/actions/workflows/ci.yml/badge.svg)](https://github.com/Aelion-Solutions/aelioncloud-cli/actions/workflows/ci.yml)
![License](https://img.shields.io/badge/license-MIT-blue)

Rust CLI for remote management of Aelion Cloud panels, daemons, servers, templates, auto-scaling groups, files, settings, audit logs, and backups.

## Install

Prebuilt archives (`linux-x64`, `linux-arm64`, `windows-x64`, `macos-arm64`, `macos-x64`), `SHA256SUMS.txt`, and Ed25519 signatures (`SHA256SUMS.txt.sig`) are published on [GitHub Releases](https://github.com/Aelion-Solutions/aelioncloud-cli/releases).

### Linux & macOS

```bash
curl -fsSL https://raw.githubusercontent.com/Aelion-Solutions/aelioncloud-cli/main/scripts/install.sh | sh
```

The installer verifies both the Ed25519 signature (`SHA256SUMS.txt.sig`) against the embedded release public key and the archive digest against `SHA256SUMS.txt` before extracting (rejecting symlinks and traversal paths), and installs `aecli` to `~/.local/bin` (or `/usr/local/bin` when run as root). Override with `AECLI_VERSION=v0.1.59` or `AECLI_INSTALL_DIR=/usr/local/bin`.

### Windows (PowerShell)

```powershell
irm https://raw.githubusercontent.com/Aelion-Solutions/aelioncloud-cli/main/scripts/install.ps1 | iex
```

The installer verifies both the Ed25519 signature (`SHA256SUMS.txt.sig`) and `SHA256SUMS.txt` before extracting (defending against zip-slip and symlinks), installs `aecli.exe` to `%LOCALAPPDATA%\Programs\aecli`, and adds it to your User `PATH`. Pin a version with `$env:AECLI_VERSION = "v0.1.59"` or customize the target folder with `$env:AECLI_INSTALL_DIR`.

### Self-Update

Once installed, keep `aecli` up to date with built-in signed self-updates:

```bash
# Check whether a newer release is available
aecli update --check

# Verify Ed25519 signature + SHA256 digest and atomically update in place
aecli update

# Non-interactive / CI update
aecli update --yes

# Preview planned update without modifying disk
aecli update --dry-run

# Install or pin a specific release tag
aecli update --version v0.1.42

# Allow updating when SHA256SUMS.txt.sig is absent (invalid signatures always fail; SHA256 is still enforced)
aecli update --allow-unsigned
```

By default, `aecli update` fails closed unless `SHA256SUMS.txt.sig` verifies cleanly against the embedded Ed25519 release public key (`AELION_RELEASE_PUBKEY`) AND the downloaded platform archive matches its SHA256 digest in `SHA256SUMS.txt`. A present but invalid/forged signature is always rejected, even with `--allow-unsigned`. Set `AECLI_UPDATE_BASE_URL` to target an HTTPS release mirror or local loopback test server.

## Build from Source

```bash
cargo build
cargo build --release
```

Release binary lives at `target/release/aecli` (`target/release/aecli.exe` on Windows). To embed a release signing public key in custom builds, set `AELION_RELEASE_PUBKEY` (32-byte raw Ed25519 public key in base64 or hex) before compiling.

## Multi-Profile Contexts

Manage multiple remote Aelion Cloud panels without mixing credentials. Host URLs and profile metadata live in `~/.aelion/config.json`; tokens and API keys are stored per-profile in the OS keyring (macOS Keychain / Linux Secret Service with an automatic `0600` file fallback in `~/.aelion/secure-store/` on headless servers) or Windows DPAPI, and are never written to `config.json` or printed.

For CI or non-interactive automation, you can also pass environment variables:

- `AELION_HOST`: panel base URL (overridden by `--host`)
- `AELION_API_KEY`: API key for stateless authentication
- `AELION_TOKEN`: bearer JWT token (ignored if `AELION_API_KEY` is set)

```bash
aecli context add staging https://staging.example.com --use
aecli context add prod https://panel.example.com
aecli context list
aecli context use prod
aecli context show
aecli context remove staging

# Target a non-active profile for a single command
aecli --profile staging servers list
```

## Global Flags

- `--host <URL>` (`-H`): override API host URL for this invocation (defaults to `http://localhost:8080`)
- `--profile <NAME>` (alias: `--context`): run against a named remote context profile
- `--config <PATH>`: use an alternate config file path
- `--json`: emit structured JSON output (and JSON error envelopes on stderr)
- `--dry-run`: preview mutations without executing them (human-readable by default, JSON with `--json`)
- `--yes` (`-y`): skip interactive confirmations (required alongside `--force` in non-interactive shells)
- `--quiet` (`-q`), `--verbose` (`-v`), `--no-color` (also respects `NO_COLOR` and non-TTY stdout)

### Exit Codes

| Code | Meaning |
| ---- | ------- |
| `0` | Success |
| `1` | General / API / runtime error |
| `2` | Usage, validation, or configuration error |
| `3` | Authentication or authorization error (`401` / `403`) |
| `4` | Resource not found (`404`) |
| `5` | Network, timeout, or unreachable host error |

### Shell Completions

Generate shell completions for `bash`, `zsh`, `fish`, `powershell`, or `elvish`:

```bash
aecli completions bash > ~/.local/share/bash-completion/completions/aecli
aecli completions zsh > "${fpath[1]}/_aecli"
aecli completions fish > ~/.config/fish/completions/aecli.fish
aecli completions powershell | Out-String | Invoke-Expression
```

## Command Groups

### Authentication & Identity

```bash
aecli login --username admin --password <password>
aecli login --api-key <key>
aecli whoami
aecli logout
aecli sessions list
aecli api-keys list
aecli users list
```

### Servers & Proxy Topology

```bash
aecli servers list [--node <id>] [--group <id>] [--type <type>] [--status <status>] [--limit <N>] [--offset <N>]
aecli servers get <id>
aecli servers create --name lobby-1 --node <node-id> --software paper --version 1.21.4 \
  --port 25565 --memory 4096 --max-players 100 --template <tpl-id> \
  --jvm-arg -Xms2G --server-arg nogui --auto-start --auto-start-on-boot --restart-on-crash
aecli servers start <id>
aecli servers stop <id>
aecli servers restart <id>
aecli servers kill <id>
aecli servers command <id> say Server restarting soon
aecli console attach <id> [--read-only] [--lines <N>] [--json]
aecli servers proxy-children list <proxy-id>
aecli servers proxy-children attach <proxy-id> <backend-id> --role lobby --config-name lobby
aecli servers proxy-children detach <proxy-id> <backend-id>
aecli servers proxy-children resync <proxy-id>
aecli servers delete <id> --force
```

`aecli console attach <id>` streams live server console output over Connect-RPC (`application/connect+json`, supporting both JWT and scoped `X-API-Key` auth) while forwarding commands typed on stdin (omit stdin with `--read-only`, emit NDJSON with `--json`, type `:detach` to exit `0` or press `Ctrl+C` to exit `130` without stopping the server).

### Custom Plugin Sources (`github` | `forgejo` | `maven`)

```bash
aecli plugins custom list
aecli plugins custom add --id my-gh --provider github --repo org/my-plugin --asset-prefix PAPER=my-plugin- --token-env MY_PLUGIN_TOKEN
aecli plugins custom add --id my-fj --provider forgejo --base-url https://git.example.com --repo team/my-plugin --asset-prefix PAPER=my-plugin- --token-env FORGEJO_TOKEN
aecli plugins custom add --id my-mvn --provider maven --maven-repo-url https://maven.example.com/private --group-id com.example.plugins --artifact PAPER=my-plugin --classifier shaded --username-env MAVEN_USER --token-env MAVEN_TOKEN
aecli plugins custom update my-mvn --pinned-version 1.4.0 --auto-install true
aecli plugins custom prefetch my-mvn
aecli plugins custom install my-mvn <server-id>
aecli plugins custom delete my-mvn --force
```

### Templates

```bash
aecli templates list
aecli templates get <id>
aecli templates create --name lobby-base --software paper --mc-version 1.21.4 --memory 2048
aecli templates upload-zip <id> ./bundle.zip --clear
aecli templates entrypoint <id> paper.jar
aecli templates sync <id> --all
aecli templates sync <id> --node <node-id>
aecli templates delete <id> --force
```

### Auto-Scaling Server Groups

```bash
aecli groups list
aecli groups get <id>
aecli groups create --name arenas --type game --template <tpl-id> --min 1 --max 6 --memory 2048
aecli groups update <id> --memory 4096 --max-players 32
aecli groups scale <id> --min 2 --max 8
aecli groups rollout <id> --mode full
aecli groups delete <id> --force
```

### Live Network Players, Broadcasts & Template Stale Rollouts

```bash
aecli players list [--server <id>] [--group <id>] [--search <query>] [--json]
aecli players transfer <uuid-or-name> --server <id>
aecli players transfer <uuid-or-name> --group <id>
aecli players kick <uuid-or-name> [--reason "Scheduled maintenance"]

aecli servers broadcast <id> "Server restarting in 60s" --type title --subtitle "Please save your progress"
aecli templates rollout-stale <template-id> [--mode gradual|full]
```

### Remote Files (Servers & Templates)

```bash
aecli files list --server <id> /
aecli files read --server <id> server.properties
aecli files write --server <id> eula.txt --content "eula=true"
aecli files upload --server <id> ./plugin.jar plugins
aecli files download --server <id> logs/latest.log --output ./latest.log
aecli files mkdir --server <id> plugins/custom
aecli files delete --server <id> old.log --force

# Replace --server <id> with --template <id> for template files
aecli files list --template <id>
```

### Nodes

```bash
aecli nodes list
aecli nodes get <id>
aecli nodes create --name eu-west-1 --hostname 10.0.0.20 --memory 16384 --disk 102400
aecli nodes update <id> --port-start 25565 --port-end 25999 --memory 32768
aecli nodes token <id>
aecli nodes health <id> [--deep]
aecli nodes connections
aecli nodes delete <id> --force
```

### Platform Settings, Setup, Audit & Backups

```bash
aecli settings list [--category features]
aecli settings get features.maintenanceMode
aecli settings set features.maintenanceMode true

aecli setup status
aecli setup complete --token <setup-token> --admin-email admin@example.com --site-name "Aelion Cloud"

aecli audit list --limit 50 --action create --resource servers

aecli backups list --server <id>
aecli backups create --server <id>
aecli backups restore --server <id> <snapshot-id>
aecli backups delete --server <id> <snapshot-id> --force
aecli backups panel-export --output ./panel-backup.json
```

### Diagnostics & System

```bash
aecli health
aecli status
aecli doctor
aecli update --check
aecli version
aecli logs server <id> --lines 100 [--offset <N>] [--follow] [--json]
aecli logs system --lines 100 [--offset <N>] [--follow] [--json]
aecli maintenance jobs [--limit <N>] [--offset <N>]
aecli maintenance cleanup
```

List commands (`servers list`, `nodes list`, `groups list`, `templates list`, `users list`, `maintenance jobs`, `audit list`, `logs server`, `logs system`) support `--limit` and `--offset` pagination and display a concise page footer in human table mode while preserving clean JSON output under `--json`.

## Built-in MCP Server (`aecli mcp`)

`aecli` includes a built-in, zero-extra-dependency [Model Context Protocol (MCP)](https://modelcontextprotocol.io/) stdio JSON-RPC 2.0 server (`2025-03-26` & `2024-11-05`) so AI coding agents and desktop assistants (Antigravity, Claude Desktop, Cursor, etc.) can inspect and—when explicitly enabled—operate your Aelion Cloud fleet safely.

### Safety Model (Read-Only by Default)

- **Read-only by default:** `aecli mcp` / `aecli mcp serve` exposes only read-only inspection tools (`health_check`, `list_nodes`, `get_node`, `get_node_inventory`, `list_servers`, `get_server`, `get_server_logs`, `get_server_metrics`, `get_fleet_metrics`, `list_groups`, `get_group`, `list_templates`, `get_template`, `list_template_files`, `read_template_file`, `list_server_files`, `read_server_file`, `list_plugins`, `list_aero_proxies`, `list_aero_players`, `list_server_backups`, `list_audit_logs`, `list_jobs`, `get_update_status`, `list_alerts`, `list_schedules`), all 7 read-only `aelion://*` resources (`health`, `nodes`, `servers`, `groups`, `templates`, `plugins`, `audit/recent`), and the canonical prompt catalog (`diagnose-server`, `fleet-overview`, `audit-review`, `backup-readiness`, `triage-fleet`, `capacity-review`).
- **Opt-in guarded mutations (`--allow-mutations`):** Pass `--allow-mutations` to additionally expose guarded operational tools (`server_power` limited to `start`/`stop`/`restart`, `server_command`, `group_scale`, `create_server_backup`, `trigger_template_rollout`, `drain_node`, `undrain_node`, `drain_group_capacity`, `transfer_aero_player`, `prefetch_plugin`, and `restore_server_backup` which requires explicit `confirm: true`). Destructive delete/wipe/revoke tools are intentionally omitted.
- **Remote proxy mode (`--proxy-remote`):** Run `aecli mcp --proxy-remote` (or `aecli mcp serve --proxy-remote`) to transparently bridge stdio JSON-RPC 2.0 directly to the active profile's Panel `/mcp` Streamable HTTP endpoint (forwarding `Mcp-Session-Id`, supporting both `application/json` and `text/event-stream` SSE responses) so MCP clients never experience version drift.
- **File & secret guardrails:** `read_server_file` and `read_template_file` block path traversal (`..`), protected Aero bridge credential files (`.aelion-*.ae`, `plugins/*/aero.ae`), and enforce `--max-file-bytes` (default `262144`, cap `1048576`). `get_server_logs` enforces `--max-log-lines` (default `200`, cap `1000`). All errors are secret-redacted before returning to the MCP client, and `stdout` is strictly reserved for newline-delimited JSON-RPC frames.
- **Least-privilege credentials:** Authenticate with a dedicated least-privilege API key (`aecli login --api-key <key>` or `AELION_API_KEY` + `AELION_HOST`) scoped only to the read (or operational) permissions your agent needs, or target an existing named profile via `--profile <NAME>`.

### Running & Generating Client Config

```bash
# Run the stdio MCP server in read-only mode (default)
aecli mcp
aecli mcp serve --read-only

# Bridge stdio directly to the remote Panel /mcp endpoint (zero drift)
aecli --profile prod mcp --proxy-remote

# Run against a named profile with guarded operational tools and custom caps
aecli --profile prod mcp serve --allow-mutations --max-log-lines 500 --max-file-bytes 524288

# Generate a copy-pasteable mcpServers JSON snippet (generic, claude, or cursor)
aecli mcp config
aecli mcp config --client claude --profile prod
aecli mcp config --client cursor --allow-mutations
aecli mcp config --proxy-remote --profile prod
aecli mcp print-config --client generic
```

Example `mcpServers` configuration (Claude Desktop `claude_desktop_config.json`, Cursor `.cursor/mcp.json`, or Antigravity):

```json
{
  "mcpServers": {
    "aelion-cloud": {
      "command": "aecli",
      "args": [
        "--profile",
        "prod",
        "mcp",
        "serve"
      ]
    }
  }
}
```

## Release Signing (Maintainers)

`.github/workflows/release.yml` automatically signs `dist/SHA256SUMS.txt` -> `dist/SHA256SUMS.txt.sig` (base64-encoded 64-byte raw Ed25519 signature) using `scripts/sign-release.mjs` when `RELEASE_SIGNING_KEY` is configured, and embeds `AELION_RELEASE_PUBKEY` into release binaries at compile time.

To generate and configure a release signing keypair (never commit the private key to git):

```bash
# 1. Generate a PKCS#8 Ed25519 private key (store ONLY in GitHub Actions Secret: RELEASE_SIGNING_KEY)
openssl genpkey -algorithm ED25519 -out release-signing-key.pem

# 2. Extract the raw 32-byte base64 public key (store in GitHub Repository Variable: AELION_RELEASE_PUBKEY)
node -e "const fs=require('fs'),c=require('crypto'); const spki=c.createPublicKey(fs.readFileSync('release-signing-key.pem')).export({type:'spki',format:'der'}); console.log(spki.subarray(-32).toString('base64'));"
```

Then configure the repository settings in GitHub:

1. **Actions Secret `RELEASE_SIGNING_KEY`**: paste the contents of `release-signing-key.pem` (also accepts a 32-byte raw seed in hex or base64). Delete the local PEM file or move it to offline/vault storage afterward.
2. **Actions Variable `AELION_RELEASE_PUBKEY`**: paste the 44-character base64 public key printed in step 2.

If `RELEASE_SIGNING_KEY` is not yet configured, releases still publish `SHA256SUMS.txt` and provenance attestations with a warning, and users can opt in with `aecli update --allow-unsigned`.

## Dev Checks

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

## Security

See [SECURITY.md](SECURITY.md) for vulnerability reporting instructions and supported versions.

## License

MIT
