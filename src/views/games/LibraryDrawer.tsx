// ./src/views/games/LibraryDrawer.tsx
/**
 * The detail drawer of one library game: its picture and maker, what your folders are missing, what the card holds, the parts of the game
 * (the game, its update and every extra as its own row, the same numbers, names, stand-ins and ids as the card's Game details) and every file
 * with its folder. Browsing: "Add to card". Choosing (the Add games step): every part is tickable. File paths appear only here, in a tooltip.
 */
import { memo, useEffect, useMemo, useState } from "react";
import { AlertTriangle } from "lucide-react";
import { t } from "../../i18n";
import { formatBytes } from "../../api/format";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import { extraName, nameSourceHint } from "../../api/partLabel";
import type { GamePart, LibraryGameDetail, LibraryPart, UiError } from "../../api/types";
import { Badge, Disclosure, Drawer, ErrorPanel, SearchBox, SortSelect } from "../../components/kit";
import { CopyId } from "./GameParts";
import { LibraryCover, tagText } from "./LibraryRows";
import { cardVersionText, summaryText, toggledPart, ticked, visibleTags, TAG_TONE } from "./libraryModel";
import { partWords, updateTitle } from "./versionWords";
import type { Choice } from "./libraryModel";
import { extraRows, filterExtras, sortExtras, summariseExtras } from "./partsModel";
import type { ExtraSort } from "./partsModel";

const PAGE = 30;
const TOOLS_FROM = 6;

/** A library extra as the extras model reads it (names, numbers and sizes are the engine's). */
const asPart = (p: LibraryPart): GamePart => ({ titleId: p.titleId, kind: "extra", version: p.version, storage: "card", sizeBytes: p.sizeBytes, name: p.name, nameSource: p.nameSource, number: p.number, shortId: p.shortId, release: p.release });

interface LineProps {
  title: string;
  part: LibraryPart;
  choosing: boolean;
  checked: boolean;
  onToggle: (titleId: string) => void;
  cardLabel?: string;
  withCard: boolean;
}

/** The status of a part against the card, in words. */
function PartState({ part, withCard }: { part: LibraryPart; withCard: boolean }) {
  if (part.damaged) return <Badge tone="danger">{t("library.drawer.damaged.plain")}</Badge>;
  if (!part.inLibrary) return <Badge tone="warn">{t("library.part.cardOnly")}</Badge>;
  if (!withCard) return <Badge tone="neutral">{t("library.part.inLibrary")}</Badge>;
  return part.addable ? <Badge tone="info">{t("library.parts.addable")}</Badge> : <Badge tone="good">{t("library.parts.have")}</Badge>;
}

const PartLine = memo(function PartLine({ title, part, choosing, checked, onToggle, withCard }: LineProps) {
  return (
    <li className="part-line lib-part" data-choosing={choosing ? "true" : undefined}>
      {choosing ? <input type="checkbox" checked={checked} disabled={!part.inLibrary || part.damaged} onChange={() => onToggle(part.titleId)} aria-label={t("library.part.select", { name: title })} /> : null}
      <div className="part-line-main">
        <strong>{title}</strong>
        <span className="part-meta">
          <CopyId titleId={part.titleId} shortId={part.shortId} />
          <span>{partWords(part)}</span>
          {withCard && part.onCard ? <span>{t("library.drawer.cardLabel", { version: cardVersionText(part.kind === "update" ? "update" : "base", part.cardVersion) })}</span> : withCard ? <span>{t("library.drawer.notOnCard")}</span> : null}
        </span>
      </div>
      <div className="part-line-side">
        <span>{formatBytes(part.sizeBytes)}</span>
        <PartState part={part} withCard={withCard} />
      </div>
    </li>
  );
});

const ExtraLine = memo(function ExtraLine({ part, number, label, choosing, checked, onToggle, withCard }: { part: LibraryPart; number: number; label: string; choosing: boolean; checked: boolean; onToggle: (id: string) => void; withCard: boolean }) {
  const hint = nameSourceHint(part.nameSource);
  return (
    <li className="extra-row lib-part" data-selected={checked ? "true" : undefined}>
      {choosing ? <input type="checkbox" checked={checked} disabled={!part.inLibrary || part.damaged} onChange={() => onToggle(part.titleId)} aria-label={t("library.part.select", { name: label })} /> : <span />}
      <div className="extra-main">
        <span className="extra-title">
          {part.name ? <span className="extra-number">{t("extras.number", { number })}</span> : null}
          <strong>{label}</strong>
        </span>
        <span className="part-meta">
          <CopyId titleId={part.titleId} shortId={part.shortId} />
          {part.inLibrary ? <span title={part.file}>{part.folder}</span> : null}
          {hint ? <span className="extra-hint">{hint}</span> : null}
        </span>
      </div>
      <div className="part-line-side">
        <span>{part.inLibrary ? formatBytes(part.sizeBytes) : ""}</span>
        <PartState part={part} withCard={withCard} />
      </div>
    </li>
  );
});

/** The extras of a game, searchable and sortable once there are many, with a tick per extra when choosing. */
function LibraryExtras({ detail, choosing, ticks, onToggle, withCard }: { detail: LibraryGameDetail; choosing: boolean; ticks: ReadonlySet<string>; onToggle: (id: string) => void; withCard: boolean }) {
  const byId = useMemo(() => new Map(detail.extras.map((p) => [p.titleId, p])), [detail.extras]);
  const rows = useMemo(() => extraRows(detail.extras.map(asPart)), [detail.extras]);
  const summary = useMemo(() => summariseExtras(rows), [rows]);
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<ExtraSort>("number");
  const [shown, setShown] = useState(PAGE);
  const visible = useMemo(() => sortExtras(filterExtras(rows, query, "all"), sort), [rows, query, sort]);
  if (rows.length === 0) return null;
  const page = visible.slice(0, shown);
  const known = detail.extrasSummary;
  return (
    <section className="drawer-section extras" aria-labelledby="lib-extras-title">
      <h3 id="lib-extras-title">{t("extras.header", { count: rows.length, size: formatBytes(detail.extrasSummary.sizeBytes || summary.sizeBytes) })}</h3>
      <p className="drawer-note">{t("library.extras.of", { have: known.have, known: known.known })}</p>
      {rows.length >= TOOLS_FROM ? (
        <div className="extras-tools">
          <SearchBox value={query} onChange={(v) => { setQuery(v); setShown(PAGE); }} placeholder={t("extras.search")} />
          <SortSelect<ExtraSort> label={t("extras.sort.label")} value={sort} onChange={setSort} options={[{ id: "number", label: t("extras.sort.number") }, { id: "name", label: t("extras.sort.name") }, { id: "size", label: t("extras.sort.size") }]} />
        </div>
      ) : null}
      {visible.length === 0 ? (
        <p className="drawer-note">{t("extras.none")}</p>
      ) : (
        <ul className="extra-list">
          {page.map((row) => {
            const part = byId.get(row.part.titleId);
            return part ? <ExtraLine key={part.titleId} part={part} number={row.number} label={extraName(row.part, row.number)} choosing={choosing} checked={ticks.has(part.titleId)} onToggle={onToggle} withCard={withCard} /> : null;
          })}
        </ul>
      )}
      {visible.length > page.length ? (
        <button type="button" className="btn-secondary" onClick={() => setShown((n) => n + PAGE)}>
          {t("extras.more", { count: Math.min(PAGE, visible.length - page.length), left: visible.length - page.length })}
        </button>
      ) : null}
    </section>
  );
}

export interface LibraryDrawerProps {
  applicationId: string;
  /** The card the games are compared with, when there is one. */
  cardId?: string;
  cardLabel?: string;
  onClose: () => void;
  /** Browsing: the primary button adds this game to the card (null hides it). */
  onAdd?: (applicationId: string) => void;
  /** Choosing: the choice for this game and how it changes (tick boxes appear). */
  choice?: Choice;
  onChoice?: (applicationId: string, choice: Choice | null) => void;
}

export function LibraryDrawer({ applicationId, cardId, cardLabel, onClose, onAdd, choice, onChoice }: LibraryDrawerProps) {
  const api = useGamesApi();
  const [detail, setDetail] = useState<LibraryGameDetail | null>(null);
  const [error, setError] = useState<UiError | null>(null);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    let live = true;
    setDetail(null);
    setError(null);
    api.libraryGame(applicationId, cardId).then(
      (found) => live && setDetail(found),
      (raw) => live && setError(toUiError(raw)),
    );
    return () => {
      live = false;
    };
  }, [api, applicationId, cardId, attempt]);
  const choosing = onChoice !== undefined;
  const parts = useMemo(() => (detail ? [detail.base, detail.update, ...detail.extras].filter((p): p is LibraryPart => p !== undefined) : []), [detail]);
  const defaults = useMemo(() => new Set(parts.filter((p) => p.selectedByDefault).map((p) => p.titleId)), [parts]);
  const ticks = useMemo(() => ticked(parts, defaults, choice), [parts, defaults, choice]);
  const toggle = (titleId: string) => onChoice?.(applicationId, toggledPart([...defaults], choice, titleId));
  const withCard = Boolean(cardId && detail?.game.card);
  const game = detail?.game;
  const label = game?.label ?? t(error ? "library.drawer.unavailable" : "common.loading");
  return (
    <Drawer label={label} onClose={onClose}>
      {error ? <ErrorPanel error={error} onRetry={() => setAttempt((n) => n + 1)} /> : null}
      {game && detail ? (
        <>
          <div className="drawer-head">
            <LibraryCover game={game} size="lg" />
            <div>
              {game.publisher ? <p className="drawer-sub">{t("drawer.publisher", { name: game.publisher })}</p> : null}
              <p className="drawer-sub">{summaryText(game)}</p>
              <p className="drawer-sub">{t("library.drawer.size", { size: formatBytes(game.sizeBytes) })}</p>
              <span className="lib-tags">
                {visibleTags(game, "library", 4).map((tag) => (
                  <Badge key={tag} tone={TAG_TONE[tag]}>
                    {tagText(tag, cardLabel)}
                  </Badge>
                ))}
              </span>
            </div>
          </div>
          {game.nameSource === "title_id" ? <p className="drawer-note">{t("library.drawer.nameNone")}</p> : game.nameSource === "online" ? <p className="drawer-note">{t("library.drawer.nameOnline")}</p> : null}
          <Missing detail={detail} />
          {withCard && game.card ? (
            <section className="drawer-section">
              <h3>{t("library.drawer.card")}</h3>
              <p>{game.card.onCard ? t("library.drawer.card.has", { base: cardVersionText("base", game.card.baseVersion), update: cardVersionText("update", game.card.updateVersion), extras: game.card.extras }) : t("library.drawer.card.none")}</p>
            </section>
          ) : null}
          {onAdd && game.card && !game.card.cantAdd && (game.card.newToCard || game.card.updateReady || game.card.extrasToAdd > 0) ? (
            <section className="drawer-section">
              <div className="drawer-actions">
                <button type="button" className="btn-primary" onClick={() => onAdd(game.id)}>
                  {t("library.drawer.add")}
                </button>
              </div>
              <p className="drawer-note">{t("library.drawer.add.note")}</p>
            </section>
          ) : null}
          {choosing ? <p className="drawer-note">{t("add.pick.parts.hint")}</p> : null}
          <section className="drawer-section" aria-labelledby="lib-parts-title">
            <h3 id="lib-parts-title">{t("library.parts.title")}</h3>
            <ul className="part-lines">
              {detail.base ? <PartLine title={t("library.parts.game")} part={detail.base} choosing={choosing} checked={ticks.has(detail.base.titleId)} onToggle={toggle} withCard={withCard} /> : null}
              {detail.update ? <PartLine title={updateTitle(detail.update)} part={detail.update} choosing={choosing} checked={ticks.has(detail.update.titleId)} onToggle={toggle} withCard={withCard} /> : null}
              {!detail.update ? (
                <li className="part-line part-line-empty">
                  <span>{t("parts.noUpdate")}</span>
                </li>
              ) : null}
            </ul>
          </section>
          <LibraryExtras detail={detail} choosing={choosing} ticks={ticks} onToggle={toggle} withCard={withCard} />
          <Disclosure label={t("library.drawer.where")}>
            <ul className="lib-files">
              {detail.files.map((f) => (
                <li key={f.path} title={f.path}>
                  <span className="lib-file-name">{t("library.drawer.found", { folder: f.folder, file: f.file })}</span>
                  <span className="lib-file-meta">
                    {formatBytes(f.sizeBytes)}
                    {f.compressed ? ` · ${t("library.drawer.compressed")}` : ""}
                  </span>
                  {f.damaged ? (
                    <span className="lib-file-bad">
                      <AlertTriangle size={14} aria-hidden="true" /> {f.problem ? t("library.drawer.damaged", { problem: f.problem }) : t("library.drawer.damaged.plain")}
                    </span>
                  ) : null}
                </li>
              ))}
            </ul>
          </Disclosure>
          {choosing ? (
            <div className="drawer-actions">
              <button type="button" className="btn-primary" onClick={onClose}>
                {t("add.pick.parts.done")}
              </button>
            </div>
          ) : null}
        </>
      ) : null}
    </Drawer>
  );
}

/** What your folders are missing for this game, in sentences (never "0 files" or a code). */
function Missing({ detail }: { detail: LibraryGameDetail }) {
  const { game } = detail;
  const lines: string[] = [];
  if (game.tags.includes("no_base")) lines.push(t("library.drawer.missing.nobase"));
  if (game.card?.libraryMissingUpdate) lines.push(t("library.drawer.missing.update", { version: cardVersionText("update", game.card.updateVersion) }));
  else if (game.tags.includes("missing_update")) lines.push(t("library.drawer.missing.needs"));
  if (game.card && game.card.extrasOnlyOnCard > 0) lines.push(t("library.drawer.missing.extras", { count: game.card.extrasOnlyOnCard }));
  return (
    <section className="drawer-section">
      <h3>{t("library.drawer.missing")}</h3>
      {lines.length === 0 ? <p>{t("library.drawer.missing.none")}</p> : lines.map((line) => <p key={line}>{line}</p>)}
    </section>
  );
}
