# Security Policy

## Supported Versions

| Version | Supported |
| --- | --- |
| `0.1.x` | Yes |

## Security Design Guarantees

- **Zero Bundled Secrets**: `wirefetch` contains no hardcoded API keys, tokens, or upstream credentials. Always supply keys via `.env` or runtime environment variables.
- **Strict Media Payload Guard**: Binary responses are checked against known media headers (`ftyp`, `EBML`, `ID3`, `ADTS`, `OggS`, `fLaC`) and explicitly reject HTML, JSON, or XML error payloads.
- **Loopback-Only Sidecar by Default**: `wirefetch daemon` binds to `127.0.0.1:8787` so credentials never leave localhost unencrypted.

## Reporting a Vulnerability

Please report security issues privately via GitHub Security Advisories or Telegram `@sudeeptelegram` instead of opening a public issue.
