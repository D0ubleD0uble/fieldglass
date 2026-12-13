import * as fs from "fs";
import * as path from "path";
import type * as vscode from "vscode";

/** A stand-in webview's `asWebviewUri`: the file's own URI. A page names its
 *  bundled script through it (`pageScriptTags`, #1809), and a test that only
 *  reads the page's markup never loads the script. */
export function asWebviewUri(uri: vscode.Uri): vscode.Uri {
  return uri;
}

/** A stand-in webview for writing a page's markup: no CSP source, and the
 *  script's file URI as its own. */
export function fakeWebview(): vscode.Webview {
  return { cspSource: "", asWebviewUri } as unknown as vscode.Webview;
}

/** A page's markup followed by the text of the script it loads (#1809): the
 *  bundle the page runs, then its TypeScript source, for a test that pins
 *  what the script calls or how it is wired. The page names the script by
 *  its bundle, `out/webview/<name>.js`, whose source is
 *  `src/webview/<name>/main.ts`. */
export function withPageScript(html: string): string {
  const source = fs.readFileSync(path.join(OUT, "..", "src", "webview", pageScriptName(html), "main.ts"), "utf8");
  return `${html}\n${pageBundle(html)}\n${source}`;
}

/** The compiled extension, `out/`. */
const OUT = path.join(__dirname, "..", "..");

/** The name of the bundled script a page loads, `out/webview/<name>.js`. */
function pageScriptName(html: string): string {
  const name = /webview\/([a-z-]+)\.js"/.exec(html)?.[1];
  if (!name) throw new Error("the page loads no bundled script");
  return name;
}

/** The bundled script a page loads, as the page runs it (#1809). */
export function pageBundle(html: string): string {
  return fs.readFileSync(path.join(OUT, "webview", `${pageScriptName(html)}.js`), "utf8");
}

/** The data a page's script reads (#1809): the JSON block the provider wrote
 *  into the page. */
export function pageData(html: string): Record<string, unknown> {
  const block = /<script type="application\/json" id="fieldglass-page-data">([\s\S]*?)<\/script>/.exec(html);
  if (!block) throw new Error("the page has no data block");
  return JSON.parse(block[1]) as Record<string, unknown>;
}
