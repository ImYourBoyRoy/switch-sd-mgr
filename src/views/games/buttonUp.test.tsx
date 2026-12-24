// @vitest-environment jsdom
// ./src/views/games/buttonUp.test.tsx
/**
 * The dead ends and wrong words found when the game screens were read against the contract (docs/PRODUCT_DESIGN.md): buttons that say what they do to
 * what they do it to (extras are never "games"), a Try again that tries again, a button that cannot work says why, and an empty list has a next step.
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider, UiErrorException } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import type { MockOptions } from "../../api/mockApi";
import { ToastProvider } from "../../components/kit";
import { CardHealthView } from "./CardHealthView";
import { GamesProvider } from "./GamesContext";
import { MyGamesView } from "./MyGamesView";
import { QueueView } from "./QueueView";

function Providers({ api, children }: { api: GamesApi; children: ReactNode }) {
  return (
    <GamesApiProvider api={api}>
      <ToastProvider>
        <GamesProvider>{children}</GamesProvider>
      </ToastProvider>
    </GamesApiProvider>
  );
}

const mock = (options: MockOptions = {}) => createMockApi({ delayMs: 0, ...options });

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

async function openGame(name: string): Promise<HTMLElement> {
  await screen.findByRole("list", { name: t("games.listLabel") });
  fireEvent.change(screen.getByRole("searchbox"), { target: { value: name } });
  fireEvent.click(await screen.findByRole("button", { name: t("games.open", { name }) }));
  return screen.findByRole("dialog", { name });
}

describe("removing parts of a game says parts, never games", () => {
  it("names the extras on the review button, on the confirm button and on the done screen", async () => {
    const api = mock();
    render(
      <Providers api={api}>
        <MyGamesView openAdd={() => undefined} />
      </Providers>,
    );
    const drawer = await openGame("Kart Kingdom Deluxe");
    fireEvent.click(within(drawer).getByRole("checkbox", { name: t("extras.select", { name: "Beach Cup" }) }));
    fireEvent.click(within(drawer).getByRole("checkbox", { name: t("extras.select", { name: "Extra 3 (…5003)" }) }));
    fireEvent.click(within(drawer).getByRole("button", { name: t("extras.removeSelected", { count: 2 }) }));
    const flow = await screen.findByRole("dialog", { name: t("remove.flow.one") });
    const what = t("plan.parts.extras", { count: 2 });
    fireEvent.click(await within(flow).findByRole("button", { name: t("remove.review.parts", { what }) }));
    const confirm = await screen.findByRole("alertdialog");
    fireEvent.click(within(confirm).getByRole("button", { name: t("remove.delete.parts", { what }) }));
    const done = await screen.findByRole("dialog", { name: t("remove.flow.one") });
    await within(done).findByText(t("remove.done.parts", { what, names: "Kart Kingdom Deluxe" }), undefined, { timeout: 3000 });
    expect(within(done).getByText(t("remove.done.final.parts"))).toBeTruthy();
    expect(done.textContent).not.toContain(t("remove.done", { names: "Kart Kingdom Deluxe" }));
  });

  it("warns, before the plan, that ticked archived extras can hold the whole removal back", async () => {
    render(
      <Providers api={mock()}>
        <MyGamesView openAdd={() => undefined} />
      </Providers>,
    );
    const drawer = await openGame("Legend of the Long Road");
    const section = within(drawer).getByRole("heading", { name: /^99 extras, / }).closest("section") as HTMLElement;
    expect(within(section).queryByText(/archived: their files are already gone/)).toBeNull();
    fireEvent.click(within(section).getByRole("button", { name: t("extras.filter.archived", { count: 3 }) }));
    await waitFor(() => expect(within(section).getAllByRole("listitem")).toHaveLength(3));
    fireEvent.click(within(section).getByRole("checkbox", { name: t("extras.selectAll", { count: 3 }) }));
    expect(within(section).getByText(t("extras.selected.archived", { count: 3 }))).toBeTruthy();
  });
});

describe("Finish or undo a move", () => {
  it("Try again reads the two ways out again instead of closing the window", async () => {
    const base = mock();
    let calls = 0;
    const api: GamesApi = {
      ...base,
      planMoveRepair: async (...args) => {
        calls += 1;
        if (calls === 1) throw new UiErrorException({ kind: "card_removed", subject: "SWITCHTEST" });
        return base.planMoveRepair(...args);
      },
    };
    render(
      <Providers api={api}>
        <CardHealthView />
      </Providers>,
    );
    fireEvent.click(await screen.findByRole("button", { name: t("repair.button") }));
    const flow = await screen.findByRole("dialog", { name: t("repair.title") });
    fireEvent.click(await within(flow).findByRole("button", { name: t("common.tryAgain") }));
    expect(await within(await screen.findByRole("dialog", { name: t("repair.title") })).findByRole("radio", { name: new RegExp(t("repair.choice.keep-on-card")) })).toBeTruthy();
    expect(calls).toBe(2);
  });
});

describe("Waiting list on a look-only card", () => {
  it("says why the button is off and what to do, instead of a button that does nothing", async () => {
    const base = mock();
    const api: GamesApi = { ...base, listCards: async () => (await base.listCards()).filter((c) => c.id === "card-main") };
    render(
      <Providers api={api}>
        <QueueView />
      </Providers>,
    );
    expect(await screen.findByText(t("queue.lookOnly"))).toBeTruthy();
    expect((screen.getByRole("button", { name: t("queue.retry") }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("a card the app may change has no such note", async () => {
    render(
      <Providers api={mock()}>
        <QueueView />
      </Providers>,
    );
    await screen.findByRole("button", { name: t("queue.retry") });
    expect(screen.queryByText(t("queue.lookOnly"))).toBeNull();
  });
});

describe("My Games with nothing installed but archived games", () => {
  it("offers a button that says what it shows", async () => {
    const base = mock();
    const api: GamesApi = { ...base, listGames: async (...args) => (await base.listGames(...args)).filter((g) => g.archived === true) };
    render(
      <Providers api={api}>
        <MyGamesView openAdd={() => undefined} />
      </Providers>,
    );
    fireEvent.click(await screen.findByRole("button", { name: t("games.archived.none.action") }));
    expect(await screen.findByText(t("games.archived.intro"))).toBeTruthy();
  });
});
