// @vitest-environment jsdom
// ./src/views/homebrew/truthFixes.test.tsx
/**
 * Hekate and the apps "worth a look", told truthfully. The owner's real card (2026-12-02) had Hekate's own copies at 6.5.5 but its menu (Nyx 1.7.0) and
 * an old copy from the 6.3.1 release, and the Homebrew list called it up to date while My SD said an update was ready. Both screens read one status from
 * the engine, so they agree; the files that are old are named in plain words. An app whose two versions cannot be ordered has its own button:
 * "Update to {version}", or "Reinstall the current version" when its own version cannot be read. "Update everything" never ticks those.
 */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import type { MockOptions } from "../../api/mockApi";
import type { CarePlanRequest, HekateSet } from "../../api/careTypes";
import { mockCareStatus } from "../../api/mockCare";
import { buildCards } from "../../api/mockData";
import { ToastProvider } from "../../components/kit";
import { GamesProvider } from "../games/GamesContext";
import { MySdView } from "../care/MySdView";
import { behindCount, cameWithAtmosphere, hekateFilesOnly, hekateOldWords, startUpLine, startUpVerdict } from "../care/careModel";
import { HomebrewView } from "./HomebrewView";
import { behindItems, sectionsOf } from "./homebrewModel";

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
const homebrew = (api: GamesApi) =>
  render(
    <Providers api={api}>
      <HomebrewView openSystem={() => undefined} />
    </Providers>,
  );
const mySd = (api: GamesApi) =>
  render(
    <Providers api={api}>
      <MySdView openGames={() => undefined} openLibrary={() => undefined} openHealth={() => undefined} openHomebrew={() => undefined} openSystem={() => undefined} />
    </Providers>,
  );
const choose = (cardId: string) => window.localStorage.setItem("ssm.selectedCard", cardId);
const section = async (name: string) => within(await screen.findByRole("region", { name }));
const tile = (name: string) => screen.getByRole("heading", { level: 3, name }).closest("article") as HTMLElement;
const testCard = () => buildCards().find((c) => c.id === "card-test")!;
const statusOf = (scenario: "updates" | "current" | "mixed") => mockCareStatus(testCard(), scenario, false, "2026-12-02T10:00:00Z");

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

const OWNERS_WORDS = "the menu (Nyx) is 1.7.0, and 1.9.5 is the newest; an old copy (hekate_ctcaer_6.3.1.bin) is left in the main folder";

describe("Hekate is one status, built from every file", () => {
  it("words the old files from the engine's own list and knows when only the files (not the version) are old", () => {
    const status = statusOf("mixed");
    const hekate = status.start_up.hekate;
    expect(hekate.status).toBe("behind");
    expect(hekate.installed).toBe("6.3.1");
    expect(hekateOldWords(hekate.set)).toBe(OWNERS_WORDS);
    expect(hekateFilesOnly(hekate)).toBe(false);
    // Every payload copy is new, only the menu is old: the version is the newest, the row is still behind, and the words say what.
    const menuOnly: HekateSet = { ...hekate.set!, oldest: "6.5.5", old: [hekate.set!.old[0]] };
    const item = { ...hekate, installed: "6.5.5", set: menuOnly };
    expect(hekateFilesOnly(item)).toBe(true);
    expect(hekateOldWords(menuOnly)).toBe("the menu (Nyx) is 1.7.0, and 1.9.5 is the newest");
    expect(hekateOldWords({ ...menuOnly, old: [{ path: "bootloader/sys/res.pak", part: "support_file", found: null, newest: null, how: "files" }, { path: "bootloader/sys/thk.bin", part: "support_file", found: null, newest: null, how: "missing" }] })).toBe("2 support files are from an older release");
    expect(hekateOldWords({ ...menuOnly, old: [] })).toBe("");
    expect(hekateOldWords(undefined)).toBe("");
    const wording = (i: typeof hekate) => ({ ...status, start_up: { ...status.start_up, hekate: i } });
    expect(startUpLine(wording(item))).toBe(`Atmosphere 1.12.1 to 1.12.2, ${t("care.area.startup.partOld", { name: "Hekate", version: "6.5.5" })}`);
  });

  it("makes the Homebrew list and the My SD tile agree: Hekate is ready to update in the list, the tile says an update is ready for both, and the counts match", async () => {
    // The model: the same status gives the same answer to both screens.
    const status = statusOf("mixed");
    expect(startUpVerdict(status).tone).toBe("warn");
    expect(sectionsOf(status, "", "all").updates.map((r) => (r.kind === "startup" ? r.id : r.app.id))).toEqual(["atmosphere", "hekate", "sys_patch", "ultrahand_overlay"]);
    expect(sectionsOf(status, "", "all").installed.some((r) => r.kind === "startup" && r.id === "hekate")).toBe(false);
    expect(behindItems(status)).toEqual(["atmosphere", "hekate", "sys_patch", "ultrahand_overlay"]);
    expect(behindCount(status)).toBe(4);
    // The screens: Homebrew lists Hekate under "Ready to update" and names the old files; My SD says four things and offers to update both start-up files.
    choose("card-test");
    homebrew(mock({ careScenario: "mixed" }));
    const updates = await section(t("homebrew.section.updates", { count: 4 }));
    const row = updates.getByText("Hekate").closest("li") as HTMLElement;
    expect(within(row).getByText(t("care.row.hekate.old", { files: OWNERS_WORDS }))).toBeTruthy();
    expect(within(row).getByText(t("care.state.behind"))).toBeTruthy();
    cleanup();
    mySd(mock({ careScenario: "mixed" }));
    expect(await screen.findByRole("heading", { name: t("care.hero.behind", { count: 4 }) })).toBeTruthy();
    const startUp = tile(t("care.group.startup"));
    expect(within(startUp).getByText(/Atmosphere 1\.12\.1 to 1\.12\.2, Hekate 6\.3\.1 to 6\.5\.5/)).toBeTruthy();
    expect(within(startUp).getByRole("button", { name: t("care.tile.updateBoth") })).toBeTruthy();
  });

  it("is up to date in both places only when every copy agrees", async () => {
    const status = statusOf("current");
    expect(status.start_up.hekate.status).toBe("current");
    expect(status.start_up.hekate.set?.old).toEqual([]);
    expect(behindCount(status)).toBe(0);
    choose("card-test");
    homebrew(mock({ careScenario: "current" }));
    const installed = await section(t("homebrew.section.installed", { count: 11 }));
    expect(installed.getByText("Hekate")).toBeTruthy();
  });

  it("plans Hekate from its own row, with the whole set in one plan", async () => {
    choose("card-test");
    const api = mock({ careScenario: "mixed" });
    const asked: CarePlanRequest[] = [];
    const original = api.carePlan.bind(api);
    api.carePlan = (request, onProgress) => {
      asked.push(request);
      return original(request, onProgress);
    };
    homebrew(api);
    fireEvent.click(await screen.findByRole("button", { name: `${t("care.action.update")} Hekate` }));
    await screen.findByRole("dialog", { name: t("care.change.update", { name: "Hekate" }) });
    expect(asked).toEqual([{ card: "card:SWITCHTEST", refresh: true, items: ["hekate"] }]);
  });
});

describe("an app whose versions cannot be put in order is the person's choice", () => {
  it("offers 'Update to {version}' where both versions are known and 'Reinstall' where the card's cannot be read, never as a filled button", async () => {
    choose("card-test");
    homebrew(mock());
    const look = await section(t("homebrew.section.unclear", { count: 2 }));
    expect(look.getByText(t("homebrew.unclear.note"))).toBeTruthy();
    const jksv = look.getByText("JKSV").closest("li") as HTMLElement;
    const update = within(jksv).getByRole("button", { name: t("care.action.updateTo.aria", { name: "JKSV", version: "20240501" }) });
    expect(update.textContent).toBe(t("care.action.updateTo", { version: "20240501" }));
    expect(update.className).not.toMatch(/btn-primary/);
    const clk = look.getByText("sys-clk").closest("li") as HTMLElement;
    const reinstall = within(clk).getByRole("button", { name: t("care.action.reinstall.aria", { name: "sys-clk" }) });
    expect(reinstall.textContent).toBe(t("care.action.reinstall"));
    // The one filled button is still "Update everything", and it does not name these two.
    expect([...document.querySelectorAll(".btn-primary")].map((b) => b.textContent?.trim())).toEqual([t("homebrew.action.updateAll", { count: 3 })]);
  });

  it("pressed on its row it plans exactly that app, ticked, as the person's own choice; update everything leaves it unticked", async () => {
    choose("card-test");
    const api = mock();
    const asked: CarePlanRequest[] = [];
    const plans: Array<{ id: string; selected: boolean; unordered: boolean }[]> = [];
    const original = api.carePlan.bind(api);
    api.carePlan = async (request, onProgress) => {
      asked.push(request);
      const made = await original(request, onProgress);
      plans.push(made.choices.map((c) => ({ id: c.id, selected: c.selected, unordered: c.unordered })));
      return made;
    };
    homebrew(api);
    const look = await section(t("homebrew.section.unclear", { count: 2 }));
    fireEvent.click(within(look.getByText("JKSV").closest("li") as HTMLElement).getByRole("button", { name: t("care.action.updateTo.aria", { name: "JKSV", version: "20240501" }) }));
    const dialog = await screen.findByRole("dialog", { name: t("care.change.updateTo", { name: "JKSV", version: "20240501" }) });
    // One thing was named, so the review has no checklist: the one step is that app, and it can be confirmed (the engine ticked it).
    await within(dialog).findByRole("button", { name: t("care.change.updateTo", { name: "JKSV", version: "20240501" }) });
    expect(asked).toEqual([{ card: "card:SWITCHTEST", refresh: true, items: ["jksv"] }]);
    const jksv = plans[0].find((c) => c.id === "jksv");
    expect(jksv).toEqual({ id: "jksv", selected: true, unordered: true });
    cleanup();
    // Update everything: the same two are listed, unticked, and flagged.
    const bulk = mock();
    const bulkPlans: typeof plans = [];
    const make = bulk.carePlan.bind(bulk);
    bulk.carePlan = async (request, onProgress) => {
      const made = await make(request, onProgress);
      bulkPlans.push(made.choices.map((c) => ({ id: c.id, selected: c.selected, unordered: c.unordered })));
      return made;
    };
    mySd(bulk);
    fireEvent.click(await screen.findByRole("button", { name: t("care.hero.action", { count: 3 }) }));
    await screen.findByRole("dialog", { name: t("care.action.makeCurrent") });
    const unordered = bulkPlans[0].filter((c) => c.unordered);
    expect(unordered.map((c) => c.id)).toEqual(["jksv", "sys_clk"]);
    expect(unordered.every((c) => !c.selected)).toBe(true);
    expect(bulkPlans[0].filter((c) => !c.unordered).every((c) => c.selected)).toBe(true);
  });

  it("has no such button on the main card (look only)", async () => {
    choose("card-main");
    homebrew(mock());
    await screen.findByRole("heading", { name: t("care.banner.title") });
    expect(screen.queryByRole("button", { name: /^Update to / })).toBeNull();
    expect(screen.queryByRole("button", { name: t("care.action.reinstall") })).toBeNull();
  });
});

describe("apps on the card that are in no list", () => {
  it("says an app written by Atmosphere itself came with Atmosphere, and leaves the others as not tracked", () => {
    const apps = statusOf("current").apps.items;
    const base = apps[0];
    expect(cameWithAtmosphere({ ...base, status: "by_hand", author: "Atmosphere-NX" })).toBe(true);
    expect(cameWithAtmosphere({ ...base, status: "by_hand", author: "Tomvita" })).toBe(false);
    // A listed app by the same author is judged by its list, not relabelled.
    expect(cameWithAtmosphere({ ...base, status: "current", author: "Atmosphere-NX" })).toBe(false);
    expect(t("care.pill.by_hand")).toBe("Not tracked");
  });
});
