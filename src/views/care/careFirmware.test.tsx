// @vitest-environment jsdom
// ./src/views/care/careFirmware.test.tsx
/**
 * Getting the firmware ready on a card from My SD, against the mock engine: one button on the Firmware row, a plan that says what it
 * will put where and that nothing on the console changes until Daybreak, the stage strip that names Downloading, Checking and Placing with the
 * engine's own numbers, the result with the steps to take on the console, and a row that says "ready" afterwards. The engine's real checks are
 * proven in Rust (`core/carefirmware.rs`, the `care-firmware` lab scenario); this proves what the person sees.
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { formatBytes } from "../../api/format";
import { GamesApiProvider } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import type { CarePlanRequest } from "../../api/careTypes";
import type { JobProgress } from "../../api/types";
import { ToastProvider } from "../../components/kit";
import { GamesProvider } from "../games/GamesContext";
import { MySdView } from "./MySdView";
import { CareStageStrip, careStageOf, stageProgress } from "./CareStageStrip";

function Providers({ api, children }: { api: GamesApi; children: ReactNode }) {
  return (
    <GamesApiProvider api={api}>
      <ToastProvider>
        <GamesProvider>{children}</GamesProvider>
      </ToastProvider>
    </GamesApiProvider>
  );
}

/** A card without an emuMMC: the firmware goes in the firmware folder for Daybreak. */
const mock = () => createMockApi({ delayMs: 0, extraCards: true, careEmummc: false });
/** A card with an emuMMC partition (the default): the firmware is installed into it offline. */
const mockEmummc = () => createMockApi({ delayMs: 0, extraCards: true });
const view = (api: GamesApi) =>
  render(
    <Providers api={api}>
      <MySdView openGames={() => undefined} openLibrary={() => undefined} openHealth={() => undefined} openHomebrew={() => undefined} openSystem={() => undefined} />
    </Providers>,
  );
const choose = (cardId: string) => window.localStorage.setItem("ssm.selectedCard", cardId);
/** The Firmware tile of My SD, and its Update button (the card has to be readable: a card with an emuMMC is read first with "Read it"). */
const systemTile = () => screen.getByRole("heading", { level: 3, name: t("care.group.system") }).closest("article") as HTMLElement;
const systemUpdate = async () => {
  await screen.findByRole("heading", { level: 3, name: t("care.group.system") });
  // The card's own version is read only when asked: "Read it" first, then the tile can name the change.
  const read = within(systemTile()).queryByRole("button", { name: t("care.action.readSystem") });
  if (read) fireEvent.click(read);
  return within(systemTile()).findByRole("button", { name: t("care.action.update") });
};
const systemUpdateGone = () => within(systemTile()).queryByRole("button", { name: t("care.action.update") });
const TITLE = t("care.change.firmware", { version: "23.5.0" });

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

describe("the Firmware row", () => {
  it("has one button that plans exactly the firmware, and the review says where the files go and that the console does not change yet", async () => {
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
    fireEvent.click(await systemUpdate());
    const dialog = await screen.findByRole("dialog", { name: TITLE });
    expect(asked).toEqual([{ card: "card:SWITCHTEST", refresh: true, items: ["system_software"] }]);
    expect(await within(dialog).findByRole("heading", { name: t("care.review.sentence", { what: t("care.review.part.system", { version: "23.5.0" }), size: formatBytes(340_474_472) }) })).toBeTruthy();
    // The themes are named in advance, with the right reason.
    expect(within(dialog).getByText(t("care.review.themes.system", { count: 2 }))).toBeTruthy();
    const steps = within(dialog).getAllByRole("listitem").filter((li) => li.classList.contains("care-step"));
    expect(steps.map((li) => [li.getAttribute("data-kind"), li.getAttribute("data-action")])).toEqual([
      ["cleanup", "quarantine"],
      ["system", "place"],
    ]);
    expect(within(steps[1]).getByText(t("care.review.step.system.place", { version: "23.5.0" }))).toBeTruthy();
    expect(within(steps[1]).getByText(new RegExp(t("care.review.step.system.place.sub")))).toBeTruthy();
    // What happens on the console: nothing yet, then the plain steps, Preserve settings among them.
    expect(within(dialog).getByRole("heading", { name: t("care.review.firmware.title") })).toBeTruthy();
    expect(within(dialog).getByText(t("care.review.firmware.intro"))).toBeTruthy();
    for (const key of ["care.review.firmware.step1", "care.review.firmware.step2", "care.review.firmware.step3", "care.review.firmware.step4", "care.review.firmware.step5", "care.review.firmware.step6"] as const) {
      expect(within(dialog).getByText(t(key))).toBeTruthy();
    }
    expect(within(dialog).getByText(t("care.review.firmware.step4")).textContent).toMatch(/Preserve settings/);
    expect(within(dialog).getByText(t("care.review.firmware.checks"))).toBeTruthy();
    // One obvious next step, named by its object; nothing was written.
    expect(within(dialog).getByRole("button", { name: TITLE })).toBeTruthy();
    expect(wrote).toBe(0);
  });

  it("puts the files on the card, shows the steps for the console and an Undo, and then says the firmware is ready (no button again)", async () => {
    choose("card-test");
    const api = mock();
    const events: JobProgress[] = [];
    const originalMake = api.careMakeCurrent.bind(api);
    api.careMakeCurrent = (card, hash, onProgress) => originalMake(card, hash, (event) => {
      events.push(event);
      onProgress?.(event);
    });
    view(api);
    fireEvent.click(await systemUpdate());
    const dialog = await screen.findByRole("dialog", { name: TITLE });
    fireEvent.click(await within(dialog).findByRole("button", { name: TITLE }));
    // The result: what changed and checked, that the console has not changed, the steps, and Undo.
    expect(await within(dialog).findByRole("heading", { name: t("care.done.headline") })).toBeTruthy();
    expect(within(dialog).getByText(t("care.done.firmware"))).toBeTruthy();
    expect(within(dialog).getByText(t("care.done.firmware.next"))).toBeTruthy();
    expect(within(dialog).getByText(t("care.review.firmware.step4"))).toBeTruthy();
    expect(within(dialog).getByRole("button", { name: t("undo.bar.action") })).toBeTruthy();
    // The engine's own stages and bytes went through: download, then checking the files, then placing them.
    const stages = events.map((e) => careStageOf(e.stage)).filter((s): s is NonNullable<typeof s> => s !== null);
    expect(stages.indexOf("download")).toBeLessThan(stages.indexOf("check"));
    expect(stages.indexOf("check")).toBeLessThan(stages.indexOf("place"));
    expect(events.some((e) => e.found?.bytes_total === 340_474_472)).toBe(true);
    fireEvent.click(within(dialog).getByRole("button", { name: t("common.done") }));
    // The row now says it is ready, and the button is gone.
    await waitFor(() => expect(systemUpdateGone()).toBeNull());
    expect(await screen.findByText(new RegExp(t("care.system.ready", { version: "23.5.0" }).slice(0, 40)))).toBeTruthy();
  });

  it("refuses a firmware folder that holds files until the person approves emptying it, then plans with that approval and writes after the confirm", async () => {
    choose("card-test");
    const api = createMockApi({ delayMs: 0, extraCards: true, firmwareFolderFiles: 3, careEmummc: false });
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
    fireEvent.click(await systemUpdate());
    const dialog = await screen.findByRole("dialog", { name: TITLE });
    // The refusal is in three parts and the only next step is the approval; nothing is written.
    expect(await within(dialog).findByText(/The card's firmware folder is not empty/)).toBeTruthy();
    expect(within(dialog).queryByRole("button", { name: TITLE })).toBeNull();
    fireEvent.click(within(dialog).getByRole("button", { name: t("care.review.firmware.approveEmpty") }));
    await waitFor(() => expect(asked.at(-1)).toEqual({ card: "card:SWITCHTEST", refresh: true, items: ["system_software"], replace_firmware_folder: true }));
    expect(wrote).toBe(0);
    fireEvent.click(await within(dialog).findByRole("button", { name: TITLE }));
    expect(await within(dialog).findByRole("heading", { name: t("care.done.headline") })).toBeTruthy();
    expect(wrote).toBe(1);
  });

  it("says nothing to do when the same firmware is already in the folder, and never offers a button on a look-only card", async () => {
    choose("card-test");
    const api = mock();
    view(api);
    fireEvent.click(await systemUpdate());
    const dialog = await screen.findByRole("dialog", { name: TITLE });
    fireEvent.click(await within(dialog).findByRole("button", { name: TITLE }));
    await within(dialog).findByRole("heading", { name: t("care.done.headline") });
    fireEvent.click(within(dialog).getByRole("button", { name: t("common.done") }));
    cleanup();
    // The card remembers: asking again says it is already there and offers no confirm button.
    view(api);
    await screen.findByText(new RegExp(t("care.system.ready", { version: "23.5.0" }).slice(0, 40)));
    const plan = await api.carePlan({ card: "card:SWITCHTEST", refresh: true, items: ["system_software"] });
    expect(plan.executable).toBe(false);
    expect(plan.left_out.map((n) => n.code)).toEqual(["already_placed"]);
    // The main card is look only: the row has no button at all.
    cleanup();
    choose("card-main");
    view(api);
    await screen.findAllByText(t("care.group.system"));
    expect(systemUpdateGone()).toBeNull();
  });
});

describe("the Firmware row on a card with an emuMMC", () => {
  it("says what will happen in plain words, plans the emuMMC route with one confirm, and the result says the card only has to go back in the console", async () => {
    choose("card-test");
    const api = mockEmummc();
    view(api);
    const title = t("care.change.emummc", { version: "23.5.0" });
    // The version inside the emuMMC has not been read: the tile says so and offers "Read it"; then it offers the update.
    await screen.findByRole("heading", { name: /updates? (is|are) ready/ });
    fireEvent.click(within(systemTile()).getByRole("button", { name: t("care.action.readSystem") }));
    fireEvent.click(await systemUpdate());
    const dialog = await screen.findByRole("dialog", { name: title });
    // The card's Atmosphere is too old to start the new firmware, so it goes in FIRST with it (the engine's dependency rule): the sentence counts both.
    expect(await within(dialog).findByRole("heading", { name: t("care.review.sentence", { what: [t("care.review.part.updates", { count: 1 }), t("care.review.part.systemEmummc", { version: "23.5.0" })].join(` ${t("common.and")} `), size: formatBytes(340_474_472 + 38_000_000) }) })).toBeTruthy();
    const steps = within(dialog).getAllByRole("listitem").filter((li) => li.classList.contains("care-step"));
    expect(steps.map((li) => [li.getAttribute("data-kind"), li.getAttribute("data-action")])).toContainEqual(["system", "emummc_update"]);
    expect(steps.map((li) => li.getAttribute("data-kind"))).toContain("startup");
    expect(within(dialog).getByRole("heading", { name: t("care.review.emummc.title") })).toBeTruthy();
    expect(within(dialog).getByText(t("care.review.emummc.intro"))).toBeTruthy();
    // No Daybreak steps for this route.
    expect(within(dialog).queryByText(t("care.review.firmware.step4"))).toBeNull();
    fireEvent.click(within(dialog).getByRole("button", { name: title }));
    expect(await within(dialog).findByRole("heading", { name: t("care.done.headline") })).toBeTruthy();
    expect(within(dialog).getByText(t("care.done.emummc.next"))).toBeTruthy();
    fireEvent.click(within(dialog).getByRole("button", { name: t("common.done") }));
    // The row now shows the update as done: no button again.
    await waitFor(() => expect(screen.queryByRole("button", { name: title })).toBeNull());
  });
});

describe("the stage strip", () => {
  it("maps the engine's stages onto Downloading, Checking and Placing", () => {
    expect(careStageOf("download")).toBe("download");
    expect(careStageOf("step-0")).toBe("download");
    for (const stage of ["prove", "unpack", "check", "prepare"]) expect(careStageOf(stage)).toBe("check");
    for (const stage of ["apply_check", "save", "write", "finish", "restore", "verify", "step-1", "step-2"]) expect(careStageOf(stage)).toBe("place");
    expect(careStageOf("online")).toBeNull();
  });

  it("shows bytes while downloading and checking, files while placing, and says it is getting started when it knows nothing", () => {
    const half = { stage: "download", message: "Downloading Firmware", found: { bytes: 170_237_236, bytes_total: 340_474_472 } };
    expect(stageProgress("download", half)).toEqual({ fraction: 0.5, text: t("care.stage.bytes", { done: formatBytes(170_237_236), total: formatBytes(340_474_472) }) });
    expect(stageProgress("check", { stage: "prove", message: "", found: { bytes: 400, bytes_total: 100 } }).fraction).toBe(1);
    expect(stageProgress("place", { stage: "write", message: "", found: { files: 60, files_total: 240 } })).toEqual({ fraction: 0.25, text: t("care.stage.files", { done: 60, total: 240 }) });
    expect(stageProgress("download", null)).toEqual({ fraction: null, text: t("care.stage.waiting") });
  });

  it("names the stage, fills the bar from the real numbers, lists the three stages and never goes back", () => {
    const { rerender } = render(<CareStageStrip title="Getting the firmware ready" progress={{ stage: "download", message: "Downloading Firmware", found: { bytes: 85_118_618, bytes_total: 340_474_472 } }} onCancel={() => undefined} />);
    expect(screen.getByText(t("care.stage.title", { stage: t("care.stage.download") }))).toBeTruthy();
    expect(screen.getByRole("progressbar").getAttribute("aria-valuenow")).toBe("25");
    const current = () => screen.getAllByRole("listitem").filter((li) => li.getAttribute("aria-current") === "step").map((li) => (li.textContent ?? "").replace(/ \([^)]*\)$/, "")); // without the screen-reader-only "(in progress)"
    expect(current()).toEqual([t("care.stage.download")]);
    expect(screen.getByRole("button", { name: t("progress.cancel") })).toBeTruthy();
    rerender(<CareStageStrip title="x" progress={{ stage: "prove", message: "Checking Firmware", found: { bytes: 100, bytes_total: 200 } }} />);
    expect(current()).toEqual([t("care.stage.check")]);
    expect(screen.getByRole("progressbar").getAttribute("aria-valuenow")).toBe("50");
    rerender(<CareStageStrip title="x" progress={{ stage: "write", message: "Putting Firmware on the card", found: { files: 120, files_total: 240 } }} />);
    expect(current()).toEqual([t("care.stage.place")]);
    expect(screen.getByText(t("care.stage.files", { done: 120, total: 240 }))).toBeTruthy();
    // An event that names no stage does not send the strip back to the start.
    rerender(<CareStageStrip title="x" progress={{ stage: "online", message: "Something else" }} />);
    expect(current()).toEqual([t("care.stage.place")]);
    expect(screen.queryByRole("button", { name: t("progress.cancel") })).toBeNull();
  });
});
