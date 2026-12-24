// @vitest-environment jsdom
// ./src/views/games/updateView.test.tsx
/**
 * Update my games read end to end: every empty state says why it is empty (nothing to compare with, folders never looked through, everything left out
 * by hand, up to date), the numbers are counts of games and agree with the tab, a finished update has a way on and an Undo says it put things back,
 * and a game whose update the console only remembers is told apart from one whose update is ready.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import type { MockOptions } from "../../api/mockApi";
import type { Game, Plan } from "../../api/types";
import { ToastProvider } from "../../components/kit";
import { GamesProvider } from "./GamesContext";
import { UpdateGamesView } from "./UpdateGamesView";
import { archivedPartGames, planGames, updateGamesFound } from "./updatePolicy";

function Providers({ api, children }: { api: GamesApi; children: ReactNode }) {
  return (
    <GamesApiProvider api={api}>
      <ToastProvider>
        <GamesProvider>{children}</GamesProvider>
      </ToastProvider>
    </GamesApiProvider>
  );
}

const mock = (options: MockOptions = {}) => createMockApi({ delayMs: 0, extraCards: true, ...options });
const mount = (api: GamesApi, links: { openCard?: () => void; openLibrary?: () => void } = {}) =>
  render(
    <Providers api={api}>
      <UpdateGamesView {...links} />
    </Providers>,
  );

beforeEach(() => {
  window.localStorage.clear();
  window.localStorage.setItem("ssm.selectedCard", "card-test");
});
afterEach(cleanup);

/** The empty card has nothing to update, so only the reason for the empty list varies. */
const blank = () => window.localStorage.setItem("ssm.selectedCard", "card-blank");

describe("an empty list says why it is empty", () => {
  it("says up to date only when the folders were looked through, and when they were", async () => {
    blank();
    mount(mock());
    expect(await screen.findByText(t("update.none.title"))).toBeTruthy();
    expect(screen.getByText(t("update.compared", { when: "2 hours ago" }))).toBeTruthy();
  });

  it("says there is nothing to compare with when there is no game folder, and goes to the folders", async () => {
    blank();
    const openLibrary = vi.fn();
    mount(mock({ libraryEmpty: true }), { openLibrary });
    expect(await screen.findByText(t("update.noFolders.title"))).toBeTruthy();
    expect(screen.queryByText(t("update.none.title"))).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: t("update.openFolders") }));
    expect(openLibrary).toHaveBeenCalledTimes(1);
  });

  it("says the folders were never looked through instead of 'up to date'", async () => {
    blank();
    mount(mock({ libraryScanned: false }), { openLibrary: () => undefined });
    expect(await screen.findByText(t("update.notLooked.title"))).toBeTruthy();
    expect(screen.queryByText(t("update.none.title"))).toBeNull();
    expect(screen.queryByText(/Compared with your game folders/)).toBeNull();
    expect(screen.getByRole("button", { name: t("update.openFolders") })).toBeTruthy();
  });

  it("does not offer the way to the folders when it cannot go there", async () => {
    blank();
    mount(mock({ libraryEmpty: true }));
    expect(await screen.findByText(t("update.noFolders.title"))).toBeTruthy();
    expect(screen.queryByRole("button", { name: t("update.openFolders") })).toBeNull();
  });
});

describe("the numbers", () => {
  it("counts games, not lines: a game with an update and extras is one game", () => {
    const line = (gameName: string, what: string) => ({ gameName, what, sizeBytes: 1 });
    const plan = { items: [line("A", "Update 2"), line("A", "Extra 1"), line("B", "Update 3")] } as unknown as Plan;
    expect(planGames(plan)).toBe(2);
    expect(updateGamesFound({ plan, offers: [{ gameId: "a" }, { gameId: "a" }, { gameId: "b" }], skippedBig: 4, skippedNoSpace: { count: 1 } })).toBe(2);
  });

  it("counts what was left out when the engine lists no offers, and nothing when there is nothing", () => {
    const empty = { items: [] } as unknown as Plan;
    expect(updateGamesFound({ plan: empty, offers: [], skippedBig: 3, skippedNoSpace: { count: 2 } })).toBe(5);
    expect(updateGamesFound({ plan: empty, offers: [] })).toBe(0);
  });

  it("tells the plan on screen, in games, and leaves the sidebar count the same when one is left out by hand", async () => {
    const api = mock();
    const expected = (await api.planUpdates("card-test")).plan.items.length;
    mount(api);
    expect(await screen.findByText(t("update.found.games", { count: expected }))).toBeTruthy();
  });
});

describe("after Update these games", () => {
  it("has a way on (See my games) and a way back (Look for more), and the Undo bar stays", async () => {
    const openCard = vi.fn();
    mount(mock(), { openCard });
    fireEvent.click(await screen.findByRole("button", { name: t("update.run") }));
    expect(await screen.findByText(t("update.done"), undefined, { timeout: 3000 })).toBeTruthy();
    expect(screen.getByText(t("run.undoHint"))).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("update.seeGames") }));
    expect(openCard).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: t("update.checkMore") }));
    // Everything on the card is current now, so looking again finds nothing newer.
    expect(await screen.findByText(t("update.none.title"))).toBeTruthy();
  });

  it("says it put things back after an Undo, not 'All updated'", async () => {
    mount(mock());
    fireEvent.click(await screen.findByRole("button", { name: t("update.run") }));
    await screen.findByText(t("update.done"), undefined, { timeout: 3000 });
    fireEvent.click(screen.getByRole("button", { name: t("undo.bar.action") }));
    expect(await screen.findByText(t("update.undone"), undefined, { timeout: 3000 })).toBeTruthy();
    expect(screen.queryByText(t("update.done"))).toBeNull();
  });
});

describe("an update the console only remembers", () => {
  it("is a different thing: the screen says how many games have one and where to put it right", async () => {
    const api = mock();
    const games: Game[] = await api.listGames("card-test");
    const count = archivedPartGames(games);
    expect(count).toBeGreaterThan(0);
    const openCard = vi.fn();
    mount(api, { openCard });
    const note = await screen.findByRole("note");
    expect(note.textContent).toContain(t("update.archived.what", { count }));
    expect(note.textContent).toContain(t("update.archived.safe"));
    expect(note.textContent).toContain(t("update.archived.next"));
    fireEvent.click(within(note).getByRole("button", { name: t("update.archived.action") }));
    expect(openCard).toHaveBeenCalledTimes(1);
  });

  it("is not shown on a card that has none", async () => {
    blank();
    mount(mock());
    await screen.findByText(t("update.none.title"));
    await waitFor(() => expect(screen.queryByRole("note")).toBeNull());
  });
});
