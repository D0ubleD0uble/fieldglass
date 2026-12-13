#!/usr/bin/env node
// Bundle the pages' scripts (#1809): each page's `src/webview/<page>/main.ts`
// and what it imports, into one browser script, `out/webview/<page>.js`, which
// the page loads under its CSP nonce.
//
//   node scripts/bundle.cjs           bundle once (`npm run bundle`)
//   node scripts/bundle.cjs --watch   bundle again on every change (`npm run watch`)

const path = require("path");
const esbuild = require("esbuild");

const root = path.resolve(__dirname, "..");

/** One entry per page: the bundle's name, and its script's source. */
const options = {
  entryPoints: {
    "render-panel": path.join(root, "src", "webview", "render-panel", "main.ts"),
    editor: path.join(root, "src", "webview", "editor", "main.ts"),
  },
  bundle: true,
  format: "iife",
  platform: "browser",
  target: "es2020",
  outdir: path.join(root, "out", "webview"),
  logLevel: "warning",
};

async function main() {
  if (process.argv.includes("--watch")) {
    const context = await esbuild.context({ ...options, logLevel: "info" });
    await context.watch();
    return;
  }
  await esbuild.build(options);
}

main().catch(() => {
  // esbuild has already printed what failed.
  process.exit(1);
});
