/**
 * Make room: what is using the card (three numbers and the space map), ideas to free space (each one a plan first, nothing removed until it is confirmed)
 * and the leftovers nobody uses. The one filled button is the one-click tidy; removing a single game is an outlined button on its own row.
 */
import { useMemo, useState } from "react";
import { Layers, PackageMinus, Sparkles, Trash2, TriangleAlert } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { formatBytes } from "../../api/format";
import { useGamesApi } from "../../api/gamesApi";
import type { Advice, Game, Leftover, RemoveItem } from "../../api/types";
import { Badge, Button, EmptyState, ErrorPanel, GameArt, IconTile, ItemRow, ListSection, LoadingPanel, ScreenHead, SpaceBar, StatGrid, StatTile, StatusPill, StepChecklist, SummaryPanel } from "../../components/kit";
import type { SpaceSegment } from "../../components/kit";
import { ItemList } from "../care/CareRows";
import { ActionFlow } from "./ActionFlow";
import type { ActionRequest } from "./ActionFlow";
import { tidyLabel } from "./actionLabels";
import { RemoveFlow } from "./RemoveFlow";
import { useCardData, useGames } from "./GamesContext";

/** The bytes an idea would free. "folders" counts folders and markers (not bytes), and "balance" frees nothing: neither is a size. */
export function freeableBytes(advice: readonly Advice[]): number {
  return advice.filter((a) => a.kind !== "folders" && a.kind !== "balance").reduce((sum, a) => sum + a.savesBytes, 0);
}

/** What the row of a leftover says under its name: the usual line, or, when only some of the empty folders can be removed here, one short sentence that says which. */
export function leftoverSub(l: Leftover): string {
  if (l.kind === "empty_folders" && l.removable !== undefined && l.removable < l.count) return t("room.left.partial", { removable: l.removable, found: l.count, rest: l.count - l.removable });
  return t("room.left.sub");
}

/** The left side of the action bar: nothing ticked yet, or how many are ticked and what removing them frees. Always some text, so the bar never changes shape. */
function tickedLine(ids: readonly string[], ticked: ReadonlySet<string>, byId: ReadonlyMap<string, Game>): string {
  const chosen = ids.filter((id) => ticked.has(id) && byId.has(id));
  if (chosen.length === 0) return t("room.choose.nothing");
  const bytes = chosen.reduce((sum, id) => sum + (byId.get(id)?.sizeBytes ?? 0), 0);
  return t("room.choose.ticked", { count: chosen.length, size: formatBytes(bytes) });
}

export function MakeRoomView() {
  const api = useGamesApi();
  const { card, cardGames } = useGames();
  const { data, loading, error, reload } = useCardData((id) => api.spaceReport(id));
  const games = useCardData((id) => api.listGames(id));
  const [action, setAction] = useState<ActionRequest | null>(null);
  const [removing, setRemoving] = useState<RemoveItem[] | null>(null);
  // The big games that are not played lately can be ticked together: one plan, one confirmation that names every game (the engine plans any subset).
  // Removing is final, so nothing is ticked until the person ticks it.
  const [ticked, setTicked] = useState<ReadonlySet<string>>(new Set());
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

  const adviceText = (a: Advice) => t(`room.advice.${a.kind}` as StringKey, { size: formatBytes(a.savesBytes) });
  // Games in the console's own storage are shown (the space map) but never offered for removal: the app cannot change them.
  const canChange = cardGames?.canChange ?? true;
  const writable = (card?.writable ?? false) && canChange;
  const safe = data ? freeableBytes(data.advice) : 0;
  const tidy = data?.advice.find((a) => a.fixId);
  const usedBytes = data ? Math.max(0, data.totalBytes - data.freeBytes) : 0;
  const freePercent = data && data.totalBytes > 0 ? Math.round((data.freeBytes / data.totalBytes) * 100) : 0;
  const tidyButton = tidy ? (
    writable ? (
      <Button variant="primary" size="lg" icon={<Sparkles size={18} aria-hidden="true" />} onClick={() => setAction({ kind: "fix" })}>
        {tidyLabel(tidy)}
      </Button>
    ) : null
  ) : null;

  return (
    <div className="view care-view room-view">
      <ScreenHead title={t("room.title")} subtitle={t("room.subtitle")} />
      {!canChange ? (
        <div className="plan-notes" role="note">
          <p>{t("room.sysnand.note")}</p>
        </div>
      ) : null}
      {error ? <ErrorPanel error={error} onRetry={reload} /> : null}
      {loading && !data ? <LoadingPanel scene="card" topic="space" rows="plain" rowCount={3} /> : null}
      {data ? (
        <div className="care-body">
          <SummaryPanel
            id="room-summary-title"
            mood={safe > 0 ? "behind" : "current"}
            icon={PackageMinus}
            title={safe > 0 ? t("room.summary.title", { size: formatBytes(safe) }) : t("room.summary.title.none")}
            action={tidyButton}
          >
            <p>{t(safe > 0 ? "room.summary.line" : "room.summary.line.none", { free: formatBytes(data.freeBytes), total: formatBytes(data.totalBytes) })}</p>
          </SummaryPanel>
          <StatGrid columns={3}>
            <StatTile icon={Layers} title={t("room.stat.used")} value={formatBytes(usedBytes)} line={t("room.stat.used.line", { percent: 100 - freePercent })} />
            <StatTile icon={Sparkles} tone="good" title={t("room.stat.free")} value={formatBytes(data.freeBytes)} line={t("room.stat.free.line", { percent: freePercent })} />
            <StatTile icon={Trash2} tone={safe > 0 ? "accent" : "neutral"} title={t("room.stat.safe")} value={safe > 0 ? formatBytes(safe) : t("room.stat.safe.none")} line={t("room.stat.safe.line")} />
          </StatGrid>
          <section className="space-card" aria-labelledby="room-space">
            <h2 id="room-space">{t("room.map.title")}</h2>
            <SpaceBar segments={segments} total={data.totalBytes} />
            <p className="care-quiet">{t("room.legend")}</p>
          </section>
          <ListSection title={t("room.advice.title")} count={data.advice.length} note={data.advice.length > 0 ? t("room.ideas.note") : undefined}>
            {data.advice.length === 0 ? <EmptyState icon={<Sparkles size={28} aria-hidden="true" />} title={t("room.advice.none")} /> : null}
            {data.advice.map((a) => (
              <div key={a.id} className="idea">
                <p className="idea-text">
                  <IconTile icon={a.kind === "big_unplayed" ? PackageMinus : a.kind === "folders" ? Layers : TriangleAlert} tone={a.kind === "big_unplayed" ? "accent" : "neutral"} />
                  <span>{adviceText(a)}</span>
                </p>
                {a.kind === "big_unplayed" && writable && a.gameIds.length > 1 ? (
                  <>
                    <StepChecklist
                      idPrefix={`room-${a.id}`}
                      title={t("room.choose.title")}
                      hint={t("room.choose.hint")}
                      pickLabel={(name) => t("room.choose.pick", { name })}
                      rows={a.gameIds
                        .map((id) => byId.get(id))
                        .filter((g): g is Game => Boolean(g))
                        .map((g) => ({ id: g.id, name: g.name, sub: t("room.idea.game.sub", { size: formatBytes(g.sizeBytes) }), meta: formatBytes(g.sizeBytes), checked: ticked.has(g.id) }))}
                      onToggle={(id) => setTicked((current) => { const next = new Set(current); if (next.has(id)) next.delete(id); else next.add(id); return next; })}
                    />
                    {/* The action bar has the same two parts whatever is ticked (what is ticked on the left, the button on the right), so nothing moves when a box is ticked. */}
                    <div className="wizard-footer room-bar">
                      <span className="drawer-note" role="status" aria-live="polite">
                        {tickedLine(a.gameIds, ticked, byId)}
                      </span>
                      <Button
                        variant="secondary"
                        disabled={!a.gameIds.some((id) => ticked.has(id))}
                        onClick={() => setRemoving(a.gameIds.filter((id) => ticked.has(id) && byId.has(id)).map((id) => ({ gameId: id, parts: "everything" as const })))}
                      >
                        {t("room.choose.action")}
                      </Button>
                    </div>
                  </>
                ) : null}
                {a.kind === "big_unplayed" && !(writable && a.gameIds.length > 1) ? (
                  <ItemList>
                    {a.gameIds
                      .map((id) => byId.get(id))
                      .filter((g): g is Game => Boolean(g))
                      .map((g) => (
                        <ItemRow
                          key={g.id}
                          art={<GameArt url={g.iconUrl} name={g.name} size="sm" />}
                          name={g.name}
                          sub={t("room.idea.game.sub", { size: formatBytes(g.sizeBytes) })}
                          status={<StatusPill tone="neutral" icon={null}>{t("room.idea.frees", { size: formatBytes(g.sizeBytes) })}</StatusPill>}
                          action={
                            writable ? (
                              <Button size="sm" aria-label={`${t("common.remove")} ${g.name}`} onClick={() => setRemoving([{ gameId: g.id, parts: "everything" }])}>
                                {t("common.remove")}
                              </Button>
                            ) : null
                          }
                        />
                      ))}
                  </ItemList>
                ) : null}
              </div>
            ))}
          </ListSection>
          <ListSection title={t("room.left.title")} count={data.leftovers.length}>
            {data.leftovers.length === 0 ? <p className="care-quiet">{t("room.left.none")}</p> : null}
            <ItemList>
              {data.leftovers.map((l) => (
                <ItemRow
                  key={l.id}
                  art={<IconTile icon={Trash2} />}
                  name={t(`room.left.${l.kind}` as StringKey)}
                  sub={leftoverSub(l)}
                  version={l.sizeBytes ? formatBytes(l.sizeBytes) : undefined}
                  status={<Badge tone="neutral">{t("room.left.count", { count: l.count })}</Badge>}
                  action={
                    l.fixId && writable && (l.removable ?? 0) > 0 ? (
                      <Button size="sm" onClick={() => setAction({ kind: "fix" })}>
                        {t("fix.label.folders", { count: l.removable ?? 0 })}
                      </Button>
                    ) : null
                  }
                />
              ))}
            </ItemList>
          </ListSection>
        </div>
      ) : null}
      {removing ? <RemoveFlow items={removing} names={Object.fromEntries([...byId].map(([id, game]) => [id, game.name]))} onClose={() => { setRemoving(null); reload(); }} /> : null}
      {action ? <ActionFlow request={action} onClose={() => { setAction(null); reload(); }} /> : null}
    </div>
  );
}
