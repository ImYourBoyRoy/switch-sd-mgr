// @vitest-environment jsdom
// ./src/App.test.tsx
/**
 * The shell, against the mock engine and the demo bridge for Settings: one product name and one window title per screen, the sidebar in the order the
 * product is described (My SD, Homebrew, Boot menu, System software, Games, Card care, then Settings and Help) with no "Advanced" and no retired screen, navigation
 * labels that are not headings, a Games badge that counts what the games plan found, a Waiting list that appears only when something waits, and Help's Activity.
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { t } from "./i18n";
import { GamesApiProvider } from "./api/gamesApi";
import type { GamesApi } from "./api/gamesApi";
import { createMockApi } from "./api/mockApi";
import { installDevTauriShim } from "./api/devTauriShim";
import { ToastProvider } from "./components/kit";
import { GamesProvider } from "./views/games/GamesContext";
import App from "./App";

installDevTauriShim();

const mock = (options: Parameters<typeof createMockApi>[0] = {}): GamesApi => createMockApi({ delayMs: 0, extraCards: true, ...options });
const shell = (api: GamesApi) =>
  render(
    <GamesApiProvider api={api}>
      <ToastProvider>
        <GamesProvider>
          <App />
        </GamesProvider>
      </ToastProvider>
    </GamesApiProvider>,
  );
const go = (name: string) => fireEvent.click(within(screen.getByRole("navigation", { name: t("nav.main") })).getByRole("button", { name: new RegExp(`^${name}`) }));

beforeEach(() => {
  window.localStorage.clear();
  window.localStorage.setItem("ssm.selectedCard", "card-test");
});
afterEach(cleanup);

describe("the window title", () => {
  it("is the screen and the one product name, and follows the person around the app", async () => {
    shell(mock());
    await waitFor(() => expect(document.title).toBe("My SD - Switch SD Manager"));
    go("Homebrew");
    await waitFor(() => expect(document.title).toBe("Homebrew - Switch SD Manager"));
    go("Boot menu");
    await waitFor(() => expect(document.title).toBe("Boot menu - Switch SD Manager"));
    go("System software");
    await waitFor(() => expect(document.title).toBe("System software - Switch SD Manager"));
    go("Games");
    await waitFor(() => expect(document.title).toBe("Games - Switch SD Manager"));
    go("Settings");
    await waitFor(() => expect(document.title).toBe("Settings - Switch SD Manager"));
  });
});

describe("the sidebar", () => {
  it("holds the features in order and nothing under \"Advanced\": My SD, Homebrew, Boot menu, System software, Games, Card care, Settings and Help", async () => {
    const api = mock();
    api.listQueue = async () => [];
    shell(api);
    const nav = await screen.findByRole("navigation", { name: t("nav.main") });
    const names = within(nav).getAllByRole("button").map((b) => (b.textContent ?? "").replace(/Preview$/, "").replace(/\d+$/, "").trim());
    expect(names).toEqual(["My SD", "Homebrew", "Boot menu", "System software", "Games", "Make room", "Card health", "Backups and undo", "Put my emuMMC back", "Clone card", "Settings", "Help"]);
    expect(within(nav).getByRole("group", { name: t("nav.section.care") })).toBeTruthy();
    for (const retired of ["Advanced", "Dashboard", "Updates", "Sources", "Config", "Apps", "App Store", "SSH", "Utilities", "Logs", "Game library", "Add games", "Update my games"]) {
      expect(within(nav).queryByRole("button", { name: new RegExp(`^${retired}`) }), retired).toBeNull();
    }
  });

  it("gives every destination an icon and marks the current page with aria-current", async () => {
    shell(mock());
    const nav = await screen.findByRole("navigation", { name: t("nav.main") });
    const buttons = within(nav).getAllByRole("button");
    for (const button of buttons) expect(button.querySelector("svg"), button.textContent ?? "").not.toBeNull();
    expect(buttons.filter((b) => b.getAttribute("aria-current") === "page").map((b) => b.textContent)).toEqual(["My SD"]);
    // The card is shown as an object at the top of the sidebar, with its picker inside it.
    const tile = screen.getByRole("region", { name: t("card.tile.label") });
    expect(within(tile).getByRole("combobox", { name: t("card.switcher.label") })).toBeTruthy();
  });

  it("labels its sections without making them headings (the page's own heading is the first one a screen reader finds)", async () => {
    shell(mock());
    const nav = await screen.findByRole("navigation", { name: t("nav.main") });
    expect(within(nav).queryAllByRole("heading")).toHaveLength(0);
    expect(within(nav).getByRole("group", { name: t("nav.section.care") })).toBeTruthy();
    expect(within(nav).getByText(t("nav.section.care")).tagName).toBe("P");
  });

  it("names the card list's refresh button by what it refreshes, so it is not a second 'Look again'", async () => {
    shell(mock());
    await screen.findByRole("navigation", { name: t("nav.main") });
    expect(screen.getByRole("button", { name: t("card.refresh") })).toBeTruthy();
    expect(screen.getAllByRole("button", { name: t("care.lookAgain") })).toHaveLength(1);
  });

  it("marks the clone entry as a preview", async () => {
    shell(mock());
    const nav = await screen.findByRole("navigation", { name: t("nav.main") });
    expect(within(nav).getByRole("button", { name: new RegExp(`^${t("nav.clone")}`) }).textContent).toContain(t("nav.preview"));
  });

  it("shows how many game updates the games plan found on the Games entry and its tab, after the plan has been looked at", async () => {
    const api = mock();
    shell(api);
    await screen.findByRole("navigation", { name: t("nav.main") });
    const games = within(screen.getByRole("navigation", { name: t("nav.main") })).getByRole("button", { name: /^Games/ });
    expect(within(games).queryByText(/^\d+$/)).toBeNull();
    go("Games");
    fireEvent.click(await screen.findByRole("tab", { name: new RegExp(`^${t("games.view.update")}`) }));
    const expected = (await api.planUpdates("card-test")).plan.items.length;
    expect(expected).toBeGreaterThan(0);
    await waitFor(() => expect(within(games).getByText(String(expected))).toBeTruthy());
    expect(games.querySelector(".count-badge")?.getAttribute("aria-label")).toBe(t("nav.update.count", { count: expected }));
    expect(screen.getByRole("tab", { name: new RegExp(`^${t("games.view.update")}`) }).querySelector(".count-badge")).toBeTruthy();
  });

  it("shows the Waiting list only when something waits (the app has no screen that adds a job)", async () => {
    const empty = mock();
    empty.listQueue = async () => [];
    const { unmount } = shell(empty);
    await screen.findByRole("navigation", { name: t("nav.main") });
    await waitFor(() => expect(screen.queryByRole("button", { name: new RegExp(`^${t("nav.queue")}`) })).toBeNull());
    unmount();
    const busy = mock();
    busy.listQueue = async () => [{ id: 1, cardLabel: "SWITCHTEST", what: "Update a game", state: "waiting", attempts: 0 }];
    shell(busy);
    const entry = await screen.findByRole("button", { name: new RegExp(`^${t("nav.queue")}`) });
    expect(within(entry).getByText("1")).toBeTruthy();
  });
});

describe("Settings and Help", () => {
  it("has no Advanced section and no button that wipes or resets anything", async () => {
    shell(mock());
    go(t("nav.settings"));
    await screen.findByRole("heading", { level: 1, name: t("settings.title") });
    expect(screen.queryByRole("heading", { name: /advanced/i })).toBeNull();
    expect(screen.queryByRole("button", { name: /wipe|reset/i })).toBeNull();
    expect(screen.getByRole("heading", { name: t("settings.appearance.title") })).toBeTruthy();
  });

  it("keeps the log as Activity inside Help, empty until the app has something to say", async () => {
    shell(mock());
    go(t("nav.help"));
    const heading = await screen.findByRole("heading", { name: t("help.activity.title") });
    expect(heading).toBeTruthy();
    expect(screen.getByText(t("help.activity.empty"))).toBeTruthy();
    expect(screen.getByRole("heading", { name: t("help.pages.title") })).toBeTruthy();
  });
});
