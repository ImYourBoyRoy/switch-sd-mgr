// ./src/hooks/useAppActions.tsx
/**
 * The few things a screen deep in the tree asks the app shell to do: go to the Backups screen (the "Back up first" notice in a review panel) and open a
 * folder in the computer's file manager (the Backups screen's "Open folder"). Without a provider (tests, the mock preview) both do nothing.
 */
import { createContext, useContext } from "react";

export interface AppActions {
  openBackups: () => void;
  openFolder: (path: string) => void;
}

const AppActionsContext = createContext<AppActions>({ openBackups: () => undefined, openFolder: () => undefined });

export const AppActionsProvider = AppActionsContext.Provider;

export function useAppActions(): AppActions {
  return useContext(AppActionsContext);
}
