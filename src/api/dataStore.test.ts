// ./src/api/dataStore.test.ts
/** The shared store: one read for many askers, freshness with an injected clock, exact invalidation, no stale answer stored after a change, and cards appearing or vanishing. */
import { describe, expect, it } from "vitest";
import { createDataStore } from "./dataStore";
import type { Spec } from "./dataStore";

const spec = (key: string, extra: Partial<Spec> = {}): Spec => ({ key, card: "card:a", slice: "games", maxAgeMs: 1000, ...extra });
function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (error: unknown) => void;
  const promise = new Promise<T>((ok, no) => {
    resolve = ok;
    reject = no;
  });
  return { promise, resolve, reject };
}

describe("the data store", () => {
  it("serves a stored answer without reading again, and counts it", async () => {
    const store = createDataStore();
    let reads = 0;
    const load = async () => ++reads;
    expect(await store.read(spec("k"), load)).toBe(1);
    expect(await store.read(spec("k"), load)).toBe(1);
    expect(await store.read(spec("k"), load)).toBe(1);
    expect(reads).toBe(1);
    expect(store.stats()).toEqual({ hits: 2, loads: 1, joined: 0 });
  });

  it("shares one read between askers that arrive while it is going on (de-duplication)", async () => {
    const store = createDataStore();
    const gate = deferred<string>();
    let reads = 0;
    const load = () => {
      reads += 1;
      return gate.promise;
    };
    const first = store.read(spec("k"), load);
    const second = store.read(spec("k"), load);
    gate.resolve("answer");
    expect(await Promise.all([first, second])).toEqual(["answer", "answer"]);
    expect(reads).toBe(1);
    expect(store.stats().joined).toBe(1);
  });

  it("reads again once an answer is older than its limit (freshness expiry), and not before", async () => {
    let now = 1_000_000;
    const store = createDataStore(() => now);
    let reads = 0;
    const load = async () => ++reads;
    await store.read(spec("k", { maxAgeMs: 60_000 }), load);
    now += 59_000;
    await store.read(spec("k", { maxAgeMs: 60_000 }), load);
    expect(reads).toBe(1);
    now += 2_000;
    expect(await store.read(spec("k", { maxAgeMs: 60_000 }), load)).toBe(2);
    expect(store.fresh("k", 60_000)?.value).toBe(2);
    now += 61_000;
    expect(store.fresh("k", 60_000)).toBeUndefined();
    expect(store.peekEntry("k")?.value).toBe(2);
  });

  it("an Infinity limit keeps an answer until something forgets it", async () => {
    let now = 0;
    const store = createDataStore(() => now);
    let reads = 0;
    await store.read(spec("k", { maxAgeMs: Infinity }), async () => ++reads);
    now += 10 * 24 * 3600_000;
    await store.read(spec("k", { maxAgeMs: Infinity }), async () => ++reads);
    expect(reads).toBe(1);
  });

  it("force reads once more whatever is stored, and the old read in flight does not overwrite the new answer", async () => {
    const store = createDataStore();
    const slow = deferred<string>();
    const old = store.read(spec("k"), () => slow.promise);
    const again = await store.read(spec("k", { force: true }), async () => "new");
    slow.resolve("old");
    expect(await old).toBe("old");
    expect(again).toBe("new");
    expect(store.fresh("k", 1000)?.value).toBe("new");
  });

  it("forgets exactly what was asked: a card, a slice, or both", async () => {
    const store = createDataStore();
    const put = (key: string, card: string | null, slice: Spec["slice"]) => store.read({ key, card, slice, maxAgeMs: Infinity }, async () => key);
    await put("a-games", "card:a", "games");
    await put("a-care", "card:a", "care");
    await put("b-games", "card:b", "games");
    await put("folders", null, "folders");
    store.invalidate({ card: "card:a", slices: ["games"] });
    expect(store.fresh("a-games", 1000)).toBeUndefined();
    expect(store.fresh("a-care", 1000)).toBeDefined();
    expect(store.fresh("b-games", 1000)).toBeDefined();
    store.invalidate({ slices: ["games"] });
    expect(store.fresh("b-games", 1000)).toBeUndefined();
    expect(store.fresh("folders", 1000)).toBeDefined();
    store.invalidate({ card: "card:a" });
    expect(store.fresh("a-care", 1000)).toBeUndefined();
    // A card's invalidation does not touch what belongs to the computer.
    expect(store.fresh("folders", 1000)).toBeDefined();
    store.invalidate({ card: null });
    expect(store.fresh("folders", 1000)).toBeUndefined();
  });

  it("an answer asked for before a change is returned to its asker but never stored", async () => {
    const store = createDataStore();
    const gate = deferred<string>();
    const reading = store.read(spec("k"), () => gate.promise);
    store.invalidate({ card: "card:a", slices: ["games"] });
    gate.resolve("before the change");
    expect(await reading).toBe("before the change");
    expect(store.fresh("k", 1000)).toBeUndefined();
    // The next asker reads again instead of joining the old read.
    let reads = 0;
    await store.read(spec("k"), async () => ++reads);
    expect(reads).toBe(1);
  });

  it("does not keep a failed read: the next asker tries again", async () => {
    const store = createDataStore();
    await expect(store.read(spec("k"), () => Promise.reject(new Error("no")))).rejects.toThrow("no");
    expect(await store.read(spec("k"), async () => "fine")).toBe("fine");
  });

  it("tells listeners what was forgotten", async () => {
    const store = createDataStore();
    const events: string[] = [];
    store.subscribe((e) => events.push(`${e.type}:${e.card}:${(e.slices ?? []).join(",")}`));
    await store.read(spec("k"), async () => 1);
    store.invalidate({ card: "card:a", slices: ["games"] });
    expect(events).toEqual(["put:card:a:games", "invalidate:card:a:games"]);
  });

  it("forgets a card that appeared, vanished or changed identity, and nothing else", async () => {
    const store = createDataStore();
    const hold = (card: string) => store.read({ key: `k-${card}`, card, slice: "care", maxAgeMs: Infinity }, async () => card);
    store.noteCards([{ id: "card:a", signature: "one" }, { id: "card:b", signature: "one" }]);
    await hold("card:a");
    await hold("card:b");
    // The same list again: nothing is forgotten.
    store.noteCards([{ id: "card:a", signature: "one" }, { id: "card:b", signature: "one" }]);
    expect(store.fresh("k-card:a", 1000)).toBeDefined();
    // A card was unplugged.
    store.noteCards([{ id: "card:a", signature: "one" }]);
    expect(store.fresh("k-card:b", 1000)).toBeUndefined();
    expect(store.fresh("k-card:a", 1000)).toBeDefined();
    // A card with another size under the same name.
    store.noteCards([{ id: "card:a", signature: "two" }]);
    expect(store.fresh("k-card:a", 1000)).toBeUndefined();
  });
});
