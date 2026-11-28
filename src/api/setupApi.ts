// ./src/api/setupApi.ts
/**
 * The first-run setup's door to the engine: the read-only `cmd_setup_status` report (cards, keys as counts only, folders, sources and
 * which steps are already satisfied), the empty private keys folder, and the choices that go through the settings commands that
 * already exist (`cmd_set_paths`). The engine's JSON is snake_case; the screens get camelCase. No key value exists in any of these
 * types: the engine never returns one. See docs/API_SURFACE.md ("First-run setup").
 */
import { invoke } from "@tauri-apps/api/core";
import { mapSetupError } from "./errors";
import { UiErrorException } from "./gamesApi";

export type SetupMode = "portable" | "per_user";
export type KeySourceKind = "environment" | "workspace" | "sd_card" | "home_folder";

export interface SetupFolder {
  path: string;
  exists: boolean;
  writable: boolean;
}

export interface SetupCard {
  label: string | null;
  device: string;
  /** Where the card is mounted: the value used as the card folder. */
  mount: string;
  sizeBytes: number;
  freeBytes: number | null;
  role: string;
  isMain: boolean;
  /** False for the main card: nothing is ever written to it. */
  writable: boolean;
  recommendedFor: "reading" | "writing" | null;
  selected: boolean;
  hasKeys: boolean;
}

export interface SetupKeyLocation {
  source: KeySourceKind;
  path: string;
  readable: boolean;
  masterKeys: number;
  completeForGames: boolean;
  titleKeys: number | null;
  inUse: boolean;
}

export interface SetupStatus {
  mode: SetupMode;
  settingsPath: string;
  cards: SetupCard[];
  keys: { found: boolean; locations: SetupKeyLocation[]; privateFolder: SetupFolder };
  folders: { workspace: SetupFolder; data: SetupFolder; card: SetupFolder; custom: SetupFolder; backups: SetupFolder };
  sources: { file: string; exists: boolean; count: number; starterCount: number };
  satisfied: { card: boolean; keys: boolean; folders: boolean; sources: boolean };
  notes: string[];
}

type Raw = Record<string, unknown>;
const obj = (value: unknown): Raw => (typeof value === "object" && value !== null ? (value as Raw) : {});
const str = (value: unknown, fallback = ""): string => (typeof value === "string" ? value : fallback);
const num = (value: unknown, fallback = 0): number => (typeof value === "number" ? value : fallback);
const bool = (value: unknown): boolean => value === true;
const list = (value: unknown): Raw[] => (Array.isArray(value) ? value.map(obj) : []);

function folder(value: unknown): SetupFolder {
  const raw = obj(value);
  return { path: str(raw.path), exists: bool(raw.exists), writable: bool(raw.writable) };
}

/** The engine's `setup_status` JSON as the screens use it. */
export function mapSetupStatus(raw: unknown): SetupStatus {
  const r = obj(raw);
  const keys = obj(r.keys);
  const folders = obj(r.folders);
  const sources = obj(r.sources);
  const satisfied = obj(r.satisfied);
  return {
    mode: r.mode === "portable" ? "portable" : "per_user",
    settingsPath: str(r.settings_path),
    cards: list(r.cards).map((c) => ({
      label: typeof c.label === "string" ? c.label : null,
      device: str(c.device),
      mount: str(c.mount),
      sizeBytes: num(c.size_bytes),
      freeBytes: typeof c.free_bytes === "number" ? c.free_bytes : null,
      role: str(c.role, "other"),
      isMain: bool(c.is_main),
      writable: bool(c.writable),
      recommendedFor: c.recommended_for === "reading" || c.recommended_for === "writing" ? c.recommended_for : null,
      selected: bool(c.selected),
      hasKeys: bool(c.has_keys),
    })),
    keys: {
      found: bool(keys.found),
      locations: list(keys.locations).map((k) => ({
        source: str(k.source, "workspace") as KeySourceKind,
        path: str(k.path),
        readable: bool(k.readable),
        masterKeys: num(k.master_keys),
        completeForGames: bool(k.complete_for_games),
        titleKeys: typeof k.title_keys === "number" ? k.title_keys : null,
        inUse: bool(k.in_use),
      })),
      privateFolder: folder(keys.private_folder),
    },
    folders: {
      workspace: folder(folders.workspace),
      data: folder(folders.data),
      card: folder(folders.card),
      custom: folder(folders.custom),
      backups: folder(folders.backups),
    },
    sources: { file: str(sources.file), exists: bool(sources.exists), count: num(sources.count), starterCount: num(sources.starter_count) },
    satisfied: { card: bool(satisfied.card), keys: bool(satisfied.keys), folders: bool(satisfied.folders), sources: bool(satisfied.sources) },
    notes: Array.isArray(r.notes) ? r.notes.filter((n): n is string => typeof n === "string") : [],
  };
}

/** The folders setup lets the person change (each is saved with `cmd_set_paths`). */
export type SetupFolderKey = "card" | "data" | "custom";

/** What the setup screens need from the engine. The real one calls Tauri; tests pass a fake. */
export interface SetupController {
  /** Looks at what is already set up (read-only). */
  load(): Promise<SetupStatus>;
  /** Uses this mounted card (or any folder) as the card folder. */
  setFolder(key: SetupFolderKey, path: string): Promise<void>;
  /** Makes the empty, owner-only private keys folder; returns where it is. */
  makeKeysFolder(): Promise<{ path: string; created: boolean }>;
}

const toException = (error: unknown) => (error instanceof UiErrorException ? error : new UiErrorException(mapSetupError(error)));

export function createSetupController(): SetupController {
  return {
    async load() {
      try {
        return mapSetupStatus(await invoke("cmd_setup_status"));
      } catch (error) {
        throw toException(error);
      }
    },
    async setFolder(key, path) {
      try {
        await invoke("cmd_set_paths", {
          dataRoot: key === "data" ? path : null,
          customRoot: key === "custom" ? path : null,
          sdRoot: key === "card" ? path : null,
          rcmRoot: null,
        });
      } catch (error) {
        throw toException(error);
      }
    },
    async makeKeysFolder() {
      try {
        const made = obj(await invoke("cmd_setup_keys_folder"));
        return { path: str(made.path), created: bool(made.created) };
      } catch (error) {
        throw toException(error);
      }
    },
  };
}
