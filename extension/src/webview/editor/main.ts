// The file page's script (#1809): the Render buttons, the headers that stay
// at the top as the page scrolls, and the dormant P1 edit boxes. It is
// bundled into `out/webview/editor.js` (`npm run compile`), which the page
// written by `renderHtml` in provider.ts loads under its CSP nonce, and reads
// that page's own data from the page.
//
// It indexes the tables' columns by position, so eslint-plugin-security's
// object-injection rule is off for the file.
/* eslint-disable security/detect-object-injection */

import { readPageData } from "../page-data";
import { type EditorPageData, refreshedP1Value } from "./shared";

/** The API VS Code gives a webview's page. */
interface VsCodeApi {
  postMessage(message: unknown): void;
}
declare function acquireVsCodeApi(): VsCodeApi;

const DATA = readPageData<EditorPageData>();
const vscode = acquireVsCodeApi();
// Every message carries the page's number. A revert writes the page
// again, and what the old page sent names rows of the old file, so the
// provider drops it (#1217).
const PAGE = DATA.page;
function post(m: { type: string } & Record<string, unknown>) { vscode.postMessage(Object.assign({}, m, { page: PAGE })); }
const editable = DATA.editable;

// One status line for every message's Render (#1628).
function setStatus(text: string) {
  const el = document.getElementById('grib-render-status');
  if (el) el.textContent = text;
}

// What stays at the top as the page scrolls: the GRIB hint and status
// (#1628), and each table's column headers while that table passes
// under them (#1716).
//
// A table sits in a box that scrolls sideways, and position: sticky
// sticks to the nearest box that scrolls, so a header row inside it
// would still scroll away with the page. The headers that stay are a
// copy instead, fixed to the window outside that box. It follows the
// table: the same column widths, the same sideways scroll, and it
// slides up and away with the table's last row. Screen readers read
// the table's own headers, so the copy is hidden from them.
(function stickToTop() {
  const head = document.querySelector<HTMLElement>('.table-head');
  const tables: { wrap: HTMLElement; table: HTMLTableElement & { tHead: HTMLTableSectionElement }; box: HTMLDivElement; copy: HTMLTableElement & { tHead: HTMLTableSectionElement } }[] = [];
  document.querySelectorAll<HTMLElement>('.table-scroll').forEach((wrap) => {
    const table = wrap.querySelector<HTMLTableElement>(':scope > table');
    if (!table || !table.tHead) return;
    const box = document.createElement('div');
    box.className = 'stuck-cols';
    box.setAttribute('aria-hidden', 'true');
    box.hidden = true;
    const copy = document.createElement('table') as HTMLTableElement & { tHead: HTMLTableSectionElement };
    copy.appendChild(table.tHead.cloneNode(true));
    box.appendChild(copy);
    document.body.appendChild(box);
    tables.push({ wrap, table: table as HTMLTableElement & { tHead: HTMLTableSectionElement }, box, copy });
  });
  if (!head && tables.length === 0) return;

  function place() {
    // Where what stays at the top ends: under the head, or the
    // window's top on a page without one.
    const line = head ? head.getBoundingClientRect().bottom : 0;
    // Every measurement first, then every move, so a page of several
    // tables lays out once per scroll rather than once per table.
    const at = tables.map((t) => ({
      cols: t.table.tHead.getBoundingClientRect(),
      all: t.table.getBoundingClientRect(),
      wrap: t.wrap.getBoundingClientRect(),
      width: t.wrap.clientWidth,
      scrolled: t.wrap.scrollLeft,
    }));
    tables.forEach((t, k) => {
      const m = at[k];
      const under = m.cols.top < line && m.all.bottom > line;
      t.box.hidden = !under;
      if (!under) return;
      t.box.style.top = Math.min(line, m.all.bottom - m.cols.height) + 'px';
      t.box.style.left = m.wrap.left + 'px';
      t.box.style.width = m.width + 'px';
      t.copy.style.transform = 'translateX(' + (-m.scrolled) + 'px)';
    });
  }

  function size() {
    let tallest = 0;
    for (const t of tables) {
      const real = t.table.tHead.rows[0].cells;
      const mine = t.copy.tHead.rows[0].cells;
      t.copy.style.width = t.table.getBoundingClientRect().width + 'px';
      for (let k = 0; k < real.length && k < mine.length; k++) {
        mine[k].style.width = real[k].getBoundingClientRect().width + 'px';
      }
      tallest = Math.max(tallest, t.table.tHead.getBoundingClientRect().height);
    }
    // A control Tab moves to must not land under what stays at the
    // top (WCAG 2.4.11), so the page's scroll padding is its height:
    // the head, which wraps on a narrow editor, and the tallest
    // header row. 4px more: the focus ring is a 2px outline offset
    // 1px (FOCUS_RING_CSS), so it reaches 3px above the control, and
    // without the extra its top line would be drawn under the
    // headers.
    const pad = (head ? head.offsetHeight : 0) + tallest + 4;
    document.documentElement.style.scrollPaddingTop = pad + 'px';
    place();
  }

  size();
  window.addEventListener('scroll', place, { passive: true });
  for (const t of tables) t.wrap.addEventListener('scroll', place, { passive: true });
  if (typeof ResizeObserver === 'function') {
    const watch = new ResizeObserver(size);
    if (head) watch.observe(head);
    for (const t of tables) {
      watch.observe(t.wrap);
      watch.observe(t.table);
    }
  }
  window.addEventListener('resize', size);
})();

function attach() {
  document.querySelectorAll('button.render-btn').forEach((el) => {
    el.addEventListener('click', (ev) => {
      ev.stopPropagation();
      const idx = Number(el.getAttribute('data-message-index'));
      if (!Number.isFinite(idx)) return;
      setStatus('Decoding message ' + idx + '…');
      post({ type: 'decodeGrid', messageIndex: idx });
    });
  });
  // NetCDF: open the slice-picker render panel for a variable.
  document.querySelectorAll('button.netcdf-render-btn').forEach((el) => {
    el.addEventListener('click', (ev) => {
      ev.stopPropagation();
      const idx = Number(el.getAttribute('data-variable-index'));
      if (!Number.isFinite(idx)) return;
      const s = document.getElementById('netcdf-render-status');
      if (s) s.textContent = 'Opening render…';
      post({ type: 'renderVariable', variableIndex: idx });
    });
  });
  if (editable) {
    // Forecast-period inputs send an edit on commit (Enter / blur).
    document.querySelectorAll<HTMLInputElement>('input.p1-input').forEach((el) => {
      el.addEventListener('change', () => {
        const idx = Number(el.getAttribute('data-message-index'));
        const v = Number(el.value);
        if (!Number.isFinite(v) || v < 0 || v > 255 || !Number.isInteger(v)) {
          return;
        }
        post({ type: 'edit-p1', messageIndex: idx, value: v });
      });
    });
  }
}

// A page hears messages only from VS Code's webview host: it has no other
// frame or opener, and its CSP runs no script but its own, so there is no
// other origin to check for.
// nosemgrep: javascript.browser.security.insufficient-postmessage-origin-validation.insufficient-postmessage-origin-validation
window.addEventListener('message', (event) => {
  const msg = event.data;
  if (!msg || typeof msg.type !== 'string') return;
  // An answer to a request an earlier page sent (#1219): its row and
  // variable numbers are the old file's.
  if (msg.page !== PAGE) return;
  if (msg.type === 'renderOpened') {
    if (typeof msg.variableIndex === 'number') {
      const s = document.getElementById('netcdf-render-status');
      if (s) s.textContent = 'Opened render in a new tab.';
    } else {
      setStatus('Opened render of message ' + msg.messageIndex + ' in a new tab.');
    }
    return;
  }
  if (msg.type === 'gridError') {
    setStatus('Render of message ' + msg.messageIndex + ' failed: ' + msg.error);
    return;
  }
  if (editable && msg.type === 'update' && Array.isArray(msg.messages)) {
    for (const m of msg.messages) {
      const el = document.querySelector<HTMLInputElement>('input.p1-input[data-message-index="' + m.index + '"]');
      const p1 = refreshedP1Value(m);
      if (el && document.activeElement !== el && p1 != null) {
        el.value = p1;
      }
    }
  }
});

attach();
post({ type: 'ready' });
