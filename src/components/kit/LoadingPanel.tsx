// ./src/components/kit/LoadingPanel.tsx
/**
 * What a screen shows while it reads something for the selected card: a loading scene fed by the engine's progress and discoveries for its
 * topic (alive but honest when the engine says nothing), and, when a list is coming, placeholder rows shaped like it.
 */
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { LiveLoader } from "./LiveLoader";
import { useProgressFeed } from "./loaderModel";
import type { LoaderScene } from "./loaderModel";
import { SkeletonRows } from "./Skeletons";
import type { SkeletonKind } from "./Skeletons";

const TITLE = { card: "loader.title.card", library: "loader.title.library", updates: "loader.title.updates", stages: "loader.title.stages", bar: "loader.title.generic" } as const;

export function LoadingPanel({ scene, topic, title, size = "md", rows, rowCount = 4, note, actions }: { scene: LoaderScene; topic?: string; title?: string; size?: "md" | "sm"; rows?: SkeletonKind; rowCount?: number; note?: string; actions?: ReactNode }) {
  const snapshot = useProgressFeed(true, topic);
  return (
    <div className="loading-panel">
      <LiveLoader scene={scene} snapshot={snapshot} title={title ?? t(TITLE[scene])} size={size} note={note} actions={actions} />
      {rows ? <SkeletonRows kind={rows} count={rowCount} /> : null}
    </div>
  );
}
