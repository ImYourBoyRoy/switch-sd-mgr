// @vitest-environment jsdom
// ./src/views/games/CloneView.test.tsx
/** The Clone to a new SD screen against the mock engine: tiles, layouts, the live space bar, the greyed-out Clone button and "Leave out X". */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider, UiErrorException } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { mapCloneError } from "../../api/errors";
import { createMockApi } from "../../api/mockApi";
import { ToastProvider } from "../../components/kit";
import { CloneView } from "./CloneView";
import { GamesProvider } from "./GamesContext";

/** The mock engine with a note of every call, so a test can prove the screen only ever plans. */
function spied(): { api: GamesApi; called: string[] } {
  const base = createMockApi({ delayMs: 0 });
  const called: string[] = [];
  const api = new Proxy(base, {
    get(target, prop: string) {
      const value = (target as unknown as Record<string, unknown>)[prop];
      return typeof value === "function"
        ? (...args: unknown[]) => {
            called.push(prop);
            return (value as (...a: unknown[]) => unknown).apply(target, args);
          }
        : value;
    },
  });
  return { api, called };
}

function Providers({ api, children }: { api: GamesApi; children: ReactNode }) {
  return (
    <GamesApiProvider api={api}>
      <ToastProvider>
        <GamesProvider>{children}</GamesProvider>
      </ToastProvider>
    </GamesApiProvider>
  );
}

/** Looking at the main card (the usual start of a clone: it is only read). */
const lookAtMain = () => window.localStorage.setItem("ssm.selectedCard", "card-main");

const open = async (api: GamesApi) => {
  lookAtMain();
  render(
    <Providers api={api}>
      <CloneView debounceMs={0} />
    </Providers>,
  );
  await screen.findByText(t("clone.parts.title"), undefined, { timeout: 3000 });
};

const cloneButton = () => screen.getByRole("button", { name: t("clone.button") }) as HTMLButtonElement;
const tick = (name: string) => screen.getByRole("checkbox", { name: t("clone.tile.copy", { name }) }) as HTMLInputElement;

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

describe("Clone to a new SD", () => {
  it("shows the engine's refusal of the main card as a destination in three parts and in its own words, with Clone still grey", async () => {
    const refusal = "The main card (SWITCH SD) is never offered as a clone destination. It can be chosen only in an Advanced step.";
    const api: GamesApi = { ...createMockApi({ delayMs: 0 }), clonePlan: async () => { throw new UiErrorException(mapCloneError({ code: "refused", message: refusal, hint: "choose another card" })); } };
    lookAtMain();
    render(
      <Providers api={api}>
        <CloneView debounceMs={0} />
      </Providers>,
    );
    expect(await screen.findByText(t("error.clone_main_card.what"), undefined, { timeout: 3000 })).toBeTruthy();
    expect(screen.getByText(t("error.clone_main_card.safe"))).toBeTruthy();
    expect(screen.getByText(t("error.clone_main_card.next"))).toBeTruthy();
    expect(screen.getAllByText(refusal).length).toBeGreaterThan(0);
    expect(cloneButton().disabled).toBe(true);
    expect(screen.getByText(t("clone.button.error"))).toBeTruthy();
  });

  it("starts from the card the person is looking at, not always the main card", async () => {
    // Nothing chosen: the default card is the one that may be written (the test card), and that is the source.
    render(
      <Providers api={spied().api}>
        <CloneView debounceMs={0} />
      </Providers>,
    );
    await screen.findByText(t("clone.parts.title"), undefined, { timeout: 3000 });
    expect((screen.getByLabelText(t("clone.source.label")) as HTMLSelectElement).value).toBe("card-test");
  });

  it("copies from the main card (only read) and never offers it as the new card", async () => {
    await open(spied().api);
    const source = screen.getByLabelText(t("clone.source.label")) as HTMLSelectElement;
    expect(within(source).getAllByRole("option").map((o) => o.textContent)).toEqual(expect.arrayContaining([expect.stringContaining(t("clone.source.main"))]));
    expect(source.value).toBe("card-main");
    const dest = screen.getByLabelText(t("clone.dest.card.label")) as HTMLSelectElement;
    const labels = within(dest).getAllByRole("option").map((o) => o.textContent ?? "");
    expect(labels.some((l) => l.includes("SWITCH SD"))).toBe(false);
    expect(labels.some((l) => l.includes("SWITCHTEST"))).toBe(true);
  });

  it("shows a tile for each kind of content with its size, a plain sentence and a tick; the homebrew and system files are locked on", async () => {
    await open(spied().api);
    for (const name of ["Settings and configs", "The emuMMC", "Games on the memory card", "Saves and backups", "Screenshots and videos", "Everything else"]) {
      expect(tick(name).checked, name).toBe(true);
    }
    const brew = tick("Homebrew and system files");
    expect(brew.checked).toBe(true);
    expect(brew.disabled).toBe(true);
    expect(screen.getByText(t("clone.tile.required"))).toBeTruthy();
    // The console's own storage is not ticked on purpose, and says why.
    expect(tick("Files of the console's own storage").checked).toBe(false);
    expect(screen.getByText(t("clone.tile.offByDefault"))).toBeTruthy();
  });

  it("lists the games inside the emuMMC without a tick: they cannot be left out one by one", async () => {
    await open(spied().api);
    const tile = tick("The emuMMC").closest("li") as HTMLElement;
    fireEvent.click(within(tile).getByRole("button", { name: t("clone.tile.inside") }));
    const list = within(tile).getByRole("list", { name: t("clone.items.list", { name: "The emuMMC" }) });
    expect(within(list).getAllByRole("listitem").length).toBeGreaterThan(3);
    expect(within(list).queryAllByRole("checkbox")).toHaveLength(0);
    expect(within(tile).getAllByText(t("clone.item.inEmummc")).length).toBeGreaterThan(3);
  });

  it("leaves a folder out with a tick and plans again", async () => {
    await open(spied().api);
    const tile = tick("Everything else").closest("li") as HTMLElement;
    fireEvent.click(within(tile).getByRole("button", { name: t("clone.tile.inside") }));
    const roms = within(tile).getByRole("checkbox", { name: t("clone.item.copy", { name: "roms" }) }) as HTMLInputElement;
    expect(roms.checked).toBe(true);
    fireEvent.click(roms);
    await waitFor(() => expect((within(tile).getByRole("checkbox", { name: t("clone.item.copy", { name: "roms" }) }) as HTMLInputElement).checked).toBe(false));
    expect(within(tile).getByRole("checkbox", { name: t("clone.item.copy", { name: "roms/snes" }) }).hasAttribute("disabled")).toBe(true);
    expect(await within(tile).findByText(/Leaving out/, undefined, { timeout: 3000 })).toBeTruthy();
  });

  it("greys out Clone when the new card is too small, shows how far over it is and offers one-click ways to leave something out", async () => {
    await open(spied().api);
    // The first card that may be written is the 62.5 GB test card: far too small for this card.
    await screen.findByText(t("clone.button.over"), undefined, { timeout: 3000 });
    expect(cloneButton().disabled).toBe(true);
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toMatch(/Too much space needed: over by [\d.]+ GB/);
    const bar = document.querySelector(".space-check [data-part='over']");
    expect(bar).toBeTruthy();
    expect(screen.getAllByRole("button", { name: /^Leave out .* to make it fit/ }).length).toBeGreaterThan(0);
  });

  it("makes it fit with one click on Leave out X, then Clone opens up", async () => {
    await open(spied().api);
    // 128 GB: games on the card are the biggest thing to leave out; two steps make it fit.
    fireEvent.click(screen.getByRole("button", { name: t("clone.dest.mode.size") }));
    fireEvent.click(screen.getByRole("button", { name: t("clone.dest.size.preset", { gb: 256 }) }));
    await screen.findByText(t("clone.button.over"), undefined, { timeout: 3000 });
    expect(cloneButton().disabled).toBe(true);
    const leave = await screen.findByRole("button", { name: /^Leave out Games on the memory card to make it fit/ });
    fireEvent.click(leave);
    await waitFor(() => expect(cloneButton().disabled).toBe(false), { timeout: 3000 });
    expect(tick("Games on the memory card").checked).toBe(false);
    expect(screen.getByText(/This fits, with/)).toBeTruthy();
    expect(screen.getByText(t("clone.button.ready"))).toBeTruthy();
  });

  it("keeps Clone grey while the plan is being updated, even if the last answer was a yes", async () => {
    await open(spied().api);
    fireEvent.click(screen.getByRole("button", { name: t("clone.dest.mode.size") }));
    fireEvent.click(screen.getByRole("button", { name: t("clone.dest.size.preset", { gb: 1000 }) }));
    await waitFor(() => expect(cloneButton().disabled).toBe(false), { timeout: 3000 });
    fireEvent.click(screen.getByRole("button", { name: t("clone.dest.size.preset", { gb: 64 }) }));
    // The yes for 1000 GB is no longer the plan for 64 GB: the button greys out at once.
    expect(cloneButton().disabled).toBe(true);
    await waitFor(() => expect(screen.getByText(t("clone.button.over"))).toBeTruthy(), { timeout: 3000 });
    expect(cloneButton().disabled).toBe(true);
  });

  it("says what Clone will do when it can be pressed, and writes nothing", async () => {
    const { api, called } = spied();
    await open(api);
    fireEvent.click(screen.getByRole("button", { name: t("clone.dest.mode.size") }));
    fireEvent.click(screen.getByRole("button", { name: t("clone.dest.size.preset", { gb: 1000 }) }));
    await waitFor(() => expect(cloneButton().disabled).toBe(false), { timeout: 3000 });
    fireEvent.click(cloneButton());
    const dialog = await screen.findByRole("dialog", { name: t("clone.next.title") });
    expect(dialog.textContent).toContain(t("clone.next.body"));
    expect(dialog.textContent).toContain("Read everything from SWITCH SD");
    expect(dialog.textContent).toContain("Homebrew and system files");
    expect(dialog.textContent).toContain(t("clone.next.check"));
    fireEvent.click(within(dialog).getByRole("button", { name: t("clone.next.close") }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    // Only looking: the cards were listed, what the games' place allows was read and plans made; nothing was built, applied or undone.
    expect([...new Set(called)].sort()).toEqual(["cardGames", "clonePlan", "listCards", "namesDbStatus", "namesDbUpdate", "subscribeCards"].sort());
  });

  it("explains in plain words what the files-only layout cannot carry, and locks what it leaves out", async () => {
    await open(spied().api);
    const c = screen.getByRole("radio", { name: /Files only/ }) as HTMLInputElement;
    fireEvent.click(c);
    await waitFor(() => expect(c.checked).toBe(true));
    expect(screen.getByText(t("clone.layout.C.cannot"))).toBeTruthy();
    await waitFor(() => expect(tick("The emuMMC").disabled).toBe(true), { timeout: 3000 });
    expect(tick("The emuMMC").checked).toBe(false);
    expect(tick("Games on the memory card").disabled).toBe(true);
    expect(screen.getAllByText("This layout has no emuMMC.").length).toBeGreaterThan(0);
  });

  it("locks the games on the card, saying why, when the emuMMC is unticked", async () => {
    await open(spied().api);
    fireEvent.click(tick("The emuMMC"));
    await waitFor(() => expect(tick("Games on the memory card").disabled).toBe(true));
    expect(screen.getByText(t("clone.tile.needs", { names: "The emuMMC" }))).toBeTruthy();
  });

  it("suggests the layout that matches the card, says which cannot be made for a card without an emuMMC, and can be changed", async () => {
    await open(spied().api);
    const a = screen.getByRole("radio", { name: /A card like yours/ }) as HTMLInputElement;
    await waitFor(() => expect(a.checked).toBe(true));
    expect(screen.getByText(t("clone.layout.recommended"))).toBeTruthy();
    fireEvent.change(screen.getByLabelText(t("clone.source.label")), { target: { value: "card-test" } });
    await waitFor(() => expect((screen.getByRole("radio", { name: /A card like yours/ }) as HTMLInputElement).disabled).toBe(true), { timeout: 3000 });
    expect(screen.getAllByText(t("clone.layout.unavailable")).length).toBe(2);
    await waitFor(() => expect((screen.getByRole("radio", { name: /Files only/ }) as HTMLInputElement).checked).toBe(true), { timeout: 3000 });
    expect(screen.getByText(t("clone.layout.C.plain"))).toBeTruthy();
  });
});
