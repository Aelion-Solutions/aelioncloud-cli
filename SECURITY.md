# Security Policy

## Supported Versions

Security fixes are released on the latest `0.1.x` release line of `aelioncloud-cli` (`aecli`). Users should stay on the latest signed release using `aecli update`.

| Version | Supported |
| ------- | --------- |
| Latest `0.1.x` | Yes |
| Older `0.1.x` releases | No (please upgrade via `aecli update`) |

## Reporting a Vulnerability

**Please do not report security vulnerabilities through public GitHub issues, pull requests, or discussions.**

Report vulnerabilities privately using GitHub Private Vulnerability Reporting:

- https://github.com/Aelion-Solutions/aelioncloud-cli/security/advisories/new

### What to Include

To help us reproduce and remediate the issue quickly, please include:

- `aecli` version (`aecli --version`) and OS/architecture
- Affected command, installer script, or module
- Step-by-step reproduction instructions or a minimal proof of concept
- Potential security impact and any suggested mitigation

### Response Timeline

- **Acknowledgment:** within 72 hours of submission
- **Triage & Assessment:** within 7 days, including severity assessment and planned fix timeline
- **Coordinated Disclosure:** we coordinate release timing with reporters and credit researchers who wish to be acknowledged once a patched release is available

## Security Architecture Highlights

- **Signed Self-Updates & Installers:** Release checksum manifests (`SHA256SUMS.txt`) are signed with Ed25519 (`SHA256SUMS.txt.sig`) and verified against the embedded release public key before any binary is extracted or installed. Forged or tampered signatures are always rejected, even when `--allow-unsigned` is passed.
- **Credential Storage:** Access tokens, refresh tokens, and API keys are never written to `config.json`. They are stored using Windows DPAPI or the platform OS keyring (macOS Keychain / Linux Secret Service), with explicit stderr warnings if headless Unix environments fall back to `0600` file storage.
- **Transport & Redaction:** Non-local hosts require HTTPS, cross-origin and HTTPS-to-HTTP redirects are blocked to prevent credential leakage, and tokens/secrets/headers are redacted from error output and logs.
