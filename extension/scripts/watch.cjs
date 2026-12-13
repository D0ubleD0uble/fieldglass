#!/usr/bin/env node
// `npm run watch`: recompile as you edit. tsc watches the extension, and
// esbuild watches the pages' scripts and bundles them again (#1809), side by
// side. Stopping this stops both.

const path = require("path");
const { spawn } = require("child_process");

const root = path.resolve(__dirname, "..");
const tsc = path.join(root, "node_modules", "typescript", "bin", "tsc");

const children = [
  spawn(process.execPath, [tsc, "-watch", "-p", root], { cwd: root, stdio: "inherit" }),
  spawn(process.execPath, [path.join(__dirname, "bundle.cjs"), "--watch"], { cwd: root, stdio: "inherit" }),
];

function stop(code) {
  for (const child of children) if (child.exitCode === null) child.kill();
  process.exit(code);
}

for (const child of children) child.on("exit", (code) => stop(code ?? 1));
process.on("SIGINT", () => stop(0));
process.on("SIGTERM", () => stop(0));
