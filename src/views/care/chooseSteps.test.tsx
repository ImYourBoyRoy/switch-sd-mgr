// @vitest-environment jsdom
// ./src/views/care/chooseSteps.test.tsx
/**
 * Choosing what "Make this card current" does: every step is a real checkbox, ticked by default; unticking plans again (read-only, the same plan call with the
 * ticked ids) and the sentence, the label, the steps and the hash follow; confirming sends the hash of the plan that is shown; nothing ticked cannot be
 * confirmed and says why; the Home Menu themes follow Atmosphere; the start-up files that go in first for the firmware are locked and say why; and
 * "Leave this one alone" is remembered on the card (and Undo takes it back). Against the mock engine, which follows the real engine's rules.
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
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

const mock = (options: MockOptions = {}) => createMockApi({ delayMs: 0, extraCards: true, ...options });
const view = (api: GamesApi) =>
  render(
    <Providers api={api}>
      <MySdView openGames={() => undefined} openLibrary={() => undefined} openHealth={() => undefined} openHomebrew={() => undefined} openSystem={() => undefined} />
    </Providers>,
  );
const choose = (cardId: string) => window.localStorage.setItem("ssm.selectedCard", cardId);
const pick = (name: string) => t("care.choose.pick", { name });

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

/** The plans the engine made (in order) and the hashes that were confirmed: what the screen asked and what it was allowed to write. */
function spy(api: GamesApi) {
  const asked: CarePlanRequest[] = [];
  const plans: CarePlan[] = [];
  const confirmed: string[] = [];
  const left: Array<{ item: string; stop: boolean }> = [];
  const plan = api.carePlan.bind(api);
  api.carePlan = async (request, onProgress) => {
    asked.push(request);
    const made = await plan(request, onProgress);
    plans.push(made);
    return made;
  };
  const make = api.careMakeCurrent.bind(api);
  api.careMakeCurrent = (card, hash, onProgress) => {
    confirmed.push(hash);
    return make(card, hash, onProgress);
  };
  const leave = api.careLeaveAlone.bind(api);
  api.careLeaveAlone = (request, onProgress) => {
    left.push({ item: request.item, stop: request.stop === true });
    return leave(request, onProgress);
  };
  return { asked, plans, confirmed, left };
}

async function openPlan(count: number) {
  fireEvent.click(await screen.findByRole("button", { name: t("care.hero.action", { count }) }));
  const dialog = await screen.findByRole("dialog", { name: t("care.action.makeCurrent") });
  await within(dialog).findByRole("checkbox", { name: pick("Atmosphere") });
  return dialog;
}

const confirmButton = (dialog: HTMLElement, count: number) => within(dialog).getByRole("button", { name: t("care.confirm.update", { count }) }) as HTMLButtonElement;
const box = (dialog: HTMLElement, name: string) => within(dialog).getByRole("checkbox", { name: pick(name) }) as HTMLInputElement;

describe("every step is a real checkbox", () => {
  it("lists Atmosphere and each app with a checkbox that is ticked, labelled and reachable, and the Home Menu themes without one", async () => {
    choose("card-test");
    view(mock({ careEmummc: false }));
    const dialog = await openPlan(3);
    const boxes = within(dialog).getAllByRole("checkbox") as HTMLInputElement[];
    expect(boxes.map((b) => b.getAttribute("aria-label"))).toEqual([pick("Atmosphere"), pick("sys-patch"), pick("Ultrahand"), pick("JKSV"), pick("sys-clk")]);
    // The two whose newer version cannot be proven are listed, unticked, with the reason: "update everything" never ticks them.
    const [proven, unordered] = [boxes.slice(0, 3), boxes.slice(3)];
    expect(proven.every((b) => b.checked && !b.disabled)).toBe(true);
    expect(unordered.every((b) => !b.checked && !b.disabled)).toBe(true);
    expect(within(dialog).getByText(t("care.choose.unordered", { to: "20240501" }))).toBeTruthy();
    // The themes are not a choice of their own: a linked row says it follows Atmosphere, and it has no box.
    expect(within(dialog).getByText(t("care.choose.themes.atmosphere", { count: 2 }))).toBeTruthy();
    expect(within(dialog).queryByRole("checkbox", { name: pick(t("care.choose.themes")) })).toBeNull();
    // The difference between leaving a thing out this time and leaving it alone for good is said in words.
    expect(within(dialog).getByText(t("care.choose.difference"))).toBeTruthy();
    expect(confirmButton(dialog, 3).disabled).toBe(false);
  });

  it("plans again when one is unticked: the sentence, the steps and the label follow, the old plan cannot be confirmed meanwhile, and the new hash is the one that is sent", async () => {
    choose("card-test");
    const api = mock({ careEmummc: false });
    const seen = spy(api);
    view(api);
    const dialog = await openPlan(3);
    expect(seen.asked).toHaveLength(1);
    const first = seen.plans[0];
    fireEvent.click(box(dialog, "sys-patch"));
    // At once: unticked, "Choosing..." in its fixed place, and the button that would confirm the OLD plan is off.
    expect(box(dialog, "sys-patch").checked).toBe(false);
    expect(within(dialog).getByRole("status", { name: "" }).textContent).toBe(t("care.choose.busy"));
    expect((within(dialog).getByRole("button", { name: /^Update \d+ things?$/ }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(within(dialog).getByRole("button", { name: /^Update \d+ things?$/ }));
    expect(seen.confirmed).toEqual([]);
    // After the pause: one read-only plan for exactly the ticked ids (the same call as the first plan).
    await waitFor(() => expect(seen.asked).toHaveLength(2));
    expect(seen.asked[1]).toMatchObject({ card: "card:SWITCHTEST", refresh: true, items: ["atmosphere", "ultrahand_overlay"] });
    await waitFor(() => expect(confirmButton(dialog, 2).disabled).toBe(false));
    const second = seen.plans[1];
    expect(second.plan_hash).not.toBe(first.plan_hash);
    expect(second.steps.map((s) => s.id)).not.toContain("sys_patch");
    expect(second.sentence.updates).toBe(2);
    expect(dialog.querySelector("#care-review-headline")?.textContent).toContain(t("care.review.part.updates", { count: 2 }));
    expect(within(dialog).queryByText(/sys-patch/, { selector: ".care-step-name" })).toBeNull();
    // Confirming sends the hash of the plan that is shown now.
    fireEvent.click(confirmButton(dialog, 2));
    await waitFor(() => expect(seen.confirmed).toEqual([second.plan_hash]));
  });

  it("makes one plan for a quick run of ticks, for the final selection", async () => {
    choose("card-test");
    const api = mock({ careEmummc: false });
    const seen = spy(api);
    view(api);
    const dialog = await openPlan(3);
    fireEvent.click(box(dialog, "sys-patch"));
    fireEvent.click(box(dialog, "Ultrahand"));
    fireEvent.click(box(dialog, "sys-patch"));
    await waitFor(() => expect(seen.asked).toHaveLength(2));
    expect(seen.asked[1].items).toEqual(["atmosphere", "sys_patch"]);
    await waitFor(() => expect(confirmButton(dialog, 2).disabled).toBe(false));
    expect(seen.asked).toHaveLength(2);
  });

  it("cannot be confirmed with nothing ticked, and says why in plain words", async () => {
    choose("card-test");
    const api = mock({ careEmummc: false });
    const seen = spy(api);
    view(api);
    const dialog = await openPlan(3);
    for (const name of ["Atmosphere", "sys-patch", "Ultrahand"]) fireEvent.click(box(dialog, name));
    await waitFor(() => expect(seen.asked).toHaveLength(2));
    const nothing = within(dialog).getByRole("button", { name: t("care.action.makeCurrent") }) as HTMLButtonElement;
    await waitFor(() => expect(within(dialog).getByText(t("care.choose.nothingTicked"))).toBeTruthy());
    expect(within(dialog).getByRole("heading", { name: t("care.choose.nothing.headline") })).toBeTruthy();
    expect(nothing.disabled).toBe(true);
    expect(nothing.getAttribute("aria-describedby")).toBe("care-confirm-why");
    fireEvent.click(nothing);
    expect(seen.confirmed).toEqual([]);
    // Ticking one again brings the button back.
    fireEvent.click(box(dialog, "Ultrahand"));
    await waitFor(() => expect(confirmButton(dialog, 1).disabled).toBe(false));
  });
});

describe("what follows what, in plain words", () => {
  it("unticking Atmosphere takes its Home Menu themes out and says they stay on", async () => {
    choose("card-test");
    const api = mock({ careEmummc: false });
    view(api);
    const dialog = await openPlan(3);
    fireEvent.click(within(dialog).getByRole("button", { name: /^The order it happens in/ }));
    expect(dialog.querySelector('.care-step[data-kind="cleanup"]')).not.toBeNull();
    fireEvent.click(box(dialog, "Atmosphere"));
    await waitFor(() => expect(confirmButton(dialog, 2).disabled).toBe(false));
    expect(dialog.querySelector('.care-step[data-kind="cleanup"]')).toBeNull();
    expect(within(dialog).queryByText(t("care.choose.themes.atmosphere", { count: 2 }))).toBeNull();
    expect(within(dialog).getByText(/Your Home Menu themes stay on/)).toBeTruthy();
  });

  it("locks Atmosphere to the firmware that needs it, says why, and frees it when the firmware is unticked", async () => {
    choose("card-test");
    const api = mock();
    const seen = spy(api);
    view(api);
    const dialog = await openPlan(3);
    const atmosphere = box(dialog, "Atmosphere");
    expect(atmosphere.disabled).toBe(true);
    expect(atmosphere.checked).toBe(true);
    expect(within(dialog).getByText(t("care.choose.locked.system"))).toBeTruthy();
    expect(seen.plans[0].choices.find((c) => c.id === "atmosphere")).toMatchObject({ locked: true, required_by: ["system_software"] });
    // Hekate is not needed by it; the firmware has a box of its own.
    const system = box(dialog, t("care.review.step.system.emummc", { version: "23.5.0" }));
    expect(system.checked).toBe(true);
    fireEvent.click(system);
    await waitFor(() => expect(seen.asked).toHaveLength(2));
    expect(seen.asked[1].items).not.toContain("system_software");
    await waitFor(() => expect(box(dialog, "Atmosphere").disabled).toBe(false));
    expect(within(dialog).queryByText(t("care.choose.locked.system"))).toBeNull();
    expect(box(dialog, "Atmosphere").checked).toBe(true);
  });
});

describe("Leave this one alone", () => {
  it("is remembered on the card, skips the thing in the plan and in the page's counts, and Undo takes it back", async () => {
    choose("card-test");
    const api = mock({ careEmummc: false });
    const seen = spy(api);
    view(api);
    const dialog = await openPlan(3);
    fireEvent.click(within(dialog).getByRole("button", { name: t("care.choose.leaveAlone.aria", { name: "sys-patch" }) }));
    await waitFor(() => expect(seen.left).toEqual([{ item: "sys_patch", stop: false }]));
    // The plan was made again without it; its row is unticked, cannot be ticked and says why, and offers to stop.
    await waitFor(() => expect(box(dialog, "sys-patch").disabled).toBe(true));
    expect(box(dialog, "sys-patch").checked).toBe(false);
    expect(within(dialog).getByText(t("care.choose.leftAlone"))).toBeTruthy();
    expect(within(dialog).getByRole("button", { name: t("care.choose.stopLeaving.aria", { name: "sys-patch" }) })).toBeTruthy();
    expect(within(dialog).getByText(t("care.choose.note.left", { name: "sys-patch" }))).toBeTruthy();
    await waitFor(() => expect(confirmButton(dialog, 2).disabled).toBe(false));
    expect(seen.plans[seen.plans.length - 1].kept.left_alone).toBe(1);
    // The page behind counts what is still behind: two things, not three.
    expect(await screen.findByRole("heading", { name: t("care.hero.behind", { count: 2 }) })).toBeTruthy();
    // Undo puts the card's note back: the thing is ticked again.
    fireEvent.click(within(dialog).getByRole("button", { name: t("undo.bar.action") }));
    await waitFor(() => expect(box(dialog, "sys-patch").disabled).toBe(false));
    expect(box(dialog, "sys-patch").checked).toBe(true);
    await waitFor(() => expect(confirmButton(dialog, 3).disabled).toBe(false));
  });

  it("can be stopped from the review: the thing comes back ticked", async () => {
    choose("card-test");
    const api = mock({ careEmummc: false });
    const seen = spy(api);
    view(api);
    const dialog = await openPlan(3);
    fireEvent.click(within(dialog).getByRole("button", { name: t("care.choose.leaveAlone.aria", { name: "Ultrahand" }) }));
    await waitFor(() => expect(box(dialog, "Ultrahand").disabled).toBe(true));
    fireEvent.click(within(dialog).getByRole("button", { name: t("care.choose.stopLeaving.aria", { name: "Ultrahand" }) }));
    await waitFor(() => expect(seen.left).toEqual([{ item: "ultrahand_overlay", stop: false }, { item: "ultrahand_overlay", stop: true }]));
    await waitFor(() => expect(box(dialog, "Ultrahand").disabled).toBe(false));
    expect(box(dialog, "Ultrahand").checked).toBe(true);
  });

  it("is refused for a thing that is not on the card, in three parts, and for the main card", async () => {
    const api = mock({ careEmummc: false });
    await expect(api.careLeaveAlone({ card: "card:SWITCHTEST", item: "sphaira" })).rejects.toMatchObject({ error: { kind: "refused" } });
    await expect(api.careLeaveAlone({ card: "card:SWITCH SD", item: "sys_patch" })).rejects.toMatchObject({ error: { kind: "protected" } });
  });
});
