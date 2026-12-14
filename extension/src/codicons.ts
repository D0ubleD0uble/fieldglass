// The codicons the extension's pages draw (#1056): VS Code's own icon font,
// from `@vscode/codicons`, which `npm run bundle` copies into
// `out/webview/codicons/` beside the pages' scripts. A page loads it under
// `font-src` with the rules `codiconStyles` (html.ts) writes into its
// `<style>`.
//
// The rules are written in the page rather than loaded from the package's
// stylesheet. A stylesheet in the head holds back every script after it until
// it has loaded, and a message VS Code posts to a page while its script is
// held back is lost: a page written again lost the test driver's next message
// that way. A font loads without holding anything back.
//
// Each glyph is named here by its code point, and a unit test holds each to
// the code point the package's own stylesheet gives that name, so a new font
// that moved one would fail rather than draw the wrong icon.
//
// No DOM and no `vscode` here, so the unit tests can load it.

/** The code points of the glyphs the pages draw, by codicon name. */
export const CODICON_POINTS = {
  check: "eab2",
  "chevron-down": "eab4",
  "chevron-left": "eab5",
  "chevron-right": "eab6",
  "zoom-in": "eb81",
  "zoom-out": "eb82",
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

/** The rules that draw the codicons, for a page's `<style>`: the font, loaded
 *  from `fontUrl`, the package stylesheet's `.codicon` rule, and a
 *  `.codicon-<name>` class for each glyph in `CODICON_POINTS`, so markup
 *  writes `<span class="codicon codicon-zoom-in">` as it would with the
 *  package's stylesheet.
 *
 *  Throws on a URL that would end the CSS string it is written into. */
export function codiconCss(fontUrl: string): string {
  if (/["\\\n\r<>]/.test(fontUrl)) throw new Error(`a codicon font URL that CSS can't hold: ${fontUrl}`);
  const classes = (Object.keys(CODICON_POINTS) as CodiconName[])
    .map((name) => `    .codicon-${name}::before { content: ${codiconContent(name)}; }`)
    .join("\n");
  return `    @font-face {
      font-family: "codicon";
      font-display: block;
      src: url("${fontUrl}") format("truetype");
    }
    .codicon[class*='codicon-'] {
      font: normal normal normal 16px/1 codicon;
      display: inline-block;
      text-decoration: none;
      text-rendering: auto;
      text-align: center;
      -webkit-font-smoothing: antialiased;
      user-select: none;
    }
${classes}
`;
}
