// ./src/views/care/useCare.ts
/**
 * Loads what is on the chosen card for My SD, and looks again on request. The first look uses only what the engine already knows (no network:
 * the cached online answers with their age), and only when the shared store holds no look at this card yet (a screen opened again shows the look
 * it already has and reads nothing); "Look again" reads the card again and asks the online sources. While a look runs, the page keeps showing what it had (rows
 * settle as the new answer arrives), and the engine's progress feeds the slim strip. A newer request always wins: an old answer never lands
 * on a newer card. Nothing here writes a card.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { toUiError, useGamesApi, useReadControls } from "../../api/gamesApi";
import type { CardStatus, CareStatusView } from "../../api/careTypes";
import type { JobProgress, UiError } from "../../api/types";
import { EMPTY_SNAPSHOT, mergeProgress } from "../../components/kit";
import type { LoaderSnapshot } from "../../components/kit";
import { usePageRefresh } from "../../components/native/usePageRefresh";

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

/** A look the shared store already holds for this card: the screen draws it at once and reads nothing (it is read again only by Look again, a change the app made, or the card being plugged or unplugged). */
function settled(view: CareStatusView, deep = false): CareState {
  return { loading: false, working: false, status: view.cards[0] ?? null, view, error: null, snapshot: EMPTY_SNAPSHOT, justFinished: false, deep };
}

export function useCare(cardRef: string | null): CareState & CareControls {
  const api = useGamesApi();
  const { peek, fresh } = useReadControls();
  // The firmware look (deep) is a superset of the plain one: when the store holds it, that is the one drawn (and a screen opened again does not read the firmware again).
  const storedLook = (card: string | null): { view: CareStatusView; deep: boolean } | undefined => {
    if (!card) return undefined;
    const deep = peek(() => api.careStatus({ card, refresh: false, deep: true }));
    if (deep) return { view: deep, deep: true };
    const plain = peek(() => api.careStatus({ card, refresh: false, deep: false }));
    return plain ? { view: plain, deep: false } : undefined;
  };
  const [state, setState] = useState<CareState>(() => {
    const hit = storedLook(cardRef);
    return hit ? settled(hit.view, hit.deep) : { loading: cardRef !== null, working: cardRef !== null, status: null, view: null, error: null, snapshot: EMPTY_SNAPSHOT, justFinished: false, deep: false };
  });
  const ticket = useRef(0);
  const deepRef = useRef(false);

  const run = useCallback(
    async (card: string, refresh: boolean, deep: boolean, first: boolean, again = false) => {
      const mine = (ticket.current += 1);
      setState((s) => ({ ...s, loading: first, working: true, error: null, justFinished: false, snapshot: EMPTY_SNAPSHOT, deep }));
      try {
        const onEvent = (event: JobProgress) => {
          if (mine === ticket.current) setState((s) => ({ ...s, snapshot: mergeProgress(s.snapshot, event) }));
        };
        // Look again (refresh) and "read it again now" (`again`) skip what the shared store holds; opening a screen never does.
        const view = await (again ? fresh(() => api.careStatus({ card, refresh, deep }, onEvent)) : api.careStatus({ card, refresh, deep }, onEvent));
        if (mine !== ticket.current) return;
        const status = view.cards[0] ?? null;
        setState((s) => ({ ...s, loading: false, working: false, status, view, error: null, justFinished: refresh && status !== null, deep }));
      } catch (raw) {
        if (mine !== ticket.current) return;
        setState((s) => ({ ...s, loading: false, working: false, error: toUiError(raw) }));
      }
    },
    [api, fresh],
  );

  useEffect(() => {
    if (!cardRef) return;
    const hit = storedLook(cardRef);
    deepRef.current = hit?.deep ?? false;
    if (hit) {
      setState((s) => (s.view === hit.view && !s.working ? s : settled(hit.view, hit.deep)));
    } else {
      setState({ loading: true, working: true, status: null, view: null, error: null, snapshot: EMPTY_SNAPSHOT, justFinished: false, deep: false });
      void run(cardRef, false, false, true);
    }
    return () => {
      ticket.current += 1;
    };
    // `storedLook` only reads the store; the look is decided once per card.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [cardRef, run]);

  const lookAgain = useCallback(() => {
    if (cardRef) void run(cardRef, true, deepRef.current, false, true);
  }, [cardRef, run]);
  const reload = useCallback(() => {
    if (cardRef) void run(cardRef, false, deepRef.current, false, true);
  }, [cardRef, run]);
  const lookCloser = useCallback(() => {
    if (!cardRef) return;
    deepRef.current = true;
    void run(cardRef, false, true, false, true);
  }, [cardRef, run]);
  const clearFinished = useCallback(() => setState((s) => ({ ...s, justFinished: false })), []);
  // F5 and Ctrl+R do what the screen's own "Look again" button does (and nothing while a look is already running).
  const busy = state.working;
  usePageRefresh(() => {
    if (!busy) lookAgain();
  }, Boolean(cardRef));
  return { ...state, lookAgain, reload, lookCloser, clearFinished };
}
