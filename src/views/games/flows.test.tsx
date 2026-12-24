// @vitest-environment jsdom
// ./src/views/games/flows.test.tsx
/** End-to-end flows against the mock engine: the screens a person actually uses. */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider, UiErrorException } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { formatBytes } from "../../api/format";
import { createMockApi } from "../../api/mockApi";
import type { MockOptions } from "../../api/mockApi";
import { ToastProvider } from "../../components/kit";
import { GamesProvider } from "./GamesContext";
import { CardSwitcher } from "./CardSwitcher";
import { MyGamesView } from "./MyGamesView";
import { AddGamesView } from "./AddGamesView";
import { UpdateGamesView } from "./UpdateGamesView";
import { MakeRoomView } from "./MakeRoomView";
import { CardHealthView } from "./CardHealthView";
import { QueueView } from "./QueueView";

function Providers({ api, children }: { api: GamesApi; children: ReactNode }) {
  return (
    <GamesApiProvider api={api}>
      <ToastProvider>
        <GamesProvider>{children}</GamesProvider>
      </ToastProvider>
    </GamesApiProvider>
  );
}

/** The remove buttons name their object ("Remove 2 games…", then "Remove 2 games"): never a bare "Delete". */
const REMOVE_REVIEW = /^Remove (\d+ games|1 game)…$/;
const REMOVE_CONFIRM = /^Remove (\d+ games|1 game)$/;
const mock = (options: MockOptions = {}) => createMockApi({ delayMs: 0, ...options });

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

describe("card switcher", () => {
  it("is one compact selector: picks a writable card first, lists every card and says the main card is look-only", async () => {
    render(
      <Providers api={mock()}>
        <CardSwitcher />
      </Providers>,
    );
    const select = (await screen.findByRole("combobox", { name: t("card.switcher.label") })) as HTMLSelectElement;
    const options = within(select).getAllByRole("option");
    expect(options).toHaveLength(3);
    expect(options.find((o) => (o as HTMLOptionElement).selected)?.textContent).toContain("SWITCHTEST");
    expect(options.find((o) => o.textContent?.includes("SWITCH SD"))?.textContent).toContain(t("card.switcher.lookOnly"));
    // One quiet line about the chosen card: space and health in words.
    expect(screen.getByText(t(`card.health.ok`))).toBeTruthy();
    fireEvent.change(select, { target: { value: "card-main" } });
    expect(await screen.findByText(t("card.switcher.lookOnly"))).toBeTruthy();
  });
});

describe("a card with no emuMMC partition (file-based emuMMC)", () => {
  const refuse = () => Promise.reject(new UiErrorException({ kind: "no_emummc", detail: 'The card labelled "SWITCH2" has no emuMMC partition' }));
  const sayings = [t("error.no_emummc.what"), t("error.no_emummc.safe"), t("error.no_emummc.next")];

  it("My Games says so in three parts, not that the card was unplugged, and offers no pointless retry", async () => {
    const api = mock();
    api.listGames = refuse;
    render(
      <Providers api={api}>
        <MyGamesView openAdd={() => undefined} />
      </Providers>,
    );
    for (const text of sayings) expect(await screen.findByText(text)).toBeTruthy();
    expect(screen.queryByText(t("error.card_removed.what"))).toBeNull();
    expect(screen.queryByRole("button", { name: t("common.tryAgain") })).toBeNull();
  });

  it("Update my games says the same", async () => {
    const api = mock();
    api.planUpdates = refuse;
    render(
      <Providers api={api}>
        <UpdateGamesView />
      </Providers>,
    );
    for (const text of sayings) expect(await screen.findByText(text)).toBeTruthy();
    expect(screen.queryByText(t("error.card_removed.what"))).toBeNull();
  });
});

describe("My Games", () => {
  it("lists games, searches, filters and opens the detail panel", async () => {
    render(
      <Providers api={mock()}>
        <MyGamesView openAdd={() => undefined} />
      </Providers>,
    );
    const list = await screen.findByRole("list", { name: t("games.listLabel") });
    expect(within(list).getAllByRole("listitem").length).toBeGreaterThan(3);
    fireEvent.change(screen.getByRole("searchbox"), { target: { value: "Pocket Quest" } });
    await waitFor(() => expect(within(screen.getByRole("list", { name: t("games.listLabel") })).getAllByRole("listitem")).toHaveLength(1));
    fireEvent.click(screen.getByRole("button", { name: t("games.open", { name: "Pocket Quest Heroes" }) }));
    const drawer = await screen.findByRole("dialog", { name: "Pocket Quest Heroes" });
    expect(drawer.textContent).toContain(t("parts.title"));
    expect(within(drawer).getByRole("button", { name: t("drawer.action.removeAll") })).toBeTruthy();
    fireEvent.keyDown(drawer, { key: "Escape" });
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "Pocket Quest Heroes" })).toBeNull());
  });

  async function openGame(name: string) {
    render(
      <Providers api={mock()}>
        <MyGamesView openAdd={() => undefined} />
      </Providers>,
    );
    await screen.findByRole("list", { name: t("games.listLabel") });
    fireEvent.change(screen.getByRole("searchbox"), { target: { value: name } });
    await waitFor(() => expect(within(screen.getByRole("list", { name: t("games.listLabel") })).getAllByRole("listitem")).toHaveLength(1));
    fireEvent.click(screen.getByRole("button", { name: t("games.open", { name }) }));
    return screen.findByRole("dialog", { name });
  }

  it("shows every extra on its own row: its number, its name when known (and where from), the end of its id, its state, never 'Extra pack'", async () => {
    const drawer = await openGame("Kart Kingdom Deluxe");
    expect(within(drawer).getByRole("heading", { name: /^6 extras, / })).toBeTruthy();
    // The game and its update are rows too, with their ids.
    expect(within(drawer).getByText(t("drawer.game"))).toBeTruthy();
    expect(within(drawer).getByText(t("drawer.update", { version: "3" }))).toBeTruthy();
    const rows = within(within(drawer).getByRole("heading", { name: /^6 extras, / }).closest("section") as HTMLElement).getAllByRole("listitem");
    expect(rows).toHaveLength(6);
    expect(rows[0].textContent).toContain("Mountain Tracks Pack");
    expect(rows[0].textContent).toContain(t("extras.source.online"));
    expect(rows[3].textContent).toContain("Golden Kart");
    expect(rows[3].textContent).toContain(t("extras.source.library"));
    // A stand-in with its number and the end of its id; an archived extra says so.
    expect(rows[2].textContent).toContain("Extra 3 (…5003)");
    expect(rows[4].textContent).toContain(t("parts.state.archived"));
    expect(drawer.textContent).not.toMatch(/extra pack|unnamed/i);
    // The id can be copied (the whole id), and the old one-line "Remove extra content" is gone.
    expect(within(rows[2]).getByRole("button", { name: t("parts.id.copy", { id: "0100aa00bbcc5003" }) })).toBeTruthy();
    expect(within(drawer).queryByRole("button", { name: /remove extra content/i })).toBeNull();
    expect(within(drawer).getByRole("button", { name: t("drawer.action.removeAll") })).toBeTruthy();
    expect(within(drawer).getByRole("button", { name: t("drawer.action.moveToConsole") })).toBeTruthy();
  });

  it("removes chosen extras: a plan that names how many, then the review, nothing without it", async () => {
    const drawer = await openGame("Kart Kingdom Deluxe");
    const remove = within(drawer).getByRole("button", { name: t("extras.removeSelected", { count: 0 }) }) as HTMLButtonElement;
    expect(remove.disabled).toBe(true);
    fireEvent.click(within(drawer).getByRole("checkbox", { name: t("extras.select", { name: "Beach Cup" }) }));
    fireEvent.click(within(drawer).getByRole("checkbox", { name: t("extras.select", { name: "Extra 3 (…5003)" }) }));
    fireEvent.click(within(drawer).getByRole("button", { name: t("extras.removeSelected", { count: 2 }) }));
    const flow = await screen.findByRole("dialog", { name: t("remove.flow.one") });
    await within(flow).findByText(/This removes 2 extras of Kart Kingdom Deluxe and frees/);
    // The review names each extra, so two extras of one game are two different lines.
    expect(within(flow).getByText(t("extras.line", { number: 2, name: "Beach Cup" }))).toBeTruthy();
    expect(within(flow).getByText("Extra 3 (…5003)")).toBeTruthy();
  });

  it("copes with 99 extras: a count, search, a state filter, paging, select-all of what is shown and Remove all extras", async () => {
    const drawer = await openGame("Legend of the Long Road");
    const section = within(drawer).getByRole("heading", { name: /^99 extras, / }).closest("section") as HTMLElement;
    // Paged: the first page only, with a button for more.
    expect(within(section).getAllByRole("listitem")).toHaveLength(30);
    fireEvent.click(within(section).getByRole("button", { name: t("extras.more", { count: 30, left: 69 }) }));
    expect(within(section).getAllByRole("listitem")).toHaveLength(60);
    // Search by number or name.
    fireEvent.change(within(section).getByRole("searchbox"), { target: { value: "extra 77" } });
    await waitFor(() => expect(within(section).getAllByRole("listitem")).toHaveLength(1));
    expect(within(section).getAllByRole("listitem")[0].textContent).toContain("Story Chapter 39");
    fireEvent.change(within(section).getByRole("searchbox"), { target: { value: "" } });
    // Only the archived ones, select all of them, and see the count.
    fireEvent.click(within(section).getByRole("button", { name: t("extras.filter.archived", { count: 3 }) }));
    await waitFor(() => expect(within(section).getAllByRole("listitem")).toHaveLength(3));
    fireEvent.click(within(section).getByRole("checkbox", { name: t("extras.selectAll", { count: 3 }) }));
    expect(within(section).getByText(t("select.count", { count: 3 }))).toBeTruthy();
    // Remove all extras: the review lists the first lines and offers the rest.
    fireEvent.click(within(section).getByRole("button", { name: t("extras.removeAll", { count: 96 }) }));
    const flow = await screen.findByRole("dialog", { name: t("remove.flow.one") });
    await within(flow).findByText(/This removes 96 extras of Legend of the Long Road/);
    expect(within(flow).getByRole("button", { name: t("plan.items.more", { count: 84 }) })).toBeTruthy();
  });

  it("shows a friendly empty result and clears filters", async () => {
    render(
      <Providers api={mock()}>
        <MyGamesView openAdd={() => undefined} />
      </Providers>,
    );
    await screen.findByRole("list", { name: t("games.listLabel") });
    fireEvent.change(screen.getByRole("searchbox"), { target: { value: "zzzzzz" } });
    expect(await screen.findByText(t("games.noMatch.title"))).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("games.noMatch.action") }));
    expect(await screen.findByRole("list", { name: t("games.listLabel") })).toBeTruthy();
  });

  it("remembers favourites between visits", async () => {
    const first = render(
      <Providers api={mock()}>
        <MyGamesView openAdd={() => undefined} />
      </Providers>,
    );
    await screen.findByRole("list", { name: t("games.listLabel") });
    fireEvent.click(screen.getAllByRole("button", { name: /^Add .* to favourites$/ })[0]);
    expect(window.localStorage.getItem("ssm.favourites")).toContain("0100");
    first.unmount();
    render(
      <Providers api={mock()}>
        <MyGamesView openAdd={() => undefined} />
      </Providers>,
    );
    await screen.findByRole("list", { name: t("games.listLabel") });
    expect(screen.getAllByRole("button", { name: /^Remove .* from favourites$/ }).length).toBe(1);
  });

  it("removes a game after the plan and a confirmation that names it; the confirm button is a danger button, the safe one has focus; no Undo", async () => {
    const api = mock();
    render(
      <Providers api={api}>
        <MyGamesView openAdd={() => undefined} />
      </Providers>,
    );
    await screen.findByRole("list", { name: t("games.listLabel") });
    fireEvent.change(screen.getByRole("searchbox"), { target: { value: "Pocket Quest" } });
    await waitFor(() => expect(screen.getAllByRole("listitem")).toHaveLength(1));
    fireEvent.click(screen.getByRole("button", { name: t("games.open", { name: "Pocket Quest Heroes" }) }));
    const drawer = await screen.findByRole("dialog", { name: "Pocket Quest Heroes" });
    fireEvent.click(within(drawer).getByRole("button", { name: t("drawer.action.removeAll") }));
    const flow = await screen.findByRole("dialog", { name: t("remove.flow.one") });
    // The plan is explained in a sentence before anything happens.
    await within(flow).findByText(/removes Pocket Quest Heroes and frees/);
    expect(within(flow).queryByText(t("undo.bar.action"))).toBeNull();
    const review = within(flow).getByRole("button", { name: REMOVE_REVIEW });
    expect(review.className).toContain("btn-danger");
    fireEvent.click(review);
    const confirm = await screen.findByRole("alertdialog");
    expect(confirm.textContent).toContain("You are about to delete Pocket Quest Heroes.");
    const danger = within(confirm).getByRole("button", { name: REMOVE_CONFIRM }) as HTMLButtonElement;
    expect(danger.className).toContain("btn-danger");
    expect(danger.className).not.toContain("btn-primary");
    expect(document.activeElement).toBe(within(confirm).getByRole("button", { name: t("remove.keep") }));
    fireEvent.click(danger);
    expect(await within(await screen.findByRole("dialog", { name: t("remove.flow.one") })).findByText(/Removed Pocket Quest Heroes\./, undefined, { timeout: 3000 })).toBeTruthy();
    expect(screen.queryByRole("button", { name: t("undo.bar.action") })).toBeNull();
    expect((await api.listGames("card-test")).some((g) => g.name === "Pocket Quest Heroes")).toBe(false);
  });

  it("keeps the game when the person says Keep it", async () => {
    const api = mock();
    render(
      <Providers api={api}>
        <MyGamesView openAdd={() => undefined} />
      </Providers>,
    );
    await screen.findByRole("list", { name: t("games.listLabel") });
    fireEvent.click(screen.getByRole("button", { name: t("games.open", { name: "Garden Friends" }) }));
    fireEvent.click(within(await screen.findByRole("dialog", { name: "Garden Friends" })).getByRole("button", { name: t("drawer.action.removeAll") }));
    const flow = await screen.findByRole("dialog", { name: t("remove.flow.one") });
    await within(flow).findByText(/removes Garden Friends/);
    fireEvent.click(within(flow).getByRole("button", { name: REMOVE_REVIEW }));
    fireEvent.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: t("remove.keep") }));
    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    expect((await api.listGames("card-test")).some((g) => g.name === "Garden Friends")).toBe(true);
  });

  it("selects several games (checkboxes, Select all, a count) and removes them in one go, naming every one", async () => {
    const api = mock();
    render(
      <Providers api={api}>
        <MyGamesView openAdd={() => undefined} />
      </Providers>,
    );
    await screen.findByRole("list", { name: t("games.listLabel") });
    fireEvent.click(screen.getByRole("button", { name: t("select.toggle") }));
    fireEvent.click(screen.getByRole("checkbox", { name: t("select.one", { name: "Garden Friends" }) }));
    fireEvent.click(screen.getByRole("checkbox", { name: t("select.one", { name: "Magic Library" }) }));
    expect(screen.getByText(t("select.count", { count: 2 }))).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("select.remove") }));
    const flow = await screen.findByRole("dialog", { name: t("remove.flow.many", { count: 2 }) });
    await within(flow).findByText(/removes 2 games|removes Garden Friends and Magic Library|removes Magic Library and Garden Friends/);
    fireEvent.click(within(flow).getByRole("button", { name: REMOVE_REVIEW }));
    const confirm = await screen.findByRole("alertdialog");
    expect(confirm.textContent).toMatch(/You are about to delete (Garden Friends, Magic Library|Magic Library, Garden Friends)\./);
    expect(within(confirm).getAllByRole("listitem")).toHaveLength(2);
    fireEvent.click(within(confirm).getByRole("button", { name: REMOVE_CONFIRM }));
    await within(await screen.findByRole("dialog", { name: t("remove.flow.many", { count: 2 }) })).findByText(/Removed .*Garden Friends/, undefined, { timeout: 3000 });
    const left = (await api.listGames("card-test")).map((g) => g.name);
    expect(left).not.toContain("Garden Friends");
    expect(left).not.toContain("Magic Library");
  });

  it("selects everything shown with Select all", async () => {
    render(
      <Providers api={mock()}>
        <MyGamesView openAdd={() => undefined} />
      </Providers>,
    );
    await screen.findByRole("list", { name: t("games.listLabel") });
    fireEvent.click(screen.getByRole("button", { name: t("select.toggle") }));
    fireEvent.click(screen.getByRole("checkbox", { name: t("select.all") }));
    const shown = screen.getAllByRole("listitem").length;
    expect(screen.getByText(t("select.count", { count: 15 }))).toBeTruthy();
    expect(shown).toBeGreaterThan(0);
  });

  it("saves a copy first when asked: needs a folder, shows the folder's space check and blocks when it does not fit", async () => {
    const api = mock({ exportFreeBytes: 1000 });
    render(
      <Providers api={api}>
        <MyGamesView openAdd={() => undefined} />
      </Providers>,
    );
    await screen.findByRole("list", { name: t("games.listLabel") });
    fireEvent.click(screen.getByRole("button", { name: t("games.open", { name: "Garden Friends" }) }));
    fireEvent.click(within(await screen.findByRole("dialog", { name: "Garden Friends" })).getByRole("button", { name: t("drawer.action.removeAll") }));
    const flow = await screen.findByRole("dialog", { name: t("remove.flow.one") });
    await within(flow).findByText(/removes Garden Friends/);
    fireEvent.click(within(flow).getByRole("checkbox", { name: t("remove.export.label") }));
    // No folder yet: the button stays disabled (the plan is made again for the new option first).
    expect(((await within(flow).findByRole("button", { name: REMOVE_REVIEW })) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(within(flow).getByRole("button", { name: t("remove.export.choose") }));
    await within(flow).findByText(/The folder needs .* more room for the copies/);
    expect(((await within(flow).findByRole("button", { name: REMOVE_REVIEW })) as HTMLButtonElement).disabled).toBe(true);
  });

  it("saves a copy first and says where the copies are", async () => {
    const api = mock();
    render(
      <Providers api={api}>
        <MyGamesView openAdd={() => undefined} />
      </Providers>,
    );
    await screen.findByRole("list", { name: t("games.listLabel") });
    fireEvent.click(screen.getByRole("button", { name: t("games.open", { name: "Garden Friends" }) }));
    fireEvent.click(within(await screen.findByRole("dialog", { name: "Garden Friends" })).getByRole("button", { name: t("drawer.action.removeAll") }));
    const flow = await screen.findByRole("dialog", { name: t("remove.flow.one") });
    await within(flow).findByText(/removes Garden Friends/);
    fireEvent.click(within(flow).getByRole("checkbox", { name: t("remove.export.label") }));
    fireEvent.click(within(flow).getByRole("button", { name: t("remove.export.choose") }));
    await within(flow).findByText(/The copies fit/);
    fireEvent.click(within(flow).getByRole("button", { name: REMOVE_REVIEW }));
    const confirm = await screen.findByRole("alertdialog");
    expect(confirm.textContent).toContain("/mock/My new games folder");
    fireEvent.click(within(confirm).getByRole("button", { name: REMOVE_CONFIRM }));
    expect(await within(await screen.findByRole("dialog", { name: t("remove.flow.one") })).findByText(t("remove.done.copies"), undefined, { timeout: 3000 })).toBeTruthy();
    expect(screen.getByText("/mock/My new games folder/Garden Friends")).toBeTruthy();
  });
});

describe("My Games: archived games", () => {
  const renderGames = (api: GamesApi, openFolders = () => undefined, openAdd = () => undefined) =>
    render(
      <Providers api={api}>
        <MyGamesView openAdd={openAdd} openFolders={openFolders} />
      </Providers>,
    );

  it("says how many games are on the card and how many are archived, keeps the archived games out of the library and behind one chip, collapsed by default", async () => {
    renderGames(mock());
    const list = await screen.findByRole("list", { name: t("games.listLabel") });
    expect(screen.getByText(new RegExp(t("games.summary.archived", { count: 8 }) + "$"))).toBeTruthy();
    expect(screen.queryByText(/51 games/)).toBeNull();
    // The library is the focus: not one archived game, not one "needs attention" mark for them.
    expect(within(list).queryByText("Lantern Quest")).toBeNull();
    expect(screen.getByText(t("games.count", { count: 15 }))).toBeTruthy();
    fireEvent.click(screen.getByRole("radio", { name: /^Archived\s*8$/ }));
    const archived = await screen.findByRole("list", { name: t("games.listLabel") });
    await waitFor(() => expect(within(archived).getAllByRole("listitem")).toHaveLength(8));
    expect(within(archived).getByText("Lantern Quest")).toBeTruthy();
    // A plain stand-in from the id, never "Unnamed game", and the calm badge, not "Needs attention".
    expect(within(archived).getAllByText(/^Game 0100…[0-9A-F]{4}$/).length).toBe(2);
    expect(within(archived).queryByText(t("games.unnamed"))).toBeNull();
    // The list is all archived, so rows say what the console remembers and what the folders hold instead of repeating a badge.
    expect(within(archived).getAllByText(/^The console remembers /).length).toBe(8);
    expect(within(archived).queryByText(t("games.badge.archived"))).toBeNull();
    expect(within(archived).queryByText(t("games.badge.problem"))).toBeNull();
    expect(screen.getByText(t("games.archived.intro"))).toBeTruthy();
    // And back to the library with the same chip.
    fireEvent.click(screen.getByRole("radio", { name: /^All\s*15$/ }));
    await waitFor(() => expect(screen.queryByText("Lantern Quest")).toBeNull());
  });

  it("explains an archived game in the panel and offers Install again (in place, never the Add games wizard) and Remove the leftover entry, nothing else", async () => {
    let addOpened = 0;
    let foldersOpened = 0;
    renderGames(
      mock(),
      () => {
        foldersOpened += 1;
      },
      () => {
        addOpened += 1;
      },
    );
    await screen.findByRole("list", { name: t("games.listLabel") });
    fireEvent.click(screen.getByRole("radio", { name: /^Archived\s*8$/ }));
    fireEvent.click(await screen.findByRole("button", { name: t("games.open", { name: "Lantern Quest" }) }));
    const drawer = await screen.findByRole("dialog", { name: "Lantern Quest" });
    expect(drawer.textContent).toContain(t("drawer.archived.what"));
    expect(within(drawer).queryByRole("button", { name: t("drawer.action.moveToCard") })).toBeNull();
    expect(within(drawer).queryByRole("button", { name: t("drawer.action.removeAll") })).toBeNull();
    fireEvent.click(within(drawer).getByRole("button", { name: t("drawer.archived.install") }));
    // No game folder has a file for it: three plain parts and one button to the folders. The Add games wizard is never opened.
    const flow = await screen.findByRole("dialog", { name: t("drawer.archived.install") });
    await within(flow).findByText(t("reinstall.blocked.not_in_folders.what", { part: "Lantern Quest" }));
    expect(addOpened).toBe(0);
    fireEvent.click(within(flow).getByRole("button", { name: t("reinstall.blocked.action.open") }));
    expect(foldersOpened).toBe(1);
    expect(addOpened).toBe(0);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("removes one leftover entry: the plan says what goes and what is kept, there is no copy option, then it is gone from the list", async () => {
    const api = mock();
    renderGames(api);
    await screen.findByRole("list", { name: t("games.listLabel") });
    fireEvent.click(screen.getByRole("radio", { name: /^Archived\s*8$/ }));
    fireEvent.click(await screen.findByRole("button", { name: t("games.open", { name: "Lantern Quest" }) }));
    const drawer = await screen.findByRole("dialog", { name: "Lantern Quest" });
    fireEvent.click(within(drawer).getByRole("button", { name: t("drawer.archived.remove") }));
    const flow = await screen.findByRole("dialog", { name: t("remove.archived.one") });
    await within(flow).findByText(t("plan.summary.removeArchived", { games: "Lantern Quest" }));
    expect(within(flow).getByText(t("plan.safe.removeArchived"))).toBeTruthy();
    expect(within(flow).queryByText(t("remove.export.title"))).toBeNull();
    fireEvent.click(within(flow).getByRole("button", { name: t("remove.archived.review") }));
    const confirm = await screen.findByRole("alertdialog");
    expect(confirm.textContent).toContain(t("remove.archived.confirm.body", { count: 1 }));
    expect(within(confirm).getByRole("button", { name: t("remove.archived.delete") }).className).toContain("btn-danger");
    expect(document.activeElement).toBe(within(confirm).getByRole("button", { name: t("remove.archived.keep") }));
    fireEvent.click(within(confirm).getByRole("button", { name: t("remove.archived.delete") }));
    expect(await within(await screen.findByRole("dialog", { name: t("remove.archived.one") })).findByText(t("remove.archived.done", { count: 1 }), undefined, { timeout: 3000 })).toBeTruthy();
    const left = (await api.listGames("card-test")).filter((g) => g.archived).map((g) => g.name);
    expect(left).not.toContain("Lantern Quest");
    expect(left).toHaveLength(7);
  });

  it("has no clean-up-everything button any more: the list is reviewed and cleared game by game, or with a chosen few", async () => {
    renderGames(mock());
    await screen.findByRole("list", { name: t("games.listLabel") });
    fireEvent.click(screen.getByRole("radio", { name: /^Archived\s*8$/ }));
    await waitFor(() => expect(within(screen.getByRole("list", { name: t("games.listLabel") })).getAllByRole("listitem")).toHaveLength(8));
    expect(screen.queryByRole("button", { name: /Clean up archived games/ })).toBeNull();
    // Choosing every entry and removing them is still one reviewed step (the review lists every name).
    fireEvent.click(screen.getByRole("checkbox", { name: t("select.all") }));
    fireEvent.click(screen.getByRole("button", { name: t("archived.bar.remove", { count: 8 }) }));
    const flow = await screen.findByRole("dialog", { name: t("remove.archived.many", { count: 8 }) });
    await within(flow).findByText(t("plan.summary.removeArchived", { games: t("plan.games", { count: 8 }) }));
    fireEvent.click(within(flow).getByRole("button", { name: t("remove.archived.review") }));
    const confirm = await screen.findByRole("alertdialog");
    expect(confirm.textContent).toContain(t("remove.archived.confirm.body", { count: 8 }));
    expect(within(confirm).getAllByRole("listitem")).toHaveLength(8);
    fireEvent.click(within(confirm).getByRole("button", { name: t("remove.archived.delete") }));
    await within(await screen.findByRole("dialog", { name: t("remove.archived.many", { count: 8 }) })).findByText(t("remove.archived.done", { count: 8 }), undefined, { timeout: 3000 });
  });

  it("shows a game whose only update is archived as fine, with a calm note and two actions; removing the leftover entry is held back, not run", async () => {
    const api = mock();
    renderGames(api);
    await screen.findByRole("list", { name: t("games.listLabel") });
    fireEvent.change(screen.getByRole("searchbox"), { target: { value: "Starfall" } });
    // In the list: a calm mark, never "Needs attention".
    const row = screen.getByRole("button", { name: t("games.open", { name: "Starfall Drifter" }) }).closest('[role="listitem"]') as HTMLElement;
    expect(within(row).getByText(t("games.badge.archivedUpdate"))).toBeTruthy();
    expect(within(row).queryByText(t("games.badge.problem"))).toBeNull();
    fireEvent.click(within(row).getByRole("button", { name: t("games.open", { name: "Starfall Drifter" }) }));
    const drawer = await screen.findByRole("dialog", { name: "Starfall Drifter" });
    expect(drawer.textContent).toContain(t("drawer.archivedPart.update", { version: "77" }));
    // The archived update is not offered as something to move or remove with the game's own buttons.
    expect(within(drawer).queryByRole("button", { name: t("drawer.action.removeUpdate") })).toBeNull();
    // The notes say what Install again and Remove will do, and that Remove may be held back.
    expect(drawer.textContent).toContain(t("drawer.archivedPart.install.note"));
    expect(drawer.textContent).toContain(t("drawer.archivedPart.note"));
    fireEvent.click(within(drawer).getByRole("button", { name: t("drawer.archivedPart.remove.update") }));
    const flow = await screen.findByRole("dialog", { name: t("remove.archived.one") });
    await within(flow).findByText(t("plan.refusal.unproven", { game: "Starfall Drifter" }));
    expect((within(flow).getByRole("button", { name: t("remove.archived.review") }) as HTMLButtonElement).disabled).toBe(true);
    expect((await api.listGames("card-test")).find((g) => g.name === "Starfall Drifter")?.parts).toHaveLength(2);
  });
});

describe("Move a game", () => {
  async function openMove(api: GamesApi) {
    render(
      <Providers api={api}>
        <MyGamesView openAdd={() => undefined} />
      </Providers>,
    );
    await screen.findByRole("list", { name: t("games.listLabel") });
    fireEvent.change(screen.getByRole("searchbox"), { target: { value: "Pocket Quest" } });
    await waitFor(() => expect(screen.getAllByRole("listitem")).toHaveLength(1));
    fireEvent.click(screen.getByRole("button", { name: t("games.open", { name: "Pocket Quest Heroes" }) }));
    return screen.findByRole("dialog", { name: "Pocket Quest Heroes" });
  }
  const moveButton = (drawer: HTMLElement) => within(drawer).getByRole("button", { name: /^Move to / });

  it("shows the plan, the four steps and the permission note, runs it and offers Move back (not Undo)", async () => {
    const api = mock({ helperInstalled: false });
    const drawer = await openMove(api);
    const label = moveButton(drawer).textContent ?? "";
    const to = label === t("drawer.action.moveToCard") ? "card" : "console";
    fireEvent.click(moveButton(drawer));
    const flow = await screen.findByRole("dialog", { name: label });
    await within(flow).findByText(/This moves Pocket Quest Heroes/);
    expect(within(flow).getByRole("heading", { name: t("plan.steps.title") })).toBeTruthy();
    expect(within(flow).getByText(t("move.step.permission"))).toBeTruthy();
    expect(within(flow).getByText(t("plan.helper"))).toBeTruthy();
    fireEvent.click(within(flow).getByRole("button", { name: t("plan.confirm.move", { name: "Pocket Quest Heroes" }) }));
    const back = await within(await screen.findByRole("dialog", { name: label })).findByRole("button", { name: t("move.back") }, { timeout: 3000 });
    expect(screen.queryByRole("button", { name: t("undo.bar.action") })).toBeNull();
    const moved = (await api.listGames("card-test")).find((g) => g.name === "Pocket Quest Heroes");
    expect(moved?.storage).toBe(to);
    // Move back opens the same review with the other storage.
    fireEvent.click(back);
    const otherLabel = to === "card" ? t("drawer.action.moveToConsole") : t("drawer.action.moveToCard");
    const second = await screen.findByRole("dialog", { name: otherLabel });
    await within(second).findByText(/This moves Pocket Quest Heroes/);
    fireEvent.click(within(second).getByRole("button", { name: t("plan.confirm.move", { name: "Pocket Quest Heroes" }) }));
    await within(await screen.findByRole("dialog", { name: otherLabel })).findByRole("button", { name: t("move.back") }, { timeout: 3000 });
    expect((await api.listGames("card-test")).find((g) => g.name === "Pocket Quest Heroes")?.storage).not.toBe(to);
  });

  it("explains that a stopped move can simply be run again", async () => {
    const drawer = await openMove(mock({ failNextRun: "helper_missing" }));
    fireEvent.click(moveButton(drawer));
    const flow = await screen.findByRole("dialog", { name: /^Move to / });
    await within(flow).findByText(/This moves/);
    fireEvent.click(within(flow).getByRole("button", { name: /^Move / }));
    expect(await within(flow).findByText(t("error.helper_missing.what"), undefined, { timeout: 3000 })).toBeTruthy();
    expect(within(flow).getByText(t("move.partial"))).toBeTruthy();
  });
});

describe("Make room tidy-up", () => {
  it("offers the safe tidy-up with a plan first", async () => {
    render(
      <Providers api={mock()}>
        <MakeRoomView />
      </Providers>,
    );
    // The empty folders are a row in the same list as the games: tick it, then the one button.
    const box = await screen.findByRole("checkbox", { name: t("room.choose.pick", { name: t("room.left.empty_folders") }) });
    fireEvent.click(box);
    fireEvent.click(screen.getByRole("button", { name: t("room.rail.action") }));
    const flow = await screen.findByRole("dialog", { name: t("fix.title") });
    await within(flow).findByText(t("plan.summary.fix"));
    expect(within(flow).getByRole("button", { name: t("fix.label.card") })).toBeTruthy();
  });
});

describe("Waiting list", () => {
  it("shows a move that only needs its old copy tidied in plain words and retries it", async () => {
    render(
      <Providers api={mock()}>
        <QueueView />
      </Providers>,
    );
    expect(await screen.findByText(t("queue.what.move.card", { name: "Pocket Quest Heroes" }))).toBeTruthy();
    expect(screen.getByText(t("queue.state.finishing"))).toBeTruthy();
    expect(screen.getByText(t("queue.help.finishing"))).toBeTruthy();
    expect(screen.getByText(t("queue.state.waiting"))).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("queue.retry") }));
    await waitFor(() => expect(screen.queryByText(t("queue.state.finishing"))).toBeNull());
    expect(screen.getAllByText(t("queue.state.done")).length).toBeGreaterThan(0);
  });
});

describe("Add games wizard", () => {
  it("walks from sources to done with a plain-language review", async () => {
    let opened = false;
    render(
      <Providers api={mock()}>
        <AddGamesView openGames={() => (opened = true)} />
      </Providers>,
    );
    fireEvent.click(await screen.findByRole("button", { name: t("add.where.choose") }));
    expect(await screen.findByText(t("add.pick.title"))).toBeTruthy();
    // The games that are new to the card are ticked for the person (a handful), with a running total: games, size, space left after.
    expect(await screen.findByText(/games?, .* free after/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("common.next") }));
    expect(await screen.findByText(/to your card and uses/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("add.check.confirm") }));
    expect(await screen.findByText(t("add.done.title"), undefined, { timeout: 3000 })).toBeTruthy();
    expect(screen.getByRole("button", { name: t("undo.bar.action") })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("add.done.see") }));
    expect(opened).toBe(true);
  });

  it("blocks Next when nothing is chosen and shows a helpful error when the card is unplugged", async () => {
    render(
      <Providers api={mock({ failNextRun: "card_removed" })}>
        <AddGamesView openGames={() => undefined} />
      </Providers>,
    );
    fireEvent.click(await screen.findByRole("button", { name: t("add.where.choose") }));
    await screen.findByText(t("add.pick.title"));
    await screen.findByText(/games?, .* free after/);
    fireEvent.click(screen.getByRole("button", { name: t("add.pick.clear") }));
    expect((screen.getByRole("button", { name: t("common.next") }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: t("add.pick.selectAll") }));
    await waitFor(() => expect((screen.getByRole("button", { name: t("common.next") }) as HTMLButtonElement).disabled).toBe(false));
    fireEvent.click(screen.getByRole("button", { name: t("common.next") }));
    await screen.findByText(/to your card and uses/);
    fireEvent.click(screen.getByRole("button", { name: t("add.check.confirm") }));
    expect(await screen.findByText(t("error.card_removed.what"), undefined, { timeout: 3000 })).toBeTruthy();
    expect(screen.getByText(t("error.card_removed.safe"))).toBeTruthy();
    expect(screen.getByText(t("error.card_removed.next"))).toBeTruthy();
  });
});

describe("Update, room, health and backups", () => {
  it("updates everything with one button", async () => {
    render(
      <Providers api={mock()}>
        <UpdateGamesView />
      </Providers>,
    );
    const run = await screen.findByRole("button", { name: t("update.run") });
    fireEvent.click(run);
    expect(await screen.findByText(t("update.done"), undefined, { timeout: 3000 })).toBeTruthy();
  });

  it("shows the space map, advice and leftovers", async () => {
    render(
      <Providers api={mock()}>
        <MakeRoomView />
      </Providers>,
    );
    expect(await screen.findByRole("heading", { name: t("room.space.title") })).toBeTruthy();
    expect(screen.getAllByRole("img").length).toBeGreaterThan(0);
    expect(screen.getByText(t("room.left.unused_content"))).toBeTruthy();
  });

  it("says where the leftovers it does not remove are looked at, and goes there", async () => {
    const openHealth = vi.fn();
    render(
      <Providers api={mock()}>
        <MakeRoomView openHealth={openHealth} />
      </Providers>,
    );
    expect(await screen.findByText(t("room.left.next"))).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("room.left.open") }));
    expect(openHealth).toHaveBeenCalledTimes(1);
  });

  it("lists card health findings and fixes one", async () => {
    render(
      <Providers api={mock()}>
        <CardHealthView />
      </Providers>,
    );
    expect(await screen.findByText(t("health.attention.title"))).toBeTruthy();
    // Each finding is written in three parts: what happened, what is still safe, what to do.
    const finding = screen.getByText("Some files are not used by any game").closest("li") as HTMLElement;
    expect(within(finding).getByText("3 files take up 900 MB and no game needs them.")).toBeTruthy();
    expect(within(finding).getByText(t("error.safe"))).toBeTruthy();
    expect(within(finding).getByText(t("error.next"))).toBeTruthy();
    expect(screen.getByText(t("health.system", { version: "23.5.0" }))).toBeTruthy();
    const fixes = screen.getAllByRole("button", { name: /^Remove \d+ (empty folders|unused files)$/ });
    expect(fixes.length).toBeGreaterThan(0);
    // The fix button names what it removes ("Remove 4 empty folders"), says what it will do first, then runs and offers Undo; there is no hidden or unsupported state.
    fireEvent.click(fixes[0]);
    const flow = await screen.findByRole("dialog", { name: t("fix.title") });
    await within(flow).findByText(t("plan.summary.fix"));
    fireEvent.click(within(flow).getByRole("button", { name: t("fix.label.card") }));
    expect(await within(await screen.findByRole("dialog", { name: t("fix.title") })).findByText(t("undo.bar.action"), undefined, { timeout: 3000 })).toBeTruthy();
  });

  it("offers the two plain choices for a half-done move, chooses nothing for you, and clears the finding once repaired", async () => {
    render(
      <Providers api={mock()}>
        <CardHealthView />
      </Providers>,
    );
    fireEvent.click(await screen.findByRole("button", { name: t("repair.button") }));
    const flow = await screen.findByRole("dialog", { name: t("repair.title") });
    const keep = await within(flow).findByRole("radio", { name: new RegExp(t("repair.choice.keep-on-card")) });
    expect(within(flow).getByRole("radio", { name: new RegExp(t("repair.choice.finish-move-to-console")) })).toBeTruthy();
    // Nothing is pre-selected and Continue waits for a choice.
    expect((keep as HTMLInputElement).checked).toBe(false);
    const next = within(flow).getByRole("button", { name: t("repair.continue") }) as HTMLButtonElement;
    expect(next.disabled).toBe(true);
    fireEvent.click(keep);
    expect(next.disabled).toBe(false);
    fireEvent.click(next);
    await within(flow).findByText(t("plan.steps.title"));
    fireEvent.click(within(flow).getByRole("button", { name: t("repair.choice.keep-on-card") }));
    expect(await within(await screen.findByRole("dialog", { name: t("repair.title") })).findByText(/is in one place again/, undefined, { timeout: 3000 })).toBeTruthy();
    fireEvent.click(within(screen.getByRole("dialog", { name: t("repair.title") })).getByRole("button", { name: t("common.done") }));
    await waitFor(() => expect(screen.queryByRole("button", { name: t("repair.button") })).toBeNull());
  });

describe("Space check before installing", () => {
  it("shows needed against free in the pick step, says what to deselect, blocks Add until it fits and deselects with one click", async () => {
    render(
      <Providers api={mock({ freeBytes: 4_000_000_000 })}>
        <AddGamesView openGames={() => undefined} />
      </Providers>,
    );
    fireEvent.click(await screen.findByRole("button", { name: t("add.where.choose") }));
    await screen.findByText(t("add.pick.title"));
    const over = await screen.findByText(/You need .* more\./);
    expect(over).toBeTruthy();
    const bar = screen.getByRole("img", { name: /needed, .* free\. You need/ });
    expect(bar).toBeTruthy();
    expect(screen.getByText(/Deselect these games to fit: /)).toBeTruthy();
    const next = screen.getByRole("button", { name: t("common.next") }) as HTMLButtonElement;
    expect(next.disabled).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: t("space.deselect") }));
    await waitFor(() => expect(screen.getByText(/This fits, with .* to spare\./)).toBeTruthy());
    expect((screen.getByRole("button", { name: t("common.next") }) as HTMLButtonElement).disabled).toBe(false);
  });

  it("shows no bar and blocks nothing when everything fits", async () => {
    render(
      <Providers api={mock()}>
        <AddGamesView openGames={() => undefined} />
      </Providers>,
    );
    fireEvent.click(await screen.findByRole("button", { name: t("add.where.choose") }));
    await screen.findByText(t("add.pick.title"));
    await screen.findByText(/This fits, with .* to spare\./);
    expect((screen.getByRole("button", { name: t("common.next") }) as HTMLButtonElement).disabled).toBe(false);
  });

  it("tells the person which updates are left out because the card has no room, with the room they need, next to what can still be updated", async () => {
    const base = mock();
    const api: GamesApi = { ...base, planUpdates: async (...args) => ({ ...(await base.planUpdates(...args)), skippedNoSpace: { count: 2, bytes: 5_000_000_000 } }) };
    render(
      <Providers api={api}>
        <UpdateGamesView />
      </Providers>,
    );
    const note = await screen.findByText(/left out because the card has no room/);
    expect(note.textContent).toContain(t("update.noRoom.what", { count: 2, size: formatBytes(5_000_000_000) }));
    expect(note.textContent).toContain(t("update.noRoom.safe"));
    expect(note.textContent).toContain(t("update.noRoom.next"));
    // What fits is still offered and is not blocked.
    expect((await screen.findByRole("button", { name: t("update.run") }) as HTMLButtonElement).disabled).toBe(false);
  });

  it("says so in the empty state when none of the updates fit", async () => {
    render(
      <Providers api={mock({ freeBytes: 1_000, leaveOutNoRoom: true })}>
        <UpdateGamesView />
      </Providers>,
    );
    expect(await screen.findByText(t("update.noRoom.title"))).toBeTruthy();
    expect(screen.getByText(t("update.noRoom.body"))).toBeTruthy();
    expect((await screen.findByText(/left out because the card has no room/)).textContent).toContain(t("update.noRoom.next"));
    expect(screen.queryByText(t("update.none.title"))).toBeNull();
  });

  it("offers to leave updates out when they do not fit, and puts them back", async () => {
    render(
      <Providers api={mock({ freeBytes: 1_000 })}>
        <UpdateGamesView />
      </Providers>,
    );
    await screen.findByText(/You need .* more\./);
    expect((screen.getByRole("button", { name: t("update.run") }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: t("space.deselect") }));
    // Everything was left out by hand: that is not "up to date", and the way back is on screen.
    expect(await screen.findByText(t("update.leftOut.title"))).toBeTruthy();
    expect(screen.queryByText(t("update.none.title"))).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: t("update.putBack") }));
    await screen.findByText(/You need .* more\./);
  });
});
});
