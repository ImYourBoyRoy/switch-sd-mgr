// ./src/views/backups/useBackups.ts
/**
 * The state of the Backups screen's lists and of one backup being made: the repository the engine lists (never a typed path), the one backup at a
 * time (plan read-only, then the copy and the read-back with bytes and a Stop, then the result), and the verify or "add a record" of one row.
 * The engine decides everything (the free space rule, the folder, what a backup of this emuMMC is); this only remembers where the flow is.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { toUiError, useGamesApi, useReadControls } from "../../api/gamesApi";
import type { EmummcBackup, EmummcBackupImage, EmummcBackupPlan, EmummcBackupRecord, EmummcBackupVerify, EmummcBackups } from "../../api/backupTypes";
import type { JobProgress, UiError } from "../../api/types";

export interface BackupsState {
  loading: boolean;
  data: EmummcBackups | null;
  error: UiError | null;
  reload: () => void;
}

/** The repository for one card (`card:LABEL`, so the engine can say which backups are of that emuMMC); read again on request and when the card changes. */
export function useBackups(cardRef: string | null): BackupsState {
  const api = useGamesApi();
  const { peek, fresh } = useReadControls();
  const [state, setState] = useState<{ loading: boolean; data: EmummcBackups | null; error: UiError | null }>(() => {
    const stored = cardRef ? peek(() => api.emummcBackups(cardRef)) : undefined;
    return { loading: cardRef !== null && stored === undefined, data: stored ?? null, error: null };
  });
  const ticket = useRef(0);
  /** `again`: the person pressed a button that means "look again", so what the shared store holds is skipped. */
  const load = useCallback(
    (again = false) => {
      if (!cardRef) return;
      const mine = (ticket.current += 1);
      setState((s) => ({ ...s, loading: true, error: null }));
      (again ? fresh(() => api.emummcBackups(cardRef)) : api.emummcBackups(cardRef)).then(
        (data) => mine === ticket.current && setState({ loading: false, data, error: null }),
        (raw) => mine === ticket.current && setState((s) => ({ ...s, loading: false, error: toUiError(raw) })),
      );
    },
    [api, fresh, cardRef],
  );
  useEffect(() => {
    const stored = cardRef ? peek(() => api.emummcBackups(cardRef)) : undefined;
    if (stored !== undefined) {
      setState({ loading: false, data: stored, error: null });
      return;
    }
    load();
    return () => {
      ticket.current += 1;
    };
  }, [api, peek, cardRef, load]);
  const reload = useCallback(() => load(true), [load]);
  return { ...state, reload };
}

export type MakeState =
  | { phase: "idle" }
  | { phase: "planning" }
  | { phase: "review"; plan: EmummcBackupPlan }
  | { phase: "working"; plan: EmummcBackupPlan }
  | { phase: "done"; plan: EmummcBackupPlan; made: EmummcBackup }
  | { phase: "error"; error: UiError; where: "plan" | "work"; plan: EmummcBackupPlan | null };

export interface MakeControls {
  state: MakeState;
  progress: JobProgress | null;
  /** Ask for the plan (read-only, quick). */
  start: () => void;
  /** The person confirmed what the review showed: copy and check. */
  confirm: () => void;
  /** Stop the copy or the check: what was made is deleted. */
  stop: () => void;
  retry: () => void;
  close: () => void;
}

export function useBackupMake(cardRef: string | null, onChanged: () => void): MakeControls {
  const api = useGamesApi();
  const [state, setState] = useState<MakeState>({ phase: "idle" });
  const [progress, setProgress] = useState<JobProgress | null>(null);
  const ticket = useRef(0);
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  const onProgress = useCallback((mine: number) => (event: JobProgress) => alive.current && mine === ticket.current && setProgress(event), []);

  const start = useCallback(() => {
    if (!cardRef) return;
    const mine = (ticket.current += 1);
    setProgress(null);
    setState({ phase: "planning" });
    api.emummcBackupPlan(cardRef).then(
      (plan) => alive.current && mine === ticket.current && setState({ phase: "review", plan }),
      (raw) => alive.current && mine === ticket.current && setState({ phase: "error", error: toUiError(raw), where: "plan", plan: null }),
    );
  }, [api, cardRef]);

  const confirm = useCallback(() => {
    if (!cardRef || state.phase !== "review" || !state.plan.enough_space) return;
    const plan = state.plan;
    const mine = (ticket.current += 1);
    setProgress(null);
    setState({ phase: "working", plan });
    api.emummcBackup(cardRef, plan.plan_hash, plan.reason, onProgress(mine)).then(
      (made) => {
        if (!alive.current || mine !== ticket.current) return;
        setState({ phase: "done", plan, made });
        onChanged();
      },
      (raw) => {
        if (!alive.current || mine !== ticket.current) return;
        setState({ phase: "error", error: toUiError(raw), where: "work", plan });
        onChanged();
      },
    );
  }, [api, cardRef, onChanged, onProgress, state]);

  const retry = useCallback(() => {
    if (state.phase === "error") start();
  }, [start, state.phase]);
  const stop = useCallback(() => void api.cancel(), [api]);
  const close = useCallback(() => {
    ticket.current += 1;
    setState({ phase: "idle" });
    setProgress(null);
  }, []);
  return { state, progress, start, confirm, stop, retry, close };
}

/** What a row is doing: checking its copy against its record, or making the record it lacks. */
export type RowWork = { kind: "verify" | "record"; image: EmummcBackupImage } | null;

export interface RowControls {
  work: RowWork;
  progress: JobProgress | null;
  /** The last result, for a calm line under the list. */
  verified: EmummcBackupVerify | null;
  recorded: EmummcBackupRecord | null;
  error: UiError | null;
  verify: (image: EmummcBackupImage) => void;
  record: (image: EmummcBackupImage) => void;
  stop: () => void;
  dismiss: () => void;
}

export function useRowWork(onChanged: () => void): RowControls {
  const api = useGamesApi();
  const [work, setWork] = useState<RowWork>(null);
  const [progress, setProgress] = useState<JobProgress | null>(null);
  const [verified, setVerified] = useState<EmummcBackupVerify | null>(null);
  const [recorded, setRecorded] = useState<EmummcBackupRecord | null>(null);
  const [error, setError] = useState<UiError | null>(null);
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  const begin = (kind: "verify" | "record", image: EmummcBackupImage) => {
    setWork({ kind, image });
    setProgress(null);
    setVerified(null);
    setRecorded(null);
    setError(null);
  };
  const finish = () => {
    if (!alive.current) return;
    setWork(null);
    onChanged();
  };
  const verify = (image: EmummcBackupImage) => {
    begin("verify", image);
    api.emummcBackupVerify(image.path, (e) => alive.current && setProgress(e)).then(
      (result) => {
        if (alive.current) setVerified(result);
        finish();
      },
      (raw) => {
        if (alive.current) setError(toUiError(raw));
        finish();
      },
    );
  };
  const record = (image: EmummcBackupImage) => {
    begin("record", image);
    api.emummcBackupRecord(image.path, (e) => alive.current && setProgress(e)).then(
      (result) => {
        if (alive.current) setRecorded(result);
        finish();
      },
      (raw) => {
        if (alive.current) setError(toUiError(raw));
        finish();
      },
    );
  };
  const stop = () => void api.cancel();
  const dismiss = () => {
    setVerified(null);
    setRecorded(null);
    setError(null);
  };
  return { work, progress, verified, recorded, error, verify, record, stop, dismiss };
}
