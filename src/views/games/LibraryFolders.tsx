// ./src/views/games/LibraryFolders.tsx
/**
 * The game folders, managed: a centred "Add a folder" when there are none, otherwise one row per folder with its name, its path (click to copy it), its
 * state in words (ready, paused, can't be reached, not looked through yet, changed since), what the saved index holds for it, the free space of its drive,
 * ONE visible next step that depends on the folder's state, and a menu with the rest: see what is inside (the Contents window), open the folder, look through
 * only this folder, rename, pause, remove from the list (the person's files are never deleted). Collapsed it is one compact strip with a chip per folder.
 */
import { useEffect, useId, useRef, useState } from "react";
import type { FormEvent } from "react";
import { Copy, FolderOpen, FolderPlus, HardDrive, ListTree, MoreHorizontal, Pencil, Pause, Play, RefreshCw, Search, Trash2 } from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { formatBytes, relativeTime } from "../../api/format";
import { toUiError } from "../../api/gamesApi";
import type { FolderPurpose, LibraryFolder, UiError } from "../../api/types";
import { Badge, Button, ConfirmDialog, Disclosure, EmptyState, ErrorParts, Modal, useToast } from "../../components/kit";
import { useListSelection } from "../../components/native/useListSelection";
import type { RowMenu } from "../../components/native/useListSelection";
import { shortcutText } from "../../lib/nativeKeys";
import { FolderContentsWindow } from "./FolderContents";
import { copyText } from "./copyText";

const PURPOSES: FolderPurpose[] = ["games", "firmware", "apps", "themes"];

/** The state of one folder in words: counts when it is ready, why not otherwise. */
export function folderState(folder: LibraryFolder): { text: string; tone: "good" | "warn" | "neutral" } {
  if (folder.state === "not_scanned_here") return { text: t("library.folders.purpose." + folder.purpose as StringKey), tone: "neutral" };
  if (folder.state === "unreachable") return { text: t("library.folder.state.unreachable"), tone: "warn" };
  if (folder.state === "paused") return { text: t("library.folder.state.paused"), tone: "neutral" };
  if (folder.state === "not_scanned") return { text: t("library.folder.state.not_scanned"), tone: "neutral" };
  // Looked through and nothing there: "Ready" would promise games that are not there.
  if (folder.counts.files === 0) return { text: t("library.folder.state.empty"), tone: "neutral" };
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

/**
 * The line under a folder's name: what the saved index holds and when it was looked through, or in plain words why there is nothing to count (never
 * looked through, paused, not reachable, looked through and empty). The same words as the Add games step.
 */
export function folderMeta(folder: LibraryFolder): string {
  if (folder.purpose !== "games") return "";
  if (folder.state === "paused" || !folder.enabled) return t("library.folder.meta.paused");
  if (folder.state === "unreachable" || folder.reachable === false) return t("library.folder.meta.unreachable");
  if (folder.state === "not_scanned") return t("library.folder.meta.never");
  const when = folder.lastScan !== null ? relativeTime(folder.lastScan) : null;
  if (folder.counts.files === 0) return when ? t("library.folder.meta.empty", { when }) : "";
  return when ? `${folderCounts(folder)} · ${t("library.folder.checked", { when })}` : folderCounts(folder);
}

/** The one next step a folder's row offers, from what is true of the folder (docs/UX.md: one obvious next step). */
export type FolderPrimary = "contents" | "look" | "retry" | "resume" | "open";

export function primaryOf(folder: LibraryFolder, can: { contents: boolean }): FolderPrimary {
  if (folder.purpose !== "games") return "open";
  if (!folder.enabled || folder.state === "paused") return "resume";
  if (folder.state === "unreachable" || folder.reachable === false) return "retry";
  if (folder.state === "not_scanned" || folder.changed === true) return "look";
  if (folder.counts.files === 0) return "open";
  return can.contents ? "contents" : "open";
}

const PRIMARY_LABEL: Record<FolderPrimary, StringKey> = { contents: "folders.mgr.action.contents", look: "folders.mgr.action.look", retry: "common.tryAgain", resume: "library.folder.resume", open: "folders.mgr.action.open" };
const PRIMARY_ICON: Record<FolderPrimary, LucideIcon> = { contents: ListTree, look: Search, retry: RefreshCw, resume: Play, open: FolderOpen };

/** What the folder's files add up to and what is left on its drive, one quiet line (empty when nothing is known). */
export function folderFacts(folder: LibraryFolder): string {
  if (folder.purpose !== "games" || folder.state === "unreachable" || folder.state === "not_scanned") return "";
  const parts: string[] = [];
  if ((folder.sizeBytes ?? 0) > 0) parts.push(t("folders.mgr.size", { size: formatBytes(folder.sizeBytes ?? 0) }));
  if (folder.freeBytes != null) parts.push(folder.totalBytes != null ? t("folders.mgr.space", { free: formatBytes(folder.freeBytes), total: formatBytes(folder.totalBytes) }) : t("folders.mgr.space.free", { free: formatBytes(folder.freeBytes) }));
  return parts.join(" · ");
}

/** The label of another folder this one sits inside (its games are read there too), or null. Paths compare without a trailing slash, either slash style. */
export function nestedIn(folder: LibraryFolder, folders: readonly LibraryFolder[]): string | null {
  const norm = (path: string) => path.replace(/\\/g, "/").replace(/\/+$/, "").toLowerCase();
  const mine = norm(folder.path);
  const inside = folders.filter((f) => f.id !== folder.id && f.purpose === folder.purpose && f.enabled && mine.startsWith(`${norm(f.path)}/`));
  // The closest enclosing folder is the one worth naming.
  inside.sort((a, b) => norm(b.path).length - norm(a.path).length);
  return inside[0]?.label ?? null;
}

export interface FolderCan {
  contents: boolean;
  open: boolean;
  rename: boolean;
}

interface MenuProps {
  folder: LibraryFolder;
  can: FolderCan;
  busy: boolean;
  onContents: () => void;
  onOpen: () => void;
  onLook: () => void;
  onRename: () => void;
  onPause: () => void;
  onRemove: () => void;
}

function FolderMenu({ folder, can, busy, onContents, onOpen, onLook, onRename, onPause, onRemove }: MenuProps) {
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
  // Choosing from the menu closes it: focus goes back to the button that opened it (a window that opens then returns focus there), never to the top of the page.
  const choose = (action: () => void) => () => {
    setOpen(false);
    button.current?.focus();
    action();
  };
  const games = folder.purpose === "games";
  const name = t("library.folder.menu", { name: folder.label });
  const item = (Icon: LucideIcon, text: string, action: () => void, disabled = false) => (
    <button type="button" className="btn-ghost" onClick={choose(action)} disabled={disabled}>
      <Icon size={16} aria-hidden="true" /> {text}
    </button>
  );
  return (
    <div className="folder-menu" ref={root}>
      <button ref={button} type="button" className="btn-ghost icon-only" aria-haspopup="true" aria-expanded={open} aria-controls={open ? panel : undefined} aria-label={name} onClick={() => setOpen(!open)} disabled={busy}>
        <MoreHorizontal size={18} aria-hidden="true" />
      </button>
      {open ? (
        <div className="folder-menu-panel" id={panel} role="group" aria-label={name}>
          {games && can.contents ? item(ListTree, t("folders.mgr.action.contents"), onContents) : null}
          {can.open ? item(FolderOpen, t("folders.mgr.action.open"), onOpen) : null}
          {games && folder.enabled ? item(Search, t("folders.mgr.action.look"), onLook) : null}
          {can.rename ? item(Pencil, t("folders.mgr.action.rename"), onRename) : null}
          {games ? item(folder.enabled ? Pause : Play, folder.enabled ? t("library.folder.pause") : t("library.folder.resume"), onPause) : null}
          {item(Trash2, t("library.folder.remove"), onRemove)}
          <p className="drawer-note">{t("library.folder.remove.body")}</p>
        </div>
      ) : null}
    </div>
  );
}

/** Asks for a new name; the engine has the last word (a name that is empty, too long or another folder's is refused and said in three parts here). */
function RenameDialog({ folder, folders, onSave, onClose }: { folder: LibraryFolder; folders: LibraryFolder[]; onSave: (name: string) => Promise<void>; onClose: () => void }) {
  const [name, setName] = useState(folder.label);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<UiError | null>(null);
  const field = useId();
  const hint = useId();
  const trimmed = name.trim();
  const problem = trimmed === "" ? t("folders.rename.empty") : [...trimmed].length > 64 ? t("folders.rename.long") : folders.some((f) => f.label !== folder.label && f.label.toLowerCase() === trimmed.toLowerCase()) ? t("folders.rename.taken") : null;
  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (problem || saving) return;
    if (trimmed === folder.label) {
      onClose();
      return;
    }
    setSaving(true);
    setError(null);
    try {
      await onSave(trimmed);
    } catch (raw) {
      setError(toUiError(raw));
      setSaving(false);
    }
  };
  return (
    <Modal label={t("folders.rename.title", { name: folder.label })} onClose={onClose} className="folder-rename">
      <form onSubmit={(e) => void submit(e)} className="fm-rename">
        <h2>{t("folders.rename.title", { name: folder.label })}</h2>
        <p>{t("folders.rename.body")}</p>
        <label htmlFor={field}>{t("folders.rename.field")}</label>
        <input id={field} value={name} onChange={(e) => setName(e.target.value)} autoComplete="off" spellCheck={false} aria-invalid={problem !== null} aria-describedby={hint} />
        <p id={hint} className="fm-rename-hint" data-tone={problem ? "warn" : undefined}>
          {problem ?? ""}
        </p>
        {error ? (
          <ErrorParts what={t("folders.rename.err.what")} safe={t("folders.rename.err.safe")} next={t("folders.rename.err.next")} calm={false}>
            {error.detail ? (
              <Disclosure label={t("error.details")}>
                <pre className="details-box">{error.detail}</pre>
              </Disclosure>
            ) : null}
          </ErrorParts>
        ) : null}
        <div className="kit-dialog-actions">
          <Button type="submit" variant="primary" disabled={problem !== null || saving} busy={saving}>
            {t("folders.rename.save")}
          </Button>
          <Button onClick={onClose}>{t("common.cancel")}</Button>
        </div>
      </form>
    </Modal>
  );
}

export interface LibraryFoldersProps {
  folders: LibraryFolder[];
  busy: boolean;
  /** Show every folder with its menu and the Add a folder controls (otherwise one compact strip). */
  open: boolean;
  onToggleOpen: () => void;
  onAdd: (purpose: FolderPurpose) => void;
  /** Look through only this folder (the engine reads nothing else). */
  onLook: (folder: LibraryFolder) => void;
  onSetEnabled: (folder: LibraryFolder, enabled: boolean) => void;
  onRemove: (folder: LibraryFolder) => void;
  /** Asks the engine for the folders again ("Try again" on a folder that did not answer). */
  onRetry: () => void;
  /** Opens the folder in the file manager; rejects with the engine's error when it could not. */
  onOpen: (folder: LibraryFolder) => Promise<void>;
  /** Gives the folder a new name; rejects with the engine's error when it refuses. */
  onRename: (folder: LibraryFolder, name: string) => Promise<void>;
  /** Which of the manager's engine calls this engine has (an older one leaves the matching buttons out). */
  can: FolderCan;
  /** The label of the folder being looked through on its own right now, or null (all folders, or none). */
  lookingAt?: string | null;
  /** Unix seconds the whole library was last looked through (the engine's index); null when it never was. */
  lastScan?: number | null;
  /**
   * Inside another screen (Add games): only the game folders, always shown in full with one "Add a folder" button, no strip, no purposes and no
   * collapse; the screen around it owns the heading and the way on.
   */
  embedded?: boolean;
}

/**
 * The folders section of the Game library screen. Collapsed it is one compact strip (a chip per games folder with its game count or state in
 * words, and "Manage folders"); expanded it is the full manager: each folder's row, the other-purpose folders and Add a folder.
 */
export function LibraryFolders({ folders, busy, open, onToggleOpen, onAdd, onLook, onSetEnabled, onRemove, onRetry, onOpen, onRename, can, lookingAt = null, lastScan = null, embedded = false }: LibraryFoldersProps) {
  const toast = useToast();
  const [purpose, setPurpose] = useState<FolderPurpose>("games");
  const [removing, setRemoving] = useState<LibraryFolder | null>(null);
  const [renaming, setRenaming] = useState<LibraryFolder | null>(null);
  const [inside, setInside] = useState<string | null>(null);
  const [openFailed, setOpenFailed] = useState<{ label: string } | null>(null);
  const [others, games] = [folders.filter((f) => f.purpose !== "games"), folders.filter((f) => f.purpose === "games")];
  const purposeId = useId();
  const stripId = useId();
  // The window shows the folder as it stands now: a folder looked through, paused or renamed while it is open keeps the window in step (a rename closes it).
  const contentsOf = inside ? (folders.find((f) => f.label === inside) ?? null) : null;

  const openIt = async (folder: LibraryFolder) => {
    setOpenFailed(null);
    try {
      await onOpen(folder);
    } catch {
      setOpenFailed({ label: folder.label });
    }
  };
  const copyPath = async (folder: LibraryFolder) => {
    toast.push({ tone: "neutral", text: (await copyText(folder.path)) ? t("folders.mgr.path.copied") : t("folders.mgr.path.copyFailed"), ttl: 3000 });
  };

  const run = (folder: LibraryFolder, step: FolderPrimary) => {
    if (step === "contents") setInside(folder.label);
    else if (step === "look") onLook(folder);
    else if (step === "retry") onRetry();
    else if (step === "resume") onSetEnabled(folder, true);
    else void openIt(folder);
  };

  // The rows of the manager can be walked with the arrow keys; Enter does the row's one visible next step, Delete asks before removing it from the list, and the row has a context menu.
  const drawn = embedded ? games : open ? [...games, ...others] : [];
  const menuFor = (id: string): RowMenu | null => {
    const folder = drawn.find((f) => f.id === id);
    if (!folder) return null;
    const isGames = folder.purpose === "games";
    const wait = busy ? t("native.menu.busy") : undefined;
    return {
      label: t("native.menu.label", { name: folder.label }),
      groups: [
        [
          isGames && can.contents ? { id: "contents", label: t("folders.mgr.action.contents"), icon: ListTree, disabled: wait, run: () => setInside(folder.label) } : null,
          can.open ? { id: "open", label: t("folders.mgr.action.open"), icon: FolderOpen, run: () => void openIt(folder) } : null,
          isGames && folder.enabled ? { id: "look", label: t("folders.mgr.action.look"), icon: Search, disabled: wait, run: () => onLook(folder) } : null,
        ],
        [
          { id: "copy", label: t("native.menu.copyPath"), icon: Copy, run: () => void copyPath(folder) },
          can.rename ? { id: "rename", label: t("folders.mgr.action.rename"), icon: Pencil, disabled: wait, run: () => setRenaming(folder) } : null,
          isGames ? { id: "pause", label: folder.enabled ? t("library.folder.pause") : t("library.folder.resume"), icon: folder.enabled ? Pause : Play, disabled: wait, run: () => onSetEnabled(folder, !folder.enabled) } : null,
        ],
        [{ id: "remove", label: t("library.folder.remove"), icon: Trash2, danger: true, hint: shortcutText("list-remove"), disabled: wait, run: () => setRemoving(folder) }],
      ],
    };
  };
  const list = useListSelection({
    ids: drawn.map((f) => f.id),
    multi: false,
    onOpen: (id) => {
      const folder = drawn.find((f) => f.id === id);
      const step = folder ? primaryOf(folder, can) : null;
      if (folder && step && !(busy && step !== "retry")) run(folder, step);
    },
    onDelete: ([id]) => {
      const folder = drawn.find((f) => f.id === id);
      if (folder && !busy) setRemoving(folder);
    },
    menuFor,
  });

  const row = (folder: LibraryFolder) => {
    const state = folderState(folder);
    const meta = folderMeta(folder);
    const facts = folderFacts(folder);
    const step = primaryOf(folder, can);
    const Icon = PRIMARY_ICON[step];
    const changed = folder.purpose === "games" && folder.state === "ready" && folder.changed === true;
    const label = t(PRIMARY_LABEL[step]);
    const looking = lookingAt === folder.label;
    const inside = folder.purpose === "games" ? nestedIn(folder, folders) : null;
    return (
      <li key={folder.id} className="fm-row" {...list.rowProps(folder.id)} data-state={folder.state} data-changed={changed ? "true" : undefined}>
        <HardDrive size={18} aria-hidden="true" className="folder-icon" />
        <div className="folder-text">
          <strong className="folder-name" title={folder.path}>
            {folder.label}
          </strong>
          <button type="button" className="fm-path" aria-label={t("folders.mgr.path.copy", { name: folder.label })} title={t("folders.mgr.path.title", { path: folder.path })} onClick={() => void copyPath(folder)}>
            {folder.path}
          </button>
          <span className="folder-meta">{looking ? t("folders.mgr.looking.one", { name: folder.label }) : meta}</span>
          {facts ? <span className="folder-meta fm-facts">{facts}</span> : null}
          {inside ? <span className="folder-meta fm-nested">{t("folders.mgr.nested", { name: inside })}</span> : null}
        </div>
        <span className="fm-badges">
          {/* Inside Add games the line under the name already says "Not looked through yet" in full; the badge would say it twice. */}
          {embedded && folder.state === "not_scanned" ? null : <Badge tone={state.tone}>{state.text}</Badge>}
          {changed ? (
            <span title={t("folders.mgr.changed.why")}>
              <Badge tone="warn">{t("folders.mgr.changed")}</Badge>
            </span>
          ) : null}
        </span>
        <div className="fm-actions" role="group" aria-label={t("folders.mgr.actions", { name: folder.label })}>
          <Button variant="secondary" icon={<Icon size={16} aria-hidden="true" />} aria-label={t("folders.mgr.for", { action: label, name: folder.label })} onClick={() => run(folder, step)} disabled={busy && step !== "retry"}>
            {label}
          </Button>
          <FolderMenu
            folder={folder}
            can={can}
            busy={busy}
            onContents={() => setInside(folder.label)}
            onOpen={() => void openIt(folder)}
            onLook={() => onLook(folder)}
            onRename={() => setRenaming(folder)}
            onPause={() => onSetEnabled(folder, !folder.enabled)}
            onRemove={() => setRemoving(folder)}
          />
        </div>
      </li>
    );
  };
  const dialogs = (
    <>
      {contentsOf ? (
        <FolderContentsWindow
          folder={contentsOf}
          onClose={() => setInside(null)}
          onLook={(f) => {
            setInside(null);
            onLook(f);
          }}
          onOpen={(f) => void openIt(f)}
          openFailed={openFailed?.label === contentsOf.label}
        />
      ) : null}
      {renaming ? (
        <RenameDialog
          folder={renaming}
          folders={folders}
          onClose={() => setRenaming(null)}
          onSave={async (name) => {
            await onRename(renaming, name);
            setRenaming(null);
            setInside(null);
            toast.push({ tone: "good", text: t("folders.rename.done", { name }), ttl: 4000 });
          }}
        />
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
    </>
  );
  const openError = openFailed ? (
    <ErrorParts what={t("folders.mgr.err.open.what", { name: openFailed.label })} safe={t("folders.mgr.err.open.safe")} next={t("folders.mgr.err.open.next")} calm={false}>
      <div className="error-actions">
        <Button onClick={() => setOpenFailed(null)}>{t("folders.mgr.err.dismiss")}</Button>
      </div>
    </ErrorParts>
  ) : null;

  if (embedded) {
    return (
      <section className="library-folders library-folders-embedded" aria-label={t("library.folders.title")}>
        <div className="library-folders-head">
          {busy ? (
            <span className="folder-strip-when" role="status">
              {lookingAt ? t("folders.mgr.looking.one", { name: lookingAt }) : t("library.folders.looking")}
            </span>
          ) : null}
          <Button icon={<FolderPlus size={18} aria-hidden="true" />} onClick={() => onAdd("games")} disabled={busy}>
            {t("library.folders.add")}
          </Button>
        </div>
        {openError}
        <ul className="folder-list">{games.map(row)}</ul>
        {dialogs}
      </section>
    );
  }
  return (
    <section className="library-folders" data-open={open ? "true" : "false"} aria-labelledby="library-folders-title">
      <div className="folder-strip">
        <h2 id="library-folders-title" className="folder-strip-title">
          {t("library.folders.strip")}
        </h2>
        {busy ? (
          <span className="folder-strip-when" role="status">
            {lookingAt ? t("folders.mgr.looking.one", { name: lookingAt }) : t("library.folders.looking")}
          </span>
        ) : lastScan !== null && games.some((f) => f.enabled) ? (
          <span className="folder-strip-when">{t("library.folders.looked", { when: relativeTime(lastScan) })}</span>
        ) : null}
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
              <Button icon={<FolderPlus size={18} aria-hidden="true" />} onClick={() => onAdd(purpose)} disabled={busy}>
                {t("library.folders.add")}
              </Button>
            </span>
          </div>
          {openError}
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
      {dialogs}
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
