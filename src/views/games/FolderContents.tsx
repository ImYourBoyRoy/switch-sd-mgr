// ./src/views/games/FolderContents.tsx
/**
 * The Contents window of one games folder: what the last look through found there, grouped by game (the game, its update, its extras) with name, id,
 * version, kind and size per row, the file's name and where it lives, filters with counts (Everything, Games, Updates, Extras, Not recognised), a search,
 * a sort, the totals, and a plain reason for every file that could not be identified. It reads the saved index only: opening it scans nothing and hashes
 * nothing, and it changes no file. The list is windowed (only the rows on screen are drawn), so a folder of thousands stays smooth.
 */
import { memo, useEffect, useMemo, useState } from "react";
import { Copy, FolderOpen, Search, SearchX, X } from "lucide-react";
import { useListSelection } from "../../components/native/useListSelection";
import type { RowMenu, RowNative } from "../../components/native/useListSelection";
import { useAppActions } from "../../hooks/useAppActions";
import { parentOf } from "../../lib/nativeDrop";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { formatBytes, relativeTime } from "../../api/format";
import type { FolderContentFilter, FolderContentRow, LibraryFolder } from "../../api/types";
import { Badge, Button, EmptyState, ErrorPanel, ErrorParts, FilterChips, Modal, SearchBox, SortSelect, useToast } from "../../components/kit";
import { visibleRange } from "./libraryModel";
import { CONTENT_FILTER_IDS, CONTENT_HEADER_REM, CONTENT_ROW_REM, CONTENT_PAGE, CONTENT_SORT_IDS, buildContentEntries, contentVersionWords, idWords, kindWords, layoutOfContents, placeWords, reasonWords } from "./folderContentsModel";
import type { ContentEntry } from "./folderContentsModel";
import { copyText } from "./copyText";
import { useFolderContents } from "./useFolderContents";

const KIND_TONE: Record<FolderContentRow["kind"], "good" | "info" | "neutral" | "warn"> = { base: "good", update: "info", extra: "neutral", unrecognised: "warn" };

function rootFontPx(): number {
  if (typeof window === "undefined") return 16;
  const value = parseFloat(window.getComputedStyle(document.documentElement).fontSize);
  return Number.isFinite(value) && value > 0 ? value : 16;
}

const rowKeyOf = (row: FolderContentRow) => `${row.path}|${row.titleId ?? ""}`;

const ContentRow = memo(function ContentRow({ row, onCopy, native }: { row: FolderContentRow; onCopy: (row: FolderContentRow) => void; native?: RowNative }) {
  const unrecognised = row.kind === "unrecognised";
  const second = unrecognised ? reasonWords(row.reason) : `${row.file} · ${placeWords(row)}`;
  return (
    <div className="fc-row" role="listitem" {...native?.rowProps(rowKeyOf(row))} data-kind={row.kind} data-damaged={row.damaged ? "true" : undefined} style={{ height: `${CONTENT_ROW_REM}rem` }}>
      <span className="fc-kind">
        <Badge tone={KIND_TONE[row.kind]}>{kindWords(row.kind)}</Badge>
      </span>
      <span className="fc-main" title={row.path}>
        <span className="fc-name">
          {row.label}
          {row.partName && row.kind === "extra" ? <span className="fc-part"> · {row.partName}</span> : null}
          {row.damaged && !unrecognised ? <span className="fc-flag"> · {t("folders.contents.damaged")}</span> : null}
          {row.compressed ? <span className="fc-flag"> · {t("folders.contents.compressed")}</span> : null}
        </span>
        <span className="fc-where">{second}</span>
        {unrecognised && row.problem ? <span className="sr-only">{t("folders.contents.details", { text: row.problem })}</span> : null}
      </span>
      <span className="fc-id num" title={idWords(row)}>
        {idWords(row)}
      </span>
      <span className="fc-version">{contentVersionWords(row)}</span>
      <span className="fc-size num" title={row.titlesInFile > 1 ? t("folders.contents.shared", { count: row.titlesInFile }) : undefined}>
        {formatBytes(row.sizeBytes)}
      </span>
      <button type="button" className="btn-ghost icon-only fc-copy" aria-label={t("folders.contents.copy.named", { file: row.file })} title={t("folders.contents.copy")} onClick={() => onCopy(row)}>
        <Copy size={16} aria-hidden="true" />
      </button>
    </div>
  );
});

function GroupHeader({ entry, last }: { entry: Extract<ContentEntry, { kind: "header" }>; last: boolean }) {
  return (
    <div className="fc-group" role="presentation" style={{ height: `${CONTENT_HEADER_REM}rem` }}>
      <h3>{entry.title}</h3>
      {entry.titleId ? <span className="fc-group-id num">{entry.titleId}</span> : null}
      {entry.unrecognised ? <span className="fc-group-note">{t("folders.contents.group.note")}</span> : null}
      <span className="fc-group-count">{last ? t("folders.contents.group.items", { count: entry.rows }) : ""}</span>
    </div>
  );
}

export interface FolderContentsWindowProps {
  folder: LibraryFolder;
  onClose: () => void;
  /** Look through only this folder (the window closes first; the screen shows the progress). */
  onLook: (folder: LibraryFolder) => void;
  /** Open the folder in the computer's file manager. */
  onOpen: (folder: LibraryFolder) => void;
  /** The last "Open folder" of this folder failed: say so here too, in three parts. */
  openFailed?: boolean;
}

export function FolderContentsWindow({ folder, onClose, onLook, onOpen, openFailed = false }: FolderContentsWindowProps) {
  const contents = useFolderContents(folder.label);
  const toast = useToast();
  // The folder as the engine just described it (state, free space, whether it changed), else the row the window was opened from.
  const shown = contents.view?.folder ?? folder;
  const counts = contents.counts;
  const looked = shown.state !== "not_scanned" && shown.state !== "not_scanned_here";
  const filtered = contents.filter !== "all" || contents.query.trim() !== "";

  const copy = async (row: FolderContentRow) => {
    toast.push({ tone: "neutral", text: (await copyText(row.path)) ? t("folders.mgr.path.copied") : t("folders.mgr.path.copyFailed"), ttl: 3000 });
  };

  // The windowed list.
  const [scroller, setScroller] = useState<HTMLDivElement | null>(null);
  const [size, setSize] = useState({ height: 480, rem: 16 });
  const [scrollTop, setScrollTop] = useState(0);
  useEffect(() => {
    if (!scroller || typeof ResizeObserver === "undefined") return;
    const measure = () => setSize({ height: scroller.clientHeight || 480, rem: rootFontPx() });
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(scroller);
    return () => observer.disconnect();
  }, [scroller]);
  const entries = useMemo(() => buildContentEntries(contents.rows), [contents.rows]);
  const { openFolder } = useAppActions();
  const layout = useMemo(() => layoutOfContents(entries, CONTENT_ROW_REM * size.rem, CONTENT_HEADER_REM * size.rem), [entries, size.rem]);
  const range = visibleRange(layout, scrollTop, size.height);
  const slice = entries.slice(range.start, range.end);
  // The file rows can be walked with the arrow keys and have a context menu (copy the path or the file name, open the folder the file is in). They are only read here: nothing changes a file.
  const fileRows = useMemo(() => entries.flatMap((entry) => (entry.kind === "header" ? [] : [entry.row])), [entries]);
  const rendered = slice.flatMap((entry) => (entry.kind === "header" ? [] : [rowKeyOf(entry.row)]));
  const menuFor = (id: string): RowMenu | null => {
    const row = fileRows.find((r) => rowKeyOf(r) === id);
    if (!row) return null;
    const home = parentOf(row.path);
    return {
      label: t("native.menu.label", { name: row.file }),
      groups: [
        [{ id: "copy-path", label: t("native.menu.copyPath"), icon: Copy, run: () => void copy(row) }],
        [home ? { id: "open", label: t("native.menu.openItsFolder"), icon: FolderOpen, run: () => openFolder(home) } : null],
      ],
    };
  };
  const nav = useListSelection({
    ids: fileRows.map(rowKeyOf),
    rendered,
    multi: false,
    menuFor,
    reveal: (id) => {
      const at = entries.findIndex((entry) => entry.kind !== "header" && rowKeyOf(entry.row) === id);
      if (at < 0 || !scroller || (at >= range.start && at < range.end)) return;
      scroller.scrollTop = Math.max(0, (layout.offsets[at] ?? 0) - (size.height - CONTENT_ROW_REM * size.rem) / 2);
    },
  });
  // A new filter, search or sort starts at the top.
  useEffect(() => {
    if (scroller) scroller.scrollTop = 0;
    setScrollTop(0);
  }, [scroller, contents.filter, contents.query, contents.sort]);
  // The header of a group shows its file count once all of that group's rows are loaded (the last header, or any header before another).
  const lastHeader = (index: number) => {
    const next = entries.slice(index + 1).findIndex((e) => e.kind === "header");
    return next !== -1 || contents.remaining === 0;
  };

  const choices = CONTENT_FILTER_IDS.filter((id) => id === "all" || id === contents.filter || (counts ? counts[id === "games" ? "games" : id === "updates" ? "updates" : id === "extras" ? "extras" : "unrecognised"] > 0 : false)).map((id) => ({
    id,
    label: t(`folders.contents.filter.${id}` as StringKey),
    count: counts ? (id === "all" ? counts.rows : id === "games" ? counts.games : id === "updates" ? counts.updates : id === "extras" ? counts.extras : counts.unrecognised) : undefined,
  }));

  const when = shown.lastScan !== null ? relativeTime(shown.lastScan) : null;
  const title = t("folders.contents.title", { name: folder.label });
  const unreachable = shown.state === "unreachable" || shown.reachable === false;
  const paused = shown.state === "paused" || !shown.enabled;
  const changed = shown.changed === true;
  const emptyFolder = looked && counts !== null && counts.rows === 0;
  const noMatch = looked && counts !== null && counts.rows > 0 && !contents.loading && contents.rows.length === 0;
  const resetFilters = () => {
    contents.setFilter("all");
    contents.setQuery("");
  };

  return (
    <Modal label={title} onClose={onClose} className="folder-contents">
      <header className="fc-head">
        <div className="fc-titles">
          <h2>{title}</h2>
          <p className="fc-path" title={folder.path}>
            {folder.path}
          </p>
        </div>
        <div className="fc-head-actions">
          <Button size="sm" icon={<FolderOpen size={16} aria-hidden="true" />} onClick={() => onOpen(folder)} aria-label={t("folders.mgr.for", { action: t("folders.contents.open"), name: folder.label })}>
            {t("folders.contents.open")}
          </Button>
          <Button size="sm" variant={!looked || changed ? "primary" : "secondary"} icon={<Search size={16} aria-hidden="true" />} onClick={() => onLook(folder)} disabled={unreachable || paused} aria-label={t("folders.mgr.for", { action: t("folders.contents.look"), name: folder.label })}>
            {t("folders.contents.look")}
          </Button>
          <button type="button" className="btn-ghost icon-only" onClick={onClose} aria-label={t("common.close")}>
            <X size={18} aria-hidden="true" />
          </button>
        </div>
      </header>

      {openFailed ? <ErrorParts what={t("folders.mgr.err.open.what", { name: folder.label })} safe={t("folders.mgr.err.open.safe")} next={t("folders.mgr.err.open.next")} calm={false} /> : null}
      {contents.error ? (
        <ErrorPanel error={contents.error.kind === "unsupported" ? { kind: "unknown", detail: contents.error.detail } : contents.error} onRetry={contents.reload} />
      ) : null}

      {!contents.error && looked ? (
        <p className="fc-lede">
          {changed ? t("folders.contents.stale", { when: when ?? "" }) : when ? `${t("folders.contents.looked", { when })} ${t("folders.contents.lede")}` : t("folders.contents.lede")}
        </p>
      ) : null}
      {unreachable && !contents.error ? (
        <p className="fc-note" data-tone="warn" role="status">
          {t("folders.contents.unreachable")} <button type="button" className="btn-quiet" onClick={contents.reload}>{t("common.tryAgain")}</button>
        </p>
      ) : null}
      {paused && !unreachable && !contents.error ? (
        <p className="fc-note" role="status">
          {t("folders.contents.paused")}
        </p>
      ) : null}

      {contents.loading && !contents.view ? (
        <p className="fc-loading" role="status" aria-busy="true">
          {t("folders.contents.loading", { name: folder.label })}
        </p>
      ) : null}

      {contents.view && !looked ? (
        <EmptyState icon={<Search size={28} aria-hidden="true" />} title={t("folders.contents.never.title")} body={t("folders.contents.never.body")} />
      ) : null}
      {emptyFolder ? <EmptyState icon={<FolderOpen size={28} aria-hidden="true" />} title={t("folders.contents.empty.title")} body={t("folders.contents.empty.body")} /> : null}

      {looked && counts !== null && counts.rows > 0 ? (
        <>
          <div className="fc-summary">
            <span className="fc-counts">{t("folders.contents.counts", { files: counts.files, size: formatBytes(contents.view?.sizeBytes ?? 0) })}</span>
            {counts.damaged > 0 ? <Badge tone="danger">{t("library.folder.damaged", { count: counts.damaged })}</Badge> : null}
          </div>
          <div className="fc-toolbar">
            <FilterChips<FolderContentFilter> label={t("folders.contents.filter.label")} choices={choices} value={contents.filter} onChange={contents.setFilter} />
            <SearchBox value={contents.query} onChange={contents.setQuery} placeholder={t("folders.contents.search")} />
            <SortSelect label={t("folders.contents.sort.label")} value={contents.sort} onChange={contents.setSort} options={CONTENT_SORT_IDS.map((id) => ({ id, label: t(`folders.contents.sort.${id}` as StringKey) }))} />
          </div>
          <p className="fc-results" aria-live="polite">
            {contents.view && contents.rows.length < contents.view.matched ? t("folders.contents.showing", { shown: contents.rows.length, matched: contents.view.matched, size: formatBytes(contents.view.matchedBytes) }) : filtered && contents.view ? t("folders.contents.matched", { matched: contents.view.matched, size: formatBytes(contents.view.matchedBytes) }) : ""}
          </p>
          {noMatch ? (
            <EmptyState icon={<SearchX size={28} aria-hidden="true" />} title={t("folders.contents.noMatch.title")} body={t("folders.contents.noMatch.body")} action={<Button onClick={resetFilters}>{t("folders.contents.noMatch.action")}</Button>} />
          ) : (
            <div ref={setScroller} className="fc-scroll" data-testid="folder-contents-scroll" onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)} tabIndex={-1}>
              <div className="fc-head-row" aria-hidden="true">
                <span />
                <span>{t("folders.contents.col.name")}</span>
                <span className="fc-id">{t("folders.contents.col.id")}</span>
                <span className="fc-version">{t("folders.contents.col.version")}</span>
                <span className="fc-size">{t("folders.contents.col.size")}</span>
                <span />
              </div>
              <div className="fc-space" style={{ height: layout.total }}>
                <div role="list" aria-label={t("folders.contents.list", { name: folder.label })} className="fc-list" style={{ position: "absolute", top: layout.offsets[range.start] ?? 0, left: 0, right: 0 }}>
                  {slice.map((entry, i) => (entry.kind === "header" ? <GroupHeader key={`h-${entry.key}-${range.start + i}`} entry={entry} last={lastHeader(range.start + i)} /> : <ContentRow key={rowKeyOf(entry.row)} row={entry.row} onCopy={copy} native={nav} />))}
                </div>
              </div>
            </div>
          )}
          <div className="fc-foot">
            {contents.remaining > 0 ? (
              <Button onClick={contents.more} busy={contents.loadingMore} disabled={contents.loadingMore}>
                {t("folders.contents.more", { count: Math.min(CONTENT_PAGE, contents.remaining) })}
              </Button>
            ) : contents.rows.length > 0 ? (
              <span className="fc-done">{t("folders.contents.more.done")}</span>
            ) : null}
            <span className="fc-not-listed">{t("folders.contents.notListed")}</span>
          </div>
        </>
      ) : null}
    </Modal>
  );
}
