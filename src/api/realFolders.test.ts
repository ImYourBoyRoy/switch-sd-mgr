// ./src/api/realFolders.test.ts
/** The folder manager's calls on the real engine: the exact commands and arguments, and the engine's JSON as the screens' shapes. */
import { describe, expect, it } from "vitest";
import { createRealFolderApi } from "./realFolders";
import { mapContents, mapFolder } from "./libraryMap";
import type { RustContents } from "./libraryMap";

const folderJson = { label: "Games", path: "/g", purpose: "games", enabled: true, priority: 1, state: "ready", reachable: true, last_scan: 1_790_000_000, counts: { files: 3, games: 1, updates: 1, extras: 1, damaged: 0 }, size_bytes: 5_000, free_bytes: 9_000, total_bytes: 20_000, changed: true };

const contentsJson: RustContents = {
  folder: folderJson,
  counts: { rows: 4, files: 4, games: 1, updates: 1, extras: 1, unrecognised: 1, damaged: 1 },
  size_bytes: 5_000,
  matched: 4,
  matched_bytes: 5_000,
  offset: 0,
  limit: 1000,
  rows: [
    { path: "/g/Pocket/a.nsp", relative: "Pocket/a.nsp", file: "a.nsp", dir: "Pocket", kind: "base", application_id: "0100aaaa00000000", title_id: "0100aaaa00000000", version: 0, version_label: "1.0.2", name: "Pocket Quest", label: "Pocket Quest", part_name: null, size_bytes: 3_000, file_size_bytes: 3_000, titles_in_file: 1, compressed: true, damaged: false, reason: null, problem: null },
    { path: "/g/x.xci", relative: "x.xci", file: "x.xci", dir: "", kind: "unrecognised", application_id: null, title_id: null, version: null, version_label: null, name: null, label: "x.xci", part_name: null, size_bytes: 10, file_size_bytes: 10, titles_in_file: 0, damaged: false, reason: "needs_keys", problem: "no key" },
    { path: "/g/odd", relative: "odd", file: "odd", dir: "", kind: "something new", label: "odd", size_bytes: 1, file_size_bytes: 1, titles_in_file: 0, reason: "a reason from a newer engine" },
  ],
};

describe("what the folder manager asks of the engine", () => {
  it("asks for a folder's contents with its label and plain words, never a path", async () => {
    const seen: Array<[string, unknown]> = [];
    const api = createRealFolderApi(async <T,>(command: string, args?: Record<string, unknown>) => {
      seen.push([command, args]);
      return contentsJson as T;
    });
    const view = await api.libraryFolderContents!({ folder: "Games", filter: "updates", query: "pocket", sort: "size", offset: 500, limit: 500 });
    expect(seen).toEqual([["cmd_games_library_folder_contents", { request: { folder: "Games", filter: "updates", query: "pocket", sort: "size", offset: 500, limit: 500 } }]]);
    expect(view.rows).toHaveLength(3);
    await api.libraryFolderContents!({ folder: "Games" });
    expect(seen[1][1]).toEqual({ request: { folder: "Games", filter: "all", query: "", sort: "name", offset: 0, limit: 0 } });
  });

  it("opens a folder by its label and renames it with the new label, and returns the label now in use", async () => {
    const seen: Array<[string, unknown]> = [];
    const api = createRealFolderApi(async <T,>(command: string, args?: Record<string, unknown>) => {
      seen.push([command, args]);
      return (command.endsWith("rename") ? { renamed: true, from: "Games", label: "Switch games" } : { opened: true, folder: "Games", path: "/g" }) as T;
    });
    await api.libraryFolderOpen!("Games");
    expect(await api.libraryFolderRename!("Games", " Switch games ")).toBe("Switch games");
    expect(seen).toEqual([
      ["cmd_games_library_folder_open", { folder: "Games" }],
      ["cmd_games_library_folder_rename", { folder: "Games", newLabel: " Switch games " }],
    ]);
  });
});

describe("the engine's folder and contents JSON", () => {
  it("maps the size, the drive's space and the changed hint of a folder, with safe defaults for an engine that does not say", () => {
    expect(mapFolder(folderJson)).toMatchObject({ sizeBytes: 5_000, freeBytes: 9_000, totalBytes: 20_000, changed: true });
    const old = mapFolder({ label: "Games", path: "/g", enabled: true, priority: 1, state: "ready" });
    expect(old).toMatchObject({ sizeBytes: 0, freeBytes: null, totalBytes: null, changed: null });
  });

  it("maps rows, counts and totals, and reads a kind or a reason it does not know as the safe one", () => {
    const view = mapContents(contentsJson);
    expect(view.folder.label).toBe("Games");
    expect(view.counts).toEqual({ rows: 4, files: 4, games: 1, updates: 1, extras: 1, unrecognised: 1, damaged: 1 });
    expect([view.sizeBytes, view.matched, view.matchedBytes, view.offset, view.limit]).toEqual([5_000, 4, 5_000, 0, 1000]);
    expect(view.rows[0]).toMatchObject({ kind: "base", applicationId: "0100aaaa00000000", versionLabel: "1.0.2", name: "Pocket Quest", dir: "Pocket", compressed: true, reason: undefined, partName: undefined });
    expect(view.rows[1]).toMatchObject({ kind: "unrecognised", reason: "needs_keys", problem: "no key", applicationId: undefined, version: undefined });
    expect(view.rows[2]).toMatchObject({ kind: "unrecognised", reason: undefined });
  });
});
