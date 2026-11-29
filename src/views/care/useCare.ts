// ./src/views/care/useCare.ts
/**
 * Loads what is on the chosen card for My SD, and looks again on request. The first look uses only what the engine already knows (no network:
 * the cached online answers with their age); "Look again" asks the online sources. While a look runs, the page keeps showing what it had (rows
 * settle as the new answer arrives), and the engine's progress feeds the slim strip. A newer request always wins: an old answer never lands
 * on a newer card. Nothing here writes a card.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import type { CardStatus, CareStatusView } from "../../api/careTypes";
import type { JobProgress, UiError } from "../../api/types";
import { EMPTY_SNAPSHOT, mergeProgress } from "../../components/kit";
import type { LoaderSnapshot } from "../../components/kit";

export interface CareState {
  /** The first look at this card is running (nothing to show yet). */
  loading: boolean;
  /** A look is running (the first one, or Look again). */
  working: boolean;
  status: CardStatus | null;
  view: CareStatusView | null;
  error: UiError | null;
  snapshot: LoaderSnapshot;
  /** The last look was a "Look again" that finished just now (the strip says so for a moment). */
  justFinished: boolean;
  /** Whether the console software inside the emuMMC was read (a deeper, slower look). */
  deep: boolean;
}

export interface CareControls {
  lookAgain: () => void;
  /** Read the card again without asking the network (after a change: the page shows what the card now holds). */
  reload: () => void;
  /** Read the console software of the card's emuMMC too. */
  lookCloser: () => void;
  clearFinished: () => void;
}

export function useCare(cardRef: string | null): CareState & CareControls {
  const api = useGamesApi();
  const [state, setState] = useState<CareState>({ loading: cardRef !== null, working: cardRef !== null, status: null, view: null, error: null, snapshot: EMPTY_SNAPSHOT, justFinished: false, deep: false });
  const ticket = useRef(0);
  const deepRef = useRef(false);

  const run = useCallback(
    async (card: string, refresh: boolean, deep: boolean, first: boolean) => {
      const mine = (ticket.current += 1);
      setState((s) => ({ ...s, loading: first, working: true, error: null, justFinished: false, snapshot: EMPTY_SNAPSHOT, deep }));
      try {
        const view = await api.careStatus({ card, refresh, deep }, (event: JobProgress) => {
          if (mine === ticket.current) setState((s) => ({ ...s, snapshot: mergeProgress(s.snapshot, event) }));
        });
        if (mine !== ticket.current) return;
        const status = view.cards[0] ?? null;
        setState((s) => ({ ...s, loading: false, working: false, status, view, error: null, justFinished: refresh && status !== null, deep }));
      } catch (raw) {
        if (mine !== ticket.current) return;
        setState((s) => ({ ...s, loading: false, working: false, error: toUiError(raw) }));
      }
    },
    [api],
  );

  useEffect(() => {
    if (!cardRef) return;
    deepRef.current = false;
    setState({ loading: true, working: true, status: null, view: null, error: null, snapshot: EMPTY_SNAPSHOT, justFinished: false, deep: false });
    void run(cardRef, false, false, true);
    return () => {
      ticket.current += 1;
    };
  }, [cardRef, run]);

  const lookAgain = useCallback(() => {
    if (cardRef) void run(cardRef, true, deepRef.current, false);
  }, [cardRef, run]);
  const reload = useCallback(() => {
    if (cardRef) void run(cardRef, false, deepRef.current, false);
  }, [cardRef, run]);
  const lookCloser = useCallback(() => {
    if (!cardRef) return;
    deepRef.current = true;
    void run(cardRef, false, true, false);
  }, [cardRef, run]);
  const clearFinished = useCallback(() => setState((s) => ({ ...s, justFinished: false })), []);
  return { ...state, lookAgain, reload, lookCloser, clearFinished };
}
