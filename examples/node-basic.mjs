import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const { WirefetchClient } = require("../index.js");

const apiKey = process.env.YUKI_API_KEY || process.env.WIREFETCH_API_KEY;
if (!apiKey) {
  console.error("Missing YUKI_API_KEY environment variable.");
  process.exit(1);
}

const client = new WirefetchClient({
  baseUrl: process.env.YUKI_API_URL || "https://apiwirefetch.com",
  apiKey,
  concurrency: 4,
  cacheMaxMb: 64,
});

const warmMs = await client.warm(4);
console.log(`Pool warmed in ${warmMs.toFixed(1)} ms`);

const head = await client.firstChunk("kJQP7kiw5Fk", { chunkBytes: 131_072 });
console.log("First chunk:", head.metrics);

const dl = await client.downloadFile("kJQP7kiw5Fk", "./downloads/kJQP7kiw5Fk.m4a");
console.log("Full track:", dl);
