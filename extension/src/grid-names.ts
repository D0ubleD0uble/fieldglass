// The one table of grid family names a person reads (#1057), apart from
// `provider.ts` and `render-panel.ts` so a plain-mocha test can hold it
// against every family token the Rust readers produce without loading
// `vscode`. See docs/copy-standard.md.

/** Each family token Rust can report as a grid's label (`Georef.label`,
 *  `SliceGrid.label`) or kind, by the name the panel's copy uses. The tokens
 *  are the decoders' own (`GridGeometry::kind` and `label` in core, the GRIB2
 *  §3 template names, the GRIB1 grid type names, CF's `source` for a slice
 *  nothing places); `grid-names.test.ts` reads them out of the Rust sources,
 *  so a new one fails until it is named here. A template the readers do not
 *  model, `unsupported(3.4)` or `unsupported(90)`, is named by
 *  {@link gridFamilyName} from its number instead. */
export const GRID_FAMILY_NAMES: Readonly<Record<string, string>> = {
  latlon: "lat/lon",
  reduced_latlon: "reduced lat/lon",
  rotated_latlon: "rotated lat/lon",
  gaussian: "Gaussian",
  reduced_gaussian: "reduced Gaussian",
  mercator: "Mercator",
  transverse_mercator: "transverse Mercator",
  lambert: "Lambert conformal",
  lambert_azimuthal: "Lambert azimuthal equal-area",
  polar_stereo: "polar stereographic",
  space_view: "satellite view",
  // A grid placed by its 2-D coordinate arrays: `lookup` is its kind and
  // `curvilinear` its label.
  lookup: "2-D coordinate",
  curvilinear: "2-D coordinate",
  unstructured: "unstructured",
  unstructured_grid: "unstructured",
  spherical_harmonic: "spherical harmonic",
  healpix: "HEALPix",
  bifourier: "bi-Fourier",
  // A slice with no coordinates to place it by.
  source: "unplaced",
  // `GridGeometry::kind` of a template the readers do not model, whose label
  // is `unsupported(…)`.
  unsupported: "unsupported",
};

/** A template the readers do not model: `unsupported(3.4)` from GRIB2, where
 *  the number is the §3 template, and `unsupported(90)` from GRIB1, where it
 *  is the grid type. */
const UNMODELED = /^unsupported\((.+)\)$/;

/** Whether `label` names a template the readers do not model, which
 *  {@link gridFamilyName} names by its number. */
export function isUnmodeled(label: string | null | undefined): label is string {
  return label != null && UNMODELED.test(label);
}

/** The name the panel's copy gives a grid family token: `lat/lon` for
 *  `latlon`, `satellite view` for `space_view`, `grid template 3.4` for
 *  `unsupported(3.4)` and `grid type 90` for `unsupported(90)`. A token not
 *  in {@link GRID_FAMILY_NAMES} is shown as it is rather than dropped, so a
 *  family added on the Rust side still reads as something. */
export function gridFamilyName(label: string): string {
  const named = Object.prototype.hasOwnProperty.call(GRID_FAMILY_NAMES, label) ? GRID_FAMILY_NAMES[label] : undefined;
  if (named !== undefined) return named;
  const number = UNMODELED.exec(label)?.[1];
  if (number !== undefined) return number.includes(".") ? `grid template ${number}` : `grid type ${number}`;
  return label;
}

/** The grids a reason speaks of: `satellite view grids`, or for a template
 *  the readers do not model `grid template 3.4`, which already says what it
 *  is. `this grid` when there is no family to name. */
export function gridsOfFamily(label: string | null | undefined): string {
  if (label == null || label === "") return "this grid";
  return isUnmodeled(label) ? gridFamilyName(label) : `${gridFamilyName(label)} grids`;
}

/** Why a control the grid's family does not take yet is hidden, as the
 *  panel's "Not available" line and the CSV layout prompt both say it:
 *  `not yet supported for satellite view grids.` */
export function notYetReason(label: string | null | undefined): string {
  return `not yet supported for ${gridsOfFamily(label)}.`;
}

/** Rust's projection caption with its family token in display words
 *  (#1057). Rust writes `source: {family} {ni}×{nj} → {target} ({how})`,
 *  where `source` means the grid as the file stores it and `{target}` is the
 *  family again for the source view; this reads
 *  `satellite view 3712×3712 → web mercator (nearest)`. A caption in any
 *  other shape is Rust's own wording and is left as it is. */
export function displayProjectionSummary(summary: string): string {
  const m = /^source: (\S+) (\S+) → (.*)$/.exec(summary);
  if (!m) return summary;
  const [, family, size, rest] = m;
  const target = rest.startsWith(`${family} (`) ? gridFamilyName(family) + rest.slice(family.length) : rest;
  return `${gridFamilyName(family)} ${size} → ${target}`;
}

/** An ICON grid as the panel's copy names it (#1987): its number and, where
 *  this build knows it, its model, `grid 47 (ICON-D2)`. The number is the
 *  originating center's own (`numberOfGridUsed`), which is how DWD names its
 *  grids. */
export function unstructuredGridName(g: { numberOfGridUsed: number; model: string | null }): string {
  return g.model ? `grid ${g.numberOfGridUsed} (${g.model})` : `grid ${g.numberOfGridUsed}`;
}

/** Where DWD publishes the CLAT and CLON of a model's grid, as text the panel
 *  shows (ADR-0019 D6): `https://opendata.dwd.de/weather/nwp/v1/m/icon-d2/p/CLAT/`
 *  and the same with `CLON`. `null` for a grid whose model this build doesn't
 *  know. Nothing is fetched from it. A grid two models share, such as grid 39
 *  (`ICON-EPS, ICON-ART`), is published in both folders with the same UUID,
 *  so the first model's serves. */
export function gridPublishedAt(model: string | null): { clat: string; clon: string } | null {
  // DWD names its ICON models `ICON`, `ICON-D2`, `ICON-EU-EPS`: a folder name.
  const first = model?.split(", ")[0];
  if (!first || !/^[A-Z0-9-]+$/.test(first) || first.split("-")[0] !== "ICON") return null;
  const base = `https://opendata.dwd.de/weather/nwp/v1/m/${first.toLowerCase()}/p/`;
  return { clat: `${base}CLAT/`, clon: `${base}CLON/` };
}
