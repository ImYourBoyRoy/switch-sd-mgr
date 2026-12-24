// @vitest-environment jsdom
// ./src/views/care/moves.test.tsx
/**
 * Layout moves and the honest review (docs/DESIGN_SD_CARE.md section 41): an app kept loose in `switch/` whose newest package keeps it in a folder of
 * its own is a real update ("moves to its folder and removes the old file"), ticked like any other; a thing the engine could not plan is not in the ticked
 * list, it appears once in "Not updated" with its three parts; the headline agrees with the lists. Against the mock engine, which follows the real engine's rules.
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import type { CarePlan } from "../../api/careTypes";
import { ToastProvider } from "../../components/kit";
import { GamesProvider } from "../games/GamesContext";
import { MySdView } from "./MySdView";
import { reviewSentence } from "./CareReview";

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
const view = (api: GamesApi) =>
  render(
    <Providers api={api}>
      <MySdView openGames={() => undefined} openLibrary={() => undefined} openHealth={() => undefined} openHomebrew={() => undefined} openSystem={() => undefined} />
    </Providers>,
  );
const pick = (name: string) => t("care.choose.pick", { name });

beforeEach(() => {
  window.localStorage.clear();
  window.localStorage.setItem("ssm.selectedCard", "card-switch2");
});
afterEach(cleanup);

async function openReview() {
  fireEvent.click(await screen.findByRole("button", { name: /^Update all \d+$|^Make this card current$/ }));
  const dialog = await screen.findByRole("dialog", { name: t("care.action.makeCurrent") });
  await within(dialog).findByRole("checkbox", { name: pick("Checkpoint") });
  return dialog;
}

describe("layout moves in the review", () => {
  it("shows an app that moves as a ticked update with the move in its step, and the headline names the moves", async () => {
    const api = mock();
    let plan: CarePlan | null = null;
    const make = api.carePlan.bind(api);
    api.carePlan = async (request, onProgress) => {
      plan = await make(request, onProgress);
      return plan;
    };
    view(api);
    const dialog = await openReview();
    for (const name of ["Checkpoint", "Moonlight", "Themezer-NX", "NXThemes Installer"]) expect((within(dialog).getByRole("checkbox", { name: pick(name) }) as HTMLInputElement).checked).toBe(true);
    const made = plan as unknown as CarePlan;
    expect(made.moves.map((m) => m.from)).toEqual(["switch/Checkpoint.nro", "switch/Moonlight-Switch.nro", "switch/themezer-nx.nro", "switch/NXThemesInstaller.nro"]);
    expect(made.sentence.moves).toBe(4);
    const headline = dialog.querySelector("#care-review-headline") as HTMLElement;
    expect(headline.textContent).toContain(t("care.review.part.moved", { count: 4 }));
    // The step says what moves where and what goes, in one plain line.
    expect(within(dialog).getByText(t("care.review.move", { folder: "switch/Checkpoint/", from: "switch/Checkpoint.nro" }))).toBeTruthy();
  });

  it("keeps a thing the engine could not plan out of the ticked list and shows it once, with its three parts", async () => {
    const api = mock();
    view(api);
    const dialog = await openReview();
    // Not a tick, and not listed a second time under "Left out".
    expect(within(dialog).queryByRole("checkbox", { name: pick("ftpd classic") })).toBeNull();
    const panel = within(dialog).getByRole("heading", { name: t("care.review.notUpdated") }).closest(".care-not-updated") as HTMLElement;
    expect(within(panel).getByText("ftpd classic")).toBeTruthy();
    expect(panel.textContent).toContain("could not prove the old file is the same app");
    expect(panel.textContent).toContain("still works as it did");
    expect(within(dialog).queryByRole("heading", { name: t("care.review.leftOut") })).toBeNull();
    expect(dialog.textContent?.match(/could not prove the old file is the same app/g)?.length).toBe(1);
    // It still counts as behind, so the one quiet control is there.
    expect(within(panel).getByRole("button", { name: t("care.choose.leaveAlone.aria", { name: "ftpd classic" }) })).toBeTruthy();
  });
});

describe("the headline agrees with the lists", () => {
  const base = (over: Partial<CarePlan["sentence"]>, leftOut: CarePlan["left_out"]): CarePlan =>
    ({ sentence: { updates: 0, adds: 0, moves: 0, bytes: 0, themes_switched_off: 0, system: null, themes_because: "atmosphere", text: "", ...over }, left_out: leftOut, steps: [], firmware: null }) as unknown as CarePlan;
  const note = (code: string) => ({ code, item: "x", name: "X", what_happened: "", still_safe: "", what_to_do: "" });

  it("says everything checks out only when nothing was skipped", () => {
    expect(reviewSentence(base({}, [note("files_identical")]))).toBe(t("care.review.nothing"));
  });

  it("says nothing to update, with how many could not be, when things were skipped", () => {
    expect(reviewSentence(base({}, [note("files_elsewhere"), note("no_source"), note("files_identical")]))).toBe(t("care.review.nothing.skipped", { count: 2 }));
    expect(reviewSentence(base({}, [note("no_source")]))).toBe(t("care.review.nothing.skipped", { count: 1 }));
  });

  it("names what is updated, and how many of those move, when there are updates", () => {
    const text = reviewSentence(base({ updates: 5, moves: 4, bytes: 1_000_000 }, [note("no_source")]));
    expect(text).toContain(t("care.review.part.updates", { count: 5 }));
    expect(text).toContain(t("care.review.part.moved", { count: 4 }));
    expect(reviewSentence(base({ updates: 1, moves: 1, bytes: 1 }, []))).toContain(t("care.review.part.moved", { count: 1 }));
  });
});
