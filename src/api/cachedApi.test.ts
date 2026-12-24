// ./src/api/cachedApi.test.ts
/** The cached engine: what is read once, what a button forces, which write forgets which slices, and the rules that keep a stored list honest. */
import { describe, expect, it, vi } from "vitest";
import type { CardInfo, Game, LibraryFolders } from "./types";
import type { GamesApi } from "./gamesApi";
import { withDataCache } from "./cachedApi";
import { createDataStore } from "./dataStore";

const card = (label: string, extra: Partial<CardInfo> = {}): CardInfo => ({ id: `id-${label}`, label, role: "test_card", sizeBytes: 100, freeBytes: 50, health: "ok", writable: true, ...extra });
const game = (id: string): Game => ({ id, name: id, publisher: "", displayVersion: "", sizeBytes: 1, storage: "card", parts: [], extraMissing: 0, problems: [] }) as unknown as Game;
const status = (n: number) => ({ cards: [], looked_at: String(n), online: { state: "cached" } }) as never;

/** An engine made of counted stand-ins: only what a test names exists. */
function engine(over: Record<string, unknown> = {}) {
  const calls: Record<string, number> = {};
  const counted = (name: string, fn: (...a: never[]) => unknown) =>
    (...args: never[]) => {
      calls[name] = (calls[name] ?? 0) + 1;
      return fn(...args);
    };
  const base: Record<string, (...a: never[]) => unknown> = {
    listCards: async () => [card("A"), card("B")],
    listGames: async () => [game("g1")],
    cardGames: async () => ({ home: "emummc" }),
    spaceReport: async () => ({}),
    cardHealth: async () => ({}),
    planUpdates: async () => ({ plan: { id: "p" }, offers: [] }),
    careStatus: async () => status(calls.careStatus ?? 0),
    bootMenuStatus: async () => ({}),
    ownFilesStatus: async () => ({}),
    emummcBackups: async () => ({}),
    careRuns: async () => ({}),
    listUndo: async () => [],
    listQueue: async () => [],
    libraryFolders: async () => ({ folders: [], packages: 0, lastScan: null }) as LibraryFolders,
    libraryList: async () => ({ rows: [] }),
    scanLibraryFolders: async () => ({}),
    saveLibraryFolders: async () => ({ folders: [], packages: 0, lastScan: null }),
    runPlan: async () => ({}),
    undo: async () => ({}),
    careMakeCurrent: async () => ({}),
    careLeaveAlone: async () => ({}),
    bootMenuApply: async () => ({}),
    runQueue: async () => ({}),
    namesDbUpdate: async () => ({ result: "updated", changed: true, status: {} }),
    namesDbPictures: async () => 2,
  };
  const api: Record<string, unknown> = {};
  for (const [name, fn] of Object.entries({ ...base, ...over })) api[name] = counted(name, fn as (...a: never[]) => unknown);
  return { api: api as unknown as GamesApi, calls };
}

describe("reads", () => {
  it("asks the engine once for the same read, however many screens ask, and the care status without the network", async () => {
    const { api, calls } = engine();
    const cached = withDataCache(api);
    await cached.listCards();
    await Promise.all([cached.careStatus({ card: "card:A", refresh: false }), cached.careStatus({ card: "card:A", refresh: false })]);
    await cached.careStatus({ card: "card:A", refresh: false });
    await cached.listGames("id-A");
    await cached.listGames("id-A");
    expect(calls.careStatus).toBe(1);
    expect(calls.listGames).toBe(1);
    // Another card is another read.
    await cached.listGames("id-B");
    expect(calls.listGames).toBe(2);
  });

  it("a card is the same card whether it is named by its id or by its reference", async () => {
    const { api, calls } = engine();
    const cached = withDataCache(api);
    await cached.listCards();
    await cached.listGames("id-A");
    await cached.runPlan("id-A", "plan");
    await cached.careStatus({ card: "card:A", refresh: false });
    await cached.careMakeCurrent("card:A", "hash");
    // The care write forgot the care status (named by reference) and left the games (named by id) alone.
    await cached.careStatus({ card: "card:A", refresh: false });
    expect(calls.careStatus).toBe(2);
    await cached.listGames("id-A");
    expect(calls.listGames).toBe(2); // read once, forgotten by runPlan, read again: not by the care write
    await cached.listGames("id-A");
    expect(calls.listGames).toBe(2);
  });

  it("Look again (refresh) reads once more, shares that read, and what it found is what the next screen shows", async () => {
    const { api, calls } = engine();
    const cached = withDataCache(api);
    await cached.careStatus({ card: "card:A", refresh: false });
    const [one, two] = await Promise.all([cached.careStatus({ card: "card:A", refresh: true }), cached.careStatus({ card: "card:A", refresh: false })]);
    expect(calls.careStatus).toBe(2);
    // The screen that asked without the button keeps what it had until the new look is in (it is not made to wait).
    expect((two as { looked_at: string }).looked_at).toBe("1");
    expect((one as { looked_at: string }).looked_at).toBe("2");
    const next = await cached.careStatus({ card: "card:A", refresh: false });
    expect(next).toBe(one);
    expect(calls.careStatus).toBe(2);
  });

  it("peek answers from the store without starting anything, and fresh skips the store", async () => {
    const { api, calls } = engine();
    const cached = withDataCache(api);
    expect(cached.peek(() => cached.cardHealth("id-A"))).toBeUndefined();
    expect(calls.cardHealth ?? 0).toBe(0);
    await cached.cardHealth("id-A");
    expect(cached.peek(() => cached.cardHealth("id-A"))).toEqual({});
    expect(calls.cardHealth).toBe(1);
    // A loader that is not one stored read is never answered from one slice.
    expect(cached.peek(async () => (await cached.cardHealth("id-A"), cached.spaceReport("id-A")))).toBeUndefined();
    await cached.fresh(() => cached.cardHealth("id-A"));
    expect(calls.cardHealth).toBe(2);
  });

  it("reads again once an answer is older than its safety net", async () => {
    let now = 0;
    const { api, calls } = engine();
    const cached = withDataCache(api, createDataStore(() => now));
    await cached.listGames("id-A");
    now += 19 * 60_000;
    await cached.listGames("id-A");
    expect(calls.listGames).toBe(1);
    now += 2 * 60_000;
    await cached.listGames("id-A");
    expect(calls.listGames).toBe(2);
  });

  it("the waiting list is a small file other tools add to, so it is looked at again after two minutes", async () => {
    let now = 0;
    const { api, calls } = engine();
    const cached = withDataCache(api, createDataStore(() => now));
    await cached.listQueue();
    await cached.listQueue();
    now += 3 * 60_000;
    await cached.listQueue();
    expect(calls.listQueue).toBe(2);
  });

  it("gives every listener the staged progress of the one games read, and puts today's offers on a stored list", async () => {
    const heard: string[][] = [[], []];
    let release!: () => void;
    const gate = new Promise<void>((resolve) => (release = resolve));
    const overlay = vi.fn((_id: string, games: Game[]) => games.map((g) => ({ ...g, name: `${g.name}+offer` })));
    const { api, calls } = engine({
      listGames: async (_id: string, onProgress?: (e: { stage: string; message: string }) => void) => {
        onProgress?.({ stage: "read", message: "first" });
        await gate;
        onProgress?.({ stage: "metadata", message: "second" });
        return [game("g1")];
      },
      overlayGames: overlay,
    });
    const cached = withDataCache(api);
    const a = cached.listGames("id-A", (e) => heard[0].push(e.message));
    const b = cached.listGames("id-A", (e) => heard[1].push(e.message));
    release();
    const [x, y] = await Promise.all([a, b]);
    expect(calls.listGames).toBe(1);
    expect(heard[0]).toEqual(["first", "second"]);
    expect(heard[1]).toEqual(["second"]); // joined after the first event, hears what comes next
    expect(x[0].name).toBe("g1+offer");
    expect(y).toHaveLength(1);
    // A later screen gets the stored list with the offers put on again, no read.
    const again = await cached.listGames("id-A");
    expect(calls.listGames).toBe(1);
    expect(again[0].name).toBe("g1+offer");
    expect(overlay.mock.calls.length).toBeGreaterThanOrEqual(3);
  });
});

describe("what a change forgets", () => {
  async function warm() {
    const e = engine();
    const cached = withDataCache(e.api);
    await cached.listCards();
    const readAll = async () => {
      await cached.careStatus({ card: "card:A", refresh: false });
      await cached.listGames("id-A");
      await cached.spaceReport("id-A");
      await cached.cardHealth("id-A");
      await cached.planUpdates("id-A", [], {});
      await cached.cardGames("id-A");
      await cached.bootMenuStatus("card:A");
      await cached.libraryFolders();
      await cached.libraryList({ query: "", filters: [], sort: "name", group: "none", cardId: "id-A" });
      await cached.listQueue();
    };
    await readAll();
    const base = { ...e.calls };
    const added = async () => {
      await readAll();
      return Object.fromEntries(Object.entries(e.calls).map(([k, v]) => [k, v - (base[k] ?? 0)]).filter(([, v]) => (v as number) > 0));
    };
    return { cached, added, e };
  }

  it("a games change forgets the games, their space, the health report, the update plans and the card's library list, and nothing else", async () => {
    const { cached, added } = await warm();
    await cached.runPlan("id-A", "plan");
    expect(await added()).toEqual({ runPlan: 1, listGames: 1, spaceReport: 1, cardHealth: 1, planUpdates: 1, libraryList: 1 });
  });

  it("a homebrew or firmware change forgets the care status, the card's facts and boot menu, not the games or the library", async () => {
    const { cached, added } = await warm();
    await cached.careMakeCurrent("card:A", "hash");
    const again = await added();
    expect(again).toEqual({ careMakeCurrent: 1, careStatus: 1, cardGames: 1, bootMenuStatus: 1, cardHealth: 1 });
  });

  it("another card is not touched", async () => {
    const { cached, e } = await warm();
    await cached.listGames("id-B");
    await cached.runPlan("id-A", "plan");
    const before = e.calls.listGames;
    await cached.listGames("id-B");
    expect(e.calls.listGames).toBe(before);
  });

  it("a look-through or a folder edit forgets the library, the folder list and the update plans, not the care status", async () => {
    const { cached, added } = await warm();
    await cached.saveLibraryFolders([]);
    expect(await added()).toEqual({ saveLibraryFolders: 1, planUpdates: 1, libraryFolders: 1, libraryList: 1 });
  });

  it("forgets even when the change failed half way", async () => {
    const e = engine({ runPlan: async () => Promise.reject(new Error("stopped")) });
    const cached = withDataCache(e.api);
    await cached.listCards();
    await cached.listGames("id-A");
    await expect(cached.runPlan("id-A", "p")).rejects.toThrow("stopped");
    await cached.listGames("id-A");
    expect(e.calls.listGames).toBe(2);
  });

  it("the names list changing forgets the games' names everywhere, and nothing else", async () => {
    const { cached, added } = await warm();
    await cached.namesDbUpdate();
    expect(await added()).toEqual({ namesDbUpdate: 1, listGames: 1, spaceReport: 1 });
  });

  it("plugging a card in or out forgets what was read from it", async () => {
    let list = [card("A"), card("B")];
    const e = engine({ listCards: async () => list });
    const cached = withDataCache(e.api);
    await cached.listCards();
    await cached.listGames("id-A");
    await cached.listGames("id-B");
    // Free space moving is not a change of card.
    list = [card("A", { freeBytes: 10 }), card("B")];
    await cached.listCards();
    await cached.listGames("id-A");
    expect(e.calls.listGames).toBe(2);
    // B was taken out and put back: it is read again; A is not.
    list = [card("A")];
    await cached.listCards();
    list = [card("A"), card("B")];
    await cached.listCards();
    await cached.listGames("id-A");
    await cached.listGames("id-B");
    expect(e.calls.listGames).toBe(3);
  });
});

describe("the library", () => {
  it("is read live while a look-through runs (the counts move) and read once after", async () => {
    let release!: () => void;
    const e = engine({ scanLibraryFolders: () => new Promise((resolve) => (release = () => resolve({}))) });
    const cached = withDataCache(e.api);
    await cached.libraryFolders();
    await cached.libraryFolders();
    expect(e.calls.libraryFolders).toBe(1);
    const scan = cached.scanLibraryFolders({}, undefined);
    await cached.libraryFolders();
    await cached.libraryFolders();
    expect(e.calls.libraryFolders).toBe(3);
    release();
    await scan;
    await cached.libraryFolders();
    await cached.libraryFolders();
    expect(e.calls.libraryFolders).toBe(4);
  });

  it("asks for the update plan again when the engine hints that a folder changed, and not otherwise", async () => {
    let changed = false;
    const e = engine({ libraryFolders: async () => ({ folders: [{ label: "Roms", changed }], packages: 1, lastScan: 1 }) });
    const cached = withDataCache(e.api);
    await cached.libraryFolders();
    await cached.planUpdates("id-A", [], {});
    await cached.planUpdates("id-A", [], {});
    expect(e.calls.planUpdates).toBe(1);
    // A different question is a different plan.
    await cached.planUpdates("id-A", ["x"], {});
    expect(e.calls.planUpdates).toBe(2);
    changed = true;
    await cached.fresh(() => cached.libraryFolders());
    await cached.planUpdates("id-A", [], {});
    expect(e.calls.planUpdates).toBe(3);
  });
});
