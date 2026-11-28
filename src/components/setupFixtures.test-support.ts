// ./src/components/setupFixtures.test-support.ts
/** Test helpers for the setup screens: a believable `SetupStatus` and a fake controller. Fake folders and fake counts only, never a key. */
import { vi } from "vitest";
import type { SetupCard, SetupController, SetupStatus } from "../api/setupApi";

const folder = (path: string, exists = true, writable = true) => ({ path, exists, writable });

export const testCard: SetupCard = {
  label: "SWITCHTEST",
  device: "/dev/sdx1",
  mount: "/media/me/SWITCHTEST",
  sizeBytes: 64_000_000_000,
  freeBytes: 40_000_000_000,
  role: "test_card",
  isMain: false,
  writable: true,
  recommendedFor: "writing",
  selected: false,
  hasKeys: false,
};

export const mainCard: SetupCard = {
  ...testCard,
  label: "SWITCH SD",
  device: "/dev/sdy1",
  mount: "/media/me/SWITCH SD",
  role: "main_card",
  isMain: true,
  writable: false,
  recommendedFor: "reading",
};

/** A first start: nothing is set up. */
export function freshStatus(overrides: Partial<SetupStatus> = {}): SetupStatus {
  return {
    mode: "per_user",
    settingsPath: "/home/kid/.local/share/switch-sd-mgr/switch-sd-updater_settings.json",
    cards: [],
    keys: { found: false, locations: [], privateFolder: folder("/home/kid/.local/share/switch-sd-mgr/keys", false, false) },
    folders: {
      workspace: folder("/home/kid/.local/share/switch-sd-mgr"),
      data: folder("/home/kid/.local/share/switch-sd-mgr/configs"),
      card: folder("/home/kid/.local/share/switch-sd-mgr/SD", false, false),
      custom: folder("/home/kid/.local/share/switch-sd-mgr/Custom_stuff", false, false),
      backups: folder("/home/kid/switch-sd-backups", false, false),
    },
    sources: { file: "/home/kid/.local/share/switch-sd-mgr/configs/sources.json", exists: false, count: 0, starterCount: 48 },
    satisfied: { card: false, keys: false, folders: true, sources: false },
    notes: [],
    ...overrides,
  };
}

export function keysFound(source: "sd_card" | "workspace" = "sd_card"): SetupStatus["keys"] {
  return {
    found: true,
    locations: [{ source, path: "/media/me/SWITCHTEST/switch/prod.keys", readable: true, masterKeys: 20, completeForGames: true, titleKeys: 12, inUse: true }],
    privateFolder: folder("/home/kid/.local/share/switch-sd-mgr/keys", false, false),
  };
}

/** A controller that answers with `status` (a function, so a test can change it) and records what it was asked to change. */
export function fakeController(status: () => SetupStatus = () => freshStatus()): SetupController & { load: ReturnType<typeof vi.fn>; setFolder: ReturnType<typeof vi.fn>; makeKeysFolder: ReturnType<typeof vi.fn> } {
  return {
    load: vi.fn(async () => status()),
    setFolder: vi.fn(async () => undefined),
    makeKeysFolder: vi.fn(async () => ({ path: "/home/kid/.local/share/switch-sd-mgr/keys", created: true })),
  };
}
