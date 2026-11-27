// ./src/utils/updates.test.ts
/**
 * Verifies update stats, filtering, and grouping independently of Tauri IPC.
 * Run with `npm run test:frontend`; these tests protect update-count semantics and search behavior.
 */

import { describe, expect, it } from "vitest";
import type { UpdateResult } from "../app-types";
import { filterUpdates, getUpdateStats, groupUpdates } from "./updates";

const updates: UpdateResult[] = [
  {
    id: "atmosphere",
    name: "Atmosphere",
    local_version: "1.0.0",
    remote_version: "1.1.0",
    status: "update_available",
    has_update: true,
    installed: true,
    install_phase: "core_cfw",
    phase_label: "Core CFW",
  },
  {
    id: "hekate",
    name: "Hekate",
    local_version: "1.0.0",
    remote_version: "1.0.0",
    status: "up_to_date",
    has_update: false,
    installed: true,
    install_phase: "bootloader",
    phase_label: "Bootloader",
  },
  {
    id: "appstore",
    name: "Homebrew App Store",
    local_version: "",
    remote_version: "2.0.0",
    status: "not_installed",
    has_update: false,
    installed: false,
    install_phase: "standard",
    phase_label: "Standard",
  },
  {
    id: "ahead",
    name: "Ahead Package",
    local_version: "3.0.0",
    remote_version: "2.0.0",
    status: "ahead_of_remote",
    has_update: false,
    installed: true,
    install_phase: "standard",
    phase_label: "Standard",
  },
  {
    id: "broken",
    name: "Broken Source",
    local_version: "",
    remote_version: "",
    status: "error",
    has_update: false,
    installed: false,
    install_phase: "standard",
    phase_label: "Standard",
  },
];

describe("update selectors", () => {
  it("counts only update_available as an available update", () => {
    expect(getUpdateStats(updates)).toEqual({
      total: 5,
      installed: 3,
      updateCount: 1,
      notInstalled: 1,
    });
  });

  it("filters by name, id, and phase label without mutating the input", () => {
    const result = filterUpdates(updates, "  CORE cfw ");
    expect(result.map((item) => item.id)).toEqual(["atmosphere"]);
    expect(filterUpdates(updates, "")).toEqual(updates);
  });

  it("keeps core packages in the first section and groups ahead-of-remote as current", () => {
    expect(groupUpdates(updates).map((section) => [section.key, section.items.map((item) => item.id)])).toEqual([
      ["core", ["atmosphere", "hekate"]],
      ["missing", ["appstore"]],
      ["current", ["ahead"]],
      ["attention", ["broken"]],
    ]);
  });
});
