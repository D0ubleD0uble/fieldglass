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

import { type AttributeStrings, inventoryHtml, MAX_LIST_SHOWN, stringListHtml, visibleTextHtml } from "../../inventory";
import { type DatasetMeta, loadNative } from "../../native";
import { renderHtml } from "../../provider";
import { fakeWebview } from "./fake-webview";
import { extensionPath, openEditor, provider } from "./real-panel";

const fixture = (name: string) => path.join(
  extensionPath(), "..", "crates", "fieldglass-netcdf", "tests", "fixtures", name,
);
const NETCDF4 = fixture("netcdf4_string_attributes.nc");
const H5PY = fixture("h5py_string_attributes.h5");
const MANY = fixture("h5py_many_empty_strings.h5");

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

/** The text of each opened long value (`.long-value-full`) on the page
 *  {@link shownLists} read last, as rendered: a newline in it is a line
 *  break only where the view keeps it as one. */
let shownFulls: string[] = [];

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
        shownFulls = m.fulls;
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
        const holder = list.closest('td, dd, .inv-static');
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
          .filter((l) => l.getClientRects().length > 0 && !l.closest('details[open] .long-value-preview'))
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
        const fulls = Array.from(document.querySelectorAll('.long-value-full'))
          .filter((f) => f.getClientRects().length > 0)
          .map((f) => f.innerText);
        api.postMessage({ type: 'test:lists', lists, fulls });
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

  test("a list of 100,000 empty strings shows a bounded number, labeled, and counts the rest", async () => {
    const native = loadNative();
    assert.ok(native, "native binding required");
    const meta = native.open(fs.readFileSync(MANY)).metadata();
    const empties = meta.globalAttributes.find((a) => a.name === "empties");
    assert.ok(empties, "the fixture has empties");
    assert.strictEqual(empties.elementCount, 100_000);
    assert.strictEqual(empties.elements.length, MAX_LIST_SHOWN, "the addon sends only what the page shows");
    const page = renderHtml(fakeWebview(), "netcdf", MANY, undefined, meta, undefined, false);
    assert.ok(page.length < 250_000, `the page stays small: ${page.length}`);
    assert.ok(page.includes(`… (${100_000 - MAX_LIST_SHOWN} more)`), "the rest is counted");
    const lists = await shownLists(page);
    const shown = listOf(lists, "empties");
    assert.strictEqual(shown.items.length, MAX_LIST_SHOWN);
    assert.ok(shown.items.every((t) => t === "empty"), "each is labeled");
    assert.deepStrictEqual([...new Set(shown.marks)], ["empty string"]);
    assert.deepStrictEqual(listOf(lists, "pair").items, ["a", "b"]);
  });

  test("a list's strings are escaped, and every invisible character is a named mark", () => {
    const html = stringListHtml(all(["<script>alert(1)</script>", "a&b", "\u0000\u0001\r\u001b\u007f", ""]));
    assert.ok(!html.includes("<script>"), html);
    assert.ok(html.includes("&lt;script&gt;alert(1)&lt;/script&gt;"), html);
    assert.ok(html.includes("a&amp;b"), html);
    assert.strictEqual(
      marksOf(html).join(" | "),
      "control character U+0000 | control character U+0001 | carriage return | escape | delete | empty string",
    );
    assert.ok(["␀", "␁", "␍", "␛", "␡"].every((m) => html.includes(m)), html);
    assert.strictEqual(visibleTextHtml("plain, \"text\" température"), "plain, &quot;text&quot; température");
    // Past ASCII: a C1 control, the line and paragraph separators, the
    // bidirectional embeddings, overrides and isolates, the zero width space
    // and the byte order mark.
    const unseen = String.fromCodePoint(
      0x0080, 0x0085, 0x009f, 0x2028, 0x2029, 0x202a, 0x202b, 0x202c, 0x202d, 0x202e, 0x2066, 0x2067, 0x2068, 0x2069,
      0x200b, 0xfeff,
    );
    assert.deepStrictEqual(marksOf(visibleTextHtml(unseen)), [
      "control character U+0080", "next line", "control character U+009F", "line separator",
      "paragraph separator", "left-to-right embedding", "right-to-left embedding",
      "pop directional formatting", "left-to-right override", "right-to-left override",
      "left-to-right isolate", "right-to-left isolate", "first strong isolate",
      "pop directional isolate", "zero width space", "zero width no-break space",
    ]);
    // None of the characters is left in the page to act on the text.
    const drawn = visibleTextHtml(unseen);
    assert.ok(![...unseen].some((c) => drawn.includes(c)), drawn);
  });

  test("text that needs a joiner or a direction mark shows as written, and an override is still marked", () => {
    // A family emoji joined by ZWJ, Persian "reports" with a ZWNJ, Hebrew
    // "shalom" ending in an RLM, and Arabic digits around an ALM and an LRM.
    const family = String.fromCodePoint(0x1f468, 0x200d, 0x1f469, 0x200d, 0x1f467);
    const persian = String.fromCodePoint(0x06af, 0x0632, 0x0627, 0x0631, 0x0634, 0x200c, 0x0647, 0x0627);
    const hebrew = String.fromCodePoint(0x05e9, 0x05dc, 0x05d5, 0x05dd, 0x200f);
    const arabic = String.fromCodePoint(0x061c, 0x0661, 0x200e, 0x0032);
    for (const text of [family, persian, hebrew, arabic]) {
      assert.strictEqual(visibleTextHtml(text), text, "as written");
      assert.ok(stringListHtml(all([text, "x"])).includes(`role="listitem">${text}</span>`), "in a list too");
    }
    const override = `a${String.fromCodePoint(0x202e)}b`;
    assert.deepStrictEqual(marksOf(visibleTextHtml(override)), ["right-to-left override"]);
    assert.ok(!visibleTextHtml(override).includes(String.fromCodePoint(0x202e)));
  });

  test("a history of several lines opens to one line each, a list's string to one line", async () => {
    const entries = [
      "Mon Jan  1 00:00:00 2024: ncks -O -d time,0,10 a.nc b.nc",
      "Tue Jan  2 00:00:00 2024: ncatted -a units,temperature,o,c,K b.nc",
      "Wed Jan  3 00:00:00 2024: ncrename -v temp,temperature b.nc c.nc",
    ];
    const meta = {
      backing: "hdf5", backingLabel: "NetCDF-4 / HDF5", fullyParsed: true, note: null,
      dimensions: [], variables: [], hdf5SuperblockVersion: null, unsupportedVariables: [],
      globalAttributesNotRead: null,
      globalAttributes: [
        { name: "history", ncType: "string", value: entries.join("\n"), elements: [], elementCount: 0 },
        { name: "pair", ncType: "string", value: '"a\\nb", "c"', elements: ["a\nb", "c"], elementCount: 2 },
      ],
    };
    const page = renderHtml(fakeWebview(), "netcdf", H5PY, undefined, meta as unknown as DatasetMeta, undefined, false);
    const lists = await shownLists(page);
    const history = shownFulls.find((f) => f.includes("ncks"));
    assert.ok(history, `the opened history: ${JSON.stringify(shownFulls)}`);
    assert.deepStrictEqual(history.split("\n"), [`${entries[0]}⏎`, `${entries[1]}⏎`, entries[2]]);
    // A list's string keeps its newline as a mark, on one line.
    assert.deepStrictEqual(listOf(lists, "pair").items, ["a⏎b", "c"]);
    separateBoxes(listOf(lists, "pair"));
    // The editor's list opens it the same way, in its pre-wrap view.
    const inventory = inventoryHtml({
      label: "x",
      note: null,
      sections: [{
        id: "attributes",
        title: "Attributes",
        rows: [{ target: null, name: "history", meta: entries.join("\n"), strings: { elements: [], count: 0 }, reason: null, details: [] }],
      }],
    }, null);
    const full = /<div class="long-value-full">([\s\S]*?)<\/div>/.exec(inventory)?.[1] ?? "";
    assert.strictEqual(full.split("\n").length, 3, full);
  });

  test("one string's tab or newline is marked as a list's are", () => {
    const meta = {
      backing: "hdf5", backingLabel: "NetCDF-4 / HDF5", fullyParsed: true, note: null,
      dimensions: [], variables: [], hdf5SuperblockVersion: null, unsupportedVariables: [],
      globalAttributesNotRead: null,
      globalAttributes: [{ name: "note", ncType: "string", value: "a\tb\nc", elements: [], elementCount: 0 }],
    };
    const page = renderHtml(fakeWebview(), "netcdf", H5PY, undefined, meta as unknown as DatasetMeta, undefined, false);
    assert.deepStrictEqual(marksOf(page), ["tab", "newline"]);
    const inventory = inventoryHtml({
      label: "x",
      note: null,
      sections: [{
        id: "attributes",
        title: "Attributes",
        rows: [{ target: null, name: "note", meta: "a\tb", strings: { elements: [], count: 0 }, reason: null, details: [] }],
      }],
    }, null);
    assert.deepStrictEqual(marksOf(inventory), ["tab"]);
  });

  test("a long list opens to what fits, and says how much there is", () => {
    // Short: every string, no disclosure.
    assert.ok(!stringListHtml(all(["a", "b"])).includes("<details"));
    // Past the preview: the first strings, then the count of the rest.
    const many = Array.from({ length: 50 }, (_, i) => `flag_${i}`);
    const html = stringListHtml(all(many), true);
    assert.ok(html.startsWith('<details class="long-value"><summary><span class="long-value-less">Show less</span>'), html);
    const preview = /<span class="long-value-preview">([\s\S]*?)<\/summary>/.exec(html)?.[1] ?? "";
    const previewed = [...preview.matchAll(/role="listitem">/g)].length;
    assert.ok(previewed > 1 && previewed < 50, `${previewed} previewed`);
    assert.ok(preview.includes(`+${50 - previewed} more`), preview);
    assert.strictEqual(itemsOpened(html), 50, "opened, every string");
    assert.ok(!html.includes("in all"), "nothing cut");
    // Past the whole-value limit: cut, and the rest counted with the size.
    const huge = Array.from({ length: 2000 }, () => "x".repeat(20));
    const cut = stringListHtml(all(huge));
    const items = itemsOpened(cut);
    assert.ok(items < 2000, `${items} of 2000`);
    assert.ok(cut.includes(`… (${2000 - items} more, 39.1 KiB in all)`), cut.slice(-200));
    // A million empty strings cost their boxes: a bounded page.
    const empties = stringListHtml(all(Array.from({ length: 1_000_000 }, () => "")));
    assert.strictEqual(itemsOpened(empties), MAX_LIST_SHOWN);
    assert.ok(empties.length < 150_000, `${empties.length} characters`);
    assert.ok(empties.includes(`… (${1_000_000 - MAX_LIST_SHOWN} more, 0 bytes in all)`), empties.slice(-120));
    // Sent in part, as the addon sends a long list: counted, with no size.
    const part = stringListHtml({ elements: Array.from({ length: 512 }, () => "y"), count: 9_000 });
    assert.ok(part.endsWith(`… (${9_000 - MAX_LIST_SHOWN} more)</span></div></details>`), part.slice(-120));
    // Short, but not every string sent: still counted.
    assert.ok(stringListHtml({ elements: ["a", "b"], count: 5 }).includes("+3 more"));
  });
});

/** Every string of a list, as sent whole. */
function all(elements: string[]): AttributeStrings {
  return { elements, count: elements.length };
}

/** The name of every mark in `html`, in order. */
function marksOf(html: string): string[] {
  return [...html.matchAll(/class="str-ctl[^"]*" role="img" aria-label="([^"]+)"/g)].map((m) => m[1]);
}

/** How many strings `html` shows opened. */
function itemsOpened(html: string): number {
  const full = /<div class="long-value-full">([\s\S]*)<\/div><\/details>$/.exec(html)?.[1] ?? "";
  return [...full.matchAll(/role="listitem">/g)].length;
}
