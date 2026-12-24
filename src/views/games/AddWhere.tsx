// ./src/views/games/AddWhere.tsx
/**
 * The first step of Add games, "Folders": the game folders themselves, managed right here (the same rows as the Game library: path, what is in it, look
 * through it, see what is inside, open it, rename, pause, remove, and Add a folder), one sentence about what is left to do, and ONE obvious next step
 * (decided in `addWhereModel`): Choose games when everything is looked through, Look through it, then choose when a folder never was. It is the one
 * filled button, on the right of the bar; the other action is an outlined button of the same size on the left. The rows come in as `manager`, so this
 * file only decides the words and the buttons.
 */
import type { ReactNode } from "react";
import { Search } from "lucide-react";
import { t } from "../../i18n";
import { relativeTime } from "../../api/format";
import type { LibraryFolders } from "../../api/types";
import { SkeletonRows } from "../../components/kit";
import { AddFolderEmpty } from "./LibraryFolders";
import { whereState } from "./addWhereModel";

export interface AddWhereProps {
  folders: LibraryFolders | null;
  /** The folders could not be read (the error itself is shown by the parent). */
  failed: boolean;
  scanning: boolean;
  /** Whether the card can be written to: the way on to choosing needs it. */
  writable: boolean;
  /** The folder rows (the folder manager, embedded); shown when there is at least one game folder. */
  manager: ReactNode;
  /** Asks for a folder and adds it (the empty state's one button). */
  onAddFolder: () => void;
  /** Looks through the folders (or only the folder with this label) and stays here, so the rows show what was found. */
  onLookHere: (folder?: string) => void;
  /** Looks through the folders, then goes on to choosing. */
  onLookThenChoose: () => void;
  onChoose: () => void;
  /** Plain sentences shown above the list (a deep link that could not be followed). */
  notices?: string[];
  /** The loading scene, errors and the like, between the list and the buttons. */
  children?: ReactNode;
}

export function AddWhere({ folders, failed, scanning, writable, manager, onAddFolder, onLookHere, onLookThenChoose, onChoose, notices = [], children }: AddWhereProps) {
  const gameFolders = (folders?.folders ?? []).filter((f) => f.purpose === "games");
  const hasLibrary = (folders?.packages ?? 0) > 0;
  const state = whereState(folders?.folders ?? [], hasLibrary);
  const note =
    // A folder that was never looked through says so on its own row (and has its own button): no second sentence about it.
    state.kind === "first_look"
        ? t("add.where.note.first")
        : state.kind === "unusable"
          ? t("add.where.note.unusable")
          : state.kind === "ready" && state.stale && state.oldest !== null
            ? t("add.where.note.stale", { when: relativeTime(state.oldest) })
            : null;
  const loading = !folders && !failed;
  const primaryLabel = state.primary === "look" ? (state.kind === "first_look" ? t("add.where.look") : t("add.where.lookThenChoose", { count: state.needing.length })) : t("add.where.choose");
  const quietLabel = state.secondary === "choose" ? t("add.where.chooseReady") : t("add.where.lookAgain");
  const run = (action: "look" | "choose") => (action === "look" ? onLookThenChoose : onChoose);
  const quiet = (action: "look" | "choose") => (action === "look" ? () => onLookHere() : onChoose);
  return (
    <>
      <h2>{t("add.where.title")}</h2>
      <p>{t("add.where.library")}</p>
      {notices.map((text) => (
        <p key={text} className="add-where-note" role="status" data-tone="notice">
          {text}
        </p>
      ))}
      {loading ? <SkeletonRows kind="sources" count={3} /> : null}
      {folders && gameFolders.length === 0 ? <AddFolderEmpty busy={scanning} onAdd={onAddFolder} /> : null}
      {gameFolders.length > 0 ? manager : null}
      {note ? (
        <p className="add-where-note" role="status" data-tone={state.kind === "ready" ? "quiet" : "notice"}>
          {note}
        </p>
      ) : null}
      {children}
      {folders && state.kind !== "no_folders" ? (
        <div className="wizard-footer add-where-footer">
          <div className="bar-group bar-secondary">
            {state.secondary ? (
              <button type="button" className="btn-secondary" onClick={quiet(state.secondary)} disabled={scanning || (state.secondary === "choose" && !writable)}>
                {quietLabel}
              </button>
            ) : null}
          </div>
          {state.primary ? (
            <div className="bar-group bar-primary">
              <button type="button" className="btn-primary" onClick={run(state.primary)} disabled={scanning || !writable}>
                {state.primary === "look" ? <Search size={18} aria-hidden="true" /> : null}
                {primaryLabel}
              </button>
            </div>
          ) : null}
        </div>
      ) : null}
    </>
  );
}
