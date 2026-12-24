// @vitest-environment jsdom
// ./src/views/games/libraryFolders.test.tsx
/**
 * The folders tab told honestly: each folder says when it was looked through and what that found (or why it holds nothing yet), the strip says when the
 * whole library was last looked through, an empty library says whether it was looked through, and the words are the Add games step's words.
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import type { MockOptions } from "../../api/mockApi";
import type { CardGames, CardInfo, LibraryFolder } from "../../api/types";
import { ToastProvider } from "../../components/kit";
import { GameLibraryView } from "./GameLibraryView";
import { GamesProvider } from "./GamesContext";
import { folderMeta, folderState, nestedIn } from "./LibraryFolders";
import { chooseHint, scanDoneText } from "./libraryModel";

function Providers({ api, children }: { api: GamesApi; children: ReactNode }) {
  return (
    <GamesApiProvider api={api}>
      <ToastProvider>
        <GamesProvider>{children}</GamesProvider>
      </ToastProvider>
    </GamesApiProvider>
  );
}

const mock = (options: MockOptions = {}) => createMockApi({ delayMs: 0, ...options });
const mount = (api: GamesApi) =>
  render(
    <Providers api={api}>
      <GameLibraryView openAdd={() => undefined} />
    </Providers>,
  );

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

const NOW = Math.floor(Date.now() / 1000);
const folder = (extra: Partial<LibraryFolder> = {}): LibraryFolder => ({ id: "F", label: "F", path: "/p", purpose: "games", enabled: true, priority: 1, state: "ready", reachable: true, lastScan: NOW - 7200, counts: { files: 12, games: 10, updates: 2, extras: 0, damaged: 0 }, ...extra });

describe("what a folder says about itself", () => {
  it("counts and says when it was looked through", () => {
    expect(folderMeta(folder())).toBe(`${t("library.folder.games", { count: 10 })}, ${t("library.folder.updates", { count: 2 })} · ${t("library.folder.checked", { when: "2 hours ago" })}`);
  });

  it("says looked through and nothing there, instead of 'Ready'", () => {
    const empty = folder({ counts: { files: 0, games: 0, updates: 0, extras: 0, damaged: 0 } });
    expect(folderMeta(empty)).toBe(t("library.folder.meta.empty", { when: "2 hours ago" }));
    expect(folderState(empty).text).toBe(t("library.folder.state.empty"));
    expect(folderState(folder()).text).toBe(t("library.folder.state.ready"));
  });

  it("says why there is nothing to count: never looked through, paused, not reachable", () => {
    const none = { files: 0, games: 0, updates: 0, extras: 0, damaged: 0 };
    expect(folderMeta(folder({ state: "not_scanned", lastScan: null, counts: none }))).toBe(t("library.folder.meta.never"));
    expect(folderMeta(folder({ state: "paused", enabled: false }))).toBe(t("library.folder.meta.paused"));
    expect(folderMeta(folder({ state: "unreachable", reachable: false }))).toBe(t("library.folder.meta.unreachable"));
  });

  it("says nothing for a folder kept for something else", () => {
    expect(folderMeta(folder({ purpose: "firmware", state: "not_scanned_here" }))).toBe("");
  });
});

describe("a folder inside another folder", () => {
  const outer = folder({ id: "A", label: "Switch", path: "/games/Switch" });
  const inner = folder({ id: "B", label: "Switch_Moved", path: "/games/Switch/Review Mixed Packages/Switch_Moved" });
  const sibling = folder({ id: "C", label: "Switch 2", path: "/games/Switch 2" });

  it("names the folder it sits inside, and only that (not a sibling whose name starts the same way)", () => {
    expect(nestedIn(inner, [outer, inner, sibling])).toBe("Switch");
    expect(nestedIn(outer, [outer, inner, sibling])).toBeNull();
    expect(nestedIn(sibling, [outer, inner, sibling])).toBeNull();
  });

  it("names the closest one, ignores a paused one and a trailing slash or Windows slashes", () => {
    const mid = folder({ id: "M", label: "Review", path: "D:\\games\\Switch\\Review Mixed Packages\\" });
    const deep = folder({ id: "D", label: "Deep", path: "D:/games/Switch/Review Mixed Packages/Switch_Moved" });
    const top = folder({ id: "T", label: "Top", path: "D:/games/Switch" });
    expect(nestedIn(deep, [top, mid, deep])).toBe("Review");
    expect(nestedIn(deep, [top, { ...mid, enabled: false }, deep])).toBe("Top");
  });
});

describe("the folders tab", () => {
  it("says when the library was last looked through, beside the folders", async () => {
    mount(mock({ libraryGames: 24 }));
    expect(await screen.findByText(t("library.folders.looked", { when: "2 hours ago" }))).toBeTruthy();
  });

  it("says it was never looked through on each folder, and the row says what that means, with no time shown", async () => {
    mount(mock({ libraryGames: 24, libraryScanned: false }));
    // With nothing listed yet the folders are already open as rows.
    await waitFor(() => expect(screen.getAllByText(t("library.folder.meta.never")).length).toBe(2));
    expect(screen.queryByText(/Looked through/)).toBeNull();
  });

  it("says one folder was never looked through while the others were", async () => {
    mount(mock({ libraryGames: 24, libraryUnscannedFolders: ["Old downloads"] }));
    fireEvent.click(await screen.findByRole("button", { name: t("library.folders.manage") }));
    const row = (await screen.findByText("Old downloads", { selector: ".folder-name" })).closest("li") as HTMLElement;
    expect(within(row).getByText(t("library.folder.meta.never"))).toBeTruthy();
    expect(within(row).getByText(t("library.folder.state.not_scanned"))).toBeTruthy();
  });

  it("says looking through found nothing (and when), not 'No games found yet'", async () => {
    mount(mock({ libraryGames: 0 }));
    expect(await screen.findByText(t("library.nothing.title"))).toBeTruthy();
    fireEvent.click(screen.getAllByRole("button", { name: t("library.look") })[0]);
    expect(await screen.findByText(t("library.nothing.looked.title"))).toBeTruthy();
    expect(screen.getByText(t("library.nothing.looked.body", { when: "just now" }))).toBeTruthy();
    expect(screen.queryByText(t("library.nothing.title"))).toBeNull();
    // The next step is on screen: look again.
    expect(screen.getAllByRole("button", { name: t("library.look.again") }).length).toBeGreaterThan(0);
  });

  it("says the folders are paused when all of them are, and does not offer a Look button that cannot work", async () => {
    mount(mock({ libraryGames: 0 }));
    fireEvent.click(await screen.findByRole("button", { name: t("library.folders.manage") }));
    const labels = ["Games on my server", "Old downloads", "USB drive"];
    for (const [done, label] of labels.entries()) {
      fireEvent.click(await screen.findByRole("button", { name: t("library.folder.menu", { name: label }) }));
      fireEvent.click(screen.getByRole("button", { name: t("library.folder.pause") }));
      await waitFor(() => expect(screen.getAllByText(t("library.folder.state.paused")).length).toBe(done + 1));
    }
    expect(await screen.findByText(t("library.nothing.paused.title"))).toBeTruthy();
  });

  it("gives the focus back to the menu button once a choice is made", async () => {
    mount(mock({ libraryGames: 24 }));
    fireEvent.click(await screen.findByRole("button", { name: t("library.folders.manage") }));
    const menu = await screen.findByRole("button", { name: t("library.folder.menu", { name: "Old downloads" }) });
    fireEvent.click(menu);
    fireEvent.click(screen.getByRole("button", { name: t("library.folder.pause") }));
    await waitFor(() => expect(document.activeElement).toBe(screen.getByRole("button", { name: t("library.folder.menu", { name: "Old downloads" }) })));
  });
});

describe("the words around Choose games and the scan summary", () => {
  const card = (extra: Partial<CardInfo> = {}): CardInfo => ({ id: "c", label: "SWITCHTEST", role: "test_card", sizeBytes: 1, freeBytes: 1, health: "ok", writable: true, ...extra });
  const games = (extra: Partial<CardGames> = {}): CardGames => ({ home: "emummc", canList: true, canChange: true, canInstall: true, emummcUsable: true, why: null, sysnandFiles: 0, sysnandBytes: 0, keysSource: null, consoleFingerprint: null, ...extra });

  it("has a reason whenever Choose games is off, and none when it is on", () => {
    expect(chooseHint(null, null)).toBe(t("library.choose.none"));
    expect(chooseHint(card({ writable: false }), null)).toBe(t("library.choose.lookOnly", { name: "SWITCHTEST" }));
    expect(chooseHint(card(), games({ canInstall: false, why: { whatHappened: "A.", stillSafe: "B.", whatToDo: "C." } }))).toBe("A. C.");
    expect(chooseHint(card(), games({ canInstall: false }))).toBe(t("library.choose.cannot"));
    expect(chooseHint(card(), games())).toBeNull();
    expect(chooseHint(card(), null)).toBeNull();
  });

  it("says what was found, never hides files that could not be read, and says when it was stopped", () => {
    const found = { games: 5, updates: 1, extras: 2 };
    expect(scanDoneText({ cancelled: false, failed: 0 }, found)).toBe(t("library.scan.done", found));
    expect(scanDoneText({ cancelled: false, failed: 3 }, found)).toBe(`${t("library.scan.done", found)} ${t("library.scan.done.failed", { count: 3 })}`);
    expect(scanDoneText({ cancelled: false, failed: 1 }, found)).toContain(t("library.scan.done.failed", { count: 1 }));
    expect(scanDoneText({ cancelled: true, failed: 2 }, found)).toBe(t("library.scan.stopped"));
  });
});
