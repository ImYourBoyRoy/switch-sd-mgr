// ./src/views/games/ArchivedDrawer.tsx
/**
 * The panel of an archived game: what the console remembers of it (the game, an update, add-ons, and where its entry lives), what the game folders hold of it (the same status
 * line as the list), and the two ways forward: install it again from the game folders (in place, through the usual plan and check) or clear the leftover entry.
 * On a card that may not be changed the panel only says; it offers no action.
 */
import { Archive, FolderOpen, FolderSearch } from "lucide-react";
import { t } from "../../i18n";
import type { Game } from "../../api/types";
import { Button, Drawer, GameArt } from "../../components/kit";
import { EntryStorage, StatusLine } from "./ArchivedRow";
import { rememberedWords, statusWords } from "./archivedModel";
import type { ArchivedMatch } from "./archivedModel";

export function ArchivedDrawer({ game, match, writable, onClose, onInstallAgain, onRemove, onLook, onOpenFolders }: { game: Game; match: ArchivedMatch; writable: boolean; onClose: () => void; onInstallAgain: () => void; onRemove: () => void; onLook: () => void; onOpenFolders?: () => void }) {
  const action = statusWords(match).action;
  return (
    <Drawer label={game.name} onClose={onClose}>
      <div className="drawer-head">
        <GameArt url={game.iconUrl} name={game.name} size="lg" />
        <div>
          {game.publisher ? <p className="drawer-sub">{t("drawer.publisher", { name: game.publisher })}</p> : null}
          <p className="drawer-sub">
            <Archive size={14} aria-hidden="true" /> {t("drawer.archived.title")}
          </p>
          <EntryStorage game={game} />
        </div>
      </div>
      <p>{t("drawer.archived.what")}</p>
      <section className="drawer-section" aria-label={t("archived.drawer.remembers")}>
        <h3>{t("archived.drawer.remembers")}</h3>
        <p>{t("archived.remembers", { what: rememberedWords(game) })}</p>
      </section>
      <section className="drawer-section" aria-label={t("archived.drawer.folders")}>
        <h3>{t("archived.drawer.folders")}</h3>
        <StatusLine match={match} />
        {action === "look" ? (
          <div className="drawer-actions">
            <Button icon={<FolderSearch size={16} aria-hidden="true" />} onClick={onLook}>
              {t("archived.action.look")}
            </Button>
          </div>
        ) : null}
        {action === "open_folders" && onOpenFolders ? (
          <div className="drawer-actions">
            <Button icon={<FolderOpen size={16} aria-hidden="true" />} onClick={onOpenFolders}>
              {t(match.kind === "no_folders" ? "reinstall.blocked.action.choose" : "reinstall.blocked.action.open")}
            </Button>
          </div>
        ) : null}
      </section>
      {writable ? (
        <section className="drawer-section">
          <h3>{t("drawer.actions")}</h3>
          <div className="drawer-actions">
            <button type="button" className="btn-primary" onClick={onInstallAgain}>
              {t("drawer.archived.install")}
            </button>
            <button type="button" className="btn-danger" onClick={onRemove}>
              {t("drawer.archived.remove")}
            </button>
          </div>
          <p className="drawer-note">{t("drawer.archived.install.note")}</p>
          <p className="drawer-note">{t("drawer.archived.remove.note")}</p>
        </section>
      ) : null}
    </Drawer>
  );
}
