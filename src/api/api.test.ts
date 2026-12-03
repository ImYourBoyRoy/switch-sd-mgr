// ./src/api/api.test.ts
import { describe, expect, it } from "vitest";
import { createMockApi } from "./mockApi";
import { UiErrorException, toUiError } from "./gamesApi";
import { mapCard, mapInstalled, mapRustError } from "./realApi";
import { buildGames } from "./mockData";

describe("mock engine", () => {
  it("lists a main card that is never writable and refuses to change it", async () => {
    const api = createMockApi({ delayMs: 0 });
    const cards = await api.listCards();
    const main = cards.find((c) => c.id === "card-main");
    expect(main?.writable).toBe(false);
    await expect(api.planRemove("card-main", (await api.listGames("card-main"))[0].id, "everything")).rejects.toBeInstanceOf(UiErrorException);
  });

  it("plans, runs, records an undo for an add and puts it back", async () => {
    const api = createMockApi({ delayMs: 0 });
    const found = (await api.scanLibrary("card-test")).find((f) => f.state === "new");
    const plan = await api.planAdd("card-test", { foundIds: [found?.id ?? ""], storage: "card" });
    expect(plan.kind).toBe("add");
    const steps: string[] = [];
    const result = await api.runPlan("card-test", plan.id, (p) => steps.push(p.message));
    expect(steps.length).toBeGreaterThan(2);
    expect(result.undoId).toBeTruthy();
    expect((await api.listGames("card-test")).some((g) => g.name === found?.name)).toBe(true);
    const undo = await api.listUndo("card-test");
    expect(undo[0].canUndo).toBe(true);
    await api.undo("card-test", undo[0].id);
    expect((await api.listUndo("card-test"))[0].canUndo).toBe(false);
  });

  it("removes many games at once with their names and no undo; a move has no undo either", async () => {
    const api = createMockApi({ delayMs: 0 });
    const games = (await api.listGames("card-test")).slice(0, 2);
    const plan = await api.planRemoveMany("card-test", games.map((g) => ({ gameId: g.id, parts: "everything" as const })), { exportFirst: true, exportDir: "/backup" });
    expect(plan.removal?.games.map((g) => g.name)).toEqual(games.map((g) => g.name));
    expect(plan.removal?.export).toMatchObject({ planned: true, dir: "/backup", fits: true });
    const result = await api.runPlan("card-test", plan.id);
    expect(result.undoId).toBeUndefined();
    expect(result.removed).toEqual(games.map((g) => g.name));
    expect(result.copies).toEqual(games.map((g) => `/backup/${g.name}`));
    expect((await api.listGames("card-test")).some((g) => games.some((x) => x.id === g.id))).toBe(false);
    expect(await api.listUndo("card-test")).toEqual([]);
    const other = (await api.listGames("card-test"))[0];
    const move = await api.planMove("card-test", other.id, other.storage === "card" ? "console" : "card");
    expect((await api.runPlan("card-test", move.id)).undoId).toBeUndefined();
  });

  it("blocks a removal whose copies do not fit in the folder", async () => {
    const api = createMockApi({ delayMs: 0, exportFreeBytes: 1 });
    const game = (await api.listGames("card-test"))[0];
    const plan = await api.planRemoveMany("card-test", [{ gameId: game.id, parts: "everything" }], { exportFirst: true, exportDir: "/small" });
    expect(plan.removal?.export?.fits).toBe(false);
    expect(plan.refusals.map((r) => r.code)).toContain("export_no_space");
    await expect(api.runPlan("card-test", plan.id)).rejects.toBeInstanceOf(UiErrorException);
  });

  it("checks the space before installing and suggests what to leave out, biggest first", async () => {
    const api = createMockApi({ delayMs: 0, freeBytes: 4_000_000_000 });
    const found = (await api.scanLibrary("card-test")).filter((f) => f.state === "new");
    const check = await api.checkSpace("card-test", { foundIds: found.map((f) => f.id), storage: "card" });
    expect(check.fits).toBe(false);
    expect(check.overByBytes).toBe(check.neededBytes - 4_000_000_000);
    expect(check.suggestions[0].sizeBytes).toBe(Math.max(...found.map((f) => f.sizeBytes)));
    const plan = await api.planAdd("card-test", { foundIds: found.map((f) => f.id), storage: "card" });
    expect(plan.space?.fits).toBe(false);
    expect(plan.refusals.map((r) => r.code)).toContain("no_space");
    const fits = await api.checkSpace("card-test", { foundIds: [found[found.length - 1].id], storage: "card" });
    expect(fits.fits).toBe(true);
  });

  it("refuses a plan that cannot fit and a plan with refusals", async () => {
    const api = createMockApi({ delayMs: 0 });
    const found = await api.scanLibrary("card-test");
    const bad = found.find((f) => f.state === "problem");
    expect(bad).toBeDefined();
    const plan = await api.planAdd("card-test", { foundIds: [bad?.id ?? ""], storage: "card" });
    expect(plan.refusals[0].code).toBe("missing_content");
    await expect(api.runPlan("card-test", plan.id)).rejects.toBeInstanceOf(UiErrorException);
  });

  it("can be told to fail so the error screens can be tested", async () => {
    const api = createMockApi({ delayMs: 0, failNextRun: "card_removed" });
    const found = await api.scanLibrary("card-test");
    const fresh = found.find((f) => f.state === "new");
    const plan = await api.planAdd("card-test", { foundIds: [fresh?.id ?? ""], storage: "card" });
    await expect(api.runPlan("card-test", plan.id)).rejects.toMatchObject({ error: { kind: "card_removed" } });
    // The failure happens once; the second try works.
    const again = await api.planAdd("card-test", { foundIds: [fresh?.id ?? ""], storage: "card" });
    await expect(api.runPlan("card-test", again.id)).resolves.toBeTruthy();
  });

  it("reports whether the permission helper is installed", async () => {
    expect((await createMockApi({ delayMs: 0, helperInstalled: false }).helperStatus()).installed).toBe(false);
    const plan = await createMockApi({ delayMs: 0, helperInstalled: false }).planUpdates("card-test");
    expect(plan.plan.needsHelper).toBe(true);
  });
});

describe("real adapter mapping", () => {
  it("maps Rust errors to friendly kinds", () => {
    expect(mapRustError({ code: "helper_missing", message: "x" }).kind).toBe("helper_missing");
    expect(mapRustError({ code: "helper_missing", message: "The card helper needs a one-time refresh: the installed copy speaks card helper protocol 0", hint: "run once: sudo switch-sd-mgr helper-install" })).toMatchObject({ kind: "helper_outdated", hint: "run once: sudo switch-sd-mgr helper-install" });
    expect(mapRustError({ code: "busy", message: "x" }).kind).toBe("busy");
    expect(mapRustError({ code: "refused", message: "the main card is refused" }).kind).toBe("protected");
    expect(mapRustError({ code: "io", message: "No such device or address" }).kind).toBe("card_removed");
    expect(mapRustError("not enough room on the target").kind).toBe("no_space");
    expect(mapRustError({ code: "internal", message: "weird", hint: "try x" })).toMatchObject({ kind: "unknown", detail: "weird", hint: "try x" });
    expect(toUiError(new Error("boom")).kind).toBe("unknown");
  });

  it("makes the main card writable only when the engine says the app may write it", () => {
    const raw = { device: "/dev/sdd", size_bytes: 5e11, role: "main_card", partitions: [{ label: "SWITCH SD" }] };
    expect(mapCard({ ...raw, app_may_write: true })).toMatchObject({ writable: true, isMain: true, label: "SWITCH SD" });
    expect(mapCard({ ...raw, app_may_write: true }).reason).toBeUndefined();
    expect(mapCard({ ...raw, app_may_write: false })).toMatchObject({ writable: false, reason: "main", isMain: true });
  });

  it("maps cards and never makes the main card writable", () => {
    const main = mapCard({ device: "/dev/sdd", size_bytes: 5e11, role: "main_card", partitions: [{ label: "SWITCH SD" }] });
    expect(main).toMatchObject({ role: "memory_card", writable: false, reason: "main", label: "SWITCH SD" });
    const test = mapCard({ device: "/dev/sda", size_bytes: 6e10, role: "test_card", partitions: [{ label: "SWITCHTEST" }] });
    expect(test.writable).toBe(true);
    expect(mapCard({ device: "/dev/sdb", size_bytes: 2e6, role: "rcm_loader" }).writable).toBe(false);
  });

  it("maps an installed inventory with names, icons and storage", () => {
    const games = mapInstalled(
      {
        inventory: {
          apps: [
            { application_id: "01005d100807a000", records: [{ title_id: "01005d100807a000", version: 0, kind: "application", storage: "built-in user", contents: [{ size: 100 }] }, { title_id: "01005d100807a800", version: 65536, kind: "patch", storage: "sd card", contents: [{ size: 50 }] }] },
          ],
        },
        meta: { "01005d100807a000": { name: "Pokemon Quest", publisher: "Game Freak", display_version: "1.0.4", icon_path: "/c/q.jpg" } },
      },
      (p) => `file://${p}`,
    );
    expect(games[0]).toMatchObject({ name: "Pokemon Quest", sizeBytes: 150, storage: "both", iconUrl: "file:///c/q.jpg" });
    expect(games[0].parts.map((p) => p.kind)).toEqual(["base", "update"]);
  });
});

describe("mock data", () => {
  it("has 40 games, art for most (a few have none, to show the neutral tile), three problems and stable ids", () => {
    const games = buildGames();
    expect(games).toHaveLength(40);
    expect(new Set(games.map((g) => g.id)).size).toBe(40);
    expect(games.filter((g) => g.iconUrl?.startsWith("data:image/svg+xml"))).toHaveLength(games.filter((_, i) => i % 7 !== 3).length);
    expect(games.some((g) => g.iconUrl === undefined)).toBe(true);
    expect(games.filter((g) => g.problems.length > 0)).toHaveLength(3);
    expect(buildGames()[5].sizeBytes).toBe(games[5].sizeBytes);
  });
});
