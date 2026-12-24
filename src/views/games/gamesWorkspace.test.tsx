// @vitest-environment jsdom
// ./src/views/games/gamesWorkspace.test.tsx
/**
 * The Games workspace against the mock engine: one heading and one row of tabs (On your card, In your folders, then Add games and Update my games), each
 * tab showing the screen it always showed, the games ticked in the folders carried to Add games, arrow keys moving between tabs, and the error of a
 * card with no emuMMC partition shown inside the tab instead of the wrong message.
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { useState } from "react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider, UiErrorException } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import { ToastProvider } from "../../components/kit";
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

function Host({ first }: { first: GamesView }) {
  const [view, setView] = useState<GamesView>(first);
  const [preselected, setPreselected] = useState<string[]>([]);
  return <GamesWorkspace view={view} setView={setView} preselected={preselected} setPreselected={setPreselected} />;
}

const mount = (api: GamesApi = createMockApi({ delayMs: 0, extraCards: true }), first: GamesView = "card") =>
  render(
    <Providers api={api}>
      <Host first={first} />
    </Providers>,
  );
/** The two views are tabs of the segmented control; Add games and Update my games are buttons in the page bar. */
const TASKS = ["games.view.add", "games.view.update"];
const tab = (key: Parameters<typeof t>[0]) => screen.findByRole(TASKS.includes(key) ? "button" : "tab", { name: new RegExp(`^${t(key)}`) });

beforeEach(() => {
  window.localStorage.clear();
  window.localStorage.setItem("ssm.selectedCard", "card-test");
});
afterEach(cleanup);

describe("one workspace for the games", () => {
  it("has one h1, a segmented control with the two views and the two tasks as buttons in the page bar, with On your card showing the card's games", async () => {
    mount();
    expect(await screen.findByRole("heading", { level: 1, name: t("games.workspace.title") })).toBeTruthy();
    const tabs = within(screen.getByRole("tablist", { name: t("games.views") })).getAllByRole("tab");
    expect(tabs.map((b) => b.textContent)).toEqual([t("games.view.card"), t("games.view.folders")]);
    const bar = document.querySelector(".page-bar-actions") as HTMLElement;
    expect(within(bar).getAllByRole("button").map((b) => b.textContent?.replace(/\d+$/, ""))).toEqual([t("games.view.add"), t("games.view.update")]);
    expect((await tab("games.view.card")).getAttribute("aria-selected")).toBe("true");
    // The inner screen's own title sits one level down.
    expect(await screen.findByRole("heading", { level: 2, name: /games on / })).toBeTruthy();
    expect(document.querySelectorAll("h1")).toHaveLength(1);
  });

  it("switches between the card's games, the folders, Add games and Update my games without another sidebar entry", async () => {
    mount();
    fireEvent.click(await tab("games.view.folders"));
    expect(await screen.findByRole("heading", { level: 2, name: t("library.title") })).toBeTruthy();
    fireEvent.click(await tab("games.view.add"));
    expect(await screen.findByRole("heading", { level: 2, name: t("add.title") })).toBeTruthy();
    fireEvent.click(await tab("games.view.update"));
    expect(await screen.findByRole("heading", { level: 2, name: t("update.title") })).toBeTruthy();
    expect(document.querySelectorAll("h1")).toHaveLength(1);
  });

  it("moves between the tabs with the arrow keys and keeps only the current tab in the tab order", async () => {
    mount();
    const card = await tab("games.view.card");
    card.focus();
    fireEvent.keyDown(card, { key: "ArrowRight" });
    const folders = await tab("games.view.folders");
    expect(folders.getAttribute("aria-selected")).toBe("true");
    expect(document.activeElement).toBe(folders);
    expect(folders.tabIndex).toBe(0);
    expect(card.tabIndex).toBe(-1);
    fireEvent.keyDown(folders, { key: "ArrowLeft" });
    await waitFor(() => expect(card.getAttribute("aria-selected")).toBe("true"));
  });

  it("puts the number of updates the games plan found on the Update my games tab", async () => {
    const api = createMockApi({ delayMs: 0, extraCards: true });
    mount(api);
    fireEvent.click(await tab("games.view.update"));
    const expected = (await api.planUpdates("card-test")).plan.items.length;
    await waitFor(() => expect(within(screen.getByRole("button", { name: new RegExp(`^${t("games.view.update")}`) })).getByText(String(expected))).toBeTruthy());
  });

  it("shows the games of the folders on a computer with no card at all", async () => {
    const api = createMockApi({ delayMs: 0, extraCards: true });
    api.listCards = async () => [];
    mount(api, "folders");
    expect(await screen.findByRole("heading", { level: 2, name: t("library.title") })).toBeTruthy();
  });
});

describe("a card with no emuMMC partition", () => {
  it("shows the three-part message inside the tab, not 'The card was unplugged.'", async () => {
    const api = createMockApi({ delayMs: 0, extraCards: true });
    api.listGames = () => Promise.reject(new UiErrorException({ kind: "no_emummc", detail: 'The card labelled "SWITCH2" has no emuMMC partition' }));
    mount(api);
    expect(await screen.findByText(t("error.no_emummc.what"))).toBeTruthy();
    expect(screen.getByText(t("error.no_emummc.safe"))).toBeTruthy();
    expect(screen.getByText(t("error.no_emummc.next"))).toBeTruthy();
    expect(screen.queryByText(t("error.card_removed.what"))).toBeNull();
  });
});
