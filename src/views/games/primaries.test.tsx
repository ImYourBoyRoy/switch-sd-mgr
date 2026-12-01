// @vitest-environment jsdom
// ./src/views/games/primaries.test.tsx
/**
 * "No screen has two primaries" (docs/UX.md 8.3), swept across every game screen and the states that put a second filled button beside the first:
 * a screen section has one next step, and Look again, Choose games and the rest are secondary whenever a better button is on the page.
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { act, cleanup, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { GamesApiProvider } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import type { MockOptions } from "../../api/mockApi";
import { ToastProvider } from "../../components/kit";
import { GAME_TABS, GamesRoutes } from "./GamesShell";
import type { GameTab } from "./GamesShell";
import { GAMES_VIEWS, GamesWorkspace } from "./GamesWorkspace";
import type { GamesView } from "./GamesWorkspace";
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

const settle = () => act(() => new Promise<void>((resolve) => setTimeout(resolve, 400)));
const filled = () => [...document.querySelectorAll<HTMLElement>(".btn-primary")].map((b) => (b.textContent ?? "").trim());

async function show(tab: GameTab, card: string, options: MockOptions = {}) {
  window.localStorage.setItem("ssm.selectedCard", card);
  render(
    <Providers api={createMockApi({ delayMs: 0, extraCards: true, ...options })}>
      <GamesRoutes tab={tab} setTab={() => undefined} />
    </Providers>,
  );
  await screen.findByRole("heading", { level: 1 });
  await settle();
}

/** One tab of the Games workspace (the routes always open the first). */
async function showGames(view: GamesView, card: string, options: MockOptions = {}) {
  window.localStorage.setItem("ssm.selectedCard", card);
  render(
    <Providers api={createMockApi({ delayMs: 0, extraCards: true, ...options })}>
      <GamesWorkspace view={view} setView={() => undefined} preselected={[]} setPreselected={() => undefined} />
    </Providers>,
  );
  await screen.findByRole("heading", { level: 1 });
  await settle();
}

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

describe("one filled button per screen", () => {
  for (const tab of GAME_TABS) {
    it(`${tab}: at most one btn-primary on the test card`, async () => {
      await show(tab, "card-test");
      expect(filled().length, `${tab}: ${filled().join(" | ")}`).toBeLessThanOrEqual(1);
    }, 10_000);
  }

  it("My SD, whatever the card: a card that is behind has the hero's button, and every other state has Look again as the one next step", async () => {
    await show("mysd", "card-test");
    expect(filled()).toEqual(["Update all 3"]);
    cleanup();
    await show("mysd", "card-test", { careScenario: "current" });
    expect(filled()).toEqual(["Look again"]);
    cleanup();
    await show("mysd", "card-blank");
    expect(filled()).toEqual(["Look again"]);
    cleanup();
    await show("mysd", "card-main");
    expect(filled()).toEqual(["Look again"]);
  }, 20_000);

  for (const { id } of GAMES_VIEWS) {
    it(`Games, ${id} tab: one h1, at most one btn-primary`, async () => {
      await showGames(id, "card-test");
      expect(document.querySelectorAll("h1")).toHaveLength(1);
      expect(filled().length, `${id}: ${filled().join(" | ")}`).toBeLessThanOrEqual(1);
    }, 10_000);
  }

  it("the Game library with nothing found has one Look button, not one in the header and one in the empty state", async () => {
    await showGames("folders", "card-test", { libraryScanned: false });
    expect(filled().length).toBeLessThanOrEqual(1);
  }, 10_000);

  it("Homebrew: a card that is behind has the one 'Update' button, and every other state has Look again", async () => {
    await show("homebrew", "card-test");
    expect(filled()).toEqual(["Update 3 things"]);
    cleanup();
    await show("homebrew", "card-test", { careScenario: "current" });
    expect(filled()).toEqual(["Look again"]);
    cleanup();
    await show("homebrew", "card-main");
    expect(filled()).toEqual(["Look again"]);
  }, 30_000);

  it("System software: Read it is the one filled button until the card's version is read, then Update; Look again when there is nothing to do", async () => {
    // Not read yet: reading (it changes nothing) is the one next step, on every card that can be read, the main card included.
    await show("system", "card-test");
    expect(filled()).toEqual(["Read it"]);
    cleanup();
    await show("system", "card-test", { careEmummc: false });
    expect(filled()).toEqual(["Read it"]);
    cleanup();
    await show("system", "card-main");
    expect(filled()).toEqual(["Read it"]);
    cleanup();
    await show("system", "card-blank");
    expect(filled()).toEqual(["Look again"]);
  }, 30_000);
});
