// ./src/api/mockLoading.test.ts
import { describe, expect, it } from "vitest";
import { cardBeats, libraryBeats, play, updateBeats } from "./mockLoading";
import type { Narration } from "./mockLoading";
import { createMockApi } from "./mockApi";
import type { JobProgress } from "./types";

function narration(paced: boolean) {
  const events: JobProgress[] = [];
  const n: Narration = { emit: (p) => events.push(p), step: async () => undefined, paced };
  return { events, n };
}

describe("the mock engine's scripted scans", () => {
  it("plays one event per beat when paced, with absolute counts that only grow and a total that is known", async () => {
    const { events, n } = narration(true);
    await play("health:read", cardBeats(), n);
    expect(events.length).toBe(cardBeats().length);
    expect(events.every((e) => e.total === events.length && e.stage === "health:read")).toBe(true);
    expect(events.map((e) => e.done)).toEqual(events.map((_, i) => i + 1));
    const games = events.map((e) => e.found?.games ?? 0);
    expect([...games]).toEqual([...games].sort((a, b) => a - b));
    expect(Object.keys(events[events.length - 1].found ?? {}).sort()).toEqual(["emummc", "games", "homebrew", "other", "saves"]);
  });

  it("emits just the finished state when unpaced, so tests never wait", async () => {
    const { events, n } = narration(false);
    await play("games:list", libraryBeats(), n);
    expect(events).toHaveLength(1);
    expect(events[0].done).toBe(events[0].total);
    expect(events[0].discovered?.length).toBe(libraryBeats().length);
  });

  it("settles every checked package as up to date, update or not installed", () => {
    const results = updateBeats().flatMap((b) => b.discovered ?? []).map((d) => d.result);
    expect(new Set(results)).toEqual(new Set(["current", "update", "missing"]));
  });

  it("is heard through subscribeProgress while the mock reads a card, and not after unsubscribing", async () => {
    const api = createMockApi({ delayMs: 0 });
    const heard: JobProgress[] = [];
    const stop = api.subscribeProgress?.((p) => heard.push(p));
    await api.cardHealth("card-test");
    await api.listGames("card-test");
    const stages = heard.map((p) => p.stage);
    // The health check reports itself, then the games read reports its stages: the console's list, each name, the remembered names.
    expect(stages[0]).toBe("health:read");
    expect(stages.slice(1, 3)).toEqual(["read", "metadata"]);
    expect(stages[stages.length - 1]).toBe("remembered");
    const count = heard.length;
    stop?.();
    await api.planUpdates("card-test");
    expect(heard).toHaveLength(count);
  });

  it("reports a library scan to its own callback with counts and titles", async () => {
    const api = createMockApi({ delayMs: 0 });
    const seen: JobProgress[] = [];
    await api.scanLibrary("card-test", (p) => seen.push(p));
    expect(seen.length).toBeGreaterThan(0);
    expect(seen[seen.length - 1].found?.games).toBeGreaterThan(0);
  });
});
