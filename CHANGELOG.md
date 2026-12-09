# Changelog

All notable changes to `wirefetch` will be documented in this file.

## [0.1.1] - 2026-12-09

### Changed
- Updated default edge API endpoint to `https://apiwirefetch.com`.

## [0.1.0] - 2026-12-09

### Added
- `wirefetch-core`: Pure Rust HTTP/2 + `rustls` Keep-Alive pool, in-memory TTL DNS resolver, adaptive `206 Partial Content` range engine, `HotLruCache`, and strict binary magic verification.
- `wirefetch-napi`: Native Node.js N-API addon exposing `WirefetchClient` (`warm`, `firstChunk`, `downloadBuffer`, `downloadFile`, `info`, `search`, `stats`).
- `wirefetch-cli`: Native `wirefetch` binary with `daemon`, `get`, and `bench` commands for VPS & Heroku runtimes.
- `python/wirefetch.py`: Zero-dependency `WirefetchSidecar` context manager for Python bots.
- GitHub Actions CI & tag-based Release workflows.
