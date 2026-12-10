// @vitest-environment jsdom
// ./src/views/care/care.test.tsx
/** My SD against the mock engine: the five states (a card with things to update, an empty card, nothing to do, looking, the look-only main card), the disabled actions that say why, Look again, and rows that keep their place. Nothing here writes a card. */
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import type { MockOptions } from "../../api/mockApi";
import type { CareStatusRequest, CareStatusView } from "../../api/careTypes";
import type { JobProgress } from "../../api/types";
import { ToastProvider } from "../../components/kit";
import { GamesProvider } from "../games/GamesContext";
import { MySdView } from "./MySdView";
import { ageText, appVersionText, appsLine, appsVerdict, behindCount, checksVerdict, groupApps, matchesFilter, onlineLine, planPreview, planSentence, startUpLine, startUpVerdict, systemFacts } from "./careModel";
import { mockCareStatus } from "../../api/mockCare";
import { buildCards } from "../../api/mockData";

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
/** One tile of My SD, by its name. */
const tile = (name: string) => screen.getByRole("heading", { level: 3, name }).closest("article") as HTMLElement;

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

describe("a card with things to update (state A)", () => {
  it("says how far behind it is, then gives four tiles and a strip: each with a status and one plain line, and no long list", async () => {
    choose("card-test");
    view(mock());
    // Atmosphere (1), the two apps with a proven newer version (2): three things.
    expect(await screen.findByRole("heading", { name: t("care.hero.behind", { count: 3 }) })).toBeTruthy();
    expect(screen.getByRole("button", { name: t("care.hero.action", { count: 3 }) })).toBeTruthy();
    const names = screen.getAllByRole("heading", { level: 3 }).map((h) => h.textContent);
    expect(names).toEqual([t("care.group.startup"), t("care.group.system"), t("care.group.homebrew"), t("care.group.games"), t("ownfiles.title"), t("namesdb.title"), t("care.group.checks")]);
    const startUp = tile(t("care.group.startup"));
    expect(within(startUp).getByText(t("care.state.behind"))).toBeTruthy();
    expect(within(startUp).getByText(/Atmosphere 1\.12\.1 to 1\.12\.2, Hekate 6\.5\.5/)).toBeTruthy();
    expect(within(startUp).getByRole("button", { name: t("care.action.update") })).toBeTruthy();
    const homebrew = tile(t("care.group.homebrew"));
    expect(within(homebrew).getByText(/2 ready to update/)).toBeTruthy();
    expect(within(homebrew).getByRole("button", { name: t("care.tile.updateCount", { count: 2 }) })).toBeTruthy();
    // The page opens with the answer, not with 15 rows: the lists live on Homebrew.
    expect(screen.queryByText("sys-patch")).toBeNull();
    expect(document.querySelectorAll(".item-row")).toHaveLength(0);
    // The firmware has not been read: it says so in plain words with one clear action, not "Not read" and a stray "Look closer".
    const system = tile(t("care.group.system"));
    expect(within(system).getByText(t("care.pill.unread"))).toBeTruthy();
    expect(within(system).getByText(t("care.tile.system.unread"))).toBeTruthy();
    expect(within(system).getByRole("button", { name: t("care.action.readSystem") })).toBeTruthy();
    // The plan sentence is a preview in words (what this will do beyond the headline), and names the themes in advance. Every button is live (a card this app may change).
    expect(screen.getByText(/^This will /)).toBeTruthy();
    expect(screen.getByText((content) => content.includes(t("care.plan.themes", { count: 2 })))).toBeTruthy();
    for (const button of screen.getAllByRole("button")) expect(button.getAttribute("aria-disabled")).toBeNull();
    // One filled button on the page: the panel's.
    expect([...document.querySelectorAll(".btn-primary")].map((b) => b.textContent?.trim())).toEqual([t("care.hero.action", { count: 3 })]);
  });





  it("asks the online sources only when Look again is pressed, and shows how fresh the answers are", async () => {
    choose("card-test");
    const api = mock();
    const asked: CareStatusRequest[] = [];
    const original = api.careStatus.bind(api);
    api.careStatus = (request, onProgress) => {
      asked.push(request);
      return original(request, onProgress);
    };
    view(api);
    await screen.findByRole("heading", { name: t("care.hero.behind", { count: 3 }) });
    expect(asked.map((r) => r.refresh)).toEqual([false]);
    expect(screen.getByText(/Checked online/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: new RegExp(t("care.lookAgain")) }));
    await waitFor(() => expect(asked.map((r) => r.refresh)).toEqual([false, true]));
    expect(await screen.findByText(/Checked online just now/)).toBeTruthy();
    // The tiles stay on screen while it looks (they settle, they are not replaced by a skeleton).
    expect(screen.getByText("Atmosphere 1.12.1 to 1.12.2, Hekate 6.5.5")).toBeTruthy();
    expect(document.querySelectorAll(".sk-row")).toHaveLength(0);
  });

  it("says plainly when GitHub is limiting requests, with the time to try again and the age of what is shown", async () => {
    choose("card-test");
    view(mock({ careOnline: "limited" }));
    const line = await screen.findByText(/GitHub is limiting this computer/);
    expect(line.textContent).toMatch(/Try again at \d/);
    expect(line.textContent).toContain("3 hours ago");
    // The verdict still works from the last answers.
    expect(screen.getByRole("heading", { name: t("care.hero.behind", { count: 3 }) })).toBeTruthy();
  });

  it("reads the console software of the emuMMC only when the person asks (Read it), then offers the one Update", async () => {
    choose("card-test");
    view(mock());
    await screen.findByRole("heading", { name: t("care.hero.behind", { count: 3 }) });
    const system = tile(t("care.group.system"));
    fireEvent.click(within(system).getByRole("button", { name: t("care.action.readSystem") }));
    expect(await within(tile(t("care.group.system"))).findByText(t("care.tile.system.ready", { have: "23.0.1", want: "23.5.0" }))).toBeTruthy();
    // Now the tile can name the change: Update (the plan names who does what), and the panel counts it.
    expect(within(tile(t("care.group.system"))).getByRole("button", { name: t("care.action.update") })).toBeTruthy();
    expect(within(tile(t("care.group.system"))).queryByRole("button", { name: t("care.action.readSystem") })).toBeNull();
    expect(screen.getByRole("heading", { name: t("care.hero.behind", { count: 4 }) })).toBeTruthy();
  });
});

describe("plain words with their one-line meaning", () => {
  it("gives memory card and extra content a tooltip on first use, on hover and on focus", async () => {
    choose("card-test");
    view(mock());
    await screen.findByRole("heading", { name: t("care.hero.behind", { count: 3 }) });
    const card = screen.getByRole("button", { name: t("care.kind.memoryCard") });
    fireEvent.focus(card);
    expect(screen.getByRole("tooltip").textContent).toBe(t("glossary.card"));
    fireEvent.blur(card);
    // The games line names extra content once the card is compared with the library (the page does that by itself).
    const extra = await screen.findByRole("button", { name: t("care.games.extraTerm", { count: 2 }) });
    fireEvent.focus(extra);
    expect(screen.getByRole("tooltip").textContent).toBe(t("glossary.extra"));
  });
});

describe("the other states", () => {
  it("nothing to do (D): one calm sentence, no call to action, everything folded", async () => {
    choose("card-test");
    view(mock({ careScenario: "current" }));
    // Nothing was asked online yet, so the page says what the saved check found, never a plain "up to date".
    expect(await screen.findByRole("heading", { name: t("care.hero.current.saved") })).toBeTruthy();
    expect(screen.queryByRole("heading", { name: t("care.hero.current") })).toBeNull();
    expect(screen.queryByRole("button", { name: t("care.action.makeCurrent") })).toBeNull();
    expect(screen.getByText(t("care.hero.current.saved.detail", { atmosphere: "1.12.2", hekate: "6.5.5", count: 10 }))).toBeTruthy();
    // After Look again the answers are fresh, and only then does the card claim to be up to date.
    fireEvent.click(screen.getByRole("button", { name: t("care.lookAgain") }));
    expect(await screen.findByRole("heading", { name: t("care.hero.current") })).toBeTruthy();
    expect(screen.queryByRole("button", { name: t("care.action.makeCurrent") })).toBeNull();
    expect(screen.getByText(t("care.hero.current.detail", { atmosphere: "1.12.2", hekate: "6.5.5", count: 10 }))).toBeTruthy();
  });

  it("a blank card (C): says it is empty, says what setting it up does, and offers one button for it", async () => {
    choose("card-blank");
    view(mock());
    expect(await screen.findByRole("heading", { name: t("care.hero.blank") })).toBeTruthy();
    // The sentence says before what it adds, that it makes no emuMMC and does not format, and that everything can be unticked.
    expect(screen.getByText(t("care.hero.blank.setup"))).toBeTruthy();
    expect(document.body.textContent).toContain("does not format the card");
    // Set up this card is the one filled button; Look again steps back. No dead button, no promise about a later version.
    const setUp = screen.getByRole("button", { name: t("care.hero.setup.action") });
    expect(setUp.className).toContain("btn-primary");
    expect(document.querySelectorAll(".btn-primary")).toHaveLength(1);
    expect(screen.getByRole("button", { name: new RegExp(t("care.lookAgain")) }).className).not.toContain("btn-primary");
    expect(screen.queryAllByRole("button", { name: /^Install/ })).toHaveLength(0);
    expect(document.querySelectorAll("button[aria-disabled='true']")).toHaveLength(0);
    expect(document.body.textContent).not.toMatch(/coming next|later version/i);
    // What a starter card usually holds is a quiet, folded, read-only list.
    expect(screen.getByText(/^Atmosphere, Hekate and \d+ apps/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("care.area.starter.name") }));
    expect(screen.getAllByRole("listitem").length).toBeGreaterThan(5);
    expect(screen.queryByText(t("care.group.system"))).toBeNull();
    expect(screen.queryByText(t("care.group.homebrew"))).toBeNull();
  });

  it("the main card says once that it is look only, offers no button that cannot work, and the one that is shown points at the banner", async () => {
    choose("card-main");
    const api = mock();
    let asked = 0;
    const original = api.carePlan.bind(api);
    api.carePlan = (request, onProgress) => {
      asked += 1;
      return original(request, onProgress);
    };
    view(api);
    await screen.findByRole("heading", { name: /updates? (is|are) ready/ });
    // One banner at the top, in the same words as everywhere; the header says look only too.
    const banner = screen.getByRole("heading", { level: 2, name: t("care.banner.title") }).closest("section") as HTMLElement;
    expect(within(banner).getByText(t("care.why.main"))).toBeTruthy();
    expect(screen.getAllByText(t("care.why.main"))).toHaveLength(1);
    expect(screen.getByText(new RegExp(t("care.lookOnly.short")))).toBeTruthy();
    // The one change button is present but unavailable, and points at the banner; the tiles offer no change at all.
    const make = screen.getByRole("button", { name: t("care.hero.action", { count: 3 }) });
    expect(make.getAttribute("aria-disabled")).toBe("true");
    expect(document.getElementById(make.getAttribute("aria-describedby") ?? "")?.textContent).toBe(t("care.why.main"));
    fireEvent.click(make);
    expect(screen.queryByRole("button", { name: t("care.action.update") })).toBeNull();
    expect(screen.queryByRole("button", { name: t("care.tile.updateCount", { count: 2 }) })).toBeNull();
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(asked).toBe(0);
    // Look again is the one filled button while the card cannot be changed.
    expect(document.querySelectorAll(".btn-primary")).toHaveLength(1);
  });

  it("another kind of card (a payload dongle) gets one honest sentence and no groups", async () => {
    choose("card-rcm");
    view(mock());
    expect(await screen.findByRole("heading", { name: t("care.hero.other.rcm_loader") })).toBeTruthy();
    expect(screen.queryByText(t("care.group.homebrew"))).toBeNull();
  });

  it("shows all cards with what is ON each, and choosing one shows that card", async () => {
    choose("card-test");
    view(mock());
    await screen.findByRole("heading", { name: t("care.hero.behind", { count: 3 }) });
    fireEvent.click(screen.getByRole("button", { name: t("care.all.toggle", { count: 4 }) }));
    expect(await screen.findByText(t("care.all.count", { count: 4 }))).toBeTruthy();
    expect(screen.getAllByText(t("care.all.lookOnly")).length).toBeGreaterThanOrEqual(2);
    const row = screen.getByText("NEWCARD").closest("li") as HTMLElement;
    fireEvent.click(within(row).getByRole("button", { name: t("care.all.show") }));
    expect(t("care.all.show")).toBe("Use this card");
    expect(await screen.findByRole("heading", { name: t("care.hero.blank") })).toBeTruthy();
  });
});

describe("looking (E)", () => {
  function slowApi() {
    const base = mock();
    let emit: (event: JobProgress) => void = () => undefined;
    let finish: (view: CareStatusView) => void = () => undefined;
    base.careStatus = (_request, onProgress) => {
      emit = (event) => onProgress?.(event);
      return new Promise<CareStatusView>((resolve) => {
        finish = resolve;
      });
    };
    return { api: base, emit: (event: JobProgress) => act(() => emit(event)), finish: (v: CareStatusView) => act(() => finish(v)) };
  }

  it("shows tiles shaped like the real ones and one slim strip that follows the engine's words and counts, with no zero and no scene block", async () => {
    choose("card-test");
    const { api, emit } = slowApi();
    view(api);
    await waitFor(() => expect(document.querySelectorAll(".stat-tile.sk-row").length).toBe(4));
    expect(document.querySelector(".live-loader")).toBeNull();
    expect(screen.getAllByText(t("care.loading.title", { name: "SWITCHTEST" })).length).toBeGreaterThan(0);
    expect(screen.queryByText(t("care.hero.behind", { count: 3 }))).toBeNull();
    emit({ stage: "cards", message: t("care.loading.apps"), found: { cards: 0, apps: 0 } });
    expect(document.querySelector(".ls-chips")).toBeNull();
    emit({ stage: "cards", message: t("care.loading.apps"), found: { cards: 0, apps: 14 } });
    expect(screen.getByText(t("loader.count.apps", { count: 14 }))).toBeTruthy();
    emit({ stage: "online", message: t("care.loading.checking"), done: 3, total: 8, found: { checked: 3 } });
    expect(screen.getByText(t("loader.countOf", { done: 3, total: 8 }))).toBeTruthy();
    expect(screen.getAllByText(t("care.loading.checking")).length).toBeGreaterThan(0);
  });

  it("a card that was looked at before keeps its tiles while it looks again, then says it is done", async () => {
    choose("card-test");
    const api = mock();
    view(api);
    await screen.findByText(/Atmosphere 1\.12\.1 to 1\.12\.2/);
    fireEvent.click(screen.getByRole("button", { name: new RegExp(t("care.lookAgain")) }));
    expect(screen.getByText(/Atmosphere 1\.12\.1 to 1\.12\.2/)).toBeTruthy();
    expect(document.querySelectorAll(".sk-row")).toHaveLength(0);
    expect((await screen.findAllByText(t("care.loading.done"))).length).toBeGreaterThan(0);
    await waitFor(() => expect(screen.queryAllByText(t("care.loading.done"))).toHaveLength(0), { timeout: 4500 });
  }, 9000);
});

describe("the model", () => {
  const cards = buildCards();
  const status = (scenario: "updates" | "current", deep = false, index = 0) => mockCareStatus(cards[index], scenario, deep, "2026-11-28T10:00:00Z");

  it("counts what is behind from the engine's states and previews the plan as a sentence", () => {
    expect(behindCount(status("updates"))).toBe(3);
    expect(behindCount(status("updates", true))).toBe(4);
    expect(behindCount(status("current"))).toBe(0);
    const preview = planPreview(status("updates", true));
    expect(preview).toEqual({ updates: 4, adds: 0, themes: 2 });
    expect(planSentence(preview)).toBe(t("care.plan.preview", { what: `${t("care.plan.updates", { count: 4 })}, ${t("care.plan.themes", { count: 2 })}` }));
    expect(planSentence({ updates: 0, adds: 0, themes: 0 })).toBeNull();
    // Plain updates are not repeated under a headline that already counts them.
    expect(planSentence({ updates: 4, adds: 0, themes: 0 })).toBeNull();
  });

  it("says a version change as 'from to to', and a pair that cannot be ordered without choosing one", () => {
    const apps = status("updates").apps.items;
    const behind = apps.find((a) => a.id === "sys_patch")!;
    expect(appVersionText(behind)).toBe(t("care.version.change", { from: "1.6.2", to: "1.6.3" }));
    const differs = apps.find((a) => a.id === "jksv")!;
    expect(appVersionText(differs)).toBe(t("care.version.differs", { have: "2023-01-01", newest: "20240501" }));
    expect(groupApps(apps).attention.map((a) => a.id)).toContain("jksv");
    expect(matchesFilter(differs, "look")).toBe(true);
    expect(matchesFilter(differs, "behind")).toBe(false);
  });

  it("turns each area into one verdict and one plain line", () => {
    const behind = status("updates");
    expect(startUpVerdict(behind)).toEqual({ tone: "warn", word: t("care.state.behind") });
    expect(startUpLine(behind)).toBe("Atmosphere 1.12.1 to 1.12.2, Hekate 6.5.5");
    expect(appsVerdict(behind).tone).toBe("warn");
    expect(appsLine(behind)).toBe("2 ready to update, 6 up to date, 4 recommended, 1 added by you, 2 to look at");
    expect(checksVerdict(behind)).toBeNull();
    const current = status("current");
    expect(startUpVerdict(current)).toEqual({ tone: "good", word: t("care.state.current") });
    expect(startUpLine(current)).toBe("Atmosphere 1.12.2, Hekate 6.5.5");
    expect(appsVerdict(current).tone).toBe("good");
    // An empty card: nothing is on it, and the line says so rather than showing a blank.
    const blank = mockCareStatus({ id: "card-blank", label: "NEWCARD", role: "test_card", sizeBytes: 127 * 1e9, freeBytes: 127 * 1e9, health: "ok", writable: true }, "updates", false, "2026-11-28T10:00:00Z");
    expect(startUpVerdict(blank).tone).toBe("neutral");
    expect(startUpLine(blank)).toBe("Atmosphere is not on this card, Hekate is not on this card");
  });

  it("says the firmware's verdict in a sentence, with who does the update and no button", () => {
    const closer = systemFacts(status("updates"));
    expect(closer.verdict).toEqual({ tone: "info", word: t("care.state.cantSee") });
    expect(closer.canLookCloser).toBe(true);
    const read = systemFacts(status("updates", true));
    expect(read.verdict.tone).toBe("warn");
    expect(read.version).toBe(t("care.version.change", { from: "23.0.1", to: "23.5.0" }));
    expect(read.summary).toContain(t("care.system.onCard"));
    expect(read.canLookCloser).toBe(false);
  });

  it("says where the card keeps its emuMMC in plain words and takes the offline route for files that add up, not for files that do not", () => {
    const withEmummc = (emummc: { kind: string; enabled: boolean | null; problem?: string | null; can?: string[] }) => {
      const base = status("updates", true);
      return { ...base, card: { ...base.card, facts: { ...base.card.facts!, emummc } } };
    };
    const partition = systemFacts(withEmummc({ kind: "partition", enabled: true, can: ["list_games", "update_system"] }));
    expect([partition.route, partition.layout, partition.emummcProblem]).toEqual(["emummc", "partition", false]);
    expect(partition.summary).toContain(t("care.system.onCard"));
    const files = systemFacts(withEmummc({ kind: "files", enabled: true, can: ["list_games", "install_games", "update_system", "restore_image"] }));
    expect([files.route, files.layout, files.emummcProblem]).toEqual(["emummc", "files", false]);
    expect(files.summary).toContain(t("care.system.onCard.files"));
    // Files with a part missing cannot be used: the folder route, and the screen says why.
    const broken = systemFacts(withEmummc({ kind: "files", enabled: true, problem: "gap", can: [] }));
    expect([broken.route, broken.layout, broken.emummcProblem]).toEqual(["folder", "files", true]);
    // An emuMMC the ini switched off, or none at all, is not updated offline.
    expect(systemFacts(withEmummc({ kind: "files", enabled: false, can: ["update_system"] })).route).toBe("folder");
    expect(systemFacts(withEmummc({ kind: "config_only", enabled: true })).layout).toBeNull();
  });

  it("writes ages and the online line in plain words", () => {
    expect(ageText(10)).toBe(t("care.age.now"));
    expect(ageText(3 * 60)).toBe(t("care.age.minutes", { count: 3 }));
    expect(ageText(3 * 3600)).toBe(t("care.age.hours", { count: 3 }));
    expect(ageText(86_400 * 2)).toBe(t("care.age.days", { count: 2 }));
    const base = { checked_at: null, age_seconds: 60, requests: 0, failed: 0, notes: [], message: "", limited_until: null, limited_host: null };
    expect(onlineLine({ ...base, state: "offline" }).tone).toBe("off");
    expect(onlineLine({ ...base, state: "limited", limited_until: "2026-11-28T18:42:00Z" }).text).toContain("GitHub is limiting");
    expect(onlineLine({ ...base, state: "not_checked", age_seconds: null }).text).toBe(t("care.online.notChecked"));
  });
});
