// Shared HTML utilities for the extension's webview panels. Both the
// main metadata view (`provider.ts::renderHtml`) and the render-panel
// pop-out (`render-panel.ts::renderImagePanelHtml`) need the same
// escaping + CSP-nonce helpers, and load their bundled page scripts the same
// way (`pageScriptTags`, #1809); keep them here so neither has to
// re-implement them.

import { randomBytes } from "crypto";
import * as path from "path";
import * as vscode from "vscode";

import { PAGE_DATA_ID } from "./webview/page-data";

export function escapeHtml(s: string): string {
  return s
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

/** CSPRNG-derived nonce string suitable for the CSP `script-src
 *  'nonce-…'` directive — the boundary that lets only the page's own
 *  script, its bundle (#1809), run inside a `default-src 'none'` policy. Hex-encoded so all 128 bits of
 *  entropy survive (stripping non-alphanumerics from base64 would discard
 *  the `+`/`/`/`=` characters and weaken the nonce). */
export function nonce(): string {
  return randomBytes(16).toString("hex");
}

/** The keyboard focus ring of every button and disclosure toggle on the
 *  extension's pages, the file page and the render panel alike (#1717): a
 *  2px line in the theme's focus color, 1px clear of the control so it does
 *  not merge with the button's own border. VS Code's workbench draws 1px, and
 *  in a long table of identical Render buttons that is easy to lose; 2px is
 *  the minimum WCAG 2.4.13 asks for. The ring reaches 3px past the control,
 *  which the file page's scroll padding allows for. */
export const FOCUS_RING_CSS = "outline: 2px solid var(--vscode-focusBorder); outline-offset: 1px;";

/** The folder the pages' scripts are bundled into (`npm run compile`, from
 *  `src/webview/`). It is the only folder a page may load from: the webviews'
 *  `localResourceRoots` (#1809). */
export const PAGE_SCRIPT_ROOT = path.join(__dirname, "webview");

/** The pages' bundled scripts (`npm run bundle`): the render panel's and
 *  the file page's. */
const RENDER_PANEL_SCRIPT = path.join(PAGE_SCRIPT_ROOT, "render-panel.js");
const EDITOR_SCRIPT = path.join(PAGE_SCRIPT_ROOT, "editor.js");

/** The tags that run page script `name` (`out/webview/<name>.js`) with
 *  `data`: the data in a JSON block, read by `readPageData` in
 *  `webview/page-data.ts`, then the script, which loads under the page's CSP
 *  nonce. A file's names and units reach `data`, so `<` is written as its
 *  `\u003c` escape: a `</script>` in one cannot close the block, and the JSON
 *  parses back to the same text. */
export function pageScriptTags(
  webview: vscode.Webview,
  cspNonce: string,
  name: "render-panel" | "editor",
  data: unknown,
): string {
  const src = webview.asWebviewUri(vscode.Uri.file(name === "editor" ? EDITOR_SCRIPT : RENDER_PANEL_SCRIPT));
  const json = JSON.stringify(data).replace(/</g, "\\u003c");
  return `<script type="application/json" id="${PAGE_DATA_ID}">${json}</script>
  <script nonce="${cspNonce}" src="${escapeHtml(src.toString())}"></script>`;
}
