// The pages' scripts are bundled files, not text in a template (#1809).
//
// - Each page loads one script, its bundle, under the page's CSP nonce, and
//   the CSP lets no other script run: no 'unsafe-inline' and no
//   'unsafe-eval' for scripts.
// - The page's data is a JSON block, which does not run, with `<` escaped so
//   a file's text cannot close it.
// - A bundle is browser code: nothing in it asks for Node or the vscode
//   module.
// - A page may load files from the bundles' folder only
//   (`localResourceRoots`).
// - A page acts only on messages from its own origin, the webview host's.

import * as assert from "assert";
import * as fs from "fs";
import * as os from "os";
import * as path from "path";
import * as vscode from "vscode";

import { PAGE_SCRIPT_ROOT } from "../../html";
import { loadNative } from "../../native";
import { renderHtml } from "../../provider";
import { type PanelField, renderImagePanelHtml } from "../../render-panel";
import { fakeWebview, pageBundle, pageData } from "./fake-webview";
import { extensionPath, isType, openEditor, openReal, provider } from "./real-panel";

/** A render panel's page and a file page's, as the provider writes them. */
function pages(): Array<[string, string]> {
  const native = loadNative();
  assert.ok(native, "native binding required");
  const panel = renderImagePanelHtml(
    fakeWebview(),
    { grid: { label: "latlon" }, reprojectable: true, units: "K</script><b>" } as unknown as PanelField,
    "summary",
    native.colormaps(),
    native.combineOps(),
  );
  const editor = renderHtml(fakeWebview(), "grib2", "x.grib2", [], undefined, undefined, false);
  return [["render panel", panel], ["file page", editor]];
}

/** The page's Content-Security-Policy, by directive. */
function csp(html: string): Map<string, string> {
  const meta = /<meta http-equiv="Content-Security-Policy" content="([^"]*)"/.exec(html);
  assert.ok(meta, "the page sets a CSP");
  return new Map(
    meta[1].split(";").map((d) => d.trim()).filter(Boolean).map((d) => {
      const at = d.indexOf(" ");
      return [d.slice(0, at), d.slice(at + 1)] as [string, string];
    }),
  );
}

suite("The pages' scripts are bundles (#1809)", () => {
  test("each page runs one script, its bundle, under its nonce, and the CSP allows no other", () => {
    for (const [label, html] of pages()) {
      const policy = csp(html);
      assert.strictEqual(policy.get("default-src"), "'none'", `${label}: nothing loads by default`);
      const script = policy.get("script-src");
      assert.ok(script && /^'nonce-[A-Za-z0-9+/=]+'$/.test(script), `${label}: scripts run by nonce only, got ${script}`);
      for (const [directive, value] of policy) {
        assert.ok(!value.includes("'unsafe-eval'"), `${label}: no 'unsafe-eval' in ${directive}`);
      }
      assert.ok(!script.includes("'unsafe-inline'"), `${label}: no 'unsafe-inline' for scripts`);

      const nonce = script.slice("'nonce-".length, -1);
      // Any case, and a closing tag with anything before its `>`, as a
      // browser reads them: a tag the pattern missed would be a script it
      // never checked.
      const tags = [...html.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script\b[^>]*>/gi)];
      assert.strictEqual(tags.length, (html.match(/<script\b/gi) ?? []).length, `${label}: every script tag is read`);
      const runs = tags.filter((t) => !/\stype="application\/json"/i.test(t[1]));
      assert.strictEqual(runs.length, 1, `${label}: one script runs`);
      assert.ok(runs[0][1].startsWith(` nonce="${nonce}" src="`), `${label}: under the nonce`);
      const src = /^ nonce="[^"]*" src="([^"]*)"$/.exec(runs[0][1]);
      assert.ok(src, `${label}: a script file`);
      const bundle = vscode.Uri.parse(src[1]).fsPath;
      assert.strictEqual(path.dirname(bundle), PAGE_SCRIPT_ROOT, `${label}: from the bundles' folder`);
      assert.ok(fs.existsSync(bundle), `${label}: which holds it`);
      assert.strictEqual(runs[0][2], "", `${label}: with nothing inline`);
      const data = tags.filter((t) => /\stype="application\/json"/.test(t[1]));
      assert.strictEqual(data.length, 1, `${label}: and one data block`);
      assert.ok(!/\snonce=/.test(data[0][1]), `${label}: which has no nonce to run under`);
      assert.ok(!data[0][2].includes("<"), `${label}: whose text has no '<' to close it`);
    }
  });

  test("a file's text reaches the page's data whole", () => {
    const [, panel] = pages()[0];
    assert.strictEqual(pageData(panel).units, "K</script><b>", "the units come back as written");
  });

  test("a bundle is browser code that asks for neither Node nor the vscode module", () => {
    for (const [label, html] of pages()) {
      const bundle = pageBundle(html);
      assert.ok(bundle.length > 0, `${label}: the bundle was built`);
      assert.ok(!/\brequire\s*\(/.test(bundle), `${label}: no require`);
      assert.ok(!/["']vscode["']/.test(bundle), `${label}: no vscode module`);
      assert.doesNotThrow(() => new Function(bundle), `${label}: the bundle parses`);
    }
  });

  test("the file page and its render panel may load the bundles' folder and nothing else", async () => {
    const p = await provider();
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-1809-"));
    const file = path.join(dir, "one.grib2");
    fs.copyFileSync(path.join(extensionPath(), "src", "test", "fixtures", "regular_latlon_surface.grib2"), file);
    const roots = (opts: vscode.WebviewOptions | undefined) => (opts?.localResourceRoots ?? []).map((u) => u.fsPath);
    const editor = await openEditor(p, file);
    const asked: vscode.WebviewOptions[] = [];
    const create = vscode.window.createWebviewPanel;
    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    (vscode.window as any).createWebviewPanel = (...args: Parameters<typeof create>) => {
      asked.push(args[3] as vscode.WebviewOptions);
      return create.apply(vscode.window, args);
    };
    try {
      assert.deepStrictEqual(roots(editor.options()), [PAGE_SCRIPT_ROOT], "the file page");
      const panel = await openReal(p, () => editor.send({ type: "decodeGrid", messageIndex: 0 }));
      try {
        // The bundle loaded and ran: the page asked for its render and drew it.
        await panel.waitSent(isType("gridReady"), 0, "the first render");
        assert.strictEqual(asked.length, 1, "one panel");
        assert.deepStrictEqual(roots(asked[0]), [PAGE_SCRIPT_ROOT], "the render panel");
      } finally {
        panel.dispose();
      }
    } finally {
      (vscode.window as unknown as { createWebviewPanel: typeof create }).createWebviewPanel = create;
      editor.close();
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });

  test("a render panel ignores a message from another origin", async () => {
    const p = await provider();
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), "fieldglass-1809-"));
    const file = path.join(dir, "one.grib2");
    fs.copyFileSync(path.join(extensionPath(), "src", "test", "fixtures", "regular_latlon_surface.grib2"), file);
    const editor = await openEditor(p, file);
    try {
      const panel = await openReal(p, () => editor.send({ type: "decodeGrid", messageIndex: 0 }));
      try {
        await panel.waitSent(isType("gridReady"), 0, "the first render");
        const canceled = { type: "exportPngDone", outcome: { status: "canceled" } };
        await panel.deliverFrom("https://example.invalid", canceled);
        assert.strictEqual((await panel.drive([])).exportStatus, "", "another origin's message is ignored");
        // The same message from the page's own origin is acted on, so the
        // check above is the origin's doing.
        await panel.deliverFrom(null, canceled);
        assert.strictEqual((await panel.drive([])).exportStatus, "PNG export canceled.");
      } finally {
        panel.dispose();
      }
    } finally {
      editor.close();
      fs.rmSync(dir, { recursive: true, force: true });
    }
  });
});
