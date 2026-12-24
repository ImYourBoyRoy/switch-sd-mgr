// ./src/api/dataStore.ts
/**
 * The one small cache every screen reads through (no dependency). An answer is kept under a key that says what it is (`care|card:SWITCHTEST|false`), which card it
 * belongs to and which slice of the picture it is (care status, the games, the health report, the library, ...), and stays until
 * (a) the person presses a Look again / Check again button (`force`), (b) the app itself changed the card or the library (`invalidate` with exactly the affected
 * slices), (c) the card was plugged in or taken out, or (d) it is older than its `maxAgeMs` (a safety net, not a refresh rhythm).
 *
 * - Two screens asking for the same thing at the same time share one request (in-flight de-duplication); a request is never cancelled, so the engine's one-operation
 *   lock is never left busy by a screen that went away.
 * - An answer that was asked for before an invalidation is returned to its caller but never stored, so a change can never be hidden behind an older read.
 * - Nothing here talks to the engine: callers give it the function that does (`cachedApi.ts`).
 */

/** The parts of the picture that are read and invalidated separately. */
export type Slice = "care" | "facts" | "games" | "space" | "health" | "firmware" | "plan" | "library" | "folders" | "queue" | "boot" | "own" | "backups" | "undo" | "emummc";

export interface Entry<T = unknown> {
  value: T;
  /** When it was read (ms since the epoch). */
  at: number;
  card: string | null;
  slice: Slice;
}

export interface Spec {
  key: string;
  /** The card the answer belongs to (a normalised card key), or null when it belongs to the computer (the folders, the waiting list). */
  card: string | null;
  slice: Slice;
  /** Older than this it is read again; `Infinity` keeps it until it is invalidated. */
  maxAgeMs: number;
  /** Read it again whatever is stored (the person pressed the button). */
  force?: boolean;
}

export type StoreEvent = { type: "put" | "invalidate"; card: string | null | undefined; slices: Slice[] | undefined };

export interface Stats {
  /** Answers served from what was stored. */
  hits: number;
  /** Reads that went to the engine. */
  loads: number;
  /** Requests that joined a read already going on. */
  joined: number;
}

export interface DataStore {
  read<T>(spec: Spec, load: () => Promise<T>): Promise<T>;
  /** What is stored under the key and still young enough, or undefined (no read is started). */
  fresh<T>(key: string, maxAgeMs: number): Entry<T> | undefined;
  /** When something was stored, whatever its age. */
  peekEntry<T>(key: string): Entry<T> | undefined;
  /** Forgets the matching answers. `card` undefined: every card (and the computer's); `card` null: only what belongs to the computer; `slices` undefined: every slice. */
  invalidate(match: { card?: string | null; slices?: readonly Slice[] }): void;
  subscribe(listener: (event: StoreEvent) => void): () => void;
  stats(): Stats;
  /** Tells the store which cards are attached now: a card that appeared, vanished or changed identity loses everything it had stored. */
  noteCards(cards: ReadonlyArray<{ id: string; signature: string }>): void;
  clear(): void;
}

const MAX_ENTRIES = 400;

export function createDataStore(now: () => number = Date.now): DataStore {
  const entries = new Map<string, Entry>();
  const pending = new Map<string, { promise: Promise<unknown>; card: string | null; slice: Slice }>();
  const listeners = new Set<(event: StoreEvent) => void>();
  const counters: Stats = { hits: 0, loads: 0, joined: 0 };
  let cardsSeen: Map<string, string> | null = null;

  const emit = (event: StoreEvent) => listeners.forEach((listener) => listener(event));
  const matches = (item: { card: string | null; slice: Slice }, match: { card?: string | null; slices?: readonly Slice[] }) => (match.card === undefined || item.card === match.card) && (!match.slices || match.slices.includes(item.slice));

  const evict = () => {
    if (entries.size <= MAX_ENTRIES) return;
    const oldest = [...entries.entries()].sort((a, b) => a[1].at - b[1].at).slice(0, entries.size - MAX_ENTRIES + 40);
    for (const [key] of oldest) entries.delete(key);
  };

  const store: DataStore = {
    read<T>(spec: Spec, load: () => Promise<T>): Promise<T> {
      if (!spec.force) {
        const hit = entries.get(spec.key);
        if (hit && now() - hit.at < spec.maxAgeMs) {
          counters.hits += 1;
          return Promise.resolve(hit.value as T);
        }
        const running = pending.get(spec.key);
        if (running) {
          counters.joined += 1;
          return running.promise as Promise<T>;
        }
      }
      counters.loads += 1;
      const mine: { promise: Promise<unknown>; card: string | null; slice: Slice } = { promise: Promise.resolve(), card: spec.card, slice: spec.slice };
      mine.promise = load().then(
        (value) => {
          // Stored only when nothing was invalidated (or asked for again) while it was being read.
          if (pending.get(spec.key) === mine) {
            pending.delete(spec.key);
            entries.set(spec.key, { value, at: now(), card: spec.card, slice: spec.slice });
            evict();
            emit({ type: "put", card: spec.card, slices: [spec.slice] });
          }
          return value;
        },
        (error: unknown) => {
          if (pending.get(spec.key) === mine) pending.delete(spec.key);
          throw error;
        },
      );
      pending.set(spec.key, mine);
      return mine.promise as Promise<T>;
    },

    fresh<T>(key: string, maxAgeMs: number): Entry<T> | undefined {
      const hit = entries.get(key);
      return hit && now() - hit.at < maxAgeMs ? (hit as Entry<T>) : undefined;
    },

    peekEntry<T>(key: string): Entry<T> | undefined {
      return entries.get(key) as Entry<T> | undefined;
    },

    invalidate(match) {
      const slices = new Set<Slice>();
      for (const [key, entry] of entries) {
        if (!matches(entry, match)) continue;
        entries.delete(key);
        slices.add(entry.slice);
      }
      for (const [key, item] of pending) {
        if (!matches(item, match)) continue;
        pending.delete(key);
        slices.add(item.slice);
      }
      emit({ type: "invalidate", card: match.card, slices: match.slices ? [...match.slices] : [...slices] });
    },

    subscribe(listener) {
      listeners.add(listener);
      return () => void listeners.delete(listener);
    },

    stats: () => ({ ...counters }),

    noteCards(cards) {
      const next = new Map(cards.map((c) => [c.id, c.signature]));
      const before = cardsSeen;
      cardsSeen = next;
      if (!before) return;
      for (const [id, signature] of next) if (before.get(id) !== signature) store.invalidate({ card: id });
      for (const id of before.keys()) if (!next.has(id)) store.invalidate({ card: id });
    },

    clear() {
      entries.clear();
      pending.clear();
      emit({ type: "invalidate", card: undefined, slices: undefined });
    },
  };
  return store;
}
