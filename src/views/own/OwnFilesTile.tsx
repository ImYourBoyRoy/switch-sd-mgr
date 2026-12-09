// ./src/views/own/OwnFilesTile.tsx
/**
 * The "Your own files" tile on My SD: one plain line from the engine (what is in your folder and how it sits on this card), one obvious next step, and
 * the panel that carries a change from plan to result. It looks at your folder, never at private contents; the engine does the writing.
 */
import { FolderHeart } from "lucide-react";
import { t } from "../../i18n";
import { Button, StatTile, StatusPill } from "../../components/kit";
import { OwnFilesChange } from "./OwnFilesChange";
import { useOwnFlow, useOwnStatus } from "./useOwnFiles";

export function OwnFilesTile({ cardRef, cardName, canChange, onChanged }: { cardRef: string; cardName: string; canChange: boolean; onChanged?: () => void }) {
  const own = useOwnStatus(cardRef);
  const { reload } = own;
  const flow = useOwnFlow(cardRef, () => {
    reload();
    onChanged?.();
  });
  const { status } = own;
  const counts = status?.counts;
  const idle = flow.state.phase === "idle";
  let line: string = t("ownfiles.tile.checking");
  let pill = null;
  let tone: "good" | "accent" | "neutral" = "neutral";
  if (own.error) line = t("ownfiles.tile.failed");
  else if (status && counts) {
    line = status.sentence;
    if (!status.folder_exists || counts.total === 0) tone = "neutral";
    else if (counts.missing > 0) {
      tone = "accent";
      pill = <StatusPill tone="accent">{t("ownfiles.pill.add", { count: counts.missing })}</StatusPill>;
    } else if (counts.different > 0) {
      tone = "neutral";
      pill = <StatusPill tone="neutral">{t("ownfiles.pill.differ", { count: counts.different })}</StatusPill>;
    } else {
      tone = "good";
      pill = <StatusPill tone="good">{t("ownfiles.pill.current")}</StatusPill>;
    }
  }
  const showPut = Boolean(status?.folder_exists) && canChange && counts !== undefined && counts.total > 0 && (counts.missing > 0 || counts.different > 0);
  return (
    <>
      <StatTile
        icon={FolderHeart}
        title={t("ownfiles.title")}
        tone={tone}
        status={pill}
        line={line}
        action={
          status && status.folder_exists ? (
            <>
              {showPut ? (
                <Button variant="quiet" disabled={!idle} onClick={() => flow.start(false)}>
                  {counts && counts.missing === 0 ? t("ownfiles.action.differ") : t("ownfiles.action.put")}
                </Button>
              ) : null}
              <Button variant="quiet" disabled={!idle} onClick={flow.startSave}>
                {t("ownfiles.action.save")}
              </Button>
            </>
          ) : null
        }
      />
      <OwnFilesChange flow={flow} cardName={cardName} />
    </>
  );
}
