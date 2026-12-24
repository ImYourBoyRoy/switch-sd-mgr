// ./src/views/games/folderContentsModel.test.ts
/** The pure parts of the Contents window and the folder row: grouping by game, the windowed layout, the words for a row, and the one next step of a folder. */
import { describe, expect, it } from "vitest";
import { t } from "../../i18n";
import { formatBytes } from "../../api/format";
import type { FolderContentRow, LibraryFolder } from "../../api/types";
import { CONTENT_HEADER_REM, CONTENT_ROW_REM, buildContentEntries, contentVersionWords, layoutOfContents, placeWords, reasonWords } from "./folderContentsModel";
import { folderFacts, primaryOf } from "./LibraryFolders";
import { visibleRange } from "./libraryModel";

const row = (extra: Partial<FolderContentRow> = {}): FolderContentRow => ({ path: "/p/a.nsp", relative: "a.nsp", file: "a.nsp", dir: "", kind: "base", applicationId: "0100aaaa00000000", titleId: "0100aaaa00000000", version: 0, label: "Pocket Quest", sizeBytes: 100, fileSizeBytes: 100, titlesInFile: 1, compressed: false, damaged: false, ...extra });

describe("grouping rows by game", () => {
  it("puts one header before each game's rows and one for the files that were not recognised", () => {
    const rows = [
      row({ path: "/p/1", kind: "base" }),
      row({ path: "/p/2", kind: "update", titleId: "0100aaaa00000800", version: 65536 }),
      row({ path: "/p/3", kind: "base", applicationId: "0100bbbb00000000", label: "Sky Run" }),
      row({ path: "/p/4", kind: "unrecognised", applicationId: undefined, titleId: undefined, label: "notes.nsp", reason: "not_a_game" }),
      row({ path: "/p/5", kind: "unrecognised", applicationId: undefined, titleId: undefined, label: "other.xci", reason: "needs_keys" }),
    ];
    const entries = buildContentEntries(rows);
    expect(entries.map((e) => e.kind)).toEqual(["header", "row", "row", "header", "row", "header", "row", "row"]);
    const headers = entries.flatMap((e) => (e.kind === "header" ? [e] : []));
    expect(headers.map((h) => [h.title, h.rows, h.unrecognised])).toEqual([
      ["Pocket Quest", 2, false],
      ["Sky Run", 1, false],
      [t("folders.contents.group.unrecognised"), 2, true],
    ]);
  });

  it("does not announce a game twice when its rows continue on the next page", () => {
    const first = [row({ path: "/p/1" })];
    const more = [...first, row({ path: "/p/2", kind: "update", titleId: "0100aaaa00000800", version: 65536 })];
    expect(buildContentEntries(more).filter((e) => e.kind === "header")).toHaveLength(1);
  });
});

describe("the windowed list", () => {
  it("draws a few dozen entries of a folder of twenty thousand", () => {
    const rows = Array.from({ length: 20_000 }, (_, i) => row({ path: `/p/${i}`, applicationId: `0100${String(Math.floor(i / 4)).padStart(12, "0")}`, label: `Game ${Math.floor(i / 4)}` }));
    const entries = buildContentEntries(rows);
    const layout = layoutOfContents(entries, CONTENT_ROW_REM * 16, CONTENT_HEADER_REM * 16);
    expect(layout.total).toBe(20_000 * CONTENT_ROW_REM * 16 + 5_000 * CONTENT_HEADER_REM * 16);
    const middle = visibleRange(layout, layout.total / 2, 640);
    expect(middle.end - middle.start).toBeLessThan(40);
    expect(middle.start).toBeGreaterThan(1000);
    const top = visibleRange(layout, 0, 640);
    expect(top.start).toBe(0);
    expect(visibleRange(layoutOfContents([], 60, 40), 0, 640)).toEqual({ start: 0, end: 0 });
  });
});

describe("the words for a row", () => {
  it("names a version the library's way: the label the game shows, an original release, a release number, a plain version, none for an extra", () => {
    expect(contentVersionWords(row({ versionLabel: "1.0.4" }))).toBe("1.0.4");
    expect(contentVersionWords(row({ version: 0 }))).toBe(t("library.version.original"));
    expect(contentVersionWords(row({ kind: "update", version: 3 * 65536 }))).toBe(t("library.version.release", { n: 3 }));
    expect(contentVersionWords(row({ kind: "update", version: 70000 }))).toBe(t("library.version.version", { n: 70000 }));
    expect(contentVersionWords(row({ kind: "extra", version: 0 }))).toBe(t("library.none"));
    expect(contentVersionWords(row({ kind: "unrecognised", version: undefined }))).toBe(t("library.none"));
  });

  it("says why a file was not recognised in a sentence, and where a file lives", () => {
    expect(reasonWords("damaged")).toBe(t("folders.contents.reason.damaged"));
    expect(reasonWords("needs_keys")).toBe(t("folders.contents.reason.needs_keys"));
    expect(reasonWords("not_a_game")).toBe(t("folders.contents.reason.not_a_game"));
    expect(reasonWords(undefined)).toBe("");
    expect(placeWords({ dir: "" })).toBe(t("folders.contents.top"));
    expect(placeWords({ dir: "Pocket Quest" })).toBe(t("folders.contents.where", { dir: "Pocket Quest" }));
  });
});

const NOW = Math.floor(Date.now() / 1000);
const folder = (extra: Partial<LibraryFolder> = {}): LibraryFolder => ({ id: "F", label: "F", path: "/p", purpose: "games", enabled: true, priority: 1, state: "ready", reachable: true, lastScan: NOW, counts: { files: 12, games: 10, updates: 2, extras: 0, damaged: 0 }, ...extra });

describe("the one next step of a folder", () => {
  const can = { contents: true };
  it("follows the folder's state", () => {
    expect(primaryOf(folder(), can)).toBe("contents");
    expect(primaryOf(folder(), { contents: false })).toBe("open");
    expect(primaryOf(folder({ changed: true }), can)).toBe("look");
    expect(primaryOf(folder({ state: "not_scanned", lastScan: null }), can)).toBe("look");
    expect(primaryOf(folder({ state: "unreachable", reachable: false }), can)).toBe("retry");
    expect(primaryOf(folder({ state: "paused", enabled: false }), can)).toBe("resume");
    expect(primaryOf(folder({ counts: { files: 0, games: 0, updates: 0, extras: 0, damaged: 0 } }), can)).toBe("open");
    expect(primaryOf(folder({ purpose: "firmware", state: "not_scanned_here" }), can)).toBe("open");
  });

  it("says how much the folder's files add up to and how much room is left, and nothing when it does not know", () => {
    expect(folderFacts(folder({ sizeBytes: 3_000_000_000, freeBytes: 40_000_000_000, totalBytes: 500_000_000_000 }))).toBe(`${t("folders.mgr.size", { size: formatBytes(3_000_000_000) })} · ${t("folders.mgr.space", { free: formatBytes(40_000_000_000), total: formatBytes(500_000_000_000) })}`);
    expect(folderFacts(folder({ freeBytes: 5_000_000_000, totalBytes: null }))).toBe(t("folders.mgr.space.free", { free: formatBytes(5_000_000_000) }));
    expect(folderFacts(folder())).toBe("");
    expect(folderFacts(folder({ state: "unreachable", sizeBytes: 5, freeBytes: 5 }))).toBe("");
    expect(folderFacts(folder({ purpose: "firmware", sizeBytes: 5 }))).toBe("");
  });
});
