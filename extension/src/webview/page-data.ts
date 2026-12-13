// What a page's script is told by the provider that wrote it (#1809).
//
// The provider writes it into the page as JSON (`pageScriptTags` in html.ts),
// ahead of the script that reads it. The script itself is a file of the
// extension's, the same for every page, so this is how one page's script
// learns its own page number, field, and the like.

/** The id of the JSON block a page's data is written in. */
export const PAGE_DATA_ID = "fieldglass-page-data";

/** The data the provider wrote into this page. Run in the page only. */
export function readPageData<T>(): T {
  const block = document.getElementById(PAGE_DATA_ID);
  if (!block || block.textContent === null) throw new Error("the page has no data block");
  return JSON.parse(block.textContent) as T;
}
