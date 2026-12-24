// @vitest-environment jsdom
// ./src/views/games/reinstallFlow.test.tsx
/**
 * "Install again" on an archived part of a game, in place (docs/PRODUCT_DESIGN.md: plan first, one confirm, apply, verify, plain done screen):
 * the update, the archived extras, and the three-part answer with ONE button to the folders when the library has no usable file. Also: the Update
 * button in one game's panel plans that game only.
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { formatBytes } from "../../api/format";
import { createMockApi } from "../../api/mockApi";
import type { MockOptions } from "../../api/mockApi";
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

const mock = (options: MockOptions = {}) => createMockApi({ delayMs: 0, ...options });

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

/** The screen with the callbacks that say where the person was sent. */
function renderGames(api: GamesApi) {
  const sent = { folders: 0, add: 0 };
  render(
    <Providers api={api}>
      <MyGamesView
        openAdd={() => {
          sent.add += 1;
        }}
        openFolders={() => {
          sent.folders += 1;
        }}
      />
    </Providers>,
  );
  return sent;
}

async function openGame(name: string): Promise<HTMLElement> {
  await screen.findByRole("list", { name: t("games.listLabel") });
  fireEvent.change(screen.getByRole("searchbox"), { target: { value: name } });
  fireEvent.click(await screen.findByRole("button", { name: t("games.open", { name }) }));
  return screen.findByRole("dialog", { name });
}

const archivedOf = async (api: GamesApi, name: string) => (await api.listGames("card-test")).find((g) => g.name === name)?.parts.filter((p) => p.archived === true) ?? [];

describe("Install the update again", () => {
  it("plans exactly that update from the library, shows it first with what, how big and the room left, then applies it and checks the result", async () => {
    const api = mock();
    const sent = renderGames(api);
    const drawer = await openGame("Starfall Drifter");
    fireEvent.click(within(drawer).getByRole("button", { name: t("drawer.archivedPart.install.update") }));
    const flow = await screen.findByRole("dialog", { name: t("drawer.archivedPart.install.update") });
    // Say before: the plan, the sentence about what the console lists, the size and the room left, and one confirm button that names its object.
    await within(flow).findByText(t("reinstall.intro.update", { name: "Starfall Drifter", update: t("drawer.update", { version: "77" }) }));
    expect(flow.textContent).toContain(formatBytes(Math.round(1.2 * 1_000_000_000)));
    // The room left is said by the space bar ("fits, with 14.2 GB to spare"), once.
    expect(flow.textContent).toMatch(/to spare/);
    expect(within(flow).getByText(t("plan.safe"))).toBeTruthy();
    expect(sent.add).toBe(0);
    // Nothing was written by looking at the plan.
    expect(await archivedOf(api, "Starfall Drifter")).toHaveLength(1);
    fireEvent.click(within(flow).getByRole("button", { name: t("reinstall.confirm.update", { name: "Starfall Drifter" }) }));
    // Show after: a plain done screen with Undo in sight and what to look at on the console.
    await within(flow).findByRole("heading", { name: t("reinstall.done.update") }, { timeout: 3000 });
    expect(within(flow).getByText(t("reinstall.done.check"))).toBeTruthy();
    expect(within(flow).getByRole("button", { name: t("undo.bar.action") })).toBeTruthy();
    expect(await archivedOf(api, "Starfall Drifter")).toHaveLength(0);
    fireEvent.click(within(flow).getByRole("button", { name: t("common.done") }));
    // The game is read again: its drawer no longer has the archived part.
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    fireEvent.click(await screen.findByRole("button", { name: t("games.open", { name: "Starfall Drifter" }) }));
    const again = await screen.findByRole("dialog", { name: "Starfall Drifter" });
    await waitFor(() => expect(within(again).queryByRole("button", { name: t("drawer.archivedPart.install.update") })).toBeNull());
  });

  it("can be undone from the done screen", async () => {
    const api = mock();
    renderGames(api);
    const drawer = await openGame("Starfall Drifter");
    fireEvent.click(within(drawer).getByRole("button", { name: t("drawer.archivedPart.install.update") }));
    const flow = await screen.findByRole("dialog", { name: t("drawer.archivedPart.install.update") });
    fireEvent.click(await within(flow).findByRole("button", { name: t("reinstall.confirm.update", { name: "Starfall Drifter" }) }));
    fireEvent.click(await within(flow).findByRole("button", { name: t("undo.bar.action") }, { timeout: 3000 }));
    await waitFor(async () => expect(await archivedOf(api, "Starfall Drifter")).toHaveLength(1), { timeout: 3000 });
  });
});

describe("Install the extra content again", () => {
  it("does the same for the archived extras: the plan with the extras named, one confirm, then the extras have their files back", async () => {
    const api = mock();
    renderGames(api);
    const drawer = await openGame("Kart Kingdom Deluxe");
    expect(drawer.textContent).toContain(t("drawer.archivedPart.extra", { count: 1 }));
    fireEvent.click(within(drawer).getByRole("button", { name: t("drawer.archivedPart.install.extra") }));
    const flow = await screen.findByRole("dialog", { name: t("drawer.archivedPart.install.extra") });
    await within(flow).findByText(t("reinstall.intro.extras", { name: "Kart Kingdom Deluxe", count: 1 }));
    expect(flow.textContent).toContain(formatBytes(Math.round(0.4 * 1_000_000_000)));
    expect(await archivedOf(api, "Kart Kingdom Deluxe")).toHaveLength(1);
    fireEvent.click(within(flow).getByRole("button", { name: t("reinstall.confirm.extras", { name: "Kart Kingdom Deluxe" }) }));
    await within(flow).findByRole("heading", { name: t("reinstall.done.extras") }, { timeout: 3000 });
    expect(await archivedOf(api, "Kart Kingdom Deluxe")).toHaveLength(0);
  });
});

describe("when the library has no usable file", () => {
  const blockedFlow = async (name: string, button: string) => {
    const drawer = await openGame(name);
    fireEvent.click(within(drawer).getByRole("button", { name: button }));
    return screen.findByRole("dialog", { name: button });
  };

  it("says so in three plain parts with ONE button to the folders, writes nothing and never opens the Add games wizard", async () => {
    const api = mock();
    const sent = renderGames(api);
    const flow = await blockedFlow("Ninja Noodle Run", t("drawer.archivedPart.install.update"));
    const part = t("reinstall.part.update", { name: "Ninja Noodle Run" });
    await within(flow).findByText(t("reinstall.blocked.not_in_folders.what", { part }));
    expect(within(flow).getByText(t("reinstall.blocked.safe.part"))).toBeTruthy();
    expect(within(flow).getByText(t("reinstall.blocked.not_in_folders.next", { part, console: "" }))).toBeTruthy();
    // One obvious next step, no confirm button for a plan that does not exist.
    expect(within(flow).queryByRole("button", { name: t("reinstall.confirm.update", { name: "Ninja Noodle Run" }) })).toBeNull();
    expect(within(flow).queryByRole("button", { name: t("common.tryAgain") })).toBeNull();
    fireEvent.click(within(flow).getByRole("button", { name: t("reinstall.blocked.action.open") }));
    expect(sent.folders).toBe(1);
    expect(sent.add).toBe(0);
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(await archivedOf(api, "Ninja Noodle Run")).toHaveLength(1);
  });

  it("says there is no folder yet, and the button is then about choosing one", async () => {
    renderGames(mock({ libraryEmpty: true }));
    const flow = await blockedFlow("Ninja Noodle Run", t("drawer.archivedPart.install.update"));
    await within(flow).findByText(t("reinstall.blocked.no_folders.what", { part: t("reinstall.part.update", { name: "Ninja Noodle Run" }) }));
    expect(within(flow).getByRole("button", { name: t("reinstall.blocked.action.choose") })).toBeTruthy();
  });

  it("says the folders were never looked through when the library is empty because nothing was scanned", async () => {
    renderGames(mock({ libraryScanned: false }));
    const flow = await blockedFlow("Ninja Noodle Run", t("drawer.archivedPart.install.update"));
    await within(flow).findByText(t("reinstall.blocked.not_scanned.what", { part: t("reinstall.part.update", { name: "Ninja Noodle Run" }) }));
  });

  it("does not offer an update older than the one the console lists, and names both versions", async () => {
    const base = mock();
    const api: GamesApi = { ...base, librarySelect: async (...args) => ({ ...(await base.librarySelect(...args)), games: (await base.librarySelect(...args)).games.map((g) => ({ ...g, parts: g.parts.map((p) => ({ ...p, version: 65536 * 70 })) })) }) };
    renderGames(api);
    const flow = await blockedFlow("Starfall Drifter", t("drawer.archivedPart.install.update"));
    await within(flow).findByText(t("reinstall.blocked.older.what", { part: t("reinstall.part.update", { name: "Starfall Drifter" }), library: t("library.version.release", { n: 70 }), console: t("library.version.release", { n: 77 }) }));
    expect(within(flow).queryByRole("button", { name: t("reinstall.confirm.update", { name: "Starfall Drifter" }) })).toBeNull();
    expect(await archivedOf(api, "Starfall Drifter")).toHaveLength(1);
  });

  it("an archived game is looked for the same way (the library has none of Lantern Quest)", async () => {
    renderGames(mock());
    await screen.findByRole("list", { name: t("games.listLabel") });
    fireEvent.click(screen.getByRole("radio", { name: /^Archived\s*8$/ }));
    fireEvent.click(await screen.findByRole("button", { name: t("games.open", { name: "Lantern Quest" }) }));
    const drawer = await screen.findByRole("dialog", { name: "Lantern Quest" });
    fireEvent.click(within(drawer).getByRole("button", { name: t("drawer.archived.install") }));
    const flow = await screen.findByRole("dialog", { name: t("drawer.archived.install") });
    await within(flow).findByText(t("reinstall.blocked.not_in_folders.what", { part: "Lantern Quest" }));
    expect(within(flow).getByText(t("reinstall.blocked.safe.game"))).toBeTruthy();
  });
});

describe("Update from one game's panel", () => {
  it("plans that game's update only, never every update on the card, even a big one", async () => {
    const base = mock();
    const asked: Array<{ exclude?: string[]; options?: Parameters<GamesApi["planUpdates"]>[2] }> = [];
    const api: GamesApi = {
      ...base,
      planUpdates: async (cardId, exclude, options) => {
        asked.push({ exclude, options });
        return base.planUpdates(cardId, exclude, options);
      },
    };
    const one = (await api.listGames("card-test")).find((g) => g.update);
    expect(one).toBeTruthy();
    renderGames(api);
    const drawer = await openGame((one as { name: string }).name);
    fireEvent.click(within(drawer).getByRole("button", { name: new RegExp(`^${t("drawer.action.update")}`) }));
    const flow = await screen.findByRole("dialog", { name: t("drawer.action.update") });
    await within(flow).findByRole("button", { name: t("plan.confirm.update", { name: (one as { name: string }).name }) });
    expect(asked).toHaveLength(1);
    expect(asked[0].options?.only).toEqual([(one as { id: string }).id]);
    expect(asked[0].options?.skipOverBytes ?? null).toBeNull();
  });
});
