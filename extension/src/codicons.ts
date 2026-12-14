// The codicons the extension's pages draw (#1056): VS Code's own icon font,
// `@vscode/codicons`, which `npm run bundle` copies into
// `out/webview/codicons/` beside the pages' scripts. A page loads its
// stylesheet with `codiconStylesheetTag` (html.ts) under `font-src`.
//
// Markup uses the stylesheet's classes (`codicon codicon-zoom-in`). A glyph a
// rule draws as a pseudo-element's content (a disclosure's chevron, a checked
// box's tick) is named here by its code point instead, and a unit test holds
// each to the code point the shipped stylesheet gives that name, so a new
// font that moved one would fail rather than draw the wrong icon.
//
// No DOM and no `vscode` here, so the unit tests can load it.

/** The code points of the glyphs the pages' CSS draws, by codicon name. */
export const CODICON_POINTS = {
  check: "eab2",
  "chevron-down": "eab4",
  "chevron-left": "eab5",
  "chevron-right": "eab6",
} as const;

export type CodiconName = keyof typeof CODICON_POINTS;

/** A CSS `content` value that draws codicon `name`: a quoted escape, for a
 *  rule written inside a template literal. */
export function codiconContent(name: CodiconName): string {
  return `"\\${CODICON_POINTS[name]}"`;
}

/** The font a pseudo-element needs to draw a codicon: the stylesheet's own
 *  `.codicon` font at its 16px design size, set on one line so the glyph does
 *  not make its line taller. */
export const CODICON_FONT_CSS = "font: normal normal normal 16px/1 codicon; vertical-align: text-bottom;";
