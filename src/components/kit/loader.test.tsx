// @vitest-environment jsdom
// ./src/components/kit/loader.test.tsx
import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render, renderHook, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import { buildGames } from "../../api/mockData";
import type { GamesApi } from "../../api/gamesApi";
import type { JobProgress } from "../../api/types";
import { GameRow } from "./GameViews";
import { ProgressPanel } from "../ui";
import { JobProgress as JobProgressView } from "./JobProgress";
import { LiveLoader } from "./LiveLoader";
import { LoadingPanel } from "./LoadingPanel";
import { LoadingStrip } from "./LoadingStrip";
import { InlineLoader, SkeletonRows } from "./Skeletons";
import {
  CARD_PIPS,
  EMPTY_SNAPSHOT,
  MotionContext,
  RECENT_LIMIT,
  announcement,
  apportion,
  cardPips,
  counterText,
  eventBelongs,
  fractionOf,
  libraryTiles,
  mergeProgress,
  packageTiles,
  percentOf,
  shelfBooks,
  snapshotOf,
  stageItems,
  updateCells,
  updateCounts,
  useThrottledText,
} from "./loaderModel";
import type { LoaderScene } from "./loaderModel";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const ev = (extra: Partial<JobProgress> & { stage?: string } = {}): JobProgress => ({ stage: "x", message: "Reading", ...extra });

describe("scene state from progress and discoveries", () => {
  it("is determinate only when done and total are known", () => {
    expect(fractionOf(snapshotOf(ev({ done: 21, total: 28 })))).toBeCloseTo(0.75);
    expect(percentOf(snapshotOf(ev({ done: 21, total: 28 })))).toBe(75);
    expect(fractionOf(snapshotOf(ev({ done: 5 })))).toBeNull();
    expect(fractionOf(snapshotOf(ev({ done: 5, total: 0 })))).toBeNull();
    expect(fractionOf(snapshotOf(ev({ done: 50, total: 28 })))).toBe(1);
  });

  it("keeps the newest absolute counts and accumulates discoveries without repeats, capped", () => {
    let s = mergeProgress(EMPTY_SNAPSHOT, ev({ found: { games: 1 }, discovered: [{ id: "a", label: "A" }] }));
    s = mergeProgress(s, ev({ found: { games: 3, homebrew: 2 }, discovered: [{ id: "a", label: "A" }, { id: "b", label: "B" }] }));
    expect(s.found).toEqual({ games: 3, homebrew: 2 });
    expect(s.discovered.map((d) => d.id)).toEqual(["a", "b"]);
    const many = Array.from({ length: RECENT_LIMIT + 10 }, (_, i) => ({ id: `n${i}`, label: `N${i}` }));
    s = mergeProgress(s, ev({ discovered: many }));
    expect(s.discovered).toHaveLength(RECENT_LIMIT);
    expect(s.discovered[s.discovered.length - 1].id).toBe(`n${RECENT_LIMIT + 9}`);
  });

  it("fills the card by the known fraction, or by what was found when the total is unknown, and never to the brim by itself", () => {
    const known = cardPips(snapshotOf(ev({ done: 12, total: 48, found: { games: 6, homebrew: 6 } })));
    expect(known).toHaveLength(CARD_PIPS);
    expect(known.filter(Boolean)).toHaveLength(12);
    expect(new Set(known.filter(Boolean))).toEqual(new Set(["homebrew", "games"]));
    const unknown = cardPips(snapshotOf(ev({ found: { games: 400 } })));
    const filled = unknown.filter(Boolean).length;
    expect(filled).toBeGreaterThan(30);
    expect(filled).toBeLessThan(CARD_PIPS);
    // Progress without a breakdown fills with the neutral "scan" colour, not a made-up category.
    expect(new Set(cardPips(snapshotOf(ev({ done: 10, total: 20 }))).filter(Boolean))).toEqual(new Set(["scan"]));
    expect(cardPips(EMPTY_SNAPSHOT).every((p) => p === null)).toBe(true);
  });

  it("shares slots in proportion and gives every non-empty category at least one", () => {
    const slots = apportion([90, 9, 1, 0, 0], 20);
    expect(slots.reduce((a, b) => a + b, 0)).toBe(20);
    expect(slots[2]).toBeGreaterThanOrEqual(1);
    expect(slots[3]).toBe(0);
  });

  it("arrives one tile per title and keeps only the newest when there are more than the grid holds", () => {
    const few = libraryTiles(snapshotOf(ev({ found: { games: 3 }, discovered: [{ id: "1", label: "One", kind: "game" }, { id: "2", label: "Two", kind: "update" }, { id: "3", label: "Three", kind: "extra" }] })));
    expect(few.filter((tile) => tile.kind)).toHaveLength(3);
    expect(few.map((tile) => tile.kind).slice(0, 3)).toEqual(["game", "update", "extra"]);
    const items = Array.from({ length: 24 }, (_, i) => ({ id: `t${i}`, label: `T${i}`, kind: "game" }));
    const many = libraryTiles(snapshotOf(ev({ found: { games: 400 }, discovered: items })));
    expect(many.every((tile) => tile.kind === "game")).toBe(true);
    expect(many[many.length - 1].label).toBe("T23");
  });

  it("settles package tiles one by one: pending, then up to date, update or not installed", () => {
    const s = snapshotOf(ev({ done: 3, total: 8, discovered: [{ id: "a", label: "A", result: "current" }, { id: "b", label: "B", result: "update" }, { id: "c", label: "C", result: "missing" }] }));
    const cells = updateCells(s);
    expect(cells.slice(0, 3)).toEqual(["current", "update", "missing"]);
    expect(cells.slice(3).every((c) => c === "pending")).toBe(true);
    expect(updateCounts(s)).toMatchObject({ upToDate: 1, updates: 1, missing: 1, checked: 3, total: 8, pending: 5 });
  });

  it("says only 'checked' when the engine sends a count without an outcome", () => {
    const cells = updateCells(snapshotOf(ev({ done: 4, total: 8 })));
    expect(cells.slice(0, 4).every((c) => c === "checked")).toBe(true);
    const counted = updateCells(snapshotOf(ev({ done: 4, total: 8, found: { upToDate: 2, updates: 1, missing: 1 } })));
    expect(counted.slice(0, 4)).toEqual(["current", "current", "update", "missing"]);
  });

  it("names the steps of a staged job and where it is", () => {
    const labelled = stageItems(snapshotOf(ev({ stage: "x", message: "Copy" })), ["Check", "Copy", "Finish"]);
    expect(labelled.map((i) => i.state)).toEqual(["done", "doing", "todo"]);
    let s = mergeProgress(EMPTY_SNAPSHOT, ev({ stage: "step-0", message: "Checking the card", done: 0, total: 3 }));
    s = mergeProgress(s, ev({ stage: "step-1", message: "Copying", done: 1, total: 3 }));
    const numbered = stageItems(s);
    expect(numbered.map((i) => i.label)).toEqual(["Checking the card", "Copying", t("progress.step", { done: 3, total: 3 })]);
    expect(numbered.map((i) => i.state)).toEqual(["done", "doing", "todo"]);
    expect(stageItems(mergeProgress(s, ev({ stage: "done", message: "Done", done: 3, total: 3 }))).every((i) => i.state === "done")).toBe(true);
    expect(stageItems(snapshotOf(ev({ stage: "apply" }))).map((i) => i.state)).toEqual(["done", "done", "doing", "todo"]);
  });

  it("writes the counter and the spoken sentence in plain words", () => {
    const s = snapshotOf(ev({ message: "Reading apps", done: 21, total: 28 }));
    expect(counterText(s, "card")).toBe(t("loader.countOf", { done: 21, total: 28 }));
    expect(announcement(s, "card")).toContain("Reading apps");
    expect(announcement(s, "card")).toContain(t("a11y.progress", { percent: 75 }));
    expect(counterText(snapshotOf(ev({ found: { games: 47 } })), "library")).toBe(t("loader.found", { count: 47 }));
    expect(counterText(snapshotOf(ev({ done: 9 })), "card")).toBe(t("loader.readSoFar", { count: 9 }));
    expect(counterText(EMPTY_SNAPSHOT, "bar")).toBe("");
  });

  it("routes events to the loader that asked for them", () => {
    expect(eventBelongs(ev({ stage: "health:read" }), "health")).toBe(true);
    expect(eventBelongs(ev({ stage: "games:list" }), "health")).toBe(false);
    expect(eventBelongs(ev({ stage: "scan" }), "health")).toBe(true);
    expect(eventBelongs(ev({ stage: "scan" }), undefined)).toBe(true);
    expect(eventBelongs(ev({ stage: "games:list" }), undefined)).toBe(false);
  });
});

describe("the live region", () => {
  it("changes at most once per interval and always ends on the newest text", () => {
    vi.useFakeTimers();
    const { result, rerender } = renderHook(({ text }) => useThrottledText(text, 4000), { initialProps: { text: "one" } });
    expect(result.current).toBe("one");
    for (const text of ["two", "three", "four", "five"]) {
      rerender({ text });
      act(() => {
        vi.advanceTimersByTime(500);
      });
    }
    expect(result.current).toBe("one");
    act(() => {
      vi.advanceTimersByTime(4000);
    });
    expect(result.current).toBe("five");
    rerender({ text: "six" });
    expect(result.current).toBe("five");
  });

  it("announces a loader's progress through one polite status, not on every tick", () => {
    vi.useFakeTimers();
    const view = render(<LiveLoader scene="card" title="Reading" snapshot={snapshotOf(ev({ message: "Reading apps", done: 1, total: 10 }))} />);
    const region = () => view.container.querySelector('.sr-only[role="status"]') as HTMLElement;
    expect(region().getAttribute("aria-live")).toBe("polite");
    const first = region().textContent;
    for (let i = 2; i <= 9; i += 1) {
      view.rerender(<LiveLoader scene="card" title="Reading" snapshot={snapshotOf(ev({ message: "Reading apps", done: i, total: 10 }))} />);
      act(() => {
        vi.advanceTimersByTime(300);
      });
    }
    expect(region().textContent).toBe(first);
    act(() => {
      vi.advanceTimersByTime(4000);
    });
    expect(region().textContent).toContain(t("loader.countOf", { done: 9, total: 10 }));
  });
});

describe("LiveLoader", () => {
  const scenes: LoaderScene[] = ["card", "library", "updates", "stages", "bar"];

  it("exposes a determinate progressbar with its value, and an indeterminate one without", () => {
    const { rerender } = render(<LiveLoader scene="card" title="Reading your card" snapshot={snapshotOf(ev({ done: 21, total: 28 }))} />);
    const bar = screen.getByRole("progressbar", { name: "Reading your card" });
    expect(bar.getAttribute("aria-valuenow")).toBe("75");
    expect(bar.getAttribute("aria-valuetext")).toBe(t("a11y.progress", { percent: 75 }));
    rerender(<LiveLoader scene="card" title="Reading your card" snapshot={snapshotOf(ev({ message: "Looking around" }))} />);
    const open = screen.getByRole("progressbar", { name: "Reading your card" });
    expect(open.hasAttribute("aria-valuenow")).toBe(false);
    expect(open.getAttribute("aria-valuetext")).toBe("Looking around");
  });

  it("is a busy region with the title as its name, and never traps focus", () => {
    render(<LiveLoader scene="library" title="Looking through your games" snapshot={EMPTY_SNAPSHOT} actions={<button type="button">Stop</button>} />);
    const region = screen.getByRole("region", { name: "Looking through your games" });
    expect(region.getAttribute("aria-busy")).toBe("true");
    expect(region.querySelectorAll("[tabindex]")).toHaveLength(0);
    expect(screen.getByRole("button", { name: "Stop" })).toBeTruthy();
  });

  it("shows the same words and numbers with reduced motion as with motion, for every scene", () => {
    const snapshot = snapshotOf(
      ev({
        stage: "step-1",
        message: "Copying your games",
        done: 14,
        total: 28,
        found: { games: 9, homebrew: 4, saves: 2, updates: 3, extras: 1, upToDate: 5, missing: 1 },
        discovered: [{ id: "a", label: "Garden Friends", kind: "game", result: "current" }, { id: "b", label: "Hekate", kind: "game", result: "update" }],
      }),
    );
    for (const scene of scenes) {
      const alive = render(<LiveLoader scene={scene} title="T" snapshot={snapshot} />);
      const aliveText = alive.container.textContent;
      expect(alive.container.querySelector("[data-motion]")?.getAttribute("data-motion")).toBe("alive");
      alive.unmount();
      const still = render(
        <MotionContext.Provider value="still">
          <LiveLoader scene={scene} title="T" snapshot={snapshot} />
        </MotionContext.Provider>,
      );
      expect(still.container.querySelector("[data-motion]")?.getAttribute("data-motion")).toBe("still");
      expect(still.container.textContent).toBe(aliveText);
      expect(aliveText).toContain("Copying your games");
      still.unmount();
    }
  });

  it("follows the system's reduced-motion setting", () => {
    window.matchMedia = vi.fn().mockImplementation((query: string) => ({ matches: query.includes("reduce"), media: query, addEventListener: () => undefined, removeEventListener: () => undefined })) as unknown as typeof window.matchMedia;
    const { container } = render(<LiveLoader scene="bar" title="T" snapshot={EMPTY_SNAPSHOT} />);
    expect(container.querySelector("[data-motion]")?.getAttribute("data-motion")).toBe("still");
    // @ts-expect-error the test removes the stub again
    delete window.matchMedia;
  });

  it("pauses while the window is hidden", () => {
    const hidden = vi.spyOn(document, "hidden", "get").mockReturnValue(true);
    const { container } = render(<LiveLoader scene="card" title="T" snapshot={mergeProgress(EMPTY_SNAPSHOT, ev({ found: { homebrew: 2 } }))} />);
    expect(container.querySelector(".live-loader")?.getAttribute("data-paused")).toBe("true");
    const strip = render(<LoadingStrip title="T" snapshot={EMPTY_SNAPSHOT} />);
    expect(strip.container.querySelector(".loading-strip")?.getAttribute("data-paused")).toBe("true");
    hidden.mockRestore();
  });

  it("keeps the number of drawn elements small however much is found", () => {
    const titles = (n: number) => Array.from({ length: n }, (_, i) => ({ id: `g${i}`, label: `Game ${i}`, kind: "game" }));
    const count = (n: number) => {
      const view = render(<LiveLoader scene="library" title="T" snapshot={mergeProgress(EMPTY_SNAPSHOT, ev({ found: { games: n }, discovered: titles(n) }))} />);
      const total = view.container.querySelectorAll("*").length;
      view.unmount();
      return total;
    };
    // Twenty titles already fill the grid: five hundred draw exactly as many elements, and the real number is still said in words.
    expect(count(500)).toBe(count(20));
    expect(count(500)).toBeLessThan(220);
    render(<LiveLoader scene="library" title="T" snapshot={mergeProgress(EMPTY_SNAPSHOT, ev({ found: { games: 500 } }))} />);
    expect(screen.getByText("500")).toBeTruthy();
  });

  it("lists each category, with its count, on the card scene", () => {
    render(<LiveLoader scene="card" title="T" snapshot={snapshotOf(ev({ found: { games: 47, homebrew: 12 } }))} />);
    const games = screen.getByText(t("loader.card.games")).closest("li");
    expect(games?.textContent).toContain("47");
    expect(screen.getByText(t("loader.card.homebrew")).closest("li")?.textContent).toContain("12");
  });
});

describe("JobProgress", () => {
  it("shows a stepper with the steps it was given and the Stop button", () => {
    const stop = vi.fn();
    render(<JobProgressView title="Updating" progress={{ stage: "x", message: "Copy", done: 1, total: 3 }} steps={["Check", "Copy", "Finish"]} onCancel={stop} />);
    expect(screen.getAllByRole("listitem").map((li) => li.getAttribute("aria-current"))).toEqual([null, "step", null]);
    screen.getByRole("button", { name: t("progress.cancel") }).click();
    expect(stop).toHaveBeenCalled();
    expect(screen.getByText(t("progress.cancelSafe"))).toBeTruthy();
    expect(screen.getByText(t("progress.keepPlugged"))).toBeTruthy();
  });
});

describe("InlineLoader", () => {
  it("always has words, even when they are hidden visually", () => {
    render(<InlineLoader label="Checking" hideLabel />);
    const status = screen.getByRole("status");
    expect(status.textContent).toBe("Checking");
    expect(status.querySelector(".sr-only")).toBeTruthy();
  });
});

describe("skeleton rows follow the real rows", () => {
  const signature = (el: Element) => [...el.children].map((child) => `${child.tagName}:${["game-col-version", "game-col-storage", "game-col-status", "num", "game-row-main", "kit-art"].filter((c) => child.classList.contains(c)).join("+")}`);

  it("has the same columns, in the same order and with the same column classes, as a My Games row", () => {
    const real = render(<GameRow game={buildGames()[0]} favourite={false} onOpen={() => undefined} onToggleFavourite={() => undefined} />);
    const realRow = real.container.querySelector(".game-row") as HTMLElement;
    const sk = render(<SkeletonRows kind="games" count={1} />);
    const skRow = sk.container.querySelector(".game-row") as HTMLElement;
    expect(skRow.children).toHaveLength(realRow.children.length);
    expect(signature(skRow).map((s) => s.split(":")[1])).toEqual(signature(realRow).map((s) => s.split(":")[1]));
    // The grid itself is the real one (the same class), so every width rule of the real list applies to the placeholder.
    expect(skRow.classList.contains("game-row")).toBe(true);
    expect(sk.container.querySelector(".game-scroll")).toBeTruthy();
  });

  it("builds the Add games and folder rows from the real row classes", () => {
    const found = render(<SkeletonRows kind="found" count={2} />);
    const row = found.container.querySelector(".found-item") as HTMLElement;
    expect([...row.children].map((c) => c.className.split(" ")[0])).toEqual(["found-label", "sk-bar", "found-size"]);
    expect(row.querySelector(".found-text")).toBeTruthy();
    found.unmount();
    const sources = render(<SkeletonRows kind="sources" count={2} />);
    expect(sources.container.querySelectorAll(".source-item .source-label")).toHaveLength(2);
  });

  it("is a named status that is hidden from the reading order row by row", () => {
    render(<SkeletonRows kind="found" count={3} />);
    const status = screen.getByRole("status", { name: t("loader.skeleton.found") });
    expect(status.getAttribute("aria-busy")).toBe("true");
    expect([...status.querySelectorAll(".sk-row")].every((row) => row.getAttribute("aria-hidden") === "true")).toBe(true);
  });
});

describe("LoadingPanel", () => {
  function emitterApi() {
    const base = createMockApi({ delayMs: 0 });
    const listeners = new Set<(p: JobProgress) => void>();
    const api: GamesApi = { ...base, subscribeProgress: (l) => (listeners.add(l), () => listeners.delete(l)) };
    return { api, emit: (p: JobProgress) => listeners.forEach((l) => l(p)) };
  }
  const wrap = (api: GamesApi, child: ReactNode) => <GamesApiProvider api={api}>{child}</GamesApiProvider>;

  it("shows the engine's words and counts for its own topic and ignores other topics", () => {
    const { api, emit } = emitterApi();
    render(wrap(api, <LoadingPanel scene="card" topic="health" />));
    act(() => emit({ stage: "games:list", message: "Not mine", done: 1, total: 2 }));
    expect(screen.queryByText("Not mine")).toBeNull();
    act(() => emit({ stage: "health:read", message: "Reading apps", done: 10, total: 32, found: { games: 3 }, discovered: [{ id: "a", label: "Tinfoil" }] }));
    expect(screen.getByText("Reading apps")).toBeTruthy();
    expect(screen.getByText(t("loader.countOf", { done: 10, total: 32 }))).toBeTruthy();
    // The slim strip says the real count in words; it draws no picture block and no chip per title.
    expect(screen.getByText(t("loader.count.games", { count: 3 }))).toBeTruthy();
    expect(document.querySelector(".live-loader")).toBeNull();
  });

  it("stays alive and honest when the engine says nothing", () => {
    render(wrap(createMockApi({ delayMs: 0 }), <LoadingPanel scene="library" topic="games" rows="games" rowCount={2} />));
    const bar = screen.getByRole("progressbar");
    expect(bar.hasAttribute("aria-valuenow")).toBe(false);
    expect(screen.getAllByText(t("common.loading")).length).toBeGreaterThan(0);
    expect(document.querySelectorAll(".game-row.sk-row")).toHaveLength(2);
  });
});

describe("the older tool screens", () => {
  it("show a source check as the update tiles with the real current and total, and nothing when idle", () => {
    const idle = render(<ProgressPanel isUpdating={false} isSearching={false} progress={null} />);
    expect(idle.container.textContent).toBe("");
    idle.unmount();
    render(<ProgressPanel isUpdating={false} isSearching progress={{ stage: "search", message: "Checking Hekate", current: 3, total: 12 }} />);
    expect(screen.getByText(t("progress.panel.scan"))).toBeTruthy();
    expect(screen.getByText("Checking Hekate")).toBeTruthy();
    expect(screen.getByRole("progressbar").getAttribute("aria-valuenow")).toBe("25");
    expect(document.querySelectorAll(".ll-cell[data-state='checked']")).toHaveLength(3);
  });

  it("show an install run as a single wait with its bar", () => {
    render(<ProgressPanel isUpdating isSearching={false} progress={null} />);
    expect(screen.getByText(t("progress.panel.install"))).toBeTruthy();
    expect(screen.getAllByText(t("progress.panel.preparing")).length).toBeGreaterThan(0);
    expect(document.querySelector(".live-loader")?.getAttribute("data-scene")).toBe("bar");
  });
});


describe("the slim loading strip", () => {
  const ev2 = (p: Partial<JobProgress>): JobProgress => ({ stage: "read", message: "Reading the console's list", ...p });

  it("shows the stage in words and no counter, chip or zero until the engine has a real number", () => {
    const { container } = render(<LoadingStrip title="Reading your games" snapshot={snapshotOf(ev2({ found: { games: 0, updates: 0, extras: 0 } }))} />);
    expect(screen.getByText("Reading your games")).toBeTruthy();
    expect(screen.getAllByText("Reading the console's list").length).toBeGreaterThan(0);
    expect(container.querySelector(".ls-chips")).toBeNull();
    expect(container.querySelector(".ls-count")).toBeNull();
    expect(container.textContent).not.toMatch(/\b0\b/);
  });

  it("says n of m and each real count once it exists, and keeps the picture block out", () => {
    const { container } = render(<LoadingStrip title="Reading your games" snapshot={snapshotOf(ev2({ done: 3, total: 6, found: { games: 6, updates: 2, extras: 0, archived: 45 } }))} />);
    expect(screen.getByText(t("loader.countOf", { done: 3, total: 6 }))).toBeTruthy();
    expect(screen.getByText(t("loader.count.games", { count: 6 }))).toBeTruthy();
    expect(screen.getByText(t("loader.count.updates", { count: 2 }))).toBeTruthy();
    expect(screen.getByText(t("loader.count.archived", { count: 45 }))).toBeTruthy();
    expect(screen.queryByText(t("loader.count.extras", { count: 0 }))).toBeNull();
    expect(container.querySelector(".ll-scene")).toBeNull();
    expect(screen.getByRole("progressbar").getAttribute("aria-valuenow")).toBe("50");
  });

  it("ends in a finished sentence that goes away on its own", () => {
    vi.useFakeTimers();
    const gone = vi.fn();
    render(<LoadingStrip title="x" snapshot={EMPTY_SNAPSHOT} finished="Done: 6 games" onGone={gone} lingerMs={1000} />);
    expect(screen.getAllByText("Done: 6 games").length).toBeGreaterThan(0);
    expect(screen.queryByRole("progressbar")).toBeNull();
    act(() => void vi.advanceTimersByTime(1100));
    expect(gone).toHaveBeenCalledTimes(1);
    vi.useRealTimers();
  });

  it("says it is still working after a long wait, and a scene without real numbers is this strip", () => {
    vi.useFakeTimers();
    render(<LiveLoader scene="library" title="Looking through your games" snapshot={EMPTY_SNAPSHOT} />);
    expect(document.querySelector(".live-loader")).toBeNull();
    expect(document.querySelector(".loading-strip")).not.toBeNull();
    act(() => void vi.advanceTimersByTime(9000));
    expect(screen.getByText(t("loader.stillWorking"))).toBeTruthy();
    vi.useRealTimers();
  });
});


describe("the shelf and the named package tiles", () => {
  const titles = (n: number, kind = "game") => Array.from({ length: n }, (_, i) => ({ id: `t${i}`, label: `Title ${i}`, kind }));

  it("puts each title found on the shelf once, keeps only the newest, and is empty until the first one", () => {
    expect(shelfBooks(EMPTY_SNAPSHOT)).toEqual([]);
    const books = shelfBooks(mergeProgress(EMPTY_SNAPSHOT, ev({ found: { games: 40 }, discovered: titles(40) })));
    expect(books).toHaveLength(14);
    expect(books[books.length - 1].id).toBe("t39");
    expect(new Set(books.map((b) => b.id)).size).toBe(14);
    expect(shelfBooks(mergeProgress(EMPTY_SNAPSHOT, ev({ discovered: [{ id: "u", label: "A", kind: "update" }, { id: "e", label: "B", kind: "extra" }] }))).map((b) => b.kind)).toEqual(["update", "extra"]);
    // A cover the engine sent is used; without one the book is a neutral spine with no initials.
    const cover = shelfBooks(mergeProgress(EMPTY_SNAPSHOT, ev({ discovered: [{ id: "c", label: "Cover", kind: "game", data: { cover: "data:image/png;base64,AA" } }] })));
    expect(cover[0].cover).toBe("data:image/png;base64,AA");
  });

  it("draws the library scene as books on a plank (no empty outlines, no zeros) and stays small however many are found", () => {
    const small = render(<LiveLoader scene="library" title="T" snapshot={mergeProgress(EMPTY_SNAPSHOT, ev({ found: { games: 3 }, discovered: titles(3) }))} />);
    expect(small.container.querySelectorAll(".ll-book")).toHaveLength(3);
    expect(small.container.querySelector(".ll-plank")).not.toBeNull();
    expect(small.container.querySelector(".ll-book-band")).not.toBeNull();
    expect(small.container.textContent).not.toMatch(/\b0\b/);
    small.unmount();
    const big = render(<LiveLoader scene="library" title="T" snapshot={mergeProgress(EMPTY_SNAPSHOT, ev({ found: { games: 800 }, discovered: titles(800) }))} />);
    expect(big.container.querySelectorAll(".ll-book")).toHaveLength(14);
  });

  it("names each package that has an answer, in the order the answers came, and settles it as a tick, an arrow or a dash", () => {
    const snapshot = mergeProgress(EMPTY_SNAPSHOT, ev({ done: 3, total: 12, found: { upToDate: 1, updates: 1, missing: 1 }, discovered: [{ id: "a", label: "Hekate", result: "current" }, { id: "b", label: "JKSV", result: "update" }, { id: "c", label: "DBI", result: "missing" }] }));
    expect(packageTiles(snapshot).map((p) => [p.label, p.state])).toEqual([["Hekate", "current"], ["JKSV", "update"], ["DBI", "missing"]]);
    const { container } = render(<LiveLoader scene="updates" title="T" snapshot={snapshot} />);
    expect([...container.querySelectorAll(".ll-pack")].map((el) => el.getAttribute("data-state"))).toEqual(["current", "update", "missing"]);
    expect(screen.getByText("JKSV")).toBeTruthy();
    expect(packageTiles(mergeProgress(EMPTY_SNAPSHOT, ev({ discovered: titles(30) })))).toEqual([]);
  });

  it("ends calmly: a finished loader is a check and the result, an error says nothing changed, a stopped one says it is safe; none of them move", () => {
    const snapshot = mergeProgress(EMPTY_SNAPSHOT, ev({ done: 4, total: 8, found: { games: 3 }, discovered: titles(3) }));
    for (const state of ["done", "error", "cancelled"] as const) {
      const view = render(<LiveLoader scene="library" title="T" snapshot={snapshot} state={state} />);
      const root = view.container.querySelector(".live-loader") as HTMLElement;
      expect(root.getAttribute("aria-busy")).toBe("false");
      expect(root.getAttribute("data-motion")).toBe("still");
      expect(screen.getAllByText(t(`loader.state.${state}` as Parameters<typeof t>[0])).length).toBeGreaterThan(0);
      expect(root.querySelector(".ll-state-badge")?.getAttribute("data-state")).toBe(state);
      view.unmount();
    }
    render(<LiveLoader scene="bar" title="T" snapshot={snapshot} state="done" stateText="Saved 3 games" />);
    expect(screen.getAllByText("Saved 3 games").length).toBeGreaterThan(0);
  });
});
