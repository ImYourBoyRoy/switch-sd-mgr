// ./src/api/mockHealthFixes.ts
/**
 * The mock engine's side of "Fixes for what Card health finds": the empty folders on the memory card and the old signature patches (the two tidy-ups the care plan takes as `tidy`),
 * and the findings that carry them. The mock card has `es_patches` and `nfim_ctest` (the old ones) and `bluetooth_patches` (kept), and 2 empty folders on the memory card. A confirmed
 * tidy-up changes what the next health read says, and its Undo puts it back. The leftover entries of archived games are not kept here: they are the games list itself.
 */
import type { CardStatus, CareApplyView, CarePlan, CarePlanRequest, CarePlanStep, CareUndoView } from "./careTypes";
import { hashOf, mockCareApplied, mockCareUndone, mockCarePlan } from "./mockCareChange";
import type { Game, HealthFinding, HealthReport } from "./types";

const CARD_FOLDERS = 2;
const OLD_PATCHES = ["es_patches", "nfim_ctest"];
const KEPT_PATCHES = ["bluetooth_patches"];

function tidyStep(id: string, name: string, paths: string[], total: number, kept: string[]): CarePlanStep {
  return { order: 0, id, name, kind: "cleanup", action: "remove", from: null, to: null, bytes: null, origin: null, proof: null, asset: null, note: null, themes: [], recorded_files: 0, changes: paths.map((path) => ({ path, action: "remove" as const })), changes_total: total, moves: [], required_by: [], why: null, kept, kept_total: kept.length };
}

export interface MockHealthFixes {
  /** How many empty folders the memory card holds now. */
  cardFolders: () => number;
  /** The plan of a `tidy` request (read-only), or null when the request is not a tidy-up. */
  plan: (status: CardStatus, request: CarePlanRequest, now: string) => CarePlan | null;
  isTidy: (plan: CarePlan) => boolean;
  /** Confirm a tidy plan: the card changes (the next health read says so). */
  apply: (plan: CarePlan, run: string) => CareApplyView;
  /** Put a tidy run back; null when the run is not one of these. */
  undo: (card: string, run: string) => CareUndoView | null;
  /** The health report as the card is now: the memory card's folders, the signature patches, the leftover entries of archived games. */
  decorate: (report: HealthReport, state: { consoleTidy: boolean; games: readonly Game[] }) => void;
}

export function createHealthFixes(): MockHealthFixes {
  let cardFolders = CARD_FOLDERS;
  let patches = true;
  const runs = new Map<string, { plan: CarePlan }>();
  const ids = (plan: CarePlan) => plan.steps.map((s) => s.id);

  return {
    cardFolders: () => cardFolders,
    plan(status, request, now) {
      const wanted = request.tidy ?? [];
      if (wanted.length === 0) return null;
      const steps: CarePlanStep[] = [];
      if (wanted.includes("static_patches") && patches) steps.push(tidyStep("static_patches", "The old signature patches", OLD_PATCHES.map((p) => `atmosphere/exefs_patches/${p}`), OLD_PATCHES.length, KEPT_PATCHES.map((p) => `atmosphere/exefs_patches/${p}/`)));
      if (wanted.includes("empty_folders") && cardFolders > 0) steps.push(tidyStep("empty_folders", "Empty folders on the memory card", Array.from({ length: Math.min(cardFolders, 20) }, (_, i) => `Nintendo/Contents/registered/${(0xef56 + i).toString(16)}`), cardFolders, []));
      // The same plan the engine gives for "nothing but this": no apps, no downloads, no space to find.
      const base = mockCarePlan(status, { card: request.card, items: [] }, now);
      return {
        ...base,
        plan_hash: hashOf(`${status.card.label}|tidy|${steps.map((s) => `${s.id}:${s.changes_total}`).join(",")}`),
        executable: steps.length > 0,
        sentence: { ...base.sentence, updates: 0, adds: 0, removes: 0, moves: 0, bytes: 0, themes_switched_off: 0, system: null },
        steps: steps.map((s, i) => ({ ...s, order: i + 1 })),
        choices: [],
        downloads: [],
        themes: [],
        space: { needed_bytes: 0, free_bytes: base.space.free_bytes, over_by_bytes: 0, fits: true, estimate: false },
        left_out: [],
        refusals: [],
        warnings: [],
        firmware: null,
      };
    },
    isTidy: (plan) => plan.steps.length > 0 && plan.steps.every((s) => s.id === "static_patches" || s.id === "empty_folders"),
    apply(plan, run) {
      runs.set(run, { plan });
      if (ids(plan).includes("static_patches")) patches = false;
      if (ids(plan).includes("empty_folders")) cardFolders = 0;
      return mockCareApplied(plan, run);
    },
    undo(card, run) {
      const done = runs.get(run);
      if (!done) return null;
      runs.delete(run);
      if (ids(done.plan).includes("static_patches")) patches = true;
      if (ids(done.plan).includes("empty_folders")) cardFolders = CARD_FOLDERS;
      return mockCareUndone(card, run, done.plan);
    },
    decorate(report, { consoleTidy, games }) {
      const findings: HealthFinding[] = report.findings.filter((f) => f.id !== "f2b");
      // The memory card's empty folders: their own finding with their own fix (it goes when there are none).
      if (cardFolders > 0) {
        const at = findings.findIndex((f) => f.id === "f2") + 1 || 1;
        findings.splice(at, 0, { id: "f2b", code: "empty_folders", severity: "advice", count: cardFolders, fixCount: cardFolders, fixKind: "card_tidy", title: "Empty folders on the memory card", whatHappened: `${cardFolders} empty folders are left over from removed games.`, stillSafe: "They are harmless; the console leaves some behind itself.", whatToDo: "You can tidy them up (a safe clean-up).", details: ["Contents/registered/ef56", "Contents/registered/ef57"].slice(0, cardFolders) });
      }
      if (patches) findings.push({ id: "f6", code: "signature_patches", severity: "warning", count: OLD_PATCHES.length, fixCount: OLD_PATCHES.length, fixKind: "static_patches", title: "Signature patches", whatHappened: "sys-patch is installed, and the older patch folders es_patches and nfim_ctest are still on the card too. They do the same job.", stillSafe: "Your games and saves were not changed, and your other patch folders are not touched.", whatToDo: "Remove the old patches; sys-patch keeps doing the job.", details: OLD_PATCHES.map((p) => `atmosphere/exefs_patches/${p}`) });
      // The console keeps an entry for every archived game: its files are gone, the entry stays in the console's list.
      const archived = games.filter((g) => g.archived === true);
      if (archived.length > 0) findings.push({ id: "f7", code: "archived_entries", severity: "advice", count: archived.length, fixCount: archived.length, fixKind: "archived_entries", fixIds: archived.map((g) => g.id), title: "Archived games", whatHappened: `${archived.length} games are archived: their files are gone, but the console still lists them.`, stillSafe: "Nothing was changed, and your saved progress is kept.", whatToDo: "You can remove the leftover entries.", details: [...archived.slice(0, 20).map((g) => g.id), ...(archived.length > 20 ? [`... and ${archived.length - 20} more`] : [])] });
      report.findings = findings;
      report.tidy = { emptyFoldersFound: (consoleTidy ? 4 : 0) + cardFolders, emptyFoldersRemovable: consoleTidy ? 4 : 0, emptyFoldersRemovableOnCard: cardFolders, archiveMarkers: consoleTidy ? 2 : 0 };
    },
  };
}
