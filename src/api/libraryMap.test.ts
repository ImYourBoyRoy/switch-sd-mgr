// ./src/api/libraryMap.test.ts
/** The engine's library JSON as the screens' shapes: folders, light rows, parts, the selection and the scan's progress events. */
import { describe, expect, it } from "vitest";
import { t } from "../i18n";
import { mapDetail, mapFolders, mapGame, mapList, mapScanEvent, mapSelection, partKindOf } from "./libraryMap";

describe("library folders", () => {
  it("keeps the engine's state words and counts, and reads an older folder without a purpose as a games folder", () => {
    const folders = mapFolders({
      folders: [
        { label: "Switch", path: "/mnt/games/Switch", enabled: true, priority: 1, state: "ready", reachable: true, last_scan: 100, counts: { files: 137, games: 20, updates: 18, extras: 90, damaged: 1 } },
        { label: "Gone", path: "/mnt/gone", purpose: "firmware", enabled: true, priority: 2, state: "something new", reachable: null },
      ],
      packages: 137,
      last_scan: 100,
    });
    expect(folders.packages).toBe(137);
    expect(folders.folders[0]).toMatchObject({ id: "Switch", purpose: "games", state: "ready", reachable: true, lastScan: 100, counts: { files: 137, games: 20, updates: 18, extras: 90, damaged: 1 } });
    // A state the app does not know is shown as "not looked through yet", never as a blank or a code.
    expect(folders.folders[1]).toMatchObject({ purpose: "firmware", state: "not_scanned", reachable: null, lastScan: null, counts: { files: 0, games: 0 } });
  });
});

describe("game rows", () => {
  it("maps names, versions, extras, tags and the card comparison, and gives a nameless game a stand-in built from its id", () => {
    const named = mapGame({ id: "0100aaaa00000000", name: "Alpha Quest", name_source: "control", label: "Alpha Quest", publisher: "Alpha Games", icon: "/cache/icons/a.jpg", base: { version: 0, display: "1.0.0" }, update: { version: 131072, release: 2 }, extras: { have: 2, known: 3 }, size_bytes: 123, folders: ["Switch"], files: 4, tags: ["missing_update", "not_a_tag", "complete"], group: "A", card: { on_card: true, base_version: 0, update_version: 65536, extras: 1, new_to_card: false, update_ready: true, extras_to_add: 1, library_missing_update: false, extras_only_on_card: 0, cant_add: "damaged", add_title_ids: ["x"], add_bytes: 9 } });
    expect(named).toMatchObject({ id: "0100aaaa00000000", label: "Alpha Quest", nameSource: "control", iconPath: "/cache/icons/a.jpg", extras: { have: 2, known: 3 }, tags: ["missing_update", "complete"] });
    expect(named.base).toEqual({ version: 0, release: undefined, display: "1.0.0" });
    expect(named.update).toMatchObject({ version: 131072, release: 2 });
    expect(named.card).toMatchObject({ onCard: true, updateReady: true, extrasToAdd: 1, cantAdd: "damaged", addTitleIds: ["x"], addBytes: 9 });
    const nameless = mapGame({ id: "0100bbbb00000000", name: null, name_source: "title_id", label: "Game 0100bbbb00000000", size_bytes: 0 });
    expect(nameless.name).toBeUndefined();
    expect(nameless.label).toBe(t("library.unnamed", { id: "0100bbbb00000000" }));
    expect(nameless.label).not.toMatch(/\.nsp|\[/);
  });

  it("fills every filter count so a chip is never undefined", () => {
    const list = mapList({ total: 2, matched: 2, rows: [], counts: { all: 2, complete: 1 } });
    expect(list.counts.all).toBe(2);
    expect(list.counts.complete).toBe(1);
    expect(list.counts.cant_add).toBe(0);
    expect(list.namesPending).toBe(0);
  });
});

describe("parts and the selection", () => {
  it("reads the engine's part words as base, update and extra", () => {
    expect(["application", "patch", "add-on"].map(partKindOf)).toEqual(["base", "update", "extra"]);
    const detail = mapDetail({
      game: { id: "0100aaaa00000000", label: "Alpha", size_bytes: 1 },
      base: { title_id: "0100aaaa00000000", kind: "application", short_id: "…0000", version: 0, size_bytes: 5, label: "Alpha", in_library: true, folder: "Switch", file: "base.nsp", addable: true, selected_by_default: true },
      extras: [{ title_id: "0100aaaa00001001", kind: "add-on", number: 1, short_id: "…1001", version: 0, size_bytes: 2, label: "Extra 1 (…1001)", in_library: false, on_card: true, card_version: 0 }],
      extras_summary: { have: 0, known: 1, size_bytes: 0, named: 0 },
      files: [{ path: "/mnt/Switch/base.nsp", folder: "Switch", file: "base.nsp", size_bytes: 5, kinds: ["application"], damaged: false }],
    });
    expect(detail.base).toMatchObject({ kind: "base", folder: "Switch", file: "base.nsp", addable: true, selectedByDefault: true });
    expect(detail.extras[0]).toMatchObject({ kind: "extra", number: 1, inLibrary: false, onCard: true });
    expect(detail.files[0].kinds).toEqual(["base"]);
    expect(detail.extrasSummary).toEqual({ have: 0, known: 1, sizeBytes: 0, named: 0 });
  });

  it("maps refusals to the plain codes and counts the packages", () => {
    const selection = mapSelection({ packages: [{ path: "/p", folder: "F", application_id: "a", title_ids: ["t"], size_bytes: 1, whole_file: false }], games: [{ application_id: "a", label: "A", parts: [{ title_id: "t", kind: "patch", version: 65536, size_bytes: 1 }] }], refused: [{ application_id: "b", label: "B", code: "damaged" }, { application_id: "c", label: "C", code: "odd" }], size_bytes: 1 });
    expect(selection.packageCount).toBe(1);
    expect(selection.games[0].parts[0].kind).toBe("update");
    expect(selection.refused.map((r) => r.code)).toEqual(["damaged", "nothing_to_add"]);
  });
});

describe("the scan's progress events", () => {
  it("turn a library event into a plain sentence with counts and discoveries, and never show a path", () => {
    const event = mapScanEvent({ stage: "library:inspecting", message: "Pokemon Quest", done: 140, total: 530, found: { games: 118, updates: 12, extras: 40, damaged: 0 }, discovered: [{ id: "a-0", label: "Pokemon Quest", kind: "game" }] });
    expect(event).toMatchObject({ stage: "library:inspecting", message: t("library.scan.looking", { name: "Pokemon Quest" }), done: 140, total: 530, found: { games: 118, updates: 12, extras: 40, damaged: 0 } });
    expect(event?.discovered).toEqual([{ id: "a-0", label: "Pokemon Quest", kind: "game" }]);
    expect(event?.message).not.toContain("/");
    expect(mapScanEvent({ stage: "library:walking", message: "Switch", done: 12, total: null })?.message).toBe(t("library.scan.walking", { folder: "Switch" }));
    expect(mapScanEvent({ stage: "library:done", message: "", done: 530, total: 530 })?.message).toBe(t("library.scan.finished"));
  });

  it("leave other engine events to their own screens", () => {
    expect(mapScanEvent({ stage: "health:read", message: "x" })).toBeNull();
    expect(mapScanEvent({ stage: "inspecting", message: "x" })).toBeNull();
  });
});
