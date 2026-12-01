// ./src/locales/copy.test.ts
/**
 * The words the contract bans, kept out by a test (docs/UX.md 8.3, docs/UX_AUDIT.md findings 12, 31, 44): no roadmap copy on a screen the person
 * uses ("coming next", "a later version"), no confirm button that does not name its object ("Do it", "Fix it"), no emoji, one product name.
 */
import { describe, expect, it } from "vitest";
import en from "./en.json";

const entries = Object.entries(en as Record<string, string>);

describe("the text of the app", () => {
  it("has no roadmap promises: nothing is 'coming next', 'coming soon' or 'in a later version'", () => {
    const banned = /coming (next|soon)|later version|future version|not built/i;
    expect(entries.filter(([, value]) => banned.test(value)).map(([key]) => key)).toEqual([]);
  });

  it("has no button that says 'Do it', 'Fix it' or a bare 'Remove it' (a confirm names its act and its object)", () => {
    const exact = new Set(["do it", "fix it", "remove it", "go", "ok"]);
    expect(entries.filter(([, value]) => exact.has(value.trim().toLowerCase())).map(([key]) => key)).toEqual([]);
  });

  it("uses 'Try again' for a retry only", () => {
    expect(entries.filter(([, value]) => value.trim() === "Try again").map(([key]) => key)).toEqual(["common.tryAgain"]);
    expect(en["queue.run"]).toBe("Run these jobs");
  });

  it("has no emoji", () => {
    expect(entries.filter(([, value]) => /\p{Extended_Pictographic}/u.test(value)).map(([key]) => key)).toEqual([]);
  });

  it("says the product name once, the same way", () => {
    expect(en["app.name"]).toBe("Switch SD Manager");
    expect(entries.filter(([, value]) => /Switch SD Card Updater/i.test(value)).map(([key]) => key)).toEqual([]);
  });
});
