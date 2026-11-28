// ./src/api/careTypes.ts
/**
 * The JSON of the card-care commands (docs/API_SURFACE.md "Card care"), as the engine sends it. The My SD screen reads these shapes directly:
 * the engine already decides the states and the plain codes, so there is nothing to translate except words (the screen's `t()` strings keyed
 * by the codes). Versions are strings; `null` means "could not be found out".
 */

export type CareKind = "switch_card" | "blank" | "needs_format" | "data_card" | "rcm_loader" | "not_mounted";

export interface CareAtmosphereFacts {
  folder: boolean;
  package3: boolean;
  version: string | null;
  supports_up_to: string | null;
  read_from: string;
}

export interface CareHekateFacts {
  folder: boolean;
  present: boolean;
  version: string | null;
  read_from: string;
}

export interface CareCardFacts {
  atmosphere: CareAtmosphereFacts;
  hekate: CareHekateFacts;
  hbmenu: boolean;
  emummc: { kind: string; enabled: boolean | null } | null;
  firmware_folder: { present: boolean; nca_files: number; bytes: number };
}

export interface CareCard {
  /** `card:LABEL`, or null when the card has no label. */
  id: string | null;
  label: string | null;
  device: string;
  mount: string | null;
  size_bytes: number;
  total_bytes: number | null;
  free_bytes: number | null;
  role: string;
  kind: CareKind;
  evidence: string[];
  is_main: boolean;
  writable: boolean;
  writable_reason: string | null;
  readable: boolean;
  facts: CareCardFacts | null;
  looked_at: string;
}

export interface WriteLock {
  main_card_write_allowed: boolean;
  main_card_label: string;
  note: string;
}

export interface CareCardsView {
  looked_at: string;
  write_lock: WriteLock;
  cards: CareCard[];
}

export type OnlineStateName = "checked" | "partial" | "limited" | "offline" | "cached" | "not_checked";

export interface OnlineState {
  state: OnlineStateName;
  checked_at: string | null;
  age_seconds: number | null;
  requests: number;
  failed: number;
  notes: string[];
  message: string;
  /** When a host asked to be left alone: the time before which it is not asked again (RFC 3339). */
  limited_until: string | null;
  limited_host: string | null;
}

export type StartUpStatus = "current" | "behind" | "ahead" | "unknown_version" | "latest_unknown" | "not_on_card";

export interface StartUpItem {
  status: StartUpStatus;
  installed: string | null;
  latest: string | null;
  supports_up_to: string | null;
  latest_supports_up_to: string | null;
}

export interface FirmwareVerdict {
  code: "unknown_latest" | "unknown_support" | "up_to_date" | "update_ready" | "no_installed_version" | "ahead_of_support" | "stay_on" | string;
  message: string;
  stay_on: string | null;
  official_latest: string | null;
  have: string | null;
  wanted: string | null;
  supported_max: string | null;
  supported_now: string | null;
  limited_by: "atmosphere" | "hekate" | null;
  recommended: string | null;
  start_up_update_first: boolean;
  folder_missing: boolean;
}

export type AppState = "current" | "behind" | "not_installed" | "different" | "version_unknown" | "latest_unknown" | "ahead" | "by_hand";

export interface AppIconRef {
  kind: "nro" | "catalog" | "monogram";
  path: string | null;
  name: string | null;
  letter: string;
}

export interface CareApp {
  id: string;
  name: string;
  summary: string | null;
  category: string | null;
  author: string | null;
  license: string | null;
  project_url: string | null;
  kind: "app" | "overlay" | "module";
  status: AppState;
  installed: { version: string | null; read_from: string; path: string | null } | null;
  latest: { version: string; from: "appstore" | "github"; updated: string | null } | null;
  origins: Array<{ kind: "builtin" | "appstore" | "github" | "file"; name: string | null }>;
  tracked_by: "record" | "libget" | null;
  recommended: boolean;
  icon: AppIconRef;
  reason: { code: string; message: string };
}

export interface CareApps {
  state: "ok" | "not_read";
  catalogue: { available: boolean; from: "appstore" | "mirror" | null; packages: number };
  counts: { current: number; behind: number; not_installed: number; unknown: number; ahead: number; by_hand: number };
  truncated: boolean;
  items: CareApp[];
}

export interface CareIssue {
  code: string;
  category: "missing" | "out_of_date" | "attention" | "unknown" | "info";
  severity: "info" | "advice" | "warning" | "problem";
  item: string;
  what_happened: string;
  still_safe: string;
  what_to_do: string;
}

export interface CareSummary {
  out_of_date: number;
  missing: number;
  unknown: number;
  attention: number;
  problems: number;
  apps_behind: number;
  apps_not_installed: number;
  plan_hint: "make_current" | "set_up" | "needs_format" | "nothing" | "look_only";
}

export interface CardStatus {
  card: CareCard;
  start_up: { atmosphere: StartUpItem; hekate: StartUpItem };
  firmware: {
    installed: string | null;
    installed_note: string | null;
    folder_version: string | null;
    verdict: FirmwareVerdict;
  };
  contents: { themes: Array<{ title_id: string }>; themes_switched_off: number; theme_guard: boolean } | null;
  apps: CareApps;
  issues: CareIssue[];
  summary: CareSummary;
}

export interface CareStatusView {
  looked_at: string;
  write_lock: WriteLock;
  online: OnlineState;
  cards: CardStatus[];
}

export interface CareStatusRequest {
  /** `card:LABEL` of one attached card. */
  card: string;
  /** Look again: ask the online sources. */
  refresh: boolean;
  /** Also read the console software inside the card's emuMMC (slower; needs the console keys). */
  deep?: boolean;
}

export interface IconRequest {
  kind: "nro" | "catalog";
  card?: string;
  path?: string;
  name?: string;
  network?: boolean;
}

export interface IconView {
  kind: string;
  key: string | null;
  found: boolean;
  data_url: string | null;
  source: "cache" | "card" | "catalog";
  reason: string | null;
}
