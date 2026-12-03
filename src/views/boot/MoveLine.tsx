// ./src/views/boot/MoveLine.tsx
/**
 * The one quiet line a move of a boot-menu entry leaves behind (on the heading row of the list, so nothing below it moves) ("Moved CFW - SysNAND up"), with its own "Put it back" and a dismiss. A move is written at once
 * (the engine's usual plan, saved copy, checks and undo file) so there is no review panel; this line is the "show after". While it is being written or put
 * back the line says so.
 */
import { X } from "lucide-react";
import { t } from "../../i18n";
import type { QuickMove } from "./useBootMenu";

export function MoveLine({ quick, onPutBack, onDismiss }: { quick: QuickMove; onPutBack: () => void; onDismiss: () => void }) {
  if (quick.phase === "idle") return null;
  const text =
    quick.phase === "moving"
      ? t("boot.moving", { name: quick.name })
      : quick.phase === "moved"
        ? t(quick.direction === "up" ? "boot.moved.up" : "boot.moved.down", { name: quick.name })
        : quick.phase === "putting-back"
          ? t("boot.movePutting", { name: quick.name })
          : t("boot.movePutBack", { name: quick.name });
  return (
    <span className="boot-moved" role="status">
      <span className="boot-moved-text">{text}</span>
      {quick.phase === "moved" ? (
        <button type="button" className="btn-quiet btn-sm" onClick={onPutBack}>
          {t("boot.moved.putBack")}
        </button>
      ) : null}
      {quick.phase === "moved" || quick.phase === "put-back" ? (
        <button type="button" className="btn-ghost" onClick={onDismiss} aria-label={t("undo.bar.dismiss")}>
          <X size={16} aria-hidden="true" />
        </button>
      ) : null}
    </span>
  );
}
