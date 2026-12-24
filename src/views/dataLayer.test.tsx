// @vitest-environment jsdom
// ./src/views/dataLayer.test.tsx
/**
 * The shared data layer, through the whole app against the mock engine with its calls counted: walking between screens and between the Games tabs asks the engine nothing
 * again, a change to the games forgets only what it affects, and the person's own buttons (Look again, Check again) read once. Counts are engine calls (after the store).
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { t } from "../i18n";
import { GamesApiProvider } from "../api/gamesApi";
import { countCalls } from "../api/callCount";
import type { CallCounter } from "../api/callCount";
import { createMockApi } from "../api/mockApi";
import { installDevTauriShim } from "../api/devTauriShim";
import { ToastProvider } from "../components/kit";
import { GamesProvider } from "./games/GamesContext";
import App from "../App";

installDevTauriShim();

const engine = () => countCalls(createMockApi({ delayMs: 0, extraCards: true, helperInstalled: false }));
function shell(counter: CallCounter, cache = true) {
  return render(
    <GamesApiProvider api={counter.api} cache={cache}>
      <ToastProvider>
        <GamesProvider>
          <App />
        </GamesProvider>
      </ToastProvider>
    </GamesApiProvider>,
  );
}
const nav = () => within(screen.getByRole("navigation", { name: t("nav.main") }));
const go = (name: string) => fireEvent.click(nav().getByRole("button", { name: new RegExp(`^${name}`) }));
const tab = (name: string) => {
  // The two views are tabs; Add games and Update my games are buttons in the page bar.
  const task = name === t("games.view.add") || name === t("games.view.update");
  fireEvent.click(screen.getByRole(task ? "button" : "tab", { name: new RegExp(`^${name}`) }));
};
/** Engine calls, leaving out the pictures (each is read once by the engine's own picture cache and by the screens' own memory, whatever the store does). */
const asked = (counter: CallCounter) => counter.total() - (counter.calls.iconGet ?? 0) - (counter.calls.libraryIcon ?? 0);
const settle = () => act(async () => void (await new Promise((resolve) => setTimeout(resolve, 100))));

beforeEach(() => {
  window.localStorage.clear();
  window.localStorage.setItem("ssm.selectedCard", "card-test");
});
afterEach(cleanup);

/** My SD, Homebrew, the four Games tabs and back to My SD: the walk the owner complained about. */
async function walk(counter: CallCounter) {
  await screen.findByRole("heading", { level: 3, name: t("care.group.startup") });
  await settle();
  const steps: Record<string, number> = { mySd: asked(counter) };
  go("Homebrew");
  await screen.findByRole("heading", { name: t("homebrew.title") });
  await settle();
  steps.homebrew = asked(counter);
  go("Games");
  await screen.findByRole("tab", { name: new RegExp(`^${t("games.view.card")}`) });
  await screen.findByRole("list", { name: t("games.listLabel") });
  await settle();
  steps.gamesCard = asked(counter);
  tab(t("games.view.folders"));
  await settle();
  tab(t("games.view.add"));
  await settle();
  tab(t("games.view.update"));
  await settle();
  steps.gamesTabs = asked(counter);
  tab(t("games.view.card"));
  await screen.findByRole("list", { name: t("games.listLabel") });
  await settle();
  steps.gamesBack = asked(counter);
  // The update plan is the heaviest read (it looks through the folders): opening that tab a second time must not plan again.
  tab(t("games.view.update"));
  await settle();
  tab(t("games.view.card"));
  await screen.findByRole("list", { name: t("games.listLabel") });
  await settle();
  steps.updateTabAgain = asked(counter);
  go("My SD");
  await screen.findByRole("heading", { level: 3, name: t("care.group.startup") });
  await settle();
  steps.mySdAgain = asked(counter);
  return steps;
}

describe("walking between screens", () => {
  it("reads the card once for My SD, Homebrew and back, and the games once for every Games tab", async () => {
    const counter = engine();
    shell(counter);
    const steps = await walk(counter);
    // The care status of the card is two reads for the whole walk (the look, then the firmware, which My SD reads by itself and the store keeps); the games list is one; the library folders are one; the update plan is one.
    expect(counter.calls.careStatus).toBe(2);
    expect(counter.calls.listGames).toBe(1);
    expect(counter.calls.libraryFolders ?? 0).toBeLessThanOrEqual(1);
    expect(counter.calls.planUpdates).toBe(1);
    expect(counter.calls.cardGames).toBe(1);
    // Going back to My SD and back to the card's games asked the engine nothing at all.
    expect(steps.gamesBack).toBe(steps.gamesTabs);
    expect(steps.updateTabAgain).toBe(steps.gamesBack);
    expect(steps.mySdAgain).toBe(steps.updateTabAgain);
    // eslint-disable-next-line no-console
    console.info("engine calls, with the shared store:", JSON.stringify(steps), JSON.stringify(counter.calls));
  });

  it("is the same walk that asked the engine again at every screen before (the bare engine, for the numbers)", async () => {
    const counter = engine();
    shell(counter, false);
    const steps = await walk(counter);
    expect(counter.calls.careStatus).toBeGreaterThan(1);
    expect(counter.calls.planUpdates).toBe(2);
    // eslint-disable-next-line no-console
    console.info("engine calls, without the shared store:", JSON.stringify(steps), JSON.stringify(counter.calls));
  });
});

describe("a change to the games", () => {
  it("forgets the games and what hangs on them, and not the card's care status or the library", async () => {
    const counter = engine();
    shell(counter);
    await walk(counter);
    const before = { ...counter.calls };
    // One game moved (the same flow a person uses): open it, review, confirm.
    go("Games");
    fireEvent.change(await screen.findByRole("searchbox"), { target: { value: "Pocket Quest" } });
    await waitFor(() => expect(screen.getAllByRole("listitem")).toHaveLength(1));
    fireEvent.click(screen.getByRole("button", { name: t("games.open", { name: "Pocket Quest Heroes" }) }));
    const drawer = await screen.findByRole("dialog", { name: "Pocket Quest Heroes" });
    const move = within(drawer).getByRole("button", { name: /^Move to / });
    const label = move.textContent ?? "";
    fireEvent.click(move);
    const flow = await screen.findByRole("dialog", { name: label });
    await within(flow).findByText(/This moves Pocket Quest Heroes/);
    fireEvent.click(within(flow).getByRole("button", { name: t("plan.confirm.move", { name: "Pocket Quest Heroes" }) }));
    await within(await screen.findByRole("dialog", { name: label })).findByRole("button", { name: t("move.back") }, { timeout: 3000 });
    await settle();
    const after = counter.calls;
    // The games were read again (once), because they changed; the care status, the library and the folders were not.
    expect((after.listGames ?? 0) - (before.listGames ?? 0)).toBe(1);
    expect(after.careStatus).toBe(before.careStatus);
    expect(after.libraryFolders ?? 0).toBe(before.libraryFolders ?? 0);
    expect(after.cardGames).toBe(before.cardGames);
    // eslint-disable-next-line no-console
    console.info("engine calls added by one game move:", JSON.stringify(Object.fromEntries(Object.entries(after).map(([k, v]) => [k, v - (before[k] ?? 0)]).filter(([, v]) => (v as number) > 0))));
  });
});

describe("the person's own buttons", () => {
  it("Look again reads the card once more (and asks the online sources), and nothing else moves", async () => {
    const counter = engine();
    const asked: boolean[] = [];
    const inner = counter.api.careStatus;
    counter.api.careStatus = (request, onProgress) => {
      asked.push(request.refresh === true);
      return inner(request, onProgress);
    };
    shell(counter);
    await screen.findByRole("heading", { level: 3, name: t("care.group.startup") });
    go("Homebrew");
    await screen.findByRole("heading", { name: t("homebrew.title") });
    await settle();
    // Two screens, two reads (the look, then the firmware, which My SD reads by itself), and neither asked the network.
    expect(asked).toEqual([false, false]);
    fireEvent.click(screen.getByRole("button", { name: t("care.lookAgain") }));
    await waitFor(() => expect(asked).toEqual([false, false, true]));
    go("My SD");
    await settle();
    // My SD shows what Look again found, without reading the card again.
    expect(asked).toEqual([false, false, true]);
  });
});
