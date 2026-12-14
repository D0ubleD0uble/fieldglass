// The palette a field is drawn with when the user has chosen none (#1972).
//
// Which fields have one is Rust's rule (`fieldglass::default_palette`, which
// the addon's `defaultPalette` answers by): a difference is drawn in balance
// centered on 0, a direction in phase over 0 to 360. This module only puts
// that answer into the options a render, a contour run or a probe is asked
// with, so all three see the same range.

import type { PaletteDefault, PaletteSubject } from "./api.generated";
import type { FieldglassNative, RenderOptions } from "./native";

/** The default palette of the field `subject` describes, or `null` when it
 *  has none of its own or no addon is loaded. Throws what the addon throws:
 *  a `combineOp` it does not know, which a validated Compare rider never is. */
export function paletteDefaultOf(
  native: Pick<FieldglassNative, "defaultPalette"> | undefined,
  subject: PaletteSubject,
): PaletteDefault | null {
  return native ? native.defaultPalette(subject) ?? null : null;
}

/** `options` with `palette` filling what the user left unset, as
 *  `PaletteDefault::apply_to_render` does in Rust: the colormap when none is
 *  named (no `colormap` and no imported `colormapTable`), and the range when
 *  neither end and no center is given and the scale is linear. A choice of
 *  the user's is kept whole, so one end typed takes the other from the data.
 *  The colormap the page shows comes back in the answer's `options`. */
export function withPaletteDefault(options: RenderOptions, palette: PaletteDefault | null): RenderOptions {
  if (!palette) return options;
  const out: RenderOptions = { ...options };
  if (out.colormap === undefined && out.colormapTable === undefined) out.colormap = palette.colormap;
  const noRange = out.rangeMin === undefined && out.rangeMax === undefined && out.rangeCenter === undefined;
  if (noRange && out.scaleMode !== "log10") {
    out.rangeMin = palette.rangeMin ?? undefined;
    out.rangeMax = palette.rangeMax ?? undefined;
    out.rangeCenter = palette.rangeCenter ?? undefined;
  }
  return out;
}

/** The note a map drawn from `options` with `palette` carries (#1972): the
 *  default's, when its colormap is the one drawn because the user named
 *  none; else `null`, as the colors are the user's. */
export function paletteNoteFor(options: RenderOptions, palette: PaletteDefault | null): string | null {
  return palette && options.colormap === undefined && options.colormapTable === undefined ? palette.note : null;
}
