<div align="center">

![yuki-turbo banner](./assets/banner.svg)

# yuki-turbo

**Ultra-fast Pure Rust networking SDK (`napi-rs` + HTTP/2 Keep-Alive daemon) built for VPS and Heroku bots.**

[![CI](https://img.shields.io/github/actions/workflow/status/SUDEEPBOTS/yuki-turbo/ci.yml?branch=main&style=flat-square&label=CI)](https://github.com/SUDEEPBOTS/yuki-turbo/actions/workflows/ci.yml)
[![Rust](https://img.shields.io/badge/Rust-1.80%2B-orange?style=flat-square&logo=rust)](https://www.rust-lang.org/)
[![Node.js](https://img.shields.io/badge/Node.js-18%2B-339933?style=flat-square&logo=node.js)](https://nodejs.org/)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue?style=flat-square)](./LICENSE)

[Architecture](./docs/ARCHITECTURE.md) • [Node.js Usage](#usage-nodejs--typescript) • [Python Sidecar](#usage-python-bots-vps--heroku) • [Live Benchmarks](#live-benchmarks) • [Contributing](./CONTRIBUTING.md)

</div>

---

## Why `yuki-turbo`?

Standard HTTP clients (`fetch`, `aiohttp`, `requests`, `curl`) routinely incur fresh DNS queries, cold TCP/TLS handshakes, runtime allocation overhead, and single-connection TCP throughput caps on shared VPS and Heroku dynos.

`yuki-turbo` solves this with a **100% open-source Pure Rust core** (`crates/yuki-turbo-core`):

- **Pre-Warmed `rustls` HTTP/2 Keep-Alive Pool (`TCP_NODELAY`)**: `warm()` establishes persistent multiplexed HTTP/2 TLS sockets ahead of time so playback requests pay `0 ms` handshake overhead.
- **In-Memory DNS Cache (`CachedDnsResolver`)**: Caches edge Anycast IPs for `300s` in Rust RAM to eliminate repeated resolver stalls.
- **Adaptive Parallel `206 Partial Content` Engine**: Fetches an initial `512 KB` probe so small files finish in 1 RTT, and automatically splits larger streams across concurrent HTTP/2 range workers.
- **Instant Voice-Chat Start (`firstChunk`)**: Grabs only the opening `128 KB` slice for sub-30ms playback initialization.
- **Dual Runtime Support**: Use natively inside **Node.js / TypeScript** via `napi-rs`, OR run `yuki-turbo daemon` (`127.0.0.1:8787`) as a zero-overhead local accelerator for **Python Telegram Music Bots** (`YukkiMusic`, `AloneMusic`, `PyTgCalls`).
- **Strict Binary Verification**: Validates media magic bytes (`ftyp`, `EBML`, `ID3`, `ADTS`, `OggS`, `fLaC`) and immediately rejects malformed HTML/JSON error pages.

---

## Live Benchmarks

Measured on Linux x86_64 against `https://v3.yukiapi.site` (`kJQP7kiw5Fk`):

| Method | Payload | Time | Throughput | Notes |
| --- | --- | --- | --- | --- |
| Node `fetch()` (cold) | `9.06 MB` Audio | `334.8 ms` | `216.6 Mbps` | Fresh TCP/TLS handshake |
| Node `fetch()` (repeat) | `9.06 MB` Audio | `293.6 ms` | `246.9 Mbps` | Single stream |
| **Rust `warm(4)`** | — | **`57.0 ms`** | — | Pre-opens 4× HTTP/2 sockets + DNS |
| **Rust `firstChunk(128KB)`** | `131,072 B` | **`24.8 ms`** | — | Opening slice ready for playback |
| **Rust Parallel Audio (`segs=5`)** | `9.06 MB` Audio | **`129.5 ms`** | **`559.9 Mbps`** | **2.27x faster** than repeat `fetch()` |
| **Rust RAM Repeat (`LOCAL-RAM-HIT`)** | `9.06 MB` Audio | **`0.01 ms`** | — | Zero-syscall hot LRU hit |
| **Rust 720p HD Video (`segs=5`)** | `47.3 MB` MP4 | **`253.6 ms`** | **`1492.7 Mbps`** | ~**1.49 Gbps** concurrent Range pull |

> Benchmarks can be reproduced on your own VPS with `YUKI_API_KEY=your_key npm run bench`.

---

## Usage (Node.js / TypeScript)

```bash
npm install yuki-turbo
```

```js
import { YukiTurboClient } from "yuki-turbo";

const client = new YukiTurboClient({
  baseUrl: "https://v3.yukiapi.site",
  apiKey: process.env.YUKI_API_KEY,
  concurrency: 4,
  cacheMaxMb: 64,
});

// Pre-warm HTTP/2 TLS connections + DNS cache on startup
await client.warm(4);

// Instant first 128 KB slice
const head = await client.firstChunk("kJQP7kiw5Fk", { chunkBytes: 131_072 });

// Full download directly to disk via Rust worker threads
const metrics = await client.downloadFile("kJQP7kiw5Fk", "./downloads/song.m4a");
console.log(metrics);
```

See full script in [`examples/node-basic.mjs`](./examples/node-basic.mjs).

---

## Usage (Python Bots / VPS & Heroku)

Keep your existing Python bot (`YukkiMusic`, `Pyrogram`, `PyTgCalls`) and offload network pooling + multi-stream downloads to `yuki-turbo`:

```python
import os
from python.yuki_turbo import YukiTurboSidecar

with YukiTurboSidecar(api_key=os.environ["YUKI_API_KEY"]) as edge:
    edge.download_file("kJQP7kiw5Fk", "./downloads/song.m4a")
```

Or run the standalone daemon alongside your process (`Procfile` / `systemd`):

```bash
YUKI_API_KEY=your_key npx yuki-turbo daemon --addr 127.0.0.1:8787 --concurrency 4
```

Then route HTTP calls in Python to `http://127.0.0.1:8787/stream/<VIDEO_ID>`.

---

## Build & Verify From Source

```bash
cargo test --workspace
npm run build
npm test
```

See [Architecture](./docs/ARCHITECTURE.md), [Security Policy](./SECURITY.md), and [Contributing](./CONTRIBUTING.md).

---

## License

[MIT](./LICENSE) © 2026 [Sudeep Mandal](https://github.com/SUDEEPBOTS)
