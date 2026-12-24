// ./src/views/care/useCareChange.ts
/**
 * The state of one change to a card from My SD: ask for the plan (read-only), show it, and only after the person confirms prepare the files and
 * put them on the card, then show the result with an Undo, or put a finished or stopped run back. One change at a time. The engine does all the
 * work and decides every refusal (the main card, a card that changed since the plan); this only remembers where the flow is.
 */
import { useCallback, useEffect, useRef, useState } from "react";
import { toUiError, useGamesApi } from "../../api/gamesApi";
import type { CareApplyView, CarePlan, CarePlanChoice, CarePlanRequest, CareUndoView } from "../../api/careTypes";
import type { JobProgress, UiError } from "../../api/types";

/** What the review says after "Leave this one alone" was pressed: which thing, which way, and the run that puts the card's note back. */
export interface LeaveNote {
  id: string;
  name: string;
  stop: boolean;
  undoId: string | null;
}

/** The review of a plan the person can change: what is ticked, which things are in scope, and whether the plan on screen is being made again. */
export interface ReviewChoice {
  /** The ids that are ticked. While the plan is made again this is what the person just chose; afterwards it is what the engine says. */
  selection: string[];
  /** The things the checklist shows (the ids the change was asked for); null: every choice the engine lists. */
  scope: string[] | null;
  /** The plan on screen is being made again for the new selection: it cannot be confirmed until the new one arrives. */
  busy: boolean;
  note: LeaveNote | null;
}

export type CareChangeState =
  | { phase: "idle" }
  | { phase: "planning"; label: string }
  | { phase: "review"; label: string; plan: CarePlan; choose: ReviewChoice | null }
  | { phase: "working"; label: string; plan: CarePlan }
  | { phase: "done"; label: string; plan: CarePlan; applied: CareApplyView }
  | { phase: "undoing"; label: string; applied: CareApplyView | null }
  | { phase: "undone"; label: string; result: CareUndoView }
  | { phase: "error"; label: string; error: UiError; where: "plan" | "work" | "undo"; plan: CarePlan | null; applied: CareApplyView | null };

export interface CareChangeControls {
  state: CareChangeState;
  progress: JobProgress | null;
  /**
   * Ask for the plan of this change (`items` left out: everything on the card that is behind). `label` names it in the panel's title. `emptyFirmwareFolder` is
   * the person's approval to empty a firmware folder that holds files. A change of more than one thing (no `items`, or several) is shown as a checklist the
   * person can tick and untick; one thing is shown as it always was.
   */
  start: (label: string, items?: string[], emptyFirmwareFolder?: boolean) => void;
  /**
   * Ask for the plan that takes these apps OFF the card (`remove`; read-only, like every plan). Nothing else is planned with it (no `items` are sent), and the review is a plain one:
   * what is taken off, what stays (the apps' settings and saves), the saved copy and Undo. Nothing is removed until the person confirms.
   */
  remove: (label: string, ids: string[]) => void;
  /**
   * Ask for the plan of a card tidy-up from Card health (`tidy`: `static_patches` and/or `empty_folders`; read-only, like every plan). Nothing else is planned with it, and the review is a plain one:
   * what goes, what stays, the saved copy and Undo. Nothing is taken off until the person confirms.
   */
  tidyUp: (label: string, tidy: string[]) => void;
  /** Tick or untick one thing in the review: the plan is made again (read-only, after a short pause) for what is ticked. */
  toggle: (id: string) => void;
  /** Remember (or with `stop` forget) "leave this one alone" for one thing on the card, then plan again without it (or with it). */
  leaveAlone: (id: string, stop: boolean) => void;
  /**
   * The person chose "Use the newest build" for one app whose version cannot be proven: plan again with it added to `replace` (and ticked), keeping every other choice.
   * Nothing is written now: the file is saved first when the plan is confirmed, and Undo puts it back.
   */
  replaceWithNewest: (id: string) => void;
  /** Put the card's "leave alone" note back as it was (the Undo of the line that says it was written). */
  undoLeaveAlone: () => void;
  dismissNote: () => void;
  /** The person confirmed the plan on screen (never while a newer plan is being made). */
  confirm: () => void;
  /** Put a run back (the one just made, or one found in the card's runs). */
  undo: (runId: string, label: string, applied?: CareApplyView | null) => void;
  /** Finish a run that was stopped before it finished, from its own plan. */
  resume: (planHash: string, label: string) => void;
  /** Try the step that failed again. */
  retry: () => void;
  stop: () => void;
  close: () => void;
}

/** The plan request for these things, with the person's own choices that travel with every plan of this review. */
function requestFor(card: string, items: string[] | undefined, replace: string[], empty?: boolean, remove: string[] = [], tidy: string[] = []): CarePlanRequest {
  return { card, refresh: true, items, ...(empty ? { replace_firmware_folder: true } : {}), ...(replace.length > 0 ? { replace } : {}), ...(remove.length > 0 ? { remove } : {}), ...(tidy.length > 0 ? { tidy } : {}) };
}

export function useCareChange(cardRef: string | null, onChanged: () => void): CareChangeControls {
  const api = useGamesApi();
  const [state, setState] = useState<CareChangeState>({ phase: "idle" });
  const [progress, setProgress] = useState<JobProgress | null>(null);
  const ticket = useRef(0);
  const last = useRef<{ items?: string[]; label: string; empty?: boolean; replace?: string[]; remove?: string[]; tidy?: string[] } | null>(null);
  /** The apps the person chose to replace with the newest build in this review (sent with every plan of it). */
  const replacing = useRef<string[]>([]);
  const alive = useRef(true);
  /** What is on screen, readable at once from an event handler (a click right after another click sees the first one). */
  const shown = useRef<CareChangeState>({ phase: "idle" });
  /** What the person has ticked, ahead of the plan that is still being made for it. */
  const ticked = useRef<string[]>([]);
  const pause = useRef<number | null>(null);
  const put = useCallback((next: CareChangeState) => {
    shown.current = next;
    setState(next);
  }, []);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      if (pause.current !== null) window.clearTimeout(pause.current);
    };
  }, []);

  const onProgress = useCallback((mine: number) => (event: JobProgress) => alive.current && mine === ticket.current && setProgress(event), []);

  /** The ids the engine says are ticked in a plan. */
  const tickedIn = (plan: CarePlan) => plan.choices.filter((c: CarePlanChoice) => c.selected).map((c: CarePlanChoice) => c.id);

  const begin = useCallback(
    (label: string, items: string[] | undefined, emptyFirmwareFolder: boolean | undefined, replace: string[], remove: string[] = [], tidy: string[] = []) => {
      if (!cardRef) return;
      const mine = (ticket.current += 1);
      if (pause.current !== null) window.clearTimeout(pause.current);
      replacing.current = replace;
      last.current = { items, label, empty: emptyFirmwareFolder, replace, remove, tidy };
      setProgress(null);
      put({ phase: "planning", label });
      // The click is the person's say-so for the online lookup (a plan needs the downloads' addresses and checksums).
      api.carePlan(requestFor(cardRef, items, replace, emptyFirmwareFolder, remove, tidy), onProgress(mine)).then(
        (plan) => {
          if (!alive.current || mine !== ticket.current) return;
          // More than one thing can be chosen: a checklist. One thing (or the firmware with the folder approval) is shown as a plain review, and so is a removal or a tidy-up: what is taken off is said, not ticked.
          const choose = remove.length === 0 && tidy.length === 0 && (items === undefined || items.length > 1) && plan.choices.length > 0;
          ticked.current = tickedIn(plan);
          put({ phase: "review", label, plan, choose: choose ? { selection: ticked.current, scope: items ?? null, busy: false, note: null } : null });
          // The plan compared the real files: when it found nothing to change, the page's own counts may still say "behind", so read it again.
          if (!plan.executable && plan.refusals.length === 0) onChanged();
        },
        (raw) => alive.current && mine === ticket.current && put({ phase: "error", label, error: toUiError(raw), where: "plan", plan: null, applied: null }),
      );
    },
    [api, cardRef, onChanged, onProgress, put],
  );

  const start = useCallback((label: string, items?: string[], emptyFirmwareFolder?: boolean) => begin(label, items, emptyFirmwareFolder, []), [begin]);

  // A removal asks for no other change: with `remove` and no `items` the engine plans only the removals.
  const remove = useCallback((label: string, ids: string[]) => begin(label, undefined, undefined, [], ids), [begin]);

  // A tidy-up asks for no other change: with `tidy` and no `items` the engine plans only the tidy-up.
  const tidyUp = useCallback((label: string, tidy: string[]) => begin(label, undefined, undefined, [], [], tidy), [begin]);

  /** Plans again for a selection (read-only, the same call as the first plan): the shown plan is replaced only by the answer to the newest selection. */
  const replan = useCallback(
    (selection: string[], note: LeaveNote | null) => {
      const current = shown.current;
      if (!cardRef || current.phase !== "review" || !current.choose) return;
      const { label, choose } = current;
      const mine = (ticket.current += 1);
      const remove = last.current?.remove ?? [];
      last.current = { items: selection, label, replace: replacing.current, remove };
      api.carePlan(requestFor(cardRef, selection, replacing.current, undefined, remove), onProgress(mine)).then(
        (plan) => {
          if (!alive.current || mine !== ticket.current) return;
          ticked.current = tickedIn(plan);
          put({ phase: "review", label, plan, choose: { ...choose, selection: ticked.current, busy: false, note } });
        },
        (raw) => alive.current && mine === ticket.current && put({ phase: "error", label, error: toUiError(raw), where: "plan", plan: null, applied: null }),
      );
    },
    [api, cardRef, onProgress, put],
  );

  const toggle = useCallback(
    (id: string) => {
      const current = shown.current;
      if (current.phase !== "review" || !current.choose) return;
      const choice = current.plan.choices.find((c) => c.id === id);
      // A thing that is left alone or that another thing needs cannot be ticked or unticked here (the row says why).
      if (!choice || choice.locked || choice.left_alone) return;
      const next = ticked.current.includes(id) ? ticked.current.filter((x) => x !== id) : [...ticked.current, id];
      ticked.current = next;
      ticket.current += 1;
      put({ ...current, choose: { ...current.choose, selection: next, busy: true, note: null } });
      if (pause.current !== null) window.clearTimeout(pause.current);
      pause.current = window.setTimeout(() => {
        pause.current = null;
        replan(next, null);
      }, REPLAN_PAUSE_MS);
    },
    [put, replan],
  );

  const leaveAlone = useCallback(
    (id: string, stop: boolean) => {
      const current = shown.current;
      if (!cardRef || current.phase !== "review" || !current.choose) return;
      const name = current.plan.choices.find((c) => c.id === id)?.name ?? id;
      if (pause.current !== null) window.clearTimeout(pause.current);
      const mine = (ticket.current += 1);
      put({ ...current, choose: { ...current.choose, busy: true, note: null } });
      // Written to the card's own record through the journaled writer; then the plan is made again without it (or, when stopped, with it ticked).
      api.careLeaveAlone({ card: cardRef, item: id, stop }, onProgress(mine)).then(
        (view) => {
          if (!alive.current || mine !== ticket.current) return;
          const next = stop ? [...new Set([...ticked.current, id])] : ticked.current.filter((x) => x !== id);
          ticked.current = next;
          const now = shown.current;
          if (now.phase === "review" && now.choose) put({ ...now, choose: { ...now.choose, selection: next, busy: true, note: { id, name, stop, undoId: view.undo_id } } });
          replan(next, { id, name, stop, undoId: view.undo_id });
          onChanged();
        },
        (raw) => alive.current && mine === ticket.current && put({ phase: "error", label: current.label, error: toUiError(raw), where: "plan", plan: null, applied: null }),
      );
    },
    [api, cardRef, onChanged, onProgress, put, replan],
  );

  const replaceWithNewest = useCallback(
    (id: string) => {
      const current = shown.current;
      if (!cardRef || current.phase !== "review") return;
      if (pause.current !== null) window.clearTimeout(pause.current);
      const replace = [...new Set([...replacing.current, id])];
      if (current.choose) {
        // The checklist keeps what the person ticked and left alone; the app joins the ticked things and the plan is made again (read-only).
        replacing.current = replace;
        const next = [...new Set([...ticked.current, id])];
        ticked.current = next;
        ticket.current += 1;
        put({ ...current, choose: { ...current.choose, selection: next, busy: true, note: null } });
        replan(next, null);
      } else {
        // One thing was asked for: the same thing is planned again with the choice.
        const items = last.current?.items;
        begin(current.label, items ? [...new Set([...items, id])] : items, last.current?.empty, replace, last.current?.remove ?? [], last.current?.tidy ?? []);
      }
    },
    [begin, cardRef, put, replan],
  );

  const undoLeaveAlone = useCallback(() => {
    const current = shown.current;
    if (!cardRef || current.phase !== "review" || !current.choose?.note?.undoId) return;
    const { note } = current.choose;
    const undoId = note.undoId;
    if (!undoId) return;
    const mine = (ticket.current += 1);
    put({ ...current, choose: { ...current.choose, busy: true, note: null } });
    api.careUndo(cardRef, undoId, onProgress(mine)).then(
      () => {
        if (!alive.current || mine !== ticket.current) return;
        // The card's note is as it was: what was ticked goes back as it was too.
        const back = note.stop ? ticked.current.filter((x) => x !== note.id) : [...new Set([...ticked.current, note.id])];
        ticked.current = back;
        replan(back, null);
        onChanged();
      },
      (raw) => alive.current && mine === ticket.current && put({ phase: "error", label: current.label, error: toUiError(raw), where: "undo", plan: null, applied: null }),
    );
  }, [api, cardRef, onChanged, onProgress, put, replan]);

  const dismissNote = useCallback(() => {
    const current = shown.current;
    if (current.phase === "review" && current.choose?.note) put({ ...current, choose: { ...current.choose, note: null } });
  }, [put]);

  const run = useCallback(
    (label: string, plan: CarePlan | null, planHash: string) => {
      if (!cardRef) return;
      const mine = (ticket.current += 1);
      setProgress(null);
      put(plan ? { phase: "working", label, plan } : { phase: "undoing", label, applied: null });
      api.careMakeCurrent(cardRef, planHash, onProgress(mine)).then(
        (applied) => {
          if (!alive.current || mine !== ticket.current) return;
          put(plan ? { phase: "done", label, plan, applied } : { phase: "undone", label, result: { run: applied.run, card: applied.card, state: "rolled_back", files_restored: 0, files_removed: 0, themes_switched_on: 0, summary: applied.summary } });
          onChanged();
        },
        (raw) => {
          if (!alive.current || mine !== ticket.current) return;
          const error = toUiError(raw);
          put({ phase: "error", label, error, where: "work", plan, applied: null });
          // A partly finished update (the card's files went on, the firmware did not) changed the card: the page reads it again.
          if (error.kind === "partly_updated") onChanged();
        },
      );
    },
    [api, cardRef, onChanged, onProgress, put],
  );

  const confirm = useCallback(() => {
    const current = shown.current;
    if (current.phase !== "review") return;
    // The plan that is confirmed is exactly the one on screen: never while a newer one is being made, never with nothing ticked.
    if (current.choose && (current.choose.busy || current.choose.selection.length === 0)) return;
    run(current.label, current.plan, current.plan.plan_hash);
  }, [run]);

  const resume = useCallback(
    (planHash: string, label: string) => {
      // A stopped run is finished from its own saved plan: nothing new is decided here.
      run(label, null, planHash);
    },
    [run],
  );

  const undo = useCallback(
    (runId: string, label: string, applied: CareApplyView | null = null) => {
      if (!cardRef) return;
      const mine = (ticket.current += 1);
      setProgress(null);
      put({ phase: "undoing", label, applied });
      api.careUndo(cardRef, runId, onProgress(mine)).then(
        (result) => {
          if (!alive.current || mine !== ticket.current) return;
          put({ phase: "undone", label, result });
          onChanged();
        },
        (raw) => alive.current && mine === ticket.current && put({ phase: "error", label, error: toUiError(raw), where: "undo", plan: null, applied }),
      );
    },
    [api, cardRef, onChanged, onProgress, put],
  );

  const retry = useCallback(() => {
    const current = shown.current;
    if (current.phase !== "error") return;
    if (current.where === "plan" && last.current) begin(last.current.label, last.current.items, last.current.empty, last.current.replace ?? [], last.current.remove ?? [], last.current.tidy ?? []);
    // The card's files were already updated and only the firmware did not go in: running the same plan again would find the files changed,
    // so it is planned again from what the card holds now (the files are current, so the plan is the firmware alone), shown, and confirmed once more.
    else if (current.where === "work" && current.error.kind === "partly_updated") start(current.label, ["system_software"]);
    else if (current.where === "work" && current.plan) run(current.label, current.plan, current.plan.plan_hash);
    else if (current.where === "undo" && current.applied) undo(current.applied.undo_id, current.label, current.applied);
    else put({ phase: "idle" });
  }, [begin, put, run, start, undo]);

  const stop = useCallback(() => void api.cancel(), [api]);
  const close = useCallback(() => {
    ticket.current += 1;
    if (pause.current !== null) window.clearTimeout(pause.current);
    put({ phase: "idle" });
    setProgress(null);
  }, [put]);

  return { state, progress, start, remove, tidyUp, toggle, leaveAlone, replaceWithNewest, undoLeaveAlone, dismissNote, confirm, undo, resume, retry, stop, close };
}

/** The pause after the last tick before the plan is made again (a quick run of ticks makes one plan, for the final selection). */
const REPLAN_PAUSE_MS = 300;
