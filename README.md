# Aelion Cloud CLI (`aecli`)

[![CI](https://github.com/Aelion-Solutions/aelioncloud-cli/actions/workflows/ci.yml/badge.svg)](https://github.com/Aelion-Solutions/aelioncloud-cli/actions/workflows/ci.yml)
![License](https://img.shields.io/badge/license-MIT-blue)

Rust CLI for remote management of Aelion Cloud panels, daemons, servers, templates, auto-scaling groups, files, settings, audit logs, and backups.

## Build

```bash
cargo build
cargo build --release
```

Release binary lives at `target/release/aecli` (`target/release/aecli.exe` on Windows).

Prebuilt archives (`linux-x64`, `linux-arm64`, `windows-x64`, `macos-arm64`, `macos-x64`) and `SHA256SUMS.txt` are published on [GitHub Releases](https://github.com/Aelion-Solutions/aelioncloud-cli/releases).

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

- `--host <URL>` (`-H`): override API host URL for this invocation
- `--profile <NAME>`: run against a named remote context profile
- `--config <PATH>`: use an alternate config file path
- `--json`: emit structured JSON output
- `--dry-run`: preview mutations without executing them
- `--yes` (`-y`): skip interactive confirmations
- `--quiet` (`-q`), `--verbose` (`-v`), `--no-color`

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
aecli servers list [--node <id>] [--group <id>] [--type <type>] [--status <status>]
aecli servers get <id>
aecli servers create --name lobby-1 --node <node-id> --software paper --version 1.21.4 \
  --port 25565 --memory 4096 --max-players 100 --template <tpl-id> \
  --jvm-arg -Xms2G --server-arg nogui --auto-start --auto-start-on-boot --restart-on-crash
aecli servers start <id>
aecli servers stop <id>
aecli servers restart <id>
aecli servers kill <id>
aecli servers command <id> say Server restarting soon
aecli servers proxy-children list <proxy-id>
aecli servers proxy-children attach <proxy-id> <backend-id> --role lobby --config-name lobby
aecli servers proxy-children detach <proxy-id> <backend-id>
aecli servers proxy-children resync <proxy-id>
aecli servers delete <id> --force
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
aecli version
aecli logs system --lines 100
aecli maintenance jobs
aecli maintenance cleanup
```

## Dev Checks

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release
```

## License

MIT
