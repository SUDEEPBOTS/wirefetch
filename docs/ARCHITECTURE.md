# Architecture Overview

`yuki-turbo` removes client-side DNS, TLS handshake, Python GIL / JS GC overhead, and single-TCP stream throttling on VPS and Heroku dynos.

```mermaid
flowchart LR
    A["Node.js App / N-API"] --> C["yuki-turbo-core (Pure Rust)"]
    B["Python Bot (YukkiMusic / PyTgCalls)"] -->|"HTTP/1.1 Keep-Alive (127.0.0.1:8787)"| D["yuki-turbo daemon"]
    D --> C
    C -->|"1. RAM Cache Hit (~0.01 ms)"| L["HotLruCache"]
    C -->|"2. Zero-ms DNS Lookup"| R["CachedDnsResolver (300s TTL)"]
    C -->|"3. Pre-Warmed HTTP/2 TLS Pool"| P["rustls + TCP_NODELAY"]
    P -->|"4. 512 KB Probe + Parallel 206 Ranges"| E["Edge API PoP (v3.yukiapi.site)"]
```

## Key Subsystems

1. **In-Memory DNS Pinning (`CachedDnsResolver`)**: Implements `reqwest::dns::Resolve` to resolve and cache host Anycast IPs in Rust memory for 300s, avoiding per-request libc DNS latency spikes.
2. **Pre-Warmed Multiplexed HTTP/2 Pool**: `warm(connections)` opens TLS 1.3 + HTTP/2 sockets upfront with `TCP_NODELAY`, `http2_adaptive_window`, and periodic keep-alive pings (`15s`).
3. **Adaptive Range Splitter**: Sends an initial `bytes=0-524287` probe. Small files (`<= 512 KB`) complete in a single round-trip with zero wasted requests. Larger media with `Accept-Ranges: bytes` fans out across `N` concurrent HTTP/2 workers and reassembles chunks directly into a pre-sized byte buffer.
4. **Loopback Acceleration Daemon**: Python bots can point requests to `http://127.0.0.1:8787` using `YukiTurboSidecar` or `yuki-turbo daemon`, offloading TLS, connection pooling, and multi-range assembly into native Rust threads.
