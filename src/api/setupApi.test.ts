// ./src/api/setupApi.test.ts
/** The setup report's mapping (snake_case to camelCase, nothing but counts and flags), the controller's commands and the error mapping. */
import { beforeEach, describe, expect, it, vi } from "vitest";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

import { mapSetupError, mapSourcesError } from "./errors";
import { UiErrorException } from "./gamesApi";
import { createSetupController, mapSetupStatus } from "./setupApi";

const raw = {
  mode: "per_user",
  settings_path: "/s.json",
  cards: [{ label: "SWITCHTEST", device: "/dev/sdx1", mount: "/m", size_bytes: 10, free_bytes: 5, role: "test_card", is_main: false, writable: true, recommended_for: "writing", selected: true, has_keys: true }],
  keys: { found: true, locations: [{ source: "sd_card", path: "/m/switch/prod.keys", readable: true, master_keys: 20, complete_for_games: true, private_permissions: null, title_keys: 3, in_use: true }], private_folder: { path: "/k", exists: false, writable: false } },
  folders: { workspace: { path: "/w", exists: true, writable: true }, data: { path: "/d", exists: true, writable: true }, card: { path: "/m", exists: true, writable: true }, custom: { path: "/c", exists: false, writable: false }, backups: { path: "/b", exists: false, writable: false } },
  sources: { file: "/d/sources.json", exists: true, count: 48, starter_count: 48, starter_origin: "built_in" },
  satisfied: { card: true, keys: true, folders: true, sources: true },
  notes: ["cards_unavailable: x"],
};

beforeEach(() => invoke.mockReset());

describe("mapSetupStatus", () => {
  it("maps the engine's JSON and keeps only counts and flags", () => {
    const status = mapSetupStatus(raw);
    expect(status.cards[0]).toMatchObject({ label: "SWITCHTEST", isMain: false, recommendedFor: "writing", selected: true, hasKeys: true });
    expect(status.keys.locations[0]).toMatchObject({ source: "sd_card", masterKeys: 20, completeForGames: true, titleKeys: 3, inUse: true });
    expect(status.sources).toMatchObject({ count: 48, starterCount: 48 });
    expect(status.satisfied).toEqual({ card: true, keys: true, folders: true, sources: true });
    expect(JSON.stringify(status)).not.toMatch(/[0-9a-f]{32}/i);
  });

  it("copes with a report that is missing parts (nothing is assumed set up)", () => {
    const status = mapSetupStatus({});
    expect(status.cards).toEqual([]);
    expect(status.keys.found).toBe(false);
    expect(status.satisfied).toEqual({ card: false, keys: false, folders: false, sources: false });
  });
});

describe("createSetupController", () => {
  it("asks the engine for the report and for nothing else", async () => {
    invoke.mockResolvedValueOnce(raw);
    const status = await createSetupController().load();
    expect(invoke).toHaveBeenCalledWith("cmd_setup_status");
    expect(status.sources.count).toBe(48);
  });

  it("saves a chosen folder through the existing settings command, changing only that folder", async () => {
    invoke.mockResolvedValue(undefined);
    await createSetupController().setFolder("card", "/media/me/SWITCHTEST");
    expect(invoke).toHaveBeenCalledWith("cmd_set_paths", { dataRoot: null, customRoot: null, sdRoot: "/media/me/SWITCHTEST", rcmRoot: null });
    await createSetupController().setFolder("data", "/d2");
    expect(invoke).toHaveBeenLastCalledWith("cmd_set_paths", { dataRoot: "/d2", customRoot: null, sdRoot: null, rcmRoot: null });
  });

  it("makes the private keys folder and returns where it is", async () => {
    invoke.mockResolvedValueOnce({ path: "/k", created: true });
    expect(await createSetupController().makeKeysFolder()).toEqual({ path: "/k", created: true });
    expect(invoke).toHaveBeenCalledWith("cmd_setup_keys_folder");
  });

  it("turns an engine error into an exception that carries the three-part kind", async () => {
    invoke.mockRejectedValueOnce({ code: "io", message: "Cannot create /k" });
    await expect(createSetupController().makeKeysFolder()).rejects.toBeInstanceOf(UiErrorException);
    invoke.mockRejectedValueOnce({ code: "io", message: "Cannot create /k" });
    await expect(createSetupController().load()).rejects.toMatchObject({ error: { kind: "setup_failed", detail: "Cannot create /k" } });
  });
});

describe("error mapping", () => {
  it("maps sources errors: not a list, busy, and everything else", () => {
    expect(mapSourcesError({ code: "invalid_argument", message: "x" }).kind).toBe("sources_invalid");
    expect(mapSourcesError({ code: "not_found", message: "Import file not found" }).kind).toBe("sources_invalid");
    expect(mapSourcesError({ code: "busy", message: "x" }).kind).toBe("busy");
    expect(mapSourcesError({ code: "io", message: "Cannot write" }).kind).toBe("sources_failed");
    expect(mapSourcesError("a plain string").kind).toBe("sources_failed");
    expect(mapSourcesError({ code: "io", message: "Cannot write" }).detail).toBe("Cannot write");
  });

  it("maps setup errors, keeping busy and the folder refusal", () => {
    expect(mapSetupError({ code: "io", message: "x" }).kind).toBe("setup_failed");
    expect(mapSetupError({ code: "busy", message: "x" }).kind).toBe("busy");
    expect(mapSetupError({ code: "path_not_allowed", message: "x" }).kind).toBe("path_not_allowed");
  });
});
