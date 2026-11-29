"use strict";

const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");

const root = path.resolve(__dirname, "..");
const output = path.join(root, "THIRD_PARTY_NOTICES.txt");
const mode = process.argv[2];
if (!["check", "update"].includes(mode)) {
  throw new Error("Usage: node scripts/third-party-notices.cjs <check|update>");
}
const temp = fs.mkdtempSync(path.join(os.tmpdir(), "scorelint-notices-"));
let report;
try {
  const generated = path.join(temp, "notices.txt");
  execFileSync("cargo", [
    "about", "generate", "about.hbs", "--workspace", "--locked", "--offline", "--fail",
    "--output-file", generated,
  ], { cwd: root, stdio: "inherit" });
  report = fs.readFileSync(generated, "utf8").replace(/\r\n/g, "\n").replace(/\n+$/, "\n");
} finally {
  fs.rmSync(temp, { recursive: true, force: true });
}

const metadata = JSON.parse(execFileSync("cargo", [
  "metadata", "--locked", "--no-deps", "--format-version", "1",
], { cwd: root, encoding: "utf8" }));
const ownCrates = new Set(metadata.packages.filter((crate) => crate.source === null)
  .map((crate) => `${crate.name} ${crate.version}`));
for (const section of report.split("\n========================================================================\n")) {
  if (!section.includes("Copyright (c) <year> <copyright holders>")) continue;
  const crates = section.split("Used by:\n")[1]?.split("\n\n")[0]?.trim().split("\n") ?? [];
  if (crates.length === 0 || crates.some((crate) => {
    const name = crate.trim();
    return !ownCrates.has(name) &&
      name !== "windows-link 0.2.1" && name !== "windows-sys 0.61.2";
  })) {
    throw new Error(`A dependency needs an explicit copyright notice:\n${crates.join("\n")}`);
  }
}

if (mode === "update") {
  fs.writeFileSync(output, report);
} else if (fs.readFileSync(output, "utf8").replace(/\r\n/g, "\n") !== report) {
  throw new Error("Third-party notices are stale. Run node scripts/third-party-notices.cjs update.");
}
