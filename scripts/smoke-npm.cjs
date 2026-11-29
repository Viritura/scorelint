"use strict";

const assert = require("node:assert/strict");
const { spawnSync } = require("node:child_process");
const fs = require("node:fs");
const { createRequire } = require("node:module");
const os = require("node:os");
const path = require("node:path");
const { pathToFileURL } = require("node:url");

const [kind, installDir] = process.argv.slice(2);
if (!["cli", "wasm"].includes(kind) || !installDir) {
  throw new Error("Usage: node scripts/smoke-npm.cjs <cli|wasm> <install-directory>");
}
const installedRequire = createRequire(path.join(path.resolve(installDir), "package.json"));
const root = path.resolve(__dirname, "..");

function checkNotices(packageDir) {
  assert.equal(
    fs.readFileSync(path.join(packageDir, "THIRD_PARTY_NOTICES.txt"), "utf8"),
    fs.readFileSync(path.join(root, "THIRD_PARTY_NOTICES.txt"), "utf8")
  );
}

async function main() {
  if (kind === "cli") {
    const manifest = installedRequire.resolve("@viritura/scorelint/package.json");
    const launcher = path.join(path.dirname(manifest), "bin", "scorelint.cjs");
    checkNotices(path.dirname(manifest));
    const nativeManifest = installedRequire.resolve(
      `@viritura/scorelint-${process.platform}-${process.arch}/package.json`
    );
    checkNotices(path.dirname(nativeManifest));
    const help = spawnSync(process.execPath, [launcher, "--help"], { encoding: "utf8" });
    assert.equal(help.status, 0, help.stderr);
    assert.match(help.stdout, /Analyze musical content/);
    const lint = spawnSync(process.execPath, [launcher, "--format", "json",
      path.join(root, "fixtures", "orchestral-demo.mnx")], { encoding: "utf8" });
    assert.equal(lint.status, 1, lint.stderr);
    assert.equal(JSON.parse(lint.stdout).files.length, 1);
    const isolated = fs.mkdtempSync(path.join(os.tmpdir(), "scorelint-missing-"));
    try {
      const copy = path.join(isolated, "scorelint.cjs");
      fs.copyFileSync(launcher, copy);
      const missing = spawnSync(process.execPath, [copy, "--help"], { encoding: "utf8" });
      assert.equal(missing.status, 1);
      assert.match(missing.stderr, /native package .* is missing/);
    } finally {
      fs.rmSync(isolated, { recursive: true, force: true });
    }
  } else {
    const bindings = installedRequire("@viritura/scorelint-wasm");
    const score = fs.readFileSync(path.join(root, "fixtures", "orchestral-demo.mnx"), "utf8");
    assert.ok(JSON.parse(bindings.analyze(score, "mnx", "{}")).findings.length);
    assert.throws(() => bindings.analyzeMxl(new Uint8Array([1, 2, 3]), "{}"), /ZIP/i);
    const entry = installedRequire.resolve("@viritura/scorelint-wasm");
    checkNotices(path.join(path.dirname(entry), ".."));
    const esm = await import(pathToFileURL(path.join(path.dirname(entry), "index.mjs")));
    assert.ok(JSON.parse(esm.analyze(score, "mnx", "{}")).findings.length);
    const scriptsDir = fs.mkdtempSync(path.join(path.resolve(installDir), "esm-smoke-"));
    try {
      const nodeTest = path.join(scriptsDir, "node.mjs");
      fs.writeFileSync(nodeTest, `
import { analyze } from "@viritura/scorelint-wasm";
import { readFileSync } from "node:fs";
if (!JSON.parse(analyze(readFileSync(0, "utf8"), "mnx", "{}")).findings.length) process.exit(1);
`);
      const node = spawnSync(process.execPath, [nodeTest], { encoding: "utf8", input: score });
      assert.equal(node.status, 0, node.stderr);
      const browserTest = path.join(scriptsDir, "browser.mjs");
      fs.writeFileSync(browserTest, `
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { initSync, analyze } from "@viritura/scorelint-wasm";
const require = createRequire(import.meta.url);
initSync({ module: readFileSync(require.resolve("@viritura/scorelint-wasm/scorelint_wasm_bg.wasm")) });
if (!JSON.parse(analyze(readFileSync(0, "utf8"), "mnx", "{}")).findings.length) process.exit(1);
`);
      const browser = spawnSync(process.execPath, ["--conditions=browser", browserTest],
        { encoding: "utf8", input: score });
      assert.equal(browser.status, 0, browser.stderr);
    } finally {
      fs.rmSync(scriptsDir, { recursive: true, force: true });
    }
  }
  console.log(`Installed ${kind} package smoke test passed.`);
}

main().catch((error) => {
  console.error(error);
  process.exitCode = 1;
});
