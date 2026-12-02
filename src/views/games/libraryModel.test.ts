// ./src/views/games/libraryModel.test.ts
/** The list model: group headers, the windowing math over 2,000 games, the sticky header, versions in words and the choices of the Add step. */
import { describe, expect, it } from "vitest";
import { t } from "../../i18n";
import type { LibraryGame } from "../../api/types";
import { LIBRARY_HEADER_REM, LIBRARY_ROW_REM, baseText, buildEntries, chosenItems, extrasText, groupTitle, isAddable, layoutOf, stickyHeader, summaryText, toggledPart, ticked, updateText, visibleRange, visibleTags } from "./libraryModel";

const game = (id: string, group: string, extra: Partial<LibraryGame> = {}): LibraryGame => ({ id, label: `Game ${id}`, nameSource: "control", publisher: "Maker", extras: { have: 0, known: 0 }, sizeBytes: 1, folders: ["F"], files: 1, tags: ["complete"], group, ...extra });

describe("headers and layout", () => {
  const rows = ["A", "A", "B", "B", "B", "C"].map((g, i) => game(String(i), g));
  const groups = [{ key: "A", count: 2, start: 0 }, { key: "B", count: 3, start: 2 }, { key: "C", count: 1, start: 5 }];

  it("puts a header in wherever the group changes, with the group's count, and none for no groups", () => {
    const entries = buildEntries(rows, "letter", groups);
    expect(entries.map((e) => (e.kind === "header" ? `#${e.key}:${e.count}` : e.game.id))).toEqual(["#A:2", "0", "1", "#B:3", "2", "3", "4", "#C:1", "5"]);
    expect(buildEntries(rows, "none", []).every((e) => e.kind === "row")).toBe(true);
  });

  it("lays rows and headers out at their own heights and finds what is on screen by binary search", () => {
    const entries = buildEntries(rows, "letter", groups);
    const layout = layoutOf(entries, 68, 36);
    expect(layout.total).toBe(6 * 68 + 3 * 36);
    expect(layout.offsets[1]).toBe(36);
    expect(visibleRange(layout, 0, 100, 0)).toEqual({ start: 0, end: 2 });
    expect(visibleRange(layout, 0, 105, 0)).toEqual({ start: 0, end: 3 });
    expect(stickyHeader(entries, layout, 0)).toEqual({ key: "A", count: 2 });
    expect(stickyHeader(entries, layout, 36 + 2 * 68 + 10)).toEqual({ key: "B", count: 3 });
  });

  it("draws a few dozen entries of 2,000 games wherever the person scrolls", () => {
    const many = Array.from({ length: 2000 }, (_, i) => game(String(i), String.fromCharCode(65 + (i % 26))));
    const entries = buildEntries(many, "letter", [{ key: "A", count: 77, start: 0 }]);
    const layout = layoutOf(entries, LIBRARY_ROW_REM * 16, LIBRARY_HEADER_REM * 16);
    for (const top of [0, 5000, layout.total / 2, layout.total - 640]) {
      const { start, end } = visibleRange(layout, top, 640);
      expect(end - start).toBeLessThan(30);
      expect(end).toBeGreaterThan(start);
    }
    const last = visibleRange(layout, layout.total, 640);
    expect(last.end).toBe(entries.length);
  });
});

describe("words", () => {
  it("says a version the way the game does, else in plain words", () => {
    expect(baseText(undefined)).toBe(t("library.none"));
    expect(baseText({ version: 0 })).toBe(t("library.version.original"));
    expect(baseText({ version: 0, display: "1.0.7" })).toBe("1.0.7");
    expect(updateText({ version: 131072, release: 2 })).toBe(t("library.version.release", { n: 2 }));
    expect(updateText({ version: 131072, release: 2, display: "1.1.8" })).toBe("1.1.8");
    expect(extrasText({ extras: { have: 3, known: 5 } })).toBe(t("library.extras.of", { have: 3, known: 5 }));
    expect(extrasText({ extras: { have: 0, known: 0 } })).toBe(t("library.none"));
  });

  it("writes one line of only what the game has", () => {
    expect(summaryText({ base: { version: 0, display: "1.0" }, update: undefined, extras: { have: 0, known: 0 } })).toBe("1.0");
    expect(summaryText({ base: { version: 0, display: "1.0" }, update: { version: 65536, release: 1 }, extras: { have: 2, known: 3 } })).toBe(`1.0 · ${t("library.row.update", { version: t("library.version.release", { n: 1 }) })} · ${t("library.row.extras", { have: 2, known: 3 })}`);
  });

  it("names letters, folders and statuses for the group headers", () => {
    expect(groupTitle("letter", "A")).toBe("A");
    expect(groupTitle("letter", "#")).toBe(t("library.group.other"));
    expect(groupTitle("folder", "Switch")).toBe("Switch");
    expect(groupTitle("status", "needs_attention")).toBe(t("library.group.status.needs_attention"));
  });

  it("shows at most two tags, the problems first in the library and what adding does in the Add step", () => {
    const g = game("1", "A", { tags: ["complete", "not_on_card", "damaged", "new_to_card", "update_ready"] });
    expect(visibleTags(g, "library")).toEqual(["damaged"]);
    // Nothing wrong: one calm word, where it stands against the card, else that it has everything.
    expect(visibleTags(game("2", "A", { tags: ["complete", "not_on_card"] }), "library")).toEqual(["not_on_card"]);
    expect(visibleTags(game("3", "A", { tags: ["complete"] }), "library")).toEqual(["complete"]);
    expect(visibleTags(g, "add")).toEqual(["damaged", "new_to_card"]);
  });
});

describe("choosing games and parts", () => {
  const card = (extra: Partial<NonNullable<LibraryGame["card"]>>): LibraryGame["card"] => ({ onCard: false, extras: 0, newToCard: false, updateReady: false, extrasToAdd: 0, libraryMissingUpdate: false, extrasOnlyOnCard: 0, addTitleIds: [], addBytes: 0, ...extra });

  it("offers a game only when it brings something and nothing stops it", () => {
    expect(isAddable(game("1", "A"))).toBe(false);
    expect(isAddable(game("1", "A", { card: card({ newToCard: true }) }))).toBe(true);
    expect(isAddable(game("1", "A", { card: card({ extrasToAdd: 2, onCard: true }) }))).toBe(true);
    expect(isAddable(game("1", "A", { card: card({ newToCard: true, cantAdd: "damaged" }) }))).toBe(false);
  });

  it("starts an explicit choice from nothing for a game that was not chosen, and goes back to the default when the parts match it", () => {
    const defaults = ["base", "update"];
    expect(toggledPart(defaults, undefined, "update")).toEqual({ mode: "parts", titleIds: new Set(["update"]) });
    const one = toggledPart(defaults, { mode: "default" }, "update");
    expect(one).toEqual({ mode: "parts", titleIds: new Set(["base"]) });
    expect(toggledPart(defaults, one ?? undefined, "update")).toEqual({ mode: "default" });
    expect(toggledPart(["base"], { mode: "default" }, "base")).toBeNull();
  });

  it("ticks nothing for a game that is not chosen, the defaults for a default choice and exactly the parts otherwise", () => {
    const parts = [{ titleId: "a" }, { titleId: "b" }] as never;
    const defaults = new Set(["a"]);
    expect([...ticked(parts, defaults, undefined)]).toEqual([]);
    expect([...ticked(parts, defaults, { mode: "default" })]).toEqual(["a"]);
    expect([...ticked(parts, defaults, { mode: "parts", titleIds: new Set(["b"]) })]).toEqual(["b"]);
  });

  it("hands the engine the games with their parts only when the parts were picked", () => {
    const choices = new Map([["g1", { mode: "default" } as const], ["g2", { mode: "parts", titleIds: new Set(["y", "x"]) } as const]]);
    expect(chosenItems(choices)).toEqual([{ applicationId: "g1" }, { applicationId: "g2", titleIds: ["x", "y"] }]);
  });
});
