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
    expect(filled()).toEqual(["Make this card current"]);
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

  it("the Game library with nothing found has one Look button, not one in the header and one in the empty state", async () => {
    await show("library", "card-test", { libraryScanned: false });
    expect(filled().length).toBeLessThanOrEqual(1);
  }, 10_000);
});
