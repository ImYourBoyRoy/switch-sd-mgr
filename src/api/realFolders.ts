// ./src/api/realFolders.ts
/**
 * The folder manager's three calls on the real engine: what is inside one games folder, open a folder in the file manager, and give a folder a new
 * name (docs/API_SURFACE.md "Game library"). They take the adapter's own `call` (so the errors are mapped the way every other call is) and are
 * spread into the adapter: `...createRealFolderApi(call)`. Nothing is worked out here: filtering, search, sorting and paging are the engine's.
 */
import type { GamesApi } from "./gamesApi";
import { mapContents } from "./libraryMap";
import type { RustContents } from "./libraryMap";

type Call = <T>(command: string, args?: Record<string, unknown>) => Promise<T>;

export function createRealFolderApi(call: Call): Pick<GamesApi, "libraryFolderContents" | "libraryFolderOpen" | "libraryFolderRename"> {
  return {
    async libraryFolderContents(query) {
      const request = { folder: query.folder, filter: query.filter ?? "all", query: query.query ?? "", sort: query.sort ?? "name", offset: query.offset ?? 0, limit: query.limit ?? 0 };
      return mapContents(await call<RustContents>("cmd_games_library_folder_contents", { request }));
    },
    async libraryFolderOpen(label) {
      await call<{ opened: boolean }>("cmd_games_library_folder_open", { folder: label });
    },
    async libraryFolderRename(label, newLabel) {
      const done = await call<{ renamed: boolean; from: string; label: string }>("cmd_games_library_folder_rename", { folder: label, newLabel });
      return done.label;
    },
  };
}
