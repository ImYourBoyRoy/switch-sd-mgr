// @vitest-environment jsdom
// ./src/views/games/GameLibrary.test.tsx
/** The Game library screen and the per-game Add games step against the mock engine: folders, a scan that fills the list, the DOM budget, search, filters, the drawer and the parts. */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import type { MockOptions } from "../../api/mockApi";
import { ToastProvider } from "../../components/kit";
import { AddGamesView } from "./AddGamesView";
import { GameLibraryView } from "./GameLibraryView";
import { GamesProvider } from "./GamesContext";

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
const items = () => document.querySelectorAll('[role="listitem"]');
/** The number shown above a label in the collection overview. */
const overviewStat = (overview: HTMLElement, label: string) => within(overview).getByText(label).previousElementSibling?.textContent;

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

describe("folders", () => {
  it("centres one button and one sentence when there is no folder, then lists the folder it adds", async () => {
    render(
      <Providers api={mock({ libraryEmpty: true })}>
        <GameLibraryView openAdd={() => undefined} />
      </Providers>,
    );
    expect(await screen.findByText(t("library.empty.body"))).toBeTruthy();
    expect(screen.queryByRole("button", { name: t("library.look") })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: t("library.folders.add") }));
    expect(await screen.findByText("My new games folder")).toBeTruthy();
    expect(screen.getByText(t("library.folder.state.not_scanned"))).toBeTruthy();
    expect(screen.getAllByRole("button", { name: t("library.look") }).length).toBeGreaterThan(0);
  });

  it("is one compact strip of chips with each folder's games or state in words, and no path (only a tooltip); Manage folders shows the rows", async () => {
    render(
      <Providers api={mock({ libraryGames: 30 })}>
        <GameLibraryView openAdd={() => undefined} />
      </Providers>,
    );
    expect(await screen.findByText("Games on my server")).toBeTruthy();
    await waitFor(() => expect(document.querySelectorAll(".folder-chip").length).toBe(3));
    expect(screen.getByText(t("library.folder.state.unreachable"))).toBeTruthy();
    expect(screen.queryByText(t("library.folders.purpose.firmware"))).toBeNull();
    expect(document.querySelector(".folder-chip")?.getAttribute("title")).toBe("/mnt/server/Games/Switch");
    expect(document.body.textContent).not.toContain("/mnt/server");
    fireEvent.click(screen.getByRole("button", { name: t("library.folders.manage") }));
    expect(screen.getAllByText(t("library.folder.state.ready")).length).toBe(2);
    expect(screen.getByText(t("library.folders.purpose.firmware"))).toBeTruthy();
    expect(screen.getAllByText(/\d+ games, .* updates, .* extras/, { selector: ".folder-meta" }).length).toBe(2);
    // The manager writes each folder's path out in full (click to copy it); the compact strip above kept it to a tooltip.
    expect(screen.getByRole("button", { name: t("folders.mgr.path.copy", { name: "Games on my server" }) }).textContent).toBe("/mnt/server/Games/Switch");
    expect(screen.getByText("Games on my server", { selector: ".folder-name" }).getAttribute("title")).toBe("/mnt/server/Games/Switch");
    fireEvent.click(screen.getByRole("button", { name: t("library.folders.done") }));
    expect(document.querySelectorAll(".folder-chip").length).toBe(3);
  });

  it("removes a folder from the list after saying the files are not deleted, and pauses and resumes one", async () => {
    render(
      <Providers api={mock({ libraryGames: 30 })}>
        <GameLibraryView openAdd={() => undefined} />
      </Providers>,
    );
    fireEvent.click(await screen.findByRole("button", { name: t("library.folders.manage") }));
    fireEvent.click(await screen.findByRole("button", { name: t("library.folder.menu", { name: "Old downloads" }) }));
    fireEvent.click(screen.getByRole("button", { name: t("library.folder.pause") }));
    expect(await screen.findByText(t("library.folder.state.paused"))).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("library.folder.menu", { name: "Old downloads" }) }));
    fireEvent.click(screen.getByRole("button", { name: t("library.folder.resume") }));
    await waitFor(() => expect(screen.queryByText(t("library.folder.state.paused"))).toBeNull());
    fireEvent.click(screen.getByRole("button", { name: t("library.folder.menu", { name: "Old downloads" }) }));
    fireEvent.click(screen.getByRole("button", { name: t("library.folder.remove") }));
    const dialog = await screen.findByRole("alertdialog");
    expect(within(dialog).getByText(/Your files are not deleted/)).toBeTruthy();
    fireEvent.click(within(dialog).getByRole("button", { name: t("library.folder.remove") }));
    await waitFor(() => expect(screen.queryByText("Old downloads")).toBeNull());
  });
});

describe("the list", () => {
  it("fills with games after Look for games, one row per game with cover, name, maker, versions, extras, size and a state", async () => {
    render(
      <Providers api={mock({ libraryGames: 24, libraryScanned: false })}>
        <GameLibraryView openAdd={() => undefined} />
      </Providers>,
    );
    expect(await screen.findByText(t("library.nothing.title"))).toBeTruthy();
    fireEvent.click(screen.getAllByRole("button", { name: t("library.look") })[0]);
    await waitFor(() => expect(items().length).toBeGreaterThan(5));
    expect(Number(overviewStat(await screen.findByLabelText(t("library.summary.label")), t("library.summary.games")))).toBeGreaterThan(0);
    const row = items()[0] as HTMLElement;
    expect(row.querySelector(".kit-art")).not.toBeNull();
    expect(row.querySelector(".lib-name")?.textContent).toBeTruthy();
    expect(row.querySelector(".lib-sub")?.textContent).toBeTruthy();
    // The versions and extras read as one line under the name (the per-column layout is only for the Add games picker).
    expect(row.querySelector(".lib-summary")?.textContent).toBeTruthy();
    expect(row.querySelector(".lib-col-base")).toBeNull();
    expect(row.querySelector(".lib-col-size")?.textContent).toMatch(/B$/);
    // Never a raw file name as a name.
    for (const name of document.querySelectorAll(".lib-name")) expect(name.textContent).not.toMatch(/\.nsp|\[01|\[v\d/);
  });

  it("keeps 2,000 games inside a few dozen elements wherever the list is scrolled", async () => {
    render(
      <Providers api={mock({ libraryGames: 2000 })}>
        <GameLibraryView openAdd={() => undefined} />
      </Providers>,
    );
    await waitFor(() => expect(items().length).toBeGreaterThan(5), { timeout: 5000 });
    expect(overviewStat(await screen.findByLabelText(t("library.summary.label")), t("library.summary.games"))).toBe("2000");
    expect(items().length).toBeLessThan(60);
    // Letters head the groups.
    expect(document.querySelectorAll(".lib-group h3").length).toBeGreaterThan(0);
    const before = items()[1]?.textContent;
    const scroller = screen.getByTestId("library-scroll");
    fireEvent.scroll(scroller, { target: { scrollTop: 60_000 } });
    await waitFor(() => expect(items()[1]?.textContent).not.toBe(before));
    expect(items().length).toBeLessThan(60);
    // The group in force is pinned at the top.
    expect(document.querySelector(".lib-sticky-name")?.textContent).toMatch(/^[A-Z#]/);
  }, 20_000);

  it("searches and filters with live counts that match what the filter then lists, and clears the search", async () => {
    render(
      <Providers api={mock({ libraryGames: 80 })}>
        <GameLibraryView openAdd={() => undefined} />
      </Providers>,
    );
    await waitFor(() => expect(items().length).toBeGreaterThan(5));
    const option = await screen.findByRole("radio", { name: new RegExp(`^${t("library.filter.damaged")}`) });
    const count = Number(option.querySelector(".chip-count")?.textContent);
    expect(count).toBe(1);
    fireEvent.click(option);
    expect(await screen.findByText(t("library.count.filtered", { shown: count, total: 80 }))).toBeTruthy();
    await waitFor(() => expect(items().length).toBeLessThanOrEqual(count + 1));
    fireEvent.click(screen.getByRole("radio", { name: new RegExp(`^${t("library.chip.all")}`) }));
    fireEvent.change(screen.getByPlaceholderText(t("library.search")), { target: { value: "zzzz nothing like this" } });
    expect(await screen.findByText(t("games.noMatch.title"))).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("games.noMatch.action") }));
    await waitFor(() => expect(items().length).toBeGreaterThan(5));
  });

  it("groups by letter, folder or status and remembers the choice", async () => {
    render(
      <Providers api={mock({ libraryGames: 60 })}>
        <GameLibraryView openAdd={() => undefined} />
      </Providers>,
    );
    await waitFor(() => expect(items().length).toBeGreaterThan(5));
    fireEvent.change(screen.getByLabelText(t("library.group.label")), { target: { value: "status" } });
    await waitFor(() => expect(document.querySelector(".lib-group h3")?.textContent).toBe(t("library.group.status.needs_attention")));
    expect(window.localStorage.getItem("ssm.libraryGroup")).toBe("status");
    fireEvent.change(screen.getByLabelText(t("library.group.label")), { target: { value: "none" } });
    await waitFor(() => expect(document.querySelectorAll(".lib-group").length).toBe(0));
  });
});

describe("the detail drawer and adding", () => {
  it("opens a game with its parts, what is missing and where the files are, and hands the game to the Add games step", async () => {
    const added: string[][] = [];
    render(
      <Providers api={mock({ libraryGames: 40 })}>
        <GameLibraryView openAdd={(ids) => added.push(ids)} />
      </Providers>,
    );
    await waitFor(() => expect(items().length).toBeGreaterThan(5));
    // A game the card does not hold yet, so it can be added.
    fireEvent.click(await screen.findByRole("radio", { name: new RegExp(`^${t("library.filter.not_on_card")}`) }));
    await screen.findByText(/^\d+ of \d+ games$/, { selector: ".lib-count" });
    await waitFor(() => expect(screen.getAllByRole("button", { name: /^Open / }).length).toBeGreaterThan(0));
    fireEvent.click(screen.getAllByRole("button", { name: /^Open / })[0]);
    const drawer = await screen.findByRole("dialog");
    expect(await within(drawer).findByText(t("library.parts.title"))).toBeTruthy();
    expect(within(drawer).getByText(t("library.drawer.missing"))).toBeTruthy();
    expect(within(drawer).getByText(t("library.parts.game"))).toBeTruthy();
    // The path is only in a tooltip; the sentence names the folder and the file.
    fireEvent.click(within(drawer).getByRole("button", { name: t("library.drawer.where") }));
    expect(within(drawer).getAllByText(/Found in folder/).length).toBeGreaterThan(0);
    expect(drawer.textContent).not.toContain("/mnt/server");
    fireEvent.click(within(drawer).getByRole("button", { name: t("library.drawer.add") }));
    expect(added).toHaveLength(1);
    expect(added[0]).toHaveLength(1);
  });

  it("chooses several games and adds them to the card together", async () => {
    const added: string[][] = [];
    render(
      <Providers api={mock({ libraryGames: 40 })}>
        <GameLibraryView openAdd={(ids) => added.push(ids)} />
      </Providers>,
    );
    await waitFor(() => expect(items().length).toBeGreaterThan(5));
    fireEvent.click(screen.getByRole("button", { name: t("library.choose") }));
    const boxes = await screen.findAllByRole("checkbox", { name: /^Select / });
    fireEvent.click(boxes[0]);
    fireEvent.click(boxes[1]);
    expect(screen.getByText(t("select.count", { count: 2 }))).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("library.choose.add") }));
    expect(added[0]).toHaveLength(2);
  });
});

describe("Add games: one row per game", () => {
  it("lists games, not files: clean names, columns, a plain state, and a reason for what cannot be added", async () => {
    render(
      <Providers api={mock({ libraryGames: 30 })}>
        <AddGamesView openGames={() => undefined} />
      </Providers>,
    );
    fireEvent.click(await screen.findByRole("button", { name: t("add.where.choose") }));
    await screen.findByText(t("add.pick.title"));
    await screen.findByText(/^\d+ games?, /);
    const names = [...document.querySelectorAll(".lib-name")].map((n) => n.textContent ?? "");
    expect(names.length).toBeGreaterThan(5);
    expect(new Set(names).size).toBe(names.length);
    for (const name of names) expect(name).not.toMatch(/\.nsp|\[01|\[v\d/);
    expect(document.querySelector(".lib-head")?.textContent).toContain(t("library.col.base"));
    // Each game appears once, with its tag in words.
    expect(screen.getAllByText(t("library.tag.new_to_card")).length).toBeGreaterThan(0);
    // What cannot be added is listed under its own chip with the reason, and cannot be ticked.
    fireEvent.click(screen.getByRole("button", { name: new RegExp(t("add.chip.cant_add")) }));
    await waitFor(() => expect(items().length).toBe(2));
    expect(screen.getAllByText(t("library.cant.damaged")).length).toBeGreaterThan(0);
    expect(screen.getAllByText(t("library.cant.no_game")).length).toBeGreaterThan(0);
    for (const box of screen.getAllByRole("checkbox", { name: /^Add / })) expect((box as HTMLInputElement).disabled).toBe(true);
  });

  it("opens on the choosing step with the games chosen in the library ticked, and a running total", async () => {
    const api = mock({ libraryGames: 40 });
    const list = await api.libraryList({ query: "", filters: ["new_to_card"], sort: "name", group: "none", cardId: "card-test" });
    const ids = list.rows.slice(0, 3).map((r) => r.id);
    render(
      <Providers api={api}>
        <AddGamesView openGames={() => undefined} preselected={ids} />
      </Providers>,
    );
    expect(await screen.findByText(t("add.pick.title"))).toBeTruthy();
    expect(await screen.findByText(/^3 games, .* free after$/)).toBeTruthy();
    await waitFor(() => expect(screen.getAllByRole("checkbox", { name: /^Add / }).filter((b) => (b as HTMLInputElement).checked)).toHaveLength(3));
  });

  it("adds only the update, or only chosen extras, when the parts are picked in the drawer", async () => {
    const base = mock({ libraryGames: 40 });
    const select = vi.fn(base.librarySelect);
    const api: GamesApi = { ...base, librarySelect: select };
    const list = await api.libraryList({ query: "", filters: ["update_ready"], sort: "name", group: "none", cardId: "card-test" });
    const game = list.rows[0];
    expect(game).toBeDefined();
    render(
      <Providers api={api}>
        <AddGamesView openGames={() => undefined} preselected={[game.id]} />
      </Providers>,
    );
    await screen.findByText(t("add.pick.title"));
    // The list is windowed: find the game by searching for it.
    fireEvent.change(await screen.findByPlaceholderText(t("library.search")), { target: { value: game.label } });
    fireEvent.click(await screen.findByRole("button", { name: `${t("add.pick.parts")}: ${game.label}` }));
    const drawer = await screen.findByRole("dialog");
    const update = await within(drawer).findByRole("checkbox", { name: new RegExp(t("library.part.select", { name: t("drawer.update.release", { n: game.update?.release ?? 0 }) })) });
    expect((update as HTMLInputElement).checked).toBe(true);
    // Untick everything but the update: the choice becomes exactly those parts.
    for (const box of within(drawer).getAllByRole("checkbox")) if (box !== update && (box as HTMLInputElement).checked) fireEvent.click(box);
    fireEvent.click(within(drawer).getByRole("button", { name: t("add.pick.parts.done") }));
    await waitFor(() => {
      const last = select.mock.calls[select.mock.calls.length - 1];
      const item = (last?.[1] ?? [])[0];
      expect(item?.applicationId).toBe(game.id);
      // Exactly the update (when the game has more to add by default the choice lists only it; when the update is all it brings, that is the default).
      expect(item?.titleIds === undefined || (item.titleIds.length === 1 && /0800$/.test(item.titleIds[0]))).toBe(true);
    });
  });
});
