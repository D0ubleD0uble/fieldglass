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

/** What the file on disk holds, read.
 *
 *  `damaged` when it is there and is no store at all (not JSON, not an
 *  object, no `grids`): it is read as empty. An entry that is not a list of
 *  absolute paths is dropped on its own, and the rest kept. `newer` when its
 *  `version` is past this release's, as a later release might
 *  write: it is left alone, and this window remembers in memory only. */
interface Read {
  grids: Map<string, string[]>;
  damaged: boolean;
  newer: boolean;
}

/** The associations from a grid to the files chosen for it, kept in
 *  `folder`. Every call reads the file again, so two windows that share the
 *  folder see each other's changes. */
export class RememberedGridFiles {
  /** What this window remembers when the file is a later release's, which
   *  is never written over. */
  private memory: Map<string, string[]> | null = null;

  constructor(private readonly folder: string) {}

  /** The file the associations are kept in. */
  get file(): string {
    return path.join(this.folder, GRID_FILES_NAME);
  }

  /** Every association, whether the file was damaged, and whether it is a
   *  later release's. */
  read(): Read {
    if (this.memory) return { grids: new Map(this.memory), damaged: false, newer: true };
    let text: string;
    try {
      text = fs.readFileSync(this.file, "utf8");
    } catch {
      // Not there yet: nothing remembered.
      return { grids: new Map(), damaged: false, newer: false };
    }
    const grids = new Map<string, string[]>();
    const damaged = { grids, damaged: true, newer: false };
    let parsed: unknown;
    try {
      parsed = JSON.parse(text);
    } catch {
      return damaged;
    }
    const stored = (parsed as { version?: unknown; grids?: unknown } | null) ?? null;
    if (stored === null || typeof stored !== "object" || Array.isArray(stored)) return damaged;
    // Only a version past this one is a later release's; 0, -1 or any other
    // number is a bad store, as below.
    if (typeof stored.version === "number" && stored.version > 1) {
      this.memory = new Map();
      return { grids, damaged: false, newer: true };
    }
    if (stored.version !== 1 || typeof stored.grids !== "object" || stored.grids === null || Array.isArray(stored.grids)) {
      return damaged;
    }
    for (const [key, files] of Object.entries(stored.grids as Record<string, unknown>)) {
      if (Array.isArray(files) && files.length > 0 && files.every((f) => typeof f === "string" && path.isAbsolute(f))) {
        grids.set(key, files as string[]);
      }
    }
    return { grids, damaged: false, newer: false };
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

  /** Forget every grid; how many there were. A later release's file is left
   *  as it is: only what this window remembered is forgotten. */
  clear(): number {
    const { grids } = this.read();
    if (this.memory) {
      this.memory = new Map();
      return grids.size;
    }
    try {
      fs.rmSync(this.file, { force: true });
    } catch {
      // Already gone.
    }
    return grids.size;
  }

  private write(grids: Map<string, string[]>): void {
    if (this.memory) {
      this.memory = new Map(grids);
      return;
    }
    fs.mkdirSync(this.folder, { recursive: true });
    const body = { version: 1, grids: Object.fromEntries([...grids].sort(([a], [b]) => a.localeCompare(b))) };
    // Written whole beside it and moved over it, so a window that reads
    // meanwhile reads the old file or the new one, never half of one.
    const partial = `${this.file}.${process.pid}.tmp`;
    fs.writeFileSync(partial, JSON.stringify(body, null, 2));
    fs.renameSync(partial, this.file);
  }
}
