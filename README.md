# Aelion Cloud CLI (`aecli`)

[![CI](https://github.com/Aelion-Solutions/aelioncloud-cli/actions/workflows/ci.yml/badge.svg)](https://github.com/Aelion-Solutions/aelioncloud-cli/actions/workflows/ci.yml)
[![Latest Release](https://img.shields.io/github/v/release/Aelion-Solutions/aelioncloud-cli)](https://github.com/Aelion-Solutions/aelioncloud-cli/releases)
[![License](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

Fast, single-binary Rust CLI for operating [Aelion Cloud](https://github.com/Aelion-Solutions/aelion-cloud) panels, AEmon nodes, Minecraft servers, templates, auto-scaling groups, live players, plugins, alerts, schedules, backups, and AI agent MCP integrations.

## Install

Prebuilt release archives (`linux-x64`, `linux-arm64`, `windows-x64`, `macos-arm64`, `macos-x64`), `SHA256SUMS.txt`, and Ed25519 signatures (`SHA256SUMS.txt.sig`) are published on [GitHub Releases](https://github.com/Aelion-Solutions/aelioncloud-cli/releases).

### Linux & macOS

```bash
curl -fsSL https://raw.githubusercontent.com/Aelion-Solutions/aelioncloud-cli/main/scripts/install.sh | sh
```

The installer verifies both the Ed25519 signature (`SHA256SUMS.txt.sig`) against the embedded release public key and the archive SHA256 digest before extracting (rejecting symlinks and traversal paths), then installs `aecli` to `~/.local/bin` (or `/usr/local/bin` when run as root). Override with `AECLI_VERSION=v0.1.76` or `AECLI_INSTALL_DIR=/usr/local/bin`.

### Windows (PowerShell)

```powershell
irm https://raw.githubusercontent.com/Aelion-Solutions/aelioncloud-cli/main/scripts/install.ps1 | iex
```

The installer verifies both `SHA256SUMS.txt.sig` and `SHA256SUMS.txt` before extracting (blocking zip-slip and symlinks), installs `aecli.exe` to `%LOCALAPPDATA%\Programs\aecli`, and adds it to your user `PATH`. Pin a version with `$env:AECLI_VERSION = "v0.1.76"` or override the folder with `$env:AECLI_INSTALL_DIR`.

### Signed Self-Update & Fleet Upgrades (`aecli update`)

Keep `aecli` and your remote Panel / AEmon fleet current from one command:

```bash
# Check for a newer aecli release without modifying disk
aecli update --check

# Verify Ed25519 signature + SHA256 digest and atomically update aecli in place
aecli update
aecli update --yes                     # non-interactive / CI
aecli update --dry-run                 # preview without writing
aecli update --version v0.1.76         # install or pin a specific tag

# Inspect CLI, Panel, and all connected AEmon node versions in one matrix
aecli update --check-all

# Trigger remote Panel or AEmon daemon upgrades
aecli update --panel [--channel stable|rc|nightly]
aecli update --node <node-id> [--drain] [--channel stable|rc|nightly]
aecli update --all-nodes --rolling [--drain] [--channel stable|rc|nightly]
```

By default, `aecli update` fails closed unless `SHA256SUMS.txt.sig` verifies cleanly against the embedded Ed25519 public key (`AELION_RELEASE_PUBKEY`) **and** the platform archive matches `SHA256SUMS.txt`. A present but invalid signature always fails, even with `--allow-unsigned`. Set `AECLI_UPDATE_BASE_URL` to target an HTTPS release mirror or local loopback test server.

## Multi-Profile Contexts & Auth

Manage multiple Aelion Cloud panels without mixing credentials. Host URLs and profile metadata live in `~/.aelion/config.json`; tokens and API keys are stored per profile in the OS keyring (macOS Keychain, Linux Secret Service with an automatic `0600` fallback in `~/.aelion/secure-store/` on headless hosts, or Windows DPAPI) and are never written to `config.json` or printed.

For CI or stateless automation, use environment variables:

- `AELION_HOST`: panel base URL (overridden by `--host`)
- `AELION_API_KEY`: scoped API key for stateless auth
- `AELION_TOKEN`: bearer JWT token (ignored when `AELION_API_KEY` is set)

```bash
aecli context add staging https://staging.example.com --use
aecli context add prod https://panel.example.com
aecli context list
aecli context use prod
aecli context show
aecli context remove staging

# Target a non-active profile for a single invocation
aecli --profile staging servers list
```

## Global Flags & Exit Codes

| Flag | Description |
| --- | --- |
| `-H, --host <URL>` | Override API host URL (defaults to `http://localhost:8080`) |
| `--profile <NAME>` | Target a named remote context profile (alias: `--context`) |
| `--config <PATH>` | Use an alternate config file path |
| `--json` | Emit machine-readable JSON output (and JSON error envelopes on stderr) |
| `--dry-run` | Preview mutations without executing them |
| `-y, --yes` | Skip interactive confirmations (required alongside `--force` in non-TTY shells) |
| `-q, --quiet` / `-v, --verbose` | Suppress non-error output or increase verbosity (`-vv`) |
| `--no-color` | Disable ANSI colors (also respects `NO_COLOR` and non-TTY stdout) |

| Exit Code | Meaning |
| --- | --- |
| `0` | Success |
| `1` | General, API, or runtime error |
| `2` | Usage, validation, or configuration error |
| `3` | Authentication or authorization error (`401` / `403`) |
| `4` | Resource not found (`404`) |
| `5` | Network, timeout, or unreachable host error |
| `130` | Interrupted via `Ctrl+C` |

## Shell Completions

Generate completions for `bash`, `zsh`, `fish`, `powershell`, or `elvish`:

```bash
aecli completions bash > ~/.local/share/bash-completion/completions/aecli
aecli completions zsh > "${fpath[1]}/_aecli"
aecli completions fish > ~/.config/fish/completions/aecli.fish
aecli completions powershell | Out-String | Invoke-Expression
```

## Command Reference

### Live Fleet TUI (`aecli top`)

Real-time terminal dashboard streaming live node and server telemetry over Connect-RPC (`PanelService/Subscribe`):

```bash
aecli top
aecli top --node <node-id> --interval 500
aecli top --group <group-id>
aecli top --once --json        # single JSON snapshot (automatic in non-TTY mode)
```

Interactive keys: `s` cycles sort order (`name`, `status`, `players`, `cpu`, `ram`, `tps`, `uptime`), `/` filters rows, `r` forces a refresh, and `q` quits.

### One-Step Group Deploy (`aecli deploy`)

Pack a local directory (respecting `.aelionignore` and skipping `.git`), upload the archive to a server group's backing template, sync to all eligible nodes, and roll out:

```bash
aecli deploy <group-id> --dir ./my-template
aecli deploy <group-id> --dir ./my-template --mode gradual --clear --watch
aecli deploy <group-id> --dir ./my-template --mode full --dry-run
```

### Authentication & Identity

```bash
aecli login --username admin --password <password>
aecli login --api-key <key>
aecli whoami
aecli logout
aecli sessions list
aecli sessions revoke <session-id> [--force]
aecli sessions revoke-all [--force]
aecli api-keys list
aecli api-keys create --name ci-bot --expires-in-days 90 --permission servers:read
aecli api-keys revoke <key-id> [--force]
aecli users list [--limit <N>] [--offset <N>]
aecli users get <user-id>
```

### Servers, Graceful Drain, Broadcasts & Console

```bash
aecli servers list [--node <id>] [--group <id>] [--type <type>] [--status <status>] [--limit <N>] [--offset <N>]
aecli servers get <id>
aecli servers create --name lobby-1 --node <node-id> --software paper --version 1.21.4 \
  --port 25565 --memory 4096 --max-players 100 --template <tpl-id> \
  --jvm-arg -Xms2G --server-arg nogui --auto-start --auto-start-on-boot --restart-on-crash
aecli servers update <id> --memory 4096 --cores 4 [--disk 20480] [--env KEY=VALUE] \
  [--name <name>] [--max-players <N>] [--auto-start true|false] \
  [--restart [--drain --countdown 30 --transfer-group <group-id>]]
aecli servers start <id>
aecli servers stop <id> [--drain --countdown 30 --transfer-group <group-id> --message "Maintenance"]
aecli servers restart <id> [--drain --countdown 30 --transfer-group <group-id>]
aecli servers kill <id>
aecli servers command <id> say Server restarting soon
aecli servers broadcast <id> "Maintenance in 60s" --type title --subtitle "Please wrap up"
aecli servers broadcast <id> "Double XP active" --type actionbar
aecli servers delete <id> --force

# Live console stream over Connect-RPC (type :detach to exit 0, Ctrl+C to exit 130)
aecli console attach <id> [--read-only] [--lines <N>] [--json]

# Proxy-to-backend topology
aecli servers proxy-children list <proxy-id>
aecli servers proxy-children attach <proxy-id> <backend-id> --role lobby --config-name lobby
aecli servers proxy-children detach <proxy-id> <backend-id> --force
aecli servers proxy-children resync <proxy-id>
```

### Live Network Players & Aero Bridge

```bash
# Network-wide player roster & actions (accepts UUID or online username)
aecli players list [--server <id>] [--group <id>] [--search <query>] [--json]
aecli players transfer <uuid-or-name> --server <server-id>
aecli players transfer <uuid-or-name> --group <group-id>
aecli players kick <uuid-or-name> [--reason "Scheduled maintenance"]

# Direct per-server Aero bridge actions
aecli aero players <server-id>
aecli aero transfer <server-id> <uuid> --proxy-server lobby
aecli aero kick <server-id> <uuid> --message "Maintenance"
aecli aero rotate-tokens <server-id>
```

### Templates, Manifest Diff & Stale Rollouts

```bash
aecli templates list [--limit <N>] [--offset <N>]
aecli templates get <id>
aecli templates create --name lobby-base --software paper --mc-version 1.21.4 --memory 2048
aecli templates upload-zip <id> ./bundle.zip [--clear]
aecli templates entrypoint <id> paper.jar
aecli templates sync <id> --all
aecli templates sync <id> --node <node-id>

# Compare a local directory against the remote template manifest (SHA256 + size),
# or omit --dir to inspect fleet revision drift across groups and running servers
aecli templates diff <id> --dir ./lobby-template
aecli templates diff <id>

# Roll out all stale groups referencing this template
aecli templates rollout-stale <id> [--mode gradual|full]
aecli templates delete <id> --force
```

### Auto-Scaling Server Groups

```bash
aecli groups list [--limit <N>] [--offset <N>]
aecli groups get <id>
aecli groups create --name arenas --type game --template <tpl-id> --min 1 --max 6 --memory 2048
aecli groups update <id> --memory 4096 --max-players 32
aecli groups scale <id> --min 2 --max 8 [--min-non-empty 1] [--enabled true]
aecli groups rollout <id> --mode gradual
aecli groups rollout-cancel <id>
aecli groups drain <id> [--kick-message "Draining arena pool"]
aecli groups drain-cancel <id>
aecli groups heal-reset <id>
aecli groups delete <id> --force
```

### Plugins & Custom Sources (`github` | `forgejo` | `maven`)

```bash
# Built-in catalog packages (e.g. aero, signs)
aecli plugins list
aecli plugins prefetch aero
aecli plugins pin aero v0.6.71
aecli plugins scope signs --mode scoped --group-types LOBBY
aecli plugins rollback aero [--version <ver>] [--rollout]
aecli plugins check-updates
aecli plugins audit
aecli plugins cache delete aero v0.6.70
aecli plugins cache clear aero --mode unused

# Custom / private plugin providers
aecli plugins custom list
aecli plugins custom add --id my-gh --provider github --repo org/my-plugin --asset-prefix PAPER=my-plugin- --token-env MY_PLUGIN_TOKEN
aecli plugins custom add --id my-fj --provider forgejo --base-url https://git.example.com --repo team/my-plugin --asset-prefix PAPER=my-plugin- --token-env FORGEJO_TOKEN
aecli plugins custom add --id my-mvn --provider maven --maven-repo-url https://maven.example.com/releases --group-id com.example.plugins --artifact PAPER=my-plugin --classifier shaded --username-env MAVEN_USER --token-env MAVEN_TOKEN
aecli plugins custom update my-mvn --pinned-version 1.4.0 --auto-install true
aecli plugins custom prefetch my-mvn
aecli plugins custom install my-mvn <server-id>
aecli plugins custom delete my-mvn --force
```

### Nodes & Maintenance

```bash
aecli nodes list [--limit <N>] [--offset <N>]
aecli nodes get <id>
aecli nodes create --name eu-west-1 --hostname 10.0.0.20 --memory 16384 --disk 102400
aecli nodes update <id> --port-start 25565 --port-end 25999 --memory 32768
aecli nodes cordon <id> [--reason "Kernel patch"]
aecli nodes drain <id> [--reason "Maintenance"] [--stop-standalone] [--watch] [--timeout 300]
aecli nodes undrain <id>
aecli nodes token <id>
aecli nodes health <id> [--deep]
aecli nodes connections
aecli nodes delete <id> --force
```

### Alerts & Scheduled Tasks

```bash
aecli alerts list
aecli alerts create --name ops --type discord --url https://discord.com/api/webhooks/... --event node.offline,server.crashed --min-severity warning
aecli alerts test <channel-id>
aecli alerts deliveries [--limit 50]
aecli alerts delete <channel-id> --force

aecli schedules list
aecli schedules create --name nightly-restart --cron "0 4 * * *" --timezone UTC --target-type group --target-id <group-id> --action graceful_restart
aecli schedules run <schedule-id>
aecli schedules runs <schedule-id> [--limit 25]
aecli schedules delete <schedule-id> --force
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

# Substitute --template <id> for --server <id> to manage template files
aecli files list --template <id>
```

### Settings, Setup, Audit, Backups & Diagnostics

```bash
aecli settings list [--category features]
aecli settings get features.maintenanceMode
aecli settings set features.maintenanceMode true

aecli setup status
aecli setup complete --token <setup-token> --admin-email admin@example.com --site-name "Aelion Cloud"

aecli audit list --limit 50 --action create --resource servers

aecli backups list --server <id>
aecli backups create --server <id> [--no-worlds] [--include-logs]
aecli backups restore --server <id> <snapshot-id> [--force]
aecli backups download --server <id> <snapshot-id> --output ./snapshot.tar.gz
aecli backups delete --server <id> <snapshot-id> --force
aecli backups panel-export --output ./panel-backup.json

aecli health
aecli status
aecli doctor
aecli version
aecli logs server <id> --lines 100 [--offset <N>] [--follow] [--json]
aecli logs system --lines 100 [--offset <N>] [--follow] [--json]
aecli maintenance jobs [--limit <N>] [--offset <N>]
aecli maintenance cleanup [--force]
```

## Built-in MCP Server (`aecli mcp`)

`aecli` ships a zero-extra-dependency [Model Context Protocol (MCP)](https://modelcontextprotocol.io/) stdio JSON-RPC 2.0 server supporting protocol versions `2025-03-26` and `2024-11-05` so AI agents and desktop clients (Antigravity, Claude Desktop, Cursor, etc.) can inspect and—when opted in—operate your fleet safely.

### Safety Model

- **Read-only by default:** `aecli mcp` / `aecli mcp serve` exposes **26 read-only tools** (`health_check`, `list_nodes`, `get_node`, `get_node_inventory`, `list_servers`, `get_server`, `get_server_logs`, `get_server_metrics`, `get_fleet_metrics`, `list_groups`, `get_group`, `list_templates`, `get_template`, `list_template_files`, `read_template_file`, `list_server_files`, `read_server_file`, `list_plugins`, `list_aero_proxies`, `list_aero_players`, `list_server_backups`, `list_audit_logs`, `list_jobs`, `get_update_status`, `list_alerts`, `list_schedules`), **7 read-only `aelion://*` resources** (`health`, `nodes`, `servers`, `groups`, `templates`, `plugins`, `audit/recent`), and **6 prompt templates** (`diagnose-server`, `fleet-overview`, `audit-review`, `backup-readiness`, `triage-fleet`, `capacity-review`).
- **Opt-in guarded mutations (`--allow-mutations`):** Adds **11 guarded operational tools** (`server_power` restricted to `start`/`stop`/`restart`, `server_command`, `group_scale`, `create_server_backup`, `trigger_template_rollout`, `drain_node`, `undrain_node`, `drain_group_capacity`, `transfer_aero_player`, `prefetch_plugin`, and `restore_server_backup` requiring explicit `confirm: true`). Destructive delete/wipe/revoke tools are intentionally omitted.
- **Proxy-remote mode (`--proxy-remote`):** Run `aecli mcp --proxy-remote` to bridge stdio JSON-RPC 2.0 directly to your active profile's Panel `/mcp` Streamable HTTP endpoint (forwarding `Mcp-Session-Id` and supporting both `application/json` and `text/event-stream` SSE responses) so clients always match the Panel's live MCP surface with zero version drift.
- **File & secret guardrails:** `read_server_file` and `read_template_file` block path traversal (`..`), block protected Aero credential files (`.aelion-*.ae`, `plugins/*/aero.ae`), and enforce `--max-file-bytes` (default `262144`, cap `1048576`). `get_server_logs` enforces `--max-log-lines` (default `200`, cap `1000`). Errors are secret-redacted, and `stdout` is strictly reserved for newline-delimited JSON-RPC frames.

### Running & Generating Client Config

```bash
# Local stdio MCP server (read-only default)
aecli mcp
aecli mcp serve --read-only

# Bridge stdio directly to the remote Panel /mcp endpoint
aecli --profile prod mcp --proxy-remote

# Local stdio MCP server with guarded operational tools and custom limits
aecli --profile prod mcp serve --allow-mutations --max-log-lines 500 --max-file-bytes 524288

# Generate a copy-pasteable mcpServers JSON snippet (generic, claude, or cursor)
aecli mcp config --client claude --profile prod
aecli mcp config --client cursor --allow-mutations
aecli mcp config --proxy-remote --profile prod
```

Example `mcpServers` entry:

```json
{
  "mcpServers": {
    "aelion-cloud": {
      "command": "aecli",
      "args": ["--profile", "prod", "mcp", "serve", "--proxy-remote"]
    }
  }
}
```

## Build from Source & Dev Checks

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
cargo llvm-cov --locked --summary-only
cargo build --locked --release
```

To embed a release signing key in custom builds, set `AELION_RELEASE_PUBKEY` (32-byte raw Ed25519 public key in base64 or hex) before compiling.

## Release Signing (Maintainers)

`.github/workflows/release.yml` signs `dist/SHA256SUMS.txt` → `dist/SHA256SUMS.txt.sig` via `scripts/sign-release.mjs` when `RELEASE_SIGNING_KEY` is configured and embeds `AELION_RELEASE_PUBKEY` at compile time:

```bash
# 1. Generate a PKCS#8 Ed25519 private key (store in Actions Secret: RELEASE_SIGNING_KEY)
openssl genpkey -algorithm ED25519 -out release-signing-key.pem

# 2. Extract the raw 32-byte base64 public key (store in Actions Variable: AELION_RELEASE_PUBKEY)
node -e "const fs=require('fs'),c=require('crypto'); const spki=c.createPublicKey(fs.readFileSync('release-signing-key.pem')).export({type:'spki',format:'der'}); console.log(spki.subarray(-32).toString('base64'));"
```

## Security & License

- Security reporting: [SECURITY.md](SECURITY.md)
- License: [MIT](LICENSE)
