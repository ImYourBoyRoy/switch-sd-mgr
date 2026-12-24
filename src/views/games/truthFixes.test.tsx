// @vitest-environment jsdom
// ./src/views/games/truthFixes.test.tsx
/**
 * Make room and Card health tell one story with the same numbers (the owner's real card said 218, 21 and 218/21 for the same empty folders), and
 * the action bar of the ticked games never moves when a box is ticked.
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import { mapHealth, mapSpaceReport } from "../../api/realMap";
import type { RustHealth } from "../../api/realMap";
import { ToastProvider } from "../../components/kit";
import { GamesProvider } from "./GamesContext";
import { MakeRoomView, leftoverSub } from "./MakeRoomView";
import { CardHealthView } from "./CardHealthView";
import { fixLabel, tidyLabel } from "./actionLabels";

function Providers({ api, children }: { api: GamesApi; children: ReactNode }) {
  return (
    <GamesApiProvider api={api}>
      <ToastProvider>
        <GamesProvider>{children}</GamesProvider>
      </ToastProvider>
    </GamesApiProvider>
  );
}

const mock = () => createMockApi({ delayMs: 0 });

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

/** The health report of the owner's card as the engine sends it: 218 empty folders on the console storage (the sample is capped at 20 and a line), 12 on the memory card. */
function ownersReport(): RustHealth {
  const sample = (n: number) => [...Array.from({ length: 20 }, (_, i) => `${String(i).padStart(8, "0")}`), `... and ${n - 20} more`];
  return {
    overall: "needs_attention",
    headline: "",
    tidy: { empty_folders_found: 230, empty_folders_removable: 218, archive_markers: 0 },
    safe_fixes: { archive_bits: [], empty_hash_folders: Array.from({ length: 218 }, (_, i) => String(i)) },
    findings: [
      { code: "empty_folders", severity: "info", title: "Empty folders on the console storage", what_happened: "218 empty folder(s) are left over from removed games.", still_safe: "They are harmless.", what_to_do: "You can tidy them up.", details: sample(218), safe_fix: true, count: 218, fix_count: 218 },
      { code: "empty_folders", severity: "info", title: "Empty folders on the memory card", what_happened: "12 empty folder(s) are left over from removed games.", still_safe: "They are harmless.", what_to_do: "Nothing to do.", details: sample(12).slice(0, 13), safe_fix: false, count: 12, fix_count: 0 },
    ],
  };
}

describe("one set of empty-folder numbers", () => {
  it("shows the engine's real count everywhere, never the length of the capped sample (218, not 21)", () => {
    const report = ownersReport();
    const health = mapHealth(report);
    const console = health.findings[0];
    expect(console.details).toHaveLength(21);
    expect(console.count).toBe(218);
    expect(console.fixCount).toBe(218);
    expect(fixLabel(console)).toBe("Remove 218 empty folders");
    const space = mapSpaceReport(report, new Map(), { total: 1, free: 1 });
    const row = space.leftovers.find((l) => l.kind === "empty_folders");
    expect(row).toMatchObject({ count: 230, removable: 218, fixId: "safe-fixes" });
    const tidy = space.advice.find((a) => a.kind === "folders");
    expect(tidy).toMatchObject({ folders: 218, markers: 0 });
    expect(tidyLabel(tidy!)).toBe("Remove 218 empty folders");
    // One short sentence when only some are removed.
    expect(leftoverSub(row!)).toBe("218 of the 230 can be removed here. The other 12 are on the memory card and stay.");
    // Folder markers are a different thing and are counted apart, never added to the folders.
    expect(tidyLabel({ kind: "folders", savesBytes: 0, folders: 218, markers: 3 })).toBe("Remove 218 empty folders and fix 3 folder markers");
    expect(tidyLabel({ kind: "folders", savesBytes: 0, folders: 0, markers: 1 })).toBe("Fix 1 folder marker");
    expect(leftoverSub({ id: "x", kind: "empty_folders", sizeBytes: 0, count: 5, removable: 5 })).toBe(t("room.left.sub"));
  });

  it("falls back to the engine's older shape (no counts) without inventing a number", () => {
    const old: RustHealth = { overall: "good", headline: "", findings: [{ code: "empty_folders", severity: "info", title: "", what_happened: "", still_safe: "", what_to_do: "", details: ["a", "b"], safe_fix: true }], safe_fixes: { archive_bits: [], empty_hash_folders: ["a", "b"] } };
    expect(mapHealth(old).findings[0].count).toBe(2);
    expect(mapSpaceReport(old, new Map(), { total: 1, free: 1 }).leftovers[0]).toMatchObject({ count: 2, removable: 2 });
  });
});

describe("Make room", () => {
  it("lists the empty folders as a row of the same list, with the one sentence that says where the others are removed, and ticking it adds it to the summary", async () => {
    render(
      <Providers api={mock()}>
        <MakeRoomView />
      </Providers>,
    );
    const box = (await screen.findByRole("checkbox", { name: t("room.choose.pick", { name: t("room.left.empty_folders") }) })) as HTMLInputElement;
    const row = box.closest("li") as HTMLElement;
    // 6 found, 4 removed here: the row says so in one sentence and counts the 4. The other 2 are on the memory card, and Card health has their own clean-up: the row never says they "stay".
    expect(within(row).getByText(t("room.left.partial.card", { removable: 4, found: 6, count: 2 }))).toBeTruthy();
    expect(within(row).queryByText(/stay/)).toBeNull();
    const sum = () => (document.querySelector(".room-rail-sum") as HTMLElement).textContent;
    expect(sum()).toContain(t("room.rail.none"));
    fireEvent.click(box);
    expect(sum()).toContain(t("room.rail.folders", { count: 4 }));
    expect(sum()).toContain(t("room.rail.frees.zero"));
    fireEvent.click(screen.getByRole("button", { name: t("room.rail.action") }));
    const flow = await screen.findByRole("dialog", { name: t("fix.title") });
    await within(flow).findByText(t("plan.summary.fix"));
    // The plan lists the same two numbers.
    expect(within(flow).getByText(t("fix.what.count", { count: 4 }))).toBeTruthy();
    expect(within(flow).getByText(t("fix.what.count", { count: 2 }))).toBeTruthy();
  });

  it("keeps the summary in one place: the same parts, the button always last, the total changing in place, whatever is ticked", async () => {
    render(
      <Providers api={mock()}>
        <MakeRoomView />
      </Providers>,
    );
    const first = (await screen.findAllByRole("checkbox"))[0] as HTMLInputElement;
    const rail = () => document.querySelector(".room-rail") as HTMLElement;
    const shape = () => [...rail().children].map((c) => c.tagName + (c.matches("button") ? ":" + c.textContent : ""));
    const before = shape();
    // The one line that says "you see exactly what goes before anything is removed" sits above the button, which stays last.
    expect(before).toEqual(["H2", "DIV", "P", `BUTTON:${t("room.rail.action")}`]);
    expect(rail().textContent).toContain(t("room.rail.safe"));
    expect(rail().textContent).toContain(t("room.rail.none"));
    expect((within(rail()).getByRole("button") as HTMLButtonElement).disabled).toBe(true);
    fireEvent.click(first);
    expect(first.checked).toBe(true);
    // Ticked: the same parts in the same order, the button enabled, the total says what is ticked and what it frees.
    expect(shape()).toEqual(before);
    expect(rail().textContent).toMatch(/Frees [\d.]+ GB/);
    expect(rail().textContent).toContain(t("room.rail.games", { count: 1 }));
    expect((within(rail()).getByRole("button") as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(first);
    expect(shape()).toEqual(before);
    expect(rail().textContent).toContain(t("room.rail.none"));
  });

  it("adds a ticked game and the ticked folders into one total and one button, and reviews the games first", async () => {
    render(
      <Providers api={mock()}>
        <MakeRoomView />
      </Providers>,
    );
    const boxes = (await screen.findAllByRole("checkbox")) as HTMLInputElement[];
    const folders = screen.getByRole("checkbox", { name: t("room.choose.pick", { name: t("room.left.empty_folders") }) }) as HTMLInputElement;
    fireEvent.click(boxes[0]);
    fireEvent.click(folders);
    const rail = document.querySelector(".room-rail") as HTMLElement;
    expect(rail.textContent).toContain(`${t("room.rail.games", { count: 1 })}${t("room.rail.and")}${t("room.rail.folders", { count: 4 })}`);
    fireEvent.click(within(rail).getByRole("button", { name: t("room.rail.action") }));
    expect(await screen.findByRole("dialog", { name: t("remove.flow.one") })).toBeTruthy();
  });
});

describe("Card health", () => {
  it("names the same numbers on its button, and gives the memory card's empty folders their own button instead of saying they stay", async () => {
    render(
      <Providers api={mock()}>
        <CardHealthView />
      </Providers>,
    );
    await screen.findByText(t("health.attention.title"));
    const console = screen.getByText("Empty folders on the console storage").closest("li") as HTMLElement;
    expect(within(console).getByText("4 empty folders are left over from removed games.")).toBeTruthy();
    expect(within(console).getByRole("button", { name: t("fix.label.folders", { count: 4 }) })).toBeTruthy();
    // Every one of the 6 has a button (4 here, 2 on the memory card), so no sentence about folders that "stay" or are "left alone" appears.
    expect(screen.queryByText(/stay/)).toBeNull();
    expect(screen.queryByText(/The clean-ups leave/)).toBeNull();
    const card = screen.getByText("Empty folders on the memory card").closest("li") as HTMLElement;
    expect(within(card).getByRole("button", { name: t("fix.label.folders", { count: 2 }) })).toBeTruthy();
    expect(within(card).getByText("2 empty folders are left over from removed games.")).toBeTruthy();
  });
});
