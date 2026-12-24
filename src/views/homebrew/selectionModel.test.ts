import { describe, expect, it } from "vitest";
import type { CareApp, StartUpItem } from "../../api/careTypes";
import type { HomebrewRow } from "./homebrewModel";
import { NOTHING, actionsOf, barActions, hiddenCount, isSelectable, listState, pruned, rangeIds, selectableIds, summarize, toggled, withMany } from "./selectionModel";

const base = { left_alone: false, latest: { version: "2.0", from: "github", updated: null }, installed: { version: "1.0", read_from: "nro", path: null }, kind: "app" };
const row = (id: string, status: string, extra: Partial<CareApp> = {}): HomebrewRow => ({ kind: "app", app: { id, name: id, status, ...base, ...extra } as unknown as CareApp });
const startUp = (id: "atmosphere" | "hekate", status: string, left = false): HomebrewRow => ({ kind: "startup", id, item: { status, left_alone: left, installed: "1", latest: "2" } as unknown as StartUpItem });
const notOn = (id: string) => row(id, "not_installed", { installed: null });

describe("what a row can be part of", () => {
  it("lets an app that is behind be updated or removed, one that is not on the card be installed, and one that is up to date be reinstalled or removed", () => {
    expect(actionsOf(row("a", "behind"))).toEqual(["update", "remove"]);
    expect(actionsOf(notOn("b"))).toEqual(["install"]);
    expect(actionsOf(row("c", "current"))).toEqual(["reinstall", "remove"]);
  });

  it("offers a reinstall to an app whose version is unclear or unreadable, but only when a newest version is known", () => {
    expect(actionsOf(row("d", "different"))).toEqual(["reinstall", "remove"]);
    expect(actionsOf(row("e", "version_unknown", { kind: "module" }))).toEqual(["reinstall", "remove"]);
    expect(actionsOf(row("f", "version_unknown", { kind: "payload" }))).toEqual(["reinstall", "remove"]);
    expect(actionsOf(row("g", "latest_unknown", { latest: null }))).toEqual(["remove"]);
  });

  it("never offers a reinstall to an app that is newer than every list (that would go backwards)", () => {
    expect(actionsOf(row("h", "ahead"))).toEqual(["remove"]);
  });

  it("lets a left-alone app be removed but never updated or reinstalled", () => {
    expect(actionsOf(row("i", "behind", { left_alone: true }))).toEqual(["remove"]);
  });

  it("never chooses an app that is in no list, so what the person added by hand is never changed", () => {
    expect(actionsOf(row("file:switch/x.nro", "by_hand"))).toEqual([]);
    expect(isSelectable(row("file:switch/x.nro", "by_hand"))).toBe(false);
  });

  it("lets the start-up files be updated only: never removed, never part of a bulk install, nothing when left alone", () => {
    expect(actionsOf(startUp("atmosphere", "behind"))).toEqual(["update"]);
    expect(actionsOf(startUp("hekate", "not_on_card"))).toEqual([]);
    expect(actionsOf(startUp("hekate", "current"))).toEqual([]);
    expect(actionsOf(startUp("atmosphere", "behind", true))).toEqual([]);
  });

  it("lists the ids that can be chosen, in the order the rows are given", () => {
    expect(selectableIds([row("a", "behind"), startUp("hekate", "current"), notOn("b"), row("x", "by_hand")])).toEqual(["a", "b"]);
  });
});

describe("choosing", () => {
  it("toggles one id and leaves the original set alone", () => {
    const one = toggled(NOTHING, "a");
    expect([...one]).toEqual(["a"]);
    expect(NOTHING.size).toBe(0);
    expect(toggled(one, "a").size).toBe(0);
  });

  it("chooses and unchooses a whole list at once, and says none, some or all (the header checkbox)", () => {
    const ids = ["a", "b", "c"];
    expect(listState(ids, NOTHING)).toBe("none");
    const some = toggled(NOTHING, "b");
    expect(listState(ids, some)).toBe("some");
    const all = withMany(some, ids, true);
    expect(listState(ids, all)).toBe("all");
    expect(listState(ids, withMany(all, ids, false))).toBe("none");
    expect(listState([], all)).toBe("none");
  });

  it("covers a run from the last box to this one, either way round, and just the one when the last one is not on screen", () => {
    const order = ["a", "b", "c", "d", "e"];
    expect(rangeIds(order, "b", "d")).toEqual(["b", "c", "d"]);
    expect(rangeIds(order, "d", "b")).toEqual(["b", "c", "d"]);
    expect(rangeIds(order, null, "c")).toEqual(["c"]);
    expect(rangeIds(order, "zz", "c")).toEqual(["c"]);
  });

  it("keeps what is still listed after the card is read again and drops the rest, returning the same set when nothing was dropped", () => {
    const chosen = withMany(NOTHING, ["a", "b", "gone"], true);
    const after = pruned(chosen, ["a", "b", "c"]);
    expect([...after].sort()).toEqual(["a", "b"]);
    expect(pruned(after, ["a", "b", "c"])).toBe(after);
  });

  it("counts the chosen things that are not on screen, so the bar can say so", () => {
    expect(hiddenCount(new Set(["a", "b", "c"]), ["a", "x"])).toBe(2);
    expect(hiddenCount(NOTHING, ["a"])).toBe(0);
  });
});

describe("what the bar offers for a choice", () => {
  const rows = [row("u1", "behind"), row("u2", "behind"), notOn("n1"), notOn("n2"), notOn("n3"), row("c1", "current"), row("d1", "different"), row("h1", "ahead"), row("k1", "behind", { left_alone: true }), startUp("atmosphere", "behind")];
  const choose = (...ids: string[]) => new Set(ids);

  it("shows nothing for nothing chosen", () => {
    expect(barActions(summarize(rows, NOTHING))).toEqual([]);
    expect(summarize(rows, NOTHING).count).toBe(0);
  });

  it("shows only Install when only things that are not on the card are chosen, and it is the filled one", () => {
    const actions = barActions(summarize(rows, choose("n1", "n2", "n3")));
    expect(actions.map((a) => [a.action, a.count, a.primary])).toEqual([["install", 3, true]]);
  });

  it("shows Update and Remove for things that are behind: Update is the filled one, Remove never is", () => {
    const actions = barActions(summarize(rows, choose("u1", "u2")));
    expect(actions.map((a) => [a.action, a.count, a.primary])).toEqual([["update", 2, true], ["remove", 2, false]]);
  });

  it("shows each action that applies to a mixed choice, with its own count, and sends each its own ids", () => {
    const summary = summarize(rows, choose("u1", "n1", "n2", "c1", "d1", "h1", "k1", "atmosphere"));
    expect(summary.count).toBe(8);
    const actions = barActions(summary);
    expect(actions.map((a) => [a.action, a.count])).toEqual([["update", 2], ["install", 2], ["reinstall", 2], ["remove", 5]]);
    expect(actions.find((a) => a.action === "update")?.ids).toEqual(["u1", "atmosphere"]);
    expect(actions.find((a) => a.action === "reinstall")?.ids).toEqual(["c1", "d1"]);
    expect(actions.find((a) => a.action === "remove")?.ids).toEqual(["u1", "c1", "d1", "h1", "k1"]);
    expect(actions.filter((a) => a.primary).map((a) => a.action)).toEqual(["update"]);
  });

  it("makes Install the filled one when there is no Update, and Reinstall when there is neither", () => {
    expect(barActions(summarize(rows, choose("n1", "c1"))).find((a) => a.primary)?.action).toBe("install");
    expect(barActions(summarize(rows, choose("c1", "h1"))).find((a) => a.primary)?.action).toBe("reinstall");
    expect(barActions(summarize(rows, choose("h1"))).some((a) => a.primary)).toBe(false);
  });

  it("ignores an id that is not listed (or cannot be chosen)", () => {
    expect(summarize(rows, choose("nope")).count).toBe(0);
  });
});
