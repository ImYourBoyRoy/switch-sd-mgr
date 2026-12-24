/**
 * Make room: what is using the card (the space map), one list of what can be removed (games not played in a while, and the empty folders), and a fixed
 * summary beside it. Every row is ticked in the same list; the summary (a rail on a wide window, a bar at the foot of a narrow one) says what the ticks
 * free and holds the one button, in the same place whatever is ticked, so nothing jumps. Nothing is removed without a plan the person confirms: games
 * go through the remove flow, the empty folders through the tidy plan, one after the other. A card whose games live in the console's own storage
 * (`facts.games`) shows the space only, with one plain line and no button. The leftovers that are not ticked here are listed below, read only, with one line that says where they are looked at and fixed (Card health).
 */
import { useMemo, useState } from "react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { formatBytes } from "../../api/format";
import { useGamesApi } from "../../api/gamesApi";
import type { Advice, Game, Leftover, RemoveItem } from "../../api/types";
import { Button, EmptyState, ErrorPanel, ListSection, LoadingPanel, ScreenHead, SpaceBar, StepChecklist, SummaryPanel } from "../../components/kit";
import type { ChecklistRow, SpaceSegment } from "../../components/kit";
import { ActionFlow } from "./ActionFlow";
import type { ActionRequest } from "./ActionFlow";
import { RemoveFlow } from "./RemoveFlow";
import { LookOnlyNote } from "./LookOnlyNote";
import { useCardData, useGames } from "./GamesContext";

/** The bytes an idea would free. "folders" counts folders and markers (not bytes), and "balance" frees nothing: neither is a size. */
export function freeableBytes(advice: readonly Advice[]): number {
  return advice.filter((a) => a.kind !== "folders" && a.kind !== "balance").reduce((sum, a) => sum + a.savesBytes, 0);
}

/** What the row of a leftover says under its name: the usual line, or, when only some of the empty folders can be removed here, one short sentence that says which. */
export function leftoverSub(l: Leftover): string {
  // The ones on the memory card have their own clean-up in Card health: the sentence says so (and never that they "stay" when they can be removed there).
  if (l.kind === "empty_folders" && l.removable !== undefined && l.removable < l.count && (l.removableOnCard ?? 0) > 0) return t("room.left.partial.card", { removable: l.removable, found: l.count, count: l.removableOnCard ?? 0 });
  if (l.kind === "empty_folders" && l.removable !== undefined && l.removable < l.count) return t("room.left.partial", { removable: l.removable, found: l.count, rest: l.count - l.removable });
  return t("room.left.sub");
}

/** The id of the empty-folders row in the list of things to tick. */
export const FOLDERS_ROW = "room-empty-folders";

export interface RoomSelection {
  games: number;
  folders: number;
  bytes: number;
}

/** What the ticks add up to: the games ticked (and the bytes they free) and, when its row is ticked, how many empty folders the tidy removes. Pure. */
export function selectionOf(ticked: ReadonlySet<string>, byId: ReadonlyMap<string, Game>, folderCount: number): RoomSelection {
  const chosen = [...ticked].filter((id) => byId.has(id));
  return { games: chosen.length, folders: ticked.has(FOLDERS_ROW) ? folderCount : 0, bytes: chosen.reduce((sum, id) => sum + (byId.get(id)?.sizeBytes ?? 0), 0) };
}

/** The two lines of the summary: what the ticks free, and what they are made of. Always some text, so the summary never changes shape. */
export function selectionLines(sel: RoomSelection): { total: string; parts: string } {
  if (sel.games + sel.folders === 0) return { total: t("room.rail.none"), parts: t("room.rail.tick") };
  const parts = [sel.games > 0 ? t("room.rail.games", { count: sel.games }) : "", sel.folders > 0 ? t("room.rail.folders", { count: sel.folders }) : ""].filter(Boolean).join(t("room.rail.and"));
  return { total: sel.bytes > 0 ? t("room.rail.frees", { size: formatBytes(sel.bytes) }) : t("room.rail.frees.zero"), parts };
}

export function MakeRoomView({ openHealth, openGames }: { openHealth?: () => void; /** Games > On your card: where a game the app did not suggest is removed. */ openGames?: () => void } = {}) {
  const api = useGamesApi();
  const { card, cardGames } = useGames();
  const { data, loading, error, reload } = useCardData((id) => api.spaceReport(id));
  const games = useCardData((id) => api.listGames(id));
  const [action, setAction] = useState<ActionRequest | null>(null);
  const [removing, setRemoving] = useState<RemoveItem[] | null>(null);
  // Removing is final, so nothing is ticked until the person ticks it. The games and the empty folders share one set.
  const [ticked, setTicked] = useState<ReadonlySet<string>>(new Set());
  // Ticked empty folders are tidied after the games' own review, when both are ticked.
  const [foldersNext, setFoldersNext] = useState(false);
  const byId = useMemo(() => new Map<string, Game>((games.data ?? []).map((g) => [g.id, g])), [games.data]);

  const segments: SpaceSegment[] = useMemo(() => {
    if (!data) return [];
    const top = data.slices.slice(0, 7);
    const rest = data.slices.slice(7).reduce((s, x) => s + x.sizeBytes, 0);
    const used = data.slices.reduce((s, x) => s + x.sizeBytes, 0);
    const other = Math.max(0, data.totalBytes - data.freeBytes - used) + rest;
    return [
      ...top.map((s) => ({ id: s.gameId, label: s.name, bytes: s.sizeBytes, kind: "game" as const })),
      { id: "other", label: t("room.space.other"), bytes: other, kind: "other" as const },
      { id: "free", label: t("room.space.free"), bytes: data.freeBytes, kind: "free" as const },
    ];
  }, [data]);

  // Games in the console's own storage are shown (the space map) but never offered for removal: `facts.games` decides, not this screen.
  const canChange = cardGames?.canChange ?? true;
  // A look-only card shows the same read-only picture as games in the console's own storage: the space, the biggest games, no ticks and no button.
  const canRemove = canChange && (card?.writable ?? false);
  const writable = canRemove;
  // What the engine said about why the games cannot be changed, when it said (never a guess about where they live).
  const why = cardGames?.why ?? null;
  const safe = data ? freeableBytes(data.advice) : 0;
  const unplayed = data?.advice.find((a) => a.kind === "big_unplayed");
  const balance = data?.advice.some((a) => a.kind === "balance") ?? false;
  const folderRow = data?.leftovers.find((l) => l.kind === "empty_folders" && l.fixId && (l.removable ?? 0) > 0);
  const folderCount = folderRow?.removable ?? 0;
  const otherLeftovers = (data?.leftovers ?? []).filter((l) => l !== folderRow);
  const freePercent = data && data.totalBytes > 0 ? Math.round((data.freeBytes / data.totalBytes) * 100) : 0;

  const rows: ChecklistRow[] = [
    ...(unplayed?.gameIds ?? [])
      .map((id) => byId.get(id))
      .filter((g): g is Game => Boolean(g))
      .map((g) => ({ id: g.id, name: g.name, sub: t("room.idea.game.sub"), meta: formatBytes(g.sizeBytes), checked: ticked.has(g.id) })),
    ...(folderRow ? [{ id: FOLDERS_ROW, name: t("room.left.empty_folders"), sub: leftoverSub(folderRow), meta: t("room.folder.meta", { count: folderRow.removable ?? 0 }), checked: ticked.has(FOLDERS_ROW) }] : []),
  ];
  const toggle = (id: string) =>
    setTicked((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  const selection = selectionOf(ticked, byId, folderCount);
  const lines = selectionLines(selection);
  const nothing = selection.games + selection.folders === 0;

  const go = () => {
    const chosen = (unplayed?.gameIds ?? []).filter((id) => ticked.has(id) && byId.has(id));
    if (chosen.length > 0) {
      setFoldersNext(ticked.has(FOLDERS_ROW));
      setRemoving(chosen.map((id) => ({ gameId: id, parts: "everything" as const })));
    } else if (ticked.has(FOLDERS_ROW)) setAction({ kind: "fix" });
  };
  const afterRemove = () => {
    setRemoving(null);
    reload();
    if (foldersNext) {
      setFoldersNext(false);
      setAction({ kind: "fix" });
    } else setTicked(new Set());
  };
  const afterFix = () => {
    setAction(null);
    setTicked(new Set());
    reload();
  };

  return (
    <div className="view care-view room-view">
      <ScreenHead title={t("room.title")} subtitle={t("room.subtitle")} />
      {error ? <ErrorPanel error={error} onRetry={reload} /> : null}
      {loading && !data ? <LoadingPanel scene="card" topic="space" rows="plain" rowCount={3} /> : null}
      {data ? (
        <div className="room-grid" data-rail={writable ? "true" : undefined}>
          <div className="room-main">
            <SummaryPanel
              id="room-summary-title"
              mood={safe > 0 ? "behind" : "current"}
              title={!canChange ? t(cardGames?.home === "sysnand" ? "room.summary.title.sysnand" : "room.summary.title.unknown") : safe > 0 ? t("room.summary.title", { size: formatBytes(safe) }) : t("room.summary.title.none")}
            >
              <p>{t("room.summary.line", { free: formatBytes(data.freeBytes), total: formatBytes(data.totalBytes), percent: freePercent })}</p>
              {!canChange ? <p>{cardGames?.home !== "sysnand" && why ? `${why.stillSafe} ${why.whatToDo}` : t("room.sysnand.note")}</p> : null}
            </SummaryPanel>
            <LookOnlyNote card={card} />
            <section className="room-map" aria-labelledby="room-space">
              <h2 id="room-space">{t("room.space.title")}</h2>
              <SpaceBar segments={segments} total={data.totalBytes} />
              <p className="care-quiet">{t("room.legend")}</p>
            </section>
            {canRemove ? (
              <div className="room-pick">
                {rows.length === 0 ? (
                  <EmptyState
                    title={t("room.pick.none")}
                    body={t("room.pick.none.body")}
                    action={
                      openGames ? (
                        <Button onClick={openGames}>
                          {t("room.pick.none.action")}
                        </Button>
                      ) : undefined
                    }
                  />
                ) : null}
                {rows.length > 0 ? <StepChecklist idPrefix="room-pick" title={t("room.pick.title")} pickLabel={(name) => t("room.choose.pick", { name })} rows={rows} onToggle={toggle} /> : null}
                {balance ? <p className="care-quiet">{t("room.advice.balance")}</p> : null}
              </div>
            ) : (
              <ListSection title={t("room.biggest")} count={Math.min(5, data.slices.length)}>
                <ul className="room-facts">
                  {data.slices.slice(0, 5).map((s) => (
                    <li key={s.gameId}>
                      <span className="room-fact-name">{s.name}</span>
                      <span className="room-fact-sub">{s.storage ? t(`games.storage.${s.storage}` as StringKey) : t("room.biggest.sub")}</span>
                      <span className="room-fact-value num">{formatBytes(s.sizeBytes)}</span>
                    </li>
                  ))}
                </ul>
              </ListSection>
            )}
            {canRemove && otherLeftovers.length > 0 ? (
              <ListSection title={t("room.left.title")} count={otherLeftovers.length}>
                <ul className="room-facts">
                  {otherLeftovers.map((l) => (
                    <li key={l.id}>
                      <span className="room-fact-name">{t(`room.left.${l.kind}` as StringKey)}</span>
                      <span className="room-fact-sub">{leftoverSub(l)}</span>
                      <span className="room-fact-value num">{l.sizeBytes ? formatBytes(l.sizeBytes) : t("room.left.count", { count: l.count })}</span>
                    </li>
                  ))}
                </ul>
                <div className="room-next">
                  <p className="care-quiet">{t("room.left.next")}</p>
                  {openHealth ? (
                    <Button size="sm" onClick={openHealth}>
                      {t("room.left.open")}
                    </Button>
                  ) : null}
                </div>
              </ListSection>
            ) : null}
          </div>
          {writable ? (
            <aside className="room-rail" aria-label={t("room.rail.title")}>
              <h2 className="room-rail-title">{t("room.rail.title")}</h2>
              <div className="room-rail-sum" role="status" aria-live="polite">
                <p className="room-rail-total num">{lines.total}</p>
                <p className="room-rail-parts">{lines.parts}</p>
              </div>
              <p className="care-quiet">{t("room.rail.safe")}</p>
              <Button variant="primary" size="lg" disabled={nothing} onClick={go}>
                {t("room.rail.action")}
              </Button>
            </aside>
          ) : null}
        </div>
      ) : null}
      {removing ? <RemoveFlow items={removing} names={Object.fromEntries([...byId].map(([id, game]) => [id, game.name]))} onClose={afterRemove} /> : null}
      {action ? <ActionFlow request={action} onClose={afterFix} /> : null}
    </div>
  );
}
