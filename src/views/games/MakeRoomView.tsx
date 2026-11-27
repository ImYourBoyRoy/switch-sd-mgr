// ./src/views/games/MakeRoomView.tsx
/** Make room: the space map, friendly ideas, leftovers and one-click tidy. */
import { useMemo, useState } from "react";
import { Sparkles } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { formatBytes } from "../../api/format";
import { useGamesApi } from "../../api/gamesApi";
import type { Advice, Game } from "../../api/types";
import { PageHeader } from "../../components/ui";
import { Badge, EmptyState, ErrorPanel, JobProgress, Skeleton, SpaceBar, useToast } from "../../components/kit";
import type { SpaceSegment } from "../../components/kit";
import { ActionFlow } from "./ActionFlow";
import type { ActionRequest } from "./ActionFlow";
import { useCardData, useGames, useJob } from "./GamesContext";

export function MakeRoomView() {
  const api = useGamesApi();
  const { card } = useGames();
  const toast = useToast();
  const job = useJob();
  const { data, loading, error, reload } = useCardData((id) => api.spaceReport(id));
  const games = useCardData((id) => api.listGames(id));
  const [action, setAction] = useState<ActionRequest | null>(null);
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

  const tidy = async () => {
    if (!card) return;
    const outcome = await job.run((onProgress) => api.runFix(card.id, "fix-unused", onProgress));
    if (outcome) {
      toast.push({ tone: "good", text: t("health.fixed") });
      reload();
    }
  };

  const adviceText = (a: Advice) => t(`room.advice.${a.kind}` as StringKey, { size: formatBytes(a.savesBytes) });
  const writable = card?.writable ?? false;

  return (
    <div className="view room-view">
      <PageHeader title={t("room.title")} subtitle={t("room.subtitle")} />
      {error ? <ErrorPanel error={error} onRetry={reload} /> : null}
      {loading && !data ? <Skeleton height={260} /> : null}
      {job.state === "running" ? <JobProgress title={t("health.fixing")} progress={job.progress} reassurance="progress.canUse" /> : null}
      {job.state === "error" && job.error ? <ErrorPanel error={job.error} onRetry={() => { job.reset(); void tidy(); }} /> : null}
      {data ? (
        <>
          <section className="elevated-card add-body" aria-labelledby="room-space">
            <h2 id="room-space">{t("room.space.title")}</h2>
            <SpaceBar segments={segments} total={data.totalBytes} />
            <p className="drawer-note">{t("room.legend")}</p>
          </section>
          <section className="elevated-card add-body" aria-labelledby="room-advice">
            <h2 id="room-advice">{t("room.advice.title")}</h2>
            {data.advice.length === 0 ? <EmptyState icon={<Sparkles size={28} />} title={t("room.advice.none")} /> : null}
            <ul className="advice-list">
              {data.advice.map((a) => (
                <li key={a.id} className="advice-item">
                  <p>{adviceText(a)}</p>
                  {a.kind === "big_unplayed" ? (
                    <ul className="part-list">
                      {a.gameIds.map((id) => byId.get(id)).filter((g): g is Game => Boolean(g)).map((g) => (
                        <li className="part-item" key={g.id}>
                          <span>{g.name}</span>
                          <span>
                            {formatBytes(g.sizeBytes)}{" "}
                            {writable ? (
                              <button type="button" className="btn-ghost" onClick={() => setAction({ kind: "remove", game: g, parts: "everything" })}>
                                {t("common.remove")}
                              </button>
                            ) : null}
                          </span>
                        </li>
                      ))}
                    </ul>
                  ) : null}
                  {a.kind === "leftovers" && writable ? (
                    <button type="button" className="btn-primary" onClick={() => void tidy()} disabled={job.state === "running"}>
                      {t("room.advice.tidy")}
                    </button>
                  ) : null}
                </li>
              ))}
            </ul>
          </section>
          <section className="elevated-card add-body" aria-labelledby="room-left">
            <h2 id="room-left">{t("room.left.title")}</h2>
            {data.leftovers.length === 0 ? <p>{t("room.left.none")}</p> : null}
            <ul className="part-list">
              {data.leftovers.map((l) => (
                <li className="part-item" key={l.id}>
                  <span>{t(`room.left.${l.kind}` as StringKey)}</span>
                  <span>
                    <Badge tone="neutral">{t("room.left.count", { count: l.count })}</Badge> {l.sizeBytes ? formatBytes(l.sizeBytes) : ""}
                  </span>
                </li>
              ))}
            </ul>
          </section>
        </>
      ) : null}
      {action ? <ActionFlow request={action} onClose={() => setAction(null)} /> : null}
    </div>
  );
}
