// @vitest-environment jsdom
// ./src/views/games/addGames.test.tsx
/**
 * The Add games wizard, step by step against the mock engine: "Where from" has ONE obvious next step decided from the folders (Choose games when all
 * are looked through, Look through it then choose when one never was) with the other action quiet, a folder never looked through says what that costs
 * and has its own button, the deep link (a game to add, from any screen) opens on Choose or says why not, going back keeps the choices, and a failed
 * add or an empty list has a way on.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider, UiErrorException } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import type { MockOptions } from "../../api/mockApi";
import { ToastProvider } from "../../components/kit";
import { useState } from "react";
import { AddGamesView } from "./AddGamesView";
import { GamesProvider } from "./GamesContext";
import { GamesWorkspace } from "./GamesWorkspace";
import type { GamesView } from "./GamesWorkspace";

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
const nothing = () => undefined;
const button = (name: string) => screen.findByRole("button", { name }) as Promise<HTMLButtonElement>;
const ticked = () => screen.queryAllByRole("checkbox", { name: /^Add / }).filter((b) => (b as HTMLInputElement).checked);
const NEVER = { libraryUnscannedFolders: ["Old downloads"] };

beforeEach(() => {
  window.localStorage.clear();
  window.localStorage.setItem("ssm.selectedCard", "card-test");
});
afterEach(cleanup);

describe("Where from: one obvious next step", () => {
  it("everything looked through: Choose games is the primary button, Look again is a quiet one, and each row says when it was looked through", async () => {
    render(
      <Providers api={mock()}>
        <AddGamesView openGames={nothing} />
      </Providers>,
    );
    const choose = await button(t("add.where.choose"));
    expect(choose.className).toContain("btn-primary");
    const again = await button(t("add.where.lookAgain"));
    expect(again.className).not.toContain("btn-primary");
    // A choice in a bar is an outlined button (never plain text): the same size as the primary, with a visible edge.
    expect(again.className).toContain("btn-secondary");
    expect(document.querySelectorAll(".add-where-footer .btn-primary")).toHaveLength(1);
    // Both are reachable by keyboard: real, enabled buttons in the tab order.
    for (const b of [choose, again]) {
      expect(b.disabled).toBe(false);
      expect(b.tabIndex).toBeGreaterThanOrEqual(0);
    }
    expect(screen.getAllByText(/looked through 2 hours ago/).length).toBe(2);
    // No "never looked through" sentence and no stale hint.
    expect(screen.queryByText(/has not been looked through yet/)).toBeNull();
    expect(screen.queryByText(/Last looked through/)).toBeNull();
  });

  it("a folder never looked through: Look through it, then choose is the primary, the folder is named, and Choose from the ready folders is the quiet one", async () => {
    render(
      <Providers api={mock(NEVER)}>
        <AddGamesView openGames={nothing} />
      </Providers>,
    );
    const primary = await button(t("add.where.lookThenChoose", { count: 1 }));
    expect(primary.className).toContain("btn-primary");
    expect(document.querySelectorAll(".add-where-footer .btn-primary")).toHaveLength(1);
    expect(screen.queryByRole("button", { name: t("add.where.choose") })).toBeNull();
    const quiet = await button(t("add.where.chooseReady"));
    expect(quiet.className).not.toContain("btn-primary");
    // The folder's own row says that it was never looked through and that looking changes nothing; there is no second sentence about it.
    const row = (await screen.findByText("Old downloads")).closest("li") as HTMLElement;
    expect(within(row).getByText(t("library.folder.meta.never"))).toBeTruthy();
    expect(screen.queryByText(/has not been looked through yet, so its games are not in your list/)).toBeNull();
  });

  it("the primary looks through, then opens Choose", async () => {
    const base = mock(NEVER);
    const scan = vi.fn(base.scanLibraryFolders);
    render(
      <Providers api={{ ...base, scanLibraryFolders: scan }}>
        <AddGamesView openGames={nothing} />
      </Providers>,
    );
    fireEvent.click(await button(t("add.where.lookThenChoose", { count: 1 })));
    expect(await screen.findByText(t("add.pick.title"))).toBeTruthy();
    expect(scan).toHaveBeenCalledTimes(1);
  });

  it("the folder that was never looked through says what that costs and has its own button; using it stays on this step and the row turns Ready", async () => {
    const base = mock(NEVER);
    const scan = vi.fn(base.scanLibraryFolders);
    render(
      <Providers api={{ ...base, scanLibraryFolders: scan }}>
        <AddGamesView openGames={nothing} />
      </Providers>,
    );
    const row = (await screen.findByText("Old downloads")).closest("li") as HTMLElement;
    expect(within(row).getByText(t("library.folder.meta.never"))).toBeTruthy();
    expect(t("library.folder.meta.never")).toMatch(/few minutes/);
    expect(t("library.folder.meta.never")).toMatch(/Nothing in it is changed/);
    // Only the folder that needs it has the Look button as its one next step.
    const lookName = `${t("folders.mgr.action.look")}: Old downloads`;
    expect(screen.getAllByRole("button", { name: new RegExp(`^${t("folders.mgr.action.look")}`) })).toHaveLength(1);
    fireEvent.click(within(row).getByRole("button", { name: lookName }));
    await waitFor(() => expect(scan).toHaveBeenCalledTimes(1));
    // After: the row shows what it holds, its Look button is gone and Choose games is the one next step. Still on the folders step.
    expect(await button(t("add.where.choose"))).toBeTruthy();
    await waitFor(() => expect(within((screen.getByText("Old downloads").closest("li")) as HTMLElement).queryByRole("button", { name: lookName })).toBeNull());
    expect(screen.getByText(t("add.where.title"))).toBeTruthy();
    expect(screen.queryByText(t("add.pick.title"))).toBeNull();
    // Only the folder that was looked through changes: the other keeps the age it had.
    expect(screen.getAllByText(/looked through just now/).length).toBe(1);
  });

  it("Look again is quiet: it looks and stays here, so the rows show what was found", async () => {
    const base = mock();
    const scan = vi.fn(base.scanLibraryFolders);
    render(
      <Providers api={{ ...base, scanLibraryFolders: scan }}>
        <AddGamesView openGames={nothing} />
      </Providers>,
    );
    fireEvent.click(await button(t("add.where.lookAgain")));
    await waitFor(() => expect(scan).toHaveBeenCalledTimes(1));
    expect(await screen.findAllByText(/looked through just now/)).toHaveLength(2);
    expect(screen.queryByText(t("add.pick.title"))).toBeNull();
  });

  it("an old look-through gets a quiet hint to look again", async () => {
    render(
      <Providers api={mock({ libraryAgeSeconds: 30 * 86400 })}>
        <AddGamesView openGames={nothing} />
      </Providers>,
    );
    expect(await screen.findByText(t("add.where.note.stale", { when: "1 month ago" }))).toBeTruthy();
    // Still one primary: Choose games.
    expect((await button(t("add.where.choose"))).className).toContain("btn-primary");
  });

  it("nothing looked through at all: Look for games is the only step", async () => {
    render(
      <Providers api={mock({ libraryScanned: false })}>
        <AddGamesView openGames={nothing} />
      </Providers>,
    );
    const look = await button(t("add.where.look"));
    expect(look.className).toContain("btn-primary");
    expect(screen.queryByRole("button", { name: t("add.where.choose") })).toBeNull();
    expect(screen.queryByRole("button", { name: t("add.where.lookAgain") })).toBeNull();
    expect(screen.getByText(t("add.where.note.first"))).toBeTruthy();
    fireEvent.click(look);
    expect(await screen.findByText(t("add.pick.title"))).toBeTruthy();
  });

  it("no folders: one centred Add a folder button and no stray buttons", async () => {
    render(
      <Providers api={mock({ libraryEmpty: true })}>
        <AddGamesView openGames={nothing} />
      </Providers>,
    );
    expect(await button(t("library.folders.add"))).toBeTruthy();
    expect(screen.queryByRole("button", { name: t("add.where.choose") })).toBeNull();
    expect(screen.queryByRole("button", { name: t("add.where.lookAgain") })).toBeNull();
  });

  it("the folders are managed on this very step: path, one action and a menu per folder, Add a folder, and pausing one takes it out of the way", async () => {
    render(
      <Providers api={mock()}>
        <AddGamesView openGames={nothing} />
      </Providers>,
    );
    await button(t("add.where.choose"));
    const rows = [...document.querySelectorAll<HTMLElement>(".fm-row")];
    expect(rows).toHaveLength(3);
    for (const row of rows) {
      expect(row.querySelector(".fm-path")).not.toBeNull();
      expect(row.querySelector(".fm-actions .btn-secondary")).not.toBeNull();
      expect(row.querySelector(".folder-menu button")).not.toBeNull();
    }
    expect(screen.getByRole("button", { name: t("library.folders.add") })).toBeTruthy();
    // The menu has the rest: pause (and open, rename, remove when the engine has them).
    fireEvent.click(rows[0].querySelector(".folder-menu button") as HTMLElement);
    fireEvent.click(await screen.findByRole("button", { name: t("library.folder.pause") }));
    expect(await screen.findByText(t("library.folder.state.paused"))).toBeTruthy();
  });
});

describe("the steps: Folders, Games, Review", () => {
  it("shows three steps, not five, and the first is current", async () => {
    render(
      <Providers api={mock()}>
        <AddGamesView openGames={nothing} />
      </Providers>,
    );
    await button(t("add.where.choose"));
    const items = [...document.querySelectorAll(".wizard-step")];
    expect(items.map((li) => li.querySelector(".wizard-step-label")?.textContent)).toEqual([t("add.step.where"), t("add.step.pick"), t("add.step.review")]);
    expect(items[0].getAttribute("aria-current")).toBe("step");
    expect(items[0].querySelector("button")).toBeNull();
  });

  it("a finished step is a button that goes back, and says what was decided there", async () => {
    render(
      <Providers api={mock()}>
        <AddGamesView openGames={nothing} />
      </Providers>,
    );
    fireEvent.click(await button(t("add.where.choose")));
    expect(await screen.findByText(t("add.pick.title"))).toBeTruthy();
    const back = await screen.findByRole("button", { name: `${t("add.step.where")}: ${t("add.step.hint.folders", { count: 2 })}` });
    fireEvent.click(back);
    expect(await screen.findByText(t("add.where.title"))).toBeTruthy();
  });
});

describe("the deep link: Add games opened for a game", () => {
  const firstAddable = async (api: GamesApi) => {
    const list = await api.libraryList({ query: "", filters: ["new_to_card"], sort: "name", group: "none", cardId: "card-test" });
    return list.rows[0];
  };

  it("opens on Choose with exactly that game ticked (the other ready games are not ticked on their own)", async () => {
    const api = mock();
    const game = await firstAddable(api);
    render(
      <Providers api={api}>
        <AddGamesView openGames={nothing} preselected={[game.id]} />
      </Providers>,
    );
    expect(await screen.findByText(t("add.pick.title"))).toBeTruthy();
    expect(await screen.findByText(/^1 game, .* free after$/)).toBeTruthy();
    expect(ticked()).toHaveLength(1);
    expect(screen.queryByText(t("add.where.title"))).toBeNull();
  });

  it("without an argument it opens on Where from, as before", async () => {
    render(
      <Providers api={mock()}>
        <AddGamesView openGames={nothing} />
      </Providers>,
    );
    expect(await screen.findByText(t("add.where.title"))).toBeTruthy();
    render(
      <Providers api={mock()}>
        <AddGamesView openGames={nothing} preselected={[]} />
      </Providers>,
    );
    expect(await screen.findAllByText(t("add.where.title"))).toHaveLength(2);
  });

  it("falls back to Where from with a plain sentence when the game is not in the library", async () => {
    render(
      <Providers api={mock()}>
        <AddGamesView openGames={nothing} preselected={["0100ABCDEF000000"]} />
      </Providers>,
    );
    expect(await screen.findByText(t("add.where.notice.missing"))).toBeTruthy();
    expect(screen.getByText(t("add.where.title"))).toBeTruthy();
    expect(screen.queryByText(t("add.pick.title"))).toBeNull();
    // The usual next step is there.
    expect((await button(t("add.where.choose"))).className).toContain("btn-primary");
  });

  it("when the folders have not been looked through at all it falls back too, and the next step is to look", async () => {
    render(
      <Providers api={mock({ libraryScanned: false })}>
        <AddGamesView openGames={nothing} preselected={["0100ABCDEF000000"]} />
      </Providers>,
    );
    expect(await screen.findByText(t("add.where.notice.missing"))).toBeTruthy();
    expect((await button(t("add.where.look"))).className).toContain("btn-primary");
  });

  it("says so for several missing games", async () => {
    render(
      <Providers api={mock()}>
        <AddGamesView openGames={nothing} preselected={["0100ABCDEF000000", "0100ABCDEF001000"]} />
      </Providers>,
    );
    expect(await screen.findByText(t("add.where.notice.missing_many", { count: 2 }))).toBeTruthy();
  });

  it("keeps the games that can be added and says about the one that is not in the library", async () => {
    const api = mock();
    const game = await firstAddable(api);
    render(
      <Providers api={api}>
        <AddGamesView openGames={nothing} preselected={[game.id, "0100ABCDEF000000"]} />
      </Providers>,
    );
    expect(await screen.findByText(t("add.pick.title"))).toBeTruthy();
    expect(await screen.findByText(t("add.pick.notice.missing", { count: 1 }))).toBeTruthy();
    await waitFor(() => expect(ticked()).toHaveLength(1));
  });

  it("a game that is already on the card with everything is not ticked and the person is told", async () => {
    const api = mock();
    const list = await api.libraryList({ query: "", filters: ["complete"], sort: "name", group: "none", cardId: "card-test" });
    const done = list.rows.find((r) => r.card?.onCard && !r.card.updateReady && r.card.extrasToAdd === 0 && !r.card.cantAdd);
    expect(done).toBeDefined();
    render(
      <Providers api={api}>
        <AddGamesView openGames={nothing} preselected={[done!.id]} />
      </Providers>,
    );
    expect(await screen.findByText(t("add.pick.notice.have", { count: 1, names: done!.label }))).toBeTruthy();
    expect(screen.getByText(t("add.pick.title"))).toBeTruthy();
    expect(ticked()).toHaveLength(0);
    expect((screen.getByRole("button", { name: t("common.next") }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("an engine that cannot answer falls back to Where from with the three-part error", async () => {
    const base = mock();
    const api: GamesApi = { ...base, libraryList: async () => Promise.reject(new UiErrorException({ kind: "unknown", detail: "no answer" })) };
    render(
      <Providers api={api}>
        <AddGamesView openGames={nothing} preselected={["0100ABCDEF000000"]} />
      </Providers>,
    );
    expect(await screen.findByText(t("error.unknown.what"))).toBeTruthy();
    expect(screen.getByText(t("error.unknown.safe"))).toBeTruthy();
    expect(screen.getByText(t("error.unknown.next"))).toBeTruthy();
    expect(screen.getByText(t("add.where.title"))).toBeTruthy();
  });
});

describe("Choose, Check, Add, Done", () => {
  const toChoose = async () => {
    fireEvent.click(await button(t("add.where.choose")));
    await screen.findByText(t("add.pick.title"));
    await screen.findByText(/games?, .* free after/);
  };

  it("Back from Check keeps what was chosen instead of ticking everything ready again", async () => {
    render(
      <Providers api={mock()}>
        <AddGamesView openGames={nothing} />
      </Providers>,
    );
    await toChoose();
    const everything = ticked().length;
    expect(everything).toBeGreaterThan(2);
    fireEvent.click(screen.getByRole("button", { name: t("add.pick.clear") }));
    await waitFor(() => expect(ticked()).toHaveLength(0));
    const boxes = screen.getAllByRole("checkbox", { name: /^Add / }).filter((b) => !(b as HTMLInputElement).disabled);
    fireEvent.click(boxes[0]);
    fireEvent.click(boxes[1]);
    await screen.findByText(/^2 games, .* free after$/);
    fireEvent.click(screen.getByRole("button", { name: t("common.next") }));
    await screen.findByText(/to your card and uses/);
    fireEvent.click(screen.getByRole("button", { name: t("plan.back") }));
    await screen.findByText(t("add.pick.title"));
    expect(await screen.findByText(/^2 games, .* free after$/)).toBeTruthy();
    expect(ticked()).toHaveLength(2);
  });

  it("Back from Choose to Where from and on again keeps the choices", async () => {
    render(
      <Providers api={mock()}>
        <AddGamesView openGames={nothing} />
      </Providers>,
    );
    await toChoose();
    fireEvent.click(screen.getByRole("button", { name: t("add.pick.clear") }));
    await waitFor(() => expect(ticked()).toHaveLength(0));
    fireEvent.click(screen.getAllByRole("checkbox", { name: /^Add / }).filter((b) => !(b as HTMLInputElement).disabled)[0]);
    await screen.findByText(/^1 game, .* free after$/);
    fireEvent.click(screen.getByRole("button", { name: t("common.back") }));
    fireEvent.click(await button(t("add.where.choose")));
    await screen.findByText(t("add.pick.title"));
    expect(await screen.findByText(/^1 game, .* free after$/)).toBeTruthy();
    expect(ticked()).toHaveLength(1);
  });

  it("a failed add shows the three parts with Try again and a way back to the choices, which are still there", async () => {
    render(
      <Providers api={mock({ failNextRun: "card_removed" })}>
        <AddGamesView openGames={nothing} />
      </Providers>,
    );
    await toChoose();
    const before = ticked().length;
    fireEvent.click(screen.getByRole("button", { name: t("common.next") }));
    await screen.findByText(/to your card and uses/);
    fireEvent.click(screen.getByRole("button", { name: t("add.check.confirm") }));
    expect(await screen.findByText(t("error.card_removed.what"), undefined, { timeout: 3000 })).toBeTruthy();
    expect(screen.getByText(t("error.card_removed.safe"))).toBeTruthy();
    expect(screen.getByText(t("error.card_removed.next"))).toBeTruthy();
    expect(screen.getByRole("button", { name: t("common.tryAgain") })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("add.error.back") }));
    await screen.findByText(t("add.pick.title"));
    await waitFor(() => expect(ticked()).toHaveLength(before));
  });

  it("a card with no room at the add step offers Make room when the screen can open it", async () => {
    let opened = 0;
    render(
      <Providers api={mock({ failNextRun: "no_space" })}>
        <AddGamesView openGames={nothing} openRoom={() => (opened += 1)} />
      </Providers>,
    );
    await toChoose();
    fireEvent.click(screen.getByRole("button", { name: t("common.next") }));
    await screen.findByText(/to your card and uses/);
    fireEvent.click(screen.getByRole("button", { name: t("add.check.confirm") }));
    fireEvent.click(await screen.findByRole("button", { name: t("error.no_space.action") }, { timeout: 3000 }));
    expect(opened).toBe(1);
    expect(screen.getByText(t("error.no_space.safe"))).toBeTruthy();
  });

  it("Done does not say 'checked' when the card could not be read back, and Add more opens a fresh Choose without ticking anything on its own", async () => {
    const base = mock();
    const api: GamesApi = { ...base, runPlan: async (...args) => ({ ...(await base.runPlan(...args)), summary: t("run.done.unchecked") }) };
    render(
      <Providers api={api}>
        <AddGamesView openGames={nothing} />
      </Providers>,
    );
    await toChoose();
    // Only one game is chosen, so others stay ready for "Add more".
    fireEvent.click(screen.getByRole("button", { name: t("add.pick.clear") }));
    await waitFor(() => expect(ticked()).toHaveLength(0));
    fireEvent.click(screen.getAllByRole("checkbox", { name: /^Add / }).filter((b) => !(b as HTMLInputElement).disabled)[0]);
    await screen.findByText(/^1 game, .* free after$/);
    fireEvent.click(screen.getByRole("button", { name: t("common.next") }));
    await screen.findByText(/to your card and uses/);
    fireEvent.click(screen.getByRole("button", { name: t("add.check.confirm") }));
    expect(await screen.findByText(t("add.done.title"), undefined, { timeout: 3000 })).toBeTruthy();
    expect(screen.getByText(/could not be read back to double-check/)).toBeTruthy();
    expect(screen.queryByText(/added and checked/)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: t("add.done.again") }));
    await screen.findByText(t("add.pick.title"));
    await screen.findByText(/^\d+ of \d+ games$/);
    await waitFor(() => expect(screen.queryAllByRole("checkbox", { name: /^Add / }).length).toBeGreaterThan(0));
    expect(ticked()).toHaveLength(0);
  });

  it("when the folders hold no games the list says so and the way back is one button", async () => {
    render(
      <Providers api={mock({ libraryGames: 0 })}>
        <AddGamesView openGames={nothing} />
      </Providers>,
    );
    fireEvent.click(await button(t("add.where.look")));
    expect(await screen.findByText(t("add.pick.empty.none.title"))).toBeTruthy();
    expect(screen.queryByText(t("add.pick.empty.body"))).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: t("add.pick.empty.none.action") }));
    expect(await screen.findByText(t("add.where.title"))).toBeTruthy();
  });

  it("everything already on the card keeps the old calm sentence", async () => {
    render(
      <Providers api={mock()}>
        <AddGamesView openGames={nothing} />
      </Providers>,
    );
    await toChoose();
    fireEvent.change(screen.getByPlaceholderText(t("library.search")), { target: { value: "zzzzzz" } });
    expect(await screen.findByText(t("games.noMatch.body"))).toBeTruthy();
  });
});

describe("the deep link through the Games workspace", () => {
  function Host({ first, ids, openRoom }: { first: GamesView; ids: string[]; openRoom?: () => void }) {
    const [view, setView] = useState<GamesView>(first);
    const [preselected, setPreselected] = useState<string[]>(ids);
    return <GamesWorkspace view={view} setView={setView} preselected={preselected} setPreselected={setPreselected} openRoom={openRoom} />;
  }

  it("opens Add games on Choose with the game ticked when the workspace is given its id", async () => {
    const api = mock();
    const list = await api.libraryList({ query: "", filters: ["new_to_card"], sort: "name", group: "none", cardId: "card-test" });
    render(
      <Providers api={api}>
        <Host first="add" ids={[list.rows[0].id]} />
      </Providers>,
    );
    expect(await screen.findByText(t("add.pick.title"))).toBeTruthy();
    expect(await screen.findByText(/^1 game, .* free after$/)).toBeTruthy();
    expect(ticked()).toHaveLength(1);
  });

  it("the Add games button of My games (a click handler that is given the click) still opens Where from", async () => {
    render(
      <Providers api={mock()}>
        <Host first="card" ids={[]} />
      </Providers>,
    );
    fireEvent.click(await screen.findByRole("button", { name: /^Add games$/ }));
    expect(await screen.findByText(t("add.where.title"))).toBeTruthy();
    expect(screen.queryByText(t("add.pick.title"))).toBeNull();
  });

  it("an id the library does not have lands on Where from with the plain sentence", async () => {
    render(
      <Providers api={mock()}>
        <Host first="add" ids={["0100ABCDEF000000"]} />
      </Providers>,
    );
    expect(await screen.findByText(t("add.where.notice.missing"))).toBeTruthy();
    expect(screen.getByText(t("add.where.title"))).toBeTruthy();
  });
});
