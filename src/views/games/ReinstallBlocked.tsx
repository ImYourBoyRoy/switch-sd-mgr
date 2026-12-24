// ./src/views/games/ReinstallBlocked.tsx
/**
 * "Install again" could not find the files: the three plain parts (what happened, what is still safe, what to do) and ONE button that goes to the
 * place where the fix is, the Game folders. Never a silent wizard, never a dead end. It is calm, not a fault: nothing was changed.
 */
import { FolderOpen } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import type { Game } from "../../api/types";
import { Button, ErrorParts } from "../../components/kit";
import type { ReinstallBlocked as Blocked, ReinstallWhat } from "./reinstall";
import { numberWords } from "./versionWords";

/** "the update of Starfall Drifter", "the extras of ...", "Starfall Drifter": how the sentences name what is looked for. */
function partName(game: Game, what: ReinstallWhat): string {
  return t(what === "update" ? "reinstall.part.update" : what === "extras" ? "reinstall.part.extras" : "reinstall.part.game", { name: game.name });
}

export function ReinstallBlocked({ game, what, blocked, onOpenFolders }: { game: Game; what: ReinstallWhat; blocked: Blocked; onOpenFolders?: () => void }) {
  const part = partName(game, what);
  const kind = what === "game" ? "base" : "update";
  const library = numberWords(kind, blocked.libraryVersion);
  const wanted = numberWords(kind, blocked.consoleVersion);
  return (
    <ErrorParts
      calm
      id="reinstall-blocked-what"
      what={t(`reinstall.blocked.${blocked.reason}.what` as StringKey, { part, library, console: wanted })}
      safe={t(what === "game" ? "reinstall.blocked.safe.game" : "reinstall.blocked.safe.part")}
      next={t(`reinstall.blocked.${blocked.reason}.next` as StringKey, { part, console: wanted })}
    >
      {onOpenFolders ? (
        <div className="error-actions">
          <Button variant="primary" size="lg" icon={<FolderOpen size={18} aria-hidden="true" />} onClick={onOpenFolders}>
            {t(blocked.reason === "no_folders" ? "reinstall.blocked.action.choose" : "reinstall.blocked.action.open")}
          </Button>
        </div>
      ) : null}
    </ErrorParts>
  );
}
