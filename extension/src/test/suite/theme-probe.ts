// What a page draws in the current theme (#1056): computed styles of the
// controls named, beside the theme variables they should take (resolved on
// the page itself, so a test holds no copy of any theme's colors), the
// codicon font and whether it loaded, every CSP violation the page reported,
// and any color written into its CSS by hand.
//
// The page-side half is script text: the render panel's driver runs it
// (`real-panel.ts`), and so does the small driver below, which the file page
// gets instead, as that page has none of the render panel's controls.

/** One element to read: `props` of its computed style, or of its
 *  `pseudo`-element's. */
export interface ThemeRead {
  name: string;
  selector: string;
  pseudo?: string;
  props: string[];
}

export interface ThemeSpec {
  read?: ThemeRead[];
  /** CSS values to resolve on the page, by name: `[property, value]`. */
  want?: Record<string, [string, string]>;
  /** Custom properties of the root to report, by name (`--vscode-foreground`). */
  vars?: string[];
  /** Focus this element first, as the Tab key would. */
  focus?: string;
  /** Read the most opaque pixel of this canvas. */
  pixel?: string;
  /** Elements whose `value` to report, by id. */
  values?: string[];
}

export interface ThemeState {
  themeKind: string;
  bodyClasses: string[];
  /** The root's computed `color-scheme`. */
  colorScheme: string;
  /** Each read element's values, `null` when the page has no such element. */
  read: Record<string, Record<string, string> | null>;
  want: Record<string, string>;
  vars: Record<string, string>;
  /** The focused element, as `tag#id`. */
  focused: string | null;
  docHasFocus: boolean;
  codicons: {
    /** Whether the page's codicon stylesheet is in its style sheets and
     *  could be read. */
    sheet: boolean;
    /** The codicon font faces the page knows, and how many have loaded. */
    faces: number;
    loaded: number;
  };
  /** Every CSP violation the page reported, as `directive blocked-uri`. */
  cspViolations: string[];
  /** Declarations in the page's own `<style>` that write a color as a
   *  literal (`#rrggbb`, `rgb()`, `hsl()`), outside a mask, which draws
   *  nothing in its own color. */
  styleColors: string[];
  /** The canvas's most opaque pixel `[r, g, b, a]`, `null` for none. */
  pixel: number[] | null;
  /** Each asked-for element's value, `null` for no such element. */
  values: Record<string, string | null>;
}

/** The page-side probe: `themeProbe(spec)`, and the CSP violations it
 *  reports, collected from the moment this script runs. */
export const THEME_PROBE_SCRIPT = `
    const cspViolations = [];
    document.addEventListener('securitypolicyviolation', (e) => {
      cspViolations.push(e.violatedDirective + ' ' + e.blockedURI);
    });
    async function themeProbe(spec) {
      const probe = document.createElement('span');
      probe.style.display = 'none';
      document.body.appendChild(probe);
      const resolve = (prop, value) => {
        probe.style[prop] = '';
        probe.style[prop] = value;
        return getComputedStyle(probe)[prop];
      };
      if (spec.focus) {
        const el = document.querySelector(spec.focus);
        if (!el) throw new Error('no ' + spec.focus);
        window.focus();
        el.focus({ focusVisible: true });
      }
      const read = {};
      for (const r of spec.read || []) {
        const el = document.querySelector(r.selector);
        if (!el) { read[r.name] = null; continue; }
        const s = getComputedStyle(el, r.pseudo || null);
        const out = {};
        for (const p of r.props) out[p] = s[p];
        read[r.name] = out;
      }
      const want = {};
      for (const [name, pv] of Object.entries(spec.want || {})) want[name] = resolve(pv[0], pv[1]);
      probe.remove();
      const root = getComputedStyle(document.documentElement);
      const vars = {};
      for (const v of spec.vars || []) vars[v] = root.getPropertyValue(v).trim();
      // The codicon font loads when a glyph needs it; ask for one, so a font
      // the page could not load says so here rather than drawing nothing.
      try { await document.fonts.load('16px codicon', '\\ueab6'); } catch (e) { /* reported below */ }
      const faces = Array.from(document.fonts).filter((f) => f.family.replace(/["']/g, '') === 'codicon');
      let sheet = false;
      for (const s of Array.from(document.styleSheets)) {
        if (!s.href || !/codicons\\/codicon\\.css/.test(s.href)) continue;
        try { sheet = s.cssRules.length > 0; } catch (e) { sheet = false; }
      }
      const styleColors = [];
      for (const style of Array.from(document.querySelectorAll('style'))) {
        const text = style.textContent.replace(/\\/\\*[\\s\\S]*?\\*\\//g, '');
        for (const decl of text.split(/[;{}]/)) {
          const at = decl.indexOf(':');
          if (at < 0) continue;
          const prop = decl.slice(0, at).trim();
          if (/mask-image$/.test(prop)) continue;
          if (/#[0-9a-fA-F]{3,8}\\b|\\b(?:rgba?|hsla?)\\(/.test(decl.slice(at + 1))) styleColors.push(decl.trim());
        }
      }
      let pixel = null;
      if (spec.pixel) {
        const c = document.querySelector(spec.pixel);
        const ctx = c && c.width > 0 && c.height > 0 ? c.getContext('2d') : null;
        if (ctx) {
          const d = ctx.getImageData(0, 0, c.width, c.height).data;
          let best = -1;
          for (let i = 0; i < d.length; i += 4) if (d[i + 3] > (best < 0 ? 0 : d[best + 3])) best = i;
          if (best >= 0) pixel = [d[best], d[best + 1], d[best + 2], d[best + 3]];
        }
      }
      const values = {};
      for (const id of spec.values || []) {
        const el = document.getElementById(id);
        values[id] = el ? el.value : null;
      }
      const a = document.activeElement;
      return {
        themeKind: document.body.getAttribute('data-vscode-theme-kind') || document.body.className,
        bodyClasses: Array.from(document.body.classList),
        colorScheme: root.colorScheme,
        read,
        want,
        vars,
        focused: a && a !== document.body ? a.tagName.toLowerCase() + (a.id ? '#' + a.id : '') : null,
        docHasFocus: document.hasFocus(),
        codicons: { sheet, faces: faces.length, loaded: faces.filter((f) => f.status === 'loaded').length },
        cspViolations: cspViolations.slice(),
        styleColors,
        pixel,
        values,
      };
    }
`;

/** The answer to a `test:theme` message, for a driver whose VS Code API is
 *  `api`. */
export const THEME_PROBE_HANDLER = `
      if (m && m.type === 'test:theme') {
        themeProbe(m.spec || {}).then(
          (state) => api.postMessage({ type: 'test:theme', tag: m.tag, state }),
          (e) => api.postMessage({ type: 'test:theme', tag: m.tag, error: String((e && e.stack) || e) }),
        );
        return;
      }
`;

/** A driver for a page with nothing else to drive (the file page): it keeps
 *  the VS Code API the page acquires, and answers `test:theme`. */
export const THEME_ONLY_DRIVER = `
  (function () {
    const acquire = window.acquireVsCodeApi;
    let api = null;
    window.acquireVsCodeApi = function () {
      if (!api) api = acquire();
      return api;
    };
    ${THEME_PROBE_SCRIPT}
    window.addEventListener('message', (ev) => {
      const m = ev.data;
      if (!api) window.acquireVsCodeApi();
      ${THEME_PROBE_HANDLER}
    });
  })();
`;
