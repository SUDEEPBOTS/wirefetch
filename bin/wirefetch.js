#!/usr/bin/env node
const { spawnSync } = require("child_process");
const { resolveCliBinaryPath } = require("../index");

const bin = resolveCliBinaryPath();
const res = spawnSync(bin, process.argv.slice(2), { stdio: "inherit" });
process.exit(res.status ?? 1);
