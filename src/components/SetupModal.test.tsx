// @vitest-environment jsdom
// ./src/components/SetupModal.test.tsx
/**
 * The live setup, in one window: a checklist (card, keys, folders, sources) where a line that is done stays shut with its check and one sentence, a line that
 * still needs the person opens by itself, every choice is applied at once, keys show as counts only, and the one filled button is always the next thing.
 */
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

const ALL_SET = () =>
  freshStatus({
    cards: [{ ...testCard, selected: true }],
    keys: keysFound(),
    sources: { file: "x", exists: true, count: 48, starterCount: 48 },
    satisfied: { card: true, keys: true, folders: true, sources: true },
  });

const line = (id: "card" | "keys" | "folders" | "sources") => screen.getByText(t(`setup.step.${id}` as const)).closest("li") as HTMLElement;
const toggle = (id: "card" | "keys" | "folders" | "sources", word: string) => screen.getByRole("button", { name: `${word}: ${t(`setup.step.${id}` as const)}` });

describe("SetupModal: one window", () => {
  it("everything already set: four checked lines, all shut, each with one sentence, and no second screen to read", async () => {
    const props = show(fakeController(ALL_SET));
    expect(await screen.findByText(t("setup.subtitle.done"))).toBeTruthy();
    for (const id of ["card", "keys", "folders", "sources"] as const) {
      expect(line(id).getAttribute("data-state")).toBe("done");
      expect(line(id).getAttribute("data-open")).toBe("false");
    }
    expect(within(line("card")).getByText(/SWITCHTEST/)).toBeTruthy();
    expect(within(line("keys")).getByText(new RegExp(t("setup.value.keys.found", { where: t("setup.keys.where.sd_card") })))).toBeTruthy();
    expect(within(line("folders")).getByText(t("setup.value.folders.ok"))).toBeTruthy();
    expect(within(line("sources")).getByText(t("setup.ready.sources.count", { count: 48 }))).toBeTruthy();
    // The one filled button is the next thing: look at the card. Done closes.
    expect(document.querySelectorAll(".setup-footer .btn-primary")).toHaveLength(1);
    fireEvent.click(screen.getByRole("button", { name: t("setup.ready.scan") }));
    expect(props.onScan).toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: t("setup.done") }));
    expect(props.onFinish).toHaveBeenCalled();
  });

  it("only a line that still needs the person is open: here the sources", async () => {
    const status = { ...ALL_SET(), sources: { file: "x", exists: false, count: 0, starterCount: 48 }, satisfied: { card: true, keys: true, folders: true, sources: false } };
    show(fakeController(() => status));
    expect(await screen.findByText(t("starter.use.title"))).toBeTruthy();
    expect(line("sources").getAttribute("data-open")).toBe("true");
    expect(line("sources").getAttribute("data-state")).toBe("todo");
    for (const id of ["card", "keys", "folders"] as const) expect(line(id).getAttribute("data-open")).toBe("false");
    expect(screen.queryByRole("navigation")).toBeNull();
  });

  it("only the first line that needs the person opens by itself; the others say where they stand and offer Set up", async () => {
    const status = { ...ALL_SET(), keys: { ...keysFound(), found: false, locations: [] }, sources: { file: "x", exists: false, count: 0, starterCount: 48 }, satisfied: { card: true, keys: false, folders: true, sources: false } };
    show(fakeController(() => status as never));
    expect(await screen.findByText(t("setup.keys.none"))).toBeTruthy();
    expect(line("keys").getAttribute("data-open")).toBe("true");
    expect(line("sources").getAttribute("data-open")).toBe("false");
    expect(within(line("sources")).getByText(t("setup.value.sources.none"))).toBeTruthy();
    fireEvent.click(toggle("sources", t("setup.set")));
    expect(await screen.findByText(t("starter.use.title"))).toBeTruthy();
  });

  it("Change opens a line that is done, Hide shuts it", async () => {
    show(fakeController(ALL_SET));
    const change = await screen.findByRole("button", { name: `${t("setup.change")}: ${t("setup.step.folders")}` });
    expect(change.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(change);
    expect(await screen.findByText(t("setup.folders.workspace"))).toBeTruthy();
    expect(toggle("folders", t("setup.hide")).getAttribute("aria-expanded")).toBe("true");
    fireEvent.click(toggle("folders", t("setup.hide")));
    expect(screen.queryByText(t("setup.folders.workspace"))).toBeNull();
  });

  it("changes the data folder with Choose and applies it at once", async () => {
    const controller = fakeController(ALL_SET);
    const props = show(controller);
    fireEvent.click(await screen.findByRole("button", { name: `${t("setup.change")}: ${t("setup.step.folders")}` }));
    fireEvent.click(await screen.findByRole("button", { name: `${t("setup.folders.browse")} ${t("setup.folders.data")}` }));
    await waitFor(() => expect(controller.setFolder).toHaveBeenCalledWith("data", "/home/kid/Chosen"));
    expect(await screen.findByText(t("setup.folders.changed", { path: "/home/kid/Chosen" }))).toBeTruthy();
    expect(props.onChanged).toHaveBeenCalled();
  });
});

describe("SetupModal: the card", () => {
  it("the only card is already picked: the one button is Use SWITCHTEST, and after it the same button is Look at my card", async () => {
    let status = freshStatus({ cards: [testCard] });
    const controller = fakeController(() => status);
    controller.setFolder.mockImplementation(async (_key: string, path: string) => {
      status = freshStatus({ cards: status.cards.map((c) => ({ ...c, selected: c.mount === path })), satisfied: { ...status.satisfied, card: true } });
    });
    const props = show(controller);
    const radio = (await screen.findByRole("radio", { name: /SWITCHTEST/ })) as HTMLInputElement;
    expect(radio.checked).toBe(true);
    expect(line("card").getAttribute("data-open")).toBe("true");
    fireEvent.click(screen.getByRole("button", { name: t("setup.card.useNamed", { name: "SWITCHTEST" }) }));
    await waitFor(() => expect(controller.setFolder).toHaveBeenCalledWith("card", "/media/me/SWITCHTEST"));
    // The card line shuts with its check and says which card; the button is now the next thing, in the same window.
    expect(await screen.findByRole("button", { name: t("setup.ready.scan") })).toBeTruthy();
    expect(line("card").getAttribute("data-state")).toBe("done");
    expect(line("card").getAttribute("data-open")).toBe("false");
    expect(screen.getByText(t("setup.card.chosen", { name: "SWITCHTEST" }))).toBeTruthy();
    expect(props.onChanged).toHaveBeenCalled();
    expect(props.onScan).not.toHaveBeenCalled();
  });

  it("with two cards nothing is guessed: Pick a card is off until one is picked, the main card included", async () => {
    let status = freshStatus({ cards: [mainCard, testCard] });
    const controller = fakeController(() => status);
    controller.setFolder.mockImplementation(async (_key: string, path: string) => {
      status = freshStatus({ cards: status.cards.map((c) => ({ ...c, selected: c.mount === path })), satisfied: { ...status.satisfied, card: true } });
    });
    show(controller);
    expect(await screen.findByText(t("setup.card.role.main_card"))).toBeTruthy();
    expect(screen.getByText(t("setup.card.role.test_card"))).toBeTruthy();
    expect((screen.getByRole("button", { name: t("setup.card.pickOne") }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(screen.getByRole("radio", { name: /SWITCH SD/ }));
    fireEvent.click(screen.getByRole("button", { name: t("setup.card.useNamed", { name: "SWITCH SD" }) }));
    await waitFor(() => expect(controller.setFolder).toHaveBeenCalledWith("card", "/media/me/SWITCH SD"));
    expect(await screen.findByText(t("setup.card.chosen.main", { name: "SWITCH SD" }))).toBeTruthy();
  });

  it("a card in use can be changed: Change, pick the other, Use it", async () => {
    const status = freshStatus({ cards: [{ ...testCard, selected: true }, mainCard], satisfied: { card: true, keys: true, folders: true, sources: true }, keys: keysFound(), sources: { file: "x", exists: true, count: 48, starterCount: 48 } });
    const controller = fakeController(() => status);
    show(controller);
    fireEvent.click(await screen.findByRole("button", { name: `${t("setup.change")}: ${t("setup.step.card")}` }));
    expect(((await screen.findByRole("radio", { name: /SWITCHTEST/ })) as HTMLInputElement).checked).toBe(true);
    fireEvent.click(screen.getByRole("radio", { name: /SWITCH SD/ }));
    fireEvent.click(screen.getByRole("button", { name: t("setup.card.useNamed", { name: "SWITCH SD" }) }));
    await waitFor(() => expect(controller.setFolder).toHaveBeenCalledWith("card", "/media/me/SWITCH SD"));
  });

  it("says so when no card is plugged in, and the one button is a folder on this computer", async () => {
    const controller = fakeController();
    show(controller);
    expect(await screen.findByText(t("setup.card.none"))).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("setup.card.folder.use") }));
    await waitFor(() => expect(controller.setFolder).toHaveBeenCalledWith("card", "/home/kid/Chosen"));
  });

  it("with cards, a folder is the quiet alternative under the list", async () => {
    const controller = fakeController(() => freshStatus({ cards: [testCard, mainCard] }));
    show(controller);
    const link = await screen.findByRole("button", { name: t("setup.card.folder.use") });
    expect(link.className).toContain("btn-ghost");
    fireEvent.click(link);
    await waitFor(() => expect(controller.setFolder).toHaveBeenCalledWith("card", "/home/kid/Chosen"));
  });

  it("looks again by itself while the card or the keys are missing, so a card plugged in appears", async () => {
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

describe("SetupModal: the keys", () => {
  it("shows found keys as counts and where, reads them in place and never shows a key", async () => {
    show(fakeController(ALL_SET));
    fireEvent.click(await screen.findByRole("button", { name: `${t("setup.change")}: ${t("setup.step.keys")}` }));
    expect(await screen.findByText(t("setup.keys.found", { where: t("setup.keys.where.sd_card") }))).toBeTruthy();
    expect(screen.getByText(t("setup.keys.inplace"))).toBeTruthy();
    expect(screen.getByText(t("setup.keys.titleKeys", { count: 12 }))).toBeTruthy();
    expect(screen.getAllByText(/20 master keys/).length).toBeGreaterThan(0);
    expect(document.body.textContent).not.toMatch(/[0-9a-f]{32}/i);
  });

  it("explains how to get keys when none are found, without any link, can check again, and can make a private keys folder; they are not required to go on", async () => {
    const controller = fakeController(() => freshStatus({ cards: [{ ...testCard, selected: true }], satisfied: { card: true, keys: false, folders: true, sources: true }, sources: { file: "x", exists: true, count: 48, starterCount: 48 } }));
    show(controller);
    expect(await screen.findByText(t("setup.keys.none"))).toBeTruthy();
    expect(screen.getByText(/Lockpick_RCM/)).toBeTruthy();
    expect(document.querySelector("a")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: t("setup.keys.make") }));
    await waitFor(() => expect(controller.makeKeysFolder).toHaveBeenCalled());
    expect(await screen.findByText(t("setup.keys.made", { path: "/home/kid/.local/share/switch-sd-mgr/keys" }))).toBeTruthy();
    const calls = controller.load.mock.calls.length;
    fireEvent.click(screen.getByRole("button", { name: t("setup.checkAgain") }));
    await waitFor(() => expect(controller.load.mock.calls.length).toBeGreaterThan(calls));
    // The card is set, so the next thing is still there.
    expect((screen.getByRole("button", { name: t("setup.ready.scan") }) as HTMLButtonElement).disabled).toBe(false);
  });
});

describe("SetupModal: the sources", () => {
  const needSources = () => freshStatus({ cards: [{ ...testCard, selected: true }], keys: keysFound(), satisfied: { card: true, keys: true, folders: true, sources: false } });

  it("lets the starter sources be chosen in the window and keeps what was added on the screen", async () => {
    const props = show(fakeController(needSources));
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(t("starter.use.title")) }));
    expect(await screen.findByText(t("starter.done", { count: 48 }))).toBeTruthy();
    expect(props.useStarter).toHaveBeenCalled();
    expect(props.onChanged).toHaveBeenCalled();
  });

  it("shows a failed starter choice in three parts inside the window, not only in a log", async () => {
    show(fakeController(needSources), { useStarter: vi.fn(async () => Promise.reject({ code: "io", message: "Cannot write /x: Read-only file system" })) });
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(t("starter.use.title")) }));
    const alert = await screen.findByRole("alert");
    expect(within(alert).getByText(t("error.sources_failed.what"))).toBeTruthy();
    expect(within(alert).getByText(t("error.sources_failed.safe"))).toBeTruthy();
    expect(within(alert).getByText(t("error.sources_failed.next"))).toBeTruthy();
  });
});

describe("SetupModal: the frame", () => {
  it("has a plain close mark, one calm sentence, and one filled button", async () => {
    show(fakeController(() => freshStatus({ cards: [testCard] })));
    await screen.findByRole("radio", { name: /SWITCHTEST/ });
    expect(screen.getByText(t("setup.subtitle"))).toBeTruthy();
    expect(screen.getByRole("button", { name: t("setup.close") }).className).toContain("icon-only");
    expect(document.querySelectorAll(".setup-footer .btn-primary")).toHaveLength(1);
    // Without a card the way out is a quiet Skip for now, not a second filled button.
    expect(screen.getByRole("button", { name: t("setup.skip") }).className).toContain("btn-ghost");
  });

  it("shows a failure to look at the computer in three parts and can try again", async () => {
    const controller = fakeController();
    controller.load.mockRejectedValueOnce(new UiErrorException({ kind: "setup_failed", detail: "boom" }));
    show(controller);
    const alert = await screen.findByRole("alert");
    expect(within(alert).getByText(t("error.setup_failed.what"))).toBeTruthy();
    fireEvent.click(within(alert).getByRole("button", { name: t("common.tryAgain") }));
    expect(await screen.findByText(t("setup.step.card"))).toBeTruthy();
  });
});
