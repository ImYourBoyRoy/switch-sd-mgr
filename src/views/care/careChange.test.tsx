// @vitest-environment jsdom
// ./src/views/care/careChange.test.tsx
/**
 * Making a card current from My SD, against the mock engine: the plan first ("say before": the sentence, the themes named in advance, the steps,
 * the space), nothing happens until it is confirmed, the staged work, then the result ("show after") with an Undo, the page re-read, one thing at a
 * time from a row, the three-part errors, and a change that was stopped half way.
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { formatBytes } from "../../api/format";
import { GamesApiProvider, UiErrorException } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import type { MockOptions } from "../../api/mockApi";
import type { CarePlan, CarePlanRequest } from "../../api/careTypes";
import { ToastProvider } from "../../components/kit";
import { GamesProvider } from "../games/GamesContext";
import { MySdView } from "./MySdView";
import { HomebrewView } from "../homebrew/HomebrewView";
import { versionText } from "./careModel";
import { confirmWords } from "./CareReview";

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
/** The rows of the apps live on Homebrew: the plan, the work and the result are the same flow, started from a row's own button. */
const viewHomebrew = (api: GamesApi) =>
  render(
    <Providers api={api}>
      <HomebrewView openSystem={() => undefined} />
    </Providers>,
  );
const MB = 1_000_000;

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

async function openWholePlan() {
  fireEvent.click(await screen.findByRole("button", { name: t("care.hero.action", { count: 3 }) }));
  return screen.findByRole("dialog", { name: t("care.action.makeCurrent") });
}

/** The confirm button names what it does and how many things ("Update 3 things"), not the panel's title. */
const CONFIRM = /^(Update \d+ things?|Add \d+ things?|Apply \d+ changes?|Make this card current)$/;

describe("setting up an empty card", () => {
  async function setUpAndConfirm(api: GamesApi) {
    view(api);
    fireEvent.click(await screen.findByRole("button", { name: t("care.hero.setup.action") }));
    const dialog = await screen.findByRole("dialog", { name: t("care.action.setUp") });
    return { dialog, confirm: await within(dialog).findByRole("button", { name: CONFIRM }) };
  }

  it("plans Atmosphere, Hekate and the starter apps as installs, writes nothing until confirmed, and the card is a Switch card afterwards", async () => {
    choose("card-blank");
    const api = mock();
    const asked: CarePlanRequest[] = [];
    const original = api.carePlan.bind(api);
    api.carePlan = (request, onProgress) => {
      asked.push(request);
      return original(request, onProgress);
    };
    let wrote = 0;
    const originalMake = api.careMakeCurrent.bind(api);
    api.careMakeCurrent = (card, hash, onProgress) => {
      wrote += 1;
      return originalMake(card, hash, onProgress);
    };
    const { dialog, confirm } = await setUpAndConfirm(api);
    // The plan asked for nothing by name: the engine sets an empty card up by itself, and the review lets the person untick.
    expect(asked[0]?.items).toBeUndefined();
    expect(within(dialog).getAllByText(/Atmosphere/).length).toBeGreaterThan(0);
    expect(within(dialog).getAllByText(/Hekate/).length).toBeGreaterThan(0);
    // An empty card has no Home Menu themes to switch off.
    expect(within(dialog).queryByText(/Home Menu theme/)).toBeNull();
    expect(wrote, "planning and reviewing write nothing").toBe(0);
    fireEvent.click(confirm);
    await screen.findByRole("heading", { name: t("care.done.headline") });
    expect(wrote).toBe(1);
    fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: t("common.done") }));
    // The page is read again: the card is not empty any more, and there is nothing left to set up.
    await waitFor(() => expect(screen.queryByRole("heading", { name: t("care.hero.blank") })).toBeNull());
    expect(screen.queryByRole("button", { name: t("care.hero.setup.action") })).toBeNull();
  });

  it("Undo returns the empty card, and the page offers to set it up again", async () => {
    choose("card-blank");
    const { confirm } = await setUpAndConfirm(mock());
    fireEvent.click(confirm);
    await screen.findByRole("heading", { name: t("care.done.headline") });
    fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: t("undo.bar.action") }));
    expect(await screen.findByRole("heading", { name: t("care.undo.done") })).toBeTruthy();
    fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: t("common.done") }));
    expect(await screen.findByRole("heading", { name: t("care.hero.blank") })).toBeTruthy();
    expect(screen.getByRole("button", { name: t("care.hero.setup.action") })).toBeTruthy();
  });
});

describe("the plan (say before)", () => {
  it("says what it will do in one sentence, names the themes in advance, lists the steps in order and writes nothing until it is confirmed", async () => {
    choose("card-test");
    // A card with no emuMMC: the firmware is not part of this plan (the combined plan for a card with one is in combinedUpdate.test.tsx).
    const api = mock({ careEmummc: false });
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
    // Atmosphere, sys-patch and Ultrahand are updated: 38 MB + 0.19 MB + 1.2 MB.
    const bytes = 38 * MB + 190_000 + 1_200_000;
    expect(await within(dialog).findByRole("heading", { name: t("care.review.sentence", { what: t("care.review.part.updates", { count: 3 }), size: formatBytes(bytes) }) })).toBeTruthy();
    expect(within(dialog).getByText(t("care.choose.themes.atmosphere", { count: 2 }))).toBeTruthy();
    // The order it happens in is folded under the checklist; the details of each thing are under its own row.
    fireEvent.click(within(dialog).getByRole("button", { name: /^The order it happens in/ }));
    const steps = within(dialog).getAllByRole("listitem").filter((li) => li.classList.contains("care-step"));
    expect(steps.map((li) => li.getAttribute("data-kind"))).toEqual(["cleanup", "startup", "app", "app"]);
    expect(within(steps[0]).getByText(t("care.review.step.themes", { count: 2 }))).toBeTruthy();
    expect(within(steps[1]).getByText(new RegExp(t("care.version.change", { from: "1.12.1", to: "1.12.2" })))).toBeTruthy();
    expect(within(steps[1]).getByText(new RegExp(t("care.review.from", { host: "github.com" })))).toBeTruthy();
    expect(within(dialog).getByText(t("care.review.undo"), { exact: false })).toBeTruthy();
    expect(within(dialog).getByText(t("care.review.games"))).toBeTruthy();
    expect(within(dialog).getByRole("img", { name: /free/i })).toBeTruthy();
    // The click is the person's say-so for the online lookup; nothing is written until the plan is confirmed.
    expect(asked).toEqual([{ card: "card:SWITCHTEST", refresh: true, items: undefined }]);
    expect(wrote).toBe(0);
    fireEvent.click(within(dialog).getByRole("button", { name: t("plan.back") }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(wrote).toBe(0);
  });

  it("a row's own Update plans exactly that one thing, and its confirm button says so", async () => {
    choose("card-test");
    const api = mock();
    const asked: CarePlanRequest[] = [];
    const original = api.carePlan.bind(api);
    api.carePlan = (request, onProgress) => {
      asked.push(request);
      return original(request, onProgress);
    };
    viewHomebrew(api);
    const row = (await screen.findByText("sys-patch")).closest("li") as HTMLElement;
    fireEvent.click(within(row).getByRole("button", { name: `${t("care.action.update")} sys-patch` }));
    const dialog = await screen.findByRole("dialog", { name: t("care.change.update", { name: "sys-patch" }) });
    expect(asked[0].items).toEqual(["sys_patch"]);
    expect(await within(dialog).findByRole("button", { name: t("care.change.update", { name: "sys-patch" }) })).toBeTruthy();
    expect(within(dialog).queryByText(t("care.review.step.themes", { count: 2 }))).toBeNull();
  });

  it("Update all on the apps group plans every app that is behind", async () => {
    choose("card-test");
    const api = mock();
    const asked: CarePlanRequest[] = [];
    const original = api.carePlan.bind(api);
    api.carePlan = (request, onProgress) => {
      asked.push(request);
      return original(request, onProgress);
    };
    view(api);
    fireEvent.click(await screen.findByRole("button", { name: t("care.tile.updateCount", { count: 2 }) }));
    await screen.findByRole("dialog", { name: t("care.change.apps") });
    expect(asked[0].items).toEqual(["sys_patch", "ultrahand_overlay"]);
  });

  it("shows the engine's three parts when the engine refuses, and offers no retry for the main card", async () => {
    choose("card-test");
    const api = mock();
    api.carePlan = () => Promise.reject(new UiErrorException({ kind: "protected", detail: "SWITCH SD is the main card.", stillSafe: "Nothing was changed, and your main card is exactly as it was.", hint: "Choose a test card." }));
    view(api);
    await openWholePlan();
    const alert = await screen.findByRole("alert");
    expect(within(alert).getByText("SWITCH SD is the main card.")).toBeTruthy();
    expect(within(alert).getByText("Nothing was changed, and your main card is exactly as it was.")).toBeTruthy();
    expect(within(alert).getByText("Choose a test card.")).toBeTruthy();
    expect(within(alert).queryByRole("button", { name: t("common.tryAgain") })).toBeNull();
  });
});

describe("the change (working, then show after)", () => {
  it("confirming runs the staged work, shows what changed and that the card was checked, re-reads the page and offers Undo", async () => {
    choose("card-test");
    view(mock());
    const dialog = await openWholePlan();
    fireEvent.click(await within(dialog).findByRole("button", { name: CONFIRM }));
    expect(await screen.findByRole("heading", { name: t("care.done.headline") })).toBeTruthy();
    const after = screen.getByRole("dialog");
    expect(within(after).getByText("Atmosphere")).toBeTruthy();
    expect(within(after).getAllByText(/now current/).length).toBe(3);
    expect(within(after).getByText(new RegExp(t("care.done.checked")))).toBeTruthy();
    expect(within(after).getByText(t("care.done.themes", { count: 2 }))).toBeTruthy();
    expect(within(after).getByText(t("care.done.undoKept"))).toBeTruthy();
    fireEvent.click(within(after).getByRole("button", { name: t("common.done") }));
    // The page was read again from the saved answers: nothing is behind (it says "saved check", not a fresh "up to date"), and the card says how to take it back.
    expect(await screen.findByRole("heading", { name: t("care.hero.current.saved") })).toBeTruthy();
    expect(await screen.findByText(new RegExp(t("care.runs.undo", { when: "" }).slice(0, 18)))).toBeTruthy();
  });

  it("shows one Undo in the result, not one in the panel and one on the page behind it", async () => {
    choose("card-test");
    view(mock());
    const dialog = await openWholePlan();
    fireEvent.click(await within(dialog).findByRole("button", { name: CONFIRM }));
    await screen.findByRole("heading", { name: t("care.done.headline") });
    // While the result is open the only Undo is the panel's, and the only filled button is its Done.
    expect(screen.getAllByRole("button", { name: t("undo.bar.action") })).toHaveLength(1);
    expect(screen.getAllByText(t("care.done.undoKept"))).toHaveLength(1);
    expect(within(screen.getByRole("dialog")).getAllByRole("button").filter((b) => b.className.includes("btn-primary"))).toHaveLength(1);
    // Once it is closed the page carries the one way back.
    fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: t("common.done") }));
    await screen.findByText(new RegExp(t("care.runs.undo", { when: "" }).slice(0, 18)));
    expect(screen.getAllByRole("button", { name: t("undo.bar.action") })).toHaveLength(1);
  });

  it("ends with the way to take the card out: safe to remove, eject it from the computer first", async () => {
    choose("card-test");
    view(mock());
    const dialog = await openWholePlan();
    fireEvent.click(await within(dialog).findByRole("button", { name: CONFIRM }));
    await screen.findByRole("heading", { name: t("care.done.headline") });
    expect(within(screen.getByRole("dialog")).getByText(t("care.done.eject"))).toBeTruthy();
  });

  it("reads the All cards list again after a change, so it never shows the old versions of a card that was just updated", async () => {
    choose("card-test");
    // A card without an emuMMC has no console software to read by itself, so the first look is the whole look.
    view(mock({ careEmummc: false }));
    await screen.findByRole("heading", { name: t("care.hero.behind", { count: 3 }) });
    fireEvent.click(screen.getByRole("button", { name: t("care.all.toggle", { count: 4 }) }));
    const row = async () => (await screen.findByText("SWITCHTEST", { selector: ".care-card-row .care-name" })).closest("li") as HTMLElement;
    expect((await row()).textContent).toContain("Atmosphere 1.12.1");
    fireEvent.click(screen.getByRole("button", { name: t("care.hero.action", { count: 3 }) }));
    const dialog = await screen.findByRole("dialog", { name: t("care.action.makeCurrent") });
    fireEvent.click(await within(dialog).findByRole("button", { name: CONFIRM }));
    await screen.findByRole("heading", { name: t("care.done.headline") });
    fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: t("common.done") }));
    await waitFor(async () => expect((await row()).textContent).toContain("Atmosphere 1.12.2"));
  });

  it("Undo puts the card back and the page shows the updates again", async () => {
    choose("card-test");
    view(mock({ careEmummc: false }));
    const dialog = await openWholePlan();
    fireEvent.click(await within(dialog).findByRole("button", { name: CONFIRM }));
    await screen.findByRole("heading", { name: t("care.done.headline") });
    fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: t("undo.bar.action") }));
    expect(await screen.findByRole("heading", { name: t("care.undo.done") })).toBeTruthy();
    fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: t("common.done") }));
    expect(await screen.findByRole("heading", { name: t("care.hero.behind", { count: 3 }) })).toBeTruthy();
    expect(screen.queryByText(/Changed your mind/)).toBeNull();
  });

  it("a failed change says what happened, what is still safe and what to do, and Try again plans nothing new", async () => {
    choose("card-test");
    view(mock({ failNextRun: "no_space" }));
    const dialog = await openWholePlan();
    fireEvent.click(await within(dialog).findByRole("button", { name: CONFIRM }));
    const alert = await screen.findByRole("alert");
    expect(within(alert).getByText(t("error.no_space.what"))).toBeTruthy();
    expect(within(alert).getByText(t("error.no_space.safe"))).toBeTruthy();
    // The second try works (the engine was told to fail once).
    fireEvent.click(within(alert).getByRole("button", { name: t("common.tryAgain") }));
    expect(await screen.findByRole("heading", { name: t("care.done.headline") })).toBeTruthy();
  });

  it("the panel cannot be closed with Escape while files go onto the card", async () => {
    choose("card-test");
    const api = mock({ careEmummc: false });
    let release: () => void = () => undefined;
    const original = api.careMakeCurrent.bind(api);
    api.careMakeCurrent = (card, hash, onProgress) => new Promise((resolve, reject) => (release = () => original(card, hash, onProgress).then(resolve, reject)));
    view(api);
    const dialog = await openWholePlan();
    fireEvent.click(await within(dialog).findByRole("button", { name: CONFIRM }));
    await waitFor(() => expect(within(screen.getByRole("dialog")).getByText(t("care.work.title", { name: "SWITCHTEST" }))).toBeTruthy());
    fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
    expect(screen.getByRole("dialog")).toBeTruthy();
    // Nothing offers a way out that does not work: no close button, and a click on the background does nothing either.
    expect(within(screen.getByRole("dialog")).queryByRole("button", { name: t("drawer.close") })).toBeNull();
    expect(screen.getByRole("dialog").getAttribute("aria-busy")).toBe("true");
    fireEvent.mouseDown(document.querySelector(".drawer-overlay") as HTMLElement);
    expect(screen.getByRole("dialog")).toBeTruthy();
    release();
    expect(await screen.findByRole("heading", { name: t("care.done.headline") })).toBeTruthy();
  });
});

describe("a change that was stopped half way", () => {
  it("says so, offers to finish it from its own plan or to put the card back, and does neither until asked", async () => {
    choose("card-test");
    const api = mock();
    api.careRuns = async (card) => ({ card, runs: [], unfinished: [{ run: "20261128-180000-abcdef12", plan_hash: "abcdef1234567890", started_at: null }] });
    const undone: string[] = [];
    api.careUndo = async (card, run) => {
      undone.push(run);
      return { run, card, state: "rolled_back", files_restored: 0, files_removed: 0, themes_switched_on: 0, summary: "" };
    };
    view(api);
    const bar = await screen.findByRole("alert", { name: t("care.runs.unfinished") });
    expect(within(bar).getByText(t("care.runs.unfinished.detail"))).toBeTruthy();
    expect(undone).toEqual([]);
    fireEvent.click(within(bar).getByRole("button", { name: t("care.runs.putBack") }));
    expect(await screen.findByRole("heading", { name: t("care.undo.done") })).toBeTruthy();
    expect(undone).toEqual(["20261128-180000-abcdef12"]);
  });
});

describe("an update that is not new any more", () => {
  const oldRun = (hoursAgo: number) => {
    const finished = new Date(Date.now() - hoursAgo * 3600_000).toISOString();
    return { run: "20261202-090000-abcdef12", plan_hash: "abcdef1234567890", card: "SWITCHTEST", state: "applied" as const, started_at: finished, finished_at: finished, files_changed: 12, themes_switched_off: 0, can_undo: true, system_software: null, system_software_target: null };
  };

  it("keeps its Undo as one quiet line, not the full banner, and the line still undoes it", async () => {
    choose("card-test");
    const api = mock();
    api.careRuns = async (card) => ({ card, runs: [oldRun(20)], unfinished: [] });
    const undone: string[] = [];
    api.careUndo = async (card, run) => {
      undone.push(run);
      return { run, card, state: "rolled_back", files_restored: 1, files_removed: 0, themes_switched_on: 0, summary: "" };
    };
    view(api);
    expect(await screen.findByText(t("care.runs.quiet", { when: t("care.age.hours", { count: 20 }) }))).toBeTruthy();
    expect(screen.queryByText(t("care.done.undoTitle"))).toBeNull();
    expect(screen.queryByText(t("care.runs.undo.kept"))).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: t("undo.bar.action") }));
    expect(await screen.findByRole("heading", { name: t("care.undo.done") })).toBeTruthy();
    expect(undone).toEqual(["20261202-090000-abcdef12"]);
  });

  it("shows the full banner for an update from the last hour", async () => {
    choose("card-test");
    const api = mock();
    api.careRuns = async (card) => ({ card, runs: [oldRun(0.2)], unfinished: [] });
    view(api);
    expect(await screen.findByText(t("care.done.undoTitle"))).toBeTruthy();
    expect(screen.getByText(t("care.runs.undo.kept"))).toBeTruthy();
  });
});

describe("the plan tells the truth about files", () => {
  it("lists the exact net files of an item (collapsed) and says what is kept", async () => {
    choose("card-test");
    viewHomebrew(mock());
    const row = (await screen.findByText("sys-patch")).closest("li") as HTMLElement;
    fireEvent.click(within(row).getByRole("button", { name: `${t("care.action.update")} sys-patch` }));
    const dialog = await screen.findByRole("dialog", { name: t("care.change.update", { name: "sys-patch" }) });
    const toggle = await within(dialog).findByText(t("care.review.files", { count: 2 }));
    fireEvent.click(toggle);
    expect(within(dialog).getByText("switch/sys_patch/sys_patch.nro")).toBeTruthy();
    expect(within(dialog).getByText("switch/sys_patch/lang/en.json")).toBeTruthy();
    expect(within(dialog).getByText(t("care.review.files.kept"))).toBeTruthy();
  });

  it("when everything is already current it says so, notes the identical files, cannot be confirmed and reads the page again", async () => {
    choose("card-test");
    const api = mock();
    const original = api.carePlan.bind(api);
    api.carePlan = async (request, onProgress) => {
      const plan = await original(request, onProgress);
      return {
        ...plan,
        executable: false,
        steps: [],
        downloads: [],
        themes: [],
        sentence: { updates: 0, adds: 0, moves: 0, bytes: 0, themes_switched_off: 0, system: null, themes_because: "atmosphere" as const, text: t("care.review.nothing") },
        left_out: [{ code: "files_identical", item: "sys_patch", name: "sys-patch", what_happened: "sys-patch is already current.", still_safe: "Nothing was changed.", what_to_do: "Nothing to do." }],
      };
    };
    let reads = 0;
    const status = api.careStatus.bind(api);
    api.careStatus = (...args) => {
      reads += 1;
      return status(...args);
    };
    view(api);
    const dialog = await openWholePlan();
    expect(await within(dialog).findByRole("heading", { name: t("care.review.nothing") })).toBeTruthy();
    expect(within(dialog).getByText(t("care.review.identical", { count: 1, names: "sys-patch" }))).toBeTruthy();
    // Nothing to change in what is ticked: the button stays where it is, cannot be pressed and says why.
    const confirm = within(dialog).getByRole("button", { name: t("care.action.makeCurrent") }) as HTMLButtonElement;
    expect(confirm.disabled).toBe(true);
    expect(within(dialog).getByText(t("care.choose.nothingToDo"))).toBeTruthy();
    await waitFor(() => expect(reads).toBeGreaterThan(1));
  });
});

describe("plain words for a version that cannot be read", () => {
  it("never shows a bare gap or null when the card's version is not readable", () => {
    expect(versionText(null, "1.0.7", true)).toBe(t("care.version.unreadable", { to: "1.0.7" }));
    expect(versionText(null, "1.0.7", true)).not.toContain("null");
    expect(versionText("1.0.0", "1.0.7", true)).toBe(t("care.version.change", { from: "1.0.0", to: "1.0.7" }));
  });
});

describe("a fresh install from a row", () => {
  it("Install plans exactly that app, lists the files it would add, builds, applies and shows the result", async () => {
    choose("card-test");
    const api = mock();
    const asked: CarePlanRequest[] = [];
    const original = api.carePlan.bind(api);
    api.carePlan = (request, onProgress) => {
      asked.push(request);
      return original(request, onProgress);
    };
    const applied: string[] = [];
    const make = api.careMakeCurrent.bind(api);
    api.careMakeCurrent = (card, hash, onProgress) => {
      applied.push(hash);
      return make(card, hash, onProgress);
    };
    viewHomebrew(api);
    const row = (await screen.findByText("sphaira")).closest("li") as HTMLElement;
    fireEvent.click(within(row).getByRole("button", { name: `${t("care.action.install")} sphaira` }));
    const dialog = await screen.findByRole("dialog", { name: t("care.change.install", { name: "sphaira" }) });
    expect(asked[0].items).toEqual(["sphaira"]);
    fireEvent.click(await within(dialog).findByText(t("care.review.files", { count: 1 })));
    expect(within(dialog).getByText("switch/sphaira/sphaira.nro")).toBeTruthy();
    expect(within(dialog).getByText(t("care.review.file.create"))).toBeTruthy();
    expect(applied).toEqual([]);
    fireEvent.click(await within(dialog).findByRole("button", { name: t("care.change.install", { name: "sphaira" }) }));
    expect(await screen.findByRole("heading", { name: t("care.done.headline") })).toBeTruthy();
    expect(applied.length).toBe(1);
  });
});

describe("the confirm button names what it will do", () => {
  const plan = (sentence: Partial<CarePlan["sentence"]>, firmware: CarePlan["firmware"] = null) => ({ sentence: { updates: 0, adds: 0, bytes: 1, system: null, ...sentence }, firmware }) as unknown as CarePlan;

  it("says how many things are updated, added or both, and keeps a named single thing or the firmware as it was opened", () => {
    const generic = t("care.action.makeCurrent");
    expect(confirmWords(plan({ updates: 3 }), generic)).toBe("Update 3 things");
    expect(confirmWords(plan({ updates: 1 }), generic)).toBe("Update 1 thing");
    expect(confirmWords(plan({ adds: 2 }), generic)).toBe("Add 2 things");
    expect(confirmWords(plan({ updates: 1, adds: 2 }), generic)).toBe("Apply 3 changes");
    expect(confirmWords(plan({ updates: 1 }), "Update sys-patch")).toBe("Update sys-patch");
    expect(confirmWords(plan({ updates: 1, system: "23.0.1" }), generic)).toBe(generic);
    expect(confirmWords(plan({}), generic)).toBe(generic);
  });
});
