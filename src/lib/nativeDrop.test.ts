// ./src/lib/nativeDrop.test.ts
import { afterEach, describe, expect, it, vi } from "vitest";
import type { LibraryFolderEdit } from "../api/types";
import { baseName, canHandleDrop, classifyDrop, endingOf, foldersToOffer, parentOf, tauriDropSource, trimEnd, withFolders } from "./nativeDrop";

afterEach(() => {
  vi.doUnmock("@tauri-apps/api/webview");
  vi.resetModules();
});

describe("telling a drop apart", () => {
  it("takes game files by their ending, no ending for a folder, and anything else as unused", () => {
    const kinds = classifyDrop(["/games/Zelda.NSP", "/games/Mario.xci", "/games/Old", "/games/notes.txt", "/games/pack.zip", "C:\\Games\\Mario Kart.nsz", "/games/Games 2.0"]);
    expect(kinds.games).toEqual(["/games/Zelda.NSP", "/games/Mario.xci", "C:\\Games\\Mario Kart.nsz"]);
    expect(kinds.folders).toEqual(["/games/Old", "/games/Games 2.0"]);
    expect(kinds.other).toEqual(["/games/notes.txt", "/games/pack.zip"]);
  });

  it("only offers an overlay for a drop that has something to do", () => {
    expect(canHandleDrop(classifyDrop(["/a/b.zip", "/a/c.png"]))).toBe(false);
    expect(canHandleDrop(classifyDrop(["/a/b.zip", "/a/Games"]))).toBe(true);
    expect(canHandleDrop(classifyDrop(["/a/b.nsp"]))).toBe(true);
    expect(canHandleDrop(classifyDrop([]))).toBe(false);
  });

  it("reads names and endings from either kind of path", () => {
    expect(baseName("C:\\Games\\Zelda.nsp")).toBe("Zelda.nsp");
    expect(baseName("/games/Zelda.nsp/")).toBe("Zelda.nsp");
    expect(endingOf("Zelda.nsp")).toBe("nsp");
    expect(endingOf("archive")).toBe("");
    expect(endingOf(".hidden")).toBe("");
    expect(endingOf("v1.0")).toBe("");
  });

  it("finds the folder a file sits in, written like the path", () => {
    expect(parentOf("/games/Zelda.nsp")).toBe("/games");
    expect(parentOf("C:\\Games\\Zelda.nsp")).toBe("C:\\Games");
    expect(parentOf("C:\\Zelda.nsp")).toBe("C:\\");
    expect(parentOf("Zelda.nsp")).toBeNull();
  });
});

describe("what a drop offers", () => {
  it("offers each dropped folder and the folder of each game file, once", () => {
    const kinds = classifyDrop(["/games/Zelda.nsp", "/games/Mario.nsp", "/more/Folder", "/games/"]);
    expect(foldersToOffer(kinds)).toEqual(["/more/Folder", "/games"]);
  });

  it("writes a path without the separator at its end, but keeps a drive root whole", () => {
    expect(trimEnd("/games/")).toBe("/games");
    expect(trimEnd("C:\\Games\\")).toBe("C:\\Games");
    expect(trimEnd("C:\\")).toBe("C:\\");
    expect(trimEnd("/")).toBe("/");
  });

  it("adds new folders to the list with a unique label and the next priority, and says which were already there", () => {
    const current: LibraryFolderEdit[] = [
      { label: "Games", path: "/mnt/Games", purpose: "games", enabled: true, priority: 1 },
      { label: "Backup", path: "/mnt/backup", purpose: "games", enabled: false, priority: 4 },
    ];
    const result = withFolders(current, ["/other/Games", "/mnt/games/", "/x/New"]);
    expect(result.added).toEqual(["/other/Games", "/x/New"]);
    expect(result.already).toEqual(["/mnt/games/"]);
    expect(result.folders.map((f) => [f.label, f.priority, f.purpose, f.enabled])).toEqual([
      ["Games", 1, "games", true],
      ["Backup", 4, "games", false],
      ["Games 2", 5, "games", true],
      ["New", 6, "games", true],
    ]);
    expect(current).toHaveLength(2);
  });
});

describe("the Tauri webview source", () => {
  it("hands the window's drag and drop events on, and the call it returns stops listening", async () => {
    const listeners: Array<(event: { payload: unknown }) => void> = [];
    const send = (event: { payload: unknown }) => listeners.forEach((l) => l(event));
    const stop = vi.fn();
    vi.doMock("@tauri-apps/api/webview", () => ({
      getCurrentWebview: () => ({
        onDragDropEvent: async (handler: (event: { payload: unknown }) => void) => {
          listeners.push(handler);
          return stop;
        },
      }),
    }));
    const { tauriDropSource: source } = await import("./nativeDrop");
    const seen: unknown[] = [];
    const off = await source((event) => seen.push(event));
    send({ payload: { type: "enter", paths: ["/a/b.nsp"], position: { x: 1, y: 2 } } });
    send({ payload: { type: "over", position: { x: 3, y: 4 } } });
    send({ payload: { type: "drop", paths: ["/a/b.nsp"], position: { x: 3, y: 4 } } });
    send({ payload: { type: "leave" } });
    expect(seen).toEqual([{ type: "enter", paths: ["/a/b.nsp"] }, { type: "over" }, { type: "drop", paths: ["/a/b.nsp"] }, { type: "leave" }]);
    off();
    expect(stop).toHaveBeenCalled();
  });

  it("does nothing and does not throw where there is no Tauri window (the browser preview)", async () => {
    const off = await tauriDropSource(() => undefined);
    expect(() => off()).not.toThrow();
  });
});
