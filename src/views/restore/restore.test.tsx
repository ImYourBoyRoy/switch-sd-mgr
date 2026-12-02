// @vitest-environment jsdom
// ./src/views/restore/restore.test.tsx
/**
 * "Put my emuMMC back from a backup", against the mock engine: the backups the engine lists (a person never types a path), the read-only comparison
 * with its honest progress, "Before you confirm", a typed confirmation of the card's name, the work in four stages where the writing cannot be stopped,
 * the result with an Undo, and the calm states (no backup, none that fits, no emuMMC, the main card). The engine's own safety (the size, the checksum,
 * the main-card refusal, the exact undo) is proven in Rust (`core/emmcrestore.rs`, `tests/cli_contract.rs`); this proves what the person sees and is asked.
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { formatBytes } from "../../api/format";
import { GamesApiProvider, UiErrorException } from "../../api/gamesApi";
import type { GamesApi, ProgressListener } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import type { MockOptions } from "../../api/mockApi";
import { mockBackups } from "../../api/mockRestore";
import { ToastProvider } from "../../components/kit";
import { GamesProvider } from "../games/GamesContext";
import { RestoreView } from "./RestoreView";
import { pickDefault, restoreCanStop, restoreStageOf } from "./restoreModel";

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
      <RestoreView />
    </Providers>,
  );
const choose = (cardId: string) => window.localStorage.setItem("ssm.selectedCard", cardId);
const HERO_ACTION = t("restore.hero.action");

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

/** A held restore step whose progress the test plays by hand. */
function hold<K extends "emummcRestorePlan" | "emummcRestoreApply">(api: GamesApi, method: K) {
  let emit: ProgressListener = () => undefined;
  let release: () => void = () => undefined;
  let fail: (e: unknown) => void = () => undefined;
  const original = api[method].bind(api) as (...args: unknown[]) => Promise<unknown>;
  (api as unknown as Record<string, unknown>)[method] = (...args: unknown[]) => {
    emit = (args[args.length - 1] as ProgressListener) ?? (() => undefined);
    return new Promise((resolve, reject) => {
      release = () => original(...args).then(resolve, reject);
      fail = reject;
    });
  };
  return { play: (event: Parameters<ProgressListener>[0]) => act(() => emit(event)), release: () => release(), fail: (e: unknown) => fail(e) };
}

describe("the backups the engine found", () => {
  it("are listed newest first with whether they fit and whether a checksum file sits beside them, and nothing asks for a path", async () => {
    choose("card-test");
    view(mock());
    const list = await screen.findByRole("heading", { name: t("restore.list.title") });
    expect(list).toBeTruthy();
    const rows = screen.getAllByRole("listitem").filter((li) => li.classList.contains("item-row"));
    expect(rows).toHaveLength(3);
    expect(within(rows[0]).getByText(t("restore.pill.fits"))).toBeTruthy();
    expect(within(rows[0]).getByText(/checksum file found/)).toBeTruthy();
    expect(within(rows[1]).getByText(/no checksum file/)).toBeTruthy();
    expect(within(rows[2]).getByText(t("restore.pill.nofit"))).toBeTruthy();
    // The wrong size can't be chosen; nothing on the page is a place to type a path.
    expect((within(rows[2]).getByRole("button", { name: t("restore.row.action") }) as HTMLButtonElement).disabled).toBe(true);
    expect(screen.queryByRole("textbox")).toBeNull();
    // One obvious next step: the newest backup that fits.
    expect(screen.getAllByRole("button", { name: HERO_ACTION })).toHaveLength(1);
  });

  it("say so plainly when there is none, when none fits, when the card has no emuMMC and when the card is look only", async () => {
    choose("card-test");
    const none = view(mock({ backups: "none" }));
    expect(await screen.findByRole("heading", { name: t("restore.hero.empty") })).toBeTruthy();
    expect(screen.getByText(/\.sha256 file beside it/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: HERO_ACTION })).toBeNull();
    none.unmount();
    const nofit = view(mock({ backups: "nofit" }));
    expect(await screen.findByRole("heading", { name: t("restore.hero.nofit", { name: "SWITCHTEST" }) })).toBeTruthy();
    expect(screen.queryByRole("button", { name: HERO_ACTION })).toBeNull();
    nofit.unmount();
    const noEmummc = view(mock({ careEmummc: false }));
    expect(await screen.findByRole("heading", { name: t("restore.hero.none", { name: "SWITCHTEST" }) })).toBeTruthy();
    expect(screen.getByText(/nothing here was changed/)).toBeTruthy();
    noEmummc.unmount();
    choose("card-main");
    view(mock());
    expect(await screen.findByRole("heading", { name: t("care.banner.title") })).toBeTruthy();
    for (const button of await screen.findAllByRole("button", { name: t("restore.row.action") })) expect((button as HTMLButtonElement).disabled).toBe(true);
    expect(screen.queryByRole("button", { name: HERO_ACTION })).toBeNull();
  });
});

describe("comparing, confirming and putting it back", () => {
  it("compares first (read-only, with honest progress and a Stop), shows what would change, asks for the card's name, writes in stages that say they cannot be stopped, and offers an Undo", async () => {
    choose("card-test");
    const api = mock();
    let applied = 0;
    const planHold = hold(api, "emummcRestorePlan");
    const originalApply = api.emummcRestoreApply.bind(api);
    api.emummcRestoreApply = (...args) => {
      applied += 1;
      return originalApply(...args);
    };
    let undoneFile: string | null = null;
    const originalUndo = api.undo.bind(api);
    api.undo = (cardId, undoId, onProgress) => {
      undoneFile = undoId;
      return originalUndo(cardId, undoId, onProgress);
    };
    view(api);
    fireEvent.click(await screen.findByRole("button", { name: HERO_ACTION }));
    // The comparison: stage names, the engine's bytes, a clock, a Stop, and an honest line that it takes a while.
    const dialog = await screen.findByRole("dialog", { name: t("restore.drawer.title", { name: "SWITCHTEST" }) });
    const total = 31_305_236_480;
    planHold.play({ stage: "compare", message: "Comparing the card with the image", done: total / 4, total });
    const stages = within(dialog).getByRole("list", { name: t("care.stage.steps") });
    expect(within(stages).getAllByRole("listitem").map((li) => li.textContent)).toEqual(["Comparing", "Preparing", "Writing", "Checking"]);
    expect(within(dialog).getByText(t("care.stage.bytes", { done: formatBytes(total / 4), total: formatBytes(total) }))).toBeTruthy();
    expect(within(dialog).getByText(t("restore.hint.compare"))).toBeTruthy();
    expect(within(dialog).getByRole("button", { name: t("progress.cancel") })).toBeTruthy();
    expect(applied).toBe(0);
    planHold.release();
    // Before you confirm: how many places differ, how much would be written, what is replaced, the checksum, the time and the undo. Nothing is written.
    const review = await within(dialog).findByText(t("restore.review.sentence", { name: "SWITCHTEST", count: 401, size: formatBytes(4_294_967_296) }));
    expect(review).toBeTruthy();
    expect(within(dialog).getByText(t("restore.review.versions", { card: "23.5.0", image: "21.2.0" }))).toBeTruthy();
    expect(within(dialog).getByText(t("restore.review.replaced"))).toBeTruthy();
    expect(within(dialog).getByText(t("restore.review.checksum.match"))).toBeTruthy();
    expect(within(dialog).getByText(t("restore.review.time", { time: "12:49" }))).toBeTruthy();
    expect(applied).toBe(0);
    // The destructive button asks for the card's name first.
    fireEvent.click(within(dialog).getByRole("button", { name: t("restore.review.confirm") }));
    const confirm = await screen.findByRole("alertdialog");
    const go = within(confirm).getByRole("button", { name: t("restore.confirm.button") }) as HTMLButtonElement;
    expect(go.disabled).toBe(true);
    fireEvent.change(within(confirm).getByRole("textbox"), { target: { value: "SWITCH SD" } });
    expect(go.disabled).toBe(true);
    expect(applied).toBe(0);
    const applyHold = hold(api, "emummcRestoreApply");
    fireEvent.change(within(confirm).getByRole("textbox"), { target: { value: "switchtest" } });
    fireEvent.click(go);
    // The work: the comparison once more (it can still be stopped), then the writing (it cannot, and says so).
    await waitFor(() => expect(within(screen.getByRole("dialog")).getByText(t("restore.work.title", { name: "SWITCHTEST" }))).toBeTruthy());
    applyHold.play({ stage: "compare", message: "Comparing the card with the image", done: total / 2, total });
    expect(within(screen.getByRole("dialog")).getByText(t("restore.hint.again"))).toBeTruthy();
    expect(within(screen.getByRole("dialog")).getByRole("button", { name: t("progress.cancel") })).toBeTruthy();
    applyHold.play({ stage: "restore_write", message: "Writing the card (every changed area is saved first)" });
    expect(within(screen.getByRole("dialog")).queryByRole("button", { name: t("progress.cancel") })).toBeNull();
    expect(within(screen.getByRole("dialog")).getByText(t("restore.nostop"))).toBeTruthy();
    expect(screen.getByRole("dialog").getAttribute("aria-busy")).toBe("true");
    applyHold.play({ stage: "restore_verify", message: "Checking what was written", done: 100, total: 200 });
    expect(within(within(screen.getByRole("dialog")).getByRole("list", { name: t("care.stage.steps") })).getByText("Checking").closest("li")?.getAttribute("data-state")).toBe("current");
    applyHold.release();
    // After: done and checked, with an Undo.
    const done = await screen.findByRole("heading", { name: t("restore.done.headline") });
    const result = done.closest("section") as HTMLElement;
    expect(within(result).getByText(t("restore.done.checked", { areas: 401, size: formatBytes(4_294_967_296) }))).toBeTruthy();
    expect(within(result).getByText(t("restore.done.version", { version: "21.2.0" }))).toBeTruthy();
    expect(applied).toBe(1);
    fireEvent.click(within(result).getByRole("button", { name: t("undo.bar.action") }));
    expect(await screen.findByRole("heading", { name: t("restore.undo.done") })).toBeTruthy();
    expect(undoneFile).toMatch(/undo-.*emummc-restore\.delta$/);
  });

  it("a stopped comparison is calm: nothing was changed, and the engine's own words say so", async () => {
    choose("card-test");
    const api = mock();
    const planHold = hold(api, "emummcRestorePlan");
    view(api);
    fireEvent.click(await screen.findByRole("button", { name: HERO_ACTION }));
    const dialog = await screen.findByRole("dialog");
    planHold.play({ stage: "compare", message: "x", done: 10, total: 100 });
    planHold.fail(new UiErrorException({ kind: "cancelled", detail: "The comparison was stopped.", stillSafe: "Nothing was read from the card beyond what was compared, and nothing was written.", hint: "Compare again whenever you like." }));
    expect(await within(dialog).findByText("The comparison was stopped.")).toBeTruthy();
    expect(within(dialog).getByText(/nothing was written/)).toBeTruthy();
    expect(within(dialog).getByRole("button", { name: t("plan.back") })).toBeTruthy();
  });

  it("a card that already matches the backup says so and offers nothing to confirm", async () => {
    choose("card-test");
    const api = mock();
    const original = api.emummcRestorePlan.bind(api);
    api.emummcRestorePlan = async (...args) => ({ ...(await original(...args)), outcome: "nothing_to_do", ranges_to_write: 0, bytes_to_write: 0, card_version: "21.2.0", image_version: "21.2.0" });
    view(api);
    fireEvent.click(await screen.findByRole("button", { name: HERO_ACTION }));
    const dialog = await screen.findByRole("dialog");
    expect(await within(dialog).findByText(t("restore.review.nothing", { name: "SWITCHTEST" }))).toBeTruthy();
    expect(within(dialog).queryByRole("button", { name: t("restore.review.confirm") })).toBeNull();
    expect(within(dialog).getByText(t("restore.review.versions.same", { version: "21.2.0" }))).toBeTruthy();
  });

  it("a refusal (a checksum file that does not match) is shown in the engine's three parts, with the card untouched", async () => {
    choose("card-test");
    const api = mock();
    api.emummcRestorePlan = () => Promise.reject(new UiErrorException({ kind: "refused", detail: "The backup does not match its checksum file.", stillSafe: "Nothing was written to your card.", hint: "Use a backup whose checksum file matches, or make the backup again." }));
    view(api);
    fireEvent.click(await screen.findByRole("button", { name: HERO_ACTION }));
    const dialog = await screen.findByRole("dialog");
    expect(await within(dialog).findByText("The backup does not match its checksum file.")).toBeTruthy();
    expect(within(dialog).getByText("Nothing was written to your card.")).toBeTruthy();
    expect(within(dialog).getByText(/make the backup again/)).toBeTruthy();
  });
});

describe("Backups and undo", () => {
  it("lists the restore's undo file by what it was, for the card it belongs to", async () => {
    choose("card-test");
    const api = mock();
    const cardId = (await api.listCards()).find((c) => c.label === "SWITCHTEST")?.id ?? "";
    const plan = await api.emummcRestorePlan("card:SWITCHTEST", mockBackups().images[0].path);
    await api.emummcRestoreApply("card:SWITCHTEST", plan.image, plan.plan_hash);
    const entries = await api.listUndo(cardId);
    expect(entries[0].description).toBe(t("undo.entry.emummc.restore"));
    expect(entries[0].canUndo).toBe(true);
  });
});

describe("the model", () => {
  it("maps the engine's stages onto four, and only lets the person stop before the writer starts", () => {
    for (const stage of ["plan", "read", "compare"]) expect(restoreStageOf(stage)).toBe("compare");
    expect(restoreStageOf("build")).toBe("build");
    for (const stage of ["restore_write", "write", "verify"]) expect(restoreStageOf(stage)).toBe("write");
    expect(restoreStageOf("restore_verify")).toBe("verify");
    expect(restoreStageOf("online")).toBeNull();
    expect(restoreCanStop("compare")).toBe(true);
    expect(restoreCanStop("build")).toBe(true);
    for (const stage of ["restore_write", "write", "verify", "restore_verify"]) expect(restoreCanStop(stage)).toBe(false);
  });

  it("picks the newest backup that can fit, never one known not to", () => {
    const images = mockBackups().images;
    expect(pickDefault(images)?.file_name).toBe(images[0].file_name);
    expect(pickDefault([{ ...images[0], fits: false }, { ...images[1], fits: null }])?.fits).toBeNull();
    expect(pickDefault([{ ...images[0], fits: false }])).toBeNull();
    expect(pickDefault([])).toBeNull();
  });
});
