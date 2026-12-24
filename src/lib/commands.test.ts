// ./src/lib/commands.test.ts
import { describe, expect, it, vi } from "vitest";
import { MemoryStick, Settings } from "lucide-react";
import type { CardInfo } from "../api/types";
import type { NavEntry } from "../views/games/GamesShell";
import { buildCommands, type CommandContext } from "./commands";
import { registerPageRefresh } from "./nativeRefresh";

const card = (id: string, label: string): CardInfo =>
  ({
    id,
    label,
    role: "switch",
    sizeBytes: 1,
    freeBytes: 1,
    health: "ok",
    writable: true,
  }) as unknown as CardInfo;
const nav: NavEntry[] = [
  { id: "mysd", label: "nav.mysd", icon: MemoryStick },
  { id: "queue", label: "nav.queue", icon: MemoryStick },
  { id: "settings", label: "nav.settings", icon: Settings },
];
const context = (over: Partial<CommandContext> = {}): CommandContext => ({
  navEntries: nav,
  activeTab: "mysd",
  goTo: vi.fn(),
  waiting: 0,
  cards: [card("a", "SWITCHTEST"), card("b", "SWITCH SD")],
  cardId: "a",
  selectCard: vi.fn(),
  refreshCards: vi.fn(),
  themeChoice: "system",
  setThemeChoice: vi.fn(),
  openHelp: vi.fn(),
  openPalette: vi.fn(),
  ...over,
});

describe("the palette's commands", () => {
  it("only move around or change the look: every id is a screen, a card choice, a colour, help or the palette itself", () => {
    for (const command of buildCommands(context()))
      expect(command.id, command.id).toMatch(
        /^(go|card|look|help|palette|search|page)\./,
      );
  });

  it("offers a screen per sidebar entry, hides the Waiting list until something waits, and says where you are", () => {
    const commands = buildCommands(context());
    expect(commands.find((c) => c.id === "go.mysd")?.detail).toBe(
      "You are here",
    );
    expect(commands.find((c) => c.id === "go.queue")?.enabled).toBe(false);
    expect(
      buildCommands(context({ waiting: 2 })).find((c) => c.id === "go.queue")
        ?.enabled,
    ).toBe(true);
  });

  it("offers a card only when there is a choice, never the card already shown, and choosing one only picks it", () => {
    const select = vi.fn();
    const commands = buildCommands(context({ selectCard: select }));
    expect(commands.find((c) => c.id === "card.a")?.enabled).toBe(false);
    const other = commands.find((c) => c.id === "card.b");
    expect(other?.enabled).toBe(true);
    other?.run();
    expect(select).toHaveBeenCalledWith("b");
    expect(
      buildCommands(context({ cards: [card("a", "ONLY")] })).some(
        (c) => c.id.startsWith("card.") && c.id !== "card.refresh",
      ),
    ).toBe(false);
  });

  it("offers the two colour choices that are not already chosen", () => {
    const enabled = buildCommands(context({ themeChoice: "dark" }))
      .filter((c) => c.id.startsWith("look.") && c.enabled)
      .map((c) => c.id);
    expect(enabled).toEqual(["look.system", "look.light"]);
  });
});

describe("Check my games", () => {
  it("is offered only where the screens can open it, only moves to the first window (never reads), and needs a card", () => {
    expect(buildCommands(context()).some((c) => c.id === "card.checkGames")).toBe(false);
    const checkGames = vi.fn();
    const commands = buildCommands(context({ checkGames }));
    const command = commands.find((c) => c.id === "card.checkGames");
    expect(command?.title).toBe("Check my games");
    expect(command?.enabled).toBe(true);
    for (const c of commands) expect(c.id, c.id).toMatch(/^(go|card|look|help|palette|search|page)\./);
    command?.run();
    expect(checkGames).toHaveBeenCalledTimes(1);
    expect(buildCommands(context({ checkGames, cardId: null })).find((c) => c.id === "card.checkGames")?.enabled).toBe(false);
  });
});

describe("Look again (F5, Ctrl+R)", () => {
  it("runs the screen's own refresh when it has one, and looks for cards again otherwise", () => {
    const refreshCards = vi.fn();
    const command = buildCommands(context({ refreshCards })).find((c) => c.id === "page.refresh");
    expect(command?.enabled).toBe(true);
    command?.run();
    expect(refreshCards).toHaveBeenCalledTimes(1);
    const page = vi.fn();
    const off = registerPageRefresh(page);
    command?.run();
    expect(page).toHaveBeenCalledTimes(1);
    expect(refreshCards).toHaveBeenCalledTimes(1);
    off();
    command?.run();
    expect(refreshCards).toHaveBeenCalledTimes(2);
  });
});
