// ./src/utils/updates.ts
/**
 * Pure update-list selectors shared by the React update hook and its tests.
 * Run with `npm run test:frontend`; these helpers have no Tauri or filesystem side effects.
 * Inputs are scanned update records and an optional search query; outputs are stable stats,
 * filtered records, and display sections used by the Updates view.
 */

import type { GroupedUpdateSection, InstallPlanEntry, UpdateResult } from "../app-types";

export type InstallMode = "all" | "updates";

/** Status, not the legacy has_update flag, authorizes automatic installation. */
export function selectPlannedEntries(
  entries: readonly InstallPlanEntry[],
  mode: InstallMode,
): InstallPlanEntry[] {
  const seen = new Set<string>();
  return entries.filter((entry) => {
    const eligible = entry.status === "update_available"
      || (mode === "all" && entry.status === "not_installed");
    if (!eligible || !entry.id.trim() || seen.has(entry.id)) return false;
    seen.add(entry.id);
    return true;
  });
}

/** Fail closed on unknown/legacy failure text; these are the current IPC acknowledgements. */
export function assertBatchSucceeded(result: unknown, target: "local" | "remote"): void {
  const expected = target === "local"
    ? "Batch Update Complete"
    : "Remote transfer complete. Local manifest was not modified.";
  if (result !== expected) {
    throw new Error(typeof result === "string" && result.trim()
      ? result
      : "Unexpected batch response; completion could not be confirmed.");
  }
}

export interface UpdateStats {
  total: number;
  installed: number;
  updateCount: number;
  notInstalled: number;
}

export function getUpdateStats(updates: readonly UpdateResult[]): UpdateStats {
  return {
    total: updates.length,
    installed: updates.filter((item) => item.installed).length,
    updateCount: updates.filter((item) => item.status === "update_available").length,
    notInstalled: updates.filter((item) => item.status === "not_installed").length,
  };
}

export function filterUpdates(updates: readonly UpdateResult[], query: string): UpdateResult[] {
  const normalizedQuery = query.trim().toLowerCase();
  if (!normalizedQuery) return [...updates];

  return updates.filter((item) =>
    `${item.name} ${item.id} ${item.phase_label || ""}`
      .toLowerCase()
      .includes(normalizedQuery),
  );
}

export function groupUpdates(updates: readonly UpdateResult[]): GroupedUpdateSection[] {
  const knownStatuses = ["update_available", "not_installed", "up_to_date", "ahead_of_remote"];
  const resolved = updates.filter((item) => knownStatuses.includes(item.status));
  const core = resolved.filter(
    (item) => item.install_phase === "core_cfw" || item.install_phase === "bootloader",
  );
  const rest = resolved.filter(
    (item) => item.install_phase !== "core_cfw" && item.install_phase !== "bootloader",
  );

  return [
    {
      key: "core",
      title: "Core first",
      subtitle: "Atmosphere and Hekate always lead the install order.",
      items: core,
    },
    {
      key: "updates",
      title: "Updates available",
      subtitle: "Installed packages that have newer releases ready.",
      items: rest.filter((item) => item.status === "update_available"),
    },
    {
      key: "missing",
      title: "Ready to install",
      subtitle: "Packages available for a clean or expanded setup.",
      items: rest.filter((item) => item.status === "not_installed"),
    },
    {
      key: "current",
      title: "Installed / current",
      subtitle: "Already current, or intentionally ahead of the configured release.",
      items: rest.filter((item) => item.status === "up_to_date" || item.status === "ahead_of_remote"),
    },
    {
      key: "attention",
      title: "Needs attention",
      subtitle: "Sources that could not be resolved cleanly during scan.",
      items: updates.filter((item) => !knownStatuses.includes(item.status)),
    },
  ].filter((section) => section.items.length > 0);
}
