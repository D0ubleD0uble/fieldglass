// A theme color as an <input type="color"> holds it (#1056). DOM-free, so the
// unit tests load it.

/** `css` as `#rrggbb`, lower or upper case as given, which is all an
 *  `<input type="color">` accepts. A theme color arrives as whatever CSS
 *  holds: usually a hex, sometimes `rgb()`, and with an alpha where the theme
 *  gave one (`#rrggbbaa`, `#rgba`). The alpha is dropped, as the input cannot
 *  hold it (each map line is drawn at its own fixed opacity). Anything else
 *  is white, rather than a value the input would reject and silently snap to
 *  black. */
export function toHexColor(css: string): string {
  const s = String(css).trim();
  if (/^#[0-9a-f]+$/i.test(s) && (s.length === 7 || s.length === 9)) return s.slice(0, 7);
  if (/^#[0-9a-f]+$/i.test(s) && (s.length === 4 || s.length === 5)) {
    return '#' + s[1] + s[1] + s[2] + s[2] + s[3] + s[3];
  }
  const m = s.match(/^rgba?\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)/i);
  if (m) {
    const hex = (v: string) => Math.min(255, Number(v)).toString(16).padStart(2, '0');
    return '#' + hex(m[1]) + hex(m[2]) + hex(m[3]);
  }
  return '#ffffff';
}
