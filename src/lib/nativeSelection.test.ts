// ./src/lib/nativeSelection.test.ts
import { describe, expect, it } from "vitest";
import { PAGE_ROWS, allSelectable, clickSelection, isNavKey, moveFocus, pruneChoice, rangeBetween } from "./nativeSelection";

const ids = ["a", "b", "c", "d", "e", "f"];

describe("ranges", () => {
  it("covers the run from one row to another, both included, whichever way round", () => {
    expect(rangeBetween(ids, "b", "d")).toEqual(["b", "c", "d"]);
    expect(rangeBetween(ids, "e", "c")).toEqual(["c", "d", "e"]);
    expect(rangeBetween(ids, "c", "c")).toEqual(["c"]);
  });

  it("gives just the clicked row when nothing was touched yet, and nothing for a row that is not listed", () => {
    expect(rangeBetween(ids, null, "c")).toEqual(["c"]);
    expect(rangeBetween(ids, "zz", "c")).toEqual(["c"]);
    expect(rangeBetween(ids, "a", "zz")).toEqual([]);
  });
});

describe("clicks", () => {
  const none = new Set<string>();
  it("a Ctrl-click (or a click while choosing) flips one row and makes it the start of the next run", () => {
    const first = clickSelection({ ids, selected: none, anchor: null, id: "b", mods: { shift: false, toggle: true } });
    expect([...first.selected]).toEqual(["b"]);
    expect(first.anchor).toBe("b");
    const second = clickSelection({ ids, selected: first.selected, anchor: first.anchor, id: "b", mods: { shift: false, toggle: true } });
    expect([...second.selected]).toEqual([]);
  });

  it("a Shift-click adds the run from the last row touched and never takes a row away", () => {
    const start = clickSelection({ ids, selected: none, anchor: null, id: "b", mods: { shift: false, toggle: true } });
    const run = clickSelection({ ids, selected: new Set([...start.selected, "f"]), anchor: start.anchor, id: "d", mods: { shift: true, toggle: false } });
    expect([...run.selected].sort()).toEqual(["b", "c", "d", "f"]);
    expect(run.anchor).toBe("b");
  });

  it("never chooses a row that cannot be chosen, and a run steps over such rows", () => {
    const canSelect = (id: string) => id !== "c";
    expect([...clickSelection({ ids, selected: none, anchor: null, id: "c", mods: { shift: false, toggle: true }, canSelect }).selected]).toEqual([]);
    const run = clickSelection({ ids, selected: none, anchor: "b", id: "d", mods: { shift: true, toggle: false }, canSelect });
    expect([...run.selected]).toEqual(["b", "d"]);
  });

  it("Ctrl+A covers every row that can be chosen, in reading order", () => {
    expect(allSelectable(ids)).toEqual(ids);
    expect(allSelectable(ids, (id) => id !== "a" && id !== "f")).toEqual(["b", "c", "d", "e"]);
  });

  it("drops the rows that are no longer listed from a choice (the same set when nothing was dropped)", () => {
    const choice = new Set(["a", "x"]);
    expect([...pruneChoice(choice, ids)]).toEqual(["a"]);
    const kept = new Set(["a"]);
    expect(pruneChoice(kept, ids)).toBe(kept);
  });
});

describe("moving the focus", () => {
  it("moves one row with Up and Down and stays put at the ends", () => {
    expect(moveFocus(ids, "c", "ArrowDown")).toBe("d");
    expect(moveFocus(ids, "c", "ArrowUp")).toBe("b");
    expect(moveFocus(ids, "f", "ArrowDown")).toBe("f");
    expect(moveFocus(ids, "a", "ArrowUp")).toBe("a");
  });

  it("jumps with Home, End, PageUp and PageDown", () => {
    expect(moveFocus(ids, "c", "Home")).toBe("a");
    expect(moveFocus(ids, "c", "End")).toBe("f");
    const many = Array.from({ length: 40 }, (_, i) => `r${i}`);
    expect(moveFocus(many, "r3", "PageDown")).toBe(`r${3 + PAGE_ROWS}`);
    expect(moveFocus(many, "r3", "PageUp")).toBe("r0");
    expect(moveFocus(many, "r38", "PageDown")).toBe("r39");
  });

  it("lands on the first row when nothing is focused yet, and on the last for End", () => {
    expect(moveFocus(ids, null, "ArrowDown")).toBe("a");
    expect(moveFocus(ids, null, "End")).toBe("f");
    expect(moveFocus([], "a", "ArrowDown")).toBeNull();
  });

  it("leaves Left and Right alone in a list, and uses them in a grid where Up and Down skip a whole row", () => {
    expect(moveFocus(ids, "c", "ArrowRight")).toBeNull();
    expect(moveFocus(ids, "c", "ArrowLeft", 1)).toBeNull();
    expect(moveFocus(ids, "c", "ArrowRight", 3)).toBe("d");
    expect(moveFocus(ids, "c", "ArrowLeft", 3)).toBe("b");
    expect(moveFocus(ids, "a", "ArrowDown", 3)).toBe("d");
    expect(moveFocus(ids, "e", "ArrowDown", 3)).toBe("e");
    expect(moveFocus(ids, "e", "ArrowUp", 3)).toBe("b");
  });

  it("names the keys it handles", () => {
    expect(isNavKey("ArrowDown")).toBe(true);
    expect(isNavKey("Enter")).toBe(false);
  });
});
