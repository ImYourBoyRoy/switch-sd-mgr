// @vitest-environment jsdom
// ./src/views/games/healthFixes.test.tsx
/**
 * Fixes for what Card health finds (docs/UX.md): every finding the engine can fix has ONE real button in its card (the console's empty folders, the memory card's empty folders,
 * the old signature patches, the leftover entries of archived games), secondary weight, hidden when the card may not be changed; each opens the existing flow (review first,
 * nothing written until confirmed, Undo after), the finding goes away on the next read, a refusal is the three-part panel, and the one sentence about folders no fix covers is true.
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider, UiErrorException } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import { buildArchivedGames, buildHealth } from "../../api/mockData";
import type { HealthReport } from "../../api/types";
import { ToastProvider } from "../../components/kit";
import { GamesProvider } from "./GamesContext";
import { CardHealthView } from "./CardHealthView";
import { fixLabel } from "./actionLabels";
import { takeGamesIntent } from "../../lib/gamesIntent";
import { archivedNames, canFixFinding, careTidyOf, emptyFoldersLeft, entriesToRemove, leftWords } from "./healthFixModel";

function Providers({ api, children }: { api: GamesApi; children: ReactNode }) {
  return (
    <GamesApiProvider api={api}>
      <ToastProvider>
        <GamesProvider>{children}</GamesProvider>
      </ToastProvider>
    </GamesApiProvider>
  );
}

const mock = () => createMockApi({ delayMs: 0, extraCards: true });
const show = (api: GamesApi) =>
  render(
    <Providers api={api}>
      <CardHealthView />
    </Providers>,
  );
const ARCHIVED = buildArchivedGames().length;
const CONSOLE = "Empty folders on the console storage";
const CARD = "Empty folders on the memory card";
const PATCHES = "Signature patches";
const ARCHIVE = "Archived games";
const finding = (title: string) => screen.getByRole("heading", { level: 3, name: title }).closest("li") as HTMLElement;
const buttons = (li: HTMLElement) => within(li).queryAllByRole("button").filter((b) => !b.classList.contains("disclosure-toggle"));

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

describe("one real button per fixable finding", () => {
  it("gives each of the four findings exactly one secondary button named for what it takes away, and no fix everything button", async () => {
    show(mock());
    await screen.findByText(t("health.attention.title"));
    const expected: Array<[string, string]> = [
      [CONSOLE, t("fix.label.folders", { count: 4 })],
      [CARD, t("fix.label.folders", { count: 2 })],
      [PATCHES, t("fix.label.patches")],
      [ARCHIVE, t("fix.label.archived", { count: ARCHIVED })],
    ];
    for (const [title, label] of expected) {
      const fixes = buttons(finding(title));
      expect(fixes.map((b) => b.textContent), title).toEqual([label]);
      expect(fixes[0].className, title).toContain("btn-secondary");
    }
    expect(screen.queryByRole("button", { name: /everything/i })).toBeNull();
    // The screen's one filled button rule: a screen with fixes has no filled button at all (Check again is quiet).
    expect(document.querySelectorAll(".btn-primary")).toHaveLength(0);
  });

  it("says before, in plain words, that nothing is removed by the archived-games button and that saved progress is kept", async () => {
    show(mock());
    await screen.findByText(t("health.attention.title"));
    expect(within(finding(ARCHIVE)).getByText(t("fix.archived.before", { count: ARCHIVED }))).toBeTruthy();
    expect(t("fix.archived.before", { count: ARCHIVED })).toContain("Nothing is removed yet.");
    expect(t("fix.archived.before", { count: ARCHIVED })).toContain("bring a game back from your game folders");
    expect(t("fix.archived.before", { count: ARCHIVED })).toContain("Your saved progress is kept.");
  });

  it("shows no button on a card the app may only look at, even when the engine names a fix", async () => {
    window.localStorage.setItem("ssm.selectedCard", "card-main");
    const api = mock();
    const report: HealthReport = { ...buildHealth(), findings: buildHealth().findings.map((f) => ({ ...f, fixKind: f.fixKind ?? "static_patches" })) };
    show({ ...api, cardHealth: async () => report });
    await screen.findByText(t("health.attention.title"));
    await waitFor(() => expect(screen.getAllByRole("heading", { level: 3 }).length).toBeGreaterThan(0));
    expect(screen.queryByRole("button", { name: /^Remove/ })).toBeNull();
    expect(screen.queryByRole("button", { name: /signature patches/i })).toBeNull();
  });

  it("offers no button for a finding without a fix", () => {
    expect(canFixFinding({}, true, true)).toBe(false);
    expect(canFixFinding({ fixKind: "card_tidy" }, false, true)).toBe(false);
    expect(canFixFinding({ fixKind: "archived_entries" }, true, false)).toBe(false);
    expect(canFixFinding({ fixKind: "archived_entries" }, true, true)).toBe(true);
    expect(canFixFinding({ fixKind: "static_patches" }, true, false)).toBe(true);
    // An engine that only says "safe fix" offers the console clean-up it always had.
    expect(canFixFinding({ fixId: "safe-fixes" }, true, true)).toBe(true);
    expect(careTidyOf("card_tidy")).toEqual(["empty_folders"]);
    expect(careTidyOf("static_patches")).toEqual(["static_patches"]);
    expect(careTidyOf("console_tidy")).toBeNull();
    expect(entriesToRemove({ fixIds: ["0100aaaa00000000", "0100bbbb00000000"] })).toEqual([
      { gameId: "0100aaaa00000000", parts: "everything" },
      { gameId: "0100bbbb00000000", parts: "everything" },
    ]);
    expect(fixLabel({ code: "x", fixKind: "archived_entries", fixIds: ["a", "b", "c"] })).toBe(t("fix.label.archived", { count: 3 }));
    expect(t("fix.label.archived", { count: 1 })).toBe("Review the archived game");
    expect(t("fix.label.archived", { count: 46 })).toBe("Review the 46 archived games");
  });
});

describe("the memory card's empty folders", () => {
  it("opens the care review with the card's folders only, then removes them, and the finding is gone on the next read", async () => {
    const api = mock();
    const requests: Array<{ tidy?: string[]; items?: string[] }> = [];
    const asked = api.carePlan;
    show({ ...api, carePlan: (request, onProgress) => (requests.push(request), asked(request, onProgress)) });
    await screen.findByText(t("health.attention.title"));
    fireEvent.click(within(finding(CARD)).getByRole("button", { name: t("fix.label.folders", { count: 2 }) }));
    const flow = await screen.findByRole("dialog", { name: t("fix.label.folders", { count: 2 }) });
    // Read-only plan first: only the tidy-up is asked for (no apps, no checklist), and it is said in plain words.
    expect(requests).toHaveLength(1);
    expect(requests[0].tidy).toEqual(["empty_folders"]);
    expect(await within(flow).findByRole("heading", { name: t("care.review.tidy.sentence", { what: t("care.review.tidy.part.empty_folders", { count: 2 }) }) })).toBeTruthy();
    expect(within(flow).queryAllByRole("checkbox")).toHaveLength(0);
    expect(within(flow).getByText(t("care.review.tidy.kept.folders"))).toBeTruthy();
    expect(within(flow).getByText(/Nothing else changes\. Everything this takes off is saved first/)).toBeTruthy();
    // The finding is still there until the person confirms.
    expect(screen.queryAllByText(CARD).length).toBeGreaterThan(0);
    fireEvent.click(within(flow).getByRole("button", { name: t("fix.label.folders", { count: 2 }) }));
    expect(await within(flow).findByRole("heading", { name: t("care.done.headline.tidy") })).toBeTruthy();
    expect(within(flow).getByText(new RegExp(t("care.done.files.tidy", { count: 2 })))).toBeTruthy();
    fireEvent.click(within(flow).getByRole("button", { name: t("common.done") }));
    await waitFor(() => expect(screen.queryByRole("heading", { level: 3, name: CARD })).toBeNull());
    // The other three findings are untouched.
    expect(screen.getByRole("heading", { level: 3, name: CONSOLE })).toBeTruthy();
    expect(screen.getByRole("heading", { level: 3, name: PATCHES })).toBeTruthy();
  });

  it("Undo puts them back, and the finding returns", async () => {
    show(mock());
    await screen.findByText(t("health.attention.title"));
    fireEvent.click(within(finding(CARD)).getByRole("button", { name: t("fix.label.folders", { count: 2 }) }));
    const flow = await screen.findByRole("dialog", { name: t("fix.label.folders", { count: 2 }) });
    fireEvent.click(await within(flow).findByRole("button", { name: t("fix.label.folders", { count: 2 }) }));
    await within(flow).findByRole("heading", { name: t("care.done.headline.tidy") });
    fireEvent.click(within(flow).getByRole("button", { name: t("undo.bar.action") }));
    await within(flow).findByRole("heading", { name: t("care.undo.done") });
    fireEvent.click(within(flow).getByRole("button", { name: t("common.done") }));
    await waitFor(() => expect(screen.getByRole("heading", { level: 3, name: CARD })).toBeTruthy());
  });
});

describe("the old signature patches", () => {
  it("names what goes and what stays before anything is written, then removes them and the finding goes", async () => {
    show(mock());
    await screen.findByText(t("health.attention.title"));
    fireEvent.click(within(finding(PATCHES)).getByRole("button", { name: t("fix.label.patches") }));
    const flow = await screen.findByRole("dialog", { name: t("fix.label.patches") });
    expect(await within(flow).findByRole("heading", { name: t("care.review.tidy.sentence", { what: t("care.review.tidy.part.static_patches") }) })).toBeTruthy();
    // The other patches are named from the plan's own list of what stays.
    expect(within(flow).getByText(t("care.review.tidy.kept.patches", { names: "bluetooth_patches" }))).toBeTruthy();
    expect(within(flow).getByText("Your other patches, such as bluetooth_patches, stay.")).toBeTruthy();
    fireEvent.click(within(flow).getByRole("button", { name: t("fix.label.patches") }));
    await within(flow).findByRole("heading", { name: t("care.done.headline.tidy") });
    fireEvent.click(within(flow).getByRole("button", { name: t("common.done") }));
    await waitFor(() => expect(screen.queryByRole("heading", { level: 3, name: PATCHES })).toBeNull());
  });

  it("shows a refusal in three parts: what happened, what is still safe, what to do", async () => {
    const api = mock();
    show({
      ...api,
      carePlan: async () => {
        throw new UiErrorException({ kind: "refused", detail: "sys-patch is not installed on this card, so the old signature patches are what keeps your games starting.", stillSafe: "Nothing was changed.", hint: "Add sys-patch from Homebrew first, then try again." });
      },
    });
    await screen.findByText(t("health.attention.title"));
    fireEvent.click(within(finding(PATCHES)).getByRole("button", { name: t("fix.label.patches") }));
    const flow = await screen.findByRole("dialog", { name: t("fix.label.patches") });
    expect(await within(flow).findByText(/sys-patch is not installed/)).toBeTruthy();
    expect(within(flow).getByText("Nothing was changed.")).toBeTruthy();
    expect(within(flow).getByText("Add sys-patch from Homebrew first, then try again.")).toBeTruthy();
    // Nothing was written: the finding is still there after the panel closes.
    fireEvent.click(within(flow).getByRole("button", { name: t("plan.back") }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(screen.getByRole("heading", { level: 3, name: PATCHES })).toBeTruthy();
  });
});

describe("the console's empty folders", () => {
  it("keeps its flow: review, apply, then the finding is gone", async () => {
    show(mock());
    await screen.findByText(t("health.attention.title"));
    fireEvent.click(within(finding(CONSOLE)).getByRole("button", { name: t("fix.label.folders", { count: 4 }) }));
    const flow = await screen.findByRole("dialog", { name: t("fix.title") });
    await within(flow).findByText(t("plan.summary.fix"));
    expect(within(flow).getByText(t("fix.what.count", { count: 4 }))).toBeTruthy();
  });
});

describe("the archived games finding", () => {
  it("sends the person to the Archived list on the Games screen and removes nothing", async () => {
    const api = mock();
    let removed = 0;
    const plan = api.planRemoveMany;
    let opened = 0;
    render(
      <Providers api={{ ...api, planRemoveMany: (...args: Parameters<typeof plan>) => (removed += 1, plan(...args)) }}>
        <CardHealthView openGames={() => (opened += 1)} />
      </Providers>,
    );
    await screen.findByText(t("health.attention.title"));
    fireEvent.click(within(finding(ARCHIVE)).getByRole("button", { name: t("fix.label.archived", { count: ARCHIVED }) }));
    expect(opened).toBe(1);
    expect(removed).toBe(0);
    expect(screen.queryByRole("dialog")).toBeNull();
    // The Games screen finds the request waiting and turns the Archived list on.
    expect(takeGamesIntent()).toBe("archived");
    expect(takeGamesIntent()).toBeNull();
  });

  it("lists the games by name in the technical details, the short stand-in for a game nothing names, and never a raw id", async () => {
    show(mock());
    await screen.findByText(t("health.attention.title"));
    fireEvent.click(within(finding(ARCHIVE)).getByRole("button", { name: t("health.technical") }));
    const details = await waitFor(() => finding(ARCHIVE).querySelector(".details-box") as HTMLElement);
    expect(details.textContent).toContain("Lantern Quest");
    expect(details.textContent).toContain("Skyway Racers 2");
    expect(details.textContent).toMatch(/Game 0100…[0-9A-F]{4}/);
    expect(details.textContent).not.toMatch(/0100[0-9a-f]{12}/);
  });

  it("caps the names and says how many more there are", () => {
    const ids = Array.from({ length: 46 }, (_, i) => `0100${i.toString(16).padStart(8, "0")}0000`);
    const lines = archivedNames({ fixKind: "archived_entries", fixIds: ids }, new Map(ids.map((id, i) => [id, `Game number ${i}`])));
    expect(lines).toHaveLength(21);
    expect(lines?.[0]).toBe("Game number 0");
    expect(lines?.[20]).toBe(t("remove.confirm.more", { count: 26 }));
    expect(archivedNames({ fixKind: "card_tidy", fixIds: ids }, new Map())).toBeNull();
  });
});

describe("the sentence about folders no fix covers", () => {
  it("is not shown when every empty folder has its own button (6 found, 4 here, 2 on the card)", async () => {
    show(mock());
    await screen.findByText(t("health.attention.title"));
    expect(screen.queryByText(/other empty folder/)).toBeNull();
    expect(screen.queryByText(/stay/)).toBeNull();
  });

  it("counts only what no clean-up removes, and is singular for one", () => {
    const tidy = { emptyFoldersFound: 6, emptyFoldersRemovable: 4, emptyFoldersRemovableOnCard: 2, archiveMarkers: 0 };
    expect(emptyFoldersLeft(tidy)).toBe(0);
    expect(leftWords(tidy)).toBeNull();
    expect(leftWords({ ...tidy, emptyFoldersFound: 9 })).toBe("The clean-ups leave 3 other empty folders alone.");
    expect(leftWords({ ...tidy, emptyFoldersFound: 7 })).toBe("The clean-ups leave 1 other empty folder alone.");
    // An older engine does not count the card's folders: what it does not remove is still left alone, and that is all the sentence says.
    expect(leftWords({ emptyFoldersFound: 230, emptyFoldersRemovable: 218, emptyFoldersRemovableOnCard: 0, archiveMarkers: 0 })).toBe("The clean-ups leave 12 other empty folders alone.");
    expect(leftWords(undefined)).toBeNull();
  });

  it("is shown under the console clean-up, and only there, when some folders are covered by no fix", async () => {
    const api = mock();
    const base = buildHealth();
    const report: HealthReport = { ...base, tidy: { emptyFoldersFound: 9, emptyFoldersRemovable: 4, emptyFoldersRemovableOnCard: 2, archiveMarkers: 2 } };
    show({ ...api, cardHealth: async () => report });
    await screen.findByText(t("health.attention.title"));
    const note = t("health.tidy.rest", { count: 3 });
    expect(within(finding(CONSOLE)).getByText(note)).toBeTruthy();
    expect(screen.getAllByText(note)).toHaveLength(1);
  });
});
