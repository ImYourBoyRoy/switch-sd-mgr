// @vitest-environment jsdom
// ./src/api/realApi.library.test.ts
/** The real adapter's game library methods against a scripted Tauri `invoke`: command names, arguments, the streaming scan's events and the selection keys the add flow takes. */
import { beforeEach, describe, expect, it, vi } from "vitest";
import { t } from "../i18n";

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

const callOf = (command: string) => calls.find((c) => c.command === command);
const GAME = "0100aaaa00000000";
const UPDATE = "0100aaaa00000800";

beforeEach(() => {
  calls.length = 0;
  progressHandler = null;
  handlers = {
    cmd_keys_status: () => ({ found: true, path: "/ws/keys/prod.keys", readable: true }),
    cmd_games_helper_status: () => ({ platform_supported: true, helper_installed: true, passwordless: true }),
    cmd_games_icon: () => "data:image/jpeg;base64,AAAA",
    cmd_games_library_config: () => ({ version: 1, sources: [{ label: "Server", path: "/srv", priority: 1, enabled: true, include: ["*.nsp"], exclude: [] }] }),
  };
});

describe("folders", () => {
  it("reads the saved folder counts from the engine (not from this session's scans) and saves with a purpose, keeping the engine's own fields", async () => {
    handlers.cmd_games_library_folders = () => ({ folders: [{ label: "Server", path: "/srv", purpose: "games", enabled: true, priority: 1, state: "ready", reachable: true, last_scan: 5, counts: { files: 530, games: 57, updates: 52, extras: 421, damaged: 0 } }], packages: 530, last_scan: 5 });
    handlers.cmd_games_library_set_config = () => null;
    const api = createRealApi();
    // Nothing has been scanned in this session, yet the folder already says what the saved index holds.
    const before = await api.libraryFolders();
    expect(before.folders[0].counts).toMatchObject({ files: 530, games: 57 });
    // The older sources call reads the same saved counts instead of a session variable.
    expect((await api.librarySources())[0]).toMatchObject({ id: "Server", files: 530, reachable: true });
    await api.saveLibraryFolders([{ label: "Server", path: "/srv", purpose: "games", enabled: false, priority: 1 }, { label: "Fw", path: "/fw", purpose: "firmware", enabled: true, priority: 2 }]);
    expect(callOf("cmd_games_library_set_config")?.args).toEqual({
      config: {
        version: 1,
        sources: [
          { include: ["*.nsp"], exclude: [], label: "Server", path: "/srv", priority: 1, enabled: false, purpose: "games" },
          { include: [], exclude: [], label: "Fw", path: "/fw", priority: 2, enabled: true, purpose: "firmware" },
        ],
      },
    });
  });
});

describe("the streaming scan", () => {
  it("passes the engine's found counts and discoveries as plain sentences, and never a path", async () => {
    handlers.cmd_games_library_scan = () => {
      progressHandler?.({ payload: { operation: "library_scan", stage: "library:inspecting", message: "Pokemon Quest", done: 140, total: 530, found: { games: 118, updates: 12, extras: 40, damaged: 0 }, discovered: [{ id: `${GAME}-0`, label: "Pokemon Quest", kind: "game" }] } });
      progressHandler?.({ payload: { operation: "care_status", stage: "card", message: "Reading", done: 1, total: 2 } });
      return { sources: [], packages: 530, inspected: 3, reused: 527, failed: 0, cancelled: false, elapsed_ms: 900 };
    };
    const events: Array<{ stage: string; message: string; found?: Record<string, number> }> = [];
    const summary = await createRealApi().scanLibraryFolders({ rescan: false }, (e) => events.push(e));
    expect(callOf("cmd_games_library_scan")?.args).toEqual({ keys: "/ws/keys/prod.keys", request: { rescan: false } });
    expect(events).toHaveLength(1);
    expect(events[0]).toMatchObject({ stage: "library:inspecting", message: t("library.scan.looking", { name: "Pokemon Quest" }), done: 140, total: 530, found: { games: 118, updates: 12, extras: 40 } });
    expect(summary).toEqual({ packages: 530, inspected: 3, reused: 527, failed: 0, cancelled: false, elapsedMs: 900 });
  });

  it("lets the other loaders hear the found counts too (the card scan and update checks use the same fields)", async () => {
    handlers.cmd_games_cards = () => [];
    const api = createRealApi();
    const heard: Array<{ stage: string; found?: Record<string, number>; discovered?: unknown }> = [];
    const stop = api.subscribeProgress?.((e) => heard.push(e));
    await new Promise((r) => setTimeout(r, 0));
    progressHandler?.({ payload: { operation: "care_status", stage: "card:read", message: "Reading apps", done: 3, total: 9, found: { homebrew: 3 }, discovered: [{ id: "a", label: "hbmenu", kind: "homebrew" }] } });
    stop?.();
    expect(heard[0]).toMatchObject({ stage: "card:read", found: { homebrew: 3 }, discovered: [{ id: "a", label: "hbmenu", kind: "homebrew" }] });
  });
});

describe("the list, one game and choosing", () => {
  const row = { id: GAME, name: "Alpha Quest", name_source: "control", label: "Alpha Quest", publisher: "Alpha", icon: "/cache/icons/a.jpg", base: { version: 0 }, update: { version: 131072, release: 2 }, extras: { have: 1, known: 1 }, size_bytes: 10, folders: ["Server"], files: 3, tags: ["complete"], group: "A" };

  it("asks the engine to search, filter, sort and group (with a card when given) and maps the rows", async () => {
    handlers.cmd_games_library_list = () => ({ total: 1, matched: 1, rows: [row], counts: { all: 1, complete: 1 }, groups: [{ key: "A", count: 1, start: 0 }], folders: [{ label: "Server", games: 1 }], packages: 3, names_pending: 0 });
    const api = createRealApi();
    const list = await api.libraryList({ query: "alpha", filters: ["damaged"], sort: "size", group: "letter", cardId: "card:SWITCHTEST" });
    expect(callOf("cmd_games_library_list")?.args).toEqual({ target: { image: "card:SWITCHTEST" }, request: { query: "alpha", filters: ["damaged"], folder: null, sort: "size", group: "letter", offset: 0, limit: 5000 } });
    expect(list.rows[0]).toMatchObject({ label: "Alpha Quest", iconPath: "/cache/icons/a.jpg", update: { release: 2 } });
    expect(await api.libraryIcon("/cache/icons/a.jpg")).toBe("data:image/jpeg;base64,AAAA");
  });

  it("falls back to the list without a card when the card cannot be read, so the library never disappears", async () => {
    let first = true;
    handlers.cmd_games_library_list = () => {
      if (first) {
        first = false;
        return { __reject: { code: "io", message: "card gone", hint: null } };
      }
      return { total: 1, matched: 1, rows: [row] };
    };
    const list = await createRealApi().libraryList({ query: "", filters: [], sort: "name", group: "none", cardId: "card:SWITCHTEST" });
    expect(list.rows).toHaveLength(1);
    expect(calls.filter((c) => c.command === "cmd_games_library_list").map((c) => c.args.target)).toEqual([{ image: "card:SWITCHTEST" }, null]);
  });

  it("reads a game the console only remembers as a library game the card does not hold, with the parts an install again would bring and their size", async () => {
    const archivedRow = { ...row, id: GAME, folders: ["Server", "Old downloads"], card: { on_card: false, extras: 0, new_to_card: true, update_ready: false, extras_to_add: 1, library_missing_update: false, extras_only_on_card: 0, add_title_ids: [GAME, UPDATE, "0100aaaa00001001"], add_bytes: 7_400_000_000 } };
    const noGame = { ...row, id: "0100bbbb00000000", base: null, card: { on_card: false, extras: 0, new_to_card: false, update_ready: false, extras_to_add: 0, library_missing_update: false, extras_only_on_card: 0, cant_add: "no_game", add_title_ids: [], add_bytes: 0 } };
    handlers.cmd_games_library_list = () => ({ total: 2, matched: 2, rows: [archivedRow, noGame] });
    const list = await createRealApi().libraryList({ query: "", filters: ["not_on_card"], sort: "name", group: "none", cardId: "card:SWITCHTEST" });
    expect(callOf("cmd_games_library_list")?.args).toMatchObject({ target: { image: "card:SWITCHTEST" }, request: { query: "", filters: ["not_on_card"], limit: 5000 } });
    expect(list.rows[0]).toMatchObject({ folders: ["Server", "Old downloads"], card: { onCard: false, newToCard: true, addTitleIds: [GAME, UPDATE, "0100aaaa00001001"], addBytes: 7_400_000_000 } });
    expect(list.rows[0].card?.cantAdd).toBeUndefined();
    expect(list.rows[1].card).toMatchObject({ cantAdd: "no_game", addTitleIds: [], addBytes: 0 });
    // One question, no per-game selection: nothing was asked of the selection command.
    expect(callOf("cmd_games_library_select")).toBeUndefined();
  });

  it("remembers what a selection resolved to, so the add flow takes the selection keys: games already on the card keep their storage", async () => {
    handlers.cmd_games_library_select = () => ({
      packages: [{ path: "/srv/Alpha/update.nsp", folder: "Server", application_id: GAME, title_ids: [UPDATE], storage: "nand", size_bytes: 700, whole_file: false }],
      games: [{ application_id: GAME, label: "Alpha Quest", parts: [{ title_id: UPDATE, kind: "patch", version: 131072, size_bytes: 700 }] }],
      refused: [],
      size_bytes: 700,
    });
    handlers.cmd_games_install_plan = () => ({ packages: [{ package: "/srv/Alpha/update.nsp", shape: "nsp", plan: { titles: [{ title_id: UPDATE, version: 131072, kind: "patch", action: "add" }], refusals: [], warnings: [], bytes_to_copy: 700 } }], installable: true, bytes_to_copy: 700, plan_hash: "h1" });
    const api = createRealApi();
    const item = { applicationId: GAME, titleIds: [UPDATE] };
    const selection = await api.librarySelect("card:SWITCHTEST", [item]);
    expect(selection).toMatchObject({ sizeBytes: 700, packageCount: 1 });
    expect(callOf("cmd_games_library_select")?.args).toEqual({ target: { image: "card:SWITCHTEST" }, request: { items: [{ application_id: GAME, title_ids: [UPDATE] }] } });
    const check = await api.checkSpace("card:SWITCHTEST", { foundIds: [selectionKey(item)], storage: "card" });
    expect(check.storage).toBe("console");
    // The package goes to the console storage the game already lives on, not to the card the person chose for new games.
    expect(callOf("cmd_games_install_plan")?.args).toMatchObject({ packages: ["/srv/Alpha/update.nsp"], options: { to_sd: false } });
  });
});
