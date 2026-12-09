const { existsSync } = require("fs");
const { join } = require("path");
const { spawn } = require("child_process");

function resolveNativeAddonPath() {
  const candidates = [
    join(__dirname, "native", `yuki-turbo.${process.platform}-${process.arch}-gnu.node`),
    join(__dirname, "native", `yuki-turbo.${process.platform}-${process.arch}.node`),
    join(__dirname, "native", "yuki-turbo.node"),
  ];
  for (const p of candidates) {
    if (existsSync(p)) return p;
  }
  throw new Error(
    `Native Rust addon not found for ${process.platform}-${process.arch}. Run "npm run build" first.`
  );
}

function resolveCliBinaryPath() {
  const ext = process.platform === "win32" ? ".exe" : "";
  const candidates = [
    join(__dirname, "native", `yuki-turbo${ext}`),
    join(__dirname, "target", "release", `yuki-turbo${ext}`),
  ];
  for (const p of candidates) {
    if (existsSync(p)) return p;
  }
  throw new Error('Native Rust CLI binary "yuki-turbo" not found. Run "npm run build" first.');
}

const nativeBinding = require(resolveNativeAddonPath());

class YukiTurboClient extends nativeBinding.YukiTurboClient {
  async info(id) {
    return JSON.parse(await this.fetchJson(`/info/${encodeURIComponent(id)}`));
  }

  async search(query, limit = 10) {
    return JSON.parse(
      await this.fetchJson(`/search?q=${encodeURIComponent(query)}&limit=${limit}`)
    );
  }
}

function spawnDaemon(options = {}) {
  const bin = resolveCliBinaryPath();
  const args = ["daemon"];
  if (options.addr) args.push("--addr", String(options.addr));
  if (options.baseUrl) args.push("--base-url", String(options.baseUrl));
  if (options.apiKey) args.push("--key", String(options.apiKey));
  if (options.concurrency) args.push("--concurrency", String(options.concurrency));
  if (options.cacheMaxMb !== undefined) args.push("--cache-mb", String(options.cacheMaxMb));

  return spawn(bin, args, {
    stdio: options.stdio || "inherit",
    env: process.env,
  });
}

module.exports = {
  YukiTurboClient,
  spawnDaemon,
  resolveNativeAddonPath,
  resolveCliBinaryPath,
};
