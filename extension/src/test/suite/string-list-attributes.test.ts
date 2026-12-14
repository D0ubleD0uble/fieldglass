// A list of strings is shown one element at a time (#1733).
//
// A NetCDF-4 attribute holding several strings showed as one line in the CDL
// `ncdump` prints: `"good", "suspect, flagged", "quoted \"bad\""`, or
// `"line1\nline2", "tab\there"`. It was unambiguous but read as noise to
// anyone who doesn't know ncdump. The metadata page and the editor's list
// now show each element in a box of its own, with no quotes or escapes, and
// a newline or a tab drawn as a mark: `line1⏎line2`, `tab→here`. The
// one-line form stays in the value, the cell's title.
//
// Read in a real webview, through the built addon, on the committed
// fixtures written by netCDF4-python (`netcdf4_string_attributes.nc`) and
// by h5py (`h5py_string_attributes.h5`).

import * as assert from "assert";
import * as fs from "fs";
import * as path from "path";
import * as vscode from "vscode";

import { stringListHtml, visibleControlsHtml } from "../../inventory";
import { loadNative } from "../../native";
import { renderHtml } from "../../provider";
import { fakeWebview } from "./fake-webview";
import { extensionPath, openEditor, provider } from "./real-panel";

const fixture = (name: string) => path.join(
  extensionPath(), "..", "crates", "fieldglass-netcdf", "tests", "fixtures", name,
);
const NETCDF4 = fixture("netcdf4_string_attributes.nc");
const H5PY = fixture("h5py_string_attributes.h5");

/** One shown list: the attribute it belongs to, as the row or cell names
 *  it, and each element's text and box. */
interface ShownList {
  /** The row's own text before the list: an attribute's name, or for a
   *  variable's attributes, the `name=` in front of it. */
  label: string;
  items: string[];
  /** Each element's box, `[left, top, width, height]`. */
  boxes: number[][];
  /** What a screen reader is told of each mark in the list. */
  marks: string[];
  /** The cell's title, the value on one line. */
  title: string | null;
}

/** Every `.str-list` on `page`, read in a real webview. */
async function shownLists(page: string): Promise<ShownList[]> {
  const panel = vscode.window.createWebviewPanel("fieldglass.test1733", "lists", vscode.ViewColumn.One, {
    enableScripts: true,
  });
  try {
    let got: ShownList[] | undefined;
    let done: () => void = () => undefined;
    const finished = new Promise<void>((r) => (done = r));
    panel.webview.onDidReceiveMessage((m) => {
      if (m && m.type === "test:lists") {
        got = m.lists;
        done();
      }
    });
    const nonce = /<script nonce="([^"]+)"/.exec(page)?.[1];
    assert.ok(nonce, "the page has a nonce'd script");
    const memo = `<script nonce="${nonce}">(function(){const a=window.acquireVsCodeApi;let api;window.acquireVsCodeApi=()=>api||(api=a());})();</script>`;
    const reader = `<script nonce="${nonce}">
      const api = acquireVsCodeApi();
      // The text in front of a list within its row or cell: the name of the
      // attribute it belongs to.
      const labelOf = (list) => {
        const holder = list.closest('td, dd, .inv-static, div');
        const row = list.closest('tr');
        if (holder && holder.tagName === 'DD') return holder.previousElementSibling.textContent;
        if (holder && holder.classList.contains('inv-static')) return holder.querySelector('.inv-name').textContent;
        if (row && holder && holder.tagName === 'TD' && holder.cellIndex === 2) return row.cells[0].textContent;
        // A variable's attribute: the "name=" just before it.
        let text = '';
        for (let n = list.previousSibling; n; n = n.previousSibling) {
          text = (n.textContent || '') + text;
          if (text.includes(';') || n.nodeType === 1 && n.tagName === 'DIV') break;
        }
        return text.split(';').pop().trim();
      };
      window.addEventListener('message', (ev) => {
        if (!ev.data || ev.data.type !== 'test:read') return;
        for (const d of Array.from(document.querySelectorAll('details'))) d.open = true;
        const lists = Array.from(document.querySelectorAll('.str-list'))
          .filter((l) => l.getClientRects().length > 0)
          .map((l) => ({
            label: labelOf(l),
            items: Array.from(l.querySelectorAll('.str-item')).map((i) => i.textContent),
            boxes: Array.from(l.querySelectorAll('.str-item')).map((i) => {
              const r = i.getBoundingClientRect();
              return [r.left, r.top, r.width, r.height];
            }),
            marks: Array.from(l.querySelectorAll('.str-ctl')).map((c) => c.getAttribute('aria-label')),
            title: (l.closest('td') || {}).title || null,
          }));
        api.postMessage({ type: 'test:lists', lists });
      });
    </script>`;
    panel.webview.html = page.replace("<head>", `<head>${memo}`).replace("</body>", `${reader}</body>`);
    const ask = setInterval(() => void panel.webview.postMessage({ type: "test:read" }), 200);
    const give = setTimeout(() => done(), 15_000);
    await finished;
    clearInterval(ask);
    clearTimeout(give);
    assert.ok(got, "the page reported its lists");
    return got;
  } finally {
    panel.dispose();
  }
}

/** The one list shown for `label`. */
function listOf(lists: ShownList[], label: string): ShownList {
  const found = lists.filter((l) => l.label === label || l.label === `${label}=`);
  assert.strictEqual(found.length, 1, `one list for ${label}: ${JSON.stringify(lists.map((l) => l.label))}`);
  return found[0];
}

/** Each element is a box of its own: no two overlap. On the file page each
 *  is also one line high, as tall as the shortest: a newline in one is a
 *  mark, not a break. The editor's list is narrow, and wraps a long one. */
function separateBoxes(list: ShownList, oneLine = true): void {
  const [a, b] = list.boxes;
  assert.ok(a && b, "two boxes");
  const apart = a[0] + a[2] <= b[0] + 0.5 || b[0] + b[2] <= a[0] + 0.5
    || a[1] + a[3] <= b[1] + 0.5 || b[1] + b[3] <= a[1] + 0.5;
  assert.ok(apart, `the first two elements are apart: ${JSON.stringify(list.boxes)}`);
  if (!oneLine) return;
  const least = Math.min(...list.boxes.map((r) => r[3]));
  for (const r of list.boxes) assert.ok(r[3] < least * 1.5, `each element is one line: ${JSON.stringify(list.boxes)}`);
}

suite("A list of strings is shown one element at a time (#1733)", function () {
  this.timeout(60_000);

  test("the metadata page of an h5py file: a newline and a tab are marks in their element", async () => {
    const native = loadNative();
    assert.ok(native, "native binding required");
    const meta = native.open(fs.readFileSync(H5PY)).metadata();
    const control = meta.globalAttributes.find((a) => a.name === "control_list");
    assert.ok(control, "the fixture has control_list");
    assert.deepStrictEqual(control.elements, ["line1\nline2", "tab\there"]);
    assert.strictEqual(control.value, '"line1\\nline2", "tab\\there"', "the one-line form stays");

    const lists = await shownLists(renderHtml(fakeWebview(), "netcdf", H5PY, undefined, meta, undefined, false));
    const shown = listOf(lists, "control_list");
    assert.deepStrictEqual(shown.items, ["line1⏎line2", "tab→here"]);
    assert.deepStrictEqual(shown.marks, ["newline", "tab"]);
    assert.strictEqual(shown.title, control.value, "the cell's title is the one-line form");
    separateBoxes(shown);
    assert.deepStrictEqual(listOf(lists, "vlen_list").items, ["x", "yz"]);
    assert.deepStrictEqual(listOf(lists, "fixed_list").items, ["ab", "cde"]);
    // One string is its value, as before, not a list of one.
    assert.ok(!lists.some((l) => l.label === "one_element"), "a list of one is its string");
  });

  test("the metadata page of a netCDF4-python file: a comma and quotes are inside their element", async () => {
    const native = loadNative();
    assert.ok(native, "native binding required");
    const meta = native.open(fs.readFileSync(NETCDF4)).metadata();
    const lists = await shownLists(renderHtml(fakeWebview(), "netcdf", NETCDF4, undefined, meta, undefined, false));
    const flags = listOf(lists, "flag_meanings_list");
    assert.deepStrictEqual(flags.items, ["good", "suspect, flagged", 'quoted "bad"']);
    separateBoxes(flags);
    assert.deepStrictEqual(listOf(lists, "keywords").items, ["one", "two"]);
  });

  test("the editor's list beside the map shows them too", async () => {
    const p = await provider();
    const editor = await openEditor(p, NETCDF4);
    try {
      const lists = await shownLists(editor.html());
      // In temperature's Details, and in the file's Attributes.
      const flags = listOf(lists, "flag_meanings_list");
      assert.deepStrictEqual(flags.items, ["good", "suspect, flagged", 'quoted "bad"']);
      separateBoxes(flags, false);
      assert.deepStrictEqual(listOf(lists, "keywords").items, ["one", "two"]);
    } finally {
      editor.close();
    }
  });

  test("a list's elements are escaped, and every control character is a named mark", () => {
    const html = stringListHtml(["<script>alert(1)</script>", "a&b", "\u0000\u0001\r\u001b\u007f"]);
    assert.ok(!html.includes("<script>"), html);
    assert.ok(html.includes("&lt;script&gt;alert(1)&lt;/script&gt;"), html);
    assert.ok(html.includes("a&amp;b"), html);
    assert.strictEqual(
      [...html.matchAll(/class="str-ctl" role="img" aria-label="([^"]+)"/g)].map((m) => m[1]).join(" | "),
      "control character U+0000 | control character U+0001 | carriage return | escape | delete",
    );
    assert.ok(html.includes("␀") && html.includes("␁") && html.includes("␍") && html.includes("␛") && html.includes("␡"), html);
    assert.strictEqual(visibleControlsHtml("plain, \"text\""), "plain, &quot;text&quot;");
    // Text past ASCII is not a control character.
    assert.strictEqual(visibleControlsHtml("température \u0085"), "température \u0085");
  });

  test("a long list opens to what fits, and says how much there is", () => {
    // Short: every element, no disclosure.
    assert.ok(!stringListHtml(["a", "b"]).includes("<details"));
    // Past the preview: the first elements, then the count of the rest.
    const many = Array.from({ length: 50 }, (_, i) => `flag_${i}`);
    const html = stringListHtml(many, true);
    assert.ok(html.startsWith('<details class="long-value"><summary><span class="long-value-less">Show less</span>'), html);
    const preview = /<span class="long-value-preview">([\s\S]*?)<\/summary>/.exec(html)?.[1] ?? "";
    const previewed = [...preview.matchAll(/role="listitem">/g)].length;
    assert.ok(previewed > 1 && previewed < 50, `${previewed} previewed`);
    assert.ok(preview.includes(`+${50 - previewed} more`), preview);
    const full = /<div class="long-value-full">([\s\S]*)<\/div><\/details>$/.exec(html)?.[1] ?? "";
    assert.strictEqual([...full.matchAll(/role="listitem">/g)].length, 50, "opened, every element");
    assert.ok(!full.includes("in all"), "nothing cut");
    // Past the whole-value limit: cut, and the rest counted with the size.
    const huge = Array.from({ length: 2000 }, () => "x".repeat(20));
    const cut = stringListHtml(huge);
    const shownFull = /<div class="long-value-full">([\s\S]*)<\/div><\/details>$/.exec(cut)?.[1] ?? "";
    const items = [...shownFull.matchAll(/role="listitem">/g)].length;
    assert.ok(items < 2000, `${items} of 2000`);
    assert.ok(shownFull.includes(`… (${2000 - items} more, 39.1 KiB in all)`), shownFull.slice(-200));
  });
});
