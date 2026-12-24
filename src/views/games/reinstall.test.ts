// ./src/views/games/reinstall.test.ts
/** Looking for the files of one archived part in the game library: found, partly found, older, damaged, and the three ways of finding nothing. */
import { describe, expect, it } from "vitest";
import { createMockApi } from "../../api/mockApi";
import type { GamesApi } from "../../api/gamesApi";
import type { Game, LibrarySelection } from "../../api/types";
import { archivedParts, findReinstall } from "./reinstall";

const mock = (options = {}) => createMockApi({ delayMs: 0, ...options });
const gameNamed = async (api: GamesApi, name: string): Promise<Game> => {
  const game = (await api.listGames("card-test")).find((g) => g.name === name);
  if (!game) throw new Error(`no ${name}`);
  return game;
};
const withSelection = (api: GamesApi, change: (picked: LibrarySelection) => LibrarySelection): GamesApi => ({ ...api, librarySelect: async (...args) => change(await api.librarySelect(...args)) });

describe("findReinstall", () => {
  it("finds the one update the console lists, by its title id, and where its entry lives", async () => {
    const api = mock();
    const game = await gameNamed(api, "Starfall Drifter");
    expect(archivedParts(game, "update").map((p) => p.titleId)).toEqual(["0100853015e86800"]);
    const found = await findReinstall(api, "card-test", game, "update");
    expect(found).toMatchObject({ ok: true, foundIds: ["lib:0100853015e86000:0100853015e86800"], storage: "card", left: 0, count: 1 });
  });

  it("finds only the archived extras the folders have and counts the ones they lack", async () => {
    const api = mock();
    const game = await gameNamed(api, "Kart Kingdom Deluxe");
    expect(archivedParts(game, "extras")).toHaveLength(1);
    expect(await findReinstall(api, "card-test", game, "extras")).toMatchObject({ ok: true, left: 0, count: 1 });
    // The 99-extras game has three archived extras and the folders have none of them.
    const many = (await api.listGames("card-test")).find((g) => archivedParts(g, "extras").length > 1);
    expect(many).toBeTruthy();
    expect(await findReinstall(api, "card-test", many as Game, "extras")).toMatchObject({ ok: false, reason: "not_in_folders" });
  });

  it("plans only the extras the folders have when they have some of them", async () => {
    const api = mock();
    const many = (await api.listGames("card-test")).find((g) => archivedParts(g, "extras").length > 1) as Game;
    const keep = archivedParts(many, "extras")[0].titleId;
    const partial = withSelection(api, (picked) => ({ ...picked, games: [{ applicationId: many.id, label: many.name, parts: [{ titleId: keep, kind: "extra", version: 65536, sizeBytes: 1000 }] }], refused: [] }));
    const found = await findReinstall(partial, "card-test", many, "extras");
    expect(found).toMatchObject({ ok: true, count: 1, left: archivedParts(many, "extras").length - 1 });
  });

  it("says no file when no folder has it, and tells a missing folder from a folder never looked through", async () => {
    const game = await gameNamed(mock(), "Ninja Noodle Run");
    expect(await findReinstall(mock(), "card-test", game, "update")).toEqual({ ok: false, reason: "not_in_folders" });
    expect(await findReinstall(mock({ libraryEmpty: true }), "card-test", game, "update")).toEqual({ ok: false, reason: "no_folders" });
    expect(await findReinstall(mock({ libraryScanned: false, paced: false }), "card-test", game, "update")).toEqual({ ok: false, reason: "not_scanned" });
  });

  it("does not offer a file older than the version the console lists, and names both versions", async () => {
    const api = mock();
    const game = await gameNamed(api, "Starfall Drifter");
    const older = withSelection(api, (picked) => ({ ...picked, games: picked.games.map((g) => ({ ...g, parts: g.parts.map((p) => ({ ...p, version: 65536 * 70 })) })) }));
    expect(await findReinstall(older, "card-test", game, "update")).toEqual({ ok: false, reason: "older", libraryVersion: 65536 * 70, consoleVersion: 65536 * 77 });
  });

  it("offers a newer file, and says damaged when the file cannot be used", async () => {
    const api = mock();
    const game = await gameNamed(api, "Starfall Drifter");
    const newer = withSelection(api, (picked) => ({ ...picked, games: picked.games.map((g) => ({ ...g, parts: g.parts.map((p) => ({ ...p, version: 65536 * 80 })) })) }));
    expect(await findReinstall(newer, "card-test", game, "update")).toMatchObject({ ok: true });
    const damaged = withSelection(api, (picked) => ({ ...picked, games: [], refused: [{ applicationId: game.id, label: game.name, code: "damaged" }] }));
    expect(await findReinstall(damaged, "card-test", game, "update")).toEqual({ ok: false, reason: "damaged" });
  });
});

describe("planUpdates for one game", () => {
  it("plans only the games asked for", async () => {
    const api = mock();
    const one = (await api.listGames("card-test")).find((g) => g.update) as Game;
    const all = await api.planUpdates("card-test");
    const only = await api.planUpdates("card-test", [], { only: [one.id] });
    const none = await api.planUpdates("card-test", [], { only: [] });
    expect(all.plan.items.map((i) => i.gameName)).toContain(one.name);
    expect(only.plan.items.map((i) => i.gameName)).toEqual([one.name]);
    expect(none.plan.items).toHaveLength(0);
  });
});
