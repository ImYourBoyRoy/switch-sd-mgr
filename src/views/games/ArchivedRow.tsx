// ./src/views/games/ArchivedRow.tsx
/**
 * One archived game as a row of the review list: a tick, its picture, its name with what the console remembers of it, where its entry lives, what the game folders hold of it
 * (the library status), and two quiet actions. Also the status line itself, which the game's panel draws too. The row only draws: what the buttons do is decided by the screen.
 */
import { Check, CircleAlert, CircleHelp, HardDrive, Smartphone } from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { t } from "../../i18n";
import type { Game } from "../../api/types";
import { Button, GameArt } from "../../components/kit";
import { rememberedOf, rememberedWords, statusWords } from "./archivedModel";
import type { ArchivedMatch, StatusTone } from "./archivedModel";

const TONE_ICON: Record<StatusTone, LucideIcon> = { good: Check, accent: Check, warn: CircleAlert, neutral: CircleHelp };

/** "In your game folders: the game, its update and 3 add-ons (7.4 GB)", a quiet second line, a mark that is never the only signal. */
export function StatusLine({ match }: { match: ArchivedMatch }) {
  const words = statusWords(match);
  const Icon = TONE_ICON[words.tone];
  return (
    <span className="archived-status" data-tone={words.tone} data-kind={match.kind}>
      <span className="archived-status-line">
        <Icon size={14} aria-hidden="true" />
        <span>{words.line}</span>
      </span>
      {words.note ? <span className="archived-status-note">{words.note}</span> : null}
    </span>
  );
}

/** Where the console keeps the entry: the memory card or the console's own storage. */
export function EntryStorage({ game }: { game: Game }) {
  const onConsole = rememberedOf(game).storage === "console";
  return (
    <span className="storage-label">
      {onConsole ? <Smartphone size={14} aria-hidden="true" /> : <HardDrive size={14} aria-hidden="true" />}
      {t(onConsole ? "archived.storage.console" : "archived.storage.card")}
    </span>
  );
}

export interface ArchivedRowProps {
  game: Game;
  match: ArchivedMatch;
  /** The card and its games may be changed: the tick and both buttons show. */
  writable: boolean;
  selected: boolean;
  onToggle: (game: Game) => void;
  onOpen: (game: Game) => void;
  onInstall: (game: Game) => void;
  onRemove: (game: Game) => void;
}

export function ArchivedRow({ game, match, writable, selected, onToggle, onOpen, onInstall, onRemove }: ArchivedRowProps) {
  return (
    <li className="archived-row" role="listitem" data-selected={selected ? "true" : undefined} data-writable={writable ? "true" : undefined}>
      {writable ? <input type="checkbox" className="select-box" checked={selected} onChange={() => onToggle(game)} aria-label={t("select.one", { name: game.name })} /> : null}
      <GameArt url={game.iconUrl} name={game.name} size="sm" />
      <button type="button" className="archived-main" aria-label={t("games.open", { name: game.name })} onClick={() => onOpen(game)}>
        <span className="game-name">{game.name}</span>
        <span className="game-sub">{t("archived.remembers", { what: rememberedWords(game) })}</span>
      </button>
      <span className="archived-where">
        <EntryStorage game={game} />
      </span>
      <StatusLine match={match} />
      {writable ? (
        <span className="archived-actions">
          <Button size="sm" aria-label={t("reinstall.confirm.game", { name: game.name })} disabled={!match.installable} onClick={() => onInstall(game)}>
            {t("archived.row.install")}
          </Button>
          <Button size="sm" variant="quiet" data-tone="danger" aria-label={t("archived.row.remove.named", { name: game.name })} onClick={() => onRemove(game)}>
            {t("archived.row.remove")}
          </Button>
        </span>
      ) : null}
    </li>
  );
}
