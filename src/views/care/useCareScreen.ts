// ./src/views/care/useCareScreen.ts
/**
 * What every screen that keeps something on the chosen card current needs, in one place: the card's care status, the one change at a time (plan,
 * work, result, undo), whether this app may change the card and the plain reason when it may not, and a counter that tells the "can be undone"
 * bar to read the card's runs again after a change. The engine refuses the main card and any card that is not a Switch card again, whatever
 * these screens show: the buttons only say so first.
 */
import { useCallback, useState } from "react";
import { t } from "../../i18n";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import { useToast } from "../../components/kit";
import { useGames } from "../games/GamesContext";
import { useCare } from "./useCare";
import type { CareControls, CareState } from "./useCare";
import { useCareChange } from "./useCareChange";
import type { CareChangeControls } from "./useCareChange";

export interface CareScreen {
  /** `card:LABEL` of the chosen card, or null before there is one. */
  cardRef: string | null;
  cardName: string;
  care: CareState & CareControls;
  change: CareChangeControls;
  /** This app may change the card (a Switch card that is not look only). */
  canChange: boolean;
  /** An empty card that may be written (never the main card): the page offers to set it up. */
  canSetUp: boolean;
  lookOnly: boolean;
  /** The one sentence that says why nothing here can change the card. */
  why: string;
  /** Online answers are fresh enough that the catalogue's pictures may be downloaded. */
  network: boolean;
  /** Changes whenever the card changed (the "can be undone" bar reads the runs again when it does). */
  runsVersion: number;
  /** Remembers (or with `stop` forgets) "leave this one alone" for one thing on the card, tells the person in a toast with an Undo, and reads the card again. */
  leaveAlone: (item: string, name: string, stop: boolean) => void;
  /** The id being written right now. */
  leaving: string | null;
}

export function useCareScreen(): CareScreen {
  const { card } = useGames();
  const cardRef = card ? `card:${card.label}` : null;
  const care = useCare(cardRef);
  const [runsVersion, setRunsVersion] = useState(0);
  const { reload } = care;
  const changed = useCallback(() => {
    reload();
    setRunsVersion((v) => v + 1);
  }, [reload]);
  const change = useCareChange(cardRef, changed);
  const api = useGamesApi();
  const toast = useToast();
  const [leaving, setLeaving] = useState<string | null>(null);
  const leaveAlone = useCallback(
    (item: string, name: string, stop: boolean) => {
      if (!cardRef) return;
      setLeaving(item);
      api.careLeaveAlone({ card: cardRef, item, stop }).then(
        (view) => {
          setLeaving(null);
          const undoId = view.undo_id;
          toast.push({
            tone: "good",
            text: t(stop ? "care.choose.note.stopped" : "care.choose.note.left", { name }),
            ...(undoId
              ? {
                  actionLabel: t("undo.bar.action"),
                  onAction: () => {
                    void api.careUndo(cardRef, undoId).then(changed, (raw) => toast.push({ tone: "danger", text: toUiError(raw).detail ?? t("error.unknown.next") }));
                  },
                }
              : {}),
          });
          changed();
        },
        (raw) => {
          setLeaving(null);
          toast.push({ tone: "danger", text: toUiError(raw).detail ?? t("error.unknown.next") });
        },
      );
    },
    [api, cardRef, changed, toast],
  );
  const status = care.status;
  const lookOnly = card ? !card.writable : false;
  const canChange = Boolean(card?.writable) && status?.card.kind === "switch_card" && status.card.writable && !status.card.is_main;
  const canSetUp = Boolean(card?.writable) && status?.card.kind === "blank" && status.card.writable && !status.card.is_main;
  const why = card?.reason === "main" || status?.card.is_main ? t("care.why.main") : lookOnly ? t("care.why.lookOnly") : t("care.why.other");
  const network = care.view ? care.view.online.state === "checked" || care.view.online.state === "partial" : false;
  return { cardRef, cardName: card?.label ?? "", care, change, canChange, canSetUp, lookOnly, why, network, runsVersion, leaveAlone, leaving };
}
