#!/usr/bin/env node
"use strict";

const { spawnSync } = require("node:child_process");
const { constants } = require("node:os");
const path = require("node:path");

const platform = `${process.platform}-${process.arch}`;
const supported = new Set([
  "darwin-arm64",
  "darwin-x64",
  "linux-arm64",
  "linux-x64",
  "win32-arm64",
  "win32-x64",
]);
if (!supported.has(platform)) {
  console.error(`Scorelint does not support ${platform}.`);
  process.exit(1);
}

const packageName = `@viritura/scorelint-${platform}`;
let packagePath;
try {
  packagePath = require.resolve(`${packageName}/package.json`);
} catch (error) {
  if (error.code !== "MODULE_NOT_FOUND") throw error;
  console.error(
    `Scorelint's native package ${packageName} is missing. Reinstall with optional dependencies enabled.`
  );
  process.exit(1);
}

const binary = path.join(path.dirname(packagePath), process.platform === "win32" ? "scorelint.exe" : "scorelint");
const result = spawnSync(binary, process.argv.slice(2), { stdio: "inherit" });
if (result.error) {
  console.error(`Cannot start Scorelint: ${result.error.message}`);
  process.exit(1);
}
if (result.signal) {
  process.exit(128 + (constants.signals[result.signal] || 0));
}
process.exit(result.status === null ? 1 : result.status);
