// ./src/views/games/addWhereModel.test.ts
/** The decision of the "Where from" step: which one button is the next step, which folders need a look, and when what was found is old. */
import { describe, expect, it } from "vitest";
import type { LibraryFolder } from "../../api/types";
import { STALE_AFTER_SECONDS, whereState } from "./addWhereModel";

const NOW = 2_000_000_000;
const folder = (label: string, patch: Partial<LibraryFolder> = {}): LibraryFolder => ({
  id: label,
  label,
  path: `/games/${label}`,
  purpose: "games",
  enabled: true,
  priority: 1,
  state: "ready",
  reachable: true,
  lastScan: NOW - 7200,
  counts: { files: 10, games: 5, updates: 2, extras: 3, damaged: 0 },
  ...patch,
});
const never = (label: string) => folder(label, { state: "not_scanned", lastScan: null, counts: { files: 0, games: 0, updates: 0, extras: 0, damaged: 0 } });

describe("whereState", () => {
  it("no game folders: no next step here (the library is where to add one)", () => {
    expect(whereState([], false, NOW)).toMatchObject({ kind: "no_folders", primary: null, secondary: null });
    expect(whereState([folder("Firmware", { purpose: "firmware", state: "not_scanned_here" })], true, NOW).kind).toBe("no_folders");
  });

  it("everything looked through: choose is the primary, look again the quiet one", () => {
    expect(whereState([folder("A"), folder("B")], true, NOW)).toMatchObject({ kind: "ready", primary: "choose", secondary: "look", stale: false });
  });

  it("a folder never looked through: look is the primary and names that folder; choosing what is ready is the quiet one", () => {
    const state = whereState([folder("A"), never("B")], true, NOW);
    expect(state).toMatchObject({ kind: "needs_look", primary: "look", secondary: "choose" });
    expect(state.needing.map((f) => f.label)).toEqual(["B"]);
  });

  it("nothing in the saved index yet: the first look is the only step", () => {
    expect(whereState([never("A"), never("B")], false, NOW)).toMatchObject({ kind: "first_look", primary: "look", secondary: null });
    expect(whereState([folder("A", { counts: { files: 0, games: 0, updates: 0, extras: 0, damaged: 0 } })], false, NOW).primary).toBe("look");
  });

  it("a paused or unreachable folder is never asked to be looked through", () => {
    const state = whereState([folder("A"), folder("Paused", { enabled: false, state: "paused" }), folder("Away", { state: "unreachable", reachable: false })], true, NOW);
    expect(state).toMatchObject({ kind: "ready", primary: "choose" });
    expect(state.needing).toHaveLength(0);
    expect(state.usable.map((f) => f.label)).toEqual(["A"]);
    // Even one that was never looked through, when it cannot be reached.
    expect(whereState([folder("A"), { ...never("Away"), state: "unreachable", reachable: false }], true, NOW).kind).toBe("ready");
  });

  it("no usable folder: nothing to look through; choosing is offered only when something was found before", () => {
    const paused = [folder("A", { enabled: false, state: "paused" })];
    expect(whereState(paused, true, NOW)).toMatchObject({ kind: "unusable", primary: "choose", secondary: null });
    expect(whereState(paused, false, NOW)).toMatchObject({ kind: "unusable", primary: null, secondary: null });
  });

  it("an old look-through is stale; the oldest of the ready folders decides", () => {
    const old = NOW - STALE_AFTER_SECONDS - 60;
    expect(whereState([folder("A", { lastScan: old }), folder("B")], true, NOW)).toMatchObject({ stale: true, oldest: old });
    expect(whereState([folder("A", { lastScan: NOW - STALE_AFTER_SECONDS + 60 })], true, NOW).stale).toBe(false);
    expect(whereState([folder("A", { lastScan: null })], true, NOW)).toMatchObject({ stale: false, oldest: null });
  });
});
