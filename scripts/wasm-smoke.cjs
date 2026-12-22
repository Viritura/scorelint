const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

const root = path.join(__dirname, "..");
const wasm = require(path.join(root, "target", "wasm-node", "scorelint_wasm.js"));
const score = fs.readFileSync(path.join(root, "fixtures", "orchestral-demo.mnx"), "utf8");
const xml = fs.readFileSync(path.join(root, "fixtures", "orchestral-demo.musicxml"), "utf8");
const mscx = fs.readFileSync(path.join(root, "fixtures", "orchestral-demo.mscx"), "utf8");
const config = JSON.stringify({ plugins: { "example/check": { command: "untrusted" } } });
const mnxReport = JSON.parse(wasm.analyze(score, "mnx", config));
const xmlReport = JSON.parse(wasm.analyze(xml, "musicxml", "{}"));
const museReport = JSON.parse(wasm.analyze(mscx, "musescore", "{}"));
assert.equal(mnxReport.findings.length, 14);
assert.equal(mnxReport.schemaVersion, 2);
for (const finding of mnxReport.findings) {
  const template = mnxReport.ruleMessages[finding.ruleId][finding.messageId];
  const rendered = template.replace(/\{\{\s*(\w+)\s*\}\}/g, (_, name) => finding.data?.[name] ?? "");
  assert.equal(rendered, finding.message);
}
assert.deepEqual(
  mnxReport.findings.map((item) => item.message),
  xmlReport.findings.map((item) => item.message)
);
assert.deepEqual(
  museReport.findings.map((item) => item.message),
  xmlReport.findings.map((item) => item.message)
);
assert.throws(() => wasm.analyzeMscz(new Uint8Array([1, 2, 3]), "x.mscz", "{}"), /ZIP/);
assert.equal(
  mnxReport.coverage.find((item) => item.ruleId === "example/check").status,
  "notChecked"
);
assert.throws(() => wasm.analyze(score, "invalid", "{}"), /unsupported score format/);
console.log("WASM smoke test passed for MNX, MusicXML, MuseScore, coverage and errors.");
