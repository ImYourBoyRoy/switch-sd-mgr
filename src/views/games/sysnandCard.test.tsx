// @vitest-environment jsdom
// ./src/views/games/sysnandCard.test.tsx
/**
 * A card shaped like the owner's real SWITCH2: its games live in the console's own storage (SysNAND), the app can show them and cannot change them.
 * The Games list says so in one sentence and offers no move, no removal, no selecting, no "Update my games"; Make room offers nothing to remove; Card
 * health lists what passed, never calls a check that could not run a problem, and the card's chip does not say "Has a problem". The engine refuses the
 * same operations in three plain parts (the mock does as the real one does).
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { useState } from "react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider, toUiError } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import { mapCardGames, mapHealth } from "../../api/realMap";
import type { RustHealth } from "../../api/realMap";
import { ToastProvider } from "../../components/kit";
import { CardHealthView, splitFindings } from "./CardHealthView";
import { CardSwitcher } from "./CardSwitcher";
import { GamesProvider } from "./GamesContext";
import { GamesWorkspace } from "./GamesWorkspace";
import type { GamesView } from "./GamesWorkspace";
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

function Host({ first }: { first: GamesView }) {
  const [view, setView] = useState<GamesView>(first);
  return <GamesWorkspace view={view} setView={setView} preselected={[]} setPreselected={() => undefined} />;
}

const mock = () => createMockApi({ delayMs: 0, switch2Card: true });

beforeEach(() => {
  window.localStorage.clear();
  window.localStorage.setItem("ssm.selectedCard", "card-switch2");
});
afterEach(cleanup);

describe("games that live in the console's own storage", () => {
  it("shows the games with the one sentence on top, real sizes, an honest 'name not known yet', and nothing that changes them", async () => {
    render(
      <Providers api={mock()}>
        <Host first="card" />
      </Providers>,
    );
    const note = await screen.findByRole("note", { name: t("games.sysnand.title") });
    // The engine's own three parts, in order: what happened, what is still safe, what to do.
    const why = (await mock().cardGames("card-switch2")).why!;
    expect(note.textContent).toContain(why.whatHappened);
    expect(note.textContent).toContain(why.stillSafe);
    expect(note.textContent).toContain(why.whatToDo);
    expect(note.textContent).toContain("Manage Software");
    expect(note.textContent).toContain("4D2B-A07E");
    // The list: games are named, sized, and the two without a name say so (never "Unnamed game" and never 0 B).
    expect(await screen.findByText("Harbor Lights")).toBeTruthy();
    expect(screen.getAllByText(/Name not known yet/).length).toBe(2);
    expect(screen.queryByText(t("games.unnamed"))).toBeNull();
    // Nothing that changes a game: no "Select" toggle, and no "Update my games" tab.
    expect(screen.queryByRole("button", { name: t("select.toggle") })).toBeNull();
    const tabs = within(screen.getByRole("tablist", { name: t("games.views") })).getAllByRole("tab");
    expect(tabs.map((b) => b.textContent)).toEqual([t("games.view.card"), t("games.view.folders")]);
    const tasks = within(document.querySelector(".page-bar-actions") as HTMLElement).getAllByRole("button");
    expect(tasks.map((b) => b.textContent)).toEqual([t("games.view.add")]);
  });

  it("offers no move, no removal of the game, its update or its extras in the detail panel, and says why a name is not known", async () => {
    render(
      <Providers api={mock()}>
        <Host first="card" />
      </Providers>,
    );
    fireEvent.click((await screen.findAllByText(/Name not known yet/))[0]);
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).queryByRole("button", { name: t("drawer.action.moveToConsole") })).toBeNull();
    expect(within(dialog).queryByRole("button", { name: t("drawer.action.moveToCard") })).toBeNull();
    expect(within(dialog).queryByRole("button", { name: t("drawer.action.removeAll") })).toBeNull();
    expect(within(dialog).queryByRole("button", { name: t("drawer.action.removeUpdate") })).toBeNull();
    expect(dialog.textContent).toContain("The Game names database can name it");
  });

  it("refuses every operation that changes a game, in three plain parts, and still reads", async () => {
    const api = mock();
    for (const attempt of [() => api.planRemove("card-switch2", "0100000000000000", "everything"), () => api.planMove("card-switch2", "0100000000000000", "console"), () => api.planUpdates("card-switch2"), () => api.planFix("card-switch2")]) {
      const error = await attempt().then(
        () => null,
        (raw) => toUiError(raw),
      );
      expect(error?.kind, "games_not_changeable").toBe("games_not_changeable");
    }
    expect((await api.cardGames("card-switch2")).canChange).toBe(false);
    expect((await api.cardGames("card-test")).canChange).toBe(true);
    expect((await api.listGames("card-switch2")).length).toBeGreaterThan(10);
  });

  it("Make room shows the space map and offers nothing to remove", async () => {
    render(
      <Providers api={mock()}>
        <MakeRoomView />
      </Providers>,
    );
    expect(await screen.findByText(t("room.sysnand.note"))).toBeTruthy();
    // One plain line, no delete button, no tick boxes and no summary rail: the app cannot change those games.
    expect(screen.queryByRole("button", { name: t("room.rail.action") })).toBeNull();
    expect(screen.queryAllByRole("checkbox")).toHaveLength(0);
    expect(document.querySelector(".room-rail")).toBeNull();
    expect(screen.queryAllByRole("button", { name: new RegExp(`^${t("common.remove")}`) })).toHaveLength(0);
  });

  it("Card health lists what passed, puts what could not run apart from the findings, and its chip is not 'Has a problem'", async () => {
    const api = mock();
    render(
      <Providers api={api}>
        <CardSwitcher />
        <CardHealthView />
      </Providers>,
    );
    expect(await screen.findByText("Everything the app could check is fine.")).toBeTruthy();
    expect(await screen.findByRole("heading", { name: t("health.section.unchecked") })).toBeTruthy();
    expect(screen.getByText("Whether the console still lists each game")).toBeTruthy();
    // Checks passed is not 0.
    const passed = screen.getByText(t("health.stat.good")).closest(".stat-tile");
    expect(passed?.textContent).toContain("3");
    expect(screen.queryByText(t("health.problem.title"))).toBeNull();
    await waitFor(() => expect(screen.queryByText(t("card.health.problem"))).toBeNull());
  });
});

describe("the engine's words become the screens' shapes", () => {
  it("maps the capability and never carries a key", () => {
    const games = mapCardGames(
      { home: "sysnand", can_list: true, can_change: false, can_install: true, emummc_usable: true, sysnand_files: 394, sysnand_bytes: 5, why: { what_happened: "a", still_safe: "b", what_to_do: "c" } },
      { keys_source: "card_file", console_fingerprint: "4D2B-A07E" },
    );
    expect(games).toMatchObject({ home: "sysnand", canChange: false, canInstall: true, keysSource: "card_file", consoleFingerprint: "4D2B-A07E", why: { whatHappened: "a", stillSafe: "b", whatToDo: "c" } });
    // An engine that says nothing offers everything and lets the engine refuse.
    expect(mapCardGames(undefined)).toMatchObject({ home: "emummc", canChange: true, canInstall: true, keysSource: null });
  });

  it("maps checks that could not run apart from findings, and 'not checked' is neither good nor a problem", () => {
    const report: RustHealth = {
      overall: "not_checked",
      headline: "The app could not check the games on this card.",
      findings: [],
      unchecked: [{ code: "games_unreadable", title: "The games on the card", what_happened: "a", still_safe: "b", what_to_do: "c" }],
      not_checked: ["a c"],
    };
    const mapped = mapHealth(report);
    expect(mapped.overall).toBe("not_checked");
    expect(mapped.unchecked).toEqual([{ id: "games_unreadable:0", code: "games_unreadable", title: "The games on the card", whatHappened: "a", stillSafe: "b", whatToDo: "c" }]);
    expect(splitFindings(mapped.findings)).toEqual({ good: [], look: [], problems: [] });
  });
});

describe("the note never guesses where the games live", () => {
  it("uses the engine's words for a card it could not place, and falls back to the SysNAND sentence only for a SysNAND card", async () => {
    const { SysnandNote } = await import("./SysnandNote");
    const base = await mock().cardGames("card-switch2");
    const unknown = { ...base, home: "unknown" as const, canInstall: false, why: { whatHappened: "The app could not tell where the games on this card live.", stillSafe: "Nothing was changed.", whatToDo: "Look again after installing a game." } };
    const { unmount } = render(<SysnandNote games={unknown} />);
    const note = screen.getByRole("note", { name: t("games.unknown.title") });
    expect(note.textContent).toContain(unknown.why.whatHappened);
    expect(note.textContent).not.toContain("console's own storage");
    unmount();
    // An older engine says nothing: an unknown card gets the neutral sentence, a SysNAND card the SysNAND one.
    render(<SysnandNote games={{ ...unknown, why: null }} />);
    expect(screen.getByText(t("games.unknown.body"))).toBeTruthy();
    expect(screen.queryByText(t("games.sysnand.title"))).toBeNull();
    cleanup();
    render(<SysnandNote games={{ ...base, why: null }} />);
    expect(screen.getByText(t("games.sysnand.title"))).toBeTruthy();
  });
});
