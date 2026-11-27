// ./src/api/types.ts
/**
 * UI-facing domain model for game management. These shapes are what the screens render; the real
 * adapter (realApi.ts) normalizes whatever the Rust layer returns into them, and the mock adapter
 * (mockApi.ts) produces them directly. Keep them free of jargon: the UI never shows ids unless asked.
 */

export type StorageKind = "console" | "card";
export type CardRole = "memory_card" | "test_card" | "rcm_loader" | "other";
export type Health = "ok" | "attention" | "problem" | "unknown";
export type PartKind = "base" | "update" | "extra";

export interface CardInfo {
  id: string;
  label: string;
  role: CardRole;
  sizeBytes: number;
  freeBytes: number;
  health: Health;
  /** False for the main card and anything the app must never write. */
  writable: boolean;
  /** Plain-language reason when not writable. */
  reason?: string;
  firmware?: string;
}

export interface GamePart {
  titleId: string;
  kind: PartKind;
  version: number;
  displayVersion?: string;
  storage: StorageKind;
  sizeBytes: number;
  /** Name for extra content when known. */
  name?: string;
}

export type ProblemCode =
  | "content_missing"
  | "needs_newer_system"
  | "ticket_missing"
  | "leftover_records"
  | "extra_without_game";

export interface Problem {
  code: ProblemCode;
  /** Optional detail for the Details disclosure. */
  detail?: string;
}

export interface UpdateOffer {
  toVersion: string;
  sizeBytes: number;
  sourceLabel: string;
}

export interface Game {
  id: string;
  name: string;
  publisher: string;
  displayVersion: string;
  /** data: or file URL for the artwork; the UI draws a placeholder when absent. */
  iconUrl?: string;
  sizeBytes: number;
  storage: StorageKind | "both";
  parts: GamePart[];
  update?: UpdateOffer;
  extraMissing: number;
  problems: Problem[];
  lastPlayed?: number;
}

export interface GameDetail extends Game {
  languages: string[];
  ticketCount: number;
}

export interface LibrarySource {
  id: string;
  label: string;
  path: string;
  priority: number;
  enabled: boolean;
  /** Number of game files last seen. */
  files: number;
  reachable: boolean;
}

export type FoundState = "new" | "update" | "extra" | "have" | "problem";

export interface FoundGame {
  id: string;
  name: string;
  publisher: string;
  iconUrl?: string;
  sizeBytes: number;
  state: FoundState;
  /** What adding it brings, in plain words ("The game", "Update 1.2", "3 extra packs"). */
  brings: string[];
  sourceLabel: string;
  problem?: ProblemCode;
}

export type RefusalCode =
  | "damaged"
  | "compressed"
  | "personal_ticket"
  | "unknown_ticket"
  | "missing_keys"
  | "missing_content"
  | "not_a_game"
  | "already_installed"
  | "not_newer"
  | "no_space"
  | "no_ticket_slot"
  | "empty"
  | "card_protected";

export interface PlanRefusal {
  code: RefusalCode;
  gameName?: string;
  detail?: string;
}

export type WarningCode = "no_base_game" | "needs_newer_system" | "space_unchecked";

export interface PlanWarning {
  code: WarningCode;
  gameName?: string;
  detail?: string;
}

export type PlanKind = "add" | "update" | "remove" | "move" | "fix" | "firmware";

export interface PlanItem {
  gameName: string;
  iconUrl?: string;
  /** Plain words: "The game", "Update 1.2", "Extra pack", "Everything". */
  what: string;
  sizeBytes: number;
}

export interface Plan {
  id: string;
  kind: PlanKind;
  items: PlanItem[];
  bytesAdded: number;
  bytesFreed: number;
  freeAfterBytes: number;
  refusals: PlanRefusal[];
  warnings: PlanWarning[];
  /** True when the plan changes the card (almost always); false for a pure information result. */
  changesCard: boolean;
  /** Needs the one-time permission step on this computer. */
  needsHelper: boolean;
  /** Technical lines for the Details disclosure. */
  details: string[];
}

export interface HelperStatus {
  platformSupported: boolean;
  installed: boolean;
  /** Shown only inside Details. */
  setupCommand?: string;
}

export interface JobProgress {
  stage: string;
  /** Plain-language sentence. */
  message: string;
  done?: number;
  total?: number;
}

export interface RunResult {
  undoId?: string;
  summary: string;
}

export interface UndoEntry {
  id: string;
  createdAt: number;
  description: string;
  sizeBytes: number;
  canUndo: boolean;
}

export interface SpaceSlice {
  gameId: string;
  name: string;
  sizeBytes: number;
  storage: StorageKind | "both";
  lastPlayed?: number;
}

export interface Leftover {
  id: string;
  kind: "unused_content" | "empty_folders" | "duplicate_content" | "broken_record";
  sizeBytes: number;
  count: number;
}

export type AdviceKind = "big_unplayed" | "duplicate" | "balance" | "leftovers";

export interface Advice {
  id: string;
  kind: AdviceKind;
  gameIds: string[];
  savesBytes: number;
}

export interface SpaceReport {
  totalBytes: number;
  freeBytes: number;
  slices: SpaceSlice[];
  leftovers: Leftover[];
  advice: Advice[];
}

export type Severity = "ok" | "info" | "warning" | "problem";

export type FindingCode =
  | "files_ok"
  | "archive_bits"
  | "folders_leftover"
  | "content_unused"
  | "records_broken"
  | "space_low"
  | "protected_card"
  | "system_software_old";

export interface HealthFinding {
  id: string;
  code: FindingCode;
  severity: Severity;
  count?: number;
  /** Present when a safe one-click fix exists. */
  fixId?: string;
}

export type ErrorKind =
  | "card_removed"
  | "no_space"
  | "damaged"
  | "needs_newer_system"
  | "personal_ticket"
  | "helper_missing"
  | "busy"
  | "cancelled"
  | "protected"
  | "unsupported"
  | "unknown";

export interface UiError {
  kind: ErrorKind;
  /** Raw text for the Details disclosure and the log. */
  detail?: string;
  /** Name of the thing involved (game, card). */
  subject?: string;
}

export type Unsubscribe = () => void;
