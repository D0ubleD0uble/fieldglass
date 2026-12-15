/** A width of `clamp(minRem, fraction * 100cqi, maxRem)` kept to whole
 *  pixels where CSS has no `round()` (#2125). The drawer and the file list
 *  take `round(down, clamp(…), 1px)`, which Chromium gained in 125. VS Code
 *  down to the 1.85 floor runs an older one, which drops that declaration
 *  and keeps the bare `clamp()` before it. For that browser only, these
 *  rules take the clamp down to a whole half rem: from the container width
 *  where `fraction` of it reaches each half rem from `minRem` to `maxRem`,
 *  the width is that half rem. Below the first step the clamp is `minRem`,
 *  which is whole. A half rem is 8 px at the browser's 16 px.
 *
 *  Plain CSS, so the width changes with the container's in the same layout.
 *  A script that measured and set it would leave it a frame behind, and an
 *  Export PNG in between drew its strokes at the old width. */
export function steppedWidthCss(selector: string, container: string, minRem: number, fraction: number, maxRem: number): string {
  const steps: string[] = [];
  for (let width = minRem; width <= maxRem; width += 0.5) {
    // Rounded up, so a step never starts before the clamp reaches it.
    const from = Math.ceil((width / fraction) * 1e4) / 1e4;
    steps.push(`      @container ${container} (min-width: ${from}rem) { ${selector} { width: ${width}rem; } }`);
  }
  return `    @supports not (width: round(down, 1px, 1px)) {\n${steps.join("\n")}\n    }`;
}
