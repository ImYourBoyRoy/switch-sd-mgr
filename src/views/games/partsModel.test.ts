// ./src/views/games/partsModel.test.ts
import { describe, expect, it } from "vitest";
import { buildGameWith99Extras, buildGameWithExtras } from "../../api/mockData";
import { extraRows, filterExtras, installedIds, sortExtras, summariseExtras } from "./partsModel";

describe("the extras of a game", () => {
  const six = extraRows(buildGameWithExtras().parts);
  const many = extraRows(buildGameWith99Extras().parts);

  it("is one row per extra, with its number, and a stand-in only when no name is known", () => {
    expect(six).toHaveLength(6);
    expect(six.map((r) => r.number)).toEqual([1, 2, 3, 4, 5, 6]);
    expect(six[0].label).toBe("Mountain Tracks Pack");
    expect(six[2].label).toBe("Extra 3 (…5003)");
    expect(six.some((r) => /extra pack|unnamed/i.test(r.label))).toBe(false);
    expect(six[4].archived).toBe(true);
  });

  it("keeps 99 distinct extras with distinct ids", () => {
    expect(many).toHaveLength(99);
    expect(new Set(many.map((r) => r.part.titleId)).size).toBe(99);
    expect(summariseExtras(many)).toMatchObject({ count: 99, archived: 3, installed: 96 });
  });

  it("searches by name, number or any part of the id, and filters by state", () => {
    expect(filterExtras(six, "beach", "all").map((r) => r.number)).toEqual([2]);
    expect(filterExtras(six, "extra 3", "all").map((r) => r.number)).toEqual([3]);
    expect(filterExtras(six, "5003", "all").map((r) => r.number)).toEqual([3]);
    expect(filterExtras(six, "", "archived").map((r) => r.number)).toEqual([5]);
    expect(filterExtras(six, "", "installed")).toHaveLength(5);
    expect(filterExtras(many, "99", "all").map((r) => r.number)).toContain(99);
    expect(filterExtras(six, "nothing like this", "all")).toEqual([]);
  });

  it("sorts by number, by name (named first, then the unnamed by number) and by size (largest first)", () => {
    expect(sortExtras(six, "name").map((r) => r.number)).toEqual([2, 4, 1, 6, 3, 5]);
    expect(sortExtras(six, "size").map((r) => r.number)[0]).toBe(1);
    expect(sortExtras([...six].reverse(), "number").map((r) => r.number)).toEqual([1, 2, 3, 4, 5, 6]);
  });

  it("removes all extras means the ones that have files; an archived leftover is its own thing", () => {
    expect(installedIds(six)).toHaveLength(5);
    expect(installedIds(six)).not.toContain(six[4].part.titleId);
    expect(summariseExtras(six).sizeBytes).toBe(six.filter((r) => !r.archived).reduce((n, r) => n + r.part.sizeBytes, 0));
  });
});
