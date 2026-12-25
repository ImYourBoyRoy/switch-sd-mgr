// @vitest-environment jsdom
// ./src/hooks/useScreenDirection.test.ts
/** Which way a new screen travels in: the sidebar order decides, and an unknown or repeated screen keeps the last direction. */
import { describe, expect, it } from "vitest";
import { renderHook } from "@testing-library/react";
import { SCREEN_ORDER, screenDirection, useScreenDirection } from "./useScreenDirection";
import { MAIN_NAV, CARE_NAV } from "../views/games/GamesShell";

describe("screenDirection", () => {
  it("goes down the list when the new screen is lower in the sidebar, and up when it is higher", () => {
    expect(screenDirection("mysd", "homebrew")).toBe("down");
    expect(screenDirection("backups", "boot")).toBe("up");
    expect(screenDirection("help", "settings")).toBe("up");
    expect(screenDirection("games", "settings")).toBe("down");
  });

  it("keeps the last direction for the same or an unknown screen", () => {
    expect(screenDirection("mysd", "mysd", "up")).toBe("up");
    expect(screenDirection("mysd", "nowhere", "up")).toBe("up");
  });

  it("knows every screen of the sidebar, in the order the sidebar lists them", () => {
    const listed = [...MAIN_NAV, ...CARE_NAV.items].map((entry) => entry.id as string);
    expect(SCREEN_ORDER.filter((id) => listed.includes(id))).toEqual(listed);
    for (const id of ["queue", "settings", "help"]) expect(SCREEN_ORDER).toContain(id);
  });
});

describe("useScreenDirection", () => {
  it("is already right in the render that shows the new screen", () => {
    const { result, rerender } = renderHook(({ screen }) => useScreenDirection(screen), { initialProps: { screen: "backups" } });
    expect(result.current).toBe("down");
    rerender({ screen: "homebrew" });
    expect(result.current).toBe("up");
    rerender({ screen: "clone" });
    expect(result.current).toBe("down");
  });
});
