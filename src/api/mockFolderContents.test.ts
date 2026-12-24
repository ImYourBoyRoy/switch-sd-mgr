// ./src/api/mockFolderContents.test.ts
/** The made-up folder contents answer the way the engine does: grouped by game, filtered, searched, sorted, paged, with totals that follow. */
import { describe, expect, it } from "vitest";
import { buildMockLibrary } from "./mockLibrary";
import { answerContents, folderRows } from "./mockFolderContents";
import type { LibraryFolder } from "./types";

const folder: LibraryFolder = { id: "G", label: "Games on my server", path: "/mnt/server/Games/Switch", purpose: "games", enabled: true, priority: 1, state: "ready", reachable: true, lastScan: 1, counts: { files: 0, games: 0, updates: 0, extras: 0, damaged: 0 } };
const games = buildMockLibrary(60);
const rows = folderRows(games, "Games on my server", folder.path, true);

describe("the made-up folder contents", () => {
  it("counts every row, the three files nobody could identify, and the files' size once each", () => {
    const view = answerContents(folder, rows, {});
    expect(view.counts.rows).toBe(rows.length);
    expect(view.counts.unrecognised).toBe(3);
    expect(view.counts.games + view.counts.updates + view.counts.extras + 3).toBe(rows.length);
    expect(view.counts.damaged).toBeGreaterThan(0);
    expect(view.sizeBytes).toBe(rows.reduce((sum, r) => sum + r.fileSizeBytes, 0));
  });

  it("keeps a game's rows together, the game first, then its update, then its extras, and the unrecognised files last", () => {
    const view = answerContents(folder, rows, { limit: 20_000 });
    const rank = { base: 0, update: 1, extra: 2, unrecognised: 3 };
    const seen = new Set<string>();
    let current = "";
    let last = -1;
    for (const r of view.rows) {
      const key = r.kind === "unrecognised" ? "~" : (r.applicationId ?? "");
      if (key !== current) {
        expect(seen.has(key), `${key} comes back after another game`).toBe(false);
        seen.add(key);
        current = key;
        last = -1;
      }
      expect(rank[r.kind]).toBeGreaterThanOrEqual(last);
      last = rank[r.kind];
    }
    expect(view.rows.slice(-3).every((r) => r.kind === "unrecognised")).toBe(true);
  });

  it("filters, searches and follows with the totals; every word must match", () => {
    const updates = answerContents(folder, rows, { filter: "updates", limit: 20_000 });
    expect(updates.matched).toBe(updates.counts.updates);
    expect(updates.rows.every((r) => r.kind === "update")).toBe(true);
    const one = answerContents(folder, rows, { query: "readme friend", limit: 20_000 });
    expect(one.rows.map((r) => r.file)).toEqual(["Readme from a friend.nsp"]);
    expect(one.matchedBytes).toBe(4_000_000);
    expect(answerContents(folder, rows, { query: "readme zzzz" }).matched).toBe(0);
    // Searching by a title id finds the game's rows.
    const id = rows.find((r) => r.kind === "update")?.titleId ?? "";
    expect(answerContents(folder, rows, { query: id.toLowerCase() }).rows.some((r) => r.titleId === id)).toBe(true);
  });

  it("orders games by size or newest version, and pages", () => {
    const bySize = answerContents(folder, rows, { sort: "size", limit: 20_000 });
    const firstTwo = [bySize.rows[0], ...bySize.rows.filter((r) => r.applicationId !== bySize.rows[0].applicationId).slice(0, 1)];
    const total = (id?: string) => bySize.rows.filter((r) => r.applicationId === id).reduce((sum, r) => sum + r.sizeBytes, 0);
    expect(total(firstTwo[0].applicationId)).toBeGreaterThanOrEqual(total(firstTwo[1].applicationId));
    const page = answerContents(folder, rows, { offset: 5, limit: 10 });
    const all = answerContents(folder, rows, { limit: 20_000 });
    expect(page.rows).toEqual(all.rows.slice(5, 15));
    expect(page.matched).toBe(all.matched);
    expect(answerContents(folder, rows, {}).limit).toBe(1000);
  });

  it("holds nothing for a folder with no games, and no unrecognised files unless asked for", () => {
    expect(folderRows(games, "Nowhere", "/x", false)).toEqual([]);
    expect(folderRows(games, "Games on my server", folder.path, false).some((r) => r.kind === "unrecognised")).toBe(false);
    expect(answerContents(folder, [], {}).counts.rows).toBe(0);
  });
});
