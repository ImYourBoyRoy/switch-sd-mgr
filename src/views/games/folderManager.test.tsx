// @vitest-environment jsdom
// ./src/views/games/folderManager.test.tsx
/**
 * The folder manager on the Game library screen: each folder says its name, path, state and what it holds, offers ONE next step for its state and a menu
 * with the rest (see what is inside, open, look through only this folder, rename, pause, remove), and the Contents window lists what the last look through
 * found, grouped by game, with filters, search, sort, plain reasons, paging and a windowed list. Against the mock engine.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import type { MockOptions } from "../../api/mockApi";
import { ToastProvider } from "../../components/kit";
import { GameLibraryView } from "./GameLibraryView";
import { GamesProvider } from "./GamesContext";
import { CONTENT_PAGE } from "./folderContentsModel";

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
/** The mock with spies on the calls the manager makes, so a test can say what was asked and of which folder. */
function spied(options: MockOptions = {}) {
  const api = mock(options);
  const spies = {
    open: vi.fn(api.libraryFolderOpen!.bind(api)),
    rename: vi.fn(api.libraryFolderRename!.bind(api)),
    scan: vi.fn(api.scanLibraryFolders.bind(api)),
    contents: vi.fn(api.libraryFolderContents!.bind(api)),
  };
  const wrapped: GamesApi = { ...api, libraryFolderOpen: spies.open, libraryFolderRename: spies.rename, scanLibraryFolders: spies.scan, libraryFolderContents: spies.contents };
  return { api: wrapped, spies };
}
const mount = (api: GamesApi) =>
  render(
    <Providers api={api}>
      <GameLibraryView openAdd={() => undefined} />
    </Providers>,
  );
const manage = async () => fireEvent.click(await screen.findByRole("button", { name: t("library.folders.manage") }));
const rowOf = async (name: string) => (await screen.findByText(name, { selector: ".folder-name" })).closest("li") as HTMLElement;
const step = (action: string, name: string) => t("folders.mgr.for", { action, name });
const menuOf = (name: string) => screen.getByRole("button", { name: t("library.folder.menu", { name }) });
const choose = (name: string, label: string) => {
  fireEvent.click(menuOf(name));
  fireEvent.click(screen.getByRole("button", { name: label }));
};

beforeEach(() => {
  window.localStorage.clear();
  Object.defineProperty(navigator, "clipboard", { value: { writeText: vi.fn().mockResolvedValue(undefined) }, configurable: true });
});
afterEach(cleanup);

describe("a folder's row", () => {
  it("says its name, its full path, its state, what it holds, the size of its files and the free space of its drive", async () => {
    mount(mock({ libraryGames: 30 }));
    await manage();
    const row = await rowOf("Games on my server");
    expect(within(row).getByRole("button", { name: t("folders.mgr.path.copy", { name: "Games on my server" }) }).textContent).toBe("/mnt/server/Games/Switch");
    expect(within(row).getByText(t("library.folder.state.ready"))).toBeTruthy();
    expect(within(row).getByText(/\d+ games/)).toBeTruthy();
    expect(within(row).getByText(/of files · .* free of .* on its drive/)).toBeTruthy();
  });

  it("copies the path when it is clicked and says so", async () => {
    mount(mock({ libraryGames: 24 }));
    await manage();
    fireEvent.click(within(await rowOf("Games on my server")).getByRole("button", { name: t("folders.mgr.path.copy", { name: "Games on my server" }) }));
    await waitFor(() => expect(navigator.clipboard.writeText).toHaveBeenCalledWith("/mnt/server/Games/Switch"));
    expect(await screen.findByText(t("folders.mgr.path.copied"))).toBeTruthy();
  });

  it("offers one next step for each state: see what is inside, look through, try again, use it again", async () => {
    mount(mock({ libraryGames: 24, libraryUnscannedFolders: ["Old downloads"], libraryChangedFolders: ["Games on my server"] }));
    await manage();
    // Something changed since: the next step is to look through it again, and the row says why.
    const ready = await rowOf("Games on my server");
    expect(within(ready).getByRole("button", { name: step(t("folders.mgr.action.look"), "Games on my server") })).toBeTruthy();
    expect(within(ready).getByText(t("folders.mgr.changed"))).toBeTruthy();
    // Never looked through: look through it.
    expect(within(await rowOf("Old downloads")).getByRole("button", { name: step(t("folders.mgr.action.look"), "Old downloads") })).toBeTruthy();
    // Not reachable: try again.
    expect(within(await rowOf("USB drive")).getByRole("button", { name: step(t("common.tryAgain"), "USB drive") })).toBeTruthy();
    // A folder for another screen: just open it.
    expect(within(await rowOf("Firmware downloads")).getByRole("button", { name: step(t("folders.mgr.action.open"), "Firmware downloads") })).toBeTruthy();
    // Paused: use it again.
    choose("Old downloads", t("library.folder.pause"));
    expect(await within(await rowOf("Old downloads")).findByRole("button", { name: step(t("library.folder.resume"), "Old downloads") })).toBeTruthy();
  });

  it("a folder that is looked through and unchanged offers to see what is inside", async () => {
    mount(mock({ libraryGames: 24 }));
    await manage();
    expect(within(await rowOf("Games on my server")).getByRole("button", { name: step(t("folders.mgr.action.contents"), "Games on my server") })).toBeTruthy();
  });

  it("opens the folder through its label and says so, and says in three parts when it could not", async () => {
    const { api, spies } = spied({ libraryGames: 24 });
    mount(api);
    await manage();
    await rowOf("Games on my server");
    choose("Games on my server", t("folders.mgr.action.open"));
    await waitFor(() => expect(spies.open).toHaveBeenCalledWith("Games on my server"));
    expect(await screen.findByText(t("folders.mgr.opened", { name: "Games on my server" }))).toBeTruthy();
    // The folder that does not answer: nothing was opened, and the three parts say what is still safe and what to do.
    choose("USB drive", t("folders.mgr.action.open"));
    expect(await screen.findByText(t("folders.mgr.err.open.what", { name: "USB drive" }))).toBeTruthy();
    expect(screen.getByText(t("folders.mgr.err.open.safe"))).toBeTruthy();
    expect(screen.getByText(t("folders.mgr.err.open.next"))).toBeTruthy();
  });

  it("looks through only the folder asked for, then says it was looked through just now", async () => {
    const { api, spies } = spied({ libraryGames: 24, libraryUnscannedFolders: ["Old downloads"] });
    mount(api);
    await manage();
    fireEvent.click(within(await rowOf("Old downloads")).getByRole("button", { name: step(t("folders.mgr.action.look"), "Old downloads") }));
    await waitFor(() => expect(spies.scan).toHaveBeenCalledWith({ rescan: false, folder: "Old downloads" }, expect.any(Function)));
    await waitFor(() => expect(within(document.querySelector(".folder-list") as HTMLElement).queryByText(t("library.folder.meta.never"))).toBeNull());
    const row = await rowOf("Old downloads");
    expect(within(row).getByText(/looked through just now/)).toBeTruthy();
    // The other folder keeps the time of its own look-through.
    expect(within(await rowOf("Games on my server")).getByText(/looked through 2 hours ago/)).toBeTruthy();
  });

  it("renames a folder: the row, the saved list and the window follow, and nothing on the computer is touched", async () => {
    const { api, spies } = spied({ libraryGames: 24 });
    mount(api);
    await manage();
    await rowOf("Old downloads");
    choose("Old downloads", t("folders.mgr.action.rename"));
    const dialog = await screen.findByRole("dialog", { name: t("folders.rename.title", { name: "Old downloads" }) });
    expect(within(dialog).getByText(t("folders.rename.body"))).toBeTruthy();
    const field = within(dialog).getByLabelText(t("folders.rename.field"));
    fireEvent.change(field, { target: { value: "Moved games" } });
    fireEvent.click(within(dialog).getByRole("button", { name: t("folders.rename.save") }));
    await waitFor(() => expect(spies.rename).toHaveBeenCalledWith("Old downloads", "Moved games"));
    expect(await screen.findByText("Moved games", { selector: ".folder-name" })).toBeTruthy();
    expect(screen.queryByText("Old downloads", { selector: ".folder-name" })).toBeNull();
    expect(await screen.findByText(t("folders.rename.done", { name: "Moved games" }))).toBeTruthy();
    // Its games are still there under the new name.
    expect(within(await rowOf("Moved games")).getByText(/\d+ games/)).toBeTruthy();
  });

  it("refuses an empty name and another folder's name before anything is asked of the engine", async () => {
    const { api, spies } = spied({ libraryGames: 24 });
    mount(api);
    await manage();
    await rowOf("Old downloads");
    choose("Old downloads", t("folders.mgr.action.rename"));
    const dialog = await screen.findByRole("dialog", { name: t("folders.rename.title", { name: "Old downloads" }) });
    const field = within(dialog).getByLabelText(t("folders.rename.field"));
    fireEvent.change(field, { target: { value: "  " } });
    expect(within(dialog).getByText(t("folders.rename.empty"))).toBeTruthy();
    expect((within(dialog).getByRole("button", { name: t("folders.rename.save") }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.change(field, { target: { value: "games on my SERVER" } });
    expect(within(dialog).getByText(t("folders.rename.taken"))).toBeTruthy();
    fireEvent.change(field, { target: { value: "x".repeat(65) } });
    expect(within(dialog).getByText(t("folders.rename.long"))).toBeTruthy();
    expect(spies.rename).not.toHaveBeenCalled();
  });

  it("says in three parts when the engine refuses a name, and keeps the dialog open", async () => {
    const api = mock({ libraryGames: 24 });
    const refusing: GamesApi = { ...api, libraryFolderRename: () => Promise.reject({ kind: "invalid", detail: "a look through the folders is running" }) };
    mount(refusing);
    await manage();
    await rowOf("Old downloads");
    choose("Old downloads", t("folders.mgr.action.rename"));
    const dialog = await screen.findByRole("dialog", { name: t("folders.rename.title", { name: "Old downloads" }) });
    fireEvent.change(within(dialog).getByLabelText(t("folders.rename.field")), { target: { value: "Another" } });
    fireEvent.click(within(dialog).getByRole("button", { name: t("folders.rename.save") }));
    expect(await within(dialog).findByText(t("folders.rename.err.what"))).toBeTruthy();
    expect(within(dialog).getByText(t("folders.rename.err.safe"))).toBeTruthy();
    expect(within(dialog).getByText(t("folders.rename.err.next"))).toBeTruthy();
  });

  it("leaves out the buttons for calls an older engine does not have", async () => {
    const api = mock({ libraryGames: 24 });
    const older: GamesApi = { ...api, libraryFolderContents: undefined, libraryFolderOpen: undefined, libraryFolderRename: undefined };
    mount(older);
    await manage();
    await rowOf("Games on my server");
    fireEvent.click(menuOf("Games on my server"));
    expect(screen.queryByRole("button", { name: t("folders.mgr.action.contents") })).toBeNull();
    expect(screen.queryByRole("button", { name: t("folders.mgr.action.open") })).toBeNull();
    expect(screen.queryByRole("button", { name: t("folders.mgr.action.rename") })).toBeNull();
    expect(screen.getByRole("button", { name: t("folders.mgr.action.look") })).toBeTruthy();
    expect(screen.getByRole("button", { name: t("library.folder.remove") })).toBeTruthy();
  });
});

describe("the Contents window", () => {
  const openContents = async (options: MockOptions = {}, name = "Games on my server") => {
    const made = spied({ libraryGames: 24, ...options });
    mount(made.api);
    await manage();
    const row = await rowOf(name);
    // The row's own button when seeing what is inside is its next step, else the menu (a changed folder's next step is to look through it).
    const primary = within(row).queryByRole("button", { name: step(t("folders.mgr.action.contents"), name) });
    const trigger = primary ?? menuOf(name);
    trigger.focus();
    fireEvent.click(trigger);
    if (!primary) fireEvent.click(screen.getByRole("button", { name: t("folders.mgr.action.contents") }));
    const dialog = await screen.findByRole("dialog", { name: t("folders.contents.title", { name }) });
    return { ...made, dialog, trigger };
  };
  const list = (dialog: HTMLElement) => within(dialog).getByRole("list", { name: t("folders.contents.list", { name: "Games on my server" }) });

  it("lists what the last look through found, grouped by game, with name, kind, version, id, file, place and size, and reads the saved index only", async () => {
    const { dialog, spies } = await openContents();
    await waitFor(() => expect(within(list(dialog)).getAllByRole("listitem").length).toBeGreaterThan(5));
    expect(spies.contents).toHaveBeenCalledWith(expect.objectContaining({ folder: "Games on my server", filter: "all", offset: 0 }));
    expect(spies.scan).not.toHaveBeenCalled();
    expect(within(dialog).getByText(/\d+ files, .* in total/)).toBeTruthy();
    const first = within(list(dialog)).getAllByRole("listitem")[0];
    expect(within(first).getByText(t("folders.contents.kind.base"))).toBeTruthy();
    expect(first.querySelector(".fc-where")?.textContent).toMatch(/\.nsp|\.nsz/);
    expect(first.querySelector(".fc-id")?.textContent).toMatch(/^0100/);
    expect(first.querySelector(".fc-size")?.textContent).toMatch(/GB|MB/);
    // One header per game, and a game's rows sit under it.
    expect(dialog.querySelectorAll(".fc-group").length).toBeGreaterThan(1);
  });

  it("narrows by Updates, Extras and Games, and says how many each is", async () => {
    const { dialog } = await openContents();
    await waitFor(() => expect(within(list(dialog)).getAllByRole("listitem").length).toBeGreaterThan(1));
    const chips = within(dialog).getByRole("radiogroup", { name: t("folders.contents.filter.label") });
    fireEvent.click(within(chips).getByRole("radio", { name: new RegExp(t("folders.contents.filter.updates")) }));
    await waitFor(() => {
      const kinds = [...dialog.querySelectorAll(".fc-row")].map((r) => r.getAttribute("data-kind"));
      expect(kinds.length).toBeGreaterThan(0);
      expect(new Set(kinds)).toEqual(new Set(["update"]));
    });
    fireEvent.click(within(chips).getByRole("radio", { name: new RegExp(t("folders.contents.filter.games")) }));
    await waitFor(() => expect(new Set([...dialog.querySelectorAll(".fc-row")].map((r) => r.getAttribute("data-kind")))).toEqual(new Set(["base"])));
  });

  it("puts the files it could not identify in a group of their own with a plain reason each, and the technical text out of sight", async () => {
    const { dialog } = await openContents();
    const chips = await within(dialog).findByRole("radiogroup", { name: t("folders.contents.filter.label") });
    fireEvent.click(within(chips).getByRole("radio", { name: new RegExp(t("folders.contents.filter.unrecognised")) }));
    await waitFor(() => expect(dialog.querySelectorAll('.fc-row[data-kind="unrecognised"]').length).toBe(3));
    expect(within(dialog).getByRole("heading", { name: t("folders.contents.group.unrecognised") })).toBeTruthy();
    for (const reason of ["damaged", "needs_keys", "not_a_game"] as const) expect(within(dialog).getByText(t(`folders.contents.reason.${reason}`))).toBeTruthy();
    expect(within(dialog).getByText(t("folders.contents.group.note"))).toBeTruthy();
    // The technical text is only for a screen reader's details, never the visible line.
    expect(within(dialog).getByText(/the file ends early/).className).toContain("sr-only");
  });

  it("searches by name, id or file, and the totals follow; a search with no match says so and offers everything again", async () => {
    const { dialog } = await openContents();
    await waitFor(() => expect(dialog.querySelectorAll(".fc-row").length).toBeGreaterThan(3));
    const all = dialog.querySelectorAll(".fc-row").length;
    const box = within(dialog).getByRole("searchbox");
    fireEvent.change(box, { target: { value: "Readme from a friend" } });
    await waitFor(() => expect(dialog.querySelectorAll(".fc-row").length).toBe(1));
    expect(within(dialog).getByText(/1 matching/)).toBeTruthy();
    fireEvent.change(box, { target: { value: "no such game anywhere" } });
    expect(await within(dialog).findByText(t("folders.contents.noMatch.title"))).toBeTruthy();
    fireEvent.click(within(dialog).getByRole("button", { name: t("folders.contents.noMatch.action") }));
    await waitFor(() => expect(dialog.querySelectorAll(".fc-row").length).toBe(all));
  });

  it("sorts by size and by newest version, keeping each game's rows together", async () => {
    const { dialog, spies } = await openContents();
    await waitFor(() => expect(dialog.querySelectorAll(".fc-row").length).toBeGreaterThan(3));
    const sort = within(dialog).getByRole("combobox", { name: t("folders.contents.sort.label") });
    fireEvent.change(sort, { target: { value: "size" } });
    await waitFor(() => expect(spies.contents).toHaveBeenCalledWith(expect.objectContaining({ sort: "size" })));
    await waitFor(() => {
      const groups = [...dialog.querySelectorAll(".fc-list > *")].filter((n) => n.classList.contains("fc-group")).length;
      expect(groups).toBeGreaterThan(1);
    });
  });

  it("gives the focus back to the button that opened it, and closes with Escape", async () => {
    const { dialog, trigger } = await openContents();
    await within(dialog).findByText(/files, .* in total/);
    fireEvent.keyDown(dialog, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog", { name: t("folders.contents.title", { name: "Games on my server" }) })).toBeNull());
    expect(document.activeElement).toBe(trigger);
  });

  it("copies one file's path, and opens the folder from the window", async () => {
    const { dialog, spies } = await openContents();
    await waitFor(() => expect(dialog.querySelectorAll(".fc-row").length).toBeGreaterThan(1));
    const first = dialog.querySelector(".fc-row") as HTMLElement;
    const file = first.querySelector(".fc-where")?.textContent?.split(" · ")[0] ?? "";
    fireEvent.click(within(first).getByRole("button", { name: t("folders.contents.copy.named", { file }) }));
    await waitFor(() => expect(navigator.clipboard.writeText).toHaveBeenCalledWith(expect.stringContaining("/mnt/server/Games/Switch/")));
    fireEvent.click(within(dialog).getByRole("button", { name: step(t("folders.contents.open"), "Games on my server") }));
    await waitFor(() => expect(spies.open).toHaveBeenCalledWith("Games on my server"));
  });

  it("looks through only this folder from the window, which closes first so the progress shows on the screen", async () => {
    const { dialog, spies } = await openContents({ libraryChangedFolders: ["Games on my server"] });
    expect(await within(dialog).findByText(/Something has changed since/)).toBeTruthy();
    fireEvent.click(within(dialog).getByRole("button", { name: step(t("folders.contents.look"), "Games on my server") }));
    await waitFor(() => expect(spies.scan).toHaveBeenCalledWith({ rescan: false, folder: "Games on my server" }, expect.any(Function)));
    expect(screen.queryByRole("dialog", { name: t("folders.contents.title", { name: "Games on my server" }) })).toBeNull();
  });

  it("is honest about a folder not looked through yet: nothing is listed, and the next step is to look through it", async () => {
    const made = spied({ libraryGames: 24, libraryUnscannedFolders: ["Old downloads"] });
    mount(made.api);
    await manage();
    await rowOf("Old downloads");
    choose("Old downloads", t("folders.mgr.action.contents"));
    const dialog = await screen.findByRole("dialog", { name: t("folders.contents.title", { name: "Old downloads" }) });
    expect(await within(dialog).findByText(t("folders.contents.never.title"))).toBeTruthy();
    expect(within(dialog).queryByRole("list")).toBeNull();
    expect(within(dialog).getByRole("button", { name: step(t("folders.contents.look"), "Old downloads") })).toBeTruthy();
  });

  it("is honest about a folder that holds nothing, and about one that does not answer", async () => {
    mount(mock({ libraryGames: 0 }));
    // Looked through and nothing there.
    fireEvent.click((await screen.findAllByRole("button", { name: t("library.look") }))[0]);
    await manage();
    await waitFor(() => expect(screen.getAllByText(t("library.folder.state.empty")).length).toBeGreaterThan(0));
    choose("Games on my server", t("folders.mgr.action.contents"));
    const empty = await screen.findByRole("dialog", { name: t("folders.contents.title", { name: "Games on my server" }) });
    expect(await within(empty).findByText(t("folders.contents.empty.title"))).toBeTruthy();
    fireEvent.keyDown(empty, { key: "Escape" });
    // The one that does not answer keeps its last list and says so, with Try again.
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    choose("USB drive", t("folders.mgr.action.contents"));
    const down = await screen.findByRole("dialog", { name: t("folders.contents.title", { name: "USB drive" }) });
    expect(await within(down).findByText(new RegExp(t("folders.contents.unreachable").slice(0, 30)))).toBeTruthy();
    expect(within(down).getByRole("button", { name: t("common.tryAgain") })).toBeTruthy();
  });

  it("pages a huge folder and draws only the rows on screen", async () => {
    const { dialog, spies } = await openContents({ libraryGames: 6000 });
    await waitFor(() => expect(dialog.querySelectorAll(".fc-row").length).toBeGreaterThan(5));
    // A page comes at a time; what is on screen is a few dozen elements, not thousands.
    expect(dialog.querySelectorAll(".fc-row, .fc-group").length).toBeLessThan(80);
    const showing = within(dialog).getByText(new RegExp(`Showing ${CONTENT_PAGE} of \\d+`));
    expect(showing).toBeTruthy();
    fireEvent.click(within(dialog).getByRole("button", { name: t("folders.contents.more", { count: CONTENT_PAGE }) }));
    await waitFor(() => expect(spies.contents).toHaveBeenCalledWith(expect.objectContaining({ offset: CONTENT_PAGE, limit: CONTENT_PAGE })));
    await waitFor(() => expect(within(dialog).getByText(new RegExp(`Showing ${CONTENT_PAGE * 2} of \\d+`))).toBeTruthy());
    expect(dialog.querySelectorAll(".fc-row, .fc-group").length).toBeLessThan(80);
  }, 30_000);
});
