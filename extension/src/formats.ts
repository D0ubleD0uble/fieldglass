// The formats the extension opens, in one list (#1069).
//
// The file page says which formats Fieldglass reads when it can't read a
// file, and every such page takes the list from here. `package.json` can't
// import it, so `onboarding.test.ts` holds the custom editors' file patterns
// and the Explorer's Open in Fieldglass menu against `extensions` below: a
// pattern added to one and not the other fails there.
//
// A format is listed only once the extension opens it. BUFR is read by the
// Rust crates but not yet by the extension, so it is not here.

import { escapeHtml } from "./html";

/** One format the extension opens. */
export interface SupportedFormat {
  /** The format's name, as a person would look for it. */
  name: string;
  /** The file name endings Fieldglass offers itself for, lowercase with the
   *  dot. Any other file is recognized from its first bytes when opened with
   *  Open With, Fieldglass Viewer (any file). */
  extensions: readonly string[];
  /** What else to know, or `undefined`. */
  note?: string;
}

/** Every format the extension opens, in the order a person meets them. */
export const SUPPORTED_FORMATS: readonly SupportedFormat[] = [
  { name: "GRIB edition 1", extensions: [".grb", ".grib", ".grb1", ".grib1"] },
  { name: "GRIB edition 2", extensions: [".grb", ".grib", ".grb2", ".grib2"] },
  {
    name: "ICON native grid",
    extensions: [],
    note: "GRIB2 on DWD's triangular ICON grid, drawn with the grid's NetCDF file",
  },
  { name: "NetCDF 3 and NetCDF-4", extensions: [".nc", ".nc4", ".netcdf"] },
  { name: "HDF5", extensions: [".h5", ".hdf5", ".he5"] },
  { name: "GeoTIFF", extensions: [".tif", ".tiff"] },
  {
    name: "Zarr v2 and v3",
    extensions: [".zarr.zip"],
    note: "a zipped store, or a store folder opened with Fieldglass: Open Zarr Store…",
  },
];

/** Every ending in {@link SUPPORTED_FORMATS}, once each. */
export function supportedExtensions(): string[] {
  return [...new Set(SUPPORTED_FORMATS.flatMap((f) => f.extensions))];
}

/** The list as the file page shows it: one item per format, its endings
 *  after its name. */
export function supportedFormatsHtml(): string {
  const items = SUPPORTED_FORMATS.map((f) => {
    const endings = f.extensions.length > 0 ? ` <span class="endings">${escapeHtml(f.extensions.join(" "))}</span>` : "";
    const note = f.note ? ` <span class="format-note">(${escapeHtml(f.note)})</span>` : "";
    return `<li><span class="format-name">${escapeHtml(f.name)}</span>${endings}${note}</li>`;
  });
  return `<ul class="formats">${items.join("")}</ul>`;
}
