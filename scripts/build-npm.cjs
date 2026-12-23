"use strict";

const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");

const root = path.resolve(__dirname, "..");
const platforms = {
  "x86_64-pc-windows-msvc": ["win32", "x64"],
  "aarch64-pc-windows-msvc": ["win32", "arm64"],
  "x86_64-apple-darwin": ["darwin", "x64"],
  "aarch64-apple-darwin": ["darwin", "arm64"],
  "x86_64-unknown-linux-gnu": ["linux", "x64"],
  "aarch64-unknown-linux-gnu": ["linux", "arm64"],
};

const [kind, destination, triple] = process.argv.slice(2);
if (!["cli", "wasm", "platform"].includes(kind) || !destination ||
    (kind === "platform" && !Object.hasOwn(platforms, triple))) {
  throw new Error("Usage: node scripts/build-npm.cjs <cli|wasm|platform> <new-directory> [rust-target]");
}
const output = path.resolve(destination);
if (fs.existsSync(output)) throw new Error(`Destination already exists: ${output}`);

const metadata = JSON.parse(execFileSync("cargo", ["metadata", "--locked", "--no-deps", "--format-version", "1"], {
  cwd: root,
  encoding: "utf8",
}));
const cliPackage = metadata.packages.find((pkg) => pkg.name === "scorelint-cli");
const wasmPackage = metadata.packages.find((pkg) => pkg.name === "scorelint-wasm");
if (!cliPackage || !wasmPackage) throw new Error("Cargo workspace is missing the CLI or WASM package.");
const version = cliPackage.version;
const wasmVersion = wasmPackage.version;
const cli = JSON.parse(fs.readFileSync(path.join(root, "npm", "scorelint", "package.json"), "utf8"));
const wasm = JSON.parse(fs.readFileSync(path.join(root, "npm", "scorelint-wasm", "package.json"), "utf8"));
const names = Object.values(platforms).map(([os, cpu]) => `@viritura/scorelint-${os}-${cpu}`);
if (version !== wasmVersion || version !== cli.version || version !== wasm.version ||
    names.length !== Object.keys(cli.optionalDependencies).length ||
    names.some((name) => cli.optionalDependencies[name] !== version)) {
  throw new Error("Cargo and npm package versions or platform dependencies do not match.");
}

fs.mkdirSync(output, { recursive: true });
fs.copyFileSync(path.join(root, "LICENSE"), path.join(output, "LICENSE"));
fs.copyFileSync(path.join(root, "THIRD_PARTY_NOTICES.txt"), path.join(output, "THIRD_PARTY_NOTICES.txt"));
if (kind === "platform") {
  const [os, cpu] = platforms[triple];
  const binary = os === "win32" ? "scorelint.exe" : "scorelint";
  fs.copyFileSync(path.join(metadata.target_directory, triple, "release", binary), path.join(output, binary));
  fs.chmodSync(path.join(output, binary), 0o755);
  const manifest = {
    name: `@viritura/scorelint-${os}-${cpu}`,
    version,
    description: `Scorelint binary for ${os} ${cpu}`,
    license: "MIT",
    repository: cli.repository,
    os: [os],
    cpu: [cpu],
    files: [binary, "LICENSE", "THIRD_PARTY_NOTICES.txt"],
    publishConfig: { access: "public" },
  };
  fs.writeFileSync(path.join(output, "package.json"), `${JSON.stringify(manifest, null, 2)}\n`);
} else {
  const source = path.join(root, "npm", kind === "cli" ? "scorelint" : "scorelint-wasm");
  fs.cpSync(source, output, { recursive: true });
  if (kind === "wasm") {
    const lock = fs.readFileSync(path.join(root, "Cargo.lock"), "utf8");
    const bindgenVersion = /name = "wasm-bindgen"\s+version = "([^"]+)"/.exec(lock)?.[1];
    const installed = execFileSync("wasm-bindgen", ["--version"], { encoding: "utf8" }).trim();
    if (!bindgenVersion || installed !== `wasm-bindgen ${bindgenVersion}`) {
      throw new Error(`Expected wasm-bindgen ${bindgenVersion}, found ${installed}.`);
    }
    const input = path.join(metadata.target_directory, "wasm32-unknown-unknown", "release", "scorelint_wasm.wasm");
    for (const target of ["nodejs", "web"]) {
      execFileSync("wasm-bindgen", [
        input, "--target", target, "--out-dir", path.join(output, target === "nodejs" ? "node" : "web"),
      ], { stdio: "inherit" });
    }
    fs.writeFileSync(path.join(output, "web", "package.json"), '{"type":"module"}\n');
    fs.writeFileSync(path.join(output, "node", "index.mjs"),
      'import bindings from "./scorelint_wasm.js";\nexport const { analyze, analyzeMscz, analyzeMxl, describeRules } = bindings;\n');
  }
}
