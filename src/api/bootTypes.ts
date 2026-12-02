// ./src/api/bootTypes.ts
/** The TypeScript shapes of the boot menu JSON (`boot_menu_status`, `boot_menu_plan`, `boot_menu_apply`, `boot_menu_undo`): the engine's own words and codes, read directly by the Boot menu screen. */
import type { CareUndoView } from "./careTypes";

/** One finding in the engine's three parts. `severity`: problem (will not work or cannot be done), warning (works, take care), note (good to know). */
export interface BootNote {
  code: string;
  severity: "problem" | "warning" | "note";
  what_happened: string;
  still_safe: string;
  what_to_do: string;
  entry?: string;
}

export type BootKind = "emummc_cfw" | "sysnand_cfw" | "stock" | "payload" | "other";

export interface BootFileCheck {
  role: string;
  path: string;
  exists: boolean;
}

export interface BootEntry {
  /** What the other commands take as `entry`: `file#n#name`. */
  id: string;
  file: string;
  list: "main" | "ini_folder";
  /** The number Hekate gives it in its list (what `autoboot` counts), from 1. */
  position: number;
  name: string;
  caption: string | null;
  kind: BootKind;
  kind_words: string;
  explain: string;
  is_default: boolean;
  /** A picture on the card (a path below bootloader/res), when the entry names one the card has. */
  icon: string | null;
  files: BootFileCheck[];
  problems: BootNote[];
  can_move_up: boolean;
  can_move_down: boolean;
  can_be_default: boolean;
  can_remove: boolean;
}

export interface BootTemplate {
  id: "emummc" | "sysnand" | "stock";
  name: string;
  kind: BootKind;
  words: string;
  warning: string | null;
  can_be_default: boolean;
  keys: string[];
  available: boolean;
  why_not: BootNote | null;
}

export interface BootFileInfo {
  path: string;
  bytes: number;
  sha256: string;
  line_endings: "crlf" | "lf" | "mixed" | "none";
  readable: boolean;
  entries: number;
}

export type BootState = "ready" | "no_hekate" | "no_menu_file" | "no_entries" | "unreadable";

export interface BootStatus {
  state: BootState;
  summary: string;
  explain: BootNote | null;
  facts: { emummc: string | null; emummc_usable: boolean; emummc_enabled: boolean | null; emummc_problem: string | null; package3: boolean; atmosphere: string | null };
  files: BootFileInfo[];
  entries: BootEntry[];
  default: { entry: string; name: string; position: number; list: "main" | "ini_folder" } | null;
  autoboot: number;
  autoboot_list: boolean;
  wait_seconds: number;
  wait_is_set: boolean;
  icons: string[];
  templates: BootTemplate[];
  problems: BootNote[];
}

/** `boot_menu_status` as the engine returns it: the card, whether this app may change it, and the menu. */
export type BootMenuStatus = BootStatus & { card: string; is_main: boolean; writable: boolean; writable_reason: string | null };

/** One change (one per plan). `action` and its arguments are flat, the same JSON on every face. */
export type BootChange =
  | { action: "add"; template: BootTemplate["id"]; name?: string; caption?: string; icon?: string; make_default?: boolean }
  | { action: "rename"; entry: string; name: string }
  | { action: "caption"; entry: string; caption?: string | null }
  | { action: "move_up"; entry: string }
  | { action: "move_down"; entry: string }
  | { action: "set_default"; entry: string }
  | { action: "clear_default" }
  | { action: "wait"; seconds: number }
  | { action: "icon"; entry: string; icon?: string | null }
  | { action: "remove"; entry: string };

export interface BootLineDiff {
  kept: number;
  removed: number;
  added: number;
}

export interface BootFileEdit {
  path: string;
  old: { sha256: string; size: number } | null;
  new: { sha256: string; size: number };
  lines: BootLineDiff;
}

export interface BootChangeLine {
  kind: "add" | "rename" | "caption" | "move" | "default" | "wait" | "icon" | "remove";
  text: string;
}

export interface BootEntryAfter {
  position: number;
  name: string;
  kind_words: string;
  is_default: boolean;
}

export interface BootPlan {
  card: string;
  /** What `bootMenuApply` needs (empty when the change cannot be made or changes nothing). */
  plan_hash: string;
  executable: boolean;
  undo: string;
  sentence: string;
  changes: BootChangeLine[];
  files: BootFileEdit[];
  entries_after: BootEntryAfter[];
  warnings: BootNote[];
  refusals: BootNote[];
  nothing_to_do: boolean;
  kept: string;
}

export interface BootVerify {
  ok: boolean;
  files: Array<{ path: string; expected_sha256: string; found_sha256: string | null; same: boolean }>;
  lines_kept: number;
  lines_changed: number;
  unknown_content_preserved: boolean;
}

export interface BootApplyView {
  plan_hash: string;
  card: string;
  undo_id: string;
  run: string;
  resumed: boolean;
  files_written: number;
  bytes_written: number;
  verified: BootVerify;
  status: BootStatus;
  summary: string;
}

export interface BootUndoView extends CareUndoView {
  status: BootStatus;
}
