// ./src/api/format.test.ts
/** The clock and the "about N minutes left" guess of the long jobs: honest, never early, never wild. */
import { describe, expect, it } from "vitest";
import { clock, minutesLeft } from "./format";

describe("clock", () => {
  it("writes how long something has run", () => {
    expect(clock(0)).toBe("0:00");
    expect(clock(42)).toBe("0:42");
    expect(clock(192)).toBe("3:12");
    expect(clock(3909)).toBe("1:05:09");
    expect(clock(-5)).toBe("0:00");
  });
});

describe("minutesLeft", () => {
  it("makes no guess before the numbers can be trusted", () => {
    expect(minutesLeft(10, 0.5)).toBeNull(); // only ten seconds in
    expect(minutesLeft(60, 0.01)).toBeNull(); // not even 3 percent
    expect(minutesLeft(60, null)).toBeNull(); // the engine gave no counts
    expect(minutesLeft(60, 1)).toBeNull(); // finished
  });

  it("rounds up to whole minutes and says 0 when less than a minute is left", () => {
    // Ten minutes in and a quarter done: thirty minutes left at that speed.
    expect(minutesLeft(600, 0.25)).toBe(30);
    // Two minutes in and half done: two minutes left.
    expect(minutesLeft(120, 0.5)).toBe(2);
    // 61 seconds left rounds up to 2, not down to 1.
    expect(minutesLeft(61 * 9, 0.9)).toBe(2);
    expect(minutesLeft(30, 0.9)).toBe(0);
  });
});
