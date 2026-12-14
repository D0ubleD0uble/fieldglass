// The file's contents, as the editor's sidebar lists them (#1055).
//
// The editor of a file Fieldglass can draw is one page: this list on the
// left, and the map of the field picked from it on the right. The list is
// laid out like xarray's HTML view of a dataset (Dimensions, Coordinates,
// Data variables, Attributes), and for GRIB it is the file's messages.
//
// Nothing here reads a file. The provider turns a handle's listing into an
// `Inventory` of plain rows, and this writes the HTML, so every value from
// the file passes through `escapeHtml` in one place.

import { escapeHtml, FOCUS_RING_CSS } from "./html";
import { INVENTORY_HIDE_TITLE } from "./webview/render-panel/shared";

/** The most of one value the page holds, in UTF-16 code units (what
 *  `String.length` counts). Opening a long value shows this much and then a
 *  note of the full size (#1572). NetCDF-4 string attributes can total 16 MiB
 *  a file, and a 9 MiB value in the page made it slow to open and scroll.
 *  16 KiB is far above the 5,600-character `history` of the committed fixture
 *  (#1232) and above any real CF `history` or `comment`, so those still open
 *  whole, and a page full of values this size stays small. */
export const ATTR_FULL_LIMIT = 16_384;

/** `s` cut to at most `limit` UTF-16 code units, never between the two halves
 *  of a surrogate pair. Cut before escaping: a cut after it could land inside
 *  an entity such as `&amp;`. */
export function cutAtCharacter(s: string, limit: number): string {
  if (s.length <= limit) return s;
  let end = limit;
  const last = s.charCodeAt(end - 1);
  if (last >= 0xd800 && last <= 0xdbff) end -= 1; // a high half with its low half cut off
  return s.slice(0, end);
}

/** A byte count as a person reads it: `16.0 KiB`, `9.0 MiB`. */
export function formatByteSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} bytes`;
  // Pick the unit after rounding, so 1,048,575 bytes reads 1.0 MiB, not 1024.0 KiB.
  const kib = (bytes / 1024).toFixed(1);
  if (Number(kib) < 1024) return `${kib} KiB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MiB`;
}

/** What a row draws when it is picked: a GRIB message, or a NetCDF or Zarr
 *  variable, by the index the panel's requests name it with. */
export interface InventoryTarget {
  kind: "message" | "variable";
  index: number;
}

/** One message, variable or attribute in the list. */
export interface InventoryRow {
  /** What picking the row draws, or `null` for one that cannot be drawn,
   *  which says why in `reason` instead of offering a button. */
  target: InventoryTarget | null;
  /** The row's name: a message's number and short name, a variable's name. */
  name: string;
  /** What tells it from its neighbors: the level and time of a message, the
   *  dimensions and type of a variable, an attribute's value. */
  meta: string;
  /** For an attribute holding several strings, each of them (#1733), which
   *  the row shows one at a time in place of `meta`, their one-line form.
   *  Absent or empty for any other row. */
  elements?: readonly string[];
  /** Why the row cannot be drawn, as a sentence fragment; `null` for a row
   *  that can be, and for an attribute, which is not a field. */
  reason: string | null;
  /** For a variable this build cannot read (#1136), the read's refusal in
   *  full, as the reader gave it. Its `reason` is then the short mark,
   *  `can't be read in this build: bz2`, which says by itself why the row
   *  has no Draw button ({@link reasonLine}), and this is the first of its
   *  Details, where a keyboard reaches it (#2057). Absent for none. */
  fullReason?: string | null;
  /** Everything else known of it, shown when its details are opened: every
   *  column of the old message table, a variable's attributes. A third item
   *  is an attribute's strings, shown one at a time as `elements` is. */
  details: ReadonlyArray<readonly [label: string, value: string, elements?: readonly string[]]>;
  /** A note under the details, such as the attributes the reader could not
   *  read (#1604); `null` for none. */
  note?: string | null;
}

/** One collapsible group of rows. */
export interface InventorySection {
  /** What the page saves of the section while it is closed. */
  id: "messages" | "dimensions" | "coordinates" | "variables" | "not-read" | "attributes";
  title: string;
  rows: InventoryRow[];
  /** A dimension list is a line of `name: length` items, not rows. */
  chips?: string[];
  /** A line under the section's rows. */
  note?: string | null;
}

/** The whole list: a line naming what the file is, then its sections. */
export interface Inventory {
  label: string;
  /** Why the listing is incomplete, when it is (an HDF5 file the reader could
   *  not resolve), `null` otherwise. */
  note: string | null;
  sections: InventorySection[];
}

/** A value past this many characters shows its first this many, and opens to
 *  the whole of it, as the old table's cells did (#1232). */
const PREVIEW_LIMIT = 120;

/** A value as the list shows it: whole when short, else a preview that opens
 *  to the value cut at {@link ATTR_FULL_LIMIT} with a note of its size. */
function valueHtml(s: string): string {
  if (s.length <= PREVIEW_LIMIT) return escapeHtml(s);
  const full = s.length <= ATTR_FULL_LIMIT
    ? escapeHtml(s)
    : escapeHtml(cutAtCharacter(s, ATTR_FULL_LIMIT))
      + `<span class="long-value-cut">… (${formatByteSize(Buffer.byteLength(s, "utf8"))} in all)</span>`;
  return `<details class="long-value"><summary>`
    + `<span class="long-value-preview">${escapeHtml(cutAtCharacter(s, PREVIEW_LIMIT))}…</span></summary>`
    + `<div class="long-value-full">${full}</div></details>`;
}

/** What each ASCII control character is called, for the mark that stands in
 *  for it in a list element. One not named here is called by its code. */
const CONTROL_NAMES = new Map<number, string>([
  [0x08, "backspace"],
  [0x09, "tab"],
  [0x0a, "newline"],
  [0x0b, "vertical tab"],
  [0x0c, "form feed"],
  [0x0d, "carriage return"],
  [0x1b, "escape"],
  [0x7f, "delete"],
]);

/** `s` as HTML, each ASCII control character in it drawn as a mark rather
 *  than breaking the line or vanishing (#1733): a newline as `⏎`, a tab as
 *  `→`, and any other as its Unicode control picture (`␀` to `␟`, `␡`). The
 *  mark is set apart in color and names the character to a screen reader and
 *  on hover, so `line1⏎line2` reads as one element holding a newline. */
export function visibleControlsHtml(s: string): string {
  let out = "";
  let plain = "";
  for (const c of s) {
    const code = c.charCodeAt(0);
    if (code >= 0x20 && code !== 0x7f) {
      plain += c;
      continue;
    }
    out += escapeHtml(plain);
    plain = "";
    const mark = code === 0x0a ? "⏎" : code === 0x09 ? "→" : String.fromCharCode(code === 0x7f ? 0x2421 : 0x2400 + code);
    const name = CONTROL_NAMES.get(code) ?? `control character U+${code.toString(16).toUpperCase().padStart(4, "0")}`;
    out += `<span class="str-ctl" role="img" aria-label="${name}" title="${name}">${mark}</span>`;
  }
  return out + escapeHtml(plain);
}

/** A list of strings as the metadata pages show it (#1733): each element in
 *  a box of its own, with no quotes or escapes, its control characters drawn
 *  by {@link visibleControlsHtml}. A comma or a quote inside an element is
 *  plainly part of it, where the one-line form (`"a, b", "c"`, as `ncdump`
 *  prints it) needs quotes and escapes to say so.
 *
 *  As a long value is, a long list is a preview of the elements that fit in
 *  {@link PREVIEW_LIMIT} characters, the last cut where the limit falls, and
 *  the count of the rest. It opens to the elements that fit in
 *  {@link ATTR_FULL_LIMIT} characters, cut the same way, and past that a
 *  note of how many more there are and the size of the whole. `showLess`
 *  adds the file page's "Show less" to an open list's summary. */
export function stringListHtml(elements: readonly string[], showLess = false): string {
  const item = (s: string, room: number): string => {
    const cut = s.length > room;
    return `<span class="str-item" role="listitem">${visibleControlsHtml(cut ? cutAtCharacter(s, room) : s)}`
      + `${cut ? `<span class="long-value-cut">…</span>` : ""}</span>`;
  };
  const list = (items: string[]): string => `<span class="str-list" role="list">${items.join("")}</span>`;
  // The elements that start within `limit` characters, the last cut where
  // the limit falls.
  const fitting = (limit: number): string[] => {
    const shown: string[] = [];
    let used = 0;
    for (const s of elements) {
      if (used >= limit) break;
      shown.push(item(s, limit - used));
      used += s.length;
    }
    return shown;
  };
  const total = elements.reduce((n, s) => n + s.length, 0);
  if (total <= PREVIEW_LIMIT) return list(elements.map((s) => item(s, PREVIEW_LIMIT)));
  const preview = fitting(PREVIEW_LIMIT);
  const more = elements.length - preview.length;
  const full = fitting(ATTR_FULL_LIMIT);
  const notShown = elements.length - full.length;
  const bytes = elements.reduce((n, s) => n + Buffer.byteLength(s, "utf8"), 0);
  const cutNote = total > ATTR_FULL_LIMIT
    ? `<span class="long-value-cut">… (${notShown > 0 ? `${notShown} more, ` : ""}${formatByteSize(bytes)} in all)</span>`
    : "";
  return `<details class="long-value"><summary>`
    + (showLess ? `<span class="long-value-less">Show less</span>` : "")
    + `<span class="long-value-preview">${list(preview)}${more > 0 ? ` <span class="str-more">+${more} more</span>` : ""}</span></summary>`
    + `<div class="long-value-full">${list(full)}${cutNote}</div></details>`;
}

/** The styles of {@link stringListHtml}, on the file page and in the
 *  editor's list. */
export const STRING_LIST_CSS = `
    .str-list { display: inline-flex; flex-wrap: wrap; gap: 0.2rem; vertical-align: top; max-width: 100%; }
    .str-item {
      white-space: pre-wrap;
      overflow-wrap: anywhere;
      min-width: 0.6rem;
      padding: 0 0.3rem;
      border: 1px solid var(--vscode-panel-border, rgba(128, 128, 128, 0.45));
      border-radius: 3px;
    }
    .str-ctl, .str-more { color: var(--vscode-descriptionForeground); }
`;

/** The line a row that can't be drawn shows: `Can't be drawn: ` and its
 *  reason, or for a variable this build cannot read, its mark alone,
 *  `Can't be read in this build: bz2`, which already says it (#2057). */
export function reasonLine(row: InventoryRow): string {
  const reason = row.reason ?? "this can't be drawn.";
  return row.fullReason ? reason.charAt(0).toUpperCase() + reason.slice(1) : `Can't be drawn: ${reason}`;
}

function rowHtml(row: InventoryRow, current: InventoryTarget | null, section: InventorySection["id"]): string {
  const t = row.target;
  const isCurrent = !!t && !!current && t.kind === current.kind && t.index === current.index;
  const name = `<span class="inv-name">${escapeHtml(row.name)}</span>`;
  // A row that draws is one button, so a click anywhere on it or Enter on
  // it draws the field (#1525). Nothing inside it opens or takes the focus:
  // a long line is cut there, and its Details hold the whole of it. A row
  // that cannot be drawn keeps its long values' disclosure, and says why
  // it can't in its place.
  const cut = !!t && row.meta.length > PREVIEW_LIMIT;
  const head = t
    ? `<button type="button" class="inv-draw" data-${t.kind}-index="${t.index}"${isCurrent ? ` aria-current="true"` : ""}>${name}`
      + (row.meta ? `<span class="inv-meta">${escapeHtml(cut ? `${cutAtCharacter(row.meta, PREVIEW_LIMIT)}…` : row.meta)}</span>` : "")
      + `</button>`
    : (() => {
      const value = row.elements && row.elements.length > 1 ? stringListHtml(row.elements) : row.meta ? valueHtml(row.meta) : "";
      const label = name + (value ? `<span class="inv-meta">${value}</span>` : "");
      return section === "attributes"
        ? `<div class="inv-static">${label}</div>`
        : `<div class="inv-static">${label}</div><div class="inv-reason">${escapeHtml(reasonLine(row))}</div>`;
    })();
  // The full reason is in the Details, not a tooltip, which neither a
  // keyboard nor a screen reader reaches (#2057).
  const rows: InventoryRow["details"] = [
    ...(cut ? [["Summary", row.meta] as const] : []),
    ...(row.fullReason ? [["Reason", row.fullReason] as const] : []),
    ...row.details,
  ];
  const details = rows.length > 0 || row.note
    ? `<details class="inv-details"><summary aria-label="Details of ${escapeHtml(row.name)}">Details</summary>`
      + (rows.length > 0
        ? `<dl>${rows.map(([k, v, list]) => `<dt>${escapeHtml(k)}</dt>`
          + `<dd>${list && list.length > 1 ? stringListHtml(list) : valueHtml(v)}</dd>`).join("")}</dl>`
        : "")
      + (row.note ? `<div class="inv-note">${escapeHtml(row.note)}</div>` : "")
      + `</details>`
    : "";
  return `<li class="inv-row${isCurrent ? " inv-current" : ""}${t ? "" : " inv-undrawable"}">${head}${details}</li>`;
}

/** The sidebar's HTML: the list, with `current` marked as the field drawn. */
export function inventoryHtml(inv: Inventory, current: InventoryTarget | null): string {
  const sections = inv.sections.map((s) => {
    const body = s.chips
      ? `<ul class="inv-chips">${s.chips.map((c) => `<li>${escapeHtml(c)}</li>`).join("")}</ul>`
      : `<ul class="inv-list">${s.rows.map((r) => rowHtml(r, current, s.id)).join("")}</ul>`;
    const count = s.chips ? s.chips.length : s.rows.length;
    const note = s.note ? `<div class="inv-note">${escapeHtml(s.note)}</div>` : "";
    return `<details class="inv-section" data-section="${s.id}" open>`
      + `<summary><span class="inv-title">${escapeHtml(s.title)}</span> <span class="inv-count">${count}</span></summary>`
      + body + note + `</details>`;
  }).join("\n");
  return `<nav class="inventory" id="inventory" aria-label="Contents of the file">
  <div class="inv-head">
    <button type="button" id="inventory-toggle" aria-expanded="true" aria-controls="inventory-body" title="${escapeHtml(INVENTORY_HIDE_TITLE)}">Contents</button>
  </div>
  <div class="inv-body" id="inventory-body">
    <div class="inv-label">${escapeHtml(inv.label)}</div>
    ${inv.note ? `<div class="inv-note">${escapeHtml(inv.note)}</div>` : ""}
    <p class="inv-hint" id="inventory-hint">Pick a field to draw it here.</p>
    ${sections}
  </div>
</nav>`;
}


/** The sidebar's styles, added to the render panel's own when it has one. */
export const INVENTORY_CSS = `
    /* The editor (#1055): the file's contents on the left, the map and its
       controls on the right. Narrow, the list goes above the map. */
    /* The frame is the container the width is measured on: a container
       query styles what is inside it, never the container itself. */
    .viewer-frame { container: viewer / inline-size; }
    .viewer { display: grid; grid-template-columns: auto minmax(0, 1fr); gap: 1rem; align-items: start; }
    .inventory {
      position: sticky;
      top: 1.5rem;
      width: round(down, clamp(13rem, 24cqi, 22rem), 1px);
      max-height: calc(100vh - 3rem);
      overflow-y: auto;
      overscroll-behavior: contain;
      scrollbar-gutter: stable;
      box-sizing: border-box;
      font-size: 0.85rem;
    }
    .inventory.closed { width: auto; }
    .inv-head { display: flex; margin-bottom: 0.3rem; }
    #inventory-toggle::before { content: '‹ '; }
    #inventory-toggle[aria-expanded="false"]::before { content: '› '; }
    @container viewer (max-width: 44rem) {
      .viewer { grid-template-columns: minmax(0, 1fr); }
      .inventory, .inventory.closed { position: static; width: auto; max-height: 40vh; }
      #inventory-toggle::before { content: '▾ '; }
      #inventory-toggle[aria-expanded="false"]::before { content: '▸ '; }
    }
    .inv-label { font-weight: 600; margin-bottom: 0.2rem; overflow-wrap: anywhere; }
    .inv-hint, .inv-note { color: var(--vscode-descriptionForeground); font-size: 0.8rem; margin: 0 0 0.3rem; }
    .inv-section { border-top: 1px solid var(--vscode-panel-border, rgba(128, 128, 128, 0.35)); padding: 0.2rem 0; }
    .inv-section > summary { cursor: pointer; font-weight: 600; color: var(--vscode-descriptionForeground); padding: 0.1rem 0; }
    .inv-section > summary:focus-visible, .inv-details > summary:focus-visible, .long-value > summary:focus-visible { ${FOCUS_RING_CSS} }
    .inv-count { font-weight: normal; }
    .inv-list, .inv-chips { list-style: none; margin: 0; padding: 0; }
    .inv-chips { display: flex; flex-wrap: wrap; gap: 0.2rem 0.8rem; padding: 0.1rem 0 0.2rem; }
    .inv-row { display: grid; grid-template-columns: minmax(0, 1fr) auto; align-items: start; column-gap: 0.3rem; padding: 1px 0; }
    .inv-row > .inv-details { grid-column: 2; grid-row: 1; }
    .inv-row > .inv-details[open] { grid-column: 1 / -1; grid-row: auto; }
    .inv-row > .inv-reason { grid-column: 1 / -1; }
    /* A row that draws looks like what it is: a whole-width button, which
       the list's own colors show as picked while its field is drawn. */
    button.inv-draw {
      display: block;
      width: 100%;
      text-align: left;
      background: transparent;
      color: var(--vscode-foreground);
      border: 1px solid transparent;
      border-radius: 2px;
      padding: 0.15rem 0.3rem;
      cursor: pointer;
      font: inherit;
    }
    button.inv-draw:hover { background: var(--vscode-list-hoverBackground, rgba(128, 128, 128, 0.15)); }
    button.inv-draw:focus-visible { ${FOCUS_RING_CSS} }
    button.inv-draw[aria-current="true"] {
      background: var(--vscode-list-activeSelectionBackground, var(--vscode-list-inactiveSelectionBackground));
      color: var(--vscode-list-activeSelectionForeground, var(--vscode-foreground));
    }
    .inv-static { padding: 0.15rem 0.3rem; color: var(--vscode-descriptionForeground); }
    .inv-name { display: block; overflow-wrap: anywhere; }
    .inv-meta { display: block; color: var(--vscode-descriptionForeground); font-size: 0.8rem; overflow-wrap: anywhere; }
    button.inv-draw[aria-current="true"] .inv-meta { color: inherit; }
    .inv-reason { color: var(--vscode-descriptionForeground); font-size: 0.8rem; padding: 0 0.3rem 0.15rem; }
    .inv-details > summary { cursor: pointer; color: var(--vscode-textLink-foreground); font-size: 0.8rem; padding: 0.15rem 0.2rem; list-style: none; }
    .inv-details > summary::-webkit-details-marker { display: none; }
    .inv-details > dl { display: grid; grid-template-columns: auto minmax(0, 1fr); gap: 0.05rem 0.6rem; margin: 0.1rem 0 0.3rem 0.3rem; font-size: 0.8rem; }
    .inv-details dt { color: var(--vscode-descriptionForeground); }
    .inv-details dd { margin: 0; overflow-wrap: anywhere; }
    .long-value > summary { cursor: pointer; }
    .long-value[open] .long-value-preview { display: none; }
    .long-value-full { white-space: pre-wrap; overflow-wrap: anywhere; }
    .long-value-cut { color: var(--vscode-descriptionForeground); }
${STRING_LIST_CSS}`;
