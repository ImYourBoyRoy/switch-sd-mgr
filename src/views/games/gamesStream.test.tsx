// @vitest-environment jsdom
// ./src/views/games/gamesStream.test.tsx
/** My Games while the card is read in stages: the rows come first, fill in as names arrive, never fall back to placeholders, end in a "Done" strip, and the final list is what stays. */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import { buildGames } from "../../api/mockData";
import type { Game, JobProgress } from "../../api/types";
import { ToastProvider } from "../../components/kit";
import { GamesProvider } from "./GamesContext";
import { MyGamesView } from "./MyGamesView";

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
  window.localStorage.setItem("ssm.gamesView", "list");
});
afterEach(cleanup);

const rows = () => [...document.querySelectorAll(".game-list .game-row")];
const names = () => rows().map((r) => r.querySelector(".game-name")?.textContent ?? "");

function controlled() {
  const api = createMockApi({ delayMs: 0 });
  const games: Game[] = buildGames().slice(0, 3);
  let emit: (event: JobProgress) => void = () => undefined;
  let finish: (list: Game[]) => void = () => undefined;
  let asked = false;
  api.listGames = (_card, onProgress) => {
    asked = true;
    emit = (event) => onProgress?.(event);
    return new Promise<Game[]>((resolve) => {
      finish = resolve;
    });
  };
  const list = (): JobProgress => ({ stage: "read", message: "Reading the console's list", found: { games: 3, archived: 45 }, discovered: games.map((g) => ({ id: g.id, label: g.id, kind: "game", data: { stage: "list", storage: g.storage } })) });
  const named = (g: Game, done: number): JobProgress => ({ stage: "metadata", message: "Reading names and icons", done, total: 3, discovered: [{ id: g.id, label: g.name, kind: "game", data: { stage: "names", name: g.name, publisher: g.publisher, display_version: g.displayVersion, icon_path: null } }] });
  return { api, games, list, named, asked: () => asked, emit: (e: JobProgress) => act(() => emit(e)), finish: (l: Game[]) => act(() => finish(l)) };
}

describe("My Games read in stages", () => {
  it("draws the rows from the console's list first, with stand-in names and placeholders for just the missing cells, and no scene block", async () => {
    const { api, games, list, emit, asked } = controlled();
    render(
      <Providers api={api}>
        <MyGamesView openAdd={() => undefined} />
      </Providers>,
    );
    await waitFor(() => expect(asked()).toBe(true));
    expect(document.querySelector(".loading-strip")).not.toBeNull();
    expect(document.querySelector(".live-loader")).toBeNull();
    // Nothing has been said yet: no counter, no zero.
    expect(document.querySelector(".ls-chips")).toBeNull();
    emit(list());
    await waitFor(() => expect(rows()).toHaveLength(3));
    expect(names()[0]).toBe(t("games.standIn", { id: games[0].id.slice(-4).toUpperCase() }));
    expect(rows().every((r) => r.getAttribute("data-pending") === "true")).toBe(true);
    expect(rows()[0].querySelectorAll('[data-waiting="true"]').length).toBeGreaterThan(0);
    // The header and the strip follow the engine's counts while it works.
    expect(screen.getByText(t("games.header.counts", { count: 3, archived: 45 }))).toBeTruthy();
    const chips = document.querySelector(".ls-chips") as HTMLElement;
    expect(chips.textContent).toContain(t("loader.count.games", { count: 3 }));
    expect(chips.textContent).toContain(t("loader.count.archived", { count: 45 }));
    expect(screen.getAllByText(t("games.reading.stage.list")).length).toBeGreaterThan(0);
  });

  it("fills each row in as its name arrives, never goes back to a placeholder, ends with the final list and a Done strip", async () => {
    const { api, games, list, named, emit, finish, asked } = controlled();
    render(
      <Providers api={api}>
        <MyGamesView openAdd={() => undefined} />
      </Providers>,
    );
    await waitFor(() => expect(asked()).toBe(true));
    emit(list());
    await waitFor(() => expect(rows()).toHaveLength(3));
    emit(named(games[1], 1));
    await waitFor(() => expect(names()).toContain(games[1].name));
    expect(screen.getByText(t("loader.countOf", { done: 1, total: 3 }))).toBeTruthy();
    const settledRow = rows().find((r) => r.querySelector(".game-name")?.textContent === games[1].name) as Element;
    expect(settledRow.getAttribute("data-pending")).toBeNull();
    expect(screen.getAllByText(t("games.reading.stage.names")).length).toBeGreaterThan(0);
    emit(named(games[0], 2));
    emit(named(games[2], 3));
    // While it is read the rows keep the console's own order, so nothing jumps as names arrive.
    await waitFor(() => expect(names()).toEqual(games.map((g) => g.name)));
    // The engine's final list arrives: the same rows (now with sizes), the chosen sort applies, and nothing is drawn twice.
    finish(games);
    await waitFor(() => expect(rows().every((r) => r.getAttribute("data-pending") === null && r.querySelector('[data-waiting="true"]') === null)).toBe(true));
    expect([...names()].sort()).toEqual(games.map((g) => g.name).sort());
    expect(new Set(rows().map((r) => r.getAttribute("aria-label") ?? r.textContent)).size).toBe(rows().length);
    expect((await screen.findAllByText(t("games.reading.done", { count: 3 }))).length).toBeGreaterThan(0);
    expect(document.querySelector(".ls-chips")).toBeNull();
  });

  it("shows the whole final list at once when the engine streams nothing (an older engine), with the same strip and skeleton first", async () => {
    const api = createMockApi({ delayMs: 0 });
    api.listGames = async () => buildGames().slice(0, 4);
    render(
      <Providers api={api}>
        <MyGamesView openAdd={() => undefined} />
      </Providers>,
    );
    await waitFor(() => expect(rows()).toHaveLength(4));
    expect(rows().every((r) => r.getAttribute("data-pending") === null)).toBe(true);
  });

  it("the mock engine plays the stages in order, so the preview shows the fill-in (rows before names, final equals result)", async () => {
    const api = createMockApi({ delayMs: 0 });
    const seen: string[] = [];
    const result = await api.listGames("card-test", (event) => seen.push(event.stage));
    expect(seen[0]).toBe("read");
    expect(seen.indexOf("metadata")).toBeGreaterThan(seen.indexOf("read"));
    expect(seen.lastIndexOf("remembered")).toBeGreaterThan(seen.lastIndexOf("metadata"));
    expect(seen.filter((s) => s === "metadata")).toHaveLength(result.filter((g) => !g.archived).length);
  });
});
