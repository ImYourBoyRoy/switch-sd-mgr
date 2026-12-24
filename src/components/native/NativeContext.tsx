// ./src/components/native/NativeContext.tsx
/** What `NativeBehaviours` offers the screens below it: open a context menu. Without the provider (a test, a screen on its own) every call quietly does nothing and the browser's own menu stays cancelled by the app. */
import { createContext, useContext } from "react";
import type { MenuRequest } from "./menuModel";

export interface NativeApi {
  /** True when a menu host is mounted (a screen only takes over the right click when somebody can show the menu). */
  available: boolean;
  openMenu: (request: MenuRequest) => void;
  closeMenu: () => void;
}

export const NativeContext = createContext<NativeApi>({ available: false, openMenu: () => undefined, closeMenu: () => undefined });

export function useContextMenu(): NativeApi {
  return useContext(NativeContext);
}
