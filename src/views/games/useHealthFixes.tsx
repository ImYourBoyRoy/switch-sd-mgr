// ./src/views/games/useHealthFixes.tsx
/**
 * What the fix buttons of Card health open. The console's empty folders go through the existing tidy flow (plan, review, apply, Undo); the memory card's empty folders and the old
 * signature patches go through the care change flow with `tidy` (the same plan, review, apply and Undo as every change to the card: nothing is written until the person confirms);
 * the archived games' finding goes to the Archived list on the Games screen (a review, game by game: nothing is removed by the button). Whatever was changed, the health report and the sidebar's card line are read again
 * when the flow ends, so the finding goes away. A refusal is the usual three-part panel inside the flow.
 */
import { useCallback, useRef, useState } from "react";
import type { ReactNode } from "react";
import type { HealthFinding } from "../../api/types";
import { CareChange } from "../care/CareChange";
import { useCareChange } from "../care/useCareChange";
import { ActionFlow } from "./ActionFlow";
import { fixLabel } from "./actionLabels";
import { careTidyOf, fixKindOf } from "./healthFixModel";
import { useGames } from "./GamesContext";

export interface HealthFixes {
  /** Opens the flow for a finding's fix (does nothing for a finding without one). */
  run: (finding: HealthFinding) => void;
  /** The open flow, drawn where the screen puts it. */
  flows: ReactNode;
  /** Reads the health report and the sidebar's card line again (a flow that changed the card has ended). */
  refresh: () => void;
}

export function useHealthFixes({ reload, onReviewArchived }: { /** Reads the health report again. */ reload: () => void; /** Goes to the Archived list on the Games screen (the review: bring games back, or clear their entries one by one). */ onReviewArchived: () => void }): HealthFixes {
  const { card, refreshCards } = useGames();
  const [tidying, setTidying] = useState(false);
  const reloadRef = useRef(reload);
  reloadRef.current = reload;
  const changed = useCallback(() => {
    reloadRef.current();
    void refreshCards();
  }, [refreshCards]);
  const change = useCareChange(card ? `card:${card.label}` : null, changed);
  // Closing the panel after a change (or a stopped one) reads the card's health again: it is what the finding is drawn from.
  const phase = change.state.phase;
  const close = useCallback(() => {
    change.close();
    if (phase === "done" || phase === "undone" || phase === "error") changed();
  }, [change, changed, phase]);

  const run = useCallback(
    (finding: HealthFinding) => {
      const kind = fixKindOf(finding);
      if (kind === "console_tidy") setTidying(true);
      else if (kind === "archived_entries") onReviewArchived();
      else {
        const tidy = careTidyOf(kind);
        if (tidy) change.tidyUp(fixLabel(finding), tidy);
      }
    },
    [change, onReviewArchived],
  );

  const flows = (
    <>
      {tidying ? (
        <ActionFlow
          request={{ kind: "fix" }}
          onClose={() => {
            setTidying(false);
            changed();
          }}
        />
      ) : null}
      <CareChange flow={{ ...change, close }} confirmLabel={change.state.phase === "idle" ? "" : change.state.label} cardName={card?.label ?? ""} />
    </>
  );
  return { run, flows, refresh: changed };
}
