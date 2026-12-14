// The view a render panel saves (#1065): one versioned record, which the
// page writes with `setState` on every change and reads back when it is
// loaded again, and which the provider reads to open a panel again after a
// window reload. It is plain JSON and touches neither the page nor VS Code,
// so the provider, the page and plain mocha all use this one module.
//
// The record is shaped as the cross-host ViewSpec planned in #1528 is:
// `source` and `selection` say which field, and the other groups say how it
// is drawn. What belongs to this one page and would mean nothing to another
// (the drawer, the list's scroll, a picture kept over a refusal) is under
// `page`. Within a version, a key may be added, and a reader ignores keys it
// does not know. A record of a newer version is refused, with its version
// named, rather than read as this one.
//
// It indexes records by the group names below and by dimension names, into
// objects it builds itself. A map keyed by dimension names is written
// through `setKey`, so a dimension named `__proto__` is an own key like any
// other and never a prototype. So eslint-plugin-security's
// object-injection rule is off for the file.
/* eslint-disable security/detect-object-injection */

/** The record version this build writes and reads. */
export const VIEW_RECORD_VERSION = 1;

/** Where the field comes from. A tagged union from the start, so that a
 *  source that is not a file (an inline slice or a notebook kernel, #1078)
 *  can be added as a new `kind` without changing these. `uri` is the file's
 *  or the Zarr store directory's URI, as `vscode.Uri.toString()` writes it. */
export type ViewSource = { kind: "file"; uri: string } | { kind: "store"; uri: string };

/** A GRIB message's identity as the record keeps it: the fields of Rust's
 *  `MessageFingerprint`, as an object, never as one string. The fingerprint
 *  may gain a field in a patch (it gained `extensionOctets` in #994), so a
 *  saved one is compared with the file's on the fields both have
 *  ({@link sameFingerprint}): a view saved before a field was added still
 *  finds its message. */
export type SavedFingerprint = Record<string, unknown>;

/** Which field of the source is drawn.
 *
 *  A GRIB message is named by its identity (`key`, its
 *  {@link SavedFingerprint}) and by its index, which settles a tie between
 *  two messages of one identity.
 *  A variable is named by its name, and its slice by dimension name
 *  ({@link dimensionKeys}): the map's two axes (`y`, `x`) and the index on
 *  every dimension, the map's own included. */
export type ViewSelection =
  | { kind: "message"; index: number; key: SavedFingerprint | null }
  | { kind: "variable"; variable: string; y: string; x: string; indices: Record<string, number> };

/** A layer's toggle and style. */
export interface SavedLayer {
  on?: boolean;
  color?: string;
  /** Whether the user picked the color, so it does not follow the theme
   *  (#1340). */
  colorUserSet?: boolean;
  width?: string;
}

/** The controls drawer (#1054): open or put away, the sections the user
 *  closed, and the one last used. */
export interface DrawerState {
  open: boolean;
  closed: string[];
  last: string | null;
}

/** The editor's list of the file's contents (#1055): shown or put away, the
 *  sections closed, and how far it is scrolled. */
export interface InventoryState {
  open: boolean;
  closed: string[];
  scroll: number;
}

/** A picture kept on screen over a refusal (#1427): the page that drew it,
 *  the request that drew it, and the refusal said over it. Opaque here; the
 *  page reads it. */
export interface KeptRecord {
  page: number;
  request: unknown;
  refusal?: unknown;
}

/** The control values below are kept as the page's controls hold them,
 *  text included, so a field gets back exactly the text it showed. */
export interface ViewRecord {
  version: typeof VIEW_RECORD_VERSION;
  source?: ViewSource;
  selection?: ViewSelection;
  /** `chosen`: whether the user picked the colormap (#1972); a record
   *  without it was saved before a field could have colors of its own. */
  colormap?: { name?: string; reverse?: boolean; chosen?: boolean };
  scale?: { log?: boolean };
  /** The color range: automatic or manual, each end's whole value, the text
   *  each field showed (#1460), and which ends the page filled (#1475). */
  range?: {
    mode?: string;
    min?: string;
    max?: string;
    shown?: { min?: string; max?: string };
    filled?: { min?: boolean; max?: boolean };
  };
  /** The map target and how the image is laid on it. */
  projection?: {
    target?: string;
    centerLon?: string;
    centerLat?: string;
    polarPreset?: string;
    centralMeridian?: string;
    worldMeridian?: string;
    resampling?: string;
    flipY?: boolean;
  };
  /** The window on the map: the Bounds fields, as `range` keeps its ends. */
  camera?: {
    mode?: string;
    latMin?: string;
    latMax?: string;
    lonMin?: string;
    lonMax?: string;
    shown?: Record<string, string | undefined>;
    filled?: Record<string, boolean>;
  };
  overlays?: {
    layers?: Record<string, SavedLayer>;
    graticuleSpacing?: string;
    contours?: {
      on?: boolean;
      color?: string;
      colorUserSet?: boolean;
      width?: string;
      interval?: string;
      only?: boolean;
    };
    vectors?: {
      on?: boolean;
      /** The U component, by index and identity, as `v` (#1048). A view
       *  saved before it could be picked has none, and drew the map's own
       *  message as u. */
      u?: string;
      uKey?: SavedFingerprint;
      /** Whether the user picked the pair, rather than the page starting on
       *  it: a picked pair is kept when the page moves to another message on
       *  its grid (#1048). */
      picked?: boolean;
      /** The V component, by index and identity, as `compare.fieldB`. */
      v?: string;
      vKey?: SavedFingerprint;
      spacing?: string;
      color?: string;
      colorUserSet?: boolean;
      width?: string;
    };
  };
  /** A difference map: the operation, Field B by index and identity (#959),
   *  and Field B's held indices on a slice panel. */
  compare?: { op?: string; fieldB?: string; keyB?: SavedFingerprint; indicesB?: number[] };
  /** The axis animated, which only the user's pick sets, and how it plays. */
  animation?: { dim?: string; speed?: string; loop?: boolean };
  /** The zonal average and the line plot, with the line's axis. */
  plots?: { zonal?: boolean; line?: boolean; lineAxis?: string };
  /** This page's own state, which a panel opened from it does not take. */
  page?: {
    /** The Zarr store's own page, with its contents listed beside the map,
     *  rather than a panel opened from it. */
    viewer?: boolean;
    drawer?: DrawerState;
    inventory?: InventoryState;
    kept?: KeptRecord;
    /** The range playback stopped on, and the page number it was drawn
     *  under (#1227). */
    pausedRange?: number[];
    pausedPage?: number;
    focusAfterPick?: boolean;
  };
}

/** What a reader made of a saved state. */
export type ReadRecord =
  | { status: "read"; record: ViewRecord }
  | { status: "none" }
  /** Written by a newer build, whose meaning this one cannot know. */
  | { status: "newer"; version: number }
  /** Not a record: not an object, or a version that is not a whole number. */
  | { status: "malformed"; reason: string };

/** A variable as the readers here need it: its name and its dimensions'
 *  names, in order. */
export interface RecordVariable {
  index: number;
  name: string;
  dims: ReadonlyArray<{ name: string }>;
}

type Obj = Record<string, unknown>;

function isObj(v: unknown): v is Obj {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}
/** `v` when it is an object, else nothing: a group of the wrong type is left
 *  out, as an unknown key is. */
function group<T>(v: unknown): T | undefined {
  return isObj(v) ? (v as T) : undefined;
}
function str(v: unknown): string | undefined {
  return typeof v === "string" ? v : undefined;
}
function bool(v: unknown): boolean | undefined {
  return typeof v === "boolean" ? v : undefined;
}
/** Set `key` on `o` as an own property, whatever the key: assigning
 *  `o["__proto__"]` would set the prototype instead, or do nothing. */
function setKey(o: Record<string, number>, key: string, value: number): void {
  Object.defineProperty(o, key, { value, enumerable: true, writable: true, configurable: true });
}
function isIndex(v: unknown): v is number {
  return typeof v === "number" && Number.isInteger(v) && v >= 0;
}
/** Drop the keys whose value is `undefined`, so a record compares and
 *  serializes the same whichever way it was built. */
function pruned<T extends object>(o: T): T | undefined {
  const out: Obj = {};
  for (const [k, v] of Object.entries(o)) if (v !== undefined) out[k] = v;
  return Object.keys(out).length > 0 ? (out as T) : undefined;
}

/** The identity in `v`: an object of at least one field. A string is
 *  read as the JSON of one, as a state saved before #1065 kept Field B's
 *  and V's and as the page keeps an option's. Anything else is none. */
export function readFingerprint(v: unknown): SavedFingerprint | undefined {
  let o = v;
  if (typeof v === "string") {
    try {
      o = JSON.parse(v);
    } catch {
      return undefined;
    }
  }
  if (!isObj(o) || Object.keys(o).length === 0) return undefined;
  const out: SavedFingerprint = {};
  for (const [k, x] of Object.entries(o)) {
    Object.defineProperty(out, k, { value: x, enumerable: true, writable: true, configurable: true });
  }
  return out;
}

/** Whether `saved` is the identity of the message whose fingerprint is
 *  `current`: equal on every field both have, and with at least one field
 *  in common. A field only one side has is not compared, so a fingerprint
 *  that gained a field since the view was saved still matches, and the
 *  fields both have still keep two messages apart. */
export function sameFingerprint(saved: SavedFingerprint, current: unknown): boolean {
  const now = readFingerprint(current);
  if (!now) return false;
  let shared = 0;
  for (const [k, v] of Object.entries(saved)) {
    if (!Object.prototype.hasOwnProperty.call(now, k)) continue;
    if (JSON.stringify(v) !== JSON.stringify(now[k])) return false;
    shared += 1;
  }
  return shared > 0;
}

/** The source in `v`, or nothing when it is not one this build knows. */
export function readSource(v: unknown): ViewSource | undefined {
  if (!isObj(v) || typeof v.uri !== "string" || v.uri === "") return undefined;
  if (v.kind === "file" || v.kind === "store") return { kind: v.kind, uri: v.uri };
  return undefined;
}

/** The selection in `v`, or nothing when it is not a well-formed one. */
export function readSelection(v: unknown): ViewSelection | undefined {
  if (!isObj(v)) return undefined;
  if (v.kind === "message") {
    if (!isIndex(v.index)) return undefined;
    return { kind: "message", index: v.index, key: readFingerprint(v.key) ?? null };
  }
  if (v.kind === "variable") {
    if (typeof v.variable !== "string" || typeof v.y !== "string" || typeof v.x !== "string") return undefined;
    if (!isObj(v.indices)) return undefined;
    const indices: Record<string, number> = {};
    for (const [k, n] of Object.entries(v.indices)) {
      if (!isIndex(n)) return undefined;
      setKey(indices, k, n);
    }
    return { kind: "variable", variable: v.variable, y: v.y, x: v.x, indices };
  }
  return undefined;
}

/** Read a saved state as a record of this version.
 *
 *  A state with no `version` was saved by a build before #1065, with every
 *  control at the top level; it is read into the groups here, so a panel
 *  restored after an upgrade keeps its view. `variables` names the slice of
 *  such a state, which held it by position; without them a slice is left
 *  out. A group of the wrong type is left out, as an unknown key is: the
 *  page then keeps that control's default. */
export function readViewRecord(raw: unknown, variables?: readonly RecordVariable[]): ReadRecord {
  if (raw === undefined || raw === null) return { status: "none" };
  if (!isObj(raw)) return { status: "malformed", reason: "the saved view is not an object" };
  if (!("version" in raw)) return { status: "read", record: fromLegacy(raw, variables) };
  const version = raw.version;
  if (typeof version !== "number" || !Number.isInteger(version) || version < 1) {
    return { status: "malformed", reason: `the saved view's version ${JSON.stringify(version)} is not a version` };
  }
  if (version > VIEW_RECORD_VERSION) return { status: "newer", version };
  const record: ViewRecord = { version: VIEW_RECORD_VERSION };
  const source = readSource(raw.source);
  if (source) record.source = source;
  const selection = readSelection(raw.selection);
  if (selection) record.selection = selection;
  for (const k of ["colormap", "scale", "range", "projection", "camera", "overlays", "compare", "animation", "plots", "page"] as const) {
    const g = group<object>(raw[k]);
    if (g) (record as unknown as Obj)[k] = g;
  }
  return { status: "read", record };
}

/** The names a selection keys `variable`'s dimensions by, in order: each
 *  dimension's own name, and for a dimension a variable uses more than once
 *  (a covariance matrix's `(x, x)`), `name#2`, `name#3` for its later uses,
 *  so each position has a name of its own. */
export function dimensionKeys(variable: RecordVariable): string[] {
  const seen = new Map<string, number>();
  return variable.dims.map((d) => {
    const n = (seen.get(d.name) ?? 0) + 1;
    seen.set(d.name, n);
    return n === 1 ? d.name : `${d.name}#${n}`;
  });
}

/** The selection of slice `spec` of `variable`, by name. `null` when an
 *  axis or the held indices do not fit the variable's dimensions. */
export function sliceSelection(
  variable: RecordVariable,
  spec: { yDim: number; xDim: number; sliceIndices: readonly number[] },
): ViewSelection | null {
  const names = dimensionKeys(variable);
  const y = names[spec.yDim];
  const x = names[spec.xDim];
  if (y === undefined || x === undefined || spec.yDim === spec.xDim) return null;
  if (spec.sliceIndices.length !== names.length || !spec.sliceIndices.every(isIndex)) return null;
  const indices: Record<string, number> = {};
  names.forEach((n, i) => {
    setKey(indices, n, spec.sliceIndices[i]);
  });
  return { kind: "variable", variable: variable.name, y, x, indices };
}

/** The slice of `variable` that `selection` names, by position: the map's
 *  axes found by name, and each held index read by its dimension's name. A
 *  dimension the selection does not name is held at 0. `null` when the
 *  selection is another variable's, names an axis `variable` does not have,
 *  or names one axis twice. Indices are not clamped here; the page clamps
 *  them to each dimension's length. */
export function sliceFromSelection(
  variable: RecordVariable,
  selection: ViewSelection,
): { yDim: number; xDim: number; sliceIndices: number[] } | null {
  if (selection.kind !== "variable" || selection.variable !== variable.name) return null;
  const names = dimensionKeys(variable);
  const yDim = names.indexOf(selection.y);
  const xDim = names.indexOf(selection.x);
  if (yDim < 0 || xDim < 0 || yDim === xDim) return null;
  const sliceIndices = names.map((n) => (Object.prototype.hasOwnProperty.call(selection.indices, n) ? selection.indices[n] : 0));
  return { yDim, xDim, sliceIndices };
}

/** The part of a record another panel may start from (#1055): everything
 *  but `page`, which is this page's own. */
export function shareableView(record: ViewRecord): ViewRecord {
  const out = { ...record };
  delete out.page;
  return out;
}

/** A state saved before #1065, read into this version's groups. Its keys
 *  were the controls' own, at the top level. */
function fromLegacy(s: Obj, variables?: readonly RecordVariable[]): ViewRecord {
  const rec = group<Obj>;
  const layers = group<Record<string, SavedLayer>>(s.layers);
  const shown = rec(s.rangeShown);
  const filled = rec(s.rangeFilled);
  const record: ViewRecord = {
    version: VIEW_RECORD_VERSION,
    colormap: pruned({ name: str(s.colormap), reverse: bool(s.reverseColormap) }),
    scale: pruned({ log: bool(s.scaleLog) }),
    range: pruned({
      mode: str(s.rangeMode),
      min: str(s.rangeMin),
      max: str(s.rangeMax),
      shown: shown ? pruned({ min: str(shown.min), max: str(shown.max) }) : undefined,
      filled: filled ? pruned({ min: bool(filled.min), max: bool(filled.max) }) : undefined,
    }),
    projection: pruned({
      target: str(s.projection),
      centerLon: str(s.centerLon),
      centerLat: str(s.centerLat),
      polarPreset: str(s.polarPreset),
      centralMeridian: str(s.centralMeridian),
      worldMeridian: str(s.worldMeridian),
      resampling: str(s.resampling),
      flipY: bool(s.flipY),
    }),
    camera: pruned({
      mode: str(s.boundsMode),
      latMin: str(s.boundsLatMin),
      latMax: str(s.boundsLatMax),
      lonMin: str(s.boundsLonMin),
      lonMax: str(s.boundsLonMax),
      shown: group<Record<string, string | undefined>>(s.boundsShown),
      filled: group<Record<string, boolean>>(s.boundsFilled),
    }),
    overlays: pruned({
      layers,
      graticuleSpacing: str(s.graticuleSpacing),
      contours: pruned({
        on: bool(s.contours),
        color: str(s.contourColor),
        colorUserSet: bool(s.contourColorUserSet),
        width: str(s.contourWidth),
        interval: str(s.contourInterval),
        only: bool(s.contoursOnly),
      }),
      vectors: pruned({
        on: bool(s.vectors),
        v: str(s.vectorFieldV),
        vKey: readFingerprint(s.vectorKeyV),
        spacing: str(s.vectorSpacing),
        color: str(s.vectorColor),
        colorUserSet: bool(s.vectorColorUserSet),
        width: str(s.vectorWidth),
      }),
    }),
    compare: pruned({
      op: str(s.compareOp),
      fieldB: str(s.compareFieldB),
      keyB: readFingerprint(s.compareKeyB),
      indicesB: Array.isArray(s.compareIndices) && s.compareIndices.every(isIndex) ? (s.compareIndices as number[]) : undefined,
    }),
    animation: pruned({ dim: str(s.animateDim), speed: str(s.animSpeed), loop: bool(s.animLoop) }),
    plots: pruned({ zonal: bool(s.zonal), line: bool(s.linePlot), lineAxis: str(s.lineAxis) }),
    page: pruned({
      drawer: group<DrawerState>(s.drawer),
      inventory: group<InventoryState>(s.inventory),
      kept: group<KeptRecord>(s.kept),
      pausedRange: Array.isArray(s.pausedRange) ? (s.pausedRange as number[]) : undefined,
      pausedPage: typeof s.pausedPage === "number" ? s.pausedPage : undefined,
      focusAfterPick: bool(s.focusAfterPick),
    }),
  };
  // The slice was held by position, with the variable's name beside it
  // (#839); a name is read by name, as the page read it.
  const slice = rec(s.slice);
  if (slice && variables) {
    const v = typeof s.sliceName === "string"
      ? variables.find((x) => x.name === s.sliceName)
      : variables.find((x) => x.index === slice.variableIndex);
    const indices = slice.sliceIndices;
    if (v && isIndex(slice.yDim) && isIndex(slice.xDim) && Array.isArray(indices) && indices.every(isIndex)) {
      const sel = sliceSelection(v, { yDim: slice.yDim, xDim: slice.xDim, sliceIndices: indices as number[] });
      if (sel) record.selection = sel;
    }
  }
  return pruned(record) as ViewRecord;
}
