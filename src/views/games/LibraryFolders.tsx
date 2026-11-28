// ./src/views/games/LibraryFolders.tsx
/**
 * The game folders: a centred "Add a folder" when there are none, otherwise one row per folder with its state in words (ready, paused, can't be
 * reached, not looked through yet), what the saved index holds for it, and a menu (look through it again, pause, remove from the list: the
 * person's files are never deleted). The folder's path is only in the tooltip: the row shows its name.
 */
import { useEffect, useId, useRef, useState } from "react";
import { FolderPlus, HardDrive, MoreHorizontal } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { relativeTime } from "../../api/format";
import type { FolderPurpose, LibraryFolder } from "../../api/types";
import { Badge, ConfirmDialog, EmptyState } from "../../components/kit";

const PURPOSES: FolderPurpose[] = ["games", "firmware", "apps", "themes"];

/** The state of one folder in words: counts when it is ready, why not otherwise. */
export function folderState(folder: LibraryFolder): { text: string; tone: "good" | "warn" | "neutral" } {
  if (folder.state === "not_scanned_here") return { text: t("library.folders.purpose." + folder.purpose as StringKey), tone: "neutral" };
  if (folder.state === "unreachable") return { text: t("library.folder.state.unreachable"), tone: "warn" };
  if (folder.state === "paused") return { text: t("library.folder.state.paused"), tone: "neutral" };
  if (folder.state === "not_scanned") return { text: t("library.folder.state.not_scanned"), tone: "neutral" };
  return { text: t("library.folder.state.ready"), tone: "good" };
}

export function folderCounts(folder: LibraryFolder): string {
  const c = folder.counts;
  const parts = [t("library.folder.games", { count: c.games })];
  if (c.updates > 0) parts.push(t("library.folder.updates", { count: c.updates }));
  if (c.extras > 0) parts.push(t("library.folder.extras", { count: c.extras }));
  if (c.damaged > 0) parts.push(t("library.folder.damaged", { count: c.damaged }));
  return parts.join(", ");
}

function FolderMenu({ folder, onRescan, onPause, onRemove, disabled }: { folder: LibraryFolder; onRescan: () => void; onPause: () => void; onRemove: () => void; disabled: boolean }) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const panel = useId();
  useEffect(() => {
    if (!open) return;
    const onDown = (event: MouseEvent) => {
      if (root.current && !root.current.contains(event.target as Node)) setOpen(false);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        setOpen(false);
        button.current?.focus();
      }
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey, true);
    };
  }, [open]);
  const choose = (action: () => void) => () => {
    setOpen(false);
    action();
  };
  const games = folder.purpose === "games";
  return (
    <div className="folder-menu" ref={root}>
      <button ref={button} type="button" className="btn-ghost icon-only" aria-haspopup="true" aria-expanded={open} aria-controls={open ? panel : undefined} aria-label={t("library.folder.menu", { name: folder.label })} onClick={() => setOpen(!open)} disabled={disabled}>
        <MoreHorizontal size={18} aria-hidden="true" />
      </button>
      {open ? (
        <div className="folder-menu-panel" id={panel} role="group" aria-label={t("library.folder.menu", { name: folder.label })}>
          {games && folder.enabled ? (
            <button type="button" className="btn-ghost" onClick={choose(onRescan)}>
              {t("library.folder.rescan")}
            </button>
          ) : null}
          {games ? (
            <button type="button" className="btn-ghost" onClick={choose(onPause)}>
              {folder.enabled ? t("library.folder.pause") : t("library.folder.resume")}
            </button>
          ) : null}
          <button type="button" className="btn-ghost" onClick={choose(onRemove)}>
            {t("library.folder.remove")}
          </button>
          <p className="drawer-note">{t("library.folder.remove.body")}</p>
        </div>
      ) : null}
    </div>
  );
}

export interface LibraryFoldersProps {
  folders: LibraryFolder[];
  busy: boolean;
  /** Show every folder with its menu and the Add a folder controls (otherwise one compact strip). */
  open: boolean;
  onToggleOpen: () => void;
  onAdd: (purpose: FolderPurpose) => void;
  onRescan: (folder: LibraryFolder) => void;
  onSetEnabled: (folder: LibraryFolder, enabled: boolean) => void;
  onRemove: (folder: LibraryFolder) => void;
}

/**
 * The folders section of the Game library screen. Collapsed it is one compact strip (a chip per games folder with its game count or state in
 * words, and "Manage folders"); expanded it is the full list with each folder's menu, the other-purpose folders and Add a folder.
 */
export function LibraryFolders({ folders, busy, open, onToggleOpen, onAdd, onRescan, onSetEnabled, onRemove }: LibraryFoldersProps) {
  const [purpose, setPurpose] = useState<FolderPurpose>("games");
  const [removing, setRemoving] = useState<LibraryFolder | null>(null);
  const [others, games] = [folders.filter((f) => f.purpose !== "games"), folders.filter((f) => f.purpose === "games")];
  const purposeId = useId();
  const stripId = useId();
  const row = (folder: LibraryFolder) => {
    const state = folderState(folder);
    const hasCounts = folder.purpose === "games" && folder.counts.files > 0;
    return (
      <li key={folder.id} className="folder-row" data-state={folder.state}>
        <HardDrive size={18} aria-hidden="true" className="folder-icon" />
        <div className="folder-text">
          <strong className="folder-name" title={folder.path}>
            {folder.label}
          </strong>
          <span className="folder-meta">
            {hasCounts ? folderCounts(folder) : ""}
            {hasCounts && folder.lastScan ? ` · ${t("library.folder.checked", { when: relativeTime(folder.lastScan) })}` : ""}
          </span>
        </div>
        <Badge tone={state.tone}>{state.text}</Badge>
        <FolderMenu folder={folder} disabled={busy} onRescan={() => onRescan(folder)} onPause={() => onSetEnabled(folder, !folder.enabled)} onRemove={() => setRemoving(folder)} />
      </li>
    );
  };
  return (
    <section className="library-folders" data-open={open ? "true" : "false"} aria-labelledby="library-folders-title">
      <div className="folder-strip">
        <h2 id="library-folders-title" className="folder-strip-title">
          {t("library.folders.strip")}
        </h2>
        {open ? null : (
          <ul className="folder-chips" aria-label={t("library.folders.title")}>
            {games.map((folder) => {
              const state = folderState(folder);
              const hasCounts = folder.purpose === "games" && folder.counts.games > 0 && (folder.state === "ready" || folder.state === "unreachable");
              return (
                <li key={folder.id} className="folder-chip" data-state={folder.state} title={folder.path}>
                  <span className="folder-chip-dot" data-tone={state.tone} aria-hidden="true" />
                  <strong>{folder.label}</strong>
                  <span className="folder-chip-meta">{folder.state === "ready" && hasCounts ? t("library.folder.games", { count: folder.counts.games }) : state.text}</span>
                </li>
              );
            })}
          </ul>
        )}
        <button type="button" className="btn-ghost folder-strip-toggle" aria-expanded={open} aria-controls={stripId} onClick={onToggleOpen}>
          {open ? t("library.folders.done") : t("library.folders.manage")}
        </button>
      </div>
      {open ? (
        <div id={stripId} className="folder-manage">
          <div className="library-folders-head">
            <span className="library-folders-add">
              <label htmlFor={purposeId} className="sr-only">
                {t("library.folders.purpose")}
              </label>
              <select id={purposeId} className="sort-select" value={purpose} onChange={(e) => setPurpose(e.target.value as FolderPurpose)}>
                {PURPOSES.map((p) => (
                  <option key={p} value={p}>
                    {`${t("library.folders.purpose")}: ${t(`library.folders.purpose.${p}` as StringKey)}`}
                  </option>
                ))}
              </select>
              <button type="button" className="btn-secondary" onClick={() => onAdd(purpose)} disabled={busy}>
                <FolderPlus size={18} aria-hidden="true" /> {t("library.folders.add")}
              </button>
            </span>
          </div>
          <ul className="folder-list">{games.map(row)}</ul>
          {others.length > 0 ? (
            <>
              <h3 className="folder-others">{t("library.folders.other")}</h3>
              <p className="drawer-note">{t("library.folders.other.body")}</p>
              <ul className="folder-list">{others.map(row)}</ul>
            </>
          ) : null}
        </div>
      ) : null}
      {removing ? (
        <ConfirmDialog
          title={t("library.folder.remove.title", { name: removing.label })}
          body={t("library.folder.remove.body")}
          confirmLabel={t("library.folder.remove")}
          onCancel={() => setRemoving(null)}
          onConfirm={() => {
            const folder = removing;
            setRemoving(null);
            onRemove(folder);
          }}
        />
      ) : null}
    </section>
  );
}

/** The state of a library with no folder at all: one sentence and one button, centred. */
export function AddFolderEmpty({ onAdd, busy }: { onAdd: () => void; busy: boolean }) {
  return (
    <div className="library-empty">
      <EmptyState
        icon={<FolderPlus size={36} strokeWidth={1.5} aria-hidden="true" />}
        title={t("library.empty.title")}
        body={t("library.empty.body")}
        action={
          <button type="button" className="btn-primary" onClick={onAdd} disabled={busy}>
            <FolderPlus size={18} aria-hidden="true" /> {t("library.folders.add")}
          </button>
        }
      />
    </div>
  );
}
