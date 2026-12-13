// The render panel's requests and the answers it waits for (#1810).
//
// The page asks the host for a render, and for the overlay, the contours and
// the arrows drawn over it, the value at a clicked cell, and the line plot.
// The host answers off its own thread, in the order the work finishes, so an
// answer can arrive after a newer request of its kind, or after the page has
// moved on from what it asked about. Each kind is a `Channel`: every request
// carries the id `ask` hands out, the host echoes it, and `accept` takes only
// the answer to the last request. `Channels` holds them all, and names once
// which of them a change of picture invalidates.
//
// The ids of one page start at a random point (`firstId`). A tab switch loads
// the page again from its HTML, and the host still posts the answers to what
// the page before it asked; counted from 1 on both pages, the old page's ids
// would name the new page's requests.
//
// Nothing here may touch the DOM or VS Code: `npm run test:unit` tests it in
// plain mocha.

/** A message that may carry the id of the request it answers. */
export interface Numbered {
  seq?: unknown;
}

/** How a channel reads its answers. */
export interface ChannelOptions {
  /** Whether an answer that carries no id is taken as the answer to the
   *  latest request. The host draws on its own at times, with no request
   *  to name: only the render channel takes those. */
  unnumberedIsLatest?: boolean;
  /** How many requests' records `ask` keeps, oldest dropped first. */
  keep?: number;
}

/** One kind of request: the id of the latest, and whether it is answered. A
 *  record of what was asked can be kept with each id, for the answer to read
 *  back (`record`, `take`). */
export class Channel<T = never> {
  private lastId: number;
  // The id of the request last answered, or the last id when the request
  // was canceled: less than lastId while the latest is on its way.
  private answeredId: number;
  private readonly records = new Map<number, T>();

  constructor(
    first: number,
    private readonly options: ChannelOptions = {},
  ) {
    this.lastId = first;
    this.answeredId = first;
  }

  /** A new request: its id, now the only id whose answer `accept` takes.
   *  `record` is kept under the id until the answer `take`s it. */
  ask(record?: T): number {
    this.lastId += 1;
    if (record !== undefined) {
      this.records.set(this.lastId, record);
      const keep = this.options.keep ?? Infinity;
      while (this.records.size > keep) this.records.delete(this.records.keys().next().value!);
    }
    return this.lastId;
  }

  /** Whether `msg` answers the latest request. Changes nothing. */
  isLatest(msg: Numbered | null | undefined): boolean {
    const seq = msg ? msg.seq : undefined;
    if (typeof seq !== "number") return this.options.unnumberedIsLatest === true;
    return seq === this.lastId;
  }

  /** Take `msg` if it answers the latest request, which is then no longer
   *  pending. False for an answer to an older or canceled request, which
   *  the caller drops. */
  accept(msg: Numbered | null | undefined): boolean {
    if (!this.isLatest(msg)) return false;
    this.answeredId = this.lastId;
    return true;
  }

  /** Stop waiting: an answer to any request asked so far is dropped. */
  cancel(): void {
    this.lastId += 1;
    this.answeredId = this.lastId;
  }

  /** Whether the latest request is still unanswered and not canceled. */
  pending(): boolean {
    return this.answeredId < this.lastId;
  }

  /** The id of the latest request, or of the last cancel. */
  last(): number {
    return this.lastId;
  }

  /** The record kept for the request `msg` answers, if the page asked it. */
  record(msg: Numbered | null | undefined): T | undefined {
    const seq = msg ? msg.seq : undefined;
    return typeof seq === "number" ? this.records.get(seq) : undefined;
  }

  /** As `record`, and forget it. */
  take(msg: Numbered | null | undefined): T | undefined {
    const found = this.record(msg);
    if (found !== undefined) this.records.delete(msg!.seq as number);
    return found;
  }
}

/** What leaves answers on their way about something no longer shown.
 *  - `scene`: a new picture is drawn (another field, slice, projection or
 *    grid), so the readout and the line plot of a cell of the old one go.
 *  - `cleared`: the picture goes and nothing replaces it yet (a file that
 *    changed under the panel, a variable or message gone, nothing to draw),
 *    so everything drawn over it goes too. */
export type Scope = "scene" | "cleared";

/** The request kinds each scope drops, named once. */
export const SCOPES: ReadonlyMap<Scope, readonly LayerKind[]> = new Map<Scope, readonly LayerKind[]>([
  ["scene", ["probe", "line"]],
  ["cleared", ["overlay", "contour", "vector", "probe", "line"]],
]);

/** Every kind but the render: what is asked about the picture on screen. */
export type LayerKind = "overlay" | "contour" | "vector" | "probe" | "line";

/** The lines drawn over the picture, which an Export PNG waits for. */
const LINES: readonly LayerKind[] = ["overlay", "contour", "vector"];

/** How many render requests' records the page keeps (`Channel.ask`). */
export const RENDER_RECORDS = 64;

/** Where a page's ids start: random, so no two pages' ids meet (see the top
 *  of this file). Below 2^52, which leaves 2^52 ids above it before a number
 *  loses integer precision. */
export function firstId(): number {
  const words = new Uint32Array(2);
  globalThis.crypto.getRandomValues(words);
  return (words[0] & 0xfffff) * 0x1_0000_0000 + words[1];
}

/** The page's channels, one per kind. `R` is what a render request keeps. */
export class Channels<R> {
  /** `ready` and `rerenderRequest`. An unnumbered answer is the host's own
   *  render, and counts as the latest. */
  readonly render: Channel<R>;
  /** `overlayRequest` (coastlines, graticule). */
  readonly overlay: Channel;
  /** `contourRequest`. */
  readonly contour: Channel;
  /** `vectorRequest`. */
  readonly vector: Channel;
  /** `probeRequest`, a click's readout. */
  readonly probe: Channel;
  /** `lineRequest` and `zonalRequest`: one plot, so one channel. */
  readonly line: Channel;
  // The channels above but the render's, by kind, for SCOPES and LINES.
  private readonly kinds: ReadonlyMap<LayerKind, Channel>;

  constructor(first: number) {
    this.render = new Channel<R>(first, { unnumberedIsLatest: true, keep: RENDER_RECORDS });
    this.overlay = new Channel(first);
    this.contour = new Channel(first);
    this.vector = new Channel(first);
    this.probe = new Channel(first);
    this.line = new Channel(first);
    this.kinds = new Map<LayerKind, Channel>([
      ["overlay", this.overlay],
      ["contour", this.contour],
      ["vector", this.vector],
      ["probe", this.probe],
      ["line", this.line],
    ]);
  }

  /** Drop every answer on its way that `scope` leaves about nothing shown. */
  invalidate(scope: Scope): void {
    for (const kind of SCOPES.get(scope) ?? []) this.kinds.get(kind)!.cancel();
  }

  /** Whether a line layer drawn over the picture is still on its way: an
   *  Export PNG waits for it (#1379). A layer turned off, or replaced by a
   *  newer request, no longer counts. */
  linesPending(): boolean {
    return LINES.some((kind) => this.kinds.get(kind)!.pending());
  }

  /** Whether the latest render or a line over it is on its way. */
  drawing(): boolean {
    return this.render.pending() || this.linesPending();
  }
}
