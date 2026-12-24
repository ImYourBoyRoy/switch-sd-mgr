// ./src/components/shell/ShellSlots.tsx
/**
 * The places of the application frame that other components draw into: the page bar at the top of the content area and the activity area of the status
 * bar at the bottom of the window. The frame (App.tsx) creates both elements and provides them here; a screen's page bar and a loading strip then render
 * into them with a portal, so they stay outside the scrolling content and never push it. Without a frame (a screen rendered on its own, as the tests do)
 * both are null and the same components draw inline where they are written, so nothing depends on the frame being there.
 */
import { createContext, useContext } from "react";
import type { ReactNode } from "react";

export interface ShellSlots {
  /** The fixed bar above the scrolling content: one page bar at a time is drawn into it. */
  pageBar: HTMLElement | null;
  /** The middle of the status bar: the loading strip of whatever is being read draws into it. */
  activity: HTMLElement | null;
}

const NO_SLOTS: ShellSlots = { pageBar: null, activity: null };
const ShellSlotsContext = createContext<ShellSlots>(NO_SLOTS);

export function ShellSlotsProvider({ value, children }: { value: ShellSlots; children: ReactNode }) {
  return <ShellSlotsContext.Provider value={value}>{children}</ShellSlotsContext.Provider>;
}

export function useShellSlots(): ShellSlots {
  return useContext(ShellSlotsContext);
}

/** True inside the application frame (the fixed bars exist), false for a screen drawn on its own. */
export function useInShell(): boolean {
  return useContext(ShellSlotsContext).pageBar !== null;
}
