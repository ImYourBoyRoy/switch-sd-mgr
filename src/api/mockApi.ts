// ./src/api/mockApi.ts
/** In-memory engine used by tests, `?mock=1` and browser development. Behaves like the real one: plans, refusals, undo. */
import type { AddSelection, GamesApi, ProgressListener } from "./gamesApi";
import { UiErrorException } from "./gamesApi";
import { artwork, buildCards, buildGames, buildHealth, buildSources, MOCK_NOW } from "./mockData";
import type {
  CardInfo,
  FoundGame,
  Game,
  GameDetail,
  HealthFinding,
  LibrarySource,
  Plan,
  PlanItem,
  RunResult,
  SpaceReport,
  StorageKind,
  UndoEntry,
} from "./types";

const GB = 1_000_000_000;

export interface MockOptions {
  /** Milliseconds each fake step takes; tests pass 0. */
  delayMs?: number;
  /** Fail the next run with this error kind (to test the error screens). */
  failNextRun?: "card_removed" | "no_space" | "helper_missing" | "damaged";
  helperInstalled?: boolean;
}

const LIBRARY_ONLY: Array<[string, string, number]> = [
  ["Treasure Tides", "Blue Door", 2.4],
  ["Pet Parade", "Meadow Games", 1.1],
  ["Hero Hall", "Candy Peak Games", 3.6],
  ["Volcano Run", "Fossil Fun", 0.7],
];

export function createMockApi(options: MockOptions = {}): GamesApi {
  const delay = options.delayMs ?? 120;
  let failNext = options.failNextRun;
  const helperInstalled = options.helperInstalled ?? true;
  const cards = buildCards();
  const gamesByCard = new Map<string, Game[]>([
    ["card-test", buildGames().slice(0, 12)],
    ["card-main", buildGames()],
    ["card-rcm", []],
  ]);
  let sources = buildSources();
  const plans = new Map<string, { plan: Plan; apply: () => void }>();
  const undoByCard = new Map<string, UndoEntry[]>();
  const listeners = new Set<(c: CardInfo[]) => void>();
  let cancelled = false;
  let counter = 0;
  const nextId = (prefix: string) => `${prefix}-${(counter += 1)}`;

  const sleep = (ms: number) => (ms > 0 ? new Promise<void>((r) => setTimeout(r, ms)) : Promise.resolve());
  const card = (id: string): CardInfo => {
    const found = cards.find((c) => c.id === id);
    if (!found) throw new UiErrorException({ kind: "card_removed", subject: id });
    return found;
  };
  const gamesOf = (id: string) => gamesByCard.get(id) ?? [];

  function protect(cardId: string) {
    if (!card(cardId).writable) throw new UiErrorException({ kind: "protected", subject: card(cardId).label });
  }

  function makePlan(cardId: string, kind: Plan["kind"], items: PlanItem[], added: number, freed: number, apply: () => void, extra: Partial<Plan> = {}): Plan {
    const c = card(cardId);
    const plan: Plan = {
      id: nextId("plan"),
      kind,
      items,
      bytesAdded: added,
      bytesFreed: freed,
      freeAfterBytes: c.freeBytes - added + freed,
      refusals: [],
      warnings: [],
      changesCard: true,
      needsHelper: !helperInstalled,
      details: [`plan ${kind}`, `${items.length} item(s)`],
      ...extra,
    };
    if (plan.freeAfterBytes < 0) plan.refusals.push({ code: "no_space" });
    plans.set(plan.id, { plan, apply });
    return plan;
  }

  const api: GamesApi = {
    async listCards() {
      await sleep(delay / 2);
      return cards.map((c) => ({ ...c }));
    },
    async listGames(cardId) {
      await sleep(delay);
      card(cardId);
      return gamesOf(cardId).map((g) => ({ ...g }));
    },
    async getGame(cardId, gameId): Promise<GameDetail> {
      await sleep(delay / 2);
      const game = gamesOf(cardId).find((g) => g.id === gameId);
      if (!game) throw new UiErrorException({ kind: "unknown", detail: "not found" });
      return { ...game, languages: ["English", "Spanish", "French"], ticketCount: game.parts.length };
    },
    async librarySources() {
      return sources.map((s) => ({ ...s }));
    },
    async saveLibrarySources(next: LibrarySource[]) {
      sources = next.map((s) => ({ ...s }));
      return sources.map((s) => ({ ...s }));
    },
    async scanLibrary(cardId, onProgress?: ProgressListener): Promise<FoundGame[]> {
      const installed = new Set(gamesOf(cardId).map((g) => g.name));
      const found: FoundGame[] = [];
      onProgress?.({ stage: "scan", message: "Looking through your game folders", done: 0, total: 3 });
      await sleep(delay);
      LIBRARY_ONLY.forEach(([name, publisher, gb], i) => {
        if (installed.has(name)) return;
        found.push({ id: `found-${i}`, name, publisher, iconUrl: artwork(name, i + 3), sizeBytes: gb * GB, state: "new", brings: ["The game", i % 2 ? "Update 1.1" : "Extra content"], sourceLabel: "Games on my server" });
      });
      gamesOf(cardId).slice(0, 4).forEach((g, i) => {
        if (g.update) found.push({ id: `found-upd-${g.id}`, name: g.name, publisher: g.publisher, iconUrl: g.iconUrl, sizeBytes: g.update.sizeBytes, state: "update", brings: [`Update ${g.update.toVersion}`], sourceLabel: g.update.sourceLabel });
        else if (i === 2) found.push({ id: `found-ext-${g.id}`, name: g.name, publisher: g.publisher, iconUrl: g.iconUrl, sizeBytes: 0.3 * GB, state: "extra", brings: ["2 extra packs"], sourceLabel: "Games on my server" });
        else found.push({ id: `found-have-${g.id}`, name: g.name, publisher: g.publisher, iconUrl: g.iconUrl, sizeBytes: g.sizeBytes, state: "have", brings: ["Already on this card"], sourceLabel: "Games on my server" });
      });
      found.push({ id: "found-bad", name: "Broken Download", publisher: "Unknown", sizeBytes: 1.2 * GB, state: "problem", brings: [], sourceLabel: "Old downloads", problem: "content_missing" });
      onProgress?.({ stage: "scan", message: "Done looking", done: 3, total: 3 });
      return found;
    },
    async planAdd(cardId, selection: AddSelection) {
      await sleep(delay / 2);
      protect(cardId);
      const library = await api.scanLibrary(cardId);
      const chosen = library.filter((f) => selection.foundIds.includes(f.id));
      const items: PlanItem[] = chosen.map((f) => ({ gameName: f.name, iconUrl: f.iconUrl, what: f.brings.join(", "), sizeBytes: f.sizeBytes }));
      const added = chosen.reduce((s, f) => s + f.sizeBytes, 0);
      const plan = makePlan(cardId, "add", items, added, 0, () => {
        const list = gamesOf(cardId);
        chosen.forEach((f) => {
          if (f.state === "new") {
            list.unshift({ id: nextId("g"), name: f.name, publisher: f.publisher, displayVersion: "1.0.0", iconUrl: f.iconUrl, sizeBytes: f.sizeBytes, storage: selection.storage, parts: [], extraMissing: 0, problems: [] });
          }
        });
      });
      chosen.forEach((f) => {
        if (f.state === "problem") plan.refusals.push({ code: "missing_content", gameName: f.name });
        if (f.state === "extra") plan.warnings.push({ code: "needs_newer_system", gameName: f.name });
      });
      return plan;
    },
    async planUpdates(cardId) {
      await sleep(delay / 2);
      protect(cardId);
      const games = gamesOf(cardId).filter((g) => g.update);
      const items: PlanItem[] = games.map((g) => ({ gameName: g.name, iconUrl: g.iconUrl, what: `Update ${g.update?.toVersion}`, sizeBytes: g.update?.sizeBytes ?? 0 }));
      const added = items.reduce((s, i) => s + i.sizeBytes, 0);
      const plan = makePlan(cardId, "update", items, added, 0, () => {
        games.forEach((g) => {
          g.displayVersion = g.update?.toVersion ?? g.displayVersion;
          g.update = undefined;
        });
      });
      return { plan, offers: games.map((g) => ({ gameId: g.id, what: `Update ${g.update?.toVersion}` })) };
    },
    async planRemove(cardId, gameId, parts) {
      await sleep(delay / 2);
      protect(cardId);
      const game = gamesOf(cardId).find((g) => g.id === gameId);
      if (!game) throw new UiErrorException({ kind: "unknown", detail: "not found" });
      const freed = parts === "everything" ? game.sizeBytes : game.parts.filter((p) => (parts === "extras" ? p.kind === "extra" : p.kind === "update")).reduce((s, p) => s + p.sizeBytes, 0);
      return makePlan(cardId, "remove", [{ gameName: game.name, iconUrl: game.iconUrl, what: parts === "everything" ? "Everything" : parts === "extras" ? "Extra content" : "Update", sizeBytes: freed }], 0, freed, () => {
        if (parts === "everything") gamesByCard.set(cardId, gamesOf(cardId).filter((g) => g.id !== gameId));
        else game.parts = game.parts.filter((p) => (parts === "extras" ? p.kind !== "extra" : p.kind !== "update"));
      });
    },
    async planMove(cardId, gameId, to: StorageKind) {
      await sleep(delay / 2);
      protect(cardId);
      const game = gamesOf(cardId).find((g) => g.id === gameId);
      if (!game) throw new UiErrorException({ kind: "unknown", detail: "not found" });
      return makePlan(cardId, "move", [{ gameName: game.name, iconUrl: game.iconUrl, what: to === "card" ? "Move to the memory card" : "Move to console storage", sizeBytes: game.sizeBytes }], 0, 0, () => {
        game.storage = to;
      }, { warnings: [{ code: "space_unchecked", gameName: game.name }] });
    },
    async runPlan(cardId, planId, onProgress): Promise<RunResult> {
      cancelled = false;
      const entry = plans.get(planId);
      if (!entry) throw new UiErrorException({ kind: "unknown", detail: "plan expired" });
      protect(cardId);
      if (entry.plan.refusals.length > 0) throw new UiErrorException({ kind: "damaged", detail: "plan has refusals" });
      const steps = ["Checking your memory card", "Preparing the change", "Copying your games", "Checking everything", "Saving an undo"];
      for (let i = 0; i < steps.length; i += 1) {
        if (cancelled) throw new UiErrorException({ kind: "cancelled" });
        onProgress?.({ stage: `step-${i}`, message: steps[i], done: i, total: steps.length });
        await sleep(delay);
        if (failNext && i === 2) {
          const kind = failNext;
          failNext = undefined;
          throw new UiErrorException({ kind, subject: card(cardId).label, detail: `mock ${kind}` });
        }
      }
      entry.apply();
      onProgress?.({ stage: "done", message: "All done", done: steps.length, total: steps.length });
      const undo: UndoEntry = { id: nextId("undo"), createdAt: MOCK_NOW, description: entry.plan.items.map((i) => i.gameName).join(", "), sizeBytes: entry.plan.bytesAdded + entry.plan.bytesFreed, canUndo: true };
      undoByCard.set(cardId, [undo, ...(undoByCard.get(cardId) ?? [])]);
      plans.delete(planId);
      return { undoId: undo.id, summary: "Done. Your card is safe and checked." };
    },
    async cancel() {
      cancelled = true;
    },
    async spaceReport(cardId): Promise<SpaceReport> {
      await sleep(delay / 2);
      const c = card(cardId);
      const games = gamesOf(cardId);
      const slices = games.map((g) => ({ gameId: g.id, name: g.name, sizeBytes: g.sizeBytes, storage: g.storage, lastPlayed: g.lastPlayed })).sort((a, b) => b.sizeBytes - a.sizeBytes);
      const big = slices.filter((s) => s.sizeBytes > 3 * GB && (!s.lastPlayed || MOCK_NOW - s.lastPlayed > 90 * 86400)).slice(0, 3);
      return {
        totalBytes: c.sizeBytes,
        freeBytes: c.freeBytes,
        slices,
        leftovers: [
          { id: "lo1", kind: "unused_content", sizeBytes: 0.9 * GB, count: 3 },
          { id: "lo2", kind: "empty_folders", sizeBytes: 0, count: 4 },
        ],
        advice: big.length ? [{ id: "ad1", kind: "big_unplayed", gameIds: big.map((b) => b.gameId), savesBytes: big.reduce((s, b) => s + b.sizeBytes, 0) }, { id: "ad2", kind: "leftovers", gameIds: [], savesBytes: 0.9 * GB }] : [{ id: "ad2", kind: "leftovers", gameIds: [], savesBytes: 0.9 * GB }],
      };
    },
    async cardHealth(cardId): Promise<HealthFinding[]> {
      await sleep(delay / 2);
      const c = card(cardId);
      if (!c.writable) return [{ id: "p1", code: "protected_card", severity: "info" }, { id: "p2", code: "files_ok", severity: "ok" }];
      return buildHealth();
    },
    async runFix(cardId, fixId, onProgress): Promise<RunResult> {
      protect(cardId);
      onProgress?.({ stage: "fix", message: "Tidying up", done: 0, total: 1 });
      await sleep(delay);
      onProgress?.({ stage: "fix", message: "Tidied", done: 1, total: 1 });
      return { summary: `Fixed (${fixId}).`, undoId: undefined };
    },
    async listUndo(cardId) {
      return (undoByCard.get(cardId) ?? []).map((u) => ({ ...u }));
    },
    async undo(cardId, undoId): Promise<RunResult> {
      protect(cardId);
      await sleep(delay);
      undoByCard.set(cardId, (undoByCard.get(cardId) ?? []).map((u) => (u.id === undoId ? { ...u, canUndo: false } : u)));
      return { summary: "Put back the way it was." };
    },
    async helperStatus() {
      return { platformSupported: true, installed: helperInstalled, setupCommand: helperInstalled ? undefined : "sudo bash tools/card/install-sudo-helpers.sh" };
    },
    subscribeCards(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
  };
  return api;
}
