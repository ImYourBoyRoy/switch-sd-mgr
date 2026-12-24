// @vitest-environment jsdom
// ./src/api/realApi.test.ts
/** The real adapter against a scripted Tauri `invoke`: command names, camelCase arguments, confirm tokens, order of steps. */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { t } from "../i18n";
import type { StringKey } from "../i18n";
import { RUST_ERROR_CODES, mapRustError } from "./errors";
import { UiErrorException } from "./gamesApi";

type Handler = (args: Record<string, unknown>) => unknown;
const calls: Array<{ command: string; args: Record<string, unknown> }> = [];
let handlers: Record<string, Handler> = {};
let progressHandler: ((event: { payload: unknown }) => void) | null = null;

vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (command: string, args: Record<string, unknown> = {}) => {
    calls.push({ command, args });
    const handler = handlers[command];
    if (!handler) throw { code: "internal", message: `no handler for ${command}`, hint: null };
    const result = handler(args);
    if (result instanceof Error) throw result;
    if (typeof result === "object" && result !== null && "__reject" in result) throw (result as { __reject: unknown }).__reject;
    return result;
  },
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (_name: string, cb: (event: { payload: unknown }) => void) => {
    progressHandler = cb;
    return () => {
      progressHandler = null;
    };
  },
}));

import { createRealApi } from "./realApi";
import { selectionKey } from "./libraryKeys";
import { undoEntryOf } from "./realMap";

const reject = (code: string, message: string, hint: string | null = null) => ({ __reject: { code, message, hint } });
const names = () => calls.map((c) => c.command);
const callOf = (command: string) => calls.find((c) => c.command === command);

const APP = "0100aaaa00000000";
const PATCH = "0100aaaa00000800";
const installed = {
  label: "SWITCHTEST",
  firmware: "23.5.0",
  inventory: {
    apps: [
      {
        application_id: APP,
        records: [
          { title_id: APP, version: 0, kind: "application", storage: "built-in user", in_content_db: true, contents: [{ size: 1000 }], ticket: null },
          { title_id: PATCH, version: 65536 * 2, kind: "patch", storage: "built-in user", in_content_db: true, contents: [{ size: 200 }], ticket: { slot: 1 } },
        ],
      },
    ],
  },
  meta: { [APP]: { name: "Treasure Tides", publisher: "Blue Door", display_version: "1.0.2", icon_path: "/cache/icons/a.jpg", sizes: { total: 1200 } } },
};

const helperOk = { platform_supported: true, helper_installed: true, passwordless: true, setup_command: "sudo bash setup.sh" };
const cards = [
  { device: "/dev/sda", size_bytes: 6e10, total_bytes: 5.9e10, free_bytes: 4e10, model: "Card", role: "test_card", partitions: [{ label: "SWITCHTEST", mounted_at: ["/media/x"], emummc_partition: false }] },
  { device: "/dev/sdb", size_bytes: 5e11, total_bytes: null, free_bytes: null, model: "Main", role: "main_card", partitions: [{ label: "SWITCH SD", mounted_at: [], emummc_partition: false }] },
];

function baseHandlers(): Record<string, Handler> {
  return {
    cmd_games_cards: () => cards,
    cmd_games_installed: () => installed,
    cmd_games_icon: () => "data:image/jpeg;base64,AAAA",
    cmd_games_helper_status: () => helperOk,
    cmd_keys_status: () => ({ found: true, path: "/ws/keys/prod.keys", readable: true }),
    cmd_games_undo_files: () => [],
    cmd_games_library_config: () => ({ version: 1, sources: [{ label: "Server", path: "/srv", priority: 1, enabled: true, include: [], exclude: [] }] }),
  };
}

beforeEach(() => {
  calls.length = 0;
  handlers = baseHandlers();
  window.localStorage.clear();
});
afterEach(() => {
  progressHandler = null;
});

describe("error mapping", () => {
  it("maps every Rust error code to a kind that has all three parts", () => {
    for (const code of RUST_ERROR_CODES) {
      const { kind } = mapRustError({ code, message: "something happened", hint: null });
      for (const part of ["what", "safe", "next"]) {
        const key = `error.${kind}.${part}` as StringKey;
        expect(t(key), `${code} -> ${kind} ${part}`).not.toBe(key);
      }
    }
  });

  it("tells a card with no emuMMC partition (file-based or none) from a card that was unplugged", () => {
    expect(mapRustError({ code: "not_found", message: 'The card labelled "SWITCH2" has no emuMMC partition' }).kind).toBe("no_emummc");
    expect(mapRustError({ code: "refused", message: "a card with an emuMMC partition is needed: this card has none (or more than one)" }).kind).toBe("no_emummc");
    expect(mapRustError({ code: "refused", message: "This card has no emuMMC partition: it is kept as a file-based emuMMC" }).kind).toBe("no_emummc");
    // The words the engine says now: no emuMMC of either kind, and an emuMMC that is there but cannot be used (each its own three-part message).
    expect(mapRustError({ code: "not_found", message: 'The card labelled "SWITCH2" has no emuMMC (no emuMMC partition and no emuMMC files)' }).kind).toBe("no_emummc");
    expect(mapRustError({ code: "refused", message: 'The card labelled "SWITCH2" has an emuMMC that cannot be used: Part 02 of the emuMMC is missing (the next file is 03), so the parts do not join into one storage.' }).kind).toBe("emummc_unusable");
    expect(mapRustError({ code: "not_found", message: 'The card labelled "SWITCH2" has an emuMMC that cannot be used: x' }).kind).toBe("emummc_unusable");
    // A card that is really gone is still the unplugged message, and a mounted emuMMC partition is a different refusal.
    expect(mapRustError({ code: "not_found", message: 'No attached USB card has a partition labelled "SWITCH2" (see cards)' }).kind).toBe("card_removed");
    expect(mapRustError({ code: "refused", message: "the emuMMC partition /dev/sdb2 is mounted: unmount or eject it first" }).kind).toBe("refused");
  });

  it("picks the specific kind from the code and the words", () => {
    expect(mapRustError({ code: "confirmation_required", message: "x" }).kind).toBe("card_changed");
    expect(mapRustError({ code: "not_found", message: "prod.keys was not found" }).kind).toBe("keys_missing");
    expect(mapRustError({ code: "not_found", message: "the library index is empty: scan the library first" }).kind).toBe("not_found");
    expect(mapRustError({ code: "refused", message: "the card changed since the delta was made" }).kind).toBe("card_changed");
    expect(mapRustError({ code: "refused", message: "not enough free space" }).kind).toBe("no_space");
    expect(mapRustError({ code: "refused", message: "something else" }).kind).toBe("refused");
    expect(mapRustError({ code: "io", message: "Input/output error (os error 5)" }).kind).toBe("card_removed");
    expect(mapRustError({ code: "io", message: "permission denied" }).kind).toBe("io");
    expect(mapRustError({ code: "path_not_allowed", message: "x" }).kind).toBe("path_not_allowed");
    expect(mapRustError({ code: "invalid_argument", message: "x" }).kind).toBe("invalid");
    expect(mapRustError({ code: "helper_missing", message: "x", hint: "sudo bash setup.sh" })).toMatchObject({ kind: "helper_missing", hint: "sudo bash setup.sh" });
  });
});

describe("cards, games and icons", () => {
  it("lists cards by label with the engine's free space (null when unmounted) and never makes the main card writable", async () => {
    const list = await createRealApi().listCards();
    expect(list[0].sizeBytes).toBe(5.9e10);
    expect(list.map((c) => [c.id, c.writable, c.freeBytes])).toEqual([
      ["card:SWITCHTEST", true, 4e10],
      ["card:SWITCH SD", false, null],
    ]);
  });

  it("lists games with names, sizes from the engine and icons from cmd_games_icon", async () => {
    const games = await createRealApi().listGames("card:SWITCHTEST");
    // The online name list is a setting that is off by default (no answer from the settings is off too).
    expect(callOf("cmd_games_installed")?.args).toEqual({ target: { image: "card:SWITCHTEST" } });
    expect(callOf("cmd_games_icon")?.args).toEqual({ path: "/cache/icons/a.jpg" });
    expect(games[0]).toMatchObject({ id: APP, name: "Treasure Tides", sizeBytes: 1200, iconUrl: "data:image/jpeg;base64,AAAA" });
    expect(games[0].parts.map((p) => [p.kind, p.displayVersion])).toEqual([["base", undefined], ["update", "2"]]);
  });

  it("asks for each icon only once and shows the game without it when the icon is missing", async () => {
    const api = createRealApi();
    await api.listGames("card:SWITCHTEST");
    await api.listGames("card:SWITCHTEST");
    expect(names().filter((n) => n === "cmd_games_icon")).toHaveLength(1);
    handlers.cmd_games_icon = () => reject("not_found", "no icon");
    const other = await createRealApi().listGames("card:SWITCHTEST");
    expect(other[0].iconUrl).toBeUndefined();
  });

  it("turns engine errors into friendly UiErrorExceptions", async () => {
    handlers.cmd_games_installed = () => reject("io", "No such device or address");
    await expect(createRealApi().listGames("card:SWITCHTEST")).rejects.toMatchObject({ error: { kind: "card_removed" } });
  });
});

describe("the parts of a game and the names of its extras", () => {
  const X1 = "0100aaaa00001001";
  const X2 = "0100aaaa00001002";
  const X3 = "0100aaaa00001003";
  const row = (id: string, extra: Record<string, unknown>) => ({ title_id: id, kind: "add-on", number: 1, ordinal: 1, id_index: 1, short_id: `…${id.slice(-4)}`, version: 65536, release: 1, size_bytes: 500, state: "installed", storage: "sd card", has_ticket: true, name: null, name_source: null, label: "", ...extra });
  const withParts = {
    ...installed,
    inventory: {
      apps: [
        {
          application_id: APP,
          records: [
            { title_id: APP, version: 0, kind: "application", storage: "sd card", in_content_db: true, contents: [{ size: 1000 }], ticket: null },
            { title_id: X1, version: 65536, kind: "add-on", storage: "sd card", in_content_db: true, contents: [{ size: 500 }], ticket: null },
            { title_id: X2, version: 65536, kind: "add-on", storage: "sd card", in_content_db: false, contents: [], ticket: null },
            { title_id: X3, version: 65536, kind: "add-on", storage: "built-in user", in_content_db: true, contents: [{ size: 700 }], ticket: null },
          ],
        },
      ],
    },
    parts: {
      [APP]: {
        base: { title_id: APP, kind: "application", version: 0, size_bytes: 1000, state: "installed", storage: "sd card", short_id: "…0000", name: "Treasure Tides", name_source: "card" },
        update: null,
        extras: [
          row(X1, { number: 1, ordinal: 1, name: "Expansion Pass", name_source: "online" }),
          row(X2, { number: 2, ordinal: 2, id_index: 2, size_bytes: 0, state: "archived" }),
          row(X3, { number: 3, ordinal: 3, id_index: 3, size_bytes: 700, storage: "built-in user", name: "Costume Set", name_source: "library" }),
        ],
        other: [],
      },
    },
    name_sources: { online: { state: "cached", age_seconds: 2 * 86400, titles_known: 18000 }, library_titles_named: 1 },
  };

  it("maps the engine's parts as they are: numbers, names with their source, sizes and the archived state", async () => {
    handlers.cmd_games_installed = () => withParts;
    const games = await createRealApi().listGames("card:SWITCHTEST");
    const extras = games[0].parts.filter((p) => p.kind === "extra");
    expect(extras.map((p) => [p.number, p.name, p.nameSource, p.sizeBytes, p.archived === true, p.storage, p.shortId])).toEqual([
      [1, "Expansion Pass", "online", 500, false, "card", "…1001"],
      [2, undefined, undefined, 0, true, "card", "…1002"],
      [3, "Costume Set", "library", 700, false, "console", "…1003"],
    ]);
    // No "Extra pack" is made up for an extra nobody could name.
    expect(extras[1].name).toBeUndefined();
  });

  it("never sends a names switch with the games: the card's names win and the Game names list is always used by the engine", async () => {
    handlers.cmd_games_installed = () => withParts;
    await createRealApi().listGames("card:SWITCHTEST");
    const args = callOf("cmd_games_installed")?.args as Record<string, unknown>;
    expect(args).not.toHaveProperty("onlineNames");
    expect(names()).not.toContain("cmd_get_ui_settings");
  });

  it("reads the Game names database as the screens use it, and looks again only when asked", async () => {
    const raw = { state: "ready", entries: 29774, pictures_listed: 19601, pictures_cached: 2, updated_at: "2026-12-01T09:12:00Z", checked_at: "2026-12-02T08:30:00Z", age_seconds: 3 * 86400, download_size_hint_bytes: 26_000_000, keep_up_to_date: true, fetch_pictures: false, auto_check_due: false, last_attempt_ok: true };
    handlers.cmd_names_db_status = () => raw;
    handlers.cmd_names_db_update = () => ({ result: "updated", requests: 1, titles_changed_by: 12, note: null, status: raw });
    const api = createRealApi();
    expect(await api.namesDbStatus()).toEqual({ state: "ready", entries: 29774, picturesListed: 19601, picturesCached: 2, updatedAt: "2026-12-01T09:12:00Z", checkedAt: "2026-12-02T08:30:00Z", ageDays: 3, downloadMegabytes: 26, keepUpToDate: true, fetchPictures: false, autoCheckDue: false, lastAttemptOk: true });
    expect(names()).not.toContain("cmd_names_db_update");
    const done = await api.namesDbUpdate({ auto: true });
    expect(callOf("cmd_names_db_update")?.args).toEqual({ request: { auto: true } });
    expect(done).toMatchObject({ result: "updated", changed: true });
    await api.namesDbUpdate();
    expect(calls.filter((c) => c.command === "cmd_names_db_update").map((c) => c.args)).toEqual([{ request: { auto: true } }, { request: { auto: false } }]);
  });

  it("changes the two switches with the engine's own words and fetches pictures only for the games asked about", async () => {
    handlers.cmd_names_db_settings = () => ({ state: "ready", entries: 1, keep_up_to_date: false, fetch_pictures: true });
    handlers.cmd_names_db_pictures = () => ({ requested: 2, fetched: 1 });
    const api = createRealApi();
    expect(await api.namesDbSettings({ keepUpToDate: false, fetchPictures: true })).toMatchObject({ keepUpToDate: false, fetchPictures: true });
    expect(callOf("cmd_names_db_settings")?.args).toEqual({ change: { keep_up_to_date: false, fetch_pictures: true } });
    expect(await api.namesDbPictures([])).toBe(0);
    expect(await api.namesDbPictures(["01008f6008c5e000", "0100f2c0115b6000"])).toBe(1);
    expect(callOf("cmd_names_db_pictures")?.args).toEqual({ request: { title_ids: ["01008f6008c5e000", "0100f2c0115b6000"] } });
  });

  it("stays quiet offline: the screens keep what is on this computer and the result says offline", async () => {
    handlers.cmd_names_db_update = () => reject("io", "could not reach raw.githubusercontent.com");
    handlers.cmd_names_db_status = () => ({ state: "ready", entries: 100 });
    const done = await createRealApi().namesDbUpdate();
    expect(done).toMatchObject({ result: "offline", changed: false, status: { state: "ready", entries: 100 } });
  });

  it("lists the emuMMC's own games read only, with their pictures, and says when the section does not apply", async () => {
    handlers.cmd_games_emummc_games = () => ({
      applicable: true,
      readable: true,
      firmware: "20.5.0",
      inventory: { apps: [{ application_id: "0100aaaaaaaaa000", records: [{ title_id: "0100aaaaaaaaa000", version: 0, kind: "application", storage: "built-in user", contents: [{ content_id: "00", size: 900, content_type: 5 }] }] }] },
      meta: { "0100aaaaaaaaa000": { name: "Lantern Lake", publisher: "Paper Lantern", display_version: "1.2.0", icon_path: "/cache/icons/a.jpg", icon_source: "card", name_source: "control", name_state: "known" } },
      recorded_on_card: 18,
    });
    handlers.cmd_games_icon = () => "data:image/jpeg;base64,AAAA";
    const view = await createRealApi().emummcGames("card:SWITCH2");
    expect(view).toMatchObject({ applicable: true, readable: true, firmware: "20.5.0", recordedOnCard: 18 });
    expect(view.games).toHaveLength(1);
    expect(view.games[0]).toMatchObject({ name: "Lantern Lake", publisher: "Paper Lantern", iconUrl: "data:image/jpeg;base64,AAAA", iconSource: "card", nameSource: "card" });
    expect(callOf("cmd_games_emummc_games")?.args).toEqual({ target: { image: "card:SWITCH2" } });
  });

  it("plans removing only the chosen extras: one record each, no cascade, each named in the review, an archived one as a leftover entry", async () => {
    handlers.cmd_games_installed = () => withParts;
    handlers.cmd_games_uninstall_bulk_plan = () => ({
      items: [X1, X2].map((id) => ({ title_id: id, cascade: false, plan: { refusals: [], warnings: [] }, game: null, covered_by: null })),
      executable: true,
      refusals: [],
      export: { planned: false, dir: null, needed_bytes: 0, free_bytes: null, over_by_bytes: 0 },
      totals: { games: 2, records: 2, frees_bytes: 500, sd_card_titles: 2 },
      plan_hash: "pick-1",
    });
    const api = createRealApi();
    await api.listGames("card:SWITCHTEST");
    const plan = await api.planRemoveMany("card:SWITCHTEST", [{ gameId: APP, parts: "extras", titleIds: [X1, X2.toUpperCase()] }], { exportFirst: false });
    expect(callOf("cmd_games_uninstall_bulk_plan")?.args).toMatchObject({ items: [{ title_id: X1, cascade: false }, { title_id: X2, cascade: false }] });
    expect(plan.removal?.games.map((g) => [g.what, g.partKind, g.archived === true])).toEqual([
      [t("extras.line", { number: 1, name: "Expansion Pass" }), "extra", false],
      [t("plan.what.leftoverPart"), "extra", true],
    ]);
  });
});

describe("archived games (the console keeps an entry, the files are gone)", () => {
  const ARCH = "01007bb017812000";
  const NOMEAT = "0100ccccdddde000";
  const hollow = (id: string, kind: string, version: number) => ({ title_id: id, version, kind, storage: "sd card", in_content_db: false, contents: [] });
  const archivedView = {
    ...installed,
    inventory: {
      apps: [
        ...installed.inventory.apps,
        { application_id: ARCH, archived: true, records: [hollow(ARCH, "application", 0), hollow("01007bb017812800", "patch", 196608)] },
        { application_id: NOMEAT, archived: true, records: [hollow(NOMEAT, "application", 0)] },
        // Lost only its update: a real installation with something missing, not archived.
        { application_id: "0100853015e86000", archived: false, records: [{ title_id: "0100853015e86000", version: 0, kind: "application", storage: "built-in user", in_content_db: true, contents: [{ size: 50 }] }, hollow("0100853015e86800", "patch", 65536)] },
      ],
    },
    meta: {
      ...installed.meta,
      // The console's own cache knew this one's name and picture; it has no problem.
      [ARCH]: { name: "Portal", publisher: "Valve Corporation", display_version: "1.0.3", archived: true, name_source: "console_cache", problem: null, sizes: { total: 0 } },
      [NOMEAT]: { archived: true, problem: null, sizes: { total: 0 } },
    },
  };

  it("lists them as archived: no problem, no size, the cached name, else a plain stand-in from the id (never 'Unnamed game')", async () => {
    handlers.cmd_games_installed = () => archivedView;
    const games = await createRealApi().listGames("card:SWITCHTEST");
    const named = games.find((g) => g.id === ARCH);
    expect(named).toMatchObject({ name: "Portal", publisher: "Valve Corporation", archived: true, sizeBytes: 0, problems: [] });
    const unnamed = games.find((g) => g.id === NOMEAT);
    expect(unnamed?.name).toBe(t("games.archived.name", { id: "0100…E000" }));
    expect(unnamed?.name).not.toContain(t("games.unnamed"));
    expect(unnamed).toMatchObject({ archived: true, problems: [] });
    // The installed game is untouched, and the one that only lost its update is still a real problem.
    expect(games.find((g) => g.id === APP)?.archived).toBeUndefined();
    const damaged = games.find((g) => g.id === "0100853015e86000");
    expect(damaged?.archived).toBeUndefined();
    // Its update is only an archived part (no files, not listed): the game is fine, so no problem.
    expect(damaged?.problems).toEqual([]);
    expect(damaged?.parts.map((p) => [p.kind, p.archived === true])).toEqual([["base", false], ["update", true]]);
    // A record that HAS files but is not listed is still a real problem.
    handlers.cmd_games_installed = () => ({
      ...archivedView,
      inventory: { apps: [{ application_id: APP, records: [{ title_id: APP, version: 0, kind: "application", storage: "built-in user", in_content_db: false, contents: [{ size: 10 }] }] }] },
    });
    const broken = await createRealApi().listGames("card:SWITCHTEST");
    expect(broken[0].problems.map((p) => p.code)).toEqual(["not_listed"]);
  });

  it("holds back removing just an archived update (a step no console lab confirmed), and removes the whole game as before", async () => {
    handlers.cmd_games_installed = () => archivedView;
    const NMS = "0100853015e86000";
    const NMS_PATCH = "0100853015e86800";
    handlers.cmd_games_uninstall_bulk_plan = () => ({
      items: [{ title_id: NMS_PATCH, cascade: false, plan: { refusals: [], warnings: [], archived: false, steps: [{ lab_verified: false }] }, game: { storage: "mixed", archived: false, sizes: { total: 0 }, frees_bytes: 0 }, covered_by: null }],
      executable: true,
      refusals: [],
      export: { planned: false, dir: null, needed_bytes: 0, free_bytes: null, over_by_bytes: 0 },
      totals: { games: 1, archived_games: 0, records: 1, frees_bytes: 0, sd_card_titles: 1 },
      plan_hash: "part-1",
    });
    const api = createRealApi();
    await api.listGames("card:SWITCHTEST");
    const plan = await api.planRemoveMany("card:SWITCHTEST", [{ gameId: NMS, parts: "archivedUpdate" }], { exportFirst: true, exportDir: "/copies" });
    // Only the archived update record goes, one record, no cascade, and nothing is copied first.
    expect(callOf("cmd_games_uninstall_bulk_plan")?.args).toEqual({ target: { image: "card:SWITCHTEST" }, items: [{ title_id: NMS_PATCH, cascade: false }], options: { keep_tickets: true } });
    expect(plan.removal?.games[0]).toMatchObject({ archived: true, what: t("plan.what.leftoverPart") });
    expect(plan.refusals.map((r) => r.code)).toContain("unproven");
  });

  it("plans removing archived games as leftover entries: no copy is asked for, nothing is said to be freed", async () => {
    handlers.cmd_games_installed = () => archivedView;
    handlers.cmd_games_uninstall_bulk_plan = () => ({
      items: [
        { title_id: ARCH, cascade: true, plan: { refusals: [], warnings: [], archived: true }, game: { name: "Portal", storage: "sd card", on_sd: true, archived: true, sizes: { total: 0 }, frees_bytes: 0 }, covered_by: null },
        { title_id: NOMEAT, cascade: true, plan: { refusals: [], warnings: [], archived: true }, game: { storage: "sd card", on_sd: true, archived: true, sizes: { total: 0 }, frees_bytes: 0 }, covered_by: null },
      ],
      executable: true,
      refusals: [],
      export: { planned: false, dir: null, needed_bytes: 0, free_bytes: null, over_by_bytes: 0 },
      totals: { games: 2, archived_games: 2, records: 3, frees_bytes: 0, sd_card_titles: 0 },
      plan_hash: "arch-1",
    });
    const api = createRealApi();
    await api.listGames("card:SWITCHTEST");
    const plan = await api.planRemoveMany("card:SWITCHTEST", [{ gameId: ARCH, parts: "everything" }, { gameId: NOMEAT, parts: "everything" }], { exportFirst: true, exportDir: "/copies" });
    // Archived games have no files, so the "save a copy first" option is not sent to the engine.
    expect(callOf("cmd_games_uninstall_bulk_plan")?.args).toEqual({ target: { image: "card:SWITCHTEST" }, items: [{ title_id: ARCH, cascade: true }, { title_id: NOMEAT, cascade: true }], options: { keep_tickets: true } });
    expect(plan.removal?.games.map((g) => [g.name, g.what, g.archived, g.freesBytes])).toEqual([["Portal", t("plan.what.leftover"), true, 0], [t("games.archived.name", { id: "0100…E000" }), t("plan.what.leftover"), true, 0]]);
    expect(plan).toMatchObject({ kind: "remove", id: "arch-1", bytesFreed: 0 });
    // Removing then goes through the same build, apply and check as any removal, with no card-side finish step.
    handlers.cmd_games_uninstall_bulk_build = () => ({ plan_hash: "arch-1", delta: { path: "/d/rm.delta", ranges: 1, bytes: 1, delta_id: "rm-delta" }, report: { items: [], exports: [], sd_cleanup: null }, note: null });
    handlers.cmd_games_delta_apply = () => ({ applied: true, undo_file: "/d/undo-rm", output: "" });
    handlers.cmd_games_delta_verify = () => ({ identity_matches: true, ready_to_apply: false, already_applied: true });
    const result = await api.runPlan("card:SWITCHTEST", plan.id);
    expect(names()).not.toContain("cmd_games_uninstall_finish");
    expect(callOf("cmd_games_uninstall_bulk_build")?.args).toMatchObject({ confirm: "arch-1", items: [{ title_id: ARCH, cascade: true }, { title_id: NOMEAT, cascade: true }] });
    expect(result.removed).toEqual(["Portal", t("games.archived.name", { id: "0100…E000" })]);
  });
});

describe("library scan", () => {
  const scanned = {
    sources: [{ label: "Server", path: "/srv", enabled: true, readable: true, files_found: 7 }],
  };
  const libPlan = {
    plan: {
      actions: [
        { kind: "install", application_id: "0100bbbb00000000", bytes: 5000, selected: true, package: { path: "/srv/new.nsp", source: "Server", display_hint: "New Game", size_bytes: 5000 }, storage: "sd", verdict: { installable: true } },
        { kind: "update", application_id: APP, to_version: 65536 * 3, bytes: 300, selected: true, package: { path: "/srv/upd.nsp", source: "Server", display_hint: "Update", size_bytes: 300 }, storage: "nand", verdict: { installable: true } },
        { kind: "add_dlc", application_id: APP, bytes: 50, selected: true, package: { path: "/srv/dlc.nsp", source: "Server", display_hint: "Pack", size_bytes: 50 }, storage: "nand", verdict: { installable: false } },
      ],
      blocked: [{ application_id: "0100cccc00000000", package: { path: "/srv/bad.nsp", display_hint: "Broken", source: "Server" } }],
    },
  };

  it("finds the keys itself, scans, plans and reports plain found games", async () => {
    handlers.cmd_games_library_scan = () => scanned;
    handlers.cmd_games_library_plan = () => libPlan;
    const api = createRealApi();
    const seen: string[] = [];
    const found = await api.scanLibrary("card:SWITCHTEST", (p) => seen.push(p.message));
    expect(callOf("cmd_games_library_scan")?.args).toEqual({ keys: "/ws/keys/prod.keys", request: { rescan: false } });
    expect(callOf("cmd_games_library_plan")?.args).toMatchObject({ target: { image: "card:SWITCHTEST" }, request: { include_dlc: true, include_installs: true } });
    expect(found.map((f) => [f.name, f.state])).toEqual([
      ["New Game", "new"],
      ["Treasure Tides", "update"],
      ["Treasure Tides", "problem"],
      ["Broken", "problem"],
    ]);
    // The update shows up on the game in My Games afterwards.
    const games = await api.listGames("card:SWITCHTEST");
    expect(games[0].update).toMatchObject({ sizeBytes: 300 });
    expect((await api.librarySources())[0]).toMatchObject({ id: "Server", files: 7, reachable: true });
  });

  it("plans updates only for the games on the card, and keeps the extras and 2 GB settings", async () => {
    handlers.cmd_games_library_scan = () => scanned;
    handlers.cmd_games_library_plan = () => ({
      plan: {
        actions: [
          { kind: "update", application_id: APP, to_version: 65536 * 3, bytes: 300, selected: true, package: { path: "/srv/upd.nsp", source: "Server", display_hint: "Update", size_bytes: 300 }, storage: "nand", verdict: { installable: true } },
          { kind: "update", application_id: APP, to_version: 65536 * 4, bytes: 3_000_000_000, selected: true, package: { path: "/srv/big.nsp", source: "Server", display_hint: "Big update", size_bytes: 3_000_000_000 }, storage: "nand", verdict: { installable: true } },
          { kind: "add_dlc", application_id: APP, bytes: 50, selected: true, package: { path: "/srv/dlc.nsp", source: "Server", display_hint: "Pack", size_bytes: 50 }, storage: "nand", verdict: { installable: true } },
        ],
        blocked: [],
      },
    });
    handlers.cmd_games_install_plan = () => ({ packages: [], installable: true, bytes_to_copy: 300, plan_hash: "u-1" });
    const api = createRealApi();
    const result = await api.planUpdates("card:SWITCHTEST", [], { extras: false, skipOverBytes: 2_000_000_000 });
    expect(callOf("cmd_games_library_plan")?.args).toMatchObject({ request: { include_dlc: true, include_installs: false } });
    expect(result.skippedBig).toBe(1);
    expect(result.offers.map((o) => o.what)).toEqual([t("found.brings.update"), t("found.brings.update")]);
  });

  it("keeps what the person ticked on Add games when another screen scans (Update my games)", async () => {
    handlers.cmd_games_library_scan = () => scanned;
    handlers.cmd_games_library_plan = () => ({ plan: { actions: [], blocked: [] } });
    handlers.cmd_games_library_select = () => ({
      packages: [{ path: "/srv/Alpha/new.nsp", folder: "Server", application_id: "0100bbbb00000000", title_ids: [], storage: null, size_bytes: 700, whole_file: true }],
      games: [{ application_id: "0100bbbb00000000", label: "Alpha Quest", parts: [{ title_id: "0100bbbb00000000", kind: "application", version: 0, size_bytes: 700 }] }],
      refused: [],
      size_bytes: 700,
    });
    handlers.cmd_games_install_plan = () => ({ packages: [], installable: true, bytes_to_copy: 700, plan_hash: "keep-1" });
    const api = createRealApi();
    const item = { applicationId: "0100bbbb00000000" };
    await api.librarySelect("card:SWITCHTEST", [item]);
    const key = selectionKey(item);
    // Update my games looks again while the Add games ticks are still on screen.
    await api.scanLibrary("card:SWITCHTEST", undefined, { installs: false });
    await api.scanLibrary("card:SWITCHTEST", undefined, { installs: false });
    const plan = await api.planAdd("card:SWITCHTEST", { foundIds: [key], storage: "card" });
    expect(callOf("cmd_games_install_plan")?.args).toMatchObject({ packages: ["/srv/Alpha/new.nsp"] });
    expect(plan.id).toBe("keep-1");
  });

  it("drops what a library selection no longer finds, and replaces its own earlier scan results", async () => {
    handlers.cmd_games_library_scan = () => scanned;
    handlers.cmd_games_library_plan = () => libPlan;
    handlers.cmd_games_library_select = () => ({ packages: [], games: [], refused: [], size_bytes: 0 });
    handlers.cmd_games_install_plan = () => ({ packages: [], installable: true, bytes_to_copy: 0, plan_hash: "gone" });
    const api = createRealApi();
    const first = await api.scanLibrary("card:SWITCHTEST");
    // A selection that now finds nothing leaves nothing behind to plan from.
    await api.librarySelect("card:SWITCHTEST", [{ applicationId: "0100bbbb00000000" }]);
    await api.checkSpace("card:SWITCHTEST", { foundIds: [selectionKey({ applicationId: "0100bbbb00000000" })], storage: "card" });
    expect(names()).not.toContain("cmd_games_install_plan");
    // A later scan with nothing in it replaces the first scan's results: its ids are not kept for ever.
    handlers.cmd_games_library_plan = () => ({ plan: { actions: [], blocked: [] } });
    await api.scanLibrary("card:SWITCHTEST", undefined, { installs: false });
    await api.checkSpace("card:SWITCHTEST", { foundIds: [first[0].id], storage: "card" });
    expect(names()).not.toContain("cmd_games_install_plan");
  });

  it("counts the updates the card has no room for, with the room they need, instead of dropping them", async () => {
    handlers.cmd_games_library_scan = () => scanned;
    handlers.cmd_games_library_plan = () => ({
      plan: {
        actions: [
          { kind: "update", application_id: APP, to_version: 65536 * 3, bytes: 300, selected: true, package: { path: "/srv/upd.nsp", source: "Server", display_hint: "Update", size_bytes: 300 }, storage: "nand", verdict: { installable: true } },
          { kind: "update", application_id: "0100dddd00000000", to_version: 65536 * 2, bytes: 4000, selected: true, package: { path: "/srv/huge.nsp", source: "Server", display_hint: "Huge update", size_bytes: 4000 }, storage: "sd", verdict: { installable: false, no_space: true } },
          { kind: "add_dlc", application_id: APP, bytes: 700, selected: true, package: { path: "/srv/dlc.nsp", source: "Server", display_hint: "Pack", size_bytes: 700 }, storage: "sd", verdict: { installable: false, no_space: true } },
          { kind: "update", application_id: "0100eeee00000000", to_version: 65536, bytes: 0, selected: true, package: { path: "/srv/bad.nsp", source: "Server", display_hint: "Damaged", size_bytes: 10 }, storage: "sd", verdict: { installable: false, no_space: false } },
        ],
        blocked: [{ kind: "update", application_id: "0100ffff00000000", bytes: 1000, package: { path: "/srv/late.nsp", display_hint: "Late update", source: "Server" }, verdict: { no_space: true } }],
      },
    });
    handlers.cmd_games_install_plan = () => ({ packages: [], installable: true, bytes_to_copy: 300, plan_hash: "u-2" });
    const api = createRealApi();
    const result = await api.planUpdates("card:SWITCHTEST");
    // Two updates and one extra pack have no room (4000 + 700 + 1000); the damaged one is a different problem and is not counted here.
    expect(result.skippedNoSpace).toEqual({ count: 3, bytes: 5700 });
    // Only the update that fits is planned; nothing that has no room is sent to the install plan.
    expect(calls.filter((c) => c.command === "cmd_games_install_plan").flatMap((c) => c.args.packages as string[])).toEqual(["/srv/upd.nsp"]);
    // Extra content that is switched off is not counted as left out.
    const noExtras = await api.planUpdates("card:SWITCHTEST", [], { extras: false });
    expect(noExtras.skippedNoSpace).toEqual({ count: 2, bytes: 5000 });
  });

  it("still says what had no room when nothing at all can be updated", async () => {
    handlers.cmd_games_library_scan = () => scanned;
    handlers.cmd_games_library_plan = () => ({ plan: { actions: [], blocked: [{ kind: "update", application_id: "0100ffff00000000", bytes: 1000, package: { path: "/srv/late.nsp", display_hint: "Late update", source: "Server" }, verdict: { no_space: true } }] } });
    const result = await createRealApi().planUpdates("card:SWITCHTEST");
    expect(result.plan.items).toEqual([]);
    expect(result).toMatchObject({ skippedBig: 0, skippedNoSpace: { count: 1, bytes: 1000 } });
  });

  it("forwards progress events with done and total", async () => {
    handlers.cmd_games_library_scan = () => {
      progressHandler?.({ payload: { operation: "library_scan", stage: "scan", message: "Reading", done: 2, total: 9 } });
      return scanned;
    };
    handlers.cmd_games_library_plan = () => libPlan;
    const events: Array<{ done?: number; total?: number }> = [];
    await createRealApi().scanLibrary("card:SWITCHTEST", (p) => events.push(p));
    expect(events).toContainEqual(expect.objectContaining({ message: "Reading", done: 2, total: 9 }));
  });

  it("says the keys are missing before it scans anything", async () => {
    handlers.cmd_keys_status = () => ({ found: false, path: null });
    await expect(createRealApi().scanLibrary("card:SWITCHTEST")).rejects.toMatchObject({ error: { kind: "keys_missing" } });
    expect(names()).not.toContain("cmd_games_library_scan");
  });

  it("reads and saves the library sources, keeping what the engine already stores", async () => {
    handlers.cmd_games_library_config = () => ({ version: 1, sources: [{ label: "Server", path: "/srv", priority: 1, enabled: true, include: ["*.nsp"], exclude: [] }] });
    handlers.cmd_games_library_set_config = () => null;
    const api = createRealApi();
    const list = await api.librarySources();
    expect(list[0]).toMatchObject({ id: "Server", files: 0, reachable: true });
    await api.saveLibrarySources([{ ...list[0], enabled: false }]);
    expect(callOf("cmd_games_library_set_config")?.args).toEqual({ config: { version: 1, sources: [{ include: ["*.nsp"], exclude: [], label: "Server", path: "/srv", priority: 1, enabled: false }] } });
  });
});

describe("add, remove: plan, build, apply, check", () => {
  const installView = (hash: string) => ({
    packages: [{ package: "/srv/new.nsp", shape: "nsp", plan: { titles: [{ title_id: "0100bbbb00000000", version: 0, kind: "application", action: "add" }], refusals: [], warnings: [], bytes_to_copy: 5000 }, }],
    installable: true,
    bytes_to_copy: 5000,
    plan_hash: hash,
  });

  async function scanned(api: ReturnType<typeof createRealApi>) {
    handlers.cmd_games_library_scan = () => ({ sources: [] });
    handlers.cmd_games_library_plan = () => ({
      plan: { actions: [{ kind: "install", application_id: "0100bbbb00000000", bytes: 5000, selected: true, package: { path: "/srv/new.nsp", source: "Server", display_hint: "New Game", size_bytes: 5000 }, storage: "sd", verdict: { installable: true } }], blocked: [] },
    });
    return api.scanLibrary("card:SWITCHTEST");
  }

  it("builds with the plan hash, applies with the delta id, checks afterwards and keeps an undo", async () => {
    const api = createRealApi();
    const [game] = await scanned(api);
    handlers.cmd_games_install_plan = () => installView("hash-1");
    handlers.cmd_games_install_build = () => ({ plan_hash: "hash-1", delta: { path: "/d/a.delta", ranges: 3, bytes: 100, delta_id: "delta-1" }, report: {}, note: null });
    handlers.cmd_games_delta_apply = () => ({ applied: true, undo_file: "/d/undo-1", output: "" });
    handlers.cmd_games_delta_verify = () => ({ identity_matches: true, ready_to_apply: false, already_applied: true });
    const plan = await api.planAdd("card:SWITCHTEST", { foundIds: [game.id], storage: "card" });
    expect(plan.items[0]).toMatchObject({ gameName: "New Game", sizeBytes: 5000 });
    expect(callOf("cmd_games_install_plan")?.args).toEqual({ target: { image: "card:SWITCHTEST" }, packages: ["/srv/new.nsp"], options: { to_sd: true } });
    expect(plan.needsHelper).toBe(false);

    const messages: string[] = [];
    const result = await api.runPlan("card:SWITCHTEST", plan.id, (p) => messages.push(p.message));
    expect(callOf("cmd_games_install_build")?.args).toMatchObject({ confirm: "hash-1", output: {}, options: { to_sd: true } });
    expect(callOf("cmd_games_delta_apply")?.args).toEqual({ path: "/d/a.delta", confirm: "delta-1" });
    expect(callOf("cmd_games_delta_verify")?.args).toEqual({ path: "/d/a.delta", image: "card:SWITCHTEST" });
    expect(names().indexOf("cmd_games_install_build")).toBeLessThan(names().indexOf("cmd_games_delta_apply"));
    expect(messages).toEqual(expect.arrayContaining([t("run.step.build"), t("run.step.apply")]));
    expect(result).toMatchObject({ undoId: "/d/undo-1", summary: t("run.done") });
  });

  it("will not build anything when the permission helper is missing, and shows the setup command", async () => {
    const api = createRealApi();
    const [game] = await scanned(api);
    handlers.cmd_games_install_plan = () => installView("hash-2");
    const plan = await api.planAdd("card:SWITCHTEST", { foundIds: [game.id], storage: "card" });
    handlers.cmd_games_helper_status = () => ({ platform_supported: true, helper_installed: false, passwordless: null, setup_command: "sudo bash setup.sh" });
    await expect(api.runPlan("card:SWITCHTEST", plan.id)).rejects.toMatchObject({ error: { kind: "helper_missing", hint: "sudo bash setup.sh" } });
    expect(names()).not.toContain("cmd_games_install_build");
    expect((await api.helperStatus()).installed).toBe(false);
  });

  it("will not build anything when the installed permission helper is out of date, and shows the one command", async () => {
    const api = createRealApi();
    const [game] = await scanned(api);
    handlers.cmd_games_install_plan = () => installView("hash-2");
    const plan = await api.planAdd("card:SWITCHTEST", { foundIds: [game.id], storage: "card" });
    handlers.cmd_games_helper_status = () => ({ platform_supported: true, helper_installed: true, passwordless: true, ready: false, method: "helper_needs_reinstall", helper_state: "needs_reinstall", reinstall_reason: "the installed copy speaks card helper protocol 0", setup_command: "sudo switch-sd-mgr helper-install" });
    await expect(api.runPlan("card:SWITCHTEST", plan.id)).rejects.toMatchObject({ error: { kind: "helper_outdated", hint: "sudo switch-sd-mgr helper-install" } });
    expect(names()).not.toContain("cmd_games_install_build");
  });

  it("blocks the plan on a computer that cannot write to a card", async () => {
    const api = createRealApi();
    const [game] = await scanned(api);
    handlers.cmd_games_install_plan = () => installView("hash-3");
    handlers.cmd_games_helper_status = () => ({ platform_supported: false, helper_installed: false, passwordless: null, setup_command: "" });
    const plan = await api.planAdd("card:SWITCHTEST", { foundIds: [game.id], storage: "card" });
    expect(plan.refusals.map((r) => r.code)).toContain("no_direct_write");
  });

  it("maps the engine's refusals and warnings into plan words", async () => {
    const api = createRealApi();
    const [game] = await scanned(api);
    const view = installView("hash-4");
    view.packages[0].plan.refusals = [{ code: "personalized_ticket", message: "ticket is personalized" }] as never;
    view.packages[0].plan.warnings = ["the base game is not installed", "needs firmware 20.0.0"] as never;
    // An update on its own: the base really is missing from the card, so the warning stays.
    view.packages[0].plan.titles = [{ title_id: "0100000000010800", version: 65536, kind: "patch", action: "copy" }] as never;
    handlers.cmd_games_install_plan = () => view;
    const plan = await api.planAdd("card:SWITCHTEST", { foundIds: [game.id], storage: "card" });
    expect(plan.refusals).toEqual([expect.objectContaining({ code: "personal_ticket", gameName: "New Game" })]);
    expect(plan.warnings.map((w) => w.code)).toEqual(["no_base_game", "needs_newer_system"]);
  });

  it("does not warn that the game is missing when the same plan adds the game", async () => {
    const api = createRealApi();
    const [game] = await scanned(api);
    const view = installView("hash-5");
    view.packages[0].plan.warnings = ["the base game is not installed", "needs firmware 20.0.0"] as never;
    view.packages[0].plan.titles = [{ title_id: "0100000000010000", version: 0, kind: "application", action: "copy" }] as never;
    handlers.cmd_games_install_plan = () => view;
    const plan = await api.planAdd("card:SWITCHTEST", { foundIds: [game.id], storage: "card" });
    expect(plan.warnings.map((w) => w.code)).toEqual(["needs_newer_system"]);
  });

  it("refuses to run a plan it does not know, as a changed card", async () => {
    await expect(createRealApi().runPlan("card:SWITCHTEST", "nope")).rejects.toMatchObject({ error: { kind: "card_changed" } });
  });

  it("stops when cancelled and can ask the engine to cancel", async () => {
    const api = createRealApi();
    handlers.cmd_games_cancel = () => null;
    await api.cancel();
    expect(names()).toContain("cmd_games_cancel");
    expect(mapRustError({ code: "cancelled", message: "stopped" }).kind).toBe("cancelled");
  });
});

describe("move", () => {
  const movePlan = (hash: string, to: string, refusals: Array<[string, string]> = []) => ({
    plan: { application_id: APP, to, records: [{ title_id: APP, kind: "application", from: "console storage", bytes: 1000 }], steps: [{ kind: "copy_content", description: "copy", lab_verified: true }], refusals, warnings: ["could not check the free space"], bytes_to_copy: 1000, lab_verified: true },
    plan_hash: hash,
  });

  it("plans a move to the memory card with the four plain steps and the engine's token", async () => {
    handlers.cmd_games_move_plan = () => movePlan("mh-1", "sd");
    const api = createRealApi();
    await api.listGames("card:SWITCHTEST");
    const plan = await api.planMove("card:SWITCHTEST", APP, "card");
    expect(callOf("cmd_games_move_plan")?.args).toEqual({ target: { image: "card:SWITCHTEST" }, titleId: APP, to: "sd" });
    expect(plan).toMatchObject({ kind: "move", id: "mh-1" });
    expect(plan.steps).toHaveLength(4);
    expect(plan.steps?.[1]).toBe(t("move.step.permission"));
    expect(plan.warnings[0].code).toBe("space_unchecked");
    expect(plan.items[0].what).toBe(t("drawer.action.moveToCard"));
  });

  it("shows an engine refusal in plain words", async () => {
    handlers.cmd_games_move_plan = () => movePlan("mh-2", "nand", [["already_there", "all parts are already there"]]);
    const api = createRealApi();
    await api.listGames("card:SWITCHTEST");
    const plan = await api.planMove("card:SWITCHTEST", APP, "console");
    expect(plan.refusals).toEqual([expect.objectContaining({ code: "already_there" })]);
  });

  it("copies, applies the delta once, then finishes; there is no Undo, going back is moving back", async () => {
    handlers.cmd_games_move_plan = (args) => movePlan(args.to === "sd" ? "mh-3" : "mh-back", String(args.to));
    handlers.cmd_games_move_build = () => ({ plan_hash: "mh-3", delta: { path: "/d/move.delta", ranges: 2, bytes: 10, delta_id: "move-delta" }, report: {}, note: "files were copied" });
    handlers.cmd_games_delta_apply = () => ({ applied: true, undo_file: "/d/undo-move", output: "" });
    handlers.cmd_games_delta_verify = () => ({ identity_matches: true, ready_to_apply: false, already_applied: true });
    handlers.cmd_games_move_finish = () => ({ application: APP, pending: [], report: null, already_complete: true });
    const api = createRealApi();
    await api.listGames("card:SWITCHTEST");
    const plan = await api.planMove("card:SWITCHTEST", APP, "card");
    const messages: string[] = [];
    const result = await api.runPlan("card:SWITCHTEST", plan.id, (p) => messages.push(p.message));
    const order = names().filter((n) => ["cmd_games_move_build", "cmd_games_delta_apply", "cmd_games_move_finish"].includes(n));
    expect(order).toEqual(["cmd_games_move_build", "cmd_games_delta_apply", "cmd_games_move_finish"]);
    expect(callOf("cmd_games_move_build")?.args).toMatchObject({ titleId: APP, to: "sd", confirm: "mh-3", output: {} });
    expect(callOf("cmd_games_delta_apply")?.args).toEqual({ path: "/d/move.delta", confirm: "move-delta" });
    expect(callOf("cmd_games_move_finish")?.args).toMatchObject({ titleId: APP, to: "sd", confirm: APP });
    expect(messages).toEqual(expect.arrayContaining([t("move.step.copy.card"), t("move.step.permission"), t("move.step.tidy"), t("move.step.check")]));
    expect(result.undoId).toBeUndefined();

    // The raw undo file is the card writer's safety net: it is never listed as something to put back.
    handlers.cmd_games_undo_files = () => [{ path: "/d/undo-move", exists: true, delta_id: "u1", info: { description: "x", created: 5, label: "SWITCHTEST", bytes: 10 } }];
    expect(await api.listUndo("card:SWITCHTEST")).toEqual([]);
    expect(names()).not.toContain("cmd_games_move_journal");

    // Move back: the same commands with the other storage.
    calls.length = 0;
    const back = await api.planMove("card:SWITCHTEST", APP, "console");
    handlers.cmd_games_move_build = () => ({ plan_hash: "mh-back", delta: null, report: {}, note: null });
    await api.runPlan("card:SWITCHTEST", back.id);
    expect(callOf("cmd_games_move_plan")?.args).toMatchObject({ titleId: APP, to: "nand" });
    expect(callOf("cmd_games_move_build")?.args).toMatchObject({ titleId: APP, to: "nand", confirm: "mh-back" });
    expect(callOf("cmd_games_move_finish")?.args).toMatchObject({ titleId: APP, to: "nand", confirm: APP });
  });

  it("shows the card's free space after a move", async () => {
    handlers.cmd_games_move_plan = () => movePlan("mh-6", "sd");
    const api = createRealApi();
    await api.listGames("card:SWITCHTEST");
    expect((await api.planMove("card:SWITCHTEST", APP, "card")).freeAfterBytes).toBe(4e10 - 1000);
  });

  it("will not start a move when the permission step is not set up (nothing is copied)", async () => {
    handlers.cmd_games_move_plan = () => movePlan("mh-4", "sd");
    const api = createRealApi();
    await api.listGames("card:SWITCHTEST");
    const plan = await api.planMove("card:SWITCHTEST", APP, "card");
    handlers.cmd_games_helper_status = () => ({ platform_supported: true, helper_installed: true, passwordless: false, setup_command: "sudo bash setup.sh" });
    await expect(api.runPlan("card:SWITCHTEST", plan.id)).rejects.toMatchObject({ error: { kind: "helper_missing" } });
    expect(names()).not.toContain("cmd_games_move_build");
  });

  it("explains a stale move as a changed card", async () => {
    handlers.cmd_games_move_plan = () => movePlan("mh-5", "sd");
    handlers.cmd_games_move_build = () => reject("confirmation_required", "the confirmation does not match the current plan", "plan again");
    const api = createRealApi();
    await api.listGames("card:SWITCHTEST");
    const plan = await api.planMove("card:SWITCHTEST", APP, "card");
    await expect(api.runPlan("card:SWITCHTEST", plan.id)).rejects.toMatchObject({ error: { kind: "card_changed" } });
    expect(names()).not.toContain("cmd_games_delta_apply");
  });
});

describe("a move left half done (repair)", () => {
  const view = {
    application_id: APP,
    evidence: ["files are on both storages"],
    recorded_on: "console storage",
    choices: [
      { choice: "keep-on-console", ends_on: "console storage", to: "nand", summary: "Removes the extra copy.", plan_hash: "rh-keep", repair: { steps: [{ description: "check", lab_verified: true }], notes: [], bytes_involved: 0, safe: true } },
      { choice: "finish-move-to-card", ends_on: "memory card", to: "sd", summary: "Copies the missing files.", plan_hash: "rh-finish", repair: { steps: [{ description: "copy", lab_verified: true }], notes: ["could not check the free space"], bytes_involved: 1000, safe: true } },
    ],
  };

  it("offers both outcomes by name, each with its own review, and chooses nothing", async () => {
    handlers.cmd_games_move_repair_plan = () => view;
    const api = createRealApi();
    await api.listGames("card:SWITCHTEST");
    const repair = await api.planMoveRepair("card:SWITCHTEST", APP);
    expect(callOf("cmd_games_move_repair_plan")?.args).toEqual({ target: { image: "card:SWITCHTEST" }, titleId: APP });
    expect(repair.recordedOn).toBe("console");
    expect(repair.choices.map((c) => [c.id, c.endsOn, c.finishes])).toEqual([
      ["keep-on-console", "console", false],
      ["finish-move-to-card", "card", true],
    ]);
    expect(repair.choices[1].plan).toMatchObject({ id: "rh-finish", kind: "move" });
    expect(repair.choices[1].plan.items[0].what).toBe(t("repair.choice.finish-move-to-card"));
    expect(repair.choices[1].plan.warnings[0].code).toBe("space_unchecked");
  });

  it("runs the chosen outcome: build with its plan hash and name, apply once, finish with where the game ends up", async () => {
    handlers.cmd_games_move_repair_plan = () => view;
    handlers.cmd_games_move_repair_build = () => ({ plan_hash: "rh-finish", delta: { path: "/d/repair.delta", ranges: 1, bytes: 10, delta_id: "repair-delta" }, report: {}, note: null });
    handlers.cmd_games_delta_apply = () => ({ applied: true, undo_file: "/d/undo-repair", output: "" });
    handlers.cmd_games_delta_verify = () => ({ identity_matches: true, ready_to_apply: false, already_applied: true });
    handlers.cmd_games_move_finish = () => ({ application: APP, pending: [], report: null, already_complete: false });
    const api = createRealApi();
    await api.listGames("card:SWITCHTEST");
    const repair = await api.planMoveRepair("card:SWITCHTEST", APP);
    const result = await api.runPlan("card:SWITCHTEST", repair.choices[1].plan.id);
    const order = names().filter((n) => ["cmd_games_move_repair_build", "cmd_games_delta_apply", "cmd_games_move_finish"].includes(n));
    expect(order).toEqual(["cmd_games_move_repair_build", "cmd_games_delta_apply", "cmd_games_move_finish"]);
    expect(callOf("cmd_games_move_repair_build")?.args).toMatchObject({ titleId: APP, choice: "finish-move-to-card", confirm: "rh-finish" });
    expect(callOf("cmd_games_move_finish")?.args).toMatchObject({ titleId: APP, to: "sd", confirm: APP });
    expect(result.summary).toContain("Treasure Tides");
    expect(result.undoId).toBeUndefined();
  });

  it("takes the games of the half-done-move finding from the engine's repairs list, not from the words", async () => {
    const { mapHealth } = await import("./realMap");
    const finding = { code: "half_moved_game", severity: "problem", title: "", what_happened: "", still_safe: "", what_to_do: "", details: ["some words that are not an id"] };
    const report = mapHealth({ overall: "problem", headline: "", findings: [finding, { ...finding, code: "other" }], repairs: [{ application_id: APP }, { application_id: APP }] });
    expect(report.findings[0].repairGameIds).toEqual([APP]);
    expect(report.findings[1].repairGameIds).toBeUndefined();
  });

  it("shows the engine's own sentence and evidence for each choice", async () => {
    handlers.cmd_games_move_repair_plan = () => ({ ...view, note: "Nothing is deleted before the copy that stays is checked." });
    const api = createRealApi();
    await api.listGames("card:SWITCHTEST");
    const repair = await api.planMoveRepair("card:SWITCHTEST", APP);
    expect(repair.choices[0].engineSummary).toBe("Removes the extra copy.");
    expect(repair.evidence).toEqual(["files are on both storages"]);
    expect(repair.note).toContain("Nothing is deleted");
  });
});

describe("undo list", () => {
  it("lists the engine's undo files for this card, checks each against the card and puts one back", async () => {
    handlers.cmd_games_undo_files = () => [
      { path: "/d/undo-a", exists: true, delta_id: "ua", info: { description: "d", created: 300, label: "SWITCHTEST", bytes: 50 } },
      { path: "/d/undo-b", exists: true, delta_id: "ub", info: { description: "d", created: 200, label: "SWITCHTEST", bytes: 60 } },
      { path: "/d/undo-c", exists: true, delta_id: "uc", info: { description: "d", created: 100, label: "OTHER", bytes: 70 } },
      { path: "/d/undo-d", exists: true, delta_id: "ud", info: { description: "d", created: 90, bytes: 80 } },
    ];
    handlers.cmd_games_delta_verify = (args) => (args.path === "/d/undo-a" ? { identity_matches: true, ready_to_apply: true, already_applied: false } : { identity_matches: false, ready_to_apply: false, already_applied: false });
    handlers.cmd_games_delta_info = () => ({ delta_id: "ua" });
    handlers.cmd_games_undo = () => ({ applied: true, undo_file: "/d/undo-redo", output: "" });
    const api = createRealApi();
    const list = await api.listUndo("card:SWITCHTEST");
    expect(list.map((e) => [e.id, e.status])).toEqual([["/d/undo-a", "ready"], ["/d/undo-b", "blocked"]]);
    await api.undo("card:SWITCHTEST", "/d/undo-a");
    expect(callOf("cmd_games_undo")?.args).toEqual({ undoFile: "/d/undo-a", confirm: "ua" });
    // The undo's own undo file is bookkeeping and never shows up as a change.
    handlers.cmd_games_undo_files = () => [{ path: "/d/undo-redo", exists: true, delta_id: "ur", info: { description: "d", created: 400, label: "SWITCHTEST", bytes: 50 } }];
    expect(await api.listUndo("card:SWITCHTEST")).toEqual([]);
  });
});

describe("removing games (bulk, final, optional copy first)", () => {
  const bulkView = (extra: Record<string, unknown> = {}) => ({
    items: [
      { title_id: APP, cascade: true, plan: { refusals: [], warnings: [] }, game: { name: "Treasure Tides", storage: "sd card", on_sd: true, sizes: { total: 1200 }, frees_bytes: 1200 }, covered_by: null },
      { title_id: "0100bbbb00000000", cascade: true, plan: { refusals: [], warnings: [] }, game: { name: "Stencil Art", storage: "built-in user", on_sd: false, sizes: { total: 800 }, frees_bytes: 800 }, covered_by: null },
    ],
    executable: true,
    refusals: [],
    export: { planned: false, dir: null, needed_bytes: 0, free_bytes: null, over_by_bytes: 0 },
    totals: { games: 2, records: 3, frees_bytes: 2000, sd_card_titles: 1 },
    plan_hash: "bulk-1",
    ...extra,
  });
  const withGames = async () => {
    handlers.cmd_games_installed = () => ({
      ...installed,
      inventory: { apps: [installed.inventory.apps[0], { application_id: "0100bbbb00000000", records: [{ title_id: "0100bbbb00000000", version: 0, kind: "application", storage: "built-in user", contents: [{ size: 800 }] }] }] },
      meta: { ...installed.meta, "0100bbbb00000000": { name: "Stencil Art" } },
    });
    const api = createRealApi();
    await api.listGames("card:SWITCHTEST");
    return api;
  };
  const runnable = () => {
    handlers.cmd_games_uninstall_bulk_build = () => ({ plan_hash: "bulk-1", delta: { path: "/d/rm.delta", ranges: 1, bytes: 1, delta_id: "rm-delta" }, report: { items: [], exports: [], sd_cleanup: { pending: true, titles: [APP], files: 3 } }, note: null });
    handlers.cmd_games_delta_apply = () => ({ applied: true, undo_file: "/d/undo-rm", output: "" });
    handlers.cmd_games_delta_verify = () => ({ identity_matches: true, ready_to_apply: false, already_applied: true });
    handlers.cmd_games_uninstall_finish = () => ({ application: APP, titles: [], already_complete: false, report: { files_deleted: 3 } });
  };

  it("plans many games at once: one plan hash, every game by name, what it frees", async () => {
    handlers.cmd_games_uninstall_bulk_plan = () => bulkView();
    const api = await withGames();
    const plan = await api.planRemoveMany("card:SWITCHTEST", [{ gameId: APP, parts: "everything" }, { gameId: "0100bbbb00000000", parts: "everything" }], { exportFirst: false });
    expect(callOf("cmd_games_uninstall_bulk_plan")?.args).toEqual({ target: { image: "card:SWITCHTEST" }, items: [{ title_id: APP, cascade: true }, { title_id: "0100bbbb00000000", cascade: true }], options: { keep_tickets: true } });
    expect(plan).toMatchObject({ kind: "remove", id: "bulk-1", bytesFreed: 2000 });
    expect(plan.removal?.games.map((g) => [g.name, g.sizeBytes, g.freesBytes])).toEqual([["Treasure Tides", 1200, 1200], ["Stencil Art", 800, 800]]);
    expect(plan.removal?.export).toBeUndefined();
  });

  it("removes with ONE delta, then the card's half, then reads the card back; no undo is kept", async () => {
    handlers.cmd_games_uninstall_bulk_plan = () => bulkView();
    runnable();
    const api = await withGames();
    const plan = await api.planRemoveMany("card:SWITCHTEST", [{ gameId: APP, parts: "everything" }, { gameId: "0100bbbb00000000", parts: "everything" }], { exportFirst: false });
    const messages: string[] = [];
    const result = await api.runPlan("card:SWITCHTEST", plan.id, (p) => messages.push(p.message));
    const order = names().filter((n) => ["cmd_games_uninstall_bulk_build", "cmd_games_delta_apply", "cmd_games_delta_verify", "cmd_games_uninstall_finish"].includes(n));
    expect(order).toEqual(["cmd_games_uninstall_bulk_build", "cmd_games_delta_apply", "cmd_games_delta_verify", "cmd_games_uninstall_finish"]);
    expect(names().filter((n) => n === "cmd_games_uninstall_bulk_build" || n === "cmd_games_delta_apply")).toHaveLength(2);
    expect(callOf("cmd_games_uninstall_bulk_build")?.args).toMatchObject({ confirm: "bulk-1", output: {}, items: [{ title_id: APP, cascade: true }, { title_id: "0100bbbb00000000", cascade: true }] });
    expect(callOf("cmd_games_delta_apply")?.args).toEqual({ path: "/d/rm.delta", confirm: "rm-delta" });
    // Once for the whole bulk, with a title id as the confirmation.
    expect(calls.filter((c) => c.command === "cmd_games_uninstall_finish")).toHaveLength(1);
    expect(callOf("cmd_games_uninstall_finish")?.args).toEqual({ target: { image: "card:SWITCHTEST" }, titleId: APP, confirm: APP });
    expect(messages).toEqual(expect.arrayContaining([t("remove.step.build"), t("remove.step.finish")]));
    expect(result).toMatchObject({ removed: ["Treasure Tides", "Stencil Art"], summary: t("run.done") });
    expect(result.undoId).toBeUndefined();
    // The delta's undo file would restore records without files: never offered.
    handlers.cmd_games_undo_files = () => [{ path: "/d/undo-rm", exists: true, delta_id: "u", info: { description: "x", created: 5, label: "SWITCHTEST", bytes: 10 } }];
    expect(await api.listUndo("card:SWITCHTEST")).toEqual([]);
  });

  it("skips the card's half when nothing is on the card", async () => {
    handlers.cmd_games_uninstall_bulk_plan = () => bulkView();
    runnable();
    handlers.cmd_games_uninstall_bulk_build = () => ({ plan_hash: "bulk-1", delta: { path: "/d/rm.delta", ranges: 1, bytes: 1, delta_id: "rm-delta" }, report: { items: [], exports: [], sd_cleanup: null }, note: null });
    const api = await withGames();
    const plan = await api.planRemoveMany("card:SWITCHTEST", [{ gameId: "0100bbbb00000000", parts: "everything" }], { exportFirst: false });
    await api.runPlan("card:SWITCHTEST", plan.id);
    expect(names()).not.toContain("cmd_games_uninstall_finish");
  });

  it("removes only an update or only extra content, one record each, without the cascade", async () => {
    handlers.cmd_games_uninstall_bulk_plan = () => bulkView();
    const api = await withGames();
    await api.planRemoveMany("card:SWITCHTEST", [{ gameId: APP, parts: "update" }], { exportFirst: false });
    expect(callOf("cmd_games_uninstall_bulk_plan")?.args).toMatchObject({ items: [{ title_id: PATCH, cascade: false }] });
  });

  it("saves a copy first: export options go to the engine, the folder check is shown, and the copies are reported", async () => {
    handlers.cmd_games_uninstall_bulk_plan = () => bulkView({ export: { planned: true, dir: "/backup", jobs: [], needed_bytes: 2000, free_bytes: 5000, over_by_bytes: 0 } });
    runnable();
    handlers.cmd_games_uninstall_bulk_build = () => ({ plan_hash: "bulk-1", delta: { path: "/d/rm.delta", ranges: 1, bytes: 1, delta_id: "rm-delta" }, report: { items: [], exports: [{ application_id: APP, name: "Treasure Tides", path: "/backup/Treasure Tides [0100aaaa00000000]", files: [], bytes: 1200 }], sd_cleanup: null }, note: null });
    const api = await withGames();
    const plan = await api.planRemoveMany("card:SWITCHTEST", [{ gameId: APP, parts: "everything" }], { exportFirst: true, exportDir: "/backup" });
    expect(callOf("cmd_games_uninstall_bulk_plan")?.args).toMatchObject({ options: { keep_tickets: true, export_first: true, export_dir: "/backup" } });
    expect(plan.removal?.export).toEqual({ planned: true, dir: "/backup", neededBytes: 2000, freeBytes: 5000, overByBytes: 0, fits: true });
    const result = await api.runPlan("card:SWITCHTEST", plan.id);
    expect(callOf("cmd_games_uninstall_bulk_build")?.args).toMatchObject({ options: { export_first: true, export_dir: "/backup" } });
    expect(result.copies).toEqual(["/backup/Treasure Tides [0100aaaa00000000]"]);
  });

  it("blocks when the copies do not fit the folder, and says what is wrong in plain words per title", async () => {
    handlers.cmd_games_uninstall_bulk_plan = () =>
      bulkView({
        executable: false,
        refusals: [{ title_id: "", code: "no_space", message: "the exports need 2000 bytes" }, { title_id: APP, code: "sd_storage", message: "the SD side is not available" }, { title_id: "0100bbbb00000000", code: "not_installed", message: "is not installed" }],
        export: { planned: true, dir: "/backup", jobs: [], needed_bytes: 2000, free_bytes: 500, over_by_bytes: 1500 },
      });
    const api = await withGames();
    const plan = await api.planRemoveMany("card:SWITCHTEST", [{ gameId: APP, parts: "everything" }, { gameId: "0100bbbb00000000", parts: "everything" }], { exportFirst: true, exportDir: "/backup" });
    expect(plan.removal?.export).toMatchObject({ overByBytes: 1500, fits: false });
    expect(plan.refusals.map((r) => [r.code, r.gameName])).toEqual([["export_no_space", undefined], ["sd_unavailable", "Treasure Tides"], ["not_installed", "Stencil Art"]]);
  });

  it("maps an engine failure of the export to a plain message and removes nothing", async () => {
    handlers.cmd_games_uninstall_bulk_plan = () => bulkView();
    runnable();
    handlers.cmd_games_uninstall_bulk_build = () => reject("refused", "The export of X did not work (disk full), so nothing was removed from the card.");
    const api = await withGames();
    const plan = await api.planRemoveMany("card:SWITCHTEST", [{ gameId: APP, parts: "everything" }], { exportFirst: false });
    await expect(api.runPlan("card:SWITCHTEST", plan.id)).rejects.toMatchObject({ error: { kind: "export_failed" } });
    expect(names()).not.toContain("cmd_games_delta_apply");
  });

  it("explains the refusal of a raw undo of a finished move or removal in plain words", () => {
    expect(mapRustError({ code: "refused", message: "This undo file belongs to a move that was already finished: move the game back instead", hint: "move_plan" }).kind).toBe("move_back");
    expect(mapRustError({ code: "refused", message: "This undo file belongs to a removal that was already finished" }).kind).toBe("removal_final");
  });
});

describe("space check before installing", () => {
  const view = (over: number) => ({
    packages: [
      { package: "/srv/a.nsp", shape: "nsp", size_bytes: 3000, needed_bytes: 3000, plan: { titles: [{ title_id: "1", version: 0, kind: "application", action: "add" }], refusals: [], warnings: [], bytes_to_copy: 3000 } },
      { package: "/srv/b.nsp", shape: "nsp", size_bytes: 1000, needed_bytes: 1000, plan: { titles: [{ title_id: "2", version: 0, kind: "application", action: "add" }], refusals: [], warnings: [], bytes_to_copy: 1000 } },
    ],
    installable: over === 0,
    bytes_to_copy: 4000,
    space: { nand: { needed_bytes: 0, free_bytes: 9000, over_by_bytes: 0, fits: true }, sd: { needed_bytes: 4000, free_bytes: 4000 - over, over_by_bytes: over, fits: over === 0 } },
    refusals: over > 0 ? [{ code: "no_space", message: "does not fit" }] : [],
    deselect_to_fit: over > 0 ? ["/srv/a.nsp"] : [],
    plan_hash: "inst-1",
  });
  const scan = async (api: ReturnType<typeof createRealApi>) => {
    handlers.cmd_games_library_scan = () => ({ sources: [] });
    handlers.cmd_games_library_plan = () => ({
      plan: {
        actions: [
          { kind: "install", application_id: "1", bytes: 3000, selected: true, package: { path: "/srv/a.nsp", source: "S", display_hint: "Big Game", size_bytes: 3000 }, storage: "sd", verdict: { installable: true } },
          { kind: "install", application_id: "2", bytes: 1000, selected: true, package: { path: "/srv/b.nsp", source: "S", display_hint: "Small Game", size_bytes: 1000 }, storage: "sd", verdict: { installable: true } },
        ],
        blocked: [{ kind: "install", application_id: "3", bytes: 9000, package: { path: "/srv/c.nsp", display_hint: "Huge Game", source: "S" }, verdict: { no_space: true } }],
        space: { nand: { needed_bytes: 0, free_bytes: 1, over_by_bytes: 0, fits: true }, sd: { needed_bytes: 13000, free_bytes: 4000, over_by_bytes: 9000, fits: false } },
      },
    });
    return api.scanLibrary("card:SWITCHTEST");
  };

  it("marks a package that does not fit as 'does not fit', not as damaged", async () => {
    const found = await scan(createRealApi());
    expect(found.find((f) => f.name === "Huge Game")).toMatchObject({ state: "problem", problem: "no_space", sizeBytes: 9000 });
  });

  it("checks the space of the chosen storage and suggests what to deselect (as ids the screen can untick)", async () => {
    const api = createRealApi();
    const found = await scan(api);
    handlers.cmd_games_install_plan = () => view(500);
    const check = await api.checkSpace("card:SWITCHTEST", { foundIds: found.filter((f) => f.state === "new").map((f) => f.id), storage: "card" });
    expect(callOf("cmd_games_install_plan")?.args).toMatchObject({ packages: ["/srv/a.nsp", "/srv/b.nsp"], options: { to_sd: true } });
    expect(check).toMatchObject({ storage: "card", neededBytes: 4000, freeBytes: 3500, overByBytes: 500, fits: false });
    expect(check.suggestions).toEqual([{ id: found[0].id, name: "Big Game", sizeBytes: 3000 }]);
  });

  it("puts the space check and the engine's refusal on the plan, which blocks the Add button", async () => {
    const api = createRealApi();
    const found = await scan(api);
    handlers.cmd_games_install_plan = () => view(500);
    const plan = await api.planAdd("card:SWITCHTEST", { foundIds: [found[0].id, found[1].id], storage: "card" });
    expect(plan.space).toMatchObject({ fits: false, overByBytes: 500 });
    expect(plan.refusals.map((r) => r.code)).toContain("no_space");
    handlers.cmd_games_install_plan = () => view(0);
    const fine = await api.planAdd("card:SWITCHTEST", { foundIds: [found[0].id, found[1].id], storage: "card" });
    expect(fine.space).toMatchObject({ fits: true, neededBytes: 4000 });
    expect(fine.freeAfterBytes).toBe(0);
  });

  it("shows no bar and blocks nothing when the free space is unknown", async () => {
    const api = createRealApi();
    const found = await scan(api);
    const unknown = view(0);
    unknown.space.sd = { needed_bytes: 4000, free_bytes: null as never, over_by_bytes: 0, fits: false };
    handlers.cmd_games_install_plan = () => unknown;
    const check = await api.checkSpace("card:SWITCHTEST", { foundIds: [found[0].id], storage: "card" });
    expect(check).toMatchObject({ freeBytes: null, fits: true, overByBytes: 0 });
  });
});

describe("safe fixes", () => {
  const fixView = { safe_fixes: { archive_bits: ["a/b"], empty_hash_folders: ["c", "d"] }, findings: [], archive_bits: 1, empty_folders: 2, fixable: true, plan_hash: "fx-1" };

  it("plans, builds with the plan hash and applies the delta; there is no finish step", async () => {
    handlers.cmd_games_fix_plan = () => fixView;
    handlers.cmd_games_fix_build = () => ({ plan_hash: "fx-1", delta: { path: "/d/fix.delta", ranges: 1, bytes: 1, delta_id: "fix-delta" }, report: { archive_bits_set: 1, empty_folders_removed: 2 }, note: null });
    handlers.cmd_games_delta_apply = () => ({ applied: true, undo_file: "/d/undo-fix", output: "", notes: [] });
    handlers.cmd_games_delta_verify = () => ({ identity_matches: true, ready_to_apply: false, already_applied: true });
    const api = createRealApi();
    const plan = await api.planFix("card:SWITCHTEST");
    expect(callOf("cmd_games_fix_plan")?.args).toEqual({ target: { image: "card:SWITCHTEST" } });
    expect(plan).toMatchObject({ kind: "fix", id: "fx-1", changesCard: true });
    expect(plan.items.map((i) => i.gameName)).toEqual([t("fix.item.archive_bits"), t("fix.item.empty_folders")]);
    const result = await api.runPlan("card:SWITCHTEST", plan.id);
    expect(callOf("cmd_games_fix_build")?.args).toEqual({ target: { image: "card:SWITCHTEST" }, output: {}, confirm: "fx-1" });
    expect(callOf("cmd_games_delta_apply")?.args).toEqual({ path: "/d/fix.delta", confirm: "fix-delta" });
    expect(names().filter((n) => n.includes("finish"))).toEqual([]);
    expect(result.undoId).toBe("/d/undo-fix");
    // Undo of a fix is the plain undo file.
    handlers.cmd_games_delta_info = () => ({ delta_id: "uf" });
    handlers.cmd_games_undo = () => ({ applied: true, undo_file: "/d/redo", output: "", notes: [] });
    await api.undo("card:SWITCHTEST", "/d/undo-fix");
    expect(callOf("cmd_games_undo")?.args).toEqual({ undoFile: "/d/undo-fix", confirm: "uf" });
  });

  it("has nothing to run when the card is already tidy", async () => {
    handlers.cmd_games_fix_plan = () => ({ ...fixView, safe_fixes: { archive_bits: [], empty_hash_folders: [] }, archive_bits: 0, empty_folders: 0, fixable: false });
    const api = createRealApi();
    const plan = await api.planFix("card:SWITCHTEST");
    expect(plan.items).toEqual([]);
    expect(plan.changesCard).toBe(false);
    await expect(api.runPlan("card:SWITCHTEST", plan.id)).rejects.toMatchObject({ error: { kind: "card_changed" } });
  });
});

describe("waiting list", () => {
  const view = {
    path: "/q.json",
    queue: {
      items: [
        { id: 1, operation: { kind: "install", package: "/srv/New Game.nsp" }, target: { image: "card:SWITCHTEST" }, state: { state: "pending" }, attempts: 0, note: null },
        { id: 2, operation: { kind: "move", title_id: APP, to: "sd" }, target: { image: "card:SWITCHTEST" }, state: { state: "finishing", delta: "/d", delta_id: "x" }, attempts: 1, note: "needs attention: tidy failed" },
        { id: 3, operation: { kind: "uninstall", title_id: APP }, target: { image: "card:SWITCHTEST" }, state: { state: "done" }, attempts: 1, note: null },
      ],
    },
    state_text: { 1: "waiting", 2: "needs attention: tidy failed", 3: "done" },
  };

  it("shows each job in plain words, with the tidy-up state of a move", async () => {
    handlers.cmd_queue_list = () => view;
    const api = createRealApi();
    await api.listGames("card:SWITCHTEST");
    const items = await api.listQueue();
    expect(items.map((i) => [i.what, i.state])).toEqual([
      [t("queue.what.install", { name: "New Game" }), "waiting"],
      [t("queue.what.move.card", { name: "Treasure Tides" }), "attention"],
      [t("queue.what.uninstall", { name: "Treasure Tides" }), "done"],
    ]);
    expect(items[1].note).toBe("needs attention: tidy failed");
  });

  it("runs the list with the person's yes and reports what still needs a look", async () => {
    handlers.cmd_queue_list = () => view;
    handlers.cmd_queue_run = () => ({ dry_run: false, batches: [], waiting_for_apply: [], failed: [], cancelled: false, finished: false });
    handlers.cmd_queue_clear = () => 1;
    const api = createRealApi();
    const outcome = await api.runQueue();
    expect(callOf("cmd_queue_run")?.args).toEqual({ dryRun: false, apply: true, confirmed: true });
    expect(outcome).toEqual({ summary: t("queue.done.attention", { count: 1 }), attention: 1 });
    expect(await api.clearQueue()).toBe(1);
    expect(callOf("cmd_queue_clear")?.args).toEqual({ all: false });
  });

  it("will not run without the permission step", async () => {
    handlers.cmd_games_helper_status = () => ({ platform_supported: true, helper_installed: false, passwordless: null, setup_command: "sudo bash setup.sh" });
    await expect(createRealApi().runQueue()).rejects.toMatchObject({ error: { kind: "helper_missing" } });
    expect(names()).not.toContain("cmd_queue_run");
  });
});

describe("card health, space and firmware", () => {
  const health = {
    overall: "needs_attention",
    headline: "A few things to look at",
    findings: [
      { code: "files_verified", severity: "good", title: "All good", what_happened: "Files read fine.", still_safe: "Nothing changed.", what_to_do: "Nothing.", details: [], bytes: null, safe_fix: false },
      { code: "leftover_files", severity: "advice", title: "Leftovers", what_happened: "3 files unused.", still_safe: "Games fine.", what_to_do: "Tidy.", details: ["a", "b", "c"], bytes: 900, safe_fix: true },
    ],
    storage: [{ storage: "memory card", total_bytes: 60000, free_bytes: 40000, games_bytes: 1200 }],
    space_map: [{ application_id: APP, storage: "console storage", total_bytes: 1200, last_played: 1234 }],
    safe_fixes: { archive_bits: ["x"], empty_hash_folders: [] },
    suggestions: [{ kind: "leftover_files", bytes_freed: 900, application_id: null, title_ids: [] }, { kind: "never_played", bytes_freed: 1200, application_id: APP, title_ids: [APP] }],
    not_checked: ["Hashes were not read."],
  };

  it("keeps the engine's three sentences and never offers a fix the engine cannot apply", async () => {
    handlers.cmd_games_card_health = () => health;
    const report = await createRealApi().cardHealth("card:SWITCHTEST");
    expect(callOf("cmd_games_card_health")?.args).toEqual({ target: { image: "card:SWITCHTEST" } });
    expect(report.overall).toBe("attention");
    expect(report.findings[1]).toMatchObject({ severity: "advice", whatHappened: "3 files unused.", stillSafe: "Games fine.", whatToDo: "Tidy.", safeFix: true, fixId: "safe-fixes" });
    expect(report.findings[0].fixId).toBeUndefined();
    expect(report.notChecked).toEqual(["Hashes were not read."]);
  });

  it("builds Make room from one health report and learns the free space for the card list", async () => {
    handlers.cmd_games_card_health = () => health;
    const api = createRealApi();
    await api.listGames("card:SWITCHTEST");
    const space = await api.spaceReport("card:SWITCHTEST");
    expect(space).toMatchObject({ totalBytes: 60000, freeBytes: 40000 });
    expect(space.slices[0]).toMatchObject({ gameId: APP, name: "Treasure Tides", storage: "console", lastPlayed: 1234 });
    expect(space.leftovers[0]).toMatchObject({ kind: "unused_content", sizeBytes: 900, count: 3 });
    expect(space.advice.map((a) => [a.kind, a.fixId])).toEqual([["big_unplayed", undefined], ["leftovers", undefined], ["folders", "safe-fixes"]]);
    await api.cardHealth("card:SWITCHTEST");
    expect(names().filter((n) => n === "cmd_games_card_health")).toHaveLength(2);
    expect((await api.listCards())[0]).toMatchObject({ freeBytes: 4e10, health: "attention" });
  });

  it("reads the firmware and summarises a firmware plan", async () => {
    handlers.cmd_games_firmware_status = () => ({ installed: "23.5.0" });
    handlers.cmd_games_firmware_plan = () => ({ nca_to_add: 12, bytes_to_add: 480, nca_to_remove: 3, database_fits_one_block: true, damaged_package_files: ["a.nca"], content_referenced_but_missing: [] });
    const api = createRealApi();
    expect(await api.firmwareStatus("card:SWITCHTEST")).toEqual({ installed: "23.5.0" });
    const plan = await api.planFirmware("card:SWITCHTEST", "/fw", "mariko");
    expect(callOf("cmd_games_firmware_plan")?.args).toEqual({ target: { image: "card:SWITCHTEST" }, firmwareDir: "/fw", hardware: "mariko" });
    expect(plan).toMatchObject({ filesToAdd: 12, bytesToAdd: 480, filesToRemove: 3 });
    expect(plan.problems).toEqual([t("firmware.problem.damaged", { count: 1 })]);
  });
});

describe("misc", () => {
  it("a helper that needs a refresh is reported, and blocks a write with the out-of-date kind and the one command", async () => {
    handlers.cmd_games_helper_status = () => ({ platform_supported: true, helper_installed: true, passwordless: true, ready: false, method: "helper_needs_reinstall", helper_state: "needs_reinstall", reinstall_reason: "the installed copy speaks card helper protocol 0", setup_command: "sudo switch-sd-mgr helper-install" });
    expect(await createRealApi().helperStatus()).toEqual({ platformSupported: true, installed: false, needsRefresh: true, setupCommand: "sudo switch-sd-mgr helper-install" });
  });

  it("reports the helper in plain fields", async () => {
    expect(await createRealApi().helperStatus()).toEqual({ platformSupported: true, installed: true, setupCommand: "sudo bash setup.sh" });
  });

  it("trusts the engine's `ready` field: the system prompt counts as ready, nothing available does not", async () => {
    handlers.cmd_games_helper_status = () => ({ platform_supported: true, helper_installed: false, passwordless: null, ready: true, method: "os_prompt", setup_command: "sudo switch-sd-mgr helper-install" });
    expect((await createRealApi().helperStatus()).installed).toBe(true);
    handlers.cmd_games_helper_status = () => ({ platform_supported: true, helper_installed: true, passwordless: true, ready: false, method: "none", setup_command: "sudo switch-sd-mgr helper-install" });
    expect((await createRealApi().helperStatus()).installed).toBe(false);
  });

  it("throws UiErrorException instances", async () => {
    handlers.cmd_games_cards = () => reject("busy", "another operation is running");
    await expect(createRealApi().listCards()).rejects.toBeInstanceOf(UiErrorException);
  });
});

describe("the app's own update", () => {
  const info = { current: "7.0.0", latest: "7.1.0", newer: true, notes: "Fixes.", published_at: "2026-11-20", asset: "a.tar.gz", has_checksums: true, releases_url: "https://example.invalid/r", install: { kind: "portable", can_update_itself: true, reason: null, what_to_do: null } };

  it("reads the engine's UpdateInfo, including where the app cannot replace itself", async () => {
    handlers.cmd_app_update_check = () => info;
    const api = createRealApi();
    expect(await api.checkAppUpdate()).toMatchObject({ state: "available", currentVersion: "7.0.0", latestVersion: "7.1.0", newer: true, hasChecksums: true, install: { kind: "portable", canUpdateItself: true } });
    handlers.cmd_app_update_check = () => ({ ...info, install: { kind: "package", can_update_itself: false, reason: "Installed by your package manager.", what_to_do: "Update it with the package manager." } });
    const pkg = await api.checkAppUpdate();
    expect(pkg.install).toMatchObject({ kind: "package", canUpdateItself: false, reason: "Installed by your package manager.", whatToDo: "Update it with the package manager." });
    handlers.cmd_app_update_check = () => ({ ...info, newer: false });
    expect((await api.checkAppUpdate()).state).toBe("current");
  });

  it("says 'unavailable' for a build without the command, and a three-part error for a failed check", async () => {
    handlers.cmd_app_update_check = () => ({ __reject: "Command cmd_app_update_check not found" });
    const api = createRealApi();
    expect((await api.checkAppUpdate()).state).toBe("unavailable");
    handlers.cmd_app_update_check = () => reject("io", "Could not look for a new version. Nothing was changed.");
    await expect(api.checkAppUpdate()).rejects.toMatchObject({ error: { kind: "update_offline" } });
  });

  it("installs only with the version that was shown, and reports a restart", async () => {
    handlers.cmd_app_update_apply = () => ({ updated: true, from: "7.0.0", to: "7.1.0", asset: "a", sha256: "x", replaced: "p", previous_kept_as: "p.old", restart_required: true, verify_hint: "gh attestation verify" });
    const api = createRealApi();
    const result = await api.applyAppUpdate("7.1.0");
    expect(callOf("cmd_app_update_apply")?.args).toEqual({ confirm: "7.1.0" });
    expect(result).toMatchObject({ updated: true, from: "7.0.0", to: "7.1.0", restartRequired: true, verifyHint: "gh attestation verify" });
    handlers.cmd_app_update_apply = () => reject("refused", "The checksum does not match.");
    await expect(api.applyAppUpdate("7.1.0")).rejects.toMatchObject({ error: { kind: "update_refused" } });
    handlers.cmd_app_update_apply = () => reject("confirmation_required", "A newer release appeared.");
    await expect(api.applyAppUpdate("7.1.0")).rejects.toMatchObject({ error: { kind: "update_stale" } });
  });

  it("passes the start-up check's finding on as a quiet notice", async () => {
    const api = createRealApi();
    const seen: string[] = [];
    const stop = api.subscribeAppUpdate((i) => seen.push(i.latestVersion ?? ""));
    await new Promise((r) => setTimeout(r, 0));
    progressHandler?.({ payload: info });
    expect(seen).toEqual(["7.1.0"]);
    stop();
  });
});

describe("clone plan", () => {
  it("asks cmd_games_clone_plan with the engine's field names and maps the plan, writing nothing", async () => {
    const { buildCards } = await import("./mockData");
    const { mockClonePlan } = await import("./cloneMock");
    handlers.cmd_games_clone_plan = (args) => mockClonePlan(args.request as never, buildCards());
    const plan = await createRealApi().clonePlan({ source: "card-main", destination: { kind: "size", bytes: 256_000_000_000 }, layout: "C", keep: ["homebrew_system", "settings"], skipGames: [], skipFolders: ["roms"] });
    expect(callOf("cmd_games_clone_plan")?.args).toEqual({ request: { source: "card-main", keep: ["homebrew_system", "settings"], skip_folder: ["roms"], layout: "C", to_size: 256_000_000_000 } });
    expect(plan.selection.layout).toBe("C");
    expect(plan.layouts.map((l) => l.id)).toEqual(["A", "B", "C"]);
    expect(plan.executable).toBe(true);
    // Only the plan command ran: nothing that builds, applies or writes.
    expect(names().filter((n) => /build|apply|finish|undo|write/.test(n))).toEqual([]);
  });

  it("tells the main card as a destination apart from any other refusal, in three parts", async () => {
    handlers.cmd_games_clone_plan = () => reject("refused", "The main card (SWITCH SD) is never offered as a clone destination. It can be chosen only in a separate step.", "choose another card, an image file, or a size in bytes");
    await expect(createRealApi().clonePlan({ source: "card:SWITCHTEST", destination: { kind: "card", cardId: "card:SWITCH SD" }, skipGames: [], skipFolders: [] })).rejects.toMatchObject({ error: { kind: "clone_main_card" } });
    handlers.cmd_games_clone_plan = () => reject("not_found", 'No attached USB card has a partition labelled "NOPE"');
    await expect(createRealApi().clonePlan({ source: "card:NOPE", destination: { kind: "none" }, skipGames: [], skipFolders: [] })).rejects.toMatchObject({ error: { kind: "card_removed" } });
  });
});

describe("make this card current: plan, build, apply, undo", () => {
  it("plans with the engine's own field names (read-only: nothing that builds, applies or writes ran)", async () => {
    const { mockCarePlan, } = await import("./mockCareChange");
    const { mockCareStatus } = await import("./mockCare");
    const { buildCards } = await import("./mockData");
    handlers.cmd_care_plan = () => mockCarePlan(mockCareStatus(buildCards()[0], "updates", false, "2026-11-28T10:00:00Z"), { card: "card:SWITCHTEST" }, "2026-11-28T10:00:00Z");
    const plan = await createRealApi().carePlan({ card: "card:SWITCHTEST", refresh: true, items: ["hekate"] });
    expect(callOf("cmd_care_plan")?.args).toEqual({ request: { card: "card:SWITCHTEST", refresh: true, items: ["hekate"] } });
    expect(plan.plan_hash).toHaveLength(16);
    expect(names().filter((n) => /build|apply|undo/.test(n))).toEqual([]);
  });

  it("makes a confirmed plan current in two engine steps that both carry the plan hash as confirm, and reports staged progress", async () => {
    const { mockCareApplied, mockCarePlan } = await import("./mockCareChange");
    const { mockCareStatus } = await import("./mockCare");
    const { buildCards } = await import("./mockData");
    const plan = mockCarePlan(mockCareStatus(buildCards()[0], "updates", false, "2026-11-28T10:00:00Z"), { card: "card:SWITCHTEST" }, "2026-11-28T10:00:00Z");
    handlers.cmd_care_build = () => ({ plan_hash: plan.plan_hash });
    handlers.cmd_care_apply = () => mockCareApplied(plan, "20261128-180000-abc");
    const stages: string[] = [];
    const applied = await createRealApi().careMakeCurrent("card:SWITCHTEST", plan.plan_hash, (p) => stages.push(p.stage));
    expect(names().filter((n) => n.startsWith("cmd_care_"))).toEqual(["cmd_care_build", "cmd_care_apply"]);
    expect(callOf("cmd_care_build")?.args).toEqual({ request: { card: "card:SWITCHTEST", confirm: plan.plan_hash } });
    expect(callOf("cmd_care_apply")?.args).toEqual({ request: { card: "card:SWITCHTEST", confirm: plan.plan_hash } });
    expect(stages).toEqual(["step-0", "step-1", "step-2"]);
    expect(applied.undo_id).toBe("20261128-180000-abc");
  });

  it("does not apply when the build refuses, and keeps the engine's three parts for the screen", async () => {
    handlers.cmd_care_build = () => reject("confirmation_required", "The card changed after the plan was made.", "plan again, and show the new plan");
    await expect(createRealApi().careMakeCurrent("card:SWITCHTEST", "abcdef1234567890")).rejects.toMatchObject({ error: { kind: "card_changed", hint: "plan again, and show the new plan" } });
    expect(names()).not.toContain("cmd_care_apply");
    handlers.cmd_care_build = () => ({});
    handlers.cmd_care_apply = () => ({ __reject: { code: "refused", message: "SWITCH SD is the main card, and this app does not change it.", hint: "choose a test card", still_safe: "Nothing was changed." } });
    await expect(createRealApi().careMakeCurrent("card:SWITCH SD", "abcdef1234567890")).rejects.toMatchObject({ error: { kind: "protected", stillSafe: "Nothing was changed.", hint: "choose a test card" } });
  });

  it("undoes by run id and lists the runs of a card", async () => {
    handlers.cmd_care_undo = () => ({ run: "r1", card: "card:SWITCHTEST", state: "undone", files_restored: 2, files_removed: 1, themes_switched_on: 2, summary: "" });
    handlers.cmd_care_runs = () => ({ card: "card:SWITCHTEST", runs: [], unfinished: [] });
    const api = createRealApi();
    await api.careUndo("card:SWITCHTEST", "r1");
    await api.careRuns("card:SWITCHTEST");
    expect(callOf("cmd_care_undo")?.args).toEqual({ request: { card: "card:SWITCHTEST", confirm: "r1" } });
    expect(callOf("cmd_care_runs")?.args).toEqual({ request: { card: "card:SWITCHTEST" } });
  });

  it("lists the emuMMC backups, plans the restore as a dry run and confirms it with the plan hash only (the image is the engine's own path, never typed)", async () => {
    handlers.cmd_emummc_backups = () => ({ folder: "/home/me/switch-sd-backups", images: [], card_partition_bytes: null, summary: "" });
    handlers.cmd_emummc_restore = () => ({ outcome: "planned", plan_hash: "5b7bcd91aa7099cd" });
    const api = createRealApi();
    await api.emummcBackups("card:SWITCHTEST");
    await api.emummcRestorePlan("card:SWITCHTEST", "/home/me/switch-sd-backups/a.img");
    await api.emummcRestoreApply("card:SWITCHTEST", "/home/me/switch-sd-backups/a.img", "5b7bcd91aa7099cd");
    expect(callOf("cmd_emummc_backups")?.args).toEqual({ request: { card: "card:SWITCHTEST" } });
    const restores = calls.filter((c) => c.command === "cmd_emummc_restore");
    expect(restores[0].args).toEqual({ request: { card: "card:SWITCHTEST", image: "/home/me/switch-sd-backups/a.img", dry_run: true } });
    expect(restores[1].args).toEqual({ request: { card: "card:SWITCHTEST", image: "/home/me/switch-sd-backups/a.img", dry_run: false, confirm: "5b7bcd91aa7099cd" } });
  });

  it("makes, checks and records backups through their own commands, and confirms a restore from another console with the card's name and the tick", async () => {
    handlers.cmd_emummc_backup_plan = () => ({ plan_hash: "c0ffee1234abcd56" });
    handlers.cmd_emummc_backup = () => ({ outcome: "backed_up" });
    handlers.cmd_emummc_backup_verify = () => ({ outcome: "match" });
    handlers.cmd_emummc_backup_record = () => ({ outcome: "recorded" });
    handlers.cmd_emummc_restore = () => ({ outcome: "applied" });
    const api = createRealApi();
    await api.emummcBackupPlan("card:SWITCHTEST");
    await api.emummcBackupPlan("card:SWITCHTEST", "before firmware update");
    await api.emummcBackup("card:SWITCHTEST", "c0ffee1234abcd56", "manual");
    await api.emummcBackupVerify("/home/me/switch-sd-backups/a.img");
    await api.emummcBackupRecord("/home/me/switch-sd-backups/a.img");
    await api.emummcRestoreApply("card:SWITCHTEST", "/home/me/switch-sd-backups/a.img", "5b7bcd91aa7099cd", { name: "SWITCHTEST", acknowledge: true });
    const plans = calls.filter((c) => c.command === "cmd_emummc_backup_plan");
    expect(plans[0].args).toEqual({ request: { card: "card:SWITCHTEST" } });
    expect(plans[1].args).toEqual({ request: { card: "card:SWITCHTEST", reason: "before firmware update" } });
    expect(callOf("cmd_emummc_backup")?.args).toEqual({ request: { card: "card:SWITCHTEST", reason: "manual", confirm: "c0ffee1234abcd56" } });
    expect(callOf("cmd_emummc_backup_verify")?.args).toEqual({ request: { image: "/home/me/switch-sd-backups/a.img" } });
    expect(callOf("cmd_emummc_backup_record")?.args).toEqual({ request: { image: "/home/me/switch-sd-backups/a.img" } });
    expect(callOf("cmd_emummc_restore")?.args).toEqual({ request: { card: "card:SWITCHTEST", image: "/home/me/switch-sd-backups/a.img", dry_run: false, confirm: "5b7bcd91aa7099cd", confirm_name: "SWITCHTEST", acknowledge_replace: true } });
  });

  it("names the emuMMC undo files by what they were, and knows a combined update that stopped after the files went on", async () => {
    expect(undoEntryOf({ path: "/u/undo-1", exists: true, info: { description: "undo of: system software 23.5.0 into the emuMMC of card:SWITCHTEST", created: 1, bytes: 5, label: "SWITCHTEST", purpose: "emummc_system_software", version: "23.5.0" } }, "ready")?.description).toBe("Firmware 23.5.0 in the emuMMC");
    expect(undoEntryOf({ path: "/u/undo-2", exists: true, info: { description: "x", created: 1, bytes: 5, purpose: "emummc_restore" } }, "ready")?.description).toBe("The emuMMC put back from a backup");
    expect(undoEntryOf({ path: "/u/undo-3", exists: true, info: { description: "install", created: 1, bytes: 5, purpose: null } }, "ready")?.description).toBe("An earlier change to this card");
    const stopped = mapRustError({ code: "refused", message: "The card's files were updated (run r1), but the firmware could not be put into the emuMMC: the card was used since the plan.", hint: "Plan again.", still_safe: "The emuMMC is exactly as it was." });
    expect(stopped.kind).toBe("partly_updated");
    expect(stopped.stillSafe).toBe("The emuMMC is exactly as it was.");
  });

  it("asks the boot menu commands with the flat request the engine takes, and applies and undoes by hash and run id", async () => {
    handlers.cmd_boot_menu_status = () => ({ state: "ready", entries: [] });
    handlers.cmd_boot_menu_plan = () => ({ plan_hash: "boot-abc", executable: true });
    handlers.cmd_boot_menu_apply = () => ({ undo_id: "r9", run: "r9" });
    handlers.cmd_boot_menu_undo = () => ({ run: "r9", state: "undone" });
    const api = createRealApi();
    await api.bootMenuStatus("card:SWITCHTEST");
    await api.bootMenuPlan("card:SWITCHTEST", { action: "add", template: "sysnand", make_default: true });
    const stages: string[] = [];
    await api.bootMenuApply("card:SWITCHTEST", "boot-abc", (p) => stages.push(p.stage));
    await api.bootMenuUndo("card:SWITCHTEST", "r9");
    expect(callOf("cmd_boot_menu_status")?.args).toEqual({ request: { card: "card:SWITCHTEST" } });
    expect(callOf("cmd_boot_menu_plan")?.args).toEqual({ request: { card: "card:SWITCHTEST", action: "add", template: "sysnand", make_default: true } });
    expect(callOf("cmd_boot_menu_apply")?.args).toEqual({ request: { card: "card:SWITCHTEST", confirm: "boot-abc" } });
    expect(callOf("cmd_boot_menu_undo")?.args).toEqual({ request: { card: "card:SWITCHTEST", confirm: "r9" } });
    expect(stages).toContain("step-0");
  });

  it("asks the own files commands with the flat request the engine takes: replace only when asked, apply and undo by hash and run id", async () => {
    handlers.cmd_own_files_status = () => ({ counts: { total: 0 } });
    handlers.cmd_own_files_plan = () => ({ plan_hash: "own-abc", executable: true });
    handlers.cmd_own_files_apply = () => ({ undo_id: "r7", run: "r7" });
    handlers.cmd_own_files_undo = () => ({ run: "r7", state: "undone" });
    handlers.cmd_own_files_save_plan = () => ({ plan_hash: "ownsave-abc", executable: true });
    handlers.cmd_own_files_save = () => ({ added: [] });
    const api = createRealApi();
    await api.ownFilesStatus("card:SWITCHTEST");
    await api.ownFilesPlan("card:SWITCHTEST");
    expect(callOf("cmd_own_files_plan")?.args).toEqual({ request: { card: "card:SWITCHTEST", replace_different: false } });
    calls.length = 0;
    await api.ownFilesPlan("card:SWITCHTEST", true);
    expect(callOf("cmd_own_files_plan")?.args).toEqual({ request: { card: "card:SWITCHTEST", replace_different: true } });
    calls.length = 0;
    await api.ownFilesStatus("card:SWITCHTEST");
    await api.ownFilesApply("card:SWITCHTEST", "own-abc");
    await api.ownFilesUndo("card:SWITCHTEST", "r7");
    await api.ownFilesSavePlan("card:SWITCHTEST");
    await api.ownFilesSave("card:SWITCHTEST", "ownsave-abc");
    expect(callOf("cmd_own_files_status")?.args).toEqual({ request: { card: "card:SWITCHTEST" } });
    expect(callOf("cmd_own_files_apply")?.args).toEqual({ request: { card: "card:SWITCHTEST", confirm: "own-abc" } });
    expect(callOf("cmd_own_files_undo")?.args).toEqual({ request: { card: "card:SWITCHTEST", confirm: "r7" } });
    expect(callOf("cmd_own_files_save_plan")?.args).toEqual({ request: { card: "card:SWITCHTEST" } });
    expect(callOf("cmd_own_files_save")?.args).toEqual({ request: { card: "card:SWITCHTEST", confirm: "ownsave-abc" } });
  });

  it("sends the apps the person chose to replace with the newest build as `replace` in the plan request, and leaves it out when there are none", async () => {
    handlers.cmd_care_plan = () => ({ plan_hash: "0123456789abcdef", choices: [] });
    const api = createRealApi();
    await api.carePlan({ card: "card:SWITCHTEST", refresh: true, items: ["atmosphere", "jksv"], replace: ["jksv"] });
    expect(callOf("cmd_care_plan")?.args).toEqual({ request: { card: "card:SWITCHTEST", refresh: true, items: ["atmosphere", "jksv"], replace: ["jksv"] } });
    calls.length = 0;
    await api.carePlan({ card: "card:SWITCHTEST", refresh: true });
    expect(JSON.stringify(callOf("cmd_care_plan")?.args)).not.toContain("replace");
  });

  it("sends the card tidy-ups Card health asks for as `tidy` in the plan request, plans nothing else with them, and leaves it out when there are none", async () => {
    handlers.cmd_care_plan = () => ({ plan_hash: "0123456789abcdef", choices: [] });
    const api = createRealApi();
    await api.carePlan({ card: "card:SWITCHTEST", refresh: true, tidy: ["static_patches", "empty_folders"] });
    expect(callOf("cmd_care_plan")?.args).toEqual({ request: { card: "card:SWITCHTEST", refresh: true, tidy: ["static_patches", "empty_folders"] } });
    calls.length = 0;
    await api.carePlan({ card: "card:SWITCHTEST", refresh: true, items: ["atmosphere"] });
    expect(JSON.stringify(callOf("cmd_care_plan")?.args)).not.toContain("tidy");
  });

  it("asks the engine to remember (or forget) leave this one alone, and plans again with exactly the ticked ids", async () => {
    handlers.cmd_care_leave_alone = () => ({ item: "checkpoint", changed: true, undo_id: "r10" });
    handlers.cmd_care_plan = () => ({ plan_hash: "0123456789abcdef", choices: [] });
    const api = createRealApi();
    await api.careLeaveAlone({ card: "card:SWITCHTEST", item: "checkpoint" });
    await api.careLeaveAlone({ card: "card:SWITCHTEST", item: "checkpoint", stop: true });
    await api.carePlan({ card: "card:SWITCHTEST", refresh: true, items: ["atmosphere", "hekate"] });
    const leave = calls.filter((c) => c.command === "cmd_care_leave_alone").map((c) => c.args);
    expect(leave).toEqual([{ request: { card: "card:SWITCHTEST", item: "checkpoint" } }, { request: { card: "card:SWITCHTEST", item: "checkpoint", stop: true } }]);
    expect(callOf("cmd_care_plan")?.args).toEqual({ request: { card: "card:SWITCHTEST", refresh: true, items: ["atmosphere", "hekate"] } });
  });
});
