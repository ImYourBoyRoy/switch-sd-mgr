// @vitest-environment jsdom
// ./src/components/shell/shell.test.tsx
/**
 * The application frame: the page bar (drawn in the fixed bar inside the frame, in place without one), the view switch, the status bar (built from what the
 * app already holds, no engine call of its own), the loading strip docked in the status bar so it never moves the page, and the whole-tile press of a stat tile.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { useState } from "react";
import { Cpu } from "lucide-react";
import { t } from "../../i18n";
import { GamesApiProvider } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import { withDataCache } from "../../api/cachedApi";
import { createDataStore } from "../../api/dataStore";
import type { CareStatusView } from "../../api/careTypes";
import { GamesProvider } from "../../views/games/GamesContext";
import { LoadingStrip, EMPTY_SNAPSHOT, StatTile, TileTarget, ToastProvider } from "../kit";
import { PageBar, ShellSlotsProvider, StatusBar, ViewSwitch, careKeys, newestLook, onlineStatus, statusFacts } from "./index";
import App from "../../App";
import { installDevTauriShim } from "../../api/devTauriShim";

installDevTauriShim();

beforeEach(() => window.localStorage.setItem("ssm.selectedCard", "card-test"));
afterEach(cleanup);

describe("the page bar", () => {
  it("is the head of the page when there is no frame around it: one h1, one line, the actions", () => {
    render(<PageBar title="Homebrew" context="SWITCHTEST · 62 GB" actions={<button type="button">Look again</button>} />);
    expect(screen.getByRole("heading", { level: 1, name: "Homebrew" })).toBeTruthy();
    expect(screen.getByText("SWITCHTEST · 62 GB").className).toBe("page-bar-context");
    expect(document.querySelector(".page-bar")?.getAttribute("data-slot")).toBe("inline");
  });

  it("is drawn into the fixed bar of the frame, not into the scrolling content", () => {
    const slot = document.createElement("div");
    document.body.appendChild(slot);
    const { container } = render(
      <ShellSlotsProvider value={{ pageBar: slot, activity: null }}>
        <PageBar title="Games" context="Your games" actions={<button type="button">Add games</button>} />
      </ShellSlotsProvider>,
    );
    expect(container.querySelector(".page-bar")).toBeNull();
    expect(within(slot).getByRole("heading", { level: 1, name: "Games" })).toBeTruthy();
    expect(within(slot).getByRole("button", { name: "Add games" })).toBeTruthy();
    expect(slot.querySelector(".page-bar")?.getAttribute("data-slot")).toBe("fixed");
    slot.remove();
  });
});

describe("the view switch", () => {
  function Host({ start }: { start: "a" | "b" | null }) {
    const [value, setValue] = useState<"a" | "b" | null>(start);
    return (
      <>
        <ViewSwitch
          choices={[
            { id: "a", label: "One" },
            { id: "b", label: "Two" },
          ]}
          value={value}
          onChange={setValue}
          label="Views"
          idPrefix="v"
          panelId="v-panel"
        />
        <output>{value ?? "none"}</output>
      </>
    );
  }

  it("is a tab list that the arrow keys, Home and End move through, keeping only the chosen view in the tab order", () => {
    render(<Host start="a" />);
    const one = screen.getByRole("tab", { name: "One" });
    const two = screen.getByRole("tab", { name: "Two" });
    expect(one.getAttribute("aria-selected")).toBe("true");
    expect([one.tabIndex, two.tabIndex]).toEqual([0, -1]);
    fireEvent.keyDown(one, { key: "ArrowRight" });
    expect(two.getAttribute("aria-selected")).toBe("true");
    expect(document.activeElement).toBe(two);
    fireEvent.keyDown(two, { key: "Home" });
    expect(one.getAttribute("aria-selected")).toBe("true");
    fireEvent.keyDown(one, { key: "End" });
    expect(two.getAttribute("aria-selected")).toBe("true");
  });

  it("lets the first view hold the tab stop when none is chosen (the page is showing a task)", () => {
    render(<Host start={null} />);
    expect(screen.getAllByRole("tab").map((tab) => tab.getAttribute("aria-selected"))).toEqual(["false", "false"]);
    expect(screen.getByRole("tab", { name: "One" }).tabIndex).toBe(0);
  });
});

describe("what the status bar says", () => {
  it("reads the store's care look: the store key matches the one the cached engine writes, so a new look is found", async () => {
    const store = createDataStore();
    const api = withDataCache(createMockApi({ delayMs: 0, extraCards: true }), store);
    expect(newestLook(store, "SWITCHTEST")).toBeNull();
    await api.careStatus({ card: "card:SWITCHTEST", refresh: false });
    const look = newestLook(store, "SWITCHTEST");
    expect(look).not.toBeNull();
    expect(careKeys("SWITCHTEST")[1]).toBe("care|card:switchtest|plain");
    await api.careStatus({ card: "card:SWITCHTEST", refresh: false, deep: true });
    expect(newestLook(store, "SWITCHTEST")?.at).toBeGreaterThanOrEqual(look?.at ?? 0);
  });

  it("says when the card was read, whether the online sources were asked, the room left, and the work in the background", async () => {
    const store = createDataStore();
    const api = withDataCache(createMockApi({ delayMs: 0, extraCards: true }), store);
    const cards = await api.listCards();
    const card = cards.find((c) => c.id === "card-test") ?? null;
    const view = await api.careStatus({ card: "card:SWITCHTEST", refresh: false });
    const look = newestLook(store, "SWITCHTEST");
    const facts = statusFacts({ card, look, now: (look?.at ?? 0) + 5 * 60_000, waiting: 2, namesBusy: true });
    expect(facts.card?.name).toBe("SWITCHTEST");
    expect(facts.card?.space).toContain("free of");
    expect(facts.read).toBe(t("shell.status.read", { age: "5 minutes ago" }));
    expect(facts.online).toEqual(onlineStatus(view, 300));
    expect(facts.background).toEqual([t("shell.status.waiting", { count: 2 }), t("shell.status.names")]);
    expect(statusFacts({ card: null, look: null, now: 0, waiting: 1, namesBusy: false })).toMatchObject({ card: null, read: t("shell.status.read.none"), online: null, background: [t("shell.status.waiting_one")] });
  });

  it("tells the online states apart in words, and counts the online age up from the look", () => {
    const view = (state: CareStatusView["online"]["state"], extra: Partial<CareStatusView["online"]> = {}) => ({ looked_at: "", write_lock: {}, cards: [], online: { state, checked_at: null, age_seconds: 60, requests: 0, failed: 0, notes: [], message: "", limited_until: null, limited_host: null, ...extra } }) as unknown as CareStatusView;
    expect(onlineStatus(view("checked"), 240)).toEqual({ text: t("shell.status.online.checked", { age: "5 minutes ago" }), tone: "ok" });
    expect(onlineStatus(view("cached"), 0).text).toBe(t("shell.status.online.cached", { age: "just now" }));
    expect(onlineStatus(view("partial"), 0).tone).toBe("wait");
    expect(onlineStatus(view("limited"), 0).text).toBe(t("shell.status.online.limited"));
    expect(onlineStatus(view("offline"), 0).tone).toBe("off");
    expect(onlineStatus(view("not_checked", { age_seconds: null }), 0).text).toBe(t("shell.status.online.none"));
  });
});

function Providers({ api, children }: { api: GamesApi; children: React.ReactNode }) {
  return (
    <GamesApiProvider api={api}>
      <ToastProvider>
        <GamesProvider>{children}</GamesProvider>
      </ToastProvider>
    </GamesApiProvider>
  );
}

describe("the status bar", () => {
  it("shows the chosen card and its room, Ready when nothing runs, and the waiting-list count when something does", async () => {
    const api = createMockApi({ delayMs: 0, extraCards: true });
    const { rerender } = render(
      <Providers api={api}>
        <StatusBar waiting={0} activityRef={() => undefined} />
      </Providers>,
    );
    const bar = await screen.findByRole("contentinfo", { name: t("shell.status.label") });
    await waitFor(() => expect(bar.textContent).toContain("SWITCHTEST"));
    expect(bar.textContent).toContain(t("shell.status.ready"));
    rerender(
      <Providers api={api}>
        <StatusBar waiting={3} activityRef={() => undefined} />
      </Providers>,
    );
    expect(bar.textContent).toContain(t("shell.status.waiting", { count: 3 }));
    expect(bar.textContent).not.toContain(t("shell.status.ready"));
  });

  it("asks the engine for nothing of its own", async () => {
    const api = createMockApi({ delayMs: 0, extraCards: true });
    const careStatus = vi.spyOn(api, "careStatus");
    const cardHealth = vi.spyOn(api, "cardHealth");
    render(
      <Providers api={api}>
        <StatusBar waiting={0} activityRef={() => undefined} />
      </Providers>,
    );
    await screen.findByRole("contentinfo");
    await act(async () => void (await new Promise((resolve) => setTimeout(resolve, 50))));
    expect(careStatus).not.toHaveBeenCalled();
    expect(cardHealth).not.toHaveBeenCalled();
  });
});

describe("the loading strip in the frame", () => {
  it("is drawn in the status bar's activity area, so it never takes room in the page", () => {
    const activity = document.createElement("div");
    document.body.appendChild(activity);
    const { container } = render(
      <ShellSlotsProvider value={{ pageBar: document.createElement("div"), activity }}>
        <LoadingStrip snapshot={EMPTY_SNAPSHOT} title="Looking at SWITCHTEST" />
      </ShellSlotsProvider>,
    );
    expect(container.querySelector(".loading-strip")).toBeNull();
    const strip = within(activity).getByText("Looking at SWITCHTEST").closest(".loading-strip");
    expect(strip?.getAttribute("data-docked")).toBe("true");
    expect(within(activity).getByRole("progressbar")).toBeTruthy();
    activity.remove();
  });

  it("is one line above the rows when there is no frame (as before)", () => {
    const { container } = render(<LoadingStrip snapshot={EMPTY_SNAPSHOT} title="Reading your games" />);
    expect(container.querySelector(".loading-strip")?.getAttribute("data-docked")).toBeNull();
  });
});

describe("a stat tile", () => {
  it("is pressed as a whole through its title, and its own buttons stay their own targets", () => {
    const open = vi.fn();
    const act = vi.fn();
    render(<StatTile icon={Cpu} title="Firmware" line="23.0.1" onOpen={open} action={<button type="button" onClick={act}>Update</button>} />);
    fireEvent.click(screen.getByRole("button", { name: "Firmware" }));
    expect(open).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: "Update" }));
    expect(act).toHaveBeenCalledTimes(1);
    expect(open).toHaveBeenCalledTimes(1);
    expect(screen.getByRole("heading", { level: 3, name: "Firmware" })).toBeTruthy();
    expect(document.querySelector(".stat-tile")?.getAttribute("data-open")).toBe("true");
  });

  it("is plain text with no button of its own when it leads nowhere, and takes its page from a TileTarget around it", () => {
    const { rerender } = render(<StatTile icon={Cpu} title="Your own files" line="2 files" />);
    expect(screen.queryByRole("button", { name: "Your own files" })).toBeNull();
    const open = vi.fn();
    rerender(
      <TileTarget onOpen={open}>
        <StatTile icon={Cpu} title="Games" line="15 games" />
      </TileTarget>,
    );
    fireEvent.click(screen.getByRole("button", { name: "Games" }));
    expect(open).toHaveBeenCalled();
  });
});

describe("the application frame", () => {
  const shell = () =>
    render(
      <Providers api={createMockApi({ delayMs: 0, extraCards: true })}>
        <App />
      </Providers>,
    );

  it("puts the page's one h1 in the fixed bar above the content and a status bar under the window, and leaves the Game names list to Settings", async () => {
    shell();
    const slot = document.querySelector(".page-bar-slot") as HTMLElement;
    await waitFor(() => expect(within(slot).getByRole("heading", { level: 1, name: t("care.title") })).toBeTruthy());
    const main = document.querySelector(".main-content") as HTMLElement;
    expect(main.querySelector("h1")).toBeNull();
    expect(within(slot).getByRole("button", { name: t("care.lookAgain") })).toBeTruthy();
    expect(screen.getByRole("contentinfo", { name: t("shell.status.label") })).toBeTruthy();
    // My SD no longer carries the Game names panel; Settings does.
    await screen.findByRole("heading", { level: 3, name: t("care.group.startup") });
    expect(screen.queryByRole("region", { name: t("namesdb.title") })).toBeNull();
    fireEvent.click(within(screen.getByRole("navigation", { name: t("nav.main") })).getByRole("button", { name: new RegExp(`^${t("nav.settings")}`) }));
    expect(await screen.findByRole("region", { name: t("namesdb.title") })).toBeTruthy();
    await waitFor(() => expect(within(slot).getByRole("heading", { level: 1, name: t("settings.title") })).toBeTruthy());
  });

  it("holds the whole My SD answer without a freshness line in the page (the status bar says it)", async () => {
    shell();
    await screen.findByRole("heading", { level: 3, name: t("care.group.startup") });
    expect(document.querySelector(".main-content .care-fresh")).toBeNull();
    await waitFor(() => expect(screen.getByRole("contentinfo").textContent).toContain(t("shell.status.read", { age: t("care.age.now") })));
  });
});
