# Aelion CLI

Rust CLI for talking to Aelion Cloud API.

## What It Does

- login and store session
- inspect current user
- list and manage servers
- inspect nodes
- check platform status and health

## Build

```bash
cargo build
cargo build --release
```

## Run

```bash
cargo run -- --help
```

Release binary lives under `target/release/`.

## Common Commands

```bash
aelion login
aelion whoami

aelion servers list
aelion servers get srv_123456
aelion servers start srv_123456
aelion servers stop srv_123456
aelion servers restart srv_123456
aelion servers delete srv_123456 --force

aelion nodes list
aelion nodes get node_123456
aelion nodes health node_123456

aelion status
aelion health
aelion version
```

## Config Location

- Windows: `%APPDATA%\aelion-cli\config.json`
- macOS: `~/Library/Application Support/aelion-cli/config.json`
- Linux: `~/.config/aelion-cli/config.json`

Do not print or commit token values.

## Dev Checks

```bash
cargo fmt
cargo clippy
cargo test
```

## Notes

- Command names should stay stable and script-friendly.
- Network and auth behavior should stay centralized in shared client code.
- Error messages should say what failed and what user should try next.

## Troubleshooting

```bash
rustup update
cargo clean
cargo build --release
```

## License

MIT
