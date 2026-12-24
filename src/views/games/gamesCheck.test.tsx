// @vitest-environment jsdom
// ./src/views/games/gamesCheck.test.tsx
/**
 * "Check my games" against the mock engine: the Games button, the game menu and the game's panel open the one window; before (what it does, how big, that it only
 * reads) -> running (the shared progress panel, a safe Stop) -> the result (the games that need a look first with their three parts, the quiet list of the good ones,
 * ways forward that only open the existing flows); a stopped check, the three-part error, and the one remembered line on Games, My SD and Card health.
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider, UiErrorException } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import type { MockOptions } from "../../api/mockApi";
import { ToastProvider } from "../../components/kit";
import { NativeBehaviours } from "../../components/native";
import { GamesTile } from "../care/CareGames";
import { requestGamesCheck } from "../../lib/gamesCheckRequest";
import { CardHealthView } from "./CardHealthView";
import { GamesProvider } from "./GamesContext";
import { MyGamesView } from "./MyGamesView";
import { REMEMBER_KEY } from "./gamesCheckModel";

function Providers({ api, children }: { api: GamesApi; children: ReactNode }) {
  return (
    <GamesApiProvider api={api}>
      <ToastProvider>
        <GamesProvider>
          <NativeBehaviours dropSource={null} rememberWindow={false}>
            {children}
          </NativeBehaviours>
        </GamesProvider>
      </ToastProvider>
    </GamesApiProvider>
  );
}

const mock = (options: MockOptions = {}) => createMockApi({ delayMs: 0, ...options });
const MEMORY = `ssm.ui.${REMEMBER_KEY}.v1`;
const filled = () => [...document.querySelectorAll<HTMLElement>(".btn-primary")].map((b) => (b.textContent ?? "").trim());

/** My Games with the callbacks that say where the person was sent. */
function renderGames(api: GamesApi = mock()) {
  const sent = { add: [] as unknown[] };
  render(
    <Providers api={api}>
      <MyGamesView openAdd={(ids) => sent.add.push(ids)} />
    </Providers>,
  );
  return sent;
}

const checkButton = () => screen.findByRole("button", { name: t("gcheck.button") });
const windowOf = (name: string | RegExp) => screen.findByRole("dialog", { name });

beforeEach(() => {
  window.localStorage.clear();
  window.localStorage.setItem("ssm.selectedCard", "card-test");
});
afterEach(cleanup);

describe("the Games screen", () => {
  it("has a quiet Check my games button in the games panel (not a second Add games, not a filled button)", async () => {
    renderGames();
    const button = await checkButton();
    expect(button.className).not.toContain("btn-primary");
    expect(screen.queryByRole("button", { name: t("nav.add") })).toBeNull();
    expect(filled().length).toBeLessThanOrEqual(1);
  });

  it("opens the first window: what it does, that it only reads, how big it is, that card changes wait; Not now closes it without reading anything", async () => {
    const calls: string[] = [];
    const base = mock();
    renderGames({ ...base, checkGames: async (...args) => (calls.push("check"), base.checkGames(...args)) });
    fireEvent.click(await checkButton());
    const dialog = await windowOf(t("gcheck.title", { card: "SWITCHTEST" }));
    const text = dialog.textContent ?? "";
    expect(text).toContain(t("gcheck.before.what"));
    expect(text).toContain(t("gcheck.before.safe"));
    expect(text).toMatch(/\d+ games, about [\d.]+ GB\./);
    expect(text).toMatch(/It takes about \d+ minutes?\./);
    expect(text).toContain(t("gcheck.before.wait"));
    expect(text).not.toMatch(/hash|NCA|SHA/i);
    expect(within(dialog).getByRole("button", { name: t("gcheck.start") }).className).toContain("btn-primary");
    fireEvent.click(within(dialog).getByRole("button", { name: t("gcheck.notNow") }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(calls).toEqual([]);
  });

  it("runs the check with progress (percentage, the game in hand, games done) and ends on a result that puts the games that need a look first", async () => {
    renderGames(mock({ gamesCheckStepMs: 15 }));
    fireEvent.click(await checkButton());
    const dialog = await windowOf(/Check my games/);
    fireEvent.click(within(dialog).getByRole("button", { name: t("gcheck.start") }));
    // Running: the shared panel, the game being read, the count of games and a Stop.
    expect(await within(dialog).findByText(/^Checking /)).toBeTruthy();
    expect(await within(dialog).findByText(/\d+ of 15 games checked/)).toBeTruthy();
    expect(within(dialog).getByRole("button", { name: t("progress.cancel") })).toBeTruthy();
    // The result: one damaged add-on and one game missing a file; the rest are good.
    const summary = await within(dialog).findByRole("heading", { name: /2 games need a look\. Your other games are fine\./ }, { timeout: 5000 });
    expect(summary).toBeTruthy();
    const cards = [...dialog.querySelectorAll<HTMLElement>(".gcheck-game")];
    expect(cards.map((c) => c.getAttribute("data-status"))).toEqual(["damaged", "incomplete"]);
    const first = within(cards[0]);
    expect(first.getByText(t("gcheck.pill.damaged"))).toBeTruthy();
    expect(first.getByText(t("error.what"))).toBeTruthy();
    expect(first.getByText(t("error.safe"))).toBeTruthy();
    expect(first.getByText(t("error.next"))).toBeTruthy();
    // The files that did not match are listed quietly, only when asked for.
    expect(first.queryByText(/^An extra \(/)).toBeNull();
    fireEvent.click(first.getByRole("button", { name: /Files that do not match \(1\)/ }));
    expect(first.getByText(/^An extra \(….{4}\) does not match what it should be, /)).toBeTruthy();
    // The good games are one calm collapsed list.
    expect(within(dialog).getByRole("button", { name: t("gcheck.section.good", { count: 13 }) }).getAttribute("aria-expanded")).toBe("false");
    // Footer: Check again and the one filled Done.
    expect(within(dialog).getByRole("button", { name: t("gcheck.again") }).className).not.toContain("btn-primary");
    expect(within(dialog).getByRole("button", { name: t("common.done") }).className).toContain("btn-primary");
    expect(within(dialog).queryByRole("button", { name: t("progress.cancel") })).toBeNull();
  }, 15_000);

  it("says all good with the count when nothing is wrong, and remembers it for next time", async () => {
    renderGames(mock({ gamesCheck: "good" }));
    fireEvent.click(await checkButton());
    const dialog = await windowOf(/Check my games/);
    fireEvent.click(within(dialog).getByRole("button", { name: t("gcheck.start") }));
    expect(await within(dialog).findByRole("heading", { name: "All 15 games are good." })).toBeTruthy();
    expect(dialog.querySelector(".gcheck-game")).toBeNull();
    const kept = JSON.parse(window.localStorage.getItem(MEMORY) ?? "{}") as Record<string, { overall: string; problemGames: unknown[] }>;
    expect(kept.switchtest).toMatchObject({ overall: "good", problemGames: [] });
    fireEvent.click(within(dialog).getByRole("button", { name: t("common.done") }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(await screen.findByText(/^Games checked just now: all good$/)).toBeTruthy();
  });

  it("opens the existing flows from a damaged game and never acts by itself: Add it again goes to Add games with that game chosen, Remove opens the removal review and the result comes back", async () => {
    const sent = renderGames(mock());
    fireEvent.click(await checkButton());
    let dialog = await windowOf(/Check my games/);
    fireEvent.click(within(dialog).getByRole("button", { name: t("gcheck.start") }));
    await within(dialog).findByRole("heading", { name: /^\d+ games need a look\./ });
    const damaged = dialog.querySelector<HTMLElement>('.gcheck-game[data-status="damaged"]') as HTMLElement;
    const name = within(damaged).getByRole("heading", { level: 3 }).textContent ?? "";
    expect(within(damaged).getByText(t("gcheck.action.note"))).toBeTruthy();
    // Remove this game: the usual removal review opens on top and the result waits behind it.
    fireEvent.click(within(damaged).getByRole("button", { name: t("gcheck.action.remove") }));
    await waitFor(() => expect(screen.queryByRole("dialog", { name: /Check my games/ })).toBeNull());
    const removal = await screen.findByRole("dialog");
    expect(removal.textContent).toContain(name.replace(/\s*Version.*$/, "").split(" ").slice(0, 2).join(" "));
    fireEvent.click(within(removal).getByRole("button", { name: t("drawer.close") }));
    dialog = await windowOf(/Check my games/);
    // Add it again: Add games with that game chosen.
    const again = dialog.querySelector<HTMLElement>('.gcheck-game[data-status="damaged"]') as HTMLElement;
    fireEvent.click(within(again).getByRole("button", { name: t("gcheck.action.add") }));
    expect(sent.add).toHaveLength(1);
    expect(sent.add[0]).toEqual([expect.stringMatching(/^0100/)]);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  }, 15_000);

  it("offers no add or remove buttons for games the app cannot change, and says why in one sentence", async () => {
    window.localStorage.setItem("ssm.selectedCard", "card-main");
    renderGames(mock());
    fireEvent.click(await checkButton());
    const dialog = await windowOf(/Check my games/);
    fireEvent.click(within(dialog).getByRole("button", { name: t("gcheck.start") }));
    await within(dialog).findByRole("heading", { name: /^\d+ games need a look\./ });
    expect(within(dialog).queryByRole("button", { name: t("gcheck.action.add") })).toBeNull();
    expect(within(dialog).queryByRole("button", { name: t("gcheck.action.remove") })).toBeNull();
    expect(within(dialog).getByText(t("gcheck.lookOnly"))).toBeTruthy();
  }, 15_000);

  it("stops cleanly: Stop ends the check, the window says so and that nothing changed, and Check again is the one next step", async () => {
    renderGames(mock({ gamesCheckStepMs: 40 }));
    fireEvent.click(await checkButton());
    const dialog = await windowOf(/Check my games/);
    fireEvent.click(within(dialog).getByRole("button", { name: t("gcheck.start") }));
    fireEvent.click(await within(dialog).findByRole("button", { name: t("progress.cancel") }));
    expect(await within(dialog).findByRole("heading", { name: t("gcheck.stopped.title") })).toBeTruthy();
    expect(dialog.textContent).toContain(t("gcheck.stopped.body"));
    expect(within(dialog).getByRole("button", { name: t("gcheck.again") }).className).toContain("btn-primary");
    expect(window.localStorage.getItem(MEMORY)).toBeNull();
  }, 15_000);

  it("shows an engine failure in the usual three parts with Try again", async () => {
    const base = mock();
    renderGames({ ...base, checkGames: async () => Promise.reject(new UiErrorException({ kind: "card_removed", subject: "SWITCHTEST" })) });
    fireEvent.click(await checkButton());
    const dialog = await windowOf(/Check my games/);
    fireEvent.click(within(dialog).getByRole("button", { name: t("gcheck.start") }));
    expect(await within(dialog).findByText(t("error.card_removed.what", { subject: "SWITCHTEST" }))).toBeTruthy();
    expect(within(dialog).getByText(t("error.card_removed.safe"))).toBeTruthy();
    expect(within(dialog).getByText(t("error.card_removed.next"))).toBeTruthy();
    expect(within(dialog).getByRole("button", { name: t("common.tryAgain") })).toBeTruthy();
  });

  it("is also on a game's menu (Check this game) and in the game's panel (Check this game's files), both for that one game", async () => {
    renderGames(mock({ gamesCheck: "good" }));
    await screen.findByRole("list", { name: t("games.listLabel") });
    fireEvent.change(screen.getByRole("searchbox"), { target: { value: "Skyway Racers" } });
    const open = await screen.findByRole("button", { name: t("games.open", { name: "Skyway Racers" }) });
    fireEvent.contextMenu(open.closest('[role="listitem"]') as HTMLElement, { clientX: 20, clientY: 20 });
    const item = within(screen.getByRole("menu")).getByRole("menuitem", { name: new RegExp(t("gcheck.menu")) });
    fireEvent.click(item);
    const one = await windowOf(t("gcheck.title.game", { name: "Skyway Racers", card: "SWITCHTEST" }));
    expect(one.textContent).toContain(t("gcheck.before.what.game"));
    expect(one.textContent).toMatch(/1 game, about /);
    fireEvent.click(within(one).getByRole("button", { name: t("gcheck.start") }));
    expect(await within(one).findByRole("heading", { name: "Skyway Racers is good." })).toBeTruthy();
    // A check of one game says nothing about the card, so nothing is remembered for it.
    expect(window.localStorage.getItem(MEMORY)).toBeNull();
    fireEvent.click(within(one).getByRole("button", { name: t("common.done") }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

    fireEvent.click(await screen.findByRole("button", { name: t("games.open", { name: "Skyway Racers" }) }));
    const panel = await windowOf("Skyway Racers");
    fireEvent.click(within(panel).getByRole("button", { name: new RegExp(t("gcheck.drawer")) }));
    expect(await windowOf(t("gcheck.title.game", { name: "Skyway Racers", card: "SWITCHTEST" }))).toBeTruthy();
    expect(screen.queryByRole("dialog", { name: "Skyway Racers" })).toBeNull();
  }, 15_000);

  it("opens the first window when the command palette asked for it (before or after the screen is shown), and reads nothing until Start", async () => {
    const calls: string[] = [];
    const base = mock();
    const api: GamesApi = { ...base, checkGames: async (...args) => (calls.push("check"), base.checkGames(...args)) };
    requestGamesCheck();
    renderGames(api);
    expect(await windowOf(/Check my games/)).toBeTruthy();
    expect(calls).toEqual([]);
    fireEvent.click(screen.getByRole("button", { name: t("gcheck.notNow") }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    act(() => requestGamesCheck());
    expect(await windowOf(/Check my games/)).toBeTruthy();
    expect(calls).toEqual([]);
  });
});

describe("the remembered line", () => {
  const remember = (overall: "good" | "problem", problems: number, daysAgo = 3) =>
    window.localStorage.setItem(
      MEMORY,
      JSON.stringify({
        switchtest: {
          checkedAt: new Date(Date.now() - daysAgo * 86_400_000).toISOString(),
          overall,
          totals: { games: 15, good: 15 - problems, damaged: problems, incomplete: 0, unreadable: 0, archived: 0, notChecked: 0, files: 0, bytes: 0 },
          problemGames: Array.from({ length: problems }, (_, i) => ({ applicationId: `0100${i}`, name: `G${i}`, status: "damaged" })),
        },
      }),
    );

  it("is on the Games panel, in one quiet line, and never nags a card that was never checked", async () => {
    renderGames();
    await checkButton();
    expect(screen.queryByText(/^Games checked/)).toBeNull();
    cleanup();
    remember("problem", 2);
    renderGames();
    expect(await screen.findByText("Games checked 3 days ago: 2 games had damaged or missing files")).toBeTruthy();
  });

  it("is on My SD's games tile", async () => {
    const api = mock();
    remember("good", 0);
    render(
      <Providers api={api}>
        <GamesTile cardRef="card:SWITCHTEST" cardId="card-test" openGames={() => undefined} openLibrary={() => undefined} />
      </Providers>,
    );
    expect(await screen.findByText("Games checked 3 days ago: all good")).toBeTruthy();
    cleanup();
    window.localStorage.clear();
    render(
      <Providers api={api}>
        <GamesTile cardRef="card:SWITCHTEST" cardId="card-test" openGames={() => undefined} openLibrary={() => undefined} />
      </Providers>,
    );
    await screen.findByRole("heading", { name: t("care.group.games") });
    expect(screen.queryByText(/^Games checked/)).toBeNull();
  });

  describe("on Card health", () => {
    const unchecked = { id: "not_hashed:0", code: "not_hashed", title: "Whether a game file is damaged", whatHappened: "The app did not read every game file.", stillSafe: "Nothing is known to be wrong.", whatToDo: "Use Check my games." };
    const withUnchecked = (): GamesApi => {
      const base = mock();
      return { ...base, cardHealth: async (id) => ({ ...(await base.cardHealth(id)), unchecked: [unchecked] }) };
    };

    it("gives the 'could not check' item for game files a real button that opens the same window, and adds a calm line when the last check was all good", async () => {
      remember("good", 0);
      render(
        <Providers api={withUnchecked()}>
          <CardHealthView />
        </Providers>,
      );
      const item = (await screen.findByRole("heading", { name: unchecked.title })).closest("li") as HTMLElement;
      expect(within(item).getByText("Games checked 3 days ago: all good")).toBeTruthy();
      expect(await screen.findByRole("heading", { name: t("gcheck.health.good") })).toBeTruthy();
      fireEvent.click(within(item).getByRole("button", { name: t("gcheck.health.button") }));
      const dialog = await windowOf(t("gcheck.title", { card: "SWITCHTEST" }));
      expect(dialog.textContent).toContain(t("gcheck.before.what"));
    });

    it("has the button and no remembered line for a card that was never checked, and no button for the other checks that could not run", async () => {
      const base = mock();
      const other = { ...unchecked, id: "x:1", code: "no_emummc", title: "Another check" };
      render(
        <Providers api={{ ...base, cardHealth: async (id) => ({ ...(await base.cardHealth(id)), unchecked: [unchecked, other] }) }}>
          <CardHealthView />
        </Providers>,
      );
      const item = (await screen.findByRole("heading", { name: unchecked.title })).closest("li") as HTMLElement;
      expect(within(item).getByRole("button", { name: t("gcheck.health.button") })).toBeTruthy();
      expect(screen.queryByText(/^Games checked/)).toBeNull();
      expect(screen.queryByRole("heading", { name: t("gcheck.health.good") })).toBeNull();
      const second = screen.getByRole("heading", { name: "Another check" }).closest("li") as HTMLElement;
      expect(within(second).queryByRole("button")).toBeNull();
    });
  });
});
