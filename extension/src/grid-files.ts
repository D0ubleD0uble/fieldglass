// The grid files the extension remembers for ICON fields (#1987, ADR-0019
// D2 step 3 and D5).
//
// An ICON field names its grid and leaves the cell positions to other files:
// DWD's CLAT and CLON, or the grid's NetCDF file. When the user chooses those
// files, the extension remembers them for the grid, so the next field on it
// opens drawn. They are kept in one JSON file under the extension's
// `globalStorageUri`, which the Forget Remembered Grid Files command deletes.
// Only paths are kept, never a copy of any coordinates.
//
// The session decides whether a file fits a field; this file only says which
// files were chosen for which grid. A remembered file that no longer fits is
// forgotten by the caller.
//
// No `vscode` here: the unit tests run this file in plain Node.

import * as fs from "fs";
import * as path from "path";

import type { UnstructuredGridInfo } from "./api.generated";

/** The name of the file the associations are kept in, inside the folder the
 *  store is given. */
export const GRID_FILES_NAME = "grid-files.json";

/** The key a grid is remembered under: all four numbers a field and its
 *  coordinates are matched on (ADR-0019 D3), so the edge midpoints of a mesh
 *  (reference 3) never take the files chosen for its cell centers
 *  (reference 1). */
export function gridKey(g: Pick<UnstructuredGridInfo, "uuid" | "numberOfGridUsed" | "numberOfGridInReference" | "points">): string {
  return `${g.uuid}/${g.numberOfGridUsed}/${g.numberOfGridInReference}/${g.points}`;
}

/** What the file on disk holds, read. `damaged` when it is there and is not
 *  a store this version wrote; it is then read as empty and written over on
 *  the next change. */
interface Read {
  grids: Map<string, string[]>;
  damaged: boolean;
}

/** The associations from a grid to the files chosen for it, kept in
 *  `folder`. Every call reads the file again, so two windows that share the
 *  folder see each other's changes. */
export class RememberedGridFiles {
  constructor(private readonly folder: string) {}

  /** The file the associations are kept in. */
  get file(): string {
    return path.join(this.folder, GRID_FILES_NAME);
  }

  /** Every association, and whether the file was damaged. */
  read(): Read {
    let text: string;
    try {
      text = fs.readFileSync(this.file, "utf8");
    } catch {
      // Not there yet: nothing remembered.
      return { grids: new Map(), damaged: false };
    }
    const grids = new Map<string, string[]>();
    let parsed: unknown;
    try {
      parsed = JSON.parse(text);
    } catch {
      return { grids, damaged: true };
    }
    const stored = (parsed as { version?: unknown; grids?: unknown } | null) ?? null;
    if (stored === null || typeof stored !== "object" || stored.version !== 1
      || typeof stored.grids !== "object" || stored.grids === null || Array.isArray(stored.grids)) {
      return { grids, damaged: true };
    }
    let damaged = false;
    for (const [key, files] of Object.entries(stored.grids as Record<string, unknown>)) {
      if (Array.isArray(files) && files.length > 0 && files.every((f) => typeof f === "string" && path.isAbsolute(f))) {
        grids.set(key, files as string[]);
      } else {
        damaged = true;
      }
    }
    return { grids, damaged };
  }

  /** The files chosen for the grid `key`, or `undefined`. */
  get(key: string): string[] | undefined {
    return this.read().grids.get(key);
  }

  /** Remember `files` for the grid `key`, in place of any before. */
  remember(key: string, files: readonly string[]): void {
    const { grids } = this.read();
    grids.set(key, [...files]);
    this.write(grids);
  }

  /** Forget the grid `key`. */
  forget(key: string): void {
    const { grids } = this.read();
    if (!grids.delete(key)) return;
    this.write(grids);
  }

  /** Forget every grid; how many there were. */
  clear(): number {
    const { grids } = this.read();
    try {
      fs.rmSync(this.file, { force: true });
    } catch {
      // Already gone.
    }
    return grids.size;
  }

  private write(grids: Map<string, string[]>): void {
    fs.mkdirSync(this.folder, { recursive: true });
    const body = { version: 1, grids: Object.fromEntries([...grids].sort(([a], [b]) => a.localeCompare(b))) };
    // Written whole beside it and moved over it, so a window that reads
    // meanwhile reads the old file or the new one, never half of one.
    const partial = `${this.file}.${process.pid}.tmp`;
    fs.writeFileSync(partial, JSON.stringify(body, null, 2));
    fs.renameSync(partial, this.file);
  }
}
