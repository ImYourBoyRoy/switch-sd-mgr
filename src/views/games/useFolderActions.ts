// ./src/views/games/useFolderActions.ts
/**
 * What a folder row can do, wired once for every screen that shows the folder manager (the Game library and Add games): open the folder in the file
 * manager, give it a new name, and which of those the engine has (an older engine leaves the matching buttons out). Adding, pausing and removing stay
 * in `useLibraryFolders`; this adds the two calls that need the read controls and a toast.
 */
import { useGamesApi, useReadControls } from "../../api/gamesApi";
import { t } from "../../i18n";
import { useToast } from "../../components/kit";
import type { FolderCan } from "./LibraryFolders";
import type { useLibraryFolders } from "./useLibrary";

export interface FolderActions {
  can: FolderCan;
  open: (folder: { label: string }) => Promise<void>;
  rename: (folder: { label: string }, name: string) => Promise<void>;
}

/** `folders` is the screen's own folder list; `changed` runs after a rename so the screen reads its lists again (they name the folder in their own words). */
export function useFolderActions(folders: ReturnType<typeof useLibraryFolders>, changed: (renamed?: { from: string; to: string }) => void): FolderActions {
  const api = useGamesApi();
  const { fresh } = useReadControls();
  const toast = useToast();
  return {
    can: { contents: Boolean(api.libraryFolderContents), open: Boolean(api.libraryFolderOpen), rename: Boolean(api.libraryFolderRename) },
    open: async (folder) => {
      if (!api.libraryFolderOpen) return;
      await api.libraryFolderOpen(folder.label);
      toast.push({ tone: "neutral", text: t("folders.mgr.opened", { name: folder.label }), ttl: 3000 });
    },
    rename: async (folder, name) => {
      if (!api.libraryFolderRename) return;
      await api.libraryFolderRename(folder.label, name);
      // The saved lists name the folder in their own words: ask for the folders again from the engine, not from the store's earlier answer.
      await fresh(() => api.libraryFolders()).catch(() => undefined);
      await folders.reload();
      changed({ from: folder.label, to: name });
    },
  };
}
