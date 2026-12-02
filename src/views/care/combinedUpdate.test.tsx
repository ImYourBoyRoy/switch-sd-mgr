// @vitest-environment jsdom
// ./src/views/care/combinedUpdate.test.tsx
/**
 * "Plug in and go" from My SD on a card with an emuMMC, against the mock engine: ONE review that covers the card's files and the system software
 * (the emuMMC step last, with what happens if it stops), ONE confirm, a stage strip that says where the work is and whether it can be stopped,
 * a result that lists the system software and an Undo that puts it back too, a partly finished update that is planned again (not repeated), and
 * the missing key file said in three parts before anything is downloaded. The engine's order, its failure handling and its undo are proven in Rust
 * (`core/api.rs` tests, `core/carecurrent.rs`); this proves what the person sees and is asked.
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider } from "../../api/gamesApi";
import type { GamesApi, ProgressListener } from "../../api/gamesApi";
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
const MAKE_CURRENT = t("care.action.makeCurrent");

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

async function openWholePlan() {
  fireEvent.click(await screen.findByRole("button", { name: t("care.hero.action", { count: 3 }) }));
  return screen.findByRole("dialog", { name: MAKE_CURRENT });
}

describe("one review, one confirm", () => {
  it("covers the card's files and the system software in the order they are applied, and says what happens if the last step stops", async () => {
    choose("card-test");
    const api = mock();
    const asked: CarePlanRequest[] = [];
    const original = api.carePlan.bind(api);
    api.carePlan = (request, onProgress) => {
      asked.push(request);
      return original(request, onProgress);
    };
    let wrote = 0;
    const originalMake = api.careMakeCurrent.bind(api);
    api.careMakeCurrent = (...args) => {
      wrote += 1;
      return originalMake(...args);
    };
    view(api);
    const dialog = await openWholePlan();
    // One sentence for both: the three things that are behind and the system software inside the emuMMC, offline.
    const headline = await waitFor(() => {
      const found = dialog.querySelector("#care-review-headline");
      if (!found) throw new Error("the review is not shown yet");
      return found;
    });
    expect(headline.textContent).toContain(t("care.review.part.updates", { count: 3 }));
    expect(headline.textContent).toContain(t("care.review.part.systemEmummc", { version: "23.5.0" }));
    // The steps in the order they are applied: the themes, the start-up files, the apps, and the emuMMC LAST (after every file of the card).
    const steps = within(dialog).getAllByRole("listitem").filter((li) => li.classList.contains("care-step"));
    expect(steps.map((li) => li.getAttribute("data-kind"))).toEqual(["cleanup", "startup", "app", "app", "system"]);
    expect(steps[steps.length - 1].getAttribute("data-action")).toBe("emummc_update");
    // What happens if the last step stops is said BEFORE the person confirms.
    expect(within(dialog).getByText(/the card still starts on the old system software with the new start-up files/)).toBeTruthy();
    expect(within(dialog).getByRole("heading", { name: t("care.review.emummc.title") })).toBeTruthy();
    // ONE confirm for all of it.
    expect(within(dialog).getAllByRole("button", { name: MAKE_CURRENT })).toHaveLength(1);
    expect(asked).toEqual([{ card: "card:SWITCHTEST", refresh: true, items: undefined }]);
    expect(wrote).toBe(0);
    fireEvent.click(within(dialog).getByRole("button", { name: MAKE_CURRENT }));
    expect(await within(dialog).findByRole("heading", { name: t("care.done.headline") })).toBeTruthy();
    expect(wrote).toBe(1);
    // The result lists the system software with the same plain checks, and Undo says it puts both back.
    expect(within(dialog).getByText(t("care.review.step.system.emummc", { version: "23.5.0" }))).toBeTruthy();
    expect(within(dialog).getByText(t("care.done.system.checked"))).toBeTruthy();
    expect(within(dialog).getByText(t("care.done.undoMessage.system"), { exact: false })).toBeTruthy();
  });

  it("Undo puts the system software back with the files, and the page's Undo bar says the run included it", async () => {
    choose("card-test");
    const api = mock();
    let undone = 0;
    const originalUndo = api.careUndo.bind(api);
    api.careUndo = (...args) => {
      undone += 1;
      return originalUndo(...args);
    };
    view(api);
    const dialog = await openWholePlan();
    fireEvent.click(within(dialog).getByRole("button", { name: MAKE_CURRENT }));
    await within(dialog).findByRole("heading", { name: t("care.done.headline") });
    fireEvent.click(within(dialog).getByRole("button", { name: t("common.done") }));
    // After the dialog is closed the card's page keeps the Undo in sight, and says the update included the emuMMC.
    const bar = await screen.findByText(/emuMMC now runs system software 23\.5\.0/);
    expect(bar).toBeTruthy();
    expect(screen.getByText(t("care.runs.undo.system.kept"))).toBeTruthy();
    fireEvent.click(screen.getAllByRole("button", { name: t("undo.bar.action") })[0]);
    const after = await screen.findByRole("dialog", { name: t("care.undo.title") });
    expect(await within(after).findByRole("heading", { name: t("care.undo.done") })).toBeTruthy();
    expect(within(after).getByText(t("care.undo.done.system"))).toBeTruthy();
    expect(undone).toBe(1);
  });
});

describe("a system software step that stops after the files went on", () => {
  it("says the files were updated and what is still safe, plans the system software again (never repeats the same plan) and confirms once more", async () => {
    choose("card-test");
    const api = mock({ careSystemStops: true });
    const asked: CarePlanRequest[] = [];
    const original = api.carePlan.bind(api);
    api.carePlan = (request, onProgress) => {
      asked.push(request);
      return original(request, onProgress);
    };
    let applied = 0;
    const originalMake = api.careMakeCurrent.bind(api);
    api.careMakeCurrent = (...args) => {
      applied += 1;
      return originalMake(...args);
    };
    view(api);
    const dialog = await openWholePlan();
    fireEvent.click(within(dialog).getByRole("button", { name: MAKE_CURRENT }));
    // The engine's own three parts, in its words.
    expect(await within(dialog).findByText(/The card's files were updated/)).toBeTruthy();
    expect(within(dialog).getByText(/exactly as it was/)).toBeTruthy();
    // "Try again" would repeat a plan whose files are already on the card: the button plans the system software again instead.
    expect(within(dialog).queryByRole("button", { name: t("common.tryAgain") })).toBeNull();
    fireEvent.click(within(dialog).getByRole("button", { name: t("care.error.planAgain") }));
    await waitFor(() => expect(asked).toHaveLength(2));
    expect(asked[1].items).toEqual(["system_software"]);
    // A new review (the system software alone), a new confirm; the first plan was not applied a second time.
    const second = await screen.findByRole("dialog", { name: MAKE_CURRENT });
    await waitFor(() => expect(second.querySelector("#care-review-headline")?.textContent ?? "").toContain(t("care.review.part.systemEmummc", { version: "23.5.0" })));
    expect(applied).toBe(1);
    fireEvent.click(within(second).getByRole("button", { name: MAKE_CURRENT }));
    expect(await within(second).findByRole("heading", { name: t("care.done.headline") })).toBeTruthy();
    expect(applied).toBe(2);
  });
});

describe("the console key file", () => {
  it("is looked for before anything is downloaded: the system software button is refused in three parts, and 'make this card current' leaves only the system software out", async () => {
    choose("card-test");
    const api = mock({ careKeys: false });
    // By name (the System software button): a refusal, no steps, nothing to confirm.
    const named = await api.carePlan({ card: "card:SWITCHTEST", refresh: true, items: ["system_software"] });
    expect(named.executable).toBe(false);
    expect(named.steps.some((s) => s.id === "system_software")).toBe(false);
    const refusal = named.refusals.find((n) => n.code === "keys_missing");
    expect(refusal?.what_happened).toContain("prod.keys");
    expect(refusal?.still_safe).toContain("nothing was downloaded");
    expect(refusal?.what_to_do).toContain("finds it by itself");
    // Inside "make this card current": the homebrew still goes ahead, the system software is left out and said so.
    const whole: CarePlan = await api.carePlan({ card: "card:SWITCHTEST", refresh: true });
    expect(whole.executable).toBe(true);
    expect(whole.steps.some((s) => s.id === "system_software")).toBe(false);
    expect(whole.left_out.some((n) => n.code === "keys_missing")).toBe(true);
  });

  it("'Update all' still plans the homebrew, lists the system software as left out in words, and shows no key and no path", async () => {
    choose("card-test");
    const api = mock({ careKeys: false });
    view(api);
    const dialog = await openWholePlan();
    // The homebrew is planned and can be confirmed; the review says why the system software is not part of it.
    expect(await within(dialog).findByText(/could not find it/)).toBeTruthy();
    // And said once, near the top, so it is not missed below the steps.
    expect(within(dialog).getByText(t("care.review.keysLeft"))).toBeTruthy();
    expect(within(dialog).getByText(/Put your prod\.keys in the keys folder/)).toBeTruthy();
    expect(within(dialog).getByRole("button", { name: /^Update \d+ things?$/ })).toBeTruthy();
    expect(within(dialog).queryByText(/\/home\//)).toBeNull();
    expect(within(dialog).queryByText(t("care.review.emummc.title"))).toBeNull();
  });
});

describe("the stage strip of a combined update", () => {
  /** A held `careMakeCurrent` whose progress the test plays by hand. */
  async function holdWork() {
    choose("card-test");
    const api = mock();
    let emit: ProgressListener = () => undefined;
    let release: () => void = () => undefined;
    const original = api.careMakeCurrent.bind(api);
    api.careMakeCurrent = (card, hash, onProgress) => {
      emit = onProgress ?? (() => undefined);
      return new Promise((resolve, reject) => (release = () => original(card, hash, onProgress).then(resolve, reject)));
    };
    view(api);
    const dialog = await openWholePlan();
    fireEvent.click(within(dialog).getByRole("button", { name: MAKE_CURRENT }));
    await waitFor(() => expect(screen.getByRole("dialog").getAttribute("aria-busy")).toBe("true"));
    return { play: (event: Parameters<ProgressListener>[0]) => act(() => emit(event)), release };
  }

  it("lists four stages, says in words which steps can be stopped and which cannot, and names the emuMMC step", async () => {
    const { play, release } = await holdWork();
    const dialog = () => within(screen.getByRole("dialog"));
    // The first step: the files are fetched. It can be stopped.
    play({ stage: "download", message: "Downloading System software", found: { bytes: 100, bytes_total: 200 } });
    const stages = dialog().getByRole("list", { name: t("care.stage.steps") });
    expect(within(stages).getAllByRole("listitem").map((li) => li.textContent)).toEqual([t("care.stage.download"), t("care.stage.check"), t("care.stage.place"), t("care.stage.system")]);
    expect(dialog().getByRole("button", { name: t("progress.cancel") })).toBeTruthy();
    // Reading the emuMMC only reads, so nothing is at risk, but the engine cannot be interrupted in the middle of it: no Stop, and it says why.
    play({ stage: "emummc_read", message: "Reading the card's emuMMC (read-only)" });
    expect(dialog().queryByRole("button", { name: t("progress.cancel") })).toBeNull();
    expect(dialog().getByText(t("care.stage.nostop.reads"))).toBeTruthy();
    expect(dialog().getByText(t("care.stage.hint.emummcRead"))).toBeTruthy();
    expect(within(stages).getByText(t("care.stage.check")).closest("li")?.getAttribute("data-state")).toBe("current");
    // The writer's first look at the card, and putting files on it, cannot be stopped either (a Stop the engine would ignore is never offered).
    play({ stage: "apply_check", message: "Checking the card is as the plan saw it", found: { files: 0, files_total: 6 } });
    expect(dialog().queryByRole("button", { name: t("progress.cancel") })).toBeNull();
    play({ stage: "save", message: "Saving the old files first", found: { files: 0, files_total: 6 } });
    expect(dialog().getByText(t("care.stage.nostop.writes"))).toBeTruthy();
    expect(within(stages).getByText(t("care.stage.place")).closest("li")?.getAttribute("data-state")).toBe("current");
    // The emuMMC is written last, and the strip says so.
    play({ stage: "emummc_write", message: "Writing the system software into the emuMMC (every changed area is saved first)" });
    expect(within(stages).getByText(t("care.stage.system")).closest("li")?.getAttribute("data-state")).toBe("current");
    expect(dialog().getByText(t("care.stage.title.system"))).toBeTruthy();
    expect(dialog().getByText(t("care.stage.hint.emummcWrite"))).toBeTruthy();
    // It never goes back a stage: a late event of the files does not move the strip.
    play({ stage: "verify", message: "Checking the card" });
    expect(within(stages).getByText(t("care.stage.system")).closest("li")?.getAttribute("data-state")).toBe("current");
    // The clock of the stage is shown (a plain "so far", no promise).
    expect(dialog().getByText(t("care.stage.time", { time: "0:00" }))).toBeTruthy();
    release();
    expect(await screen.findByRole("heading", { name: t("care.done.headline") })).toBeTruthy();
  });
});
