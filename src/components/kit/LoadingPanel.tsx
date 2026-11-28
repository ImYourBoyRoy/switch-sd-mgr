// ./src/components/kit/LoadingPanel.tsx
/**
 * What a screen shows while it reads something for the selected card: one slim status strip (the stage in words, the engine's real counts,
 * "n of m", a sense of time) and, when a list is coming, placeholder rows shaped like it. No picture block: a scene is used only where its
 * picture carries real information (a library scan, a staged job), see LiveLoader.
 */
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { LoadingStrip } from "./LoadingStrip";
import { useProgressFeed } from "./loaderModel";
import type { LoaderScene } from "./loaderModel";
import { SkeletonRows } from "./Skeletons";
import type { SkeletonKind } from "./Skeletons";

const TITLE = { card: "loader.title.card", library: "loader.title.library", updates: "loader.title.updates", stages: "loader.title.stages", bar: "loader.title.generic" } as const;

/** `scene` only chooses the default words of the title; `size` is accepted for older callers and ignored (the strip is one size). */
export function LoadingPanel({ scene, topic, title, rows, rowCount = 4, note, actions }: { scene: LoaderScene; topic?: string; title?: string; size?: "md" | "sm"; rows?: SkeletonKind; rowCount?: number; note?: string; actions?: ReactNode }) {
  const snapshot = useProgressFeed(true, topic);
  return (
    <div className="loading-panel">
      <LoadingStrip snapshot={snapshot} title={title ?? t(TITLE[scene])} slowNote={note} actions={actions} />
      {rows ? <SkeletonRows kind={rows} count={rowCount} /> : null}
    </div>
  );
}
