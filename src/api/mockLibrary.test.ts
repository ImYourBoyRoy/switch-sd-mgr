// ./src/api/mockLibrary.test.ts
/** The mock engine's game library behaves like the real one: 500+ games, streaming order, filter counts that match what the filters give, parts and choices. */
import { describe, expect, it } from "vitest";
import { createMockApi } from "./mockApi";
import { selectionKey } from "./libraryKeys";
import type { JobProgress, LibraryFilterId, LibraryQuery } from "./types";

const plain: LibraryQuery = { query: "", filters: [], sort: "name", group: "none" };

describe("the made-up library", () => {
  it("holds 500+ games when asked (the browser preview's size) in two folders, grouped by letter with headers in order", async () => {
    const api = createMockApi({ delayMs: 0, libraryGames: 520 });
    const list = await api.libraryList({ ...plain, group: "letter" });
    expect(list.total).toBe(520);
    expect(list.rows).toHaveLength(520);
    expect(list.groups.reduce((sum, g) => sum + g.count, 0)).toBe(520);
    const keys = list.groups.map((g) => g.key);
    expect(keys).toEqual([...keys].sort());
    expect(list.rows.every((r, i) => i === 0 || list.rows[i - 1].group <= r.group)).toBe(true);
    expect(list.folders.map((f) => f.label).sort()).toEqual(["Games on my server", "Old downloads"]);
  });

  it("answers the filter counts with exactly what each filter lists, with and without a card", async () => {
    const api = createMockApi({ delayMs: 0, libraryGames: 80 });
    for (const cardId of [undefined, "card-test"]) {
      const all = await api.libraryList({ ...plain, cardId });
      const ids = Object.keys(all.counts).filter((k) => k !== "all") as LibraryFilterId[];
      for (const id of ids) {
        const only = await api.libraryList({ ...plain, filters: [id], cardId });
        expect(only.matched, `${id} ${cardId ?? "no card"}`).toBe(all.counts[id]);
      }
      expect(all.counts.all).toBe(80);
    }
  });

  it("searches names, makers and ids, and sorts by name, newest and size", async () => {
    const api = createMockApi({ delayMs: 0, libraryGames: 80 });
    const all = await api.libraryList(plain);
    const first = all.rows[0];
    expect((await api.libraryList({ ...plain, query: first.label.toLowerCase() })).rows.map((r) => r.id)).toContain(first.id);
    expect((await api.libraryList({ ...plain, query: first.id })).rows.map((r) => r.id)).toEqual([first.id]);
    expect((await api.libraryList({ ...plain, query: "no such game anywhere" })).matched).toBe(0);
    const bySize = await api.libraryList({ ...plain, sort: "size" });
    expect(bySize.rows.every((r, i) => i === 0 || bySize.rows[i - 1].sizeBytes >= r.sizeBytes)).toBe(true);
    const byName = all.rows.map((r) => r.label);
    expect(byName).toEqual([...byName].sort((a, b) => a.localeCompare(b)));
  });

  it("compares with the card: new games, updates ready and games that cannot be added say why", async () => {
    const api = createMockApi({ delayMs: 0, libraryGames: 60 });
    const list = await api.libraryList({ ...plain, cardId: "card-test" });
    expect(list.card).toBe("SWITCHTEST");
    expect(list.rows.some((r) => r.card?.newToCard)).toBe(true);
    expect(list.rows.some((r) => r.card?.onCard)).toBe(true);
    const cant = list.rows.filter((r) => r.card?.cantAdd);
    expect(cant.map((r) => r.card?.cantAdd).sort()).toEqual(["damaged", "no_game"]);
    expect(cant.every((r) => r.tags.includes("cant_add"))).toBe(true);
    // Without a card the rows carry no comparison.
    expect((await api.libraryList(plain)).rows.every((r) => r.card === undefined)).toBe(true);
  });
});

describe("streaming a scan", () => {
  it("fills the list batch by batch while reporting growing counts and each discovery once, in order", async () => {
    const api = createMockApi({ delayMs: 0, paced: true, libraryGames: 12, libraryScanned: false });
    expect((await api.libraryList(plain)).total).toBe(0);
    expect((await api.libraryFolders()).folders.find((f) => f.id === "Games on my server")?.state).toBe("not_scanned");
    const events: JobProgress[] = [];
    const sizes: number[] = [];
    const summary = await api.scanLibraryFolders({}, (e) => {
      events.push(e);
      void api.libraryList(plain).then((l) => sizes.push(l.total));
    });
    expect(summary.cancelled).toBe(false);
    expect(events.length).toBeGreaterThan(3);
    const games = events.map((e) => e.found?.games ?? 0);
    expect(games).toEqual([...games].sort((a, b) => a - b));
    expect(events[events.length - 1].stage).toBe("library:done");
    const seen = events.flatMap((e) => (e.discovered ?? []).map((d) => d.id));
    expect(new Set(seen).size).toBe(seen.length);
    expect(events.every((e) => !e.message.includes("/"))).toBe(true);
    await new Promise((r) => setTimeout(r, 20));
    expect(sizes[sizes.length - 1]).toBe(12);
    expect(sizes).toEqual([...sizes].sort((a, b) => a - b));
    const after = await api.libraryFolders();
    expect(after.folders.find((f) => f.id === "Games on my server")?.state).toBe("ready");
    expect(after.folders.find((f) => f.id === "Games on my server")?.counts.games).toBeGreaterThan(0);
  }, 20_000);

  it("stops safely when cancelled and keeps what was found", async () => {
    const api = createMockApi({ delayMs: 0, paced: true, libraryGames: 30, libraryScanned: false });
    let first = true;
    const summary = await api.scanLibraryFolders({}, () => {
      if (first) {
        first = false;
        void api.cancel();
      }
    });
    expect(summary.cancelled).toBe(true);
    const list = await api.libraryList(plain);
    expect(list.total).toBeGreaterThan(0);
    expect(list.total).toBeLessThan(30);
  }, 20_000);
});

describe("folders", () => {
  it("adds, pauses and removes folders, and a paused or removed folder takes its games out of the list", async () => {
    const api = createMockApi({ delayMs: 0, libraryGames: 40 });
    const folders = await api.libraryFolders();
    expect(folders.folders.map((f) => f.state)).toEqual(["ready", "ready", "unreachable", "not_scanned_here"]);
    const edits = folders.folders.map((f) => ({ label: f.label, path: f.path, purpose: f.purpose, enabled: f.enabled, priority: f.priority }));
    const total = (await api.libraryList(plain)).total;
    const paused = await api.saveLibraryFolders(edits.map((e) => (e.label === "Old downloads" ? { ...e, enabled: false } : e)));
    expect(paused.folders.find((f) => f.id === "Old downloads")?.state).toBe("paused");
    expect((await api.libraryList(plain)).total).toBeLessThan(total);
    const removed = await api.saveLibraryFolders(edits.filter((e) => e.label !== "Old downloads"));
    expect(removed.folders.some((f) => f.id === "Old downloads")).toBe(false);
    const added = await api.saveLibraryFolders([...edits, { label: "New", path: "/mnt/new", purpose: "games", enabled: true, priority: 9 }]);
    expect(added.folders.find((f) => f.id === "New")).toMatchObject({ state: "not_scanned", reachable: true });
  });
});

describe("one game and choosing", () => {
  it("lists every part with its own row and the files with their folders, and resolves default parts against the card", async () => {
    const api = createMockApi({ delayMs: 0, libraryGames: 60 });
    const list = await api.libraryList({ ...plain, cardId: "card-test" });
    const ready = list.rows.find((r) => r.card?.updateReady && r.card.onCard);
    expect(ready).toBeDefined();
    const detail = await api.libraryGame(ready?.id ?? "", "card-test");
    expect(detail.update?.addable).toBe(true);
    expect(detail.base?.onCard).toBe(true);
    expect(detail.files.length).toBe(detail.game.files);
    expect(detail.files.every((f) => f.folder && f.file)).toBe(true);
    const selection = await api.librarySelect("card-test", [{ applicationId: ready?.id ?? "" }]);
    expect(selection.games[0].parts.some((p) => p.kind === "base")).toBe(false);
    expect(selection.games[0].parts.some((p) => p.kind === "update")).toBe(true);
    // Only the chosen parts, by title id.
    const only = await api.librarySelect("card-test", [{ applicationId: ready?.id ?? "", titleIds: [detail.update?.titleId ?? ""] }]);
    expect(only.games[0].parts).toHaveLength(1);
    // A planned add takes the selection keys the same way the engine adapter does.
    const plan = await api.planAdd("card-test", { foundIds: [selectionKey({ applicationId: ready?.id ?? "", titleIds: [detail.update?.titleId ?? ""] })], storage: "card" });
    expect(plan.items).toHaveLength(1);
    expect(plan.items[0].sizeBytes).toBe(only.sizeBytes);
  });

  it("refuses a damaged game and one whose game file is not in the folders, in plain codes", async () => {
    const api = createMockApi({ delayMs: 0, libraryGames: 60 });
    const list = await api.libraryList({ ...plain, cardId: "card-test" });
    const ids = list.rows.filter((r) => r.card?.cantAdd).map((r) => r.id);
    const selection = await api.librarySelect("card-test", ids.map((applicationId) => ({ applicationId })));
    expect(selection.refused.map((r) => r.code).sort()).toEqual(["damaged", "no_game"]);
    expect(selection.games).toHaveLength(0);
  });
});
