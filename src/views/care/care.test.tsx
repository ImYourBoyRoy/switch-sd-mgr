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
      <MySdView openGames={() => undefined} openLibrary={() => undefined} openHealth={() => undefined} />
    </Providers>,
  );
const choose = (cardId: string) => window.localStorage.setItem("ssm.selectedCard", cardId);
/** The long areas of My SD are folded behind their row; open one to reach the rows inside it. */
const openArea = async (name: string) => fireEvent.click(await screen.findByRole("button", { name: t("care.area.show", { name }) }));
/** The status row of one area. */
const area = (name: string) => screen.getByRole("heading", { level: 2, name }).closest("li") as HTMLElement;

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

describe("a card with things to update (state A)", () => {
  it("says how far behind it is and gives every area one row with a verdict and a plain line, with the details folded behind it", async () => {
    choose("card-test");
    view(mock());
    // Atmosphere (1), the two apps with a proven newer version (2): three things.
    expect(await screen.findByRole("heading", { name: t("care.hero.behind", { count: 3 }) })).toBeTruthy();
    const names = screen.getAllByRole("heading", { level: 2 }).map((h) => h.textContent);
    expect(names).toEqual(expect.arrayContaining([t("care.group.startup"), t("care.group.system"), t("care.group.apps"), t("care.group.games"), t("care.group.checks")]));
    // The area rows say where the card is behind, in words and with a mark.
    const startUp = area(t("care.group.startup"));
    expect(within(startUp).getByText(t("care.state.behind"))).toBeTruthy();
    expect(within(startUp).getByText(/Atmosphere 1\.12\.1 to 1\.12\.2, Hekate 6\.5\.5/)).toBeTruthy();
    expect(within(area(t("care.group.apps"))).getByText(/2 ready to update/)).toBeTruthy();
    expect(within(area(t("care.group.apps"))).getByText(t("care.state.behind"))).toBeTruthy();
    // Nothing inside a folded area is on the page yet: the page opens with the answer, not with 15 rows.
    expect(screen.queryByText("sys-patch")).toBeNull();
    expect(screen.queryByRole("button", { name: t("care.action.update") })).toBeNull();
    expect(screen.getByRole("button", { name: t("care.area.show", { name: t("care.group.apps") }) }).getAttribute("aria-expanded")).toBe("false");
    // Open start-up files: the rows and their real buttons (a card this app may change).
    await openArea(t("care.group.startup"));
    const atmosphere = screen.getByText(t("care.row.atmosphere")).closest("li") as HTMLElement;
    expect(within(atmosphere).getByText(t("care.version.change", { from: "1.12.1", to: "1.12.2" }))).toBeTruthy();
    expect(within(atmosphere).getByText(t("care.state.behind"))).toBeTruthy();
    const hekate = screen.getByText(t("care.row.hekate")).closest("li") as HTMLElement;
    expect(within(hekate).getByText(t("care.state.current"))).toBeTruthy();
    const buttons = [screen.getByRole("button", { name: t("care.action.makeCurrent") }), ...within(atmosphere).getAllByRole("button")];
    for (const button of buttons) expect(button.getAttribute("aria-disabled")).toBeNull();
    // The plan sentence is a preview in words (what it would do), and names the themes in advance.
    expect(screen.getByText(/^What it would do/)).toBeTruthy();
    expect(screen.getByText((content) => content.includes(t("care.plan.themes", { count: 2 })))).toBeTruthy();
  });

  it("puts the apps that need attention first, folds the up-to-date ones into one line and offers the rest as recommended", async () => {
    choose("card-test");
    view(mock());
    await openArea(t("care.group.apps"));
    const behind = (await screen.findAllByText(t("care.state.behind"))).length;
    expect(behind).toBeGreaterThanOrEqual(3);
    const fold = screen.getByRole("button", { name: t("care.apps.upToDate", { count: 6 }) });
    expect(fold.getAttribute("aria-expanded")).toBe("false");
    expect(screen.queryByText("Checkpoint")).toBeNull();
    fireEvent.click(fold);
    expect(screen.getByText("Checkpoint")).toBeTruthy();
    expect(screen.getByRole("heading", { name: t("care.apps.recommended", { count: 4 }) })).toBeTruthy();
    expect(screen.getByRole("heading", { name: t("care.apps.byHand", { count: 1 }) })).toBeTruthy();
    // No emoji or globe anywhere on the page.
    expect(document.body.textContent).not.toMatch(/\p{Extended_Pictographic}/u);
  });

  it("searches and filters the apps", async () => {
    choose("card-test");
    view(mock());
    await openArea(t("care.group.apps"));
    await screen.findByText("sys-patch");
    fireEvent.change(screen.getByPlaceholderText(t("care.apps.search")), { target: { value: "ultra" } });
    expect(screen.getByText("Ultrahand")).toBeTruthy();
    expect(screen.queryByText("sys-patch")).toBeNull();
    fireEvent.change(screen.getByPlaceholderText(t("care.apps.search")), { target: { value: "zzz" } });
    expect(screen.getByText(t("care.apps.none"))).toBeTruthy();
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
    expect(screen.getByText(/Last checked online/)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: new RegExp(t("care.lookAgain")) }));
    await waitFor(() => expect(asked.map((r) => r.refresh)).toEqual([false, true]));
    expect(await screen.findByText(/Checked online just now/)).toBeTruthy();
    // The rows stay on screen while it looks (they settle, they are not replaced by a skeleton), and an area that was open stays open.
    await openArea(t("care.group.apps"));
    expect(screen.getByText("sys-patch")).toBeTruthy();
  });

  it("says plainly when GitHub is limiting requests, with the time to try again and the age of what is shown", async () => {
    choose("card-test");
    view(mock({ careOnline: "limited" }));
    const line = await screen.findByText(/GitHub is limiting requests/);
    expect(line.textContent).toMatch(/Try again at \d/);
    expect(line.textContent).toContain("3 hours ago");
    // The verdict still works from the last answers.
    expect(screen.getByRole("heading", { name: t("care.hero.behind", { count: 3 }) })).toBeTruthy();
  });

  it("reads the console software of the emuMMC only when the person asks (Look closer)", async () => {
    choose("card-test");
    view(mock());
    await screen.findByRole("heading", { name: t("care.hero.behind", { count: 3 }) });
    const row = area(t("care.group.system"));
    expect(within(row).getByText(t("care.state.cantSee"))).toBeTruthy();
    fireEvent.click(within(row).getByRole("button", { name: t("care.action.lookCloser") }));
    expect(await within(area(t("care.group.system"))).findByText(new RegExp(t("care.version.change", { from: "23.0.1", to: "23.5.0" })))).toBeTruthy();
    // The system software has no Update button: it says who does that part.
    expect(within(area(t("care.group.system"))).queryByRole("button", { name: t("care.action.update") })).toBeNull();
    expect(within(area(t("care.group.system"))).getByText(new RegExp(t("care.system.onConsole")))).toBeTruthy();
    expect(screen.getByRole("heading", { name: t("care.hero.behind", { count: 4 }) })).toBeTruthy();
  });
});

describe("plain words with their one-line meaning", () => {
  it("gives memory card, system software and extra content a tooltip on first use, on hover and on focus", async () => {
    choose("card-test");
    view(mock());
    await screen.findByRole("heading", { name: t("care.hero.behind", { count: 3 }) });
    const card = screen.getByRole("button", { name: t("care.kind.memoryCard") });
    fireEvent.focus(card);
    expect(screen.getByRole("tooltip").textContent).toBe(t("glossary.card"));
    fireEvent.blur(card);
    const system = screen.getByRole("button", { name: t("care.group.system") });
    fireEvent.mouseEnter(system);
    expect(screen.getByRole("tooltip").textContent).toBe(t("glossary.system"));
    fireEvent.mouseLeave(system);
    // The games line names extra content once the card is compared with the library.
    fireEvent.click(await screen.findByRole("button", { name: t("care.games.compare") }));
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

  it("a blank card (C): says it is empty and what to do first, with no dead button and no promise about a later version", async () => {
    choose("card-blank");
    view(mock());
    expect(await screen.findByRole("heading", { name: t("care.hero.blank") })).toBeTruthy();
    expect(screen.getByText(t("care.hero.blank.detail"))).toBeTruthy();
    // Nothing on this page can change an empty card: no Set up, no Install, no disabled button pretending otherwise. Look again is the one primary.
    expect(screen.queryByRole("button", { name: /Set up/ })).toBeNull();
    expect(screen.queryAllByRole("button", { name: /^Install/ })).toHaveLength(0);
    expect(document.querySelectorAll("button[aria-disabled='true']")).toHaveLength(0);
    expect(document.querySelectorAll(".btn-primary")).toHaveLength(1);
    expect(screen.getByRole("button", { name: new RegExp(t("care.lookAgain")) }).className).toContain("btn-primary");
    expect(document.body.textContent).not.toMatch(/coming next|later version/i);
    // What a starter card usually holds is a quiet, folded, read-only list: nothing on it installs anything.
    const starter = area(t("care.area.starter.name"));
    expect(within(starter).getByText(/^Atmosphere, Hekate and \d+ apps/)).toBeTruthy();
    fireEvent.click(within(starter).getByRole("button", { name: t("care.area.show", { name: t("care.area.starter.name") }) }));
    expect(within(starter).getAllByRole("listitem").length).toBeGreaterThan(5);
    expect(within(starter).queryAllByRole("button")).toHaveLength(1);
    expect(screen.queryByText(t("care.group.system"))).toBeNull();
    expect(screen.queryByText(t("care.group.apps"))).toBeNull();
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
    await screen.findByRole("heading", { name: /thing/ });
    // One banner at the top, in the same words as everywhere; the header says look only too.
    const banner = screen.getByRole("heading", { level: 2, name: t("care.banner.title") }).closest("section") as HTMLElement;
    expect(within(banner).getByText(t("care.why.main"))).toBeTruthy();
    expect(screen.getAllByText(t("care.why.main"))).toHaveLength(1);
    expect(screen.getByText(new RegExp(t("care.lookOnly.short")))).toBeTruthy();
    // The one change button is present but unavailable, and points at the banner; the rows have no buttons at all.
    const make = screen.getByRole("button", { name: t("care.action.makeCurrent") });
    expect(make.getAttribute("aria-disabled")).toBe("true");
    expect(document.getElementById(make.getAttribute("aria-describedby") ?? "")?.textContent).toBe(t("care.why.main"));
    fireEvent.click(make);
    await openArea(t("care.group.startup"));
    await openArea(t("care.group.apps"));
    const rows = document.querySelectorAll(".care-row");
    expect(rows.length).toBeGreaterThan(3);
    expect(document.querySelectorAll(".care-row button, .care-row [aria-disabled='true']")).toHaveLength(0);
    expect(screen.queryByRole("button", { name: t("care.action.updateAll.apps") })).toBeNull();
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(asked).toBe(0);
    // Look again is the one filled button while the card cannot be changed.
    expect(document.querySelectorAll(".btn-primary")).toHaveLength(1);
  });

  it("another kind of card (a payload dongle) gets one honest sentence and no groups", async () => {
    choose("card-rcm");
    view(mock());
    expect(await screen.findByRole("heading", { name: t("care.hero.other.rcm_loader") })).toBeTruthy();
    expect(screen.queryByText(t("care.group.apps"))).toBeNull();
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

  it("shows status rows shaped like the real ones and one slim strip that follows the engine's words and counts, with no zero and no scene block", async () => {
    choose("card-test");
    const { api, emit } = slowApi();
    view(api);
    await waitFor(() => expect(document.querySelectorAll(".care-area.sk-row").length).toBe(5));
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

  it("a card that was looked at before keeps its rows while it looks again, then says it is done", async () => {
    choose("card-test");
    const api = mock();
    view(api);
    await openArea(t("care.group.apps"));
    await screen.findByText("sys-patch");
    fireEvent.click(screen.getByRole("button", { name: new RegExp(t("care.lookAgain")) }));
    expect(screen.getByText("sys-patch")).toBeTruthy();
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

  it("says the system software's verdict in a sentence, with who does the update and no button", () => {
    const closer = systemFacts(status("updates"));
    expect(closer.verdict).toEqual({ tone: "info", word: t("care.state.cantSee") });
    expect(closer.canLookCloser).toBe(true);
    const read = systemFacts(status("updates", true));
    expect(read.verdict.tone).toBe("warn");
    expect(read.version).toBe(t("care.version.change", { from: "23.0.1", to: "23.5.0" }));
    expect(read.summary).toContain(t("care.system.onConsole"));
    expect(read.canLookCloser).toBe(false);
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
