// @vitest-environment jsdom
// ./src/views/games/actionBars.test.tsx
/**
 * One grammar for action bars (docs/UX.md 8.3): a bar has at most ONE filled button, on the right; the other choices are outlined buttons (never plain text)
 * grouped on the left; and every button of a bar and every field of a toolbar row has the same height, set by the stylesheet. jsdom has no layout,
 * so the heights are checked where they are decided: the rendered classes here, and the rules that give each class its height in styles.test.ts.
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { GamesApiProvider } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import type { MockOptions } from "../../api/mockApi";
import { ToastProvider } from "../../components/kit";
import { AddGamesView } from "./AddGamesView";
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

beforeEach(() => {
  window.localStorage.clear();
  window.localStorage.setItem("ssm.selectedCard", "card-test");
});
afterEach(cleanup);

describe("an action bar", () => {
  const cases: Array<[string, MockOptions]> = [
    ["every folder looked through", {}],
    ["a folder never looked through", { libraryUnscannedFolders: ["Old downloads"] }],
  ];
  for (const [label, options] of cases) {
    it(`Add games, Where from (${label}): at most one filled button, on the right; the others outlined and grouped on the left`, async () => {
      render(
        <Providers api={createMockApi({ delayMs: 0, ...options })}>
          <AddGamesView openGames={() => undefined} />
        </Providers>,
      );
      await screen.findByText("Where are your games?");
      const bar = document.querySelector<HTMLElement>(".add-where-footer");
      expect(bar).not.toBeNull();
      const buttons = [...(bar as HTMLElement).querySelectorAll("button")];
      expect(buttons.length).toBeGreaterThanOrEqual(2);
      expect(bar?.querySelectorAll(".btn-primary").length).toBeLessThanOrEqual(1);
      // A choice in a bar has a visible edge: never the text-only looks (those are for a link inside a sentence).
      for (const b of buttons) expect(b.className, b.textContent ?? "").toMatch(/\bbtn-(primary|secondary)\b/);
      for (const b of buttons) expect(b.className).not.toMatch(/btn-(ghost|quiet|sm)\b/);
      // Grouped: every outlined button is in the left group, the filled one is in the right group, and the left group comes first.
      const left = bar?.querySelector(".bar-secondary");
      const right = bar?.querySelector(".bar-primary");
      expect(left).not.toBeNull();
      for (const b of left?.querySelectorAll("button") ?? []) expect(b.className).toContain("btn-secondary");
      for (const b of right?.querySelectorAll("button") ?? []) expect(b.className).toContain("btn-primary");
      if (right) expect(left?.compareDocumentPosition(right)).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
    });
  }

  it("Folders: each folder row has its state in one badge column and its one next step and menu in the actions column, lined up row to row", async () => {
    render(
      <Providers api={createMockApi({ delayMs: 0, libraryUnscannedFolders: ["Old downloads"] })}>
        <AddGamesView openGames={() => undefined} />
      </Providers>,
    );
    await screen.findByText("Old downloads");
    const rows = [...document.querySelectorAll(".fm-row")];
    expect(rows.length).toBeGreaterThanOrEqual(2);
    for (const row of rows) {
      expect(row.querySelectorAll(":scope > .fm-badges")).toHaveLength(1);
      const actions = row.querySelectorAll(":scope > .fm-actions");
      expect(actions).toHaveLength(1);
      // One visible next step (an outlined button) and the menu button, nothing else.
      expect(actions[0].querySelectorAll(":scope > .btn-secondary")).toHaveLength(1);
      expect(actions[0].querySelectorAll("button").length).toBe(2);
    }
  });
});
