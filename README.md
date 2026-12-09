<div align="center">

<img src="./assets/banner.svg" alt="yuki-turbo banner" width="100%" />

# yuki-turbo

**High-throughput Pure Rust networking SDK (`N-API` + HTTP/2 Keep-Alive daemon) engineered for low-latency media delivery on VPS and Heroku.**

[![CI](https://img.shields.io/github/actions/workflow/status/SUDEEPBOTS/yuki-turbo/ci.yml?branch=main&style=flat-square&label=CI)](https://github.com/SUDEEPBOTS/yuki-turbo/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/Rust-1.80%2B-ea580c?style=flat-square&logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Node.js](https://img.shields.io/badge/Node.js-18%2B-16a34a?style=flat-square&logo=node.js&logoColor=white)](https://nodejs.org/)
[![TypeScript](https://img.shields.io/badge/TypeScript-Ready-2563eb?style=flat-square&logo=typescript&logoColor=white)](./index.d.ts)
[![License: MIT](https://img.shields.io/badge/License-MIT-475569?style=flat-square)](./LICENSE)

[Overview](#overview) · [Installation](#installation) · [Quick Start](#quick-start) · [API Reference](#api-reference) · [Benchmarks](#benchmarks) · [Architecture](./docs/ARCHITECTURE.md)

</div>

---

## Overview

General-purpose HTTP clients (`fetch`, `requests`, `aiohttp`, `curl`) often lose valuable milliseconds on shared VPS and Heroku dynos due to repeated DNS resolution, cold TCP/TLS handshakes, runtime memory copies, and single-stream TCP throughput limits.

`yuki-turbo` moves the entire transport layer into a clean, auditable **Rust core** (`crates/yuki-turbo-core`):

| Capability | Benefit |
| --- | --- |
| **Pre-Warmed `rustls` HTTP/2 Pool** | Keeps multiplexed TLS 1.3 sockets hot with `TCP_NODELAY` so subsequent requests pay `0 ms` handshake cost. |
| **In-Memory DNS Pinning** | Resolves and caches edge Anycast IPs in Rust RAM (`300s` TTL), removing per-request DNS lookup jitter. |
| **Adaptive `206` Range Engine** | Uses an opening `512 KB` range probe so small streams finish in one round-trip while larger media is fetched efficiently across multiplexed HTTP/2 segments. |
| **Instant Opening Slice** | `firstChunk()` pulls only the initial `128 KB` frame for rapid voice-chat and player startup. |
| **Hot LRU Memory Cache** | Serves repeated media lookups directly from Rust memory with zero network round-trips. |
| **Cross-Runtime Bridge** | Runs natively inside **Node.js / TypeScript** via `napi-rs`, or as a loopback HTTP daemon (`127.0.0.1:8787`) for **Python** bots. |
| **Strict Media Guard** | Validates binary signatures (`ftyp`, `EBML`, `ID3`, `ADTS`, `OggS`, `fLaC`) and rejects malformed HTML or JSON payloads. |

---

## Installation

### Node.js / TypeScript

```bash
npm install yuki-turbo
```

### Build From Source

Requires Rust (`stable`) and Node.js `>= 18`:

```bash
git clone https://github.com/SUDEEPBOTS/yuki-turbo.git
cd yuki-turbo
npm run build
npm test
```

---

## Quick Start

### Node.js / TypeScript

```js
import { YukiTurboClient } from "yuki-turbo";

const client = new YukiTurboClient({
  baseUrl: process.env.YUKI_API_URL || "https://v3.yukiapi.site",
  apiKey: process.env.YUKI_API_KEY,
  concurrency: 4,
  cacheMaxMb: 64,
});

// Pre-warm HTTP/2 TLS sockets and DNS cache during application startup
await client.warm(4);

// Retrieve only the opening 128 KB slice for instant playback start
const head = await client.firstChunk("kJQP7kiw5Fk", { chunkBytes: 131_072 });

// Stream full media directly to disk via Rust worker threads
const metrics = await client.downloadFile("kJQP7kiw5Fk", "./downloads/track.m4a");
console.log(metrics);
```

Full example: [`examples/node-basic.mjs`](./examples/node-basic.mjs)

### Python Sidecar (VPS & Heroku)

Keep your existing Python stack (`YukkiMusic`, `Pyrogram`, `PyTgCalls`, `httpx`) and delegate connection pooling and range assembly to the native Rust daemon:

```python
import os
from python.yuki_turbo import YukiTurboSidecar

with YukiTurboSidecar(api_key=os.environ["YUKI_API_KEY"]) as edge:
    edge.download_file("kJQP7kiw5Fk", "./downloads/track.m4a")
```

Or launch the standalone daemon alongside your process (`Procfile` / `systemd`):

```bash
YUKI_API_KEY=your_key yuki-turbo daemon --addr 127.0.0.1:8787 --concurrency 4
```

Then point local HTTP requests to `http://127.0.0.1:8787/stream/<VIDEO_ID>`. See [`examples/python-bot.py`](./examples/python-bot.py).

---

## API Reference

### `new YukiTurboClient(options?)`

| Option | Type | Default | Description |
| --- | --- | --- | --- |
| `baseUrl` | `string` | `"https://v3.yukiapi.site"` | Upstream edge API origin URL. |
| `apiKey` | `string` | `""` | API key sent via `X-API-Key` header and query parameter. |
| `concurrency` | `number` | `4` | Maximum concurrent HTTP/2 segment workers (`1`–`8`). |
| `cacheMaxMb` | `number` | `64` | In-memory LRU cache budget in MB (`0` disables caching). |
| `dnsTtlSecs` | `number` | `300` | In-memory DNS cache lifetime in seconds. |
| `timeoutSecs` | `number` | `60` | Per-request timeout in seconds. |

### Methods

- `client.warm(connections?: number): Promise<number>` — Pre-resolves DNS and opens persistent HTTP/2 TLS sockets. Returns warmup duration in `ms`.
- `client.firstChunk(id: string, options?: StreamOptions): Promise<DownloadResult>` — Fetches the opening `chunkBytes` (default `131072`) slice.
- `client.downloadBuffer(id: string, options?: StreamOptions): Promise<DownloadResult>` — Downloads verified media into a Node `Buffer` with transfer metrics.
- `client.downloadFile(id: string, destPath: string, options?: StreamOptions): Promise<DownloadMetrics>` — Writes verified media directly to disk on Rust worker threads.
- `client.info(id: string): Promise<Record<string, unknown>>` — Queries `/info/:id` over the persistent HTTP/2 pool.
- `client.search(query: string, limit?: number): Promise<Record<string, unknown>>` — Queries `/search` over the persistent HTTP/2 pool.
- `client.stats(): Promise<ClientStats>` — Returns request counts, RAM cache utilization, and DNS hit telemetry.

---

## Benchmarks

Measured on Linux `x86_64` against `https://v3.yukiapi.site` (`kJQP7kiw5Fk`):

| Benchmark Case | Payload Size | Elapsed | Throughput | Cache State |
| --- | --- | --- | --- | --- |
| Node `fetch()` (cold) | `9.06 MB` Audio | `334.8 ms` | `216.6 Mbps` | Edge |
| Node `fetch()` (repeat) | `9.06 MB` Audio | `293.6 ms` | `246.9 Mbps` | Edge |
| **Rust `warm(4)`** | — | **`57.0 ms`** | — | HTTP/2 + DNS Ready |
| **Rust `firstChunk(128 KB)`** | `131,072 B` | **`24.8 ms`** | — | `L1-HIT` |
| **Rust Full Audio** | `9.06 MB` Audio | **`129.5 ms`** | **`559.9 Mbps`** | `L1-HIT` |
| **Rust RAM Repeat** | `9.06 MB` Audio | **`0.01 ms`** | — | `LOCAL-RAM-HIT` |
| **Rust 720p HD Video** | `47.3 MB` MP4 | **`253.6 ms`** | **`1492.7 Mbps`** | `EDGE-HIT` |

Reproduce directly on your own VPS or dyno:

```bash
YUKI_API_KEY=your_key npm run bench
```

---

## CLI Usage

```bash
# Start local Keep-Alive daemon on loopback
YUKI_API_KEY=your_key yuki-turbo daemon --addr 127.0.0.1:8787

# Download audio or 720p video directly
YUKI_API_KEY=your_key yuki-turbo get kJQP7kiw5Fk -o track.m4a
YUKI_API_KEY=your_key yuki-turbo get kJQP7kiw5Fk --video --quality 720 -o video.mp4

# Run built-in latency and throughput benchmark
YUKI_API_KEY=your_key yuki-turbo bench kJQP7kiw5Fk --iterations 3
```

---

## Project Layout

```text
yuki-turbo/
├── crates/
│   ├── yuki-turbo-core/   # HTTP/2 pool, RAM DNS resolver, 206 range engine, LRU cache
│   ├── yuki-turbo-napi/   # Node.js N-API native bindings (YukiTurboClient)
│   └── yuki-turbo-cli/    # Standalone CLI & loopback HTTP acceleration daemon
├── python/
│   └── yuki_turbo.py      # Zero-dependency YukiTurboSidecar wrapper
├── examples/              # Node.js & Python starter scripts
├── docs/                  # Architecture notes
├── index.js               # Node.js entry point & daemon spawner
└── index.d.ts             # TypeScript definitions
```

---

## Security & Contributing

- Store API keys strictly in environment variables or `.env` — never commit credentials.
- Read [SECURITY.md](./SECURITY.md) for responsible disclosure and media verification guarantees.
- Read [CONTRIBUTING.md](./CONTRIBUTING.md) and [CHANGELOG.md](./CHANGELOG.md) for development guidelines.

---

## License

[MIT](./LICENSE) © 2026 [Sudeep Mandal](https://github.com/SUDEEPBOTS)
