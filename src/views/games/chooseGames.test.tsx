// @vitest-environment jsdom
// ./src/views/games/chooseGames.test.tsx
/**
 * The same checklist pattern where a review lists independent games: "Make room" ticks the big games nobody plays (nothing is ticked until the person
 * ticks it: removing is final) and a removal of several lets a game be unticked before the plan is confirmed (the plan is made again for the rest).
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import { ToastProvider } from "../../components/kit";
import { GamesProvider } from "./GamesContext";
import { MakeRoomView } from "./MakeRoomView";

function Providers({ api, children }: { api: GamesApi; children: ReactNode }) {
  return (
    <GamesApiProvider api={api}>
      <ToastProvider>
        <GamesProvider>{children}</GamesProvider>
      </ToastProvider>
    </GamesApiProvider>
  );
}

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

describe("Make room: tick the games to remove", () => {
  it("starts with nothing ticked, enables the button only when something is ticked, and the plan lists exactly the ticked games; a game can be unticked there", async () => {
    const api = createMockApi({ delayMs: 0 });
    const asked: number[] = [];
    const plan = api.planRemoveMany.bind(api);
    api.planRemoveMany = (card, items, options) => {
      asked.push(items.length);
      return plan(card, items, options);
    };
    render(
      <Providers api={api}>
        <MakeRoomView />
      </Providers>,
    );
    const start = await screen.findByRole("button", { name: t("room.choose.action") });
    const boxes = (await screen.findAllByRole("checkbox")) as HTMLInputElement[];
    expect(boxes.length).toBeGreaterThan(1);
    expect(boxes.every((b) => !b.checked)).toBe(true);
    expect((start as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByText(t("room.choose.nothing"))).toBeTruthy();
    fireEvent.click(boxes[0]);
    fireEvent.click(boxes[1]);
    expect((start as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(start);
    const dialog = await screen.findByRole("dialog", { name: t("remove.flow.many", { count: 2 }) });
    await waitFor(() => expect(asked).toEqual([2]));
    // The review has its own checklist, both ticked; unticking one plans again for the other and the writing stays off until a plan is shown.
    const games = () => within(dialog).getAllByRole("checkbox", { name: /^Remove / }) as HTMLInputElement[];
    await within(dialog).findAllByRole("checkbox", { name: /^Remove / });
    const inside = games();
    expect(inside.map((b) => b.checked)).toEqual([true, true]);
    fireEvent.click(inside[0]);
    await waitFor(() => expect(asked).toEqual([2, 1]));
    expect(games().map((b) => b.checked)).toEqual([false, true]);
    expect(await within(dialog).findByRole("button", { name: t("remove.review", { count: 1 }) })).toBeTruthy();
    // Nothing ticked: no plan, no button, and it says so.
    fireEvent.click(games()[1]);
    expect(await within(dialog).findByText(t("remove.choose.none"))).toBeTruthy();
    expect(within(dialog).queryByRole("button", { name: /^Remove \d+ games?…$/ })).toBeNull();
  });
});
