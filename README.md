# Aelion CLI (Rust)

Fast, standalone CLI for managing Aelion Cloud servers, nodes, and resources. Built in Rust for maximum performance and zero runtime dependencies.

## Features

- 🚀 **Fast** - Rust-powered, optimized binary
- 📦 **Standalone** - No runtime dependencies
- 🔐 **Secure** - Credential storage in system config directory
- 🎨 **Beautiful** - Colored output and progress indicators
- ⚡ **Async** - Non-blocking I/O for fast API calls

## Installation

### Option 1: Build from Source

```bash
# From project root
cd cli
cargo build --release

# Binary will be at: target/release/aelion.exe (Windows) or target/release/aelion (Linux/macOS)

# Optional: Copy to system PATH
# Windows
copy target\release\aelion.exe C:\Windows\System32\

# Linux/macOS
sudo cp target/release/aelion /usr/local/bin/
```

### Option 2: Install via Cargo

```bash
cd cli
cargo install --path .
```

## Quick Start

```bash
# Login
aelion login

# List servers
aelion servers list

# Check system status
aelion status

# Get help
aelion --help
```

## Usage

### Authentication

```bash
# Login to default host (localhost:3001)
aelion login

# Login to custom host
aelion login --host https://cloud.example.com

# Login with credentials
aelion login -u admin -p password

# Check current session
aelion whoami

# Logout
aelion logout
```

### Server Management

```bash
# List all servers
aelion servers list
aelion servers ls      # alias

# Get server details
aelion servers get srv_123456

# Control servers
aelion servers start srv_123456
aelion servers stop srv_123456
aelion servers restart srv_123456

# Delete server
aelion servers delete srv_123456
aelion servers delete srv_123456 --force  # skip confirmation
```

### Node Management

```bash
# List all nodes
aelion nodes list

# Get node details
aelion nodes get node_123456

# Check node health
aelion nodes health node_123456
```

### System Commands

```bash
# System status
aelion status

# Health check
aelion health

# Version info
aelion version
```

## Configuration

Config file location:
- **Windows**: `%APPDATA%\aelion-cli\config.json`
- **macOS**: `~/Library/Application Support/aelion-cli/config.json`
- **Linux**: `~/.config/aelion-cli/config.json`

Example config:
```json
{
  "host": "http://localhost:3001",
  "token": "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9...",
  "refresh_token": "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9...",
  "user_id": "usr_123456",
  "username": "admin"
}
```

## Building

### Debug Build
```bash
cargo build
```

### Release Build (Optimized)
```bash
cargo build --release
```

### Cross-Compilation

```bash
# For Windows (from Linux)
cargo build --release --target x86_64-pc-windows-gnu

# For Linux (from Windows via WSL)
cargo build --release --target x86_64-unknown-linux-gnu

# For macOS (requires macOS SDK)
cargo build --release --target x86_64-apple-darwin
```

## Development

```bash
# Run without building
cargo run -- --help

# Run with arguments
cargo run -- login
cargo run -- servers list

# Format code
cargo fmt

# Lint
cargo clippy

# Run tests
cargo test
```

## Binary Size

The release binary is optimized for size:
- **Windows**: ~6-8 MB
- **Linux**: ~5-7 MB  
- **macOS**: ~6-8 MB

Further optimization possible with:
```bash
# Strip symbols and use upx compression
cargo build --release
strip target/release/aelion
upx --best --lzma target/release/aelion
```

## Performance

Typical command execution times:
- **Login**: ~100-200ms
- **List resources**: ~50-100ms
- **Single queries**: ~30-50ms

## Examples

### Complete Workflow

```bash
# 1. Login
$ aelion login
ℹ Host set to: http://localhost:3001
Username: admin
Password: ********
✓ Login successful!
ℹ Logged in as admin
ℹ Host: http://localhost:3001

# 2. Check status
$ aelion status

System Status
─────────────

  Status:       ● HEALTHY
  Version:      1.0.0
  Uptime:       2h 15m
  Database:     Connected

  Servers:      5
  Nodes:        2
  Users:        3

# 3. Manage servers
$ aelion servers list
$ aelion servers start srv_123456
✓ Server srv_123456 started successfully
```

## Troubleshooting

### Authentication Issues
```bash
# Clear credentials and re-login
aelion logout
aelion login
```

### Connection Issues
```bash
# Verify backend is running
curl http://localhost:3001/api/health

# Check/update host
aelion logout
aelion login --host http://localhost:3001
```

### Build Issues
```bash
# Update Rust toolchain
rustup update

# Clean and rebuild
cargo clean
cargo build --release
```

## Dependencies

Core dependencies:
- `tokio` - Async runtime
- `reqwest` - HTTP client
- `clap` - Command-line parsing
- `serde` - Serialization
- `colored` - Terminal colors
- `indicatif` - Progress indicators
- `prettytable-rs` - Table formatting
- `dialoguer` - Interactive prompts

## License

MIT
