// @vitest-environment jsdom
// ./src/views/care/replaceBuild.test.tsx
/**
 * "Use the newest build": where the engine cannot prove which build on the card is older, it keeps the app and offers the newest known good build as the
 * person's own choice (the file is saved first, Undo puts it back), with the file dates as a quiet clue. Against the mock engine, which follows the real
 * engine's rules on the owner's SWITCH2 (JKSV kept loose in `switch/`): the note, the button, the plan made again with `replace` and every other choice kept,
 * and the Homebrew rows that say what the engine found.
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import type { CarePlan, CarePlanRequest } from "../../api/careTypes";
import { mockCareStatus } from "../../api/mockCare";
import { mockCarePlan } from "../../api/mockCareChange";
import { buildSysnandCard } from "../../api/mockData";
import { ToastProvider } from "../../components/kit";
import { GamesProvider } from "../games/GamesContext";
import { HomebrewView } from "../homebrew/HomebrewView";
import { MySdView } from "./MySdView";

function Providers({ api, children }: { api: GamesApi; children: ReactNode }) {
  return (
    <GamesApiProvider api={api}>
      <ToastProvider>
        <GamesProvider>{children}</GamesProvider>
      </ToastProvider>
    </GamesApiProvider>
  );
}

const mock = () => createMockApi({ delayMs: 0, switch2Card: true });
const mySd = (api: GamesApi) =>
  render(
    <Providers api={api}>
      <MySdView openGames={() => undefined} openLibrary={() => undefined} openHealth={() => undefined} openHomebrew={() => undefined} openSystem={() => undefined} />
    </Providers>,
  );
const homebrew = (api: GamesApi) =>
  render(
    <Providers api={api}>
      <HomebrewView openSystem={() => undefined} />
    </Providers>,
  );
const pick = (name: string) => t("care.choose.pick", { name });
const box = (dialog: HTMLElement, name: string) => within(dialog).getByRole("checkbox", { name: pick(name) }) as HTMLInputElement;

beforeEach(() => {
  window.localStorage.clear();
  window.localStorage.setItem("ssm.selectedCard", "card-switch2");
});
afterEach(cleanup);

/** The plan requests the screen made, and the plans the engine answered. */
function spy(api: GamesApi) {
  const asked: CarePlanRequest[] = [];
  const plans: CarePlan[] = [];
  const plan = api.carePlan.bind(api);
  api.carePlan = async (request, onProgress) => {
    asked.push(request);
    const made = await plan(request, onProgress);
    plans.push(made);
    return made;
  };
  return { asked, plans };
}

async function openReview() {
  fireEvent.click(await screen.findByRole("button", { name: /^Update all \d+$|^Make this card current$/ }));
  const dialog = await screen.findByRole("dialog", { name: t("care.action.makeCurrent") });
  await within(dialog).findByRole("checkbox", { name: pick("Checkpoint") });
  return dialog;
}

const panelOf = (dialog: HTMLElement) => within(dialog).getByRole("heading", { name: t("care.review.notUpdated") }).closest(".care-not-updated") as HTMLElement;
const replaceName = (name: string) => t("care.choose.replace.aria", { name });

describe("the mock engine offers the newest build the way the real one does", () => {
  const card = buildSysnandCard();
  const status = () => mockCareStatus(card, "updates", false, "2026-12-19T10:00:00Z");

  it("keeps the app with a different_build note that carries replace_id and a clue, and does not plan it", () => {
    const plan = mockCarePlan(status(), { card: "card:SWITCH2" }, "2026-12-19T10:00:00Z");
    const note = plan.left_out.find((n) => n.code === "different_build");
    expect(note).toMatchObject({ item: "jksv", name: "JKSV", replace_id: "jksv" });
    expect(note?.clue).toContain("dated");
    expect(plan.steps.some((s) => s.id === "jksv")).toBe(false);
    const choice = plan.choices.find((c) => c.id === "jksv");
    expect(choice).toMatchObject({ applicable: false, selected: false });
    expect(choice?.skipped).toEqual(note);
  });

  it("plans the app as an ordinary update, with no note, when its id is in replace, and the item count goes up", () => {
    const before = mockCarePlan(status(), { card: "card:SWITCH2" }, "2026-12-19T10:00:00Z");
    const after = mockCarePlan(status(), { card: "card:SWITCH2", replace: ["jksv"] }, "2026-12-19T10:00:00Z");
    expect(after.left_out.some((n) => n.code === "different_build")).toBe(false);
    expect(after.steps.find((s) => s.id === "jksv")).toMatchObject({ kind: "app", action: "update", from: "2023-01-01", to: "20240501" });
    expect(after.choices.find((c) => c.id === "jksv")).toMatchObject({ applicable: true, selected: true, unordered: false, skipped: null });
    expect(after.sentence.updates).toBe(before.sentence.updates + 1);
  });

  it("does not plan it when it was not asked for, even with replace", () => {
    const plan = mockCarePlan(status(), { card: "card:SWITCH2", items: ["atmosphere"], replace: ["jksv"] }, "2026-12-19T10:00:00Z");
    expect(plan.steps.some((s) => s.id === "jksv")).toBe(false);
  });
});

describe("Use the newest build in the review", () => {
  it("shows the clue as quiet text, a secondary button named for the app, and the safety sentence under it", async () => {
    mySd(mock());
    const dialog = await openReview();
    const panel = panelOf(dialog);
    expect(within(panel).getByText("JKSV")).toBeTruthy();
    expect(panel.textContent).toContain("a different build of JKSV");
    const clue = panel.querySelector(".care-note-clue") as HTMLElement;
    expect(clue.textContent).toContain("1 January 2023");
    const button = within(panel).getByRole("button", { name: replaceName("JKSV") });
    expect(button.textContent).toBe(t("care.choose.replace"));
    expect(button.className).not.toMatch(/btn-primary/);
    // The safety sentence is under it, and the button points at it for screen readers.
    const safe = within(panel).getByText(t("care.choose.replace.safe"));
    expect(button.getAttribute("aria-describedby")).toBe(safe.id);
    // Next to the quiet one, which is still there.
    expect(within(panel).getByRole("button", { name: t("care.choose.leaveAlone.aria", { name: "JKSV" }) })).toBeTruthy();
    // Not a tick, and not said a second time under "Left out".
    expect(within(dialog).queryByRole("checkbox", { name: pick("JKSV") })).toBeNull();
    expect(dialog.textContent?.match(/a different build of JKSV/g)?.length).toBe(1);
  });

  it("is reachable and pressed with the keyboard like the other buttons", async () => {
    mySd(mock());
    const dialog = await openReview();
    const button = within(panelOf(dialog)).getByRole("button", { name: replaceName("JKSV") }) as HTMLButtonElement;
    expect(button.tagName).toBe("BUTTON");
    expect(button.type).toBe("button");
    expect(button.tabIndex).toBeGreaterThanOrEqual(0);
    button.focus();
    expect(document.activeElement).toBe(button);
  });

  it("plans again with replace and every other choice kept; the note goes and the app is ticked in the plan with its new version", async () => {
    const api = mock();
    const seen = spy(api);
    mySd(api);
    const dialog = await openReview();
    const before = seen.plans[seen.plans.length - 1];
    const keptTicked = before.choices.filter((c) => c.selected).map((c) => c.id);
    expect(keptTicked.length).toBeGreaterThan(3);
    fireEvent.click(within(panelOf(dialog)).getByRole("button", { name: replaceName("JKSV") }));
    await waitFor(() => expect(seen.asked).toHaveLength(2));
    const request = seen.asked[1];
    expect(request.replace).toEqual(["jksv"]);
    expect([...(request.items ?? [])].sort()).toEqual([...keptTicked, "jksv"].sort());
    expect(request.card).toBe("card:SWITCH2");
    // The note is gone; the app is a ticked row with its new version, and what was ticked stays ticked.
    await waitFor(() => expect(within(dialog).queryByRole("button", { name: replaceName("JKSV") })).toBeNull());
    await waitFor(() => expect(box(dialog, "JKSV").disabled).toBe(false));
    expect(box(dialog, "JKSV").checked).toBe(true);
    for (const id of keptTicked) expect(seen.plans[1].choices.find((c) => c.id === id)?.selected).toBe(true);
    expect(within(dialog).getByText(/20240501/)).toBeTruthy();
    const after = seen.plans[1];
    expect(after.steps.find((s) => s.id === "jksv")?.to).toBe("20240501");
    expect(after.sentence.updates).toBe(before.sentence.updates + 1);
    expect(after.left_out.some((n) => n.code === "different_build")).toBe(false);
    expect(dialog.textContent).not.toContain("a different build of JKSV");
  });

  it("keeps the choice when another thing is unticked afterwards, and writes nothing until the plan is confirmed", async () => {
    const api = mock();
    const seen = spy(api);
    const written: string[] = [];
    const apply = api.careMakeCurrent.bind(api);
    api.careMakeCurrent = (card, hash, onProgress) => {
      written.push(hash);
      return apply(card, hash, onProgress);
    };
    mySd(api);
    const dialog = await openReview();
    fireEvent.click(within(panelOf(dialog)).getByRole("button", { name: replaceName("JKSV") }));
    await waitFor(() => expect(seen.asked).toHaveLength(2));
    await waitFor(() => expect(box(dialog, "JKSV").disabled).toBe(false));
    fireEvent.click(box(dialog, "Moonlight"));
    await waitFor(() => expect(seen.asked).toHaveLength(3));
    expect(seen.asked[2].replace).toEqual(["jksv"]);
    expect(seen.asked[2].items).toContain("jksv");
    expect(seen.asked[2].items).not.toContain("moonlight_switch");
    await waitFor(() => expect(box(dialog, "Moonlight").checked).toBe(false));
    expect(box(dialog, "JKSV").checked).toBe(true);
    expect(written).toEqual([]);
  });
});

describe("Use the newest build when one thing was asked for", () => {
  it("is offered in the plain list, plans that thing again with replace, and the note goes", async () => {
    const api = mock();
    const seen = spy(api);
    homebrew(api);
    const look = within(await screen.findByRole("region", { name: t("homebrew.section.unclear", { count: 2 }) }));
    fireEvent.click(within(look.getByText("JKSV").closest("li") as HTMLElement).getByRole("button", { name: t("care.action.updateTo.aria", { name: "JKSV", version: "20240501" }) }));
    const dialog = await screen.findByRole("dialog");
    const button = await within(dialog).findByRole("button", { name: replaceName("JKSV") });
    expect(seen.asked[0]).toEqual({ card: "card:SWITCH2", refresh: true, items: ["jksv"] });
    expect(dialog.querySelector(".care-note-clue")?.textContent).toContain("dated");
    expect(within(dialog).getByText(t("care.choose.replace.safe"))).toBeTruthy();
    fireEvent.click(button);
    await waitFor(() => expect(seen.asked).toHaveLength(2));
    expect(seen.asked[1]).toEqual({ card: "card:SWITCH2", refresh: true, items: ["jksv"], replace: ["jksv"] });
    await waitFor(() => expect(within(dialog).queryByRole("button", { name: replaceName("JKSV") })).toBeNull());
    expect(seen.plans[1].steps.map((s) => s.id)).toContain("jksv");
  });
});

describe("the Homebrew rows worth a look say what the engine found", () => {
  const lookRow = async (name: string) => {
    const look = within(await screen.findByRole("region", { name: t("homebrew.section.unclear", { count: 2 }) }));
    return look.getByText(name).closest("li") as HTMLElement;
  };

  it("shows the engine's own sentence as the row's sub line for different, version_unknown and ahead", async () => {
    window.localStorage.setItem("ssm.selectedCard", "card-test");
    const api = createMockApi({ delayMs: 0, extraCards: true });
    const status = api.careStatus.bind(api);
    api.careStatus = async (request, onProgress) => {
      const view = await status(request, onProgress);
      for (const card of view.cards) {
        for (const item of card.apps.items) {
          if (item.id === "jksv") item.reason = { code: "version_differs", message: "JKSV on your card is dated 2023, the newest is dated 2024; I cannot tell which is newer." };
        }
      }
      return view;
    };
    homebrew(api);
    const jksv = await lookRow("JKSV");
    expect(within(jksv).getByText("JKSV on your card is dated 2023, the newest is dated 2024; I cannot tell which is newer.")).toBeTruthy();
    expect(within(jksv).queryByText(t("care.row.differs"))).toBeNull();
    const clk = await lookRow("sys-clk");
    expect(clk.textContent).toContain("sys-clk is on the card, but its version cannot be read from its files.");
  });

  it("keeps the fixed sentences when the engine said nothing", async () => {
    window.localStorage.setItem("ssm.selectedCard", "card-test");
    const api = createMockApi({ delayMs: 0, extraCards: true });
    const status = api.careStatus.bind(api);
    api.careStatus = async (request, onProgress) => {
      const view = await status(request, onProgress);
      for (const card of view.cards) for (const item of card.apps.items) item.reason = { code: item.reason.code, message: "  " };
      return view;
    };
    homebrew(api);
    const jksv = await lookRow("JKSV");
    expect(within(jksv).getByText(t("care.row.differs"))).toBeTruthy();
    const clk = await lookRow("sys-clk");
    expect(clk.textContent).toContain(t("care.row.versionUnreadable"));
  });
});
