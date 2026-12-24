"use strict";

const assert = require("node:assert/strict");
const { spawnSync } = require("node:child_process");
const crypto = require("node:crypto");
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

/** Apply one RFC 6902 add, remove, or replace in place, without rebasing indices. */
function applyOperation(rootValue, op) {
  const tokens = op.path.slice(1).split("/").map((t) => t.replaceAll("~1", "/").replaceAll("~0", "~"));
  const index = (token, length, append) => {
    if (append && token === "-") return length;
    assert.match(token, /^(0|[1-9]\d*)$/);
    const value = Number(token);
    assert.ok(value < length || (append && value === length), `${op.path} is out of range`);
    return value;
  };
  let parent = rootValue;
  for (const token of tokens.slice(0, -1)) {
    parent = Array.isArray(parent) ? parent[index(token, parent.length, false)] : parent[token];
    assert.ok(parent !== undefined, `${op.path} does not exist`);
  }
  const key = tokens.at(-1);
  if (Array.isArray(parent)) {
    const at = index(key, parent.length, op.op === "add");
    if (op.op === "add") parent.splice(at, 0, structuredClone(op.value));
    else if (op.op === "remove") parent.splice(at, 1);
    else parent[at] = structuredClone(op.value);
  } else {
    assert.ok(op.op === "add" || Object.hasOwn(parent, key), `${op.path} does not exist`);
    if (op.op === "remove") delete parent[key];
    else parent[key] = structuredClone(op.value);
  }
}

/** Proposals match their findings and apply together, in listed order, to the analyzed source. */
function checkProposals(bindings) {
  const source = fs.readFileSync(path.join(root, "fixtures", "rhythm-fixes.mnx"), "utf8");
  const config = JSON.stringify({
    rules: { "rhythm/strong-boundary": "info", "rhythm/beam-boundary": "info" },
  });
  const report = JSON.parse(bindings.analyze(source, "mnx", config));
  const set = JSON.parse(bindings.proposeFixes(source, "mnx", config));
  assert.equal(set.schemaVersion, 1);
  assert.equal(set.kind, "scorelint-fix-proposals");
  assert.equal(set.source.format, "mnx");
  assert.equal(set.source.sha256, crypto.createHash("sha256").update(source).digest("hex"));
  assert.equal(set.source.sha256, report.sourceSha256);
  // Measure 3's accented half note is split too, with its accent on the first piece.
  assert.equal(set.proposals.length, 5);
  const key = (item) => JSON.stringify([item.ruleId, item.location.selector, item.message]);
  const findings = new Map(report.findings.map((finding) => [key(finding), finding]));
  for (const proposal of set.proposals) {
    assert.equal(findings.get(key(proposal))?.severity, proposal.severity);
    assert.ok(proposal.id && proposal.description && proposal.patch.length);
    for (const op of proposal.patch) {
      assert.match(op.path, /^\/parts\/\d+\/measures\/\d+\/(beams|sequences\/\d+\/content)(\/|$)/);
      assert.ok(["add", "remove", "replace"].includes(op.op));
    }
  }
  const patched = JSON.parse(source);
  for (const op of set.proposals.flatMap((proposal) => proposal.patch)) applyOperation(patched, op);
  const after = JSON.parse(bindings.analyze(JSON.stringify(patched), "mnx", config));
  assert.deepEqual(after.findings, []);
  const accented = patched.parts[0].measures[2].sequences[0].content;
  assert.deepEqual(accented[1].markings, { accent: {} });
  assert.equal(accented[2].markings, undefined);
  assert.throws(() => bindings.proposeFixes(source, "musicxml", config), /only available for MNX/);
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
    const catalog = JSON.parse(bindings.describeRules(JSON.stringify({
      rules: { "rhythm/beam-boundary": "error" },
      parts: { P3: { rules: { "rhythm/beam-boundary": "off" } } },
    })));
    assert.equal(catalog.schemaVersion, 1);
    assert.equal(catalog.kind, "scorelint-rules");
    const beam = catalog.rules.find((rule) => rule.id === "rhythm/beam-boundary");
    assert.ok(beam.description.length);
    assert.equal(beam.category, "rhythm");
    assert.equal(beam.level, "error");
    assert.equal(beam.levelSource, "config");
    assert.equal(beam.fixable, true);
    assert.deepEqual(beam.partOverrides, [{ partId: "P3", level: "off" }]);
    assert.throws(() => bindings.describeRules('{"rules":{"typo":"error"}}'), /unknown rule/);
    checkProposals(bindings);
    assert.throws(() => bindings.analyzeMxl(new Uint8Array([1, 2, 3]), "{}"), /ZIP/i);
    const entry = installedRequire.resolve("@viritura/scorelint-wasm");
    checkNotices(path.join(path.dirname(entry), ".."));
    const esm = await import(pathToFileURL(path.join(path.dirname(entry), "index.mjs")));
    assert.ok(JSON.parse(esm.analyze(score, "mnx", "{}")).findings.length);
    const scriptsDir = fs.mkdtempSync(path.join(path.resolve(installDir), "esm-smoke-"));
    try {
      const nodeTest = path.join(scriptsDir, "node.mjs");
      fs.writeFileSync(nodeTest, `
import { analyze, describeRules } from "@viritura/scorelint-wasm";
import { readFileSync } from "node:fs";
if (!JSON.parse(analyze(readFileSync(0, "utf8"), "mnx", "{}")).findings.length) process.exit(1);
if (JSON.parse(describeRules("{}")).kind !== "scorelint-rules") process.exit(2);
`);
      const node = spawnSync(process.execPath, [nodeTest], { encoding: "utf8", input: score });
      assert.equal(node.status, 0, node.stderr);
      const browserTest = path.join(scriptsDir, "browser.mjs");
      fs.writeFileSync(browserTest, `
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { initSync, analyze, proposeFixes, describeRules } from "@viritura/scorelint-wasm";
const require = createRequire(import.meta.url);
initSync({ module: readFileSync(require.resolve("@viritura/scorelint-wasm/scorelint_wasm_bg.wasm")) });
if (!JSON.parse(analyze(readFileSync(0, "utf8"), "mnx", "{}")).findings.length) process.exit(1);
if (typeof proposeFixes !== "function") process.exit(2);
const proposals = JSON.parse(proposeFixes(readFileSync(process.argv[2], "utf8"), "mnx",
  JSON.stringify({ rules: { "rhythm/strong-boundary": "info", "rhythm/beam-boundary": "info" } })));
if (proposals.kind !== "scorelint-fix-proposals" || proposals.proposals.length !== 5) process.exit(3);
if (JSON.parse(describeRules("{}")).kind !== "scorelint-rules") process.exit(4);
`);
      const browser = spawnSync(process.execPath,
        ["--conditions=browser", browserTest, path.join(root, "fixtures", "rhythm-fixes.mnx")],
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
