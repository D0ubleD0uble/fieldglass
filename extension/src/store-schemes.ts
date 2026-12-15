// The URI schemes a Zarr store folder is opened from (#2133), apart from
// `provider.ts` so a plain-mocha test can read them without loading `vscode`.

/** The schemes the extension host is given for a store folder: `file` only,
 *  as a store is opened by its path. In a Remote-SSH, WSL or Dev Container
 *  window the extension host runs on the remote and sees the remote's folders
 *  as `file:`, so `file:` already covers them. VS Code evaluates the Explorer
 *  menu's `when` clause in the window's UI, which names the same folder
 *  `vscode-remote:`, so {@link STORE_MENU_SCHEMES} is wider. */
export const STORE_SCHEMES: readonly string[] = ["file"];

/** The schemes the `when` clause of the Explorer entry for a store folder
 *  accepts: the extension host's, plus the UI's name for a remote folder. */
export const STORE_MENU_SCHEMES: readonly string[] = [...STORE_SCHEMES, "vscode-remote"];
