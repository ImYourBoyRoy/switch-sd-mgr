// ./src/views/games/GamesContext.tsx
/** Shared state for the game screens: connected cards, the selected card, a job runner and local favourites. */
import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from "react";
import type { ReactNode } from "react";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import type { CardGames, CardInfo, JobProgress, NamesDb, NamesDbResult, RunResult, UiError } from "../../api/types";

interface GamesState {
  cards: CardInfo[];
  cardsLoaded: boolean;
  card: CardInfo | null;
  /**
   * Where the selected card's games live and what the app may do with them (the engine's one truth). Null until it is known (the screens then offer
   * everything and the engine refuses what it cannot do); `canChange` false means the games live in the console's own storage: shown, never changed.
   */
  cardGames: CardGames | null;
  selectCard: (id: string) => void;
  refreshCards: () => Promise<void>;
  /** Bumps whenever a change was applied, so lists reload. */
  version: number;
  bump: () => void;
  /**
   * The Game names database on this computer (a public list of game names and pictures, kept up to date), null until it is known. The app looks at it
   * once when it starts (only when "Keep it up to date" is on and a look is due); `updateNamesDb` is the button.
   */
  namesDb: NamesDb | null;
  /** A look at the list is going on right now. */
  namesDbBusy: boolean;
  /** What the last look did (null: none yet this session). */
  namesDbResult: NamesDbResult | null;
  updateNamesDb: () => Promise<void>;
  changeNamesDb: (change: { keepUpToDate?: boolean; fetchPictures?: boolean }) => Promise<void>;
  /** Bumps when the list or its pictures changed, so the lists of games read their names and pictures again. */
  namesVersion: number;
  bumpNames: () => void;
  /** How many games have an update ready, per card, as the games plan last found it (the sidebar badge reads this; absent until a screen has looked). */
  updateCounts: Readonly<Record<string, number>>;
  reportUpdateCount: (cardId: string, count: number) => void;
}

const GamesContext = createContext<GamesState | null>(null);
const SELECTED_KEY = "ssm.selectedCard";

function readStored(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

function writeStored(key: string, value: string) {
  try {
    window.localStorage.setItem(key, value);
  } catch {
    /* private mode or blocked storage: the choice just is not remembered */
  }
}

export function pickDefaultCard(cards: CardInfo[], stored: string | null): CardInfo | null {
  return cards.find((c) => c.id === stored) ?? cards.find((c) => c.writable) ?? cards[0] ?? null;
}

export function GamesProvider({ children }: { children: ReactNode }) {
  const api = useGamesApi();
  const [cards, setCards] = useState<CardInfo[]>([]);
  const [cardsLoaded, setCardsLoaded] = useState(false);
  const [selected, setSelected] = useState<string | null>(() => readStored(SELECTED_KEY));
  const [version, setVersion] = useState(0);
  const [updateCounts, setUpdateCounts] = useState<Readonly<Record<string, number>>>({});
  const reportUpdateCount = useCallback((cardId: string, count: number) => setUpdateCounts((current) => (current[cardId] === count ? current : { ...current, [cardId]: count })), []);

  const refreshCards = useCallback(async () => {
    try {
      setCards(await api.listCards());
    } catch {
      setCards([]);
    } finally {
      setCardsLoaded(true);
    }
  }, [api]);

  useEffect(() => {
    void refreshCards();
    return api.subscribeCards((next) => setCards(next));
  }, [api, refreshCards]);

  const card = useMemo(() => pickDefaultCard(cards, selected), [cards, selected]);
  const selectCard = useCallback((id: string) => {
    setSelected(id);
    writeStored(SELECTED_KEY, id);
  }, []);
  const bump = useCallback(() => setVersion((v) => v + 1), []);
  // The Game names database: read at once, looked at once when the app starts (the engine decides whether one is due), never blocking a screen.
  const [namesDb, setNamesDb] = useState<NamesDb | null>(null);
  const [namesDbBusy, setNamesDbBusy] = useState(false);
  const [namesDbResult, setNamesDbResult] = useState<NamesDbResult | null>(null);
  const [namesVersion, setNamesVersion] = useState(0);
  const bumpNames = useCallback(() => setNamesVersion((v) => v + 1), []);
  useEffect(() => {
    let live = true;
    api.namesDbStatus().then(
      (status) => live && setNamesDb(status),
      () => undefined,
    );
    api.namesDbUpdate({ auto: true }).then(
      (done) => {
        if (!live) return;
        setNamesDb(done.status);
        if (done.result !== "not_asked" && done.result !== "not_due") setNamesDbResult(done.result);
        if (done.changed) setNamesVersion((v) => v + 1);
      },
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, [api]);
  const updateNamesDb = useCallback(async () => {
    setNamesDbBusy(true);
    try {
      const done = await api.namesDbUpdate();
      setNamesDb(done.status);
      setNamesDbResult(done.result);
      if (done.changed) setNamesVersion((v) => v + 1);
    } finally {
      setNamesDbBusy(false);
    }
  }, [api]);
  const changeNamesDb = useCallback(
    async (change: { keepUpToDate?: boolean; fetchPictures?: boolean }) => {
      try {
        setNamesDb(await api.namesDbSettings(change));
      } catch {
        /* the switch stays as it was */
      }
    },
    [api],
  );
  // Where the selected card's games live: asked again when another card is chosen or a change was applied.
  const [capability, setCapability] = useState<{ cardId: string; games: CardGames } | null>(null);
  const cardId = card?.id ?? null;
  useEffect(() => {
    if (!cardId) return;
    let live = true;
    api.cardGames(cardId).then(
      (games) => live && setCapability({ cardId, games }),
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, [api, cardId, version]);
  const cardGames = capability && capability.cardId === cardId ? capability.games : null;
  const value = useMemo(() => ({ cards, cardsLoaded, card, cardGames, selectCard, refreshCards, version, bump, namesDb, namesDbBusy, namesDbResult, updateNamesDb, changeNamesDb, namesVersion, bumpNames, updateCounts, reportUpdateCount }), [cards, cardsLoaded, card, cardGames, selectCard, refreshCards, version, bump, namesDb, namesDbBusy, namesDbResult, updateNamesDb, changeNamesDb, namesVersion, bumpNames, updateCounts, reportUpdateCount]);
  return <GamesContext.Provider value={value}>{children}</GamesContext.Provider>;
}

export function useGames(): GamesState {
  const ctx = useContext(GamesContext);
  if (!ctx) throw new Error("GamesProvider is missing");
  return ctx;
}

export type JobState = "idle" | "running" | "done" | "error";

/** Runs one engine job at a time and exposes progress, result and a friendly error. */
export function useJob() {
  const api = useGamesApi();
  const { bump } = useGames();
  const [state, setState] = useState<JobState>("idle");
  const [progress, setProgress] = useState<JobProgress | null>(null);
  const [result, setResult] = useState<RunResult | null>(null);
  const [error, setError] = useState<UiError | null>(null);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const run = useCallback(
    async (job: (onProgress: (p: JobProgress) => void) => Promise<RunResult>) => {
      setState("running");
      setError(null);
      setResult(null);
      setProgress(null);
      try {
        const outcome = await job((p) => mounted.current && setProgress(p));
        if (!mounted.current) return outcome;
        setResult(outcome);
        setState("done");
        bump();
        return outcome;
      } catch (raw) {
        if (mounted.current) {
          setError(toUiError(raw));
          setState("error");
        }
        return null;
      }
    },
    [bump],
  );
  const cancel = useCallback(() => void api.cancel(), [api]);
  const reset = useCallback(() => {
    setState("idle");
    setProgress(null);
    setResult(null);
    setError(null);
  }, []);
  return { state, progress, result, error, run, cancel, reset };
}

/** A set of ids kept in localStorage (favourites). */
export function usePersistentSet(key: string): [ReadonlySet<string>, (id: string) => void] {
  const [items, setItems] = useState<ReadonlySet<string>>(() => {
    try {
      const raw = readStored(key);
      return new Set<string>(raw ? (JSON.parse(raw) as string[]) : []);
    } catch {
      return new Set<string>();
    }
  });
  const toggle = useCallback(
    (id: string) => {
      setItems((current) => {
        const next = new Set(current);
        if (next.has(id)) next.delete(id);
        else next.add(id);
        writeStored(key, JSON.stringify([...next]));
        return next;
      });
    },
    [key],
  );
  return [items, toggle];
}

/** Loads something for the selected card and reloads after every applied change. */
export function useCardData<T>(load: (cardId: string) => Promise<T>): { data: T | null; loading: boolean; error: UiError | null; reload: () => void } {
  const { card, version } = useGames();
  const [data, setData] = useState<T | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<UiError | null>(null);
  const [tick, setTick] = useState(0);
  const loadRef = useRef(load);
  loadRef.current = load;
  const cardId = card?.id ?? null;
  useEffect(() => {
    if (!cardId) {
      setLoading(false);
      setData(null);
      return;
    }
    let live = true;
    setLoading(true);
    loadRef.current(cardId).then(
      (value) => {
        if (!live) return;
        setData(value);
        setError(null);
        setLoading(false);
      },
      (raw) => {
        if (!live) return;
        setError(toUiError(raw));
        setLoading(false);
      },
    );
    return () => {
      live = false;
    };
  }, [cardId, version, tick]);
  return { data, loading, error, reload: () => setTick((n) => n + 1) };
}
