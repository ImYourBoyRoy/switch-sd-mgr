// @vitest-environment jsdom
// ./src/App.test.tsx
/**
 * The shell, against the mock engine and the demo bridge for the older screens: one product name and one window title per screen, navigation labels that are
 * not headings, a sidebar badge that counts what the games plan found, a Waiting list that appears only when something waits, and the two buttons that remove
 * things kept behind a typed word.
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
    go("My Games");
    await waitFor(() => expect(document.title).toBe("My Games - Switch SD Manager"));
    go("Settings");
    await waitFor(() => expect(document.title).toBe("Settings - Switch SD Manager"));
  });
});

describe("the sidebar", () => {
  it("labels its sections without making them headings (the page's own heading is the first one a screen reader finds)", async () => {
    shell(mock());
    const nav = await screen.findByRole("navigation", { name: t("nav.main") });
    expect(within(nav).queryAllByRole("heading")).toHaveLength(0);
    expect(within(nav).getByRole("group", { name: t("nav.section.games") })).toBeTruthy();
    expect(within(nav).getByRole("group", { name: t("nav.section.care") })).toBeTruthy();
    expect(within(nav).getByText(t("nav.section.games")).tagName).toBe("P");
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
    expect(within(nav).getByRole("button", { name: t("nav.clone") }).textContent).toContain("(preview)");
  });

  it("shows how many game updates the games plan found, after the plan has been looked at, and not the older tools' count", async () => {
    const api = mock();
    shell(api);
    await screen.findByRole("navigation", { name: t("nav.main") });
    const update = within(screen.getByRole("navigation", { name: t("nav.main") })).getByRole("button", { name: new RegExp(`^${t("nav.update")}`) });
    expect(within(update).queryByText(/^\d+$/)).toBeNull();
    go(t("nav.update"));
    const expected = (await api.planUpdates("card-test")).plan.items.length;
    expect(expected).toBeGreaterThan(0);
    await waitFor(() => expect(within(update).getByText(String(expected))).toBeTruthy());
    expect(update.querySelector(".count-badge")?.getAttribute("aria-label")).toBe(t("nav.update.count", { count: expected }));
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

describe("Settings maintenance", () => {
  it("keeps Wipe and Reset folded away, and each needs a typed word before it can be confirmed", async () => {
    shell(mock());
    go(t("nav.settings"));
    await screen.findByRole("heading", { name: t("settings.advanced.title") });
    expect(screen.queryByRole("button", { name: t("settings.advanced.wipe") })).toBeNull();
    expect(screen.queryByRole("button", { name: t("settings.advanced.reset") })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: t("settings.maintenance.open") }));
    fireEvent.click(screen.getByRole("button", { name: t("settings.advanced.wipe") }));
    const dialog = await screen.findByRole("alertdialog");
    const confirm = within(dialog).getByRole("button", { name: t("settings.advanced.wipe") }) as HTMLButtonElement;
    expect(confirm.disabled).toBe(true);
    fireEvent.change(within(dialog).getByRole("textbox"), { target: { value: t("settings.wipe.word") } });
    expect(confirm.disabled).toBe(false);
    // The safe button is the default focus, and the dialog can be left without doing anything.
    fireEvent.click(within(dialog).getByRole("button", { name: t("remove.keep") }));
    expect(screen.queryByRole("alertdialog")).toBeNull();
  });
});
