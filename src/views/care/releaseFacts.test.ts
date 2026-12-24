import { describe, expect, it } from "vitest";
import type { CareApp } from "../../api/careTypes";
import { newestFacts, releaseDate, releasedFacts, sourceWord, startUpNewest } from "./releaseFacts";

const app = (latest: CareApp["latest"]): CareApp => ({ id: "x", name: "x", latest }) as unknown as CareApp;

describe("release dates", () => {
  it("writes a plain date as that day, whatever the time zone", () => {
    expect(releaseDate("2026-01-26")).toBe("26 Jan 2026");
    expect(releaseDate("2024-11-06")).toBe("6 Nov 2024");
  });

  it("writes an RFC 3339 time as a day", () => {
    expect(releaseDate("2026-02-03T09:14:00Z")).toBe("3 Feb 2026");
  });

  it("is null for nothing or for text that is not a date, never a raw string", () => {
    expect(releaseDate(null)).toBeNull();
    expect(releaseDate(undefined)).toBeNull();
    expect(releaseDate("  ")).toBeNull();
    expect(releaseDate("yesterday-ish")).toBeNull();
  });
});

describe("the online facts of a row", () => {
  it("says the newest version, its day and where it comes from", () => {
    expect(newestFacts(app({ version: "1.0.6", from: "github", updated: "2026-01-26" }))).toBe("Newest 1.0.6 · 26 Jan 2026 · GitHub");
    expect(newestFacts(app({ version: "2.5.4", from: "appstore", updated: "2026-02-03T09:14:00Z" }))).toBe("Newest 2.5.4 · 3 Feb 2026 · Homebrew App Store");
  });

  it("leaves out a day it does not have instead of guessing, and says nothing without a newest version", () => {
    expect(newestFacts(app({ version: "1.0.6", from: "github", updated: null }))).toBe("Newest 1.0.6 · GitHub");
    expect(newestFacts(app(null))).toBeNull();
  });

  it("says the quiet release day of an app that is up to date, only when the day is known", () => {
    expect(releasedFacts(app({ version: "3.9.0", from: "appstore", updated: "2024-11-06" }))).toBe("Released 6 Nov 2024 · Homebrew App Store");
    expect(releasedFacts(app({ version: "3.9.0", from: "appstore", updated: null }))).toBeNull();
    expect(releasedFacts(app(null))).toBeNull();
  });

  it("names the start-up files' newest version and their source", () => {
    expect(startUpNewest("1.12.2")).toBe("Newest 1.12.2 · GitHub");
    expect(startUpNewest(null)).toBeNull();
    expect(sourceWord("github")).toBe("GitHub");
  });
});
