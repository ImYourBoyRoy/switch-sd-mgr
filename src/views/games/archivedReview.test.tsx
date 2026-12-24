// @vitest-environment jsdom
// ./src/views/games/archivedReview.test.tsx
/**
 * The archived games, listed and brought back (docs/UX.md "Archived games, listed and brought back"): a list with a library status per game (every case the mock holds),
 * the folder states ("not looked through", "no folders", "cannot be reached"), one question for all of them, per-row and bulk install again and remove, the drawer, and the
 * one-step-per-storage flow for games whose entries live in different storages. Only the mock engine runs here: no card is read or written.
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { countCalls } from "../../api/callCount";
import { createMockApi } from "../../api/mockApi";
import type { MockOptions } from "../../api/mockApi";
import { ToastProvider } from "../../components/kit";
import { GamesProvider } from "./GamesContext";
import { MyGamesView } from "./MyGamesView";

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

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

function renderGames(api: GamesApi) {
  const sent = { folders: 0, add: 0 };
  render(
    <Providers api={api}>
      <MyGamesView openAdd={() => void (sent.add += 1)} openFolders={() => void (sent.folders += 1)} />
    </Providers>,
  );
  return sent;
}

/** The Archived list, once every row has said what the folders hold. */
async function archivedList(): Promise<HTMLElement> {
  await screen.findByRole("list", { name: t("games.listLabel") });
  fireEvent.click(screen.getByRole("radio", { name: /^Archived\s*8$/ }));
  const list = await screen.findByRole("list", { name: t("games.listLabel") });
  await waitFor(() => expect(within(list).getAllByRole("listitem")).toHaveLength(8));
  await waitFor(() => expect(within(list).queryAllByText(t("archived.status.checking")).length).toBe(0));
  return list;
}

const row = (list: HTMLElement, name: string) => within(list).getByRole("button", { name: t("games.open", { name }) }).closest('[role="listitem"]') as HTMLElement;
const installButton = (r: HTMLElement) => within(r).getByRole("button", { name: /^Install .* again$/ });

describe("the Archived list: one row per game with what the folders hold", () => {
  it("says, for each case, what the console remembers and what the game folders hold", async () => {
    renderGames(mock());
    const list = await archivedList();

    // Everything is there: the game, its update and 2 add-ons, with a size and the folder named.
    const skyway = row(list, "Skyway Racers 2");
    expect(skyway.textContent).toContain(t("archived.remembers", { what: "the game, an update (Release 3) and 2 add-ons" }));
    expect(skyway.textContent).toContain("In your game folders: the game, its update and 2 add-ons");
    expect(skyway.textContent).toContain(t("archived.status.in", { folders: "Games on my server" }));
    expect(skyway.textContent).toContain(t("archived.storage.card"));
    expect(installButton(skyway).hasAttribute("disabled")).toBe(false);

    // Only some add-ons.
    const garden = row(list, "Garden Friends Deluxe");
    expect(garden.textContent).toContain("the game, its update and 1 of 3 add-ons");
    expect(garden.textContent).toContain(t("archived.status.lacking", { what: "2 add-ons" }));
    expect(installButton(garden).hasAttribute("disabled")).toBe(false);

    // Only an older update.
    const cafe = row(list, "Cafe Cuddles Party");
    expect(cafe.textContent).toContain("an older update (Release 1)");

    // The entry lives in the console storage.
    expect(row(list, "Dino Dig Junior").textContent).toContain(t("archived.storage.console"));

    // Not in the folders at all: no way to install, and the plain sentence.
    const lantern = row(list, "Lantern Quest");
    expect(lantern.textContent).toContain(t("archived.status.missing"));
    expect(installButton(lantern).hasAttribute("disabled")).toBe(true);
    // A damaged file is never offered.
    const pirate = row(list, "Pirate Cove Races");
    expect(pirate.textContent).toContain(t("archived.status.damaged"));
    expect(installButton(pirate).hasAttribute("disabled")).toBe(true);
  });

  it("says a folder that cannot be reached cannot be reached, and does not call the game missing", async () => {
    renderGames(mock());
    const list = await archivedList();
    const unnamed = within(list).getAllByRole("listitem").filter((li) => li.textContent?.includes(t("archived.status.unreachable", { count: 1, folders: "USB drive" })));
    expect(unnamed).toHaveLength(1);
    expect(unnamed[0].textContent).toContain(t("archived.status.unreachable.note"));
    expect(installButton(unnamed[0]).hasAttribute("disabled")).toBe(true);
    // A game nowhere in the folders, while one folder is down, says that it may be there.
    expect(row(list, "Lantern Quest").textContent).toContain(t("archived.status.missing.offline", { count: 1, folders: "USB drive" }));
  });

  it("with every folder reachable, a missing game is plainly not in the folders (no 'may be there')", async () => {
    renderGames(mock({ libraryOffline: [] }));
    const list = await archivedList();
    expect(row(list, "Lantern Quest").textContent).toContain(t("archived.status.missing"));
    expect(row(list, "Lantern Quest").textContent).not.toContain("could not be reached");
  });

  it("offers to look through the folders when they have not been looked through yet, then fills the list in", async () => {
    renderGames(mock({ libraryScanned: false }));
    await screen.findByRole("list", { name: t("games.listLabel") });
    fireEvent.click(screen.getByRole("radio", { name: /^Archived\s*8$/ }));
    const list = await screen.findByRole("list", { name: t("games.listLabel") });
    await waitFor(() => expect(within(list).getAllByText(t("archived.status.not_scanned")).length).toBe(8));
    expect(within(list).queryAllByRole("button", { name: /^Install .* again$/ }).every((b) => b.hasAttribute("disabled"))).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: t("archived.action.look") }));
    await waitFor(() => expect(within(screen.getByRole("list", { name: t("games.listLabel") })).queryAllByText(t("archived.status.not_scanned")).length).toBe(0), { timeout: 5000 });
    expect(within(screen.getByRole("list", { name: t("games.listLabel") })).getAllByText(/In your game folders:/).length).toBeGreaterThan(0);
  });

  it("with no game folder at all, says so and sends the person to choose one", async () => {
    const sent = renderGames(mock({ libraryEmpty: true }));
    await screen.findByRole("list", { name: t("games.listLabel") });
    fireEvent.click(screen.getByRole("radio", { name: /^Archived\s*8$/ }));
    const list = await screen.findByRole("list", { name: t("games.listLabel") });
    await waitFor(() => expect(within(list).getAllByText(t("archived.status.no_folders")).length).toBe(8));
    fireEvent.click(screen.getByRole("button", { name: t("reinstall.blocked.action.choose") }));
    expect(sent.folders).toBeGreaterThanOrEqual(1);
  });
});

describe("one question for all of them", () => {
  it("asks the library once and the folders once, never per game, and plans nothing before an install starts", async () => {
    const counter = countCalls(mock());
    renderGames(counter.api);
    await archivedList();
    expect(counter.calls.libraryList).toBe(1);
    expect(counter.calls.libraryFolders).toBe(1);
    expect(counter.calls.librarySelect ?? 0).toBe(0);
    expect(counter.calls.planAdd ?? 0).toBe(0);
  });
});

describe("installing again, one game or several", () => {
  it("a row's Install again goes through the same review as the panel, then the game is back", async () => {
    const api = mock();
    renderGames(api);
    const list = await archivedList();
    fireEvent.click(installButton(row(list, "Skyway Racers 2")));
    const flow = await screen.findByRole("dialog", { name: t("drawer.archived.install") });
    await waitFor(() => expect(within(flow).getAllByRole("button").length).toBeGreaterThan(0));
    fireEvent.click(await within(flow).findByRole("button", { name: /^Install/ }));
    await waitFor(async () => expect((await api.listGames("card-test")).find((g) => g.name === "Skyway Racers 2")?.archived).toBeFalsy(), { timeout: 5000 });
  });

  it("ticking games shows how many can be installed and how many stay; remove entries lists every name", async () => {
    renderGames(mock());
    const list = await archivedList();
    fireEvent.click(within(row(list, "Skyway Racers 2")).getByRole("checkbox"));
    fireEvent.click(within(row(list, "Lantern Quest")).getByRole("checkbox"));
    const bar = screen.getByRole("group", { name: t("archived.bar.label") });
    expect(within(bar).getByRole("button", { name: t("archived.bar.install", { count: 1 }) })).toBeTruthy();
    expect(within(bar).getByRole("button", { name: t("archived.bar.remove", { count: 2 }) })).toBeTruthy();
    expect(bar.parentElement?.textContent).toContain(t("archived.bar.skip", { count: 1 }));
    fireEvent.click(within(bar).getByRole("button", { name: t("archived.bar.remove", { count: 2 }) }));
    const flow = await screen.findByRole("dialog", { name: t("remove.archived.many", { count: 2 }) });
    expect(flow.textContent).toContain("Skyway Racers 2");
    expect(flow.textContent).toContain("Lantern Quest");
  });

  it("installs several at once in ONE plan per storage: the memory card first, then the console storage, one review each", async () => {
    const api = mock();
    renderGames(api);
    const list = await archivedList();
    for (const name of ["Skyway Racers 2", "Garden Friends Deluxe", "Dino Dig Junior"]) fireEvent.click(within(row(list, name)).getByRole("checkbox"));
    fireEvent.click(screen.getByRole("button", { name: t("archived.bar.install", { count: 3 }) }));
    const flow = await screen.findByRole("dialog", { name: t("archived.many.title", { count: 3 }) });
    // Two steps, said before anything runs; the first is the memory card with its two games, listed with their parts.
    await within(flow).findByText(t("archived.many.steps"));
    await within(flow).findByText(t("archived.many.step", { n: 1, total: 2, where: t("archived.where.card") }));
    expect(flow.textContent).toContain("Skyway Racers 2");
    expect(flow.textContent).toContain("Garden Friends Deluxe");
    expect(flow.textContent).not.toContain("Dino Dig Junior");
    fireEvent.click(await within(flow).findByRole("button", { name: t("archived.many.confirm", { count: 2 }) }));
    const next = await within(flow).findByRole("button", { name: t("archived.many.next", { where: t("archived.where.console") }) }, { timeout: 5000 });
    let games = await api.listGames("card-test");
    expect(games.find((g) => g.name === "Skyway Racers 2")?.archived).toBeFalsy();
    expect(games.find((g) => g.name === "Garden Friends Deluxe")?.archived).toBeFalsy();
    expect(games.find((g) => g.name === "Dino Dig Junior")?.archived).toBe(true);
    fireEvent.click(next);
    await within(flow).findByText(t("archived.many.step", { n: 2, total: 2, where: t("archived.where.console") }));
    expect(flow.textContent).toContain("Dino Dig Junior");
    fireEvent.click(await within(flow).findByRole("button", { name: t("archived.many.confirm", { count: 1 }) }));
    await waitFor(async () => {
      games = await api.listGames("card-test");
      expect(games.find((g) => g.name === "Dino Dig Junior")?.archived).toBeFalsy();
    }, { timeout: 5000 });
  }, 20_000);

  it("a game the folders do not hold stays as it is, and a choice of only such games is a calm explanation, not a plan", async () => {
    const api = mock();
    renderGames(api);
    const list = await archivedList();
    fireEvent.click(within(row(list, "Lantern Quest")).getByRole("checkbox"));
    fireEvent.click(within(row(list, "Pirate Cove Races")).getByRole("checkbox"));
    const install = screen.getByRole("button", { name: t("archived.bar.install.none") });
    expect(install.hasAttribute("disabled")).toBe(true);
    expect((await api.listGames("card-test")).filter((g) => g.archived)).toHaveLength(8);
  });
});

describe("the panel of an archived game", () => {
  it("shows what the console remembers and what the folders hold, with the same two actions", async () => {
    renderGames(mock());
    const list = await archivedList();
    fireEvent.click(within(list).getByRole("button", { name: t("games.open", { name: "Garden Friends Deluxe" }) }));
    const drawer = await screen.findByRole("dialog", { name: "Garden Friends Deluxe" });
    await waitFor(() => expect(drawer.textContent).toContain("the game, its update and 1 of 3 add-ons"));
    expect(drawer.textContent).toContain(t("archived.drawer.remembers"));
    expect(drawer.textContent).toContain(t("archived.drawer.folders"));
    expect(within(drawer).getByRole("button", { name: t("drawer.archived.install") })).toBeTruthy();
    expect(within(drawer).getByRole("button", { name: t("drawer.archived.remove") })).toBeTruthy();
  });

  it("a look-only card gets the list and the statuses but no checkbox and no action", async () => {
    window.localStorage.setItem("ssm.selectedCard", "card-main");
    renderGames(mock({ extraCards: true }));
    await screen.findByRole("list", { name: t("games.listLabel") });
    fireEvent.click(await screen.findByRole("radio", { name: /^Archived\s*3$/ }));
    const list = await screen.findByRole("list", { name: t("games.listLabel") });
    await waitFor(() => expect(within(list).getAllByRole("listitem")).toHaveLength(3));
    expect(within(list).queryAllByRole("checkbox")).toHaveLength(0);
    expect(within(list).queryAllByRole("button", { name: /^Install .* again$/ })).toHaveLength(0);
    expect(within(list).queryAllByRole("button", { name: /^Remove the entry/ })).toHaveLength(0);
  });
});
