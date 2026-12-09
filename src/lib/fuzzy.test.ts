// ./src/lib/fuzzy.test.ts
import { describe, expect, it } from "vitest";
import { fuzzyScore, normalize, rank, tokenize } from "./fuzzy";

describe("the fuzzy matcher", () => {
  it("lower-cases and folds accents, and leaves plain text alone", () => {
    expect(normalize("Backups")).toBe("backups");
    expect(normalize("Música")).toBe("musica");
  });

  it("matches letters in order, and not out of order", () => {
    expect(fuzzyScore("bkp", "backups")).not.toBeNull();
    expect(fuzzyScore("pkb", "backups")).toBeNull();
    expect(fuzzyScore("", "anything")).toBe(0);
  });

  it("puts the start of a name before the middle, and a short name before a long one", () => {
    expect(fuzzyScore("ba", "backups")!).toBeGreaterThan(
      fuzzyScore("ba", "card health backups")!,
    );
    expect(fuzzyScore("go", "go to games")!).toBeGreaterThan(
      fuzzyScore("go", "go to games and everything else")!,
    );
  });

  it("needs every word of a query, and ranks by the best field", () => {
    const items = [
      { title: "go to backups", words: "restore copy saved" },
      { title: "go to boot menu", words: "hekate payload" },
      { title: "go to settings", words: "colours theme" },
    ];
    const fields = (item: (typeof items)[number]) => [
      { text: item.title, weight: 1, fuzzy: true },
      { text: item.words, weight: 0.6, fuzzy: false },
    ];
    expect(
      rank(items, tokenize("go back"), fields, 5).items.map((i) => i.title),
    ).toEqual(["go to backups"]);
    expect(
      rank(items, tokenize("theme"), fields, 5).items.map((i) => i.title),
    ).toEqual(["go to settings"]);
    expect(rank(items, tokenize("zzz"), fields, 5).total).toBe(0);
    expect(rank(items, tokenize("go"), fields, 2).items).toHaveLength(2);
  });
});
