#!/usr/bin/env node
// Bundle the pages' scripts (#1809): each page's `src/webview/<page>/main.ts`
// and what it imports, into one browser script, `out/webview/<page>.js`, which
// the page loads under its CSP nonce. It also copies the codicon font beside
// them (#1056).
//
//   node scripts/bundle.cjs           bundle once (`npm run bundle`)
//   node scripts/bundle.cjs --watch   bundle again on every change (`npm run watch`)

const fs = require("fs");
const path = require("path");
const esbuild = require("esbuild");

const root = path.resolve(__dirname, "..");

/** VS Code's icon font (#1056): its stylesheet and the font it loads, copied
 *  beside the pages' scripts, the one folder a page may load from
 *  (`localResourceRoots`). `node_modules` is not packaged, so this copy is
 *  what the .vsix ships. */
function copyCodicons() {
  const from = path.dirname(require.resolve("@vscode/codicons/dist/codicon.css"));
  const to = path.join(root, "out", "webview", "codicons");
  fs.mkdirSync(to, { recursive: true });
  for (const file of ["codicon.css", "codicon.ttf"]) {
    fs.copyFileSync(path.join(from, file), path.join(to, file));
  }
}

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
  copyCodicons();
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
