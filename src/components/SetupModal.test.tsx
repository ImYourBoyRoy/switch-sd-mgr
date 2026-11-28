// @vitest-environment jsdom
// ./src/components/SetupModal.test.tsx
/** The live setup: steps already satisfied are skipped, every choice is applied at once, keys show as counts only, every step has Back and Skip. */
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { t } from "../i18n";
import { UiErrorException } from "../api/gamesApi";
import { SetupModal } from "./SetupModal";
import { fakeController, freshStatus, keysFound, mainCard, testCard } from "./setupFixtures.test-support";

afterEach(cleanup);

function show(controller = fakeController(), extra: Partial<Parameters<typeof SetupModal>[0]> = {}) {
  const props = {
    open: true,
    rerun: false,
    controller,
    browse: vi.fn(async () => "/home/kid/Chosen"),
    useStarter: vi.fn(async () => 48),
    importFile: vi.fn(async () => 5),
    onFinish: vi.fn(),
    onScan: vi.fn(),
    onChanged: vi.fn(),
    pollMs: 0,
    ...extra,
  };
  render(<SetupModal {...props} />);
  return props;
}

describe("SetupModal", () => {
  it("starts at the first step that still needs something and skips what is already set", async () => {
    const status = freshStatus({ satisfied: { card: true, keys: true, folders: true, sources: false } });
    show(fakeController(() => status));
    expect(await screen.findByText(t("setup.sources.title"))).toBeTruthy();
    expect(screen.getByText(t("setup.step", { current: 1, total: 2 }))).toBeTruthy();
    expect(screen.queryByText(t("setup.card.title"))).toBeNull();
  });

  it("goes straight to the summary when everything is already set up", async () => {
    const status = freshStatus({ satisfied: { card: true, keys: true, folders: true, sources: true } });
    show(fakeController(() => status));
    expect(await screen.findByText(t("setup.ready.title"))).toBeTruthy();
    expect(screen.getByText(t("setup.allDone"))).toBeTruthy();
  });

  it("shows every step when it is run again from Settings", async () => {
    const status = freshStatus({ satisfied: { card: true, keys: true, folders: true, sources: true } });
    show(fakeController(() => status), { rerun: true });
    expect(await screen.findByText(t("setup.card.title"))).toBeTruthy();
    expect(screen.getByText(t("setup.step", { current: 1, total: 5 }))).toBeTruthy();
    expect(screen.getByText(t("setup.alreadySet"))).toBeTruthy();
  });

  it("applies the chosen card at once and says plainly that the main card is only read", async () => {
    let status = freshStatus({ cards: [mainCard, testCard] });
    const controller = fakeController(() => status);
    controller.setFolder.mockImplementation(async (_key: string, path: string) => {
      status = freshStatus({ cards: status.cards.map((c) => ({ ...c, selected: c.mount === path })), satisfied: { ...status.satisfied, card: true } });
    });
    const props = show(controller);
    expect(await screen.findByText(t("setup.card.role.main_card"))).toBeTruthy();
    expect(screen.getByText(t("setup.card.role.test_card"))).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: `${t("setup.card.use")}: SWITCHTEST` }));
    await waitFor(() => expect(controller.setFolder).toHaveBeenCalledWith("card", "/media/me/SWITCHTEST"));
    expect(await screen.findByText(t("setup.card.chosen", { name: "SWITCHTEST" }))).toBeTruthy();
    expect(props.onChanged).toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: `${t("setup.card.use")}: SWITCH SD` }));
    expect(await screen.findByText(t("setup.card.chosen.main", { name: "SWITCH SD" }))).toBeTruthy();
  });

  it("says so when no card is plugged in, and offers a folder instead", async () => {
    const controller = fakeController();
    show(controller);
    expect(await screen.findByText(t("setup.card.none"))).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("setup.folders.browse") }));
    await waitFor(() => expect(controller.setFolder).toHaveBeenCalledWith("card", "/home/kid/Chosen"));
  });

  it("shows found keys as counts and where, reads them in place and never shows a key", async () => {
    const status = freshStatus({ cards: [{ ...testCard, selected: true, hasKeys: true }], keys: keysFound("sd_card"), satisfied: { card: false, keys: true, folders: true, sources: true } });
    // Only the card step is unsatisfied in this status; run it again to see the keys step too.
    show(fakeController(() => status), { rerun: true });
    fireEvent.click(await screen.findByRole("button", { name: t("setup.next") }));
    expect(await screen.findByText(t("setup.keys.found", { where: t("setup.keys.where.sd_card") }))).toBeTruthy();
    expect(screen.getByText(t("setup.keys.inplace"))).toBeTruthy();
    expect(screen.getByText(t("setup.keys.titleKeys", { count: 12 }))).toBeTruthy();
    expect(screen.getByText(/20 master keys/)).toBeTruthy();
    expect(screen.getByRole("button", { name: t("setup.keys.use") })).toBeTruthy();
    expect(document.body.textContent).not.toMatch(/[0-9a-f]{32}/i);
  });

  it("explains how to get keys when none are found, without any link, and can make a private keys folder", async () => {
    const controller = fakeController();
    show(controller, { rerun: true });
    fireEvent.click(await screen.findByRole("button", { name: t("setup.next") }));
    expect(await screen.findByText(t("setup.keys.none"))).toBeTruthy();
    expect(screen.getByText(/Lockpick_RCM/)).toBeTruthy();
    expect(document.querySelector("a")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: t("setup.keys.make") }));
    await waitFor(() => expect(controller.makeKeysFolder).toHaveBeenCalled());
    expect(await screen.findByText(t("setup.keys.made", { path: "/home/kid/.local/share/switch-sd-mgr/keys" }))).toBeTruthy();
    // Nothing found yet: the one obvious button is to look again.
    expect(screen.getByRole("button", { name: t("setup.checkAgain") })).toBeTruthy();
  });

  it("changes the data folder with Browse and applies it at once", async () => {
    const controller = fakeController();
    const props = show(controller, { rerun: true });
    fireEvent.click(await screen.findByRole("button", { name: t("setup.skip") }));
    fireEvent.click(await screen.findByRole("button", { name: t("setup.skip") }));
    expect(await screen.findByText(t("setup.folders.title"))).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: `${t("setup.folders.browse")} ${t("setup.folders.data")}` }));
    await waitFor(() => expect(controller.setFolder).toHaveBeenCalledWith("data", "/home/kid/Chosen"));
    expect(await screen.findByText(t("setup.folders.changed", { path: "/home/kid/Chosen" }))).toBeTruthy();
    expect(props.onChanged).toHaveBeenCalled();
  });

  it("has Back on every step but the first, and Skip on every step but the last", async () => {
    show(fakeController(), { rerun: true });
    await screen.findByText(t("setup.card.title"));
    expect((screen.getByRole("button", { name: t("setup.back") }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: t("setup.skip") }));
    await screen.findByText(t("setup.keys.title"));
    expect((screen.getByRole("button", { name: t("setup.back") }) as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(screen.getByRole("button", { name: t("setup.back") }));
    expect(await screen.findByText(t("setup.card.title"))).toBeTruthy();
    for (let i = 0; i < 4; i++) fireEvent.click(screen.getByRole("button", { name: t("setup.skip") }));
    expect(await screen.findByText(t("setup.ready.title"))).toBeTruthy();
    expect(screen.queryByRole("button", { name: t("setup.skip") })).toBeNull();
  });

  it("lets the starter sources be chosen in the setup and shows what was added", async () => {
    const props = show(fakeController(), { rerun: true });
    for (let i = 0; i < 3; i++) fireEvent.click(await screen.findByRole("button", { name: t("setup.skip") }));
    expect(await screen.findByText(t("setup.sources.title"))).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: new RegExp(t("starter.use.title")) }));
    expect(await screen.findByText(t("starter.done", { count: 48 }))).toBeTruthy();
    expect(props.useStarter).toHaveBeenCalled();
  });

  it("shows a failed starter choice in three parts inside the setup, not only in a log", async () => {
    show(fakeController(), { rerun: true, useStarter: vi.fn(async () => Promise.reject({ code: "io", message: "Cannot write /x: Read-only file system" })) });
    for (let i = 0; i < 3; i++) fireEvent.click(await screen.findByRole("button", { name: t("setup.skip") }));
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(t("starter.use.title")) }));
    const alert = await screen.findByRole("alert");
    expect(within(alert).getByText(t("error.sources_failed.what"))).toBeTruthy();
    expect(within(alert).getByText(t("error.sources_failed.safe"))).toBeTruthy();
    expect(within(alert).getByText(t("error.sources_failed.next"))).toBeTruthy();
  });

  it("ends on a summary with one obvious next step, scan for updates", async () => {
    const status = freshStatus({ cards: [{ ...testCard, selected: true }], keys: keysFound(), sources: { file: "x", exists: true, count: 48, starterCount: 48 }, satisfied: { card: true, keys: true, folders: true, sources: true } });
    const props = show(fakeController(() => status));
    expect(await screen.findByText(t("setup.ready.card", { value: "SWITCHTEST" }))).toBeTruthy();
    expect(screen.getByText(t("setup.ready.sources", { value: t("setup.ready.sources.count", { count: 48 }) }))).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("setup.ready.scan") }));
    expect(props.onScan).toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: t("setup.done") }));
    expect(props.onFinish).toHaveBeenCalled();
  });

  it("shows a failure to look at the computer in three parts and can try again", async () => {
    const controller = fakeController();
    controller.load.mockRejectedValueOnce(new UiErrorException({ kind: "setup_failed", detail: "boom" }));
    show(controller);
    const alert = await screen.findByRole("alert");
    expect(within(alert).getByText(t("error.setup_failed.what"))).toBeTruthy();
    fireEvent.click(within(alert).getByRole("button", { name: t("common.tryAgain") }));
    expect(await screen.findByText(t("setup.card.title"))).toBeTruthy();
  });

  it("looks again by itself while the card step shows, so a card plugged in appears", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      let status = freshStatus();
      show(fakeController(() => status), { pollMs: 1000 });
      expect(await screen.findByText(t("setup.card.none"))).toBeTruthy();
      status = freshStatus({ cards: [testCard] });
      await vi.advanceTimersByTimeAsync(1200);
      expect(await screen.findByText("SWITCHTEST")).toBeTruthy();
    } finally {
      vi.useRealTimers();
    }
  });
});
