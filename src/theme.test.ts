// @vitest-environment jsdom
// ./src/theme.test.ts
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { applyTheme, readThemeChoice, resolveTheme, saveThemeChoice } from "./theme";

function mockSystem(dark: boolean) {
  window.matchMedia = vi.fn().mockImplementation((query: string) => ({ matches: dark && query.includes("dark"), media: query, addEventListener: () => undefined, removeEventListener: () => undefined })) as unknown as typeof window.matchMedia;
}

beforeEach(() => {
  window.localStorage.clear();
  delete document.documentElement.dataset.theme;
});
afterEach(() => vi.restoreAllMocks());

describe("theme", () => {
  it("follows the computer by default", () => {
    mockSystem(true);
    expect(readThemeChoice()).toBe("system");
    expect(applyTheme(readThemeChoice())).toBe("dark");
    expect(document.documentElement.dataset.theme).toBe("dark");
    mockSystem(false);
    expect(resolveTheme("system")).toBe("light");
  });

  it("an explicit choice wins over the computer and is remembered", () => {
    mockSystem(true);
    saveThemeChoice("light");
    expect(readThemeChoice()).toBe("light");
    expect(applyTheme("light")).toBe("light");
    expect(document.documentElement.dataset.theme).toBe("light");
  });

  it("ignores a stored value it does not know", () => {
    window.localStorage.setItem("ssm.theme", "sepia");
    expect(readThemeChoice()).toBe("system");
  });
});
