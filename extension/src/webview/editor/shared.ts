// The file page's logic that does not touch the page (#1809). The page script
// imports it, and so does the extension host, which tests it; both run the
// same function. Nothing here may touch the DOM or Node.

import type { MessageListing } from "../../api.generated";

/** What the dormant P1 edit box shows after an edit re-lists the file: the
 *  raw octet the edit writes, or `null` to leave the box alone where a
 *  one-octet edit means nothing. Never `forecastHours`, which is normalized:
 *  under a 3-hourly unit it reads 12 for a P1 of 4, and saving the refreshed
 *  box untouched tripled the lead. */
export function refreshedP1Value(m: Pick<MessageListing, "identification">): string | null {
  const id = m.identification;
  switch (id.edition) {
    case "grib1":
      return id.p1Octet != null ? String(id.p1Octet) : null;
    case "grib2":
      // Edition 2 has no P1 octet (#773).
      return null;
    default: {
      const unreachable: never = id;
      void unreachable;
      return null;
    }
  }
}

/** What the provider tells the file page it wrote (#1809), in the page's
 *  data block. */
export interface EditorPageData {
  /** The number the provider wrote this page under (#1217). */
  page: number;
  /** Whether the P1 edit boxes send edits; false at every call site. */
  editable: boolean;
}
