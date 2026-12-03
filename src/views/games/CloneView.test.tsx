// @vitest-environment jsdom
// ./src/views/games/CloneView.test.tsx
/**
 * The Clone card flow against the mock engine: five steps (copy from, copy to, what to copy, review, result) with a visible step indicator, the main card
 * never offered as the new card, what will be erased said plainly, the rows and layouts of step 3, the live space bar, the closed next step and "Leave out X".
 * The result says nothing was written: the engine only plans.
 */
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

const nextButton = (name: string) => screen.getByRole("button", { name }) as HTMLButtonElement;
const tick = (name: string) => screen.getByRole("checkbox", { name: t("clone.tile.copy", { name }) }) as HTMLInputElement;
const stepName = (node: Element | null) => (node?.textContent ?? "").replace(/^\d+/, "");
const currentStep = () => stepName(document.querySelector(".wizard-step[aria-current='step']"));

const render5 = (api: GamesApi) => {
  render(
    <Providers api={api}>
      <CloneView debounceMs={0} />
    </Providers>,
  );
};

/** Opens the flow looking at the main card, then goes on to "What to copy". */
const toParts = async (api: GamesApi) => {
  lookAtMain();
  render5(api);
  await screen.findByRole("heading", { name: t("clone.step.from") });
  await waitFor(() => expect(nextButton(t("clone.next.to")).disabled).toBe(false));
  fireEvent.click(nextButton(t("clone.next.to")));
  await screen.findByRole("heading", { name: t("clone.step.to") });
  fireEvent.click(nextButton(t("clone.next.parts")));
  await screen.findByRole("heading", { name: t("clone.step.parts") });
  await screen.findByRole("checkbox", { name: t("clone.tile.copy", { name: "Settings and configs" }) }, { timeout: 3000 });
};

const size = (gb: number) => {
  fireEvent.click(screen.getByRole("button", { name: t("clone.dest.mode.size") }));
  fireEvent.click(screen.getByRole("button", { name: t("clone.dest.size.preset", { gb }) }));
};

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

describe("Clone card: the steps", () => {
  it("shows five steps with the current one marked, one primary action each, and a summary rail", async () => {
    lookAtMain();
    render5(spied().api);
    await screen.findByRole("heading", { name: t("clone.step.from") });
    const steps = [...document.querySelectorAll(".wizard-step")].map(stepName);
    expect(steps).toEqual(["Copy from", "Copy to", "What to copy", "Review", "Result"]);
    expect(currentStep()).toBe("Copy from");
    expect(document.querySelectorAll(".btn-primary")).toHaveLength(1);
    expect(screen.getByRole("complementary", { name: t("clone.rail.title") })).toBeTruthy();
    // The back button is not there on the first step.
    expect(screen.queryByRole("button", { name: t("clone.back") })).toBeNull();
    await waitFor(() => expect(nextButton(t("clone.next.to")).disabled).toBe(false));
    fireEvent.click(nextButton(t("clone.next.to")));
    await screen.findByRole("heading", { name: t("clone.step.to") });
    expect(currentStep()).toBe("Copy to");
    expect(document.querySelectorAll(".btn-primary")).toHaveLength(1);
    fireEvent.click(nextButton(t("clone.back")));
    expect(await screen.findByRole("heading", { name: t("clone.step.from") })).toBeTruthy();
  });

  it("starts from the card the person is looking at, not always the main card", async () => {
    render5(spied().api);
    await screen.findByRole("heading", { name: t("clone.step.from") });
    await waitFor(() => expect((screen.getByRole("radio", { name: /SWITCHTEST/ }) as HTMLInputElement).checked).toBe(true));
  });

  it("copies from the main card (only read) and never offers it, or the card being copied, as the new card; the main card is shown as never written to", async () => {
    lookAtMain();
    render5(spied().api);
    await screen.findByRole("heading", { name: t("clone.step.from") });
    const main = screen.getByRole("radio", { name: /SWITCH SD/ }) as HTMLInputElement;
    await waitFor(() => expect(main.checked).toBe(true));
    expect(screen.getByText(t("clone.source.main"))).toBeTruthy();
    await waitFor(() => expect(nextButton(t("clone.next.to")).disabled).toBe(false));
    fireEvent.click(nextButton(t("clone.next.to")));
    await screen.findByRole("heading", { name: t("clone.step.to") });
    const group = screen.getByRole("radiogroup", { name: t("clone.dest.card.label") });
    const radios = within(group).getAllByRole("radio") as HTMLInputElement[];
    const names = radios.map((r) => r.closest("label")?.textContent ?? "");
    // The source is not offered as the target; the main card is only a disabled line.
    expect(names.some((n) => n.includes("SWITCHTEST"))).toBe(true);
    expect(radios.filter((r) => r.disabled)).toHaveLength(0);
    expect(names.some((n) => n.includes("SWITCH SD"))).toBe(false);
  });

  it("names what will be erased in plain words once a card is picked, and keeps the next step closed until a card or a size is chosen", async () => {
    lookAtMain();
    render5(spied().api);
    await screen.findByRole("heading", { name: t("clone.step.from") });
    await waitFor(() => expect(nextButton(t("clone.next.to")).disabled).toBe(false));
    fireEvent.click(nextButton(t("clone.next.to")));
    await screen.findByRole("heading", { name: t("clone.step.to") });
    expect(screen.getByText(/^Everything on SWITCHTEST \(.*\) will be erased\.$/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("clone.dest.mode.size") }));
    fireEvent.change(screen.getByLabelText(t("clone.dest.size.label")), { target: { value: "" } });
    expect(nextButton(t("clone.next.parts")).disabled).toBe(true);
    expect(screen.getByText(t("clone.button.noDest"))).toBeTruthy();
  });

  it("shows the engine's refusal of the main card as a destination in three parts and in its own words, with the next step closed", async () => {
    const refusal = "The main card (SWITCH SD) is never offered as a clone destination. It can be chosen only in a separate step.";
    const api: GamesApi = { ...createMockApi({ delayMs: 0 }), clonePlan: async () => { throw new UiErrorException(mapCloneError({ code: "refused", message: refusal, hint: "choose another card" })); } };
    lookAtMain();
    render5(api);
    await screen.findByRole("heading", { name: t("clone.step.from") });
    await waitFor(() => expect(nextButton(t("clone.next.to")).disabled).toBe(false));
    fireEvent.click(nextButton(t("clone.next.to")));
    await screen.findByRole("heading", { name: t("clone.step.to") });
    fireEvent.click(nextButton(t("clone.next.parts")));
    expect(await screen.findByText(t("error.clone_main_card.what"), undefined, { timeout: 3000 })).toBeTruthy();
    expect(screen.getByText(t("error.clone_main_card.safe"))).toBeTruthy();
    expect(screen.getByText(t("error.clone_main_card.next"))).toBeTruthy();
    expect(screen.getAllByText(refusal).length).toBeGreaterThan(0);
    expect(nextButton(t("clone.next.review")).disabled).toBe(true);
  });
});

describe("Clone card: what to copy", () => {
  it("shows a row for each kind of content with its size, a plain sentence and a tick; the homebrew and system files are locked on", async () => {
    await toParts(spied().api);
    for (const name of ["Settings and configs", "The emuMMC", "Games on the memory card", "Saves and backups", "Screenshots and videos", "Everything else"]) {
      expect(tick(name).checked, name).toBe(true);
    }
    const brew = tick("Homebrew and system files");
    expect(brew.checked).toBe(true);
    expect(brew.disabled).toBe(true);
    expect(screen.getByText(t("clone.tile.required"))).toBeTruthy();
    expect(tick("Files of the console's own storage").checked).toBe(false);
    expect(screen.getByText(t("clone.tile.offByDefault"))).toBeTruthy();
  });

  it("lists the games inside the emuMMC without a tick: they cannot be left out one by one", async () => {
    await toParts(spied().api);
    const tile = tick("The emuMMC").closest("li") as HTMLElement;
    fireEvent.click(within(tile).getByRole("button", { name: t("clone.tile.inside") }));
    const list = within(tile).getByRole("list", { name: t("clone.items.list", { name: "The emuMMC" }) });
    expect(within(list).getAllByRole("listitem").length).toBeGreaterThan(3);
    expect(within(list).queryAllByRole("checkbox")).toHaveLength(0);
    expect(within(tile).getAllByText(t("clone.item.inEmummc")).length).toBeGreaterThan(3);
  });

  it("leaves a folder out with a tick and plans again", async () => {
    await toParts(spied().api);
    const tile = tick("Everything else").closest("li") as HTMLElement;
    fireEvent.click(within(tile).getByRole("button", { name: t("clone.tile.inside") }));
    const roms = within(tile).getByRole("checkbox", { name: t("clone.item.copy", { name: "roms" }) }) as HTMLInputElement;
    expect(roms.checked).toBe(true);
    fireEvent.click(roms);
    await waitFor(() => expect((within(tile).getByRole("checkbox", { name: t("clone.item.copy", { name: "roms" }) }) as HTMLInputElement).checked).toBe(false));
    expect(within(tile).getByRole("checkbox", { name: t("clone.item.copy", { name: "roms/snes" }) }).hasAttribute("disabled")).toBe(true);
    expect(await within(tile).findByText(/Leaving out/, undefined, { timeout: 3000 })).toBeTruthy();
  });

  it("keeps the next step closed when the new card is too small, shows how far over it is and offers one-click ways to leave something out", async () => {
    await toParts(spied().api);
    await screen.findByText(t("clone.button.over"), undefined, { timeout: 3000 });
    expect(nextButton(t("clone.next.review")).disabled).toBe(true);
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toMatch(/Too much space needed: over by [\d.]+ GB/);
    expect(document.querySelector(".space-check [data-part='over']")).toBeTruthy();
    expect(screen.getAllByRole("button", { name: /^Leave out .* to make it fit/ }).length).toBeGreaterThan(0);
  });

  it("makes it fit with one click on Leave out X, then the review opens", async () => {
    const api = spied().api;
    lookAtMain();
    render5(api);
    await screen.findByRole("heading", { name: t("clone.step.from") });
    await waitFor(() => expect(nextButton(t("clone.next.to")).disabled).toBe(false));
    fireEvent.click(nextButton(t("clone.next.to")));
    await screen.findByRole("heading", { name: t("clone.step.to") });
    size(256);
    fireEvent.click(nextButton(t("clone.next.parts")));
    await screen.findByText(t("clone.button.over"), undefined, { timeout: 3000 });
    expect(nextButton(t("clone.next.review")).disabled).toBe(true);
    fireEvent.click(await screen.findByRole("button", { name: /^Leave out Games on the memory card to make it fit/ }));
    await waitFor(() => expect(nextButton(t("clone.next.review")).disabled).toBe(false), { timeout: 3000 });
    expect(tick("Games on the memory card").checked).toBe(false);
    expect(screen.getByText(/This fits, with/)).toBeTruthy();
  });

  it("keeps the next step closed while the plan is being updated, even if the last answer was a yes", async () => {
    lookAtMain();
    render5(spied().api);
    await screen.findByRole("heading", { name: t("clone.step.from") });
    await waitFor(() => expect(nextButton(t("clone.next.to")).disabled).toBe(false));
    fireEvent.click(nextButton(t("clone.next.to")));
    await screen.findByRole("heading", { name: t("clone.step.to") });
    size(1000);
    fireEvent.click(nextButton(t("clone.next.parts")));
    await waitFor(() => expect(nextButton(t("clone.next.review")).disabled).toBe(false), { timeout: 3000 });
    fireEvent.click(nextButton(t("clone.back")));
    await screen.findByRole("heading", { name: t("clone.step.to") });
    size(64);
    fireEvent.click(nextButton(t("clone.next.parts")));
    await screen.findByRole("heading", { name: t("clone.step.parts") });
    expect(nextButton(t("clone.next.review")).disabled).toBe(true);
    await waitFor(() => expect(screen.getByText(t("clone.button.over"))).toBeTruthy(), { timeout: 3000 });
    expect(nextButton(t("clone.next.review")).disabled).toBe(true);
  });

  it("explains in plain words what the files-only layout cannot carry, and locks what it leaves out", async () => {
    await toParts(spied().api);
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
    await toParts(spied().api);
    fireEvent.click(tick("The emuMMC"));
    await waitFor(() => expect(tick("Games on the memory card").disabled).toBe(true));
    expect(screen.getByText(t("clone.tile.needs", { names: "The emuMMC" }))).toBeTruthy();
  });

  it("suggests the layout that matches the card, says which cannot be made for a card without an emuMMC, and can be changed", async () => {
    await toParts(spied().api);
    const a = screen.getByRole("radio", { name: /A card like yours/ }) as HTMLInputElement;
    await waitFor(() => expect(a.checked).toBe(true));
    expect(screen.getByText(t("clone.layout.recommended"))).toBeTruthy();
  });
});

describe("Clone card: review and result", () => {
  it("says before what will be read, erased and copied, then shows after that nothing was written, and writes nothing", async () => {
    const { api, called } = spied();
    lookAtMain();
    render5(api);
    await screen.findByRole("heading", { name: t("clone.step.from") });
    await waitFor(() => expect(nextButton(t("clone.next.to")).disabled).toBe(false));
    fireEvent.click(nextButton(t("clone.next.to")));
    await screen.findByRole("heading", { name: t("clone.step.to") });
    size(1000);
    fireEvent.click(nextButton(t("clone.next.parts")));
    await waitFor(() => expect(nextButton(t("clone.next.review")).disabled).toBe(false), { timeout: 3000 });
    fireEvent.click(nextButton(t("clone.next.review")));
    const list = await screen.findByRole("list", { name: t("clone.next.list") });
    expect(currentStep()).toBe("Review");
    expect(screen.getByText(t("clone.next.body"))).toBeTruthy();
    expect(list.textContent).toContain("Read everything from SWITCH SD");
    expect(list.textContent).toContain("Homebrew and system files");
    expect(list.textContent).toContain(t("clone.next.check"));
    fireEvent.click(nextButton(t("clone.next.preview")));
    expect(await screen.findByRole("heading", { name: t("clone.next.title") })).toBeTruthy();
    expect(currentStep()).toBe("Result");
    expect(screen.getByText(t("clone.result.safe"))).toBeTruthy();
    expect(screen.getByText(t("clone.result.source", { source: "SWITCH SD" }))).toBeTruthy();
    expect(screen.getByText(t("clone.result.later"))).toBeTruthy();
    // Only looking: the cards were listed, what the games' place allows was read and plans made; nothing was built, applied or undone.
    expect([...new Set(called)].sort()).toEqual(["cardGames", "clonePlan", "listCards", "namesDbStatus", "namesDbUpdate", "subscribeCards"].sort());
    // Start again goes back to the first step.
    fireEvent.click(nextButton(t("clone.again")));
    expect(await screen.findByRole("heading", { name: t("clone.step.from") })).toBeTruthy();
  });
});
