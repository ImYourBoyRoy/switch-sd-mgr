// @vitest-environment jsdom
// ./src/utils/pageTitle.test.ts
import { describe, expect, it } from "vitest";
import { renderHook } from "@testing-library/react";
import { t } from "../i18n";
import type { ActiveTab } from "../app-types";
import { TAB_LABELS, pageTitle, usePageTitle } from "./pageTitle";

describe("the window title", () => {
  it("names the screen and the one product name", () => {
    expect(pageTitle("games")).toBe("Games - Switch SD Manager");
    expect(pageTitle("homebrew")).toBe("Homebrew - Switch SD Manager");
    expect(pageTitle("boot")).toBe("Boot menu - Switch SD Manager");
    expect(pageTitle("system")).toBe("System software - Switch SD Manager");
    expect(pageTitle("mysd")).toBe("My SD - Switch SD Manager");
    expect(pageTitle("backups")).toBe("Backups - Switch SD Manager");
  });

  it("has a screen name for every screen, and every name is a real string", () => {
    for (const [tab, key] of Object.entries(TAB_LABELS)) {
      expect(t(key), tab).not.toBe(key);
      expect(pageTitle(tab as ActiveTab)).toContain(t("app.name"));
    }
    expect(Object.keys(TAB_LABELS)).toHaveLength(12);
  });

  it("follows the screen", () => {
    const { rerender } = renderHook(({ tab }: { tab: ActiveTab }) => usePageTitle(tab), { initialProps: { tab: "mysd" as ActiveTab } });
    expect(document.title).toBe("My SD - Switch SD Manager");
    rerender({ tab: "settings" });
    expect(document.title).toBe("Settings - Switch SD Manager");
  });

  it("uses one product name in the page file", async () => {
    const page = (await import("../../index.html?raw")).default;
    expect(page).toContain(`<title>${t("app.name")}</title>`);
  });
});
