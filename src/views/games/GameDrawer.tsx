// ./src/views/games/GameDrawer.tsx
/**
 * The panel of a game on the card: artwork and facts, the parts (the game, its update, every extra), the check of its files, what the console only remembers of it (an archived
 * update or extras, with ways to install or clear them) and the actions: update, move, remove. It only draws; what a button does is decided by the screen (`onAction`, `onRemove`).
 */
import { ShieldCheck } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { formatBytes } from "../../api/format";
import type { Game, NamesDb, RemoveItem } from "../../api/types";
import { Disclosure, Drawer, GameArt, StorageChip } from "../../components/kit";
import type { ActionRequest } from "./ActionFlow";
import { EveryId, GameParts } from "./GameParts";

/** The big picture, its source in a few words, and the facts about the game that are known: maker, version, size and where it lives. */
function DrawerHead({ game }: { game: Game }) {
  return (
    <div className="drawer-head">
      <div className="drawer-art">
        <GameArt url={game.iconUrl} name={game.name} size="lg" />
        {game.iconUrl && game.iconSource ? <p className="icon-source">{t(game.iconSource === "database" ? "drawer.icon.database" : "drawer.icon.card")}</p> : null}
      </div>
      <div>
        {game.publisher ? <p className="drawer-sub">{t("drawer.publisher", { name: game.publisher })}</p> : null}
        {game.displayVersion ? <p className="drawer-sub">{t("games.version", { version: game.displayVersion })}</p> : null}
        {game.sizeBytes > 0 ? <p className="drawer-sub num">{formatBytes(game.sizeBytes)}</p> : null}
        <StorageChip storage={game.storage} />
      </div>
    </div>
  );
}

/** One archived part of a game (the update, or the extras): what it is in plain words, then installing it again and clearing its leftover entry. */
function ArchivedPart({ text, install, remove, writable, onInstall, onRemove }: { text: string; install: string; remove: string; writable: boolean; onInstall: () => void; onRemove: () => void }) {
  return (
    <>
      <p>{text}</p>
      {writable ? (
        <div className="drawer-actions">
          <button type="button" className="btn-secondary" onClick={onInstall}>
            {install}
          </button>
          <button type="button" className="btn-secondary" onClick={onRemove}>
            {remove}
          </button>
        </div>
      ) : null}
    </>
  );
}

export function GameDrawer({ game, writable, names, onClose, onAction, onRemove, onCheck }: { game: Game; writable: boolean; names: NamesDb | null; onClose: () => void; onAction: (request: ActionRequest) => void; onRemove: (item: Pick<RemoveItem, "parts" | "titleIds">) => void; onCheck: () => void }) {
  const hasUpdate = game.parts.some((p) => p.kind === "update" && !p.archived);
  const archivedUpdate = game.parts.find((p) => p.kind === "update" && p.archived);
  const archivedExtras = game.parts.filter((p) => p.kind === "extra" && p.archived);
  const onCard = game.storage === "card" || game.storage === "both";
  return (
    <Drawer label={game.name} onClose={onClose}>
      <DrawerHead game={game} />
      {game.nameKnown === false ? (
        <div className="plan-notes" role="note">
          <span>{game.nameReason ?? t("games.nameUnknown.what")}</span>
        </div>
      ) : null}
      {game.nameSource === "online" || game.nameSource === "library" ? (
        <div className="plan-notes" role="note">
          <span>{t(game.nameSource === "online" ? "drawer.name.database" : "drawer.name.library")}</span>
        </div>
      ) : null}
      {game.baseReason ? (
        <div className="plan-notes" role="note">
          <span>{game.baseReason}</span>
        </div>
      ) : null}
      {game.problems.length > 0 ? (
        <div className="plan-notes" data-tone="warn">
          {game.problems.map((p) => (
            <span key={p.code}>{t(`problem.${p.code}` as StringKey)}</span>
          ))}
        </div>
      ) : null}
      {writable && game.update ? (
        <button type="button" className="btn-primary" onClick={() => onAction({ kind: "update", game })}>
          {t("drawer.action.update")} ({game.update.toVersion})
        </button>
      ) : null}
      {game.parts.length === 0 ? (
        <section className="drawer-section">
          <h3>{t("drawer.what")}</h3>
          <p>{t("drawer.size", { size: formatBytes(game.sizeBytes) })}</p>
        </section>
      ) : (
        <GameParts game={game} writable={writable} names={names} onRemoveExtras={(titleIds) => onRemove({ parts: "extras", titleIds })} />
      )}
      {game.parts.length > 0 ? (
        <section className="drawer-section" aria-label={t("gcheck.drawer.heading")}>
          <h3>{t("gcheck.drawer.heading")}</h3>
          <div className="drawer-actions">
            <button type="button" className="btn-secondary" onClick={onCheck}>
              <ShieldCheck size={16} aria-hidden="true" /> {t("gcheck.drawer")}
            </button>
          </div>
          <p className="drawer-note">{t("gcheck.drawer.note")}</p>
        </section>
      ) : null}
      {archivedUpdate || archivedExtras.length > 0 ? (
        <section className="drawer-section" aria-label={t("drawer.archivedPart.title")}>
          <h3>{t("drawer.archivedPart.title")}</h3>
          {archivedUpdate ? (
            <ArchivedPart
              text={archivedUpdate.displayVersion ? t("drawer.archivedPart.update", { version: archivedUpdate.displayVersion }) : t("drawer.archivedPart.update.plain")}
              install={t("drawer.archivedPart.install.update")}
              remove={t("drawer.archivedPart.remove.update")}
              writable={writable}
              onInstall={() => onAction({ kind: "reinstall", game, what: "update" })}
              onRemove={() => onRemove({ parts: "archivedUpdate" })}
            />
          ) : null}
          {archivedExtras.length > 0 ? (
            <ArchivedPart
              text={t("drawer.archivedPart.extra", { count: archivedExtras.length })}
              install={t("drawer.archivedPart.install.extra")}
              remove={t("drawer.archivedPart.remove.extra")}
              writable={writable}
              onInstall={() => onAction({ kind: "reinstall", game, what: "extras" })}
              onRemove={() => onRemove({ parts: "archivedExtras" })}
            />
          ) : null}
          {writable ? <p className="drawer-note">{t("drawer.archivedPart.install.note")}</p> : null}
          {writable ? <p className="drawer-note">{t("drawer.archivedPart.note")}</p> : null}
        </section>
      ) : null}
      {writable ? (
        <section className="drawer-section">
          <h3>{t("drawer.actions")}</h3>
          <div className="drawer-actions">
            <button type="button" className="btn-secondary" onClick={() => onAction({ kind: "move", game, to: onCard ? "console" : "card" })}>
              {onCard ? t("drawer.action.moveToConsole") : t("drawer.action.moveToCard")}
            </button>
            {hasUpdate ? (
              <button type="button" className="btn-secondary" onClick={() => onRemove({ parts: "update" })}>
                {t("drawer.action.removeUpdate")}
              </button>
            ) : null}
            <button type="button" className="btn-danger" onClick={() => onRemove({ parts: "everything" })}>
              {t("drawer.action.removeAll")}
            </button>
          </div>
          <p className="drawer-note">{t("drawer.moveNote")}</p>
          <p className="drawer-note">{t("drawer.action.safe")}</p>
        </section>
      ) : null}
      {game.parts.length > 0 ? (
        <Disclosure label={t("parts.ids.show")}>
          <EveryId game={game} />
        </Disclosure>
      ) : null}
    </Drawer>
  );
}
