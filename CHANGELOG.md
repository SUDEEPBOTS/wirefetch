# Changelog

All notable changes to `yuki-turbo` will be documented in this file.

## [0.1.0] - 2026-12-09

### Added
- `yuki-turbo-core`: Pure Rust HTTP/2 + `rustls` Keep-Alive pool, in-memory TTL DNS resolver, adaptive parallel `206 Partial Content` downloader, `HotLruCache`, and strict binary magic verification.
- `yuki-turbo-napi`: Native Node.js N-API addon exposing `YukiTurboClient` (`warm`, `firstChunk`, `downloadBuffer`, `downloadFile`, `info`, `search`, `stats`).
- `yuki-turbo-cli`: Native `yuki-turbo` binary with `daemon`, `get`, and `bench` commands for VPS & Heroku runtimes.
- `python/yuki_turbo.py`: Zero-dependency `YukiTurboSidecar` context manager for Python bots.
- GitHub Actions CI & tag-based Release workflows.
