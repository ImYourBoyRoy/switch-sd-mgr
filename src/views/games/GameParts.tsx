// ./src/views/games/GameParts.tsx
/**
 * The parts of one game, as the Game details panel shows them: the game itself, its update, and every extra (DLC) on its own row
 * with its number, its name when one is known, the end of its title id (copyable), its release, size and state. A game can have 100
 * or more extras, so the list has a count header, search, a state filter, sorting, select-many and paging. Names, numbers and states
 * are the engine's (core/titlenames.rs); the card stores no names for extras, so an unnamed one shows a plain stand-in.
 */
import { memo, useCallback, useMemo, useState } from "react";
import { Archive, Check, Copy } from "lucide-react";
import { t } from "../../i18n";
import { formatBytes } from "../../api/format";
import { extraName, nameSourceHint } from "../../api/partLabel";
import type { Game, GamePart, NamesDb } from "../../api/types";
import { Badge, SearchBox, SortSelect, StorageChip } from "../../components/kit";
import { extraRows, filterExtras, installedIds, sortExtras, summariseExtras } from "./partsModel";
import { partWords, updateTitle } from "./versionWords";
import type { ExtraRow, ExtraSort, ExtraState } from "./partsModel";

const PAGE = 30;
/** Search, sorting and the state filter appear once a list is long enough to need them. */
const TOOLS_FROM = 6;

/** The end of a title id with a button that copies the whole id. */
export function CopyId({ titleId, shortId }: { titleId: string; shortId?: string }) {
  const [copied, setCopied] = useState(false);
  const copy = () => {
    const done = () => {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    };
    try {
      void navigator.clipboard.writeText(titleId).then(done, () => undefined);
    } catch {
      /* no clipboard here: the full id is still shown under Every id */
    }
  };
  return (
    <button type="button" className="id-chip" onClick={copy} title={titleId} aria-label={t("parts.id.copy", { id: titleId })}>
      <code>{shortId ?? `…${titleId.slice(-4)}`}</code>
      {copied ? <Check size={12} aria-hidden="true" /> : <Copy size={12} aria-hidden="true" />}
      <span className="sr-only" aria-live="polite">
        {copied ? t("parts.id.copied") : ""}
      </span>
    </button>
  );
}

const stateBadge = (archived: boolean) =>
  archived ? (
    <Badge tone="warn" icon={<Archive size={12} aria-hidden="true" />}>
      {t("parts.state.archived")}
    </Badge>
  ) : (
    <Badge tone="good">{t("parts.state.installed")}</Badge>
  );


/** One row of the game itself or its update. */
function PartLine({ title, part, note }: { title: string; part: GamePart; note?: string }) {
  const archived = part.archived === true;
  return (
    <li className="part-line">
      <div className="part-line-main">
        <strong>{title}</strong>
        <span className="part-meta">
          <CopyId titleId={part.titleId} shortId={part.shortId} />
          {note ? <span>{note}</span> : null}
          <StorageChip storage={part.storage} />
        </span>
      </div>
      <div className="part-line-side">
        <span>{archived ? t("games.archived.size") : formatBytes(part.sizeBytes)}</span>
        {stateBadge(archived)}
      </div>
    </li>
  );
}

const ExtraItem = memo(function ExtraItem({ row, selectable, selected, onToggle }: { row: ExtraRow; selectable: boolean; selected: boolean; onToggle: (id: string) => void }) {
  const { part } = row;
  const hint = nameSourceHint(part.nameSource);
  return (
    <li className="extra-row" data-archived={row.archived ? "true" : undefined} data-selected={selected ? "true" : undefined}>
      {selectable ? <input type="checkbox" checked={selected} onChange={() => onToggle(part.titleId)} aria-label={t("extras.select", { name: row.label })} /> : <span />}
      <div className="extra-main">
        <span className="extra-title">
          {part.name ? <span className="extra-number">{t("extras.number", { number: row.number })}</span> : null}
          <strong>{row.label}</strong>
        </span>
        <span className="part-meta">
          <CopyId titleId={part.titleId} shortId={part.shortId} />
          <span>{partWords(part)}</span>
          <StorageChip storage={part.storage} />
          {hint ? <span className="extra-hint">{hint}</span> : null}
        </span>
      </div>
      <div className="part-line-side">
        <span>{row.archived ? t("games.archived.size") : formatBytes(part.sizeBytes)}</span>
        {stateBadge(row.archived)}
      </div>
    </li>
  );
});

/**
 * Every extra of a game: count and size, search, state filter and sort for long lists, a checkbox per row, and the removal actions.
 * `onRemove` gets the chosen title ids; nothing is removed here: the person sees a plan first.
 */
export function ExtrasList({ game, writable, names, onRemove }: { game: Game; writable: boolean; names: NamesDb | null; onRemove: (titleIds: string[]) => void }) {
  const rows = useMemo(() => extraRows(game.parts), [game.parts]);
  const summary = useMemo(() => summariseExtras(rows), [rows]);
  const [query, setQuery] = useState("");
  const [state, setState] = useState<ExtraState>("all");
  const [sort, setSort] = useState<ExtraSort>("number");
  const [selected, setSelected] = useState<ReadonlySet<string>>(new Set());
  const [shown, setShown] = useState(PAGE);
  const tools = rows.length >= TOOLS_FROM;
  const visible = useMemo(() => sortExtras(filterExtras(rows, query, state), sort), [rows, query, state, sort]);
  const page = visible.slice(0, shown);
  const allVisibleSelected = visible.length > 0 && visible.every((r) => selected.has(r.part.titleId));
  // Ticked rows whose files are already gone: removing only their leftover entries can be held back, which would block the whole removal.
  const selectedArchived = rows.filter((r) => r.archived && selected.has(r.part.titleId)).length;
  const toggle = useCallback(
    (id: string) =>
      setSelected((current) => {
        const next = new Set(current);
        if (next.has(id)) next.delete(id);
        else next.add(id);
        return next;
      }),
    [],
  );
  const selectVisible = () =>
    setSelected((current) => {
      const next = new Set(current);
      for (const r of visible) {
        if (allVisibleSelected) next.delete(r.part.titleId);
        else next.add(r.part.titleId);
      }
      return next;
    });
  const reset = (action: () => void) => {
    action();
    setShown(PAGE);
  };
  if (rows.length === 0) return null;
  const unnamed = summary.count - summary.named;
  const offline = names !== null && names.lastAttemptOk === false;
  const stateOptions: Array<{ id: ExtraState; label: string }> = [
    { id: "all", label: t("extras.filter.all", { count: summary.count }) },
    { id: "installed", label: t("extras.filter.installed", { count: summary.installed }) },
    ...(summary.archived > 0 ? [{ id: "archived" as const, label: t("extras.filter.archived", { count: summary.archived }) }] : []),
  ];
  const sortOptions: Array<{ id: ExtraSort; label: string }> = [
    { id: "number", label: t("extras.sort.number") },
    { id: "name", label: t("extras.sort.name") },
    { id: "size", label: t("extras.sort.size") },
  ];
  return (
    <section className="drawer-section extras" aria-labelledby="extras-title">
      <h3 id="extras-title">{t("extras.header", { count: summary.count, size: formatBytes(summary.sizeBytes) })}</h3>
      {summary.archived > 0 ? <p className="drawer-note">{t("extras.summary", { installed: summary.installed, archived: summary.archived })}</p> : null}
      {tools ? (
        <div className="extras-tools">
          <SearchBox value={query} onChange={(v) => reset(() => setQuery(v))} placeholder={t("extras.search")} />
          <div className="seg" role="group" aria-label={t("extras.filter.label")}>
            {stateOptions.map((o) => (
              <button key={o.id} type="button" className="btn-secondary" aria-pressed={state === o.id} onClick={() => reset(() => setState(o.id))}>
                {o.label}
              </button>
            ))}
          </div>
          <SortSelect<ExtraSort> label={t("extras.sort.label")} value={sort} onChange={(v) => reset(() => setSort(v))} options={sortOptions} />
        </div>
      ) : null}
      {writable ? (
        <div className="select-bar extras-bar" role="group" aria-label={t("extras.bar")}>
          <label className="switch-row">
            <input type="checkbox" checked={allVisibleSelected} onChange={selectVisible} disabled={visible.length === 0} /> {t("extras.selectAll", { count: visible.length })}
          </label>
          <span className="select-count" aria-live="polite">
            {t("select.count", { count: selected.size })}
          </span>
          <span className="toolbar-end">
            <button type="button" className="btn-danger" disabled={selected.size === 0} onClick={() => onRemove([...selected])}>
              {t("extras.removeSelected", { count: selected.size })}
            </button>
            <button type="button" className="btn-secondary" disabled={summary.installed === 0} onClick={() => onRemove(installedIds(rows))}>
              {t("extras.removeAll", { count: summary.installed })}
            </button>
          </span>
        </div>
      ) : null}
      {writable && selectedArchived > 0 ? <p className="drawer-note">{t("extras.selected.archived", { count: selectedArchived })}</p> : null}
      {visible.length === 0 ? (
        <p className="drawer-note">{t("extras.none")}</p>
      ) : (
        <ul className="extra-list">
          {page.map((row) => (
            <ExtraItem key={row.part.titleId} row={row} selectable={writable} selected={selected.has(row.part.titleId)} onToggle={toggle} />
          ))}
        </ul>
      )}
      {visible.length > page.length ? (
        <button type="button" className="btn-secondary" onClick={() => setShown((n) => n + PAGE)}>
          {t("extras.more", { count: Math.min(PAGE, visible.length - page.length), left: visible.length - page.length })}
        </button>
      ) : null}
      {unnamed > 0 ? <p className="drawer-note">{names?.state === "ready" ? (offline ? t("extras.names.offline") : t("extras.names.some")) : t("extras.names.off")}</p> : null}
    </section>
  );
}

/** The parts of a game: the game itself, its update (or the archived one) and the extras. */
export function GameParts({ game, writable, names, onRemoveExtras }: { game: Game; writable: boolean; names: NamesDb | null; onRemoveExtras: (titleIds: string[]) => void }) {
  const base = game.parts.find((p) => p.kind === "base");
  const update = game.parts.find((p) => p.kind === "update");
  return (
    <>
      <section className="drawer-section" aria-labelledby="parts-title">
        <h3 id="parts-title">{t("parts.title")}</h3>
        <ul className="part-lines">
          {base ? <PartLine title={t("drawer.game")} part={base} note={partWords(base)} /> : null}
          {update ? <PartLine title={updateTitle(update)} part={update} note={partWords(update)} /> : null}
          {!update ? (
            <li className="part-line part-line-empty">
              <span>{t("parts.noUpdate")}</span>
            </li>
          ) : null}
        </ul>
      </section>
      <ExtrasList game={game} writable={writable} names={names} onRemove={onRemoveExtras} />
    </>
  );
}

/** The full ids, for people who need them (copy and paste into another tool). */
export function EveryId({ game }: { game: Game }) {
  return (
    <pre className="details-box">
      {[`${t("parts.id.game")} ${game.id}`, ...game.parts.map((p) => `${p.kind === "base" ? t("drawer.game") : p.kind === "update" ? t("drawer.update", { version: p.displayVersion ?? "" }) : extraName(p)}  ${p.titleId}  v${p.version}`)].join("\n")}
    </pre>
  );
}
