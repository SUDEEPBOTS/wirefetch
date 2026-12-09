import test from "node:test";
import assert from "node:assert/strict";
import http from "node:http";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { YukiTurboClient, spawnDaemon } = require("../index.js");

function makeFakeMp4(totalBytes) {
  const buf = Buffer.alloc(totalBytes);
  Buffer.from([0x00, 0x00, 0x00, 0x18, 0x66, 0x74, 0x79, 0x70, 0x6d, 0x70, 0x34, 0x32]).copy(buf, 0);
  for (let i = 12; i < totalBytes; i += 257) {
    buf[i] = i & 0xff;
  }
  return buf;
}

test("Pure Rust YukiTurboClient performs Keep-Alive warm, firstChunk, parallel Range assembly, RAM hit, and file write", async () => {
  const payload = makeFakeMp4(2_400_000);
  let rangeRequests = 0;

  const server = http.createServer((req, res) => {
    if (req.url === "/health") {
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end('{"status":"running"}');
      return;
    }
    if (req.url.startsWith("/info/")) {
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end('{"id":"kJQP7kiw5Fk","title":"Demo"}');
      return;
    }
    const rHdr = req.headers.range;
    if (rHdr && rHdr.startsWith("bytes=")) {
      rangeRequests++;
      const [sStr, eStr] = rHdr.slice(6).split("-");
      const start = parseInt(sStr, 10);
      const end = eStr ? Math.min(payload.length - 1, parseInt(eStr, 10)) : payload.length - 1;
      const slice = payload.subarray(start, end + 1);
      res.writeHead(206, {
        "Content-Type": "audio/mp4",
        "Accept-Ranges": "bytes",
        "Content-Length": String(slice.length),
        "Content-Range": `bytes ${start}-${end}/${payload.length}`,
        "X-Yuki-Edge-Cache": "HIT",
      });
      res.end(slice);
      return;
    }
    res.writeHead(200, {
      "Content-Type": "audio/mp4",
      "Accept-Ranges": "bytes",
      "Content-Length": String(payload.length),
    });
    res.end(payload);
  });

  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const addr = server.address();
  const baseUrl = `http://127.0.0.1:${addr.port}`;

  const client = new YukiTurboClient({
    baseUrl,
    apiKey: "test_key",
    concurrency: 4,
    parallelThresholdBytes: 1_000_000,
    cacheMaxMb: 16,
  });

  try {
    const warmMs = await client.warm(2);
    assert.ok(warmMs >= 0);

    const first = await client.firstChunk("kJQP7kiw5Fk", { chunkBytes: 131_072 });
    assert.equal(first.data.length, 131_072);
    assert.equal(first.data.equals(payload.subarray(0, 131_072)), true);

    const full = await client.downloadBuffer("kJQP7kiw5Fk");
    assert.equal(full.metrics.bytes, payload.length);
    assert.equal(full.data.equals(payload), true);
    assert.ok(full.metrics.parallelSegments >= 2, `expected parallel segments >= 2, got ${full.metrics.parallelSegments}`);
    assert.ok(rangeRequests >= 3);

    const warmHit = await client.downloadBuffer("kJQP7kiw5Fk");
    assert.equal(warmHit.metrics.ramHit, true);
    assert.equal(warmHit.metrics.cacheStatus, "LOCAL-RAM-HIT");
    assert.equal(warmHit.data.equals(payload), true);

    const tmp = mkdtempSync(join(tmpdir(), "yuki-turbo-test-"));
    try {
      const outPath = join(tmp, "track.m4a");
      const fileMetrics = await client.downloadFile("kJQP7kiw5Fk", outPath);
      assert.equal(fileMetrics.bytes, payload.length);
      assert.equal(readFileSync(outPath).equals(payload), true);
    } finally {
      rmSync(tmp, { recursive: true, force: true });
    }

    const info = await client.info("kJQP7kiw5Fk");
    assert.equal(info.id, "kJQP7kiw5Fk");

    const stats = await client.stats();
    assert.ok(stats.totalRequests >= 4);
    assert.ok(stats.ramHits >= 2);
  } finally {
    server.close();
  }
});

test("Native Rust yuki-turbo daemon serves Python/HTTP clients over loopback", async () => {
  const payload = makeFakeMp4(64_000);
  const origin = http.createServer((req, res) => {
    if (req.url === "/health") {
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end('{"status":"running"}');
      return;
    }
    res.writeHead(200, { "Content-Type": "audio/mp4", "Content-Length": String(payload.length) });
    res.end(payload);
  });
  await new Promise((resolve) => origin.listen(0, "127.0.0.1", resolve));
  const originPort = origin.address().port;

  const probe = http.createServer();
  await new Promise((resolve) => probe.listen(0, "127.0.0.1", resolve));
  const daemonPort = probe.address().port;
  probe.close();

  const proc = spawnDaemon({
    addr: `127.0.0.1:${daemonPort}`,
    baseUrl: `http://127.0.0.1:${originPort}`,
    apiKey: "test_key",
    stdio: "pipe",
  });

  try {
    let healthy = false;
    for (let i = 0; i < 40; i++) {
      try {
        const r = await fetch(`http://127.0.0.1:${daemonPort}/health`);
        if (r.ok) {
          healthy = true;
          break;
        }
      } catch {}
      await new Promise((r) => setTimeout(r, 50));
    }
    assert.equal(healthy, true, "Rust daemon should respond on /health");

    const streamRes = await fetch(`http://127.0.0.1:${daemonPort}/stream/kJQP7kiw5Fk?type=audio`);
    assert.equal(streamRes.status, 200);
    const got = Buffer.from(await streamRes.arrayBuffer());
    assert.equal(got.equals(payload), true);
  } finally {
    proc.kill("SIGTERM");
    origin.close();
  }
});
