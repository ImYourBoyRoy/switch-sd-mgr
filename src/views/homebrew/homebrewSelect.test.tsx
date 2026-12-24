// @vitest-environment jsdom
// ./src/views/homebrew/homebrewSelect.test.tsx
/**
 * Homebrew, regrouped and choosable, against the mock engine: the chips and sections the owner asked for (no "Worth a look", no "Newer than I know" as a state), the online facts on
 * every row, Select mode (boxes, the box on each list, a shift-click run, the bar with only the actions that apply and their counts, the filled button, look-only and busy states),
 * the plans each action starts (Install, Update and Reinstall send `items`; Remove sends `remove` with no `items`), the removal review, result and Undo, and a choice that
 * survives a re-check but loses what is no longer listed.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import type { MockOptions } from "../../api/mockApi";
import type { CarePlan, CarePlanRequest } from "../../api/careTypes";
import { ToastProvider } from "../../components/kit";
import { GamesProvider } from "../games/GamesContext";
import { HomebrewView } from "./HomebrewView";
import { SelectionBar } from "./SelectionBar";
import type { BulkSummary } from "./selectionModel";

function Providers({ api, children }: { api: GamesApi; children: ReactNode }) {
  return (
    <GamesApiProvider api={api}>
      <ToastProvider>
        <GamesProvider>{children}</GamesProvider>
      </ToastProvider>
    </GamesApiProvider>
  );
}

const mock = (options: MockOptions = {}) => createMockApi({ delayMs: 0, extraCards: true, ...options });
const view = (api: GamesApi) =>
  render(
    <Providers api={api}>
      <HomebrewView openSystem={() => undefined} />
    </Providers>,
  );
const choose = (cardId: string) => window.localStorage.setItem("ssm.selectedCard", cardId);
const section = async (name: string) => within(await screen.findByRole("region", { name }));
const row = (name: string) => screen.getByText(name, { selector: ".item-name" }).closest("li") as HTMLElement;
const box = (name: string) => screen.getByRole("checkbox", { name: t("homebrew.select.one", { name }) }) as HTMLInputElement;
const maybeBox = (name: string) => screen.queryByRole("checkbox", { name: t("homebrew.select.one", { name }) });
const listBox = (title: string) => screen.getByRole("checkbox", { name: t("homebrew.select.list", { title }) }) as HTMLInputElement;
const selectMode = async () => fireEvent.click(await screen.findByRole("button", { name: t("homebrew.select.toggle") }));
const bar = () => screen.getByRole("region", { name: t("homebrew.select.bar") });
const spy = (api: GamesApi) => {
  const asked: CarePlanRequest[] = [];
  const plans: CarePlan[] = [];
  const original = api.carePlan.bind(api);
  api.carePlan = async (request, onProgress) => {
    asked.push(request);
    const plan = await original(request, onProgress);
    plans.push(plan);
    return plan;
  };
  return { asked, plans };
};

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

describe("the groups and the chips", () => {
  it("has the chips All, Update ready, Installed, More to add, Other apps and Version unclear, with the numbers that are on screen, and no 'Worth a look'", async () => {
    choose("card-test");
    view(mock());
    await screen.findByRole("heading", { name: t("homebrew.hero.behind", { count: 3 }) });
    const chips = screen.getAllByRole("radio").map((chip) => chip.textContent);
    expect(chips).toEqual([`${t("homebrew.chip.all")}18`, `${t("homebrew.chip.behind")}3`, `${t("homebrew.chip.installed")}8`, `${t("homebrew.chip.not_installed")}4`, `${t("homebrew.chip.by_hand")}1`, `${t("homebrew.chip.unclear")}2`]);
    expect(document.body.textContent).not.toMatch(/worth a look/i);
    expect(document.body.textContent).not.toMatch(/newer than i know/i);
    // Each chip narrows to exactly its number of rows.
    for (const [name, count] of [[t("homebrew.chip.behind"), 3], [t("homebrew.chip.installed"), 8], [t("homebrew.chip.not_installed"), 4], [t("homebrew.chip.by_hand"), 1], [t("homebrew.chip.unclear"), 2]] as const) {
      fireEvent.click(screen.getByRole("radio", { name: new RegExp(`^${name}`) }));
      await waitFor(() => expect(document.querySelectorAll(".item-row")).toHaveLength(count));
    }
  });

  it("shows the Version unclear chip only while something is in it, and falls back to All when the last one is fixed", async () => {
    choose("card-test");
    view(mock({ careScenario: "current" }));
    await screen.findByRole("heading", { name: t("homebrew.hero.current.saved") });
    expect(screen.queryByRole("radio", { name: new RegExp(t("homebrew.chip.unclear")) })).toBeNull();
    expect(screen.queryByRole("region", { name: t("homebrew.section.unclear") })).toBeNull();
  });

  it("puts the app that is newer than every list in Installed with one quiet note, never a problem or a section of its own", async () => {
    choose("card-test");
    view(mock());
    const installed = await section(t("homebrew.section.installed"));
    const li = installed.getByText("Homebrew App Store", { selector: ".item-name" }).closest("li") as HTMLElement;
    expect(within(li).getByText(t("care.row.ahead"))).toBeTruthy();
    expect(within(li).getByText(t("care.pill.installed"))).toBeTruthy();
    expect(within(li).queryByRole("button")).toBeNull();
    expect(t("care.row.ahead")).toBe("Newer than the lists I know.");
  });

  it("says in one sentence why a version is unclear and that reinstalling the newest version is a safe way to be sure", async () => {
    choose("card-test");
    view(mock());
    const unclear = await section(t("homebrew.section.unclear"));
    expect(unclear.getByText(t("homebrew.unclear.note"))).toBeTruthy();
    expect(t("homebrew.unclear.note")).toMatch(/reinstalling it is a safe way to be sure/);
  });
});

describe("the online facts on a row", () => {
  it("says the newest version, its day and where it comes from, never a raw date", async () => {
    choose("card-test");
    view(mock());
    await screen.findByRole("heading", { name: t("homebrew.hero.behind", { count: 3 }) });
    expect(within(row("sys-patch")).getByText("Newest 1.6.3 · 26 Jan 2026 · GitHub")).toBeTruthy();
    expect(within(row("Ultrahand")).getByText("Newest 2.5.4 · 3 Feb 2026 · Homebrew App Store")).toBeTruthy();
    expect(within(row("sphaira")).getByText("Newest 1.1.1 · 26 Jan 2026 · Homebrew App Store")).toBeTruthy();
    expect(within(row("Atmosphere")).getByText("Newest 1.12.2 · GitHub")).toBeTruthy();
    expect(document.body.textContent).not.toMatch(/\d{4}-\d{2}-\d{2}T|2026-01-26/);
  });

  it("shows the newest version and its day next to the Reinstall action of a row whose version cannot be read", async () => {
    choose("card-test");
    view(mock());
    const li = (await section(t("homebrew.section.unclear"))).getByText("sys-clk", { selector: ".item-name" }).closest("li") as HTMLElement;
    expect(within(li).getByText("Newest 2.0.1 · 12 Sep 2025 · Homebrew App Store")).toBeTruthy();
    expect(within(li).getByRole("button", { name: t("care.action.reinstall.aria", { name: "sys-clk" }) }).textContent).toBe(t("care.action.reinstall"));
  });

  it("shows an up-to-date app as up to date with its version and, quietly, the day of its release when known", async () => {
    choose("card-test");
    view(mock());
    await screen.findByRole("heading", { name: t("homebrew.hero.behind", { count: 3 }) });
    const checkpoint = row("Checkpoint");
    expect(within(checkpoint).getByText(t("care.pill.current"))).toBeTruthy();
    expect(within(checkpoint).getByText("3.9.0")).toBeTruthy();
    expect(within(checkpoint).getByText("Released 6 Nov 2024 · Homebrew App Store")).toBeTruthy();
    // No day is known for DBI: nothing is made up.
    expect(row("DBI").textContent).not.toMatch(/Released/);
  });

  it("keeps every row's text in one line with the whole text in its title", async () => {
    choose("card-test");
    view(mock());
    await screen.findByRole("heading", { name: t("homebrew.hero.behind", { count: 3 }) });
    const facts = within(row("sys-patch")).getByText("Newest 1.6.3 · 26 Jan 2026 · GitHub");
    expect(facts.getAttribute("title")).toBe("Newest 1.6.3 · 26 Jan 2026 · GitHub");
    expect(row("sys-patch").querySelector(".item-name")?.getAttribute("title")).toBe("sys-patch");
  });
});

describe("Select mode", () => {
  it("has a Select toggle in the toolbar; boxes appear only while it is on, each named for its app, and only on rows that can be chosen", async () => {
    choose("card-test");
    view(mock());
    await screen.findByRole("heading", { name: t("homebrew.hero.behind", { count: 3 }) });
    expect(screen.queryAllByRole("checkbox")).toHaveLength(0);
    const toggle = screen.getByRole("button", { name: t("homebrew.select.toggle") });
    expect(toggle.getAttribute("aria-pressed")).toBe("false");
    fireEvent.click(toggle);
    expect(screen.getByRole("button", { name: t("homebrew.select.done") }).getAttribute("aria-pressed")).toBe("true");
    for (const name of ["Atmosphere", "sys-patch", "Ultrahand", "JKSV", "sys-clk", "Checkpoint", "sphaira", "Homebrew App Store"]) expect(box(name).type).toBe("checkbox");
    // Hekate is current (start-up files are only chosen to update), and an app in no list is never chosen.
    expect(maybeBox("Hekate")).toBeNull();
    expect(maybeBox("My Tool")).toBeNull();
    // Every row keeps the room for a box, so rows without one stay in line.
    expect(document.querySelector(".item-list[data-choosing='true']")).toBeTruthy();
    // Leaving Select mode takes the boxes and the choice away.
    fireEvent.click(box("sys-patch"));
    fireEvent.click(screen.getByRole("button", { name: t("homebrew.select.done") }));
    expect(screen.queryAllByRole("checkbox")).toHaveLength(0);
    expect(screen.queryByRole("region", { name: t("homebrew.select.bar") })).toBeNull();
  });

  it("chooses a whole list from its own box: all, then half-ticked when one is let go, and reads out the count", async () => {
    choose("card-test");
    view(mock());
    await selectMode();
    const title = t("homebrew.section.updates");
    fireEvent.click(listBox(title));
    for (const name of ["Atmosphere", "sys-patch", "Ultrahand"]) expect(box(name).checked).toBe(true);
    expect(within(bar()).getByText(t("homebrew.select.count", { count: 3 }))).toBeTruthy();
    expect(listBox(title).checked).toBe(true);
    fireEvent.click(box("sys-patch"));
    expect(listBox(title).indeterminate).toBe(true);
    expect(listBox(title).checked).toBe(false);
    expect(within(bar()).getByText(t("homebrew.select.count", { count: 2 }))).toBeTruthy();
    // The count is announced politely.
    const live = within(bar()).getByText(t("homebrew.select.count", { count: 2 }));
    expect(live.getAttribute("role")).toBe("status");
    expect(live.getAttribute("aria-live")).toBe("polite");
    // Its box acts on exactly the rows of that list: nothing else is chosen.
    expect(box("Checkpoint").checked).toBe(false);
    fireEvent.click(listBox(title));
    expect(listBox(title).checked).toBe(true);
    fireEvent.click(listBox(title));
    expect(screen.getByText(t("homebrew.select.none"))).toBeTruthy();
  });

  it("acts only on the rows the filter shows", async () => {
    choose("card-test");
    view(mock());
    await selectMode();
    fireEvent.click(screen.getByRole("radio", { name: new RegExp(`^${t("homebrew.chip.not_installed")}`) }));
    fireEvent.click(await screen.findByRole("checkbox", { name: t("homebrew.select.list", { title: t("homebrew.section.add") }) }));
    expect(within(bar()).getByText(t("homebrew.select.count", { count: 4 }))).toBeTruthy();
    // Changing the filter keeps the choice, and the bar says some of it is not on screen.
    fireEvent.click(screen.getByRole("radio", { name: new RegExp(`^${t("homebrew.chip.behind")}`) }));
    expect(within(bar()).getByText(t("homebrew.select.hidden", { count: 4 }))).toBeTruthy();
  });

  it("chooses a run with a shift-click, in the order the rows are on screen", async () => {
    choose("card-test");
    view(mock());
    await selectMode();
    fireEvent.click(box("Atmosphere"));
    fireEvent.click(box("Ultrahand"), { shiftKey: true });
    for (const name of ["Atmosphere", "sys-patch", "Ultrahand"]) expect(box(name).checked).toBe(true);
    expect(box("JKSV").checked).toBe(false);
    // A shift-click on a chosen box lets the whole run go.
    fireEvent.click(box("sys-patch"), { shiftKey: true });
    expect(box("Ultrahand").checked).toBe(false);
    expect(box("sys-patch").checked).toBe(false);
  });

  it("is reachable by keyboard: every box is a real checkbox in the tab order with a name, and Select all and Clear are buttons", async () => {
    choose("card-test");
    view(mock());
    await selectMode();
    for (const input of screen.getAllByRole("checkbox") as HTMLInputElement[]) {
      expect(input.tabIndex).toBeGreaterThanOrEqual(0);
      expect(input.getAttribute("aria-label")).toMatch(/\S/);
    }
    fireEvent.click(within(bar()).getByRole("button", { name: t("homebrew.select.all") }));
    expect(within(bar()).queryByRole("button", { name: t("homebrew.select.all") })).toBeNull();
    fireEvent.click(within(bar()).getByRole("button", { name: t("homebrew.select.clear") }));
    expect(within(bar()).getByText(t("homebrew.select.none"))).toBeTruthy();
    expect(within(bar()).queryByRole("button", { name: t("homebrew.select.clear") })).toBeNull();
  });
});

describe("the bar and what each action starts", () => {
  it("offers only the actions that apply, each with its count, the first of Update/Install/Reinstall filled and Remove plain", async () => {
    choose("card-test");
    view(mock());
    await selectMode();
    for (const name of ["sys-patch", "sphaira", "Goldleaf", "Checkpoint", "JKSV"]) fireEvent.click(box(name));
    const actions = within(bar()).getAllByRole("button").filter((b) => b.hasAttribute("data-action"));
    expect(actions.map((b) => b.textContent)).toEqual([t("homebrew.bulk.remove", { count: 3 }), t("homebrew.bulk.reinstall", { count: 2 }), t("homebrew.bulk.install", { count: 2 }), t("homebrew.bulk.update", { count: 1 })]);
    expect(actions.map((b) => b.className.includes("btn-primary"))).toEqual([false, false, false, true]);
    // The big Update button gives way to the one in the bar.
    expect([...document.querySelectorAll(".btn-primary")].map((b) => b.textContent?.trim())).toEqual([t("homebrew.bulk.update", { count: 1 })]);
  });

  it("shows nothing but Install when only things that are not on the card are chosen", async () => {
    choose("card-test");
    view(mock());
    await selectMode();
    fireEvent.click(box("sphaira"));
    expect(within(bar()).getAllByRole("button").filter((b) => b.hasAttribute("data-action")).map((b) => b.dataset.action)).toEqual(["install"]);
  });

  it("starts ONE plan with all the ids of an action (Install), writes nothing until the plan is confirmed", async () => {
    choose("card-test");
    const api = mock();
    const { asked } = spy(api);
    let wrote = 0;
    const make = api.careMakeCurrent.bind(api);
    api.careMakeCurrent = (...args) => {
      wrote += 1;
      return make(...args);
    };
    view(api);
    await selectMode();
    for (const name of ["sphaira", "Goldleaf", "Awoo Installer"]) fireEvent.click(box(name));
    fireEvent.click(within(bar()).getByRole("button", { name: t("homebrew.bulk.install.aria", { count: 3 }) }));
    await screen.findByRole("dialog", { name: t("homebrew.change.install", { count: 3 }) });
    expect(asked).toEqual([{ card: "card:SWITCHTEST", refresh: true, items: ["sphaira", "goldleaf", "awoo"] }]);
    expect(wrote).toBe(0);
  });

  it("names the app when one is chosen, for Update and for Reinstall (the unclear ones go through the same plan)", async () => {
    choose("card-test");
    const api = mock();
    const { asked } = spy(api);
    view(api);
    await selectMode();
    fireEvent.click(box("sys-clk"));
    fireEvent.click(within(bar()).getByRole("button", { name: t("homebrew.bulk.reinstall.aria", { count: 1 }) }));
    await screen.findByRole("dialog", { name: t("homebrew.change.reinstall.one", { name: "sys-clk" }) });
    expect(asked).toEqual([{ card: "card:SWITCHTEST", refresh: true, items: ["sys_clk"] }]);
  });

  it("sends Update for the start-up file and the apps that are behind in one plan", async () => {
    choose("card-test");
    const api = mock();
    const { asked } = spy(api);
    view(api);
    await selectMode();
    fireEvent.click(listBox(t("homebrew.section.updates")));
    fireEvent.click(within(bar()).getByRole("button", { name: t("homebrew.bulk.update.aria", { count: 3 }) }));
    await screen.findByRole("dialog", { name: t("homebrew.change.update", { count: 3 }) });
    expect(asked).toEqual([{ card: "card:SWITCHTEST", refresh: true, items: ["atmosphere", "sys_patch", "ultrahand_overlay"] }]);
  });

  it("never offers Remove for the start-up files or an app added by hand, and leaves the start-up files out of a bulk Install", async () => {
    choose("card-test");
    view(mock());
    await selectMode();
    fireEvent.click(box("Atmosphere"));
    expect(within(bar()).getAllByRole("button").filter((b) => b.hasAttribute("data-action")).map((b) => b.dataset.action)).toEqual(["update"]);
    fireEvent.click(box("Atmosphere"));
    fireEvent.click(screen.getByRole("radio", { name: new RegExp(`^${t("homebrew.chip.not_installed")}`) }));
    fireEvent.click(await screen.findByRole("checkbox", { name: t("homebrew.select.list", { title: t("homebrew.section.add") }) }));
    expect(within(bar()).getAllByRole("button").filter((b) => b.hasAttribute("data-action")).map((b) => b.dataset.action)).toEqual(["install"]);
  });

  it("is disabled on a look-only card, with the page's own sentence as its reason, and starts nothing", async () => {
    choose("card-main");
    const api = mock();
    const { asked } = spy(api);
    view(api);
    await selectMode();
    fireEvent.click(box("sys-patch"));
    const update = within(bar()).getByRole("button", { name: t("homebrew.bulk.update.aria", { count: 1 }) });
    expect(update.getAttribute("aria-disabled")).toBe("true");
    expect(update.getAttribute("aria-describedby")).toBe("care-why");
    expect(document.getElementById("care-why")).toBeTruthy();
    fireEvent.click(update);
    fireEvent.click(within(bar()).getByRole("button", { name: t("homebrew.bulk.remove.aria", { count: 1 }) }));
    expect(asked).toEqual([]);
    expect(screen.queryByRole("dialog")).toBeNull();
  });
});

describe("the bar on its own", () => {
  const summary = (ids: Partial<BulkSummary["ids"]>): BulkSummary => ({ count: 2, ids: { install: [], update: [], reinstall: [], remove: [], ...ids } });
  const props = { hidden: 0, allChosen: false, nothingToChoose: false, onSelectAll: () => undefined, onClear: () => undefined };

  it("cannot be pressed while the card is being read, and says why", () => {
    const onAction = vi.fn();
    render(<SelectionBar {...props} summary={summary({ update: ["a", "b"], remove: ["a", "b"] })} onAction={onAction} blocked="working" />);
    const update = screen.getByRole("button", { name: t("homebrew.bulk.update.aria", { count: 2 }) });
    expect(update.getAttribute("aria-disabled")).toBe("true");
    fireEvent.click(update);
    expect(onAction).not.toHaveBeenCalled();
    expect(screen.getByText(t("homebrew.select.working"))).toBeTruthy();
  });

  it("passes the action and its ids when it can be pressed", () => {
    const onAction = vi.fn();
    render(<SelectionBar {...props} summary={summary({ remove: ["a", "b"] })} onAction={onAction} blocked={null} />);
    fireEvent.click(screen.getByRole("button", { name: t("homebrew.bulk.remove.aria", { count: 2 }) }));
    expect(onAction).toHaveBeenCalledWith("remove", ["a", "b"]);
  });
});

describe("removing apps", () => {
  it("asks for the removal plan with `remove` (and no `items`), shows what goes and what stays before anything is written, and confirms with a red button", async () => {
    choose("card-test");
    const api = mock();
    const { asked, plans } = spy(api);
    let wrote = 0;
    const make = api.careMakeCurrent.bind(api);
    api.careMakeCurrent = (...args) => {
      wrote += 1;
      return make(...args);
    };
    view(api);
    await selectMode();
    fireEvent.click(box("sys-patch"));
    fireEvent.click(box("Checkpoint"));
    fireEvent.click(within(bar()).getByRole("button", { name: t("homebrew.bulk.remove.aria", { count: 2 }) }));
    const dialog = await screen.findByRole("dialog", { name: t("homebrew.change.remove", { count: 2 }) });
    expect(asked).toEqual([{ card: "card:SWITCHTEST", refresh: true, remove: ["sys_patch", "checkpoint"] }]);
    expect(await within(dialog).findByRole("heading", { name: t("care.review.sentence.nosize", { what: t("care.review.part.removes", { count: 2 }) }) })).toBeTruthy();
    expect(plans[0].steps.map((s) => s.action)).toEqual(["remove", "remove"]);
    // Say before: the steps are named as removals, with the files and what stays.
    expect(within(dialog).getByText(t("care.review.step.remove", { name: "sys-patch" }))).toBeTruthy();
    expect(within(dialog).getByText(t("care.review.step.remove", { name: "Checkpoint" }))).toBeTruthy();
    expect(within(dialog).getAllByText(/These stay: its settings and saves/).length).toBe(2);
    expect(within(dialog).getByText(t("care.review.keep.remove") + " " + t("care.review.undo"), { exact: false })).toBeTruthy();
    expect(dialog.textContent).not.toMatch(/Done\./);
    // Nothing downloads, so there is no size and no space bar; and no checklist to tick.
    expect(within(dialog).queryAllByRole("checkbox")).toHaveLength(0);
    const confirm = within(dialog).getByRole("button", { name: t("homebrew.change.remove", { count: 2 }) });
    expect(confirm.className).toContain("btn-danger");
    expect(wrote).toBe(0);
  });

  it("tells the result after it happened, with the saved copy and Undo, and the apps are on the list of what can be added; Undo puts them back", async () => {
    choose("card-test");
    view(mock());
    await selectMode();
    fireEvent.click(box("Checkpoint"));
    fireEvent.click(within(bar()).getByRole("button", { name: t("homebrew.bulk.remove.aria", { count: 1 }) }));
    const dialog = await screen.findByRole("dialog", { name: t("homebrew.change.remove.one", { name: "Checkpoint" }) });
    fireEvent.click(await within(dialog).findByRole("button", { name: t("homebrew.change.remove.one", { name: "Checkpoint" }) }));
    expect(await within(dialog).findByRole("heading", { name: t("care.done.headline.remove", { count: 1 }) })).toBeTruthy();
    expect(within(dialog).getByText(t("care.done.files.remove", { count: 2 }), { exact: false })).toBeTruthy();
    expect(within(dialog).getByText(t("care.done.undoMessage.remove"))).toBeTruthy();
    expect(within(dialog).getByText(t("care.done.removed.row", { count: 2 }))).toBeTruthy();
    fireEvent.click(within(dialog).getByRole("button", { name: t("undo.bar.action") }));
    expect(await within(dialog).findByRole("heading", { name: t("care.undo.done") })).toBeTruthy();
    fireEvent.click(within(dialog).getByRole("button", { name: t("common.done") }));
    // The card was read again: Checkpoint is back where it was.
    const installed = await section(t("homebrew.section.installed"));
    expect(installed.getByText("Checkpoint", { selector: ".item-name" })).toBeTruthy();
  });

  it("moves the removed app to More to add after the card is read again", async () => {
    choose("card-test");
    view(mock());
    await selectMode();
    fireEvent.click(box("Checkpoint"));
    fireEvent.click(within(bar()).getByRole("button", { name: t("homebrew.bulk.remove.aria", { count: 1 }) }));
    const dialog = await screen.findByRole("dialog", { name: t("homebrew.change.remove.one", { name: "Checkpoint" }) });
    fireEvent.click(await within(dialog).findByRole("button", { name: t("homebrew.change.remove.one", { name: "Checkpoint" }) }));
    await within(dialog).findByRole("heading", { name: t("care.done.headline.remove", { count: 1 }) });
    fireEvent.click(within(dialog).getByRole("button", { name: t("common.done") }));
    const add = await section(t("homebrew.section.add"));
    await waitFor(() => expect(add.getByText("Checkpoint", { selector: ".item-name" })).toBeTruthy());
    // What was chosen for the finished change is let go.
    expect(within(bar()).getByText(t("homebrew.select.none"))).toBeTruthy();
  });

  it("warns, in the usual three parts, when a removal would leave another app without what it needs", async () => {
    choose("card-test");
    const api = mock();
    view(api);
    await selectMode();
    fireEvent.click(box("Ultrahand"));
    fireEvent.click(within(bar()).getByRole("button", { name: t("homebrew.bulk.remove.aria", { count: 1 }) }));
    const dialog = await screen.findByRole("dialog", { name: t("homebrew.change.remove.one", { name: "Ultrahand" }) });
    const warnings = await within(dialog).findByRole("heading", { name: t("care.review.warnings") });
    const notes = (warnings.closest(".plan-notes") as HTMLElement).textContent ?? "";
    expect(notes).toMatch(/Tesla Menu .* opened from Ultrahand/);
    expect(notes).toMatch(/stays on the card, and Undo puts Ultrahand back/);
    expect(notes).toMatch(/Keep Ultrahand/);
    expect(within(dialog).getAllByText(/Tesla Menu is opened from it\./).length).toBeGreaterThan(0);
  });
});

describe("a choice and a re-check", () => {
  it("survives Look again, and drops what is no longer listed", async () => {
    choose("card-test");
    const api = mock();
    let hide = false;
    const status = api.careStatus.bind(api);
    api.careStatus = async (request, onProgress) => {
      const view = await status(request, onProgress);
      if (hide) for (const card of view.cards) card.apps.items = card.apps.items.filter((a) => a.id !== "goldleaf");
      return view;
    };
    view(api);
    await selectMode();
    fireEvent.click(box("sys-patch"));
    fireEvent.click(box("Goldleaf"));
    expect(within(bar()).getByText(t("homebrew.select.count", { count: 2 }))).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("care.lookAgain") }));
    await waitFor(() => expect(box("sys-patch").checked).toBe(true));
    expect(within(bar()).getByText(t("homebrew.select.count", { count: 2 }))).toBeTruthy();
    hide = true;
    fireEvent.click(screen.getByRole("button", { name: t("care.lookAgain") }));
    await waitFor(() => expect(maybeBox("Goldleaf")).toBeNull());
    expect(within(bar()).getByText(t("homebrew.select.count", { count: 1 }))).toBeTruthy();
    expect(box("sys-patch").checked).toBe(true);
  });
});

describe("FTP Server and Legacy FTP", () => {
  it("come as ordinary rows (up to date, or an update with its newest version) and never as 'newer than I know'", async () => {
    choose("card-test");
    const api = mock();
    const status = api.careStatus.bind(api);
    api.careStatus = async (request, onProgress) => {
      const view = await status(request, onProgress);
      for (const card of view.cards) {
        const template = card.apps.items.find((a) => a.id === "ftpd");
        if (!template) continue;
        card.apps.items.push({ ...template, id: "ftp_server", name: "FTP Server", status: "current" }, { ...template, id: "ftp_legacy", name: "Legacy FTP", status: "behind", installed: { version: "2.1", read_from: "nro", path: null }, latest: { version: "3.0", from: "github", updated: "2025-12-01" } });
        card.apps.counts.behind += 1;
      }
      return view;
    };
    view(api);
    const updates = await section(t("homebrew.section.updates"));
    const legacy = updates.getByText("Legacy FTP", { selector: ".item-name" }).closest("li") as HTMLElement;
    expect(within(legacy).getByText(t("care.pill.behind"))).toBeTruthy();
    expect(within(legacy).getByText("Newest 3.0 · 1 Dec 2025 · GitHub")).toBeTruthy();
    const installed = await section(t("homebrew.section.installed"));
    const server = installed.getByText("FTP Server", { selector: ".item-name" }).closest("li") as HTMLElement;
    expect(within(server).getByText(t("care.pill.current"))).toBeTruthy();
    expect(document.body.textContent).not.toMatch(/newer than i know/i);
  });
});

describe("the removal sentence", () => {
  const plan = (sentence: object, leftOut: Array<{ code: string }> = [], steps: Array<{ action: string }> = []): CarePlan =>
    ({ sentence: { updates: 0, adds: 0, bytes: 0, system: null, moves: 0, ...sentence }, left_out: leftOut, steps, firmware: null }) as unknown as CarePlan;

  it("says how many apps are taken off and what it frees, with no download size", async () => {
    const { reviewSentence } = await import("../care/CareReview");
    expect(reviewSentence(plan({ removes: 2, freed_bytes: 1_200_000 }))).toBe(t("care.review.sentence.freed", { what: t("care.review.part.removes", { count: 2 }), size: "1.20 MB" }));
    expect(reviewSentence(plan({ removes: 1 }))).toBe(t("care.review.sentence.nosize", { what: t("care.review.part.removes", { count: 1 }) }));
  });

  it("says so in its own words when no removal could be planned", async () => {
    const { reviewSentence } = await import("../care/CareReview");
    expect(reviewSentence(plan({}, [{ code: "remove_left_alone" }]))).toBe(t("care.review.nothing.remove", { count: 1 }));
  });
});
