// @vitest-environment jsdom
// ./src/views/games/gamesCoherence.test.tsx
/**
 * The Games section as one product: every tab leaves a next step, a button that sends the person to another tab keeps the keyboard in the new tab, a
 * card the app may not change is explained once in the engine's words (never as a disabled button with no reason), the first screen answers "Look again",
 * and the card's health chip is the way to Card health.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { useState } from "react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import type { MockOptions } from "../../api/mockApi";
import type { CardGames } from "../../api/types";
import { ToastProvider } from "../../components/kit";
import { CardHealthView } from "./CardHealthView";
import { CardSwitcher } from "./CardSwitcher";
import { GameLibraryView } from "./GameLibraryView";
import { GamesProvider } from "./GamesContext";
import { GamesWorkspace } from "./GamesWorkspace";
import type { GamesView } from "./GamesWorkspace";
import { MakeRoomView } from "./MakeRoomView";
import { NamesDbLine } from "./NamesDbPanel";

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

const mock = (options: MockOptions = {}) => createMockApi({ delayMs: 0, extraCards: true, ...options });
const mount = (api: GamesApi, first: GamesView = "card") =>
  render(
    <Providers api={api}>
      <Host first={first} />
    </Providers>,
  );
const TASKS = ["games.view.add", "games.view.update"];
const tab = (key: Parameters<typeof t>[0]) => screen.findByRole(TASKS.includes(key) ? "button" : "tab", { name: new RegExp(`^${t(key)}`) });
const pick = (id: string) => window.localStorage.setItem("ssm.selectedCard", id);

/** A card whose games are in the console's own storage, with the engine's own three parts and no way to add to it either. */
const cannotAdd: CardGames = { home: "unknown", canList: true, canChange: false, canInstall: false, emummcUsable: false, why: { whatHappened: "The app could not tell where the games on this card live.", stillSafe: "Nothing was changed, and nothing on the card was touched.", whatToDo: "Put the card in the console, install a game, then look again." }, sysnandFiles: 0, sysnandBytes: 0, keysSource: null, consoleFingerprint: null };

beforeEach(() => {
  window.localStorage.clear();
  pick("card-test");
});
afterEach(cleanup);

describe("tabs and where buttons lead", () => {
  it("never leaves the tab row with nothing selected: Update my games on a card whose games the app cannot change lands on On your card", async () => {
    pick("card-switch2");
    mount(mock({ switch2Card: true }), "update");
    const card = await tab("games.view.card");
    await waitFor(() => expect(card.getAttribute("aria-selected")).toBe("true"));
    expect(card.tabIndex).toBe(0);
    expect(screen.queryByRole("button", { name: new RegExp(`^${t("games.view.update")}`) })).toBeNull();
  });

  it("moves the keyboard to the new tab when a button inside a tab sends the person there (it would otherwise fall to the top of the page)", async () => {
    mount(mock());
    // The button inside the card's own panel (the ones in the page bar keep the focus where they are, because they are still on screen). The panel's duplicate Add games
    // button became Check my games (2026-12-23), so the button that sends the person elsewhere is the panel's Update games.
    const update = await within(document.getElementById("games-panel") as HTMLElement).findByRole("button", { name: /^Update \d+ games?$/ });
    await waitFor(() => expect((update as HTMLButtonElement).disabled).toBe(false));
    update.focus();
    fireEvent.click(update);
    expect(await screen.findByRole("heading", { level: 2, name: t("update.title") })).toBeTruthy();
    expect(document.activeElement?.id).toBe("games-panel");
  });

  it("keeps the focus on the tab when a tab itself is pressed, and Home and End jump to the first and last view", async () => {
    mount(mock());
    const first = await tab("games.view.card");
    first.focus();
    fireEvent.keyDown(first, { key: "End" });
    const last = await tab("games.view.folders");
    expect(last.getAttribute("aria-selected")).toBe("true");
    expect(document.activeElement).toBe(last);
    fireEvent.keyDown(last, { key: "Home" });
    await waitFor(() => expect(first.getAttribute("aria-selected")).toBe("true"));
    expect(document.activeElement).toBe(first);
  });

  it("Add games on a card the app cannot add to says why in the engine's words and offers the way on, never a page with nothing on it", async () => {
    pick("card-switch2");
    const api = mock({ switch2Card: true });
    api.cardGames = async () => cannotAdd;
    mount(api, "add");
    expect(await screen.findByText(cannotAdd.why!.whatHappened)).toBeTruthy();
    expect(screen.getByText(new RegExp(cannotAdd.why!.whatToDo))).toBeTruthy();
    // The note never claims where the games live when the engine could not tell.
    expect(screen.queryByText(t("games.sysnand.title"))).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: t("games.view.folders") }));
    expect(await screen.findByRole("heading", { level: 2, name: t("library.title") })).toBeTruthy();
  });
});

describe("the first screen", () => {
  it("answers Look again out loud and offers the game folders, which need no card", async () => {
    const api = mock();
    api.listCards = async () => [];
    mount(api, "card");
    const look = await screen.findByRole("button", { name: t("onboarding.refresh") });
    fireEvent.click(look);
    expect(await screen.findByText(t("onboarding.none"))).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("onboarding.folders") }));
    expect(await screen.findByRole("heading", { level: 2, name: t("library.title") })).toBeTruthy();
  });
});

describe("a card the app only looks at", () => {
  it("is explained once on the games, in three plain parts: what happened, what is still safe, what to do", async () => {
    pick("card-main");
    mount(mock());
    const note = await screen.findByRole("note", { name: t("card.switcher.lookOnly") });
    expect(note.textContent).toContain(t("card.protected.main"));
    expect(note.textContent).toContain(t("games.lookOnly.safe"));
    expect(note.textContent).toContain(t("games.lookOnly.next"));
  });

  it("is explained on Update my games instead of planning updates that cannot be applied", async () => {
    pick("card-main");
    const api = mock();
    const plan = vi.spyOn(api, "planUpdates");
    mount(api, "update");
    expect(await screen.findByRole("note", { name: t("card.switcher.lookOnly") })).toBeTruthy();
    expect(screen.queryByRole("button", { name: t("update.run") })).toBeNull();
    expect(plan).not.toHaveBeenCalled();
  });

  it("shows Make room's space and biggest games with no tick boxes, no Remove button and the same note", async () => {
    pick("card-main");
    render(
      <Providers api={mock()}>
        <MakeRoomView />
      </Providers>,
    );
    expect(await screen.findByRole("note", { name: t("card.switcher.lookOnly") })).toBeTruthy();
    expect(await screen.findByRole("heading", { name: t("room.biggest") })).toBeTruthy();
    expect(screen.queryAllByRole("checkbox")).toHaveLength(0);
    expect(screen.queryByRole("button", { name: t("room.rail.action") })).toBeNull();
    // The games are on the card (or both), never "On the console" by default.
    expect(document.querySelector(".room-fact-sub")?.textContent).not.toBe("");
  });

  it("tells Card health's reader why no fix is offered", async () => {
    pick("card-main");
    render(
      <Providers api={mock()}>
        <CardHealthView />
      </Providers>,
    );
    expect(await screen.findByRole("note", { name: t("card.switcher.lookOnly") })).toBeTruthy();
  });
});

describe("Choose games in the folders", () => {
  const withGames = async (api: GamesApi) => {
    render(
      <Providers api={api}>
        <GameLibraryView openAdd={() => undefined} />
      </Providers>,
    );
    return (await screen.findByRole("button", { name: t("library.choose") })) as HTMLButtonElement;
  };

  it("is off with the engine's words when the card's games cannot be added to, and says why for a screen reader too", async () => {
    pick("card-switch2");
    const api = mock({ switch2Card: true, libraryGames: 24 });
    api.cardGames = async () => cannotAdd;
    const choose = await withGames(api);
    await waitFor(() => expect(choose.disabled).toBe(true));
    const why = `${cannotAdd.why!.whatHappened} ${cannotAdd.why!.whatToDo}`;
    expect(choose.title).toBe(why);
    expect(document.getElementById(choose.getAttribute("aria-describedby") ?? "")?.textContent).toBe(why);
  });

  it("is off on a look-only card with that card's name, and on when the card can be changed", async () => {
    pick("card-main");
    const off = await withGames(mock({ libraryGames: 24 }));
    await waitFor(() => expect(off.title).toBe(t("library.choose.lookOnly", { name: "SWITCH SD" })));
    expect(off.disabled).toBe(true);
    cleanup();
    pick("card-test");
    const on = await withGames(mock({ libraryGames: 24 }));
    await waitFor(() => expect(on.disabled).toBe(false));
    expect(on.title).toBe("");
  });
});

describe("the card's health chip", () => {
  it("is a button to Card health, so 'Not checked yet' always has a next step", async () => {
    const api = mock();
    const open = vi.fn();
    render(
      <Providers api={api}>
        <CardSwitcher openHealth={open} />
      </Providers>,
    );
    const chip = await screen.findByRole("button", { name: t("card.health.open", { state: t("card.health.ok") }) });
    fireEvent.click(chip);
    expect(open).toHaveBeenCalledTimes(1);
  });

  it("stays a plain chip where there is nowhere to go (the older sidebar-free uses)", async () => {
    render(
      <Providers api={mock()}>
        <CardSwitcher />
      </Providers>,
    );
    expect(await screen.findByText(t("card.health.ok"))).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Open Card health/ })).toBeNull();
  });
});

describe("the Game names line", () => {
  it("has a name for its button that says what it updates, and answers when the look fails outright", async () => {
    const api = mock();
    let first = true;
    const real = api.namesDbUpdate;
    // The start-up look answers normally; the one the person asks for fails outright.
    api.namesDbUpdate = async (options) => {
      if (first) {
        first = false;
        return real(options);
      }
      throw new Error("no network");
    };
    render(
      <Providers api={api}>
        <NamesDbLine />
      </Providers>,
    );
    const update = await screen.findByRole("button", { name: t("namesdb.games.update.aria") });
    await waitFor(() => expect(first).toBe(false));
    fireEvent.click(update);
    expect(await screen.findByText(t("namesdb.result.offline"))).toBeTruthy();
    expect((screen.getByRole("button", { name: t("namesdb.games.update.aria") }) as HTMLButtonElement).disabled).toBe(false);
  });
});
