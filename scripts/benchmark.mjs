import { createRequire } from "node:module";
import { performance } from "node:perf_hooks";

const require = createRequire(import.meta.url);
const { WirefetchClient } = require("../index.js");

const baseUrl = process.env.WIREFETCH_API_URL || process.env.YUKI_API_URL || "https://apiwirefetch.com";
const apiKey = process.env.WIREFETCH_API_KEY || process.env.YUKI_API_KEY || "";
const videoId = process.env.YUKI_BENCH_ID || "kJQP7kiw5Fk";

if (!apiKey) {
  console.error("Set YUKI_API_KEY before running benchmark: YUKI_API_KEY=... npm run bench");
  process.exit(1);
}

async function benchFetchSingle(label, url) {
  const t0 = performance.now();
  const res = await fetch(url, { headers: { "X-API-Key": apiKey } });
  const buf = Buffer.from(await res.arrayBuffer());
  const ms = performance.now() - t0;
  const mbps = (buf.length * 8) / (ms / 1000) / 1_000_000;
  console.log(`${label}: ${res.status} | ${buf.length} bytes | ${ms.toFixed(1)} ms | ${mbps.toFixed(1)} Mbps`);
}

console.log(`=== Benchmarking ${baseUrl} on ${videoId} ===`);
await benchFetchSingle("Node fetch() audio (cold TLS/DNS)", `${baseUrl}/stream/${videoId}?type=audio`);
await benchFetchSingle("Node fetch() audio (repeat)      ", `${baseUrl}/stream/${videoId}?type=audio`);

const client = new WirefetchClient({
  baseUrl,
  apiKey,
  concurrency: 4,
  cacheMaxMb: 64,
});
const warmMs = await client.warm(4);
console.log(`wirefetch Keep-Alive warm(4): ${warmMs.toFixed(1)} ms`);

const fc = await client.firstChunk(videoId, { mediaType: "audio", chunkBytes: 131_072 });
console.log(`wirefetch firstChunk(128KB) : ${fc.data.length} bytes | ${fc.metrics.elapsedMs.toFixed(1)} ms | cache=${fc.metrics.cacheStatus}`);

const r1 = await client.downloadBuffer(videoId, { mediaType: "audio" });
console.log(`wirefetch audio (Edge/Range): ${r1.metrics.bytes} bytes | ${r1.metrics.elapsedMs.toFixed(1)} ms | ${r1.metrics.mbps.toFixed(1)} Mbps | segs=${r1.metrics.parallelSegments} | cache=${r1.metrics.cacheStatus}`);

const r2 = await client.downloadBuffer(videoId, { mediaType: "audio" });
console.log(`wirefetch audio (RAM repeat): ${r2.metrics.bytes} bytes | ${r2.metrics.elapsedMs.toFixed(2)} ms | ${r2.metrics.mbps.toFixed(1)} Mbps | cache=${r2.metrics.cacheStatus}`);

const v1 = await client.downloadBuffer(videoId, { mediaType: "video", quality: "720" });
console.log(`wirefetch video 720p (Range): ${v1.metrics.bytes} bytes | ${v1.metrics.elapsedMs.toFixed(1)} ms | ${v1.metrics.mbps.toFixed(1)} Mbps | segs=${v1.metrics.parallelSegments} | cache=${v1.metrics.cacheStatus}`);
