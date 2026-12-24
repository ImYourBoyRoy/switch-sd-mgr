// ./src/components/native/menuModel.ts
/** What a context menu is made of: groups of items (a thin line between groups). Plain data, so a screen builds its menu in one small function and a test can read it. */
import type { LucideIcon } from "lucide-react";

export interface MenuItem {
  id: string;
  label: string;
  icon?: LucideIcon;
  /** The shortcut that does the same, written the way the person reads it ("Del", "Ctrl+A"); shown at the right edge. */
  hint?: string;
  /** Takes something away: drawn in the danger colour. It still only opens the screen's own review, never acts at once. */
  danger?: boolean;
  /** A plain reason this cannot be used right now. The item stays in the menu, greyed, and says why under its name (a menu that hides things teaches nothing). */
  disabled?: string;
  run: () => void;
}

export type MenuGroup = ReadonlyArray<MenuItem | null | false | undefined>;

export interface MenuRequest {
  /** The menu's spoken name ("Actions for Zelda"). */
  label: string;
  groups: ReadonlyArray<MenuGroup>;
  /** Where it opens: the pointer, or the row it belongs to (the keyboard). */
  anchor: { x: number; y: number } | HTMLElement;
  /** Focus goes back here when the menu closes without a choice that moves it elsewhere; defaults to what had focus when it opened. */
  opener?: HTMLElement | null;
}

/** The groups with the empty ones (and the holes left by `cond && item`) removed, so no separator stands alone. */
export function compactGroups(groups: ReadonlyArray<MenuGroup>): MenuItem[][] {
  return groups.map((group) => group.filter((item): item is MenuItem => Boolean(item))).filter((group) => group.length > 0);
}
