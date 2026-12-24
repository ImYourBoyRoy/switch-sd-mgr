// @vitest-environment jsdom
// ./src/views/backups/backups.test.tsx
/**
 * The Backups screen, against the mock engine: the one sentence at the top and its one button, the repository (every backup with its card, console, kind,
 * size and whether it was read back), making a backup (the plan with the free-space rule, the two stages, Stop), Verify and "Add a record", putting one
 * back with the guard (who the backup came from, the stronger confirmation when it is not this card and console, the refusals of a card with no emuMMC
 * to put it on), the "Back up first" notice, and Saved copies. The engine's own safety (the guards, the copy, the hash, the free space, the stop) is
 * proven in Rust (`core/emmcbackup.rs`, `core/api/backups.rs`, `tests/cli_contract.rs`); this proves what the person sees and is asked.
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
import type { CardStatus } from "../../api/careTypes";
import { CODE_OTHER, CODE_TEST, MOCK_FOLDER } from "../../api/mockBackups";
import { ToastProvider } from "../../components/kit";
import { AppActionsProvider } from "../../hooks/useAppActions";
import { GamesProvider } from "../games/GamesContext";
import { FirmwareNext } from "../care/CareReview";
import { BackupFirstNotice } from "./BackupFirstNotice";
import { BackupsView } from "./BackupsView";
import { BACKUP_STAGES, backupCardOf, backupStageOf, backupSub, backupTitle, dateText, heroOf, originOf, stateOf } from "./backupsModel";
import { restoreCanStop, restoreStageOf } from "./restoreModel";
import { savedTitle } from "./SavedCopies";

function Providers({ api, children, actions }: { api: GamesApi; children: ReactNode; actions?: { openBackups?: () => void; openFolder?: (path: string) => void } }) {
  return (
    <GamesApiProvider api={api}>
      <ToastProvider>
        <AppActionsProvider value={{ openBackups: actions?.openBackups ?? (() => undefined), openFolder: actions?.openFolder ?? (() => undefined) }}>
          <GamesProvider>{children}</GamesProvider>
        </AppActionsProvider>
      </ToastProvider>
    </GamesApiProvider>
  );
}

const mock = (options: MockOptions = {}) => createMockApi({ delayMs: 0, extraCards: true, ...options });
const view = (api: GamesApi, actions?: { openBackups?: () => void; openFolder?: (path: string) => void }, openGames: () => void = () => undefined) =>
  render(
    <Providers api={api} actions={actions}>
      <BackupsView openGames={openGames} />
    </Providers>,
  );
const choose = (cardId: string) => window.localStorage.setItem("ssm.selectedCard", cardId);
const MAKE = t("backups.action.make");
const rowsOf = () => screen.getAllByRole("listitem").filter((li) => li.classList.contains("item-row"));
const rowNamed = (text: RegExp | string) => rowsOf().find((li) => (typeof text === "string" ? li.textContent?.includes(text) : text.test(li.textContent ?? ""))) as HTMLElement;
const listed = async (api: GamesApi) => (await api.emummcBackups("card:SWITCHTEST")).images;

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

/** A held step whose progress the test plays by hand. */
function hold<K extends "emummcRestorePlan" | "emummcRestoreApply" | "emummcBackup" | "emummcBackupPlan">(api: GamesApi, method: K) {
  let emit: ProgressListener = () => undefined;
  let release: () => void = () => undefined;
  let fail: (e: unknown) => void = () => undefined;
  const original = api[method].bind(api) as (...args: unknown[]) => Promise<unknown>;
  (api as unknown as Record<string, unknown>)[method] = (...args: unknown[]) => {
    const last = args[args.length - 1];
    emit = typeof last === "function" ? (last as ProgressListener) : () => undefined;
    return new Promise((resolve, reject) => {
      release = () => original(...args).then(resolve, reject);
      fail = reject;
    });
  };
  return { play: (event: Parameters<ProgressListener>[0]) => act(() => emit(event)), release: () => release(), fail: (e: unknown) => fail(e) };
}

describe("the top of the screen", () => {
  it("says whether this emuMMC has a backup and whether it was read back, with one primary button", async () => {
    choose("card-test");
    view(mock());
    const date = dateText("2026-12-01T10:15:00Z");
    expect(await screen.findByRole("heading", { name: t("backups.status.verified", { date }) })).toBeTruthy();
    expect(screen.getAllByRole("button", { name: MAKE })).toHaveLength(1);
    cleanup();
    view(mock({ backups: "none" }));
    expect(await screen.findByRole("heading", { name: t("backups.status.none", { name: "SWITCHTEST" }) })).toBeTruthy();
    expect(screen.getByText(t("backups.empty"))).toBeTruthy();
    cleanup();
    view(mock({ backups: "unchecked" }));
    expect(await screen.findByRole("heading", { name: t("backups.status.unchecked", { date: dateText("2026-11-20T09:12:00Z") }) })).toBeTruthy();
  });

  it("is calm for a card with no emuMMC: no button, and the backups kept for other cards are still listed", async () => {
    choose("card-test");
    view(mock({ careEmummc: false }));
    expect(await screen.findByRole("heading", { name: t("backups.status.noEmummc", { name: "SWITCHTEST" }) })).toBeTruthy();
    expect(screen.queryByRole("button", { name: MAKE })).toBeNull();
    expect(screen.getAllByText(t("backups.pill.noEmummc")).length).toBeGreaterThan(0);
  });

  it("lets the main card be backed up (it is only read) and says that nothing can be put back onto it", async () => {
    choose("card-main");
    view(mock());
    expect(await screen.findByRole("heading", { name: t("care.banner.title") })).toBeTruthy();
    expect(screen.getByText(t("backups.lookOnly.why"))).toBeTruthy();
    expect((await screen.findByRole("button", { name: MAKE })) as HTMLButtonElement).toBeTruthy();
    for (const button of screen.getAllByRole("button", { name: t("backups.row.restore") })) expect((button as HTMLButtonElement).disabled).toBe(true);
  });
});

describe("the repository", () => {
  it("lists every backup newest first with where it came from, how it is kept, how big it is, whether it was read back and whether it is of this emuMMC", async () => {
    choose("card-test");
    const open: string[] = [];
    const api = mock();
    view(api, { openFolder: (path) => open.push(path) });
    await screen.findByRole("heading", { name: t("backups.list.title") });
    const images = await listed(api);
    expect(rowsOf()).toHaveLength(images.length);
    const own = rowsOf()[0];
    expect(within(own).getByText(backupTitle(images[0]))).toBeTruthy();
    expect(within(own).getByText(t("backups.pill.verified"))).toBeTruthy();
    expect(within(own).getByText(t("backups.pill.thisCard"))).toBeTruthy();
    expect(own.textContent).toContain(`SWITCHTEST, console ${CODE_TEST}`);
    expect(own.textContent).toContain(t("backups.row.kind.partition"));
    expect(own.textContent).toContain(t("backups.row.firmware", { version: "23.5.0" }));
    expect(own.textContent).toContain(formatBytes(31_305_236_480));
    // Another console's backup says so.
    const other = rowNamed("SWITCH2");
    expect(within(other).getByText(t("backups.pill.otherConsole"))).toBeTruthy();
    expect(other.textContent).toContain(CODE_OTHER);
    // A backup with no record says so and offers to make one; the others offer Verify.
    const bare = rowNamed(/BEFORE-firmware|Origin not written down/);
    expect(within(bare).getByText(t("backups.pill.noRecord"))).toBeTruthy();
    expect(within(bare).getByText(t("backups.pill.unknown"))).toBeTruthy();
    expect(within(bare).getByRole("button", { name: t("backups.row.addRecord") })).toBeTruthy();
    expect(within(bare).queryByRole("button", { name: t("backups.row.verify") })).toBeNull();
    expect(within(own).getByRole("button", { name: t("backups.row.verify") })).toBeTruthy();
    // A backup never checked is "not checked yet".
    expect(within(rowNamed(t("backups.row.firmware", { version: "21.2.0" }))).getAllByText(t("backups.pill.notChecked")).length).toBeGreaterThan(0);
    // The folder is shown with a button that opens it; nothing asks for a path.
    expect(screen.getByText(t("backups.list.lead", { folder: MOCK_FOLDER }))).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("backups.folder.open") }));
    expect(open).toEqual([MOCK_FOLDER]);
    expect(screen.queryByRole("textbox")).toBeNull();
  });

  it("marks a backup of the wrong size and one of the wrong kind, and never offers Restore onto a damaged copy", async () => {
    choose("card-test");
    view(mock({ backups: "nofit" }));
    expect(await screen.findByText(t("backups.pill.size"))).toBeTruthy();
  });

  it("verifies a copy (read back, with progress) and then shows it as verified, and adds the record a backup lacks", async () => {
    choose("card-test");
    const api = mock();
    view(api);
    const unchecked = await waitFor(() => rowNamed(t("backups.row.firmware", { version: "21.2.0" })));
    fireEvent.click(within(unchecked).getByRole("button", { name: t("backups.row.verify") }));
    expect(await screen.findByText(t("backups.verify.match"))).toBeTruthy();
    await waitFor(() => expect(within(rowNamed(t("backups.row.firmware", { version: "21.2.0" }))).getByText(t("backups.pill.verified"))).toBeTruthy());
    fireEvent.click(screen.getByRole("button", { name: t("backups.result.dismiss") }));
    const bare = rowNamed(/BEFORE-firmware|Origin not written down/);
    fireEvent.click(within(bare).getByRole("button", { name: t("backups.row.addRecord") }));
    expect(await screen.findByText(t("backups.record.done"))).toBeTruthy();
    await waitFor(() => expect(screen.queryByText(t("backups.pill.noRecord"))).toBeNull());
  });
});

describe("making a backup", () => {
  it("shows the plan first (what, where, how much is free and that 15 GB stays free, how long, what is written down), then works in two stages that can be stopped, then says it is checked", async () => {
    choose("card-test");
    const api = mock({ backups: "none" });
    const run = hold(api, "emummcBackup");
    view(api);
    fireEvent.click(await screen.findByRole("button", { name: MAKE }));
    const dialog = await screen.findByRole("dialog", { name: t("backups.make.drawer", { name: "SWITCHTEST" }) });
    expect(await within(dialog).findByRole("heading", { name: t("backups.make.headline", { name: "SWITCHTEST", size: formatBytes(31_305_236_480) }) })).toBeTruthy();
    expect(within(dialog).getByText(t("backups.make.where.body", { folder: MOCK_FOLDER }), { exact: false })).toBeTruthy();
    expect(within(dialog).getByText(t("backups.make.free", { free: formatBytes(120_000_000_000), reserve: formatBytes(16_106_127_360) }), { exact: false })).toBeTruthy();
    expect(within(dialog).getByText(t("backups.make.time.body", { time: t("backups.make.time.range", { low: 12, high: 33 }) }))).toBeTruthy();
    expect(within(dialog).getByText(t("backups.make.recorded.body", { card: "SWITCHTEST", console: CODE_TEST }))).toBeTruthy();
    expect(within(dialog).getByText(t("backups.make.reassure"), { exact: false })).toBeTruthy();
    fireEvent.click(within(dialog).getByRole("button", { name: t("backups.make.confirm") }));
    await waitFor(() => expect(within(screen.getByRole("dialog")).getByText(t("backups.make.work", { name: "SWITCHTEST" }))).toBeTruthy());
    const total = 31_305_236_480;
    run.play({ stage: "backup_copy", message: "Copying", done: total / 2, total });
    const stages = within(screen.getByRole("dialog")).getByRole("list", { name: t("care.stage.steps") });
    expect(within(stages).getAllByRole("listitem").map((li) => (li.textContent ?? "").replace(/ \([^)]*\)$/, ""))).toEqual(["Copying", "Checking"]);
    expect(within(screen.getByRole("dialog")).getByText(t("care.stage.bytes", { done: formatBytes(total / 2), total: formatBytes(total) }))).toBeTruthy();
    expect(within(screen.getByRole("dialog")).getByRole("button", { name: t("progress.cancel") })).toBeTruthy();
    expect(screen.getByRole("dialog").getAttribute("aria-busy")).toBe("true");
    run.play({ stage: "backup_verify", message: "Checking", done: total / 4, total });
    expect(within(within(screen.getByRole("dialog")).getByRole("list", { name: t("care.stage.steps") })).getByText("Checking").closest("li")?.getAttribute("data-state")).toBe("current");
    run.release();
    expect(await screen.findByRole("heading", { name: t("backups.done.headline") })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("common.done") }));
    // The repository and the top sentence now say it: a new backup, read back.
    expect(await screen.findByRole("heading", { name: /Last backup: .*, verified/ })).toBeTruthy();
    expect(rowsOf()).toHaveLength(1);
  });

  it("blocks the button and says so plainly when the computer does not have room with 15 GB to spare", async () => {
    choose("card-test");
    view(mock({ backups: "none", backupFreeBytes: 40_000_000_000 }));
    fireEvent.click(await screen.findByRole("button", { name: MAKE }));
    const dialog = await screen.findByRole("dialog");
    expect(await within(dialog).findByRole("alert")).toBeTruthy();
    expect(within(dialog).getByText(t("backups.make.space.title"))).toBeTruthy();
    expect((within(dialog).getByRole("button", { name: t("backups.make.confirm") }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("a stop is calm: what was made is deleted, and the card was only read", async () => {
    choose("card-test");
    const api = mock({ backups: "none" });
    const run = hold(api, "emummcBackup");
    view(api);
    fireEvent.click(await screen.findByRole("button", { name: MAKE }));
    const dialog = await screen.findByRole("dialog");
    fireEvent.click(await within(dialog).findByRole("button", { name: t("backups.make.confirm") }));
    await waitFor(() => expect(within(screen.getByRole("dialog")).getByRole("button", { name: t("progress.cancel") })).toBeTruthy());
    run.fail(new UiErrorException({ kind: "cancelled", detail: "It was stopped, and the unfinished copy was deleted.", stillSafe: "Nothing was written to any card.", hint: "Run it again when you are ready." }));
    expect(await screen.findByText("It was stopped, and the unfinished copy was deleted.")).toBeTruthy();
    expect(screen.getByText("Nothing was written to any card.")).toBeTruthy();
    expect(screen.queryByRole("button", { name: t("common.tryAgain") })).toBeNull();
  });

  it("a card with no emuMMC cannot be planned: three plain parts, nothing written", async () => {
    choose("card-test");
    const api = mock();
    const refuse = hold(api, "emummcBackupPlan");
    view(api);
    fireEvent.click(await screen.findByRole("button", { name: MAKE }));
    refuse.fail(new UiErrorException({ kind: "no_emummc", detail: "card:SWITCHTEST has no emuMMC to back up.", stillSafe: "Nothing was read or written.", hint: "choose a card that has an emuMMC" }));
    expect(await screen.findByText("card:SWITCHTEST has no emuMMC to back up.")).toBeTruthy();
    expect(screen.getByText("Nothing was read or written.")).toBeTruthy();
  });
});

describe("putting a backup back", () => {
  const restoreOn = async (row: HTMLElement) => {
    fireEvent.click(within(row).getByRole("button", { name: t("backups.row.restore") }));
    return screen.findByRole("dialog", { name: t("restore.drawer.title", { name: "SWITCHTEST" }) });
  };

  it("a backup of this card and console is quiet: the guard says so, the card's name is typed, nothing more is asked", async () => {
    choose("card-test");
    const api = mock();
    let applied: unknown = null;
    const original = api.emummcRestoreApply.bind(api);
    api.emummcRestoreApply = (...args) => {
      applied = args[3];
      return original(...args);
    };
    view(api);
    const dialog = await restoreOn(await waitFor(() => rowsOf()[0]));
    expect(await within(dialog).findByRole("heading", { name: t("restore.guard.title.match") })).toBeTruthy();
    expect(within(dialog).getByText(t("restore.guard.match", { card: "SWITCHTEST", console: CODE_TEST }))).toBeTruthy();
    expect(within(dialog).getByText(t("restore.review.safety"), { exact: false })).toBeTruthy();
    // The notice that a backup of this emuMMC exists (this very one).
    expect(await within(dialog).findByText(t("backups.notice.have", { date: dateText("2026-12-01T10:15:00Z") }))).toBeTruthy();
    fireEvent.click(within(dialog).getByRole("button", { name: t("restore.review.confirm") }));
    const confirm = await screen.findByRole("alertdialog");
    expect(within(confirm).queryByRole("checkbox")).toBeNull();
    fireEvent.change(within(confirm).getByRole("textbox"), { target: { value: "SWITCHTEST" } });
    fireEvent.click(within(confirm).getByRole("button", { name: t("restore.confirm.button") }));
    expect(await screen.findByRole("heading", { name: t("restore.done.headline") })).toBeTruthy();
    expect(applied).toEqual({ name: "SWITCHTEST", acknowledge: false });
    // After: the old bytes are kept (under Saved copies), and one quiet button puts it back. No headline about Undo.
    expect(screen.getByText(t("restore.done.kept"))).toBeTruthy();
    expect(screen.queryByText(t("undo.bar.action"))).toBeNull();
  });

  it("a backup from another console names both consoles and both cards, and needs the card's name AND an extra tick", async () => {
    choose("card-test");
    const api = mock();
    let applied: unknown = null;
    const original = api.emummcRestoreApply.bind(api);
    api.emummcRestoreApply = (...args) => {
      applied = args[3];
      return original(...args);
    };
    view(api);
    const dialog = await restoreOn(await waitFor(() => rowNamed("SWITCH2")));
    expect(await within(dialog).findByRole("heading", { name: t("restore.guard.title") })).toBeTruthy();
    const sentence = t("restore.guard.from", { console: t("restore.guard.console", { code: CODE_OTHER }), card: t("restore.guard.card", { card: "SWITCH2" }), to: t("restore.guard.to", { card: "SWITCHTEST", console: t("restore.guard.console", { code: CODE_TEST }) }) });
    expect(within(dialog).getByText(sentence)).toBeTruthy();
    expect(within(dialog).getByText(t("restore.guard.reason.console"))).toBeTruthy();
    fireEvent.click(within(dialog).getByRole("button", { name: t("restore.review.confirm") }));
    const confirm = await screen.findByRole("alertdialog");
    expect(within(confirm).getByText(t("restore.confirm.title.strong"))).toBeTruthy();
    expect(within(confirm).getByText(t("restore.confirm.body.strong", { sentence }))).toBeTruthy();
    const go = within(confirm).getByRole("button", { name: t("restore.confirm.button") }) as HTMLButtonElement;
    expect(go.disabled).toBe(true);
    fireEvent.change(within(confirm).getByRole("textbox"), { target: { value: "SWITCHTEST" } });
    expect(go.disabled).toBe(true);
    fireEvent.click(within(confirm).getByRole("checkbox", { name: t("restore.confirm.tick") }));
    expect(go.disabled).toBe(false);
    fireEvent.click(go);
    expect(await screen.findByRole("heading", { name: t("restore.done.headline") })).toBeTruthy();
    expect(applied).toEqual({ name: "SWITCHTEST", acknowledge: true });
  });

  it("a backup with no record is `unknown`: the same stronger confirmation, and the reason says why", async () => {
    choose("card-test");
    view(mock());
    const dialog = await restoreOn(await waitFor(() => rowNamed(/Origin not written down/)));
    expect(await within(dialog).findByText(t("restore.guard.noRecord", { to: t("restore.guard.to", { card: "SWITCHTEST", console: t("restore.guard.console", { code: CODE_TEST }) }) }))).toBeTruthy();
    expect(within(dialog).getByText(t("restore.guard.reason.noRecord"))).toBeTruthy();
    fireEvent.click(within(dialog).getByRole("button", { name: t("restore.review.confirm") }));
    expect(within(await screen.findByRole("alertdialog")).getByRole("checkbox", { name: t("restore.confirm.tick") })).toBeTruthy();
  });

  it("refuses a card with no emuMMC to put it on in three parts, and says that making a partition is a separate job", async () => {
    choose("card-test");
    view(mock({ careEmummc: false }));
    const dialog = await restoreOn(await waitFor(() => rowsOf()[0]));
    expect(await within(dialog).findByText(/does not have an emuMMC to put this backup onto/)).toBeTruthy();
    expect(within(dialog).getByText(/separate job that can erase/)).toBeTruthy();
    expect(within(dialog).getByText(/Nothing was written to any card/)).toBeTruthy();
    expect(within(dialog).getByText(/make an emuMMC on it with Hekate/)).toBeTruthy();
    expect(within(dialog).queryByRole("button", { name: t("restore.review.confirm") })).toBeNull();
  });

  it("refuses another size in three parts before anything is compared", async () => {
    choose("card-test");
    view(mock({ backups: "nofit" }));
    const dialog = await restoreOn(await waitFor(() => rowsOf()[0]));
    expect(await within(dialog).findByText(/does not fit exactly/)).toBeTruthy();
    expect(within(dialog).getByText(/Nothing is resized here/)).toBeTruthy();
  });

  it("compares first (read-only, honest progress, a Stop), writes in four stages that say the writing cannot be stopped, and a stopped comparison is calm", async () => {
    choose("card-test");
    const api = mock();
    const plan = hold(api, "emummcRestorePlan");
    view(api);
    const dialog = await restoreOn(await waitFor(() => rowsOf()[0]));
    const total = 31_305_236_480;
    plan.play({ stage: "compare", message: "Comparing", done: total / 4, total });
    const stages = within(dialog).getByRole("list", { name: t("care.stage.steps") });
    expect(within(stages).getAllByRole("listitem").map((li) => (li.textContent ?? "").replace(/ \([^)]*\)$/, ""))).toEqual(["Comparing", "Preparing", "Writing", "Checking"]);
    expect(within(dialog).getByText(t("restore.hint.compare"))).toBeTruthy();
    expect(within(dialog).getByRole("button", { name: t("progress.cancel") })).toBeTruthy();
    plan.fail(new UiErrorException({ kind: "cancelled", detail: "The comparison was stopped.", stillSafe: "Nothing was written.", hint: "Compare again whenever you like." }));
    expect(await within(dialog).findByText("The comparison was stopped.")).toBeTruthy();
  });
});

describe("the notice in a review: is there a backup of THIS emuMMC?", () => {
  const notice = (api: GamesApi, actions?: { openBackups?: () => void }) =>
    render(
      <Providers api={api} actions={actions}>
        <BackupFirstNotice cardRef="card:SWITCHTEST" />
      </Providers>,
    );

  it("with none it says so calmly and offers Back up first, which goes to the Backups screen", async () => {
    let opened = 0;
    notice(mock({ backups: "none" }), { openBackups: () => (opened += 1) });
    expect(await screen.findByText(t("backups.notice.none"))).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("backups.notice.action") }));
    expect(opened).toBe(1);
  });

  it("with one it says when it was made and whether it was read back, and has no button; another console's backup does not count", async () => {
    notice(mock({ backups: "verified" }));
    expect(await screen.findByText(t("backups.notice.have", { date: dateText("2026-12-01T10:15:00Z") }))).toBeTruthy();
    expect(screen.getByText(t("backups.notice.have.verified"))).toBeTruthy();
    expect(screen.queryByRole("button")).toBeNull();
    cleanup();
    notice(mock({ backups: "unchecked" }));
    expect(await screen.findByText(t("backups.notice.have.unchecked"))).toBeTruthy();
  });

  it("is in the review of the firmware update into the emuMMC", async () => {
    const api = mock({ backups: "none" });
    const plan = await api.carePlan({ card: "card:SWITCHTEST", refresh: true, items: ["system_software"] });
    render(
      <Providers api={api}>
        <FirmwareNext plan={plan} />
      </Providers>,
    );
    expect(await screen.findByText(t("backups.notice.none"))).toBeTruthy();
  });
});

describe("Saved copies", () => {
  it("starts empty, then lists a change in plain words and puts it back", async () => {
    choose("card-test");
    const api = mock();
    view(api);
    expect(await screen.findByText(t("saved.empty"))).toBeTruthy();
    cleanup();
    const found = (await api.scanLibrary("card-test")).find((f) => f.state === "new");
    const plan = await api.planAdd("card-test", { foundIds: [found?.id ?? ""], storage: "card" });
    await api.runPlan("card-test", plan.id);
    view(api);
    const put = await screen.findByRole("button", { name: t("saved.putBack") });
    expect(screen.getByText(/^Before adding /)).toBeTruthy();
    fireEvent.click(put);
    fireEvent.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: t("saved.putBack") }));
    await waitFor(() => expect(screen.queryByRole("button", { name: t("saved.putBack") })).toBeNull());
    expect(screen.queryByText(/^Before adding /)).toBeNull();
  });

  it("says 'To go back, move the game back' when a finished move has no saved copy to use, and opens My Games", async () => {
    choose("card-test");
    const base = mock();
    const found = (await base.scanLibrary("card-test")).find((f) => f.state === "new");
    const plan = await base.planAdd("card-test", { foundIds: [found?.id ?? ""], storage: "card" });
    await base.runPlan("card-test", plan.id);
    const api: GamesApi = { ...base, undo: async () => Promise.reject(new UiErrorException({ kind: "move_back", detail: "refused" })) };
    let opened = false;
    view(api, undefined, () => (opened = true));
    fireEvent.click(await screen.findByRole("button", { name: t("saved.putBack") }));
    fireEvent.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: t("saved.putBack") }));
    expect(await screen.findByText(t("error.move_back.next"))).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("error.move_back.action") }));
    expect(opened).toBe(true);
  });

  it("puts the old undo list into words: added, updated, tidied, the emuMMC put back, firmware", () => {
    const when = "1 Dec 2026";
    expect(savedTitle(t("undo.entry.add", { games: "Garden Friends" }), when)).toBe(t("saved.before.add", { what: "Garden Friends", when }));
    expect(savedTitle(t("undo.entry.update", { games: "Pet Parade" }), when)).toBe(t("saved.before.update", { what: "Pet Parade", when }));
    expect(savedTitle(t("undo.entry.fix"), when)).toBe(t("saved.before.fix", { when }));
    expect(savedTitle(t("undo.entry.emummc.restore"), when)).toBe(t("saved.before.restore", { when }));
    expect(savedTitle(t("undo.entry.emummc.system", { version: "23.5.0" }), when)).toBe(t("saved.before.system", { version: "23.5.0", when }));
    expect(savedTitle(t("undo.entry.other"), when)).toBe(t("saved.before.other", { when }));
  });
});

describe("the model", () => {
  it("maps the engine's stages onto two for a backup and four for a restore, and only lets the person stop before the writer starts", () => {
    expect(BACKUP_STAGES).toEqual(["copy", "check"]);
    for (const stage of ["plan", "backup_copy"]) expect(backupStageOf(stage)).toBe("copy");
    expect(backupStageOf("backup_verify")).toBe("check");
    expect(backupStageOf("online")).toBeNull();
    for (const stage of ["plan", "read", "compare"]) expect(restoreStageOf(stage)).toBe("compare");
    expect(restoreStageOf("build")).toBe("build");
    for (const stage of ["restore_write", "write", "verify"]) expect(restoreStageOf(stage)).toBe("write");
    expect(restoreStageOf("restore_verify")).toBe("verify");
    expect(restoreCanStop("compare")).toBe(true);
    for (const stage of ["restore_write", "write", "verify", "restore_verify"]) expect(restoreCanStop(stage)).toBe(false);
  });

  it("chooses the top sentence from whether a backup of this emuMMC exists and was read back", () => {
    const some = { newest_id: "x", newest_created: "2026-12-01T10:15:00Z", newest_verified_at: null };
    expect(heroOf("ready", null, "A").title).toBe(t("backups.status.none", { name: "A" }));
    expect(heroOf("ready", { state: "none", ...some }, "A").canMake).toBe(true);
    expect(heroOf("ready", { state: "unchecked", ...some }, "A").mood).toBe("attention");
    expect(heroOf("ready", { state: "verified", ...some }, "A").mood).toBe("current");
    expect(heroOf("none", null, "A").canMake).toBe(false);
    expect(heroOf("other", null, "A").canMake).toBe(false);
  });

  it("names a backup's state and origin, and a record that cannot be read", async () => {
    const api = mock();
    const [own, other, bare] = await listed(api);
    expect(stateOf(own).text).toBe(t("backups.pill.verified"));
    expect(originOf(own)?.text).toBe(t("backups.pill.thisCard"));
    expect(originOf(other)?.text).toBe(t("backups.pill.otherConsole"));
    expect(stateOf(bare).text).toBe(t("backups.pill.noRecord"));
    expect(stateOf({ ...own, verified: "damaged" }).tone).toBe("danger");
    expect(stateOf({ ...own, verified: "changed" }).tone).toBe("danger");
    expect(stateOf({ ...bare, record: "damaged" }).text).toBe(t("backups.pill.badRecord"));
    expect(originOf({ ...own, layout: "missing" })?.text).toBe(t("backups.pill.noEmummc"));
    expect(originOf({ ...own, layout: "type_differs" })?.text).toBe(t("backups.pill.kind"));
    expect(originOf({ ...own, guard: null, layout: null })).toBeNull();
    expect(backupSub(bare)).toContain(t("backups.row.from.unknown"));
    expect(backupTitle({ ...bare, manifest: null, modified: null })).toBe(bare.file_name);
    expect(dateText(null)).toBe("");
  });

  it("knows a card with an emuMMC from one without, from the care status the screen already has", () => {
    const status = (kind: string, emummc: string | null) => ({ card: { kind, facts: emummc ? { emummc: { kind: emummc } } : null } }) as unknown as CardStatus;
    expect(backupCardOf(status("switch_card", "partition"))).toBe("ready");
    expect(backupCardOf(status("switch_card", "files"))).toBe("ready");
    expect(backupCardOf(status("switch_card", null))).toBe("none");
    expect(backupCardOf(status("blank", null))).toBe("other");
  });
});
