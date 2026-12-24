// ./src/views/games/actionLabels.ts
/**
 * The words of a button that confirms a change: every one names the act and its object ("Move Castle Builders", "Remove 4 empty folders"), never
 * "Do it" or "Fix it" (docs/UX.md 8.3). "Try again" is for a retry only. Pure: the screens pass the finding, the advice or the request.
 */
import { t } from "../../i18n";
import type { Advice, HealthFinding } from "../../api/types";
import type { ActionRequest } from "./ActionFlow";

const FOLDERS = new Set(["empty_folders", "folders_leftover"]);
const FILES = new Set(["leftover_files", "content_unused"]);

/** The count a finding carries: the engine's own number (what the clean-up removes when it says so), else the list of things it names. */
function countOf(finding: Pick<HealthFinding, "count" | "fixCount" | "details" | "fixIds">): number {
  return finding.fixCount ?? finding.count ?? finding.fixIds?.length ?? finding.details?.length ?? 0;
}

/** The button of a finding that can be fixed on the spot: what it will do, and to how many things. */
export function fixLabel(finding: Pick<HealthFinding, "code" | "count" | "fixCount" | "details" | "fixKind" | "fixIds">): string {
  const count = countOf(finding);
  // The fixes of Card health that run through the care change or the removal review are named for what they take away.
  if (finding.fixKind === "static_patches") return t("fix.label.patches");
  if (finding.fixKind === "archived_entries" && count > 0) return t("fix.label.archived", { count });
  if (finding.fixKind === "card_tidy" && count > 0) return t("fix.label.folders", { count });
  if (FOLDERS.has(finding.code) && count > 0) return t("fix.label.folders", { count });
  if (FILES.has(finding.code) && count > 0) return t("fix.label.files", { count });
  return t("fix.label.card");
}

/** The one-click tidy button: empty folders and folder markers, each named for what it is. */
export function tidyLabel(advice: Pick<Advice, "kind" | "savesBytes" | "folders" | "markers">): string {
  if (advice.kind === "folders") {
    const folders = advice.folders ?? advice.savesBytes;
    const markers = advice.markers ?? 0;
    if (folders > 0 && markers > 0) return t("fix.label.foldersAndMarkers", { folders, markers });
    if (folders > 0) return t("fix.label.folders", { count: folders });
    if (markers > 0) return t("fix.label.markers", { count: markers });
  }
  if (advice.kind === "duplicate") return t("fix.label.duplicates");
  return t("fix.label.leftovers");
}

/** The confirm button of a single change opened from a game or from card care. */
export function confirmFor(request: ActionRequest): string {
  if (request.kind === "move") return t("plan.confirm.move", { name: request.game.name });
  if (request.kind === "update") return t("plan.confirm.update", { name: request.game.name });
  if (request.kind === "reinstall") return t(request.what === "update" ? "reinstall.confirm.update" : request.what === "extras" ? "reinstall.confirm.extras" : "reinstall.confirm.game", { name: request.game.name });
  return t("fix.label.card");
}
