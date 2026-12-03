// ./src/api/errors.ts
/**
 * Turns what the Rust layer rejects with (`{ code, message, hint }`, see docs/API_SURFACE.md "Errors") into
 * the friendly error kinds of docs/UX.md section 5. Every code lands on a kind that has all three parts
 * (what happened / what is still safe / what to do) in src/locales/en.json; the raw text is kept for the
 * Details disclosure only.
 */
import type { ErrorKind, UiError } from "./types";

/** The error codes of docs/API_SURFACE.md, in one list so a test can prove every one is mapped. */
export const RUST_ERROR_CODES = [
  "invalid_argument",
  "not_found",
  "refused",
  "busy",
  "cancelled",
  "io",
  "unsupported",
  "helper_missing",
  "confirmation_required",
  "path_not_allowed",
  "internal",
] as const;

export type RustErrorCode = (typeof RUST_ERROR_CODES)[number];

interface RustApiError {
  code?: string;
  message?: string;
  hint?: string | null;
  /** What was not changed, when the engine says it in its own words (the care commands do). */
  still_safe?: string | null;
}

const has = (text: string, ...needles: string[]) => needles.some((n) => text.includes(n));

/** A refusal is a safety rule or a plan refusal: which one decides the sentence. The engine's hint comes first. */
function refusedKind(lower: string, hint?: string): ErrorKind {
  if (emummcUnusable(lower)) return "emummc_unusable";
  if (noEmummc(lower)) return "no_emummc";
  // The games live in the console's own storage: the app shows them and never changes them (the engine's capability rule).
  if (has(lower, "console's own storage")) return "games_not_changeable";
  // The raw undo file of a finished move or removal is refused: going back is a move (a removal is final).
  if (hint === "move_plan" || has(lower, "move the game back")) return "move_back";
  if (has(lower, "removal") && has(lower, "finished", "already")) return "removal_final";
  if (has(lower, "the export of", "export folder", "exports go")) return "export_failed";
  if (has(lower, "main card", "protected")) return "protected";
  if (has(lower, "not enough", "no space", "out of space", "free space")) return "no_space";
  if (has(lower, "no longer", "changed", "does not match", "not match", "already applied", "stale")) return "card_changed";
  if (has(lower, "personalized")) return "personal_ticket";
  if (has(lower, "damaged", "truncated")) return "damaged";
  if (has(lower, "firmware") && has(lower, "needs", "requires")) return "needs_newer_system";
  return "refused";
}

/** Plain words about the failure of reading or writing, e.g. a card pulled out. */
function ioKind(lower: string): ErrorKind {
  if (has(lower, "no such device", "input/output error", "device not configured", "no medium", "not connected", "no such file or directory: /dev", "i/o error")) return "card_removed";
  return "io";
}

/** The card has an emuMMC (on its own partition or as files) but it cannot be used: a file is missing, a part is the wrong size, a marker disagrees. The engine's words say which. */
function emummcUnusable(lower: string): boolean {
  return has(lower, "emummc that cannot be used", "emummc cannot be used");
}

/** The card has no emuMMC at all (neither on its own partition nor as files): a fact about the card, not a card that went away. */
function noEmummc(lower: string): boolean {
  return has(lower, "no emummc partition", "has no emummc", "this card has none");
}

function notFoundKind(lower: string): ErrorKind {
  if (has(lower, "prod.keys", "keys file", "console keys", "keys were not found", "key file")) return "keys_missing";
  if (emummcUnusable(lower)) return "emummc_unusable";
  if (noEmummc(lower)) return "no_emummc";
  if (has(lower, "no such device", "card")) return "card_removed";
  return "not_found";
}

export function mapRustError(raw: unknown): UiError {
  const error = (typeof raw === "object" && raw !== null ? raw : { message: String(raw) }) as RustApiError;
  const message = error.message ?? String(raw);
  const lower = message.toLowerCase();
  const detail = message;
  const hint = error.hint ?? undefined;
  let kind: ErrorKind;
  switch (error.code) {
    case "busy":
      kind = "busy";
      break;
    case "cancelled":
      kind = "cancelled";
      break;
    case "helper_missing":
      kind = "helper_missing";
      break;
    case "unsupported":
      kind = "unsupported";
      break;
    case "confirmation_required":
      kind = "card_changed";
      break;
    case "path_not_allowed":
      kind = "path_not_allowed";
      break;
    case "invalid_argument":
      kind = "invalid";
      break;
    case "not_found":
      kind = notFoundKind(lower);
      break;
    case "io":
      kind = ioKind(lower);
      break;
    case "refused":
      kind = refusedKind(lower, hint);
      break;
    case "internal":
      kind = "unknown";
      break;
    default:
      // No code (a string rejection, a plain Error): decide from the words alone.
      kind = has(lower, "main card") ? "protected" : has(lower, "no such device", "input/output error") ? "card_removed" : has(lower, "not enough", "no space") ? "no_space" : has(lower, "damaged", "truncated") ? "damaged" : has(lower, "personalized") ? "personal_ticket" : has(lower, "firmware") && has(lower, "needs") ? "needs_newer_system" : "unknown";
  }
  // A combined update that put the card's files on and then stopped before the firmware went into the emuMMC says so in its first words
  // (`FILES_UPDATED_PREFIX` in the engine): the card changed, so the screen plans the firmware again instead of repeating the same plan.
  if (lower.startsWith("the card's files were updated")) kind = "partly_updated";
  // An installed card helper whose protocol is too old (the engine's `HELPER_OUTDATED_PREFIX`) is the same code as a missing one, but the screen says "out of date" and shows the one command to refresh it.
  if (error.code === "helper_missing" && lower.startsWith("the card helper needs a one-time refresh")) kind = "helper_outdated";
  return error.still_safe ? { kind, detail, hint, stillSafe: error.still_safe } : { kind, detail, hint };
}

/**
 * Errors of the app's own update (look for a new version, install it) in the app's three-part voice. Offline is `io` in the engine
 * but is not about the card here; a failed checksum or a package manager install is `refused`; a newer release appearing between
 * the check and the install is `confirmation_required`.
 */
export function mapUpdateError(raw: unknown): UiError {
  const base = mapRustError(raw);
  const code = typeof raw === "object" && raw !== null ? (raw as RustApiError).code : undefined;
  const kind: ErrorKind = code === "io" ? "update_offline" : code === "confirmation_required" ? "update_stale" : code === "refused" ? "update_refused" : code === "busy" || code === "cancelled" ? base.kind : "update_failed";
  return { ...base, kind };
}

/**
 * Errors of the clone plan in the app's three-part voice. The engine refuses the main card as a destination and the same card as both
 * source and destination with `refused`; those two get their own sentences (the main card is never a place to copy to), every other
 * failure keeps the usual mapping.
 */
export function mapCloneError(raw: unknown): UiError {
  const base = mapRustError(raw);
  const code = typeof raw === "object" && raw !== null ? (raw as RustApiError).code : undefined;
  if (code === "refused") {
    const lower = base.detail?.toLowerCase() ?? "";
    if (has(lower, "never offered as a clone destination")) return { ...base, kind: "clone_main_card" };
    if (has(lower, "same card as the source")) return { ...base, kind: "clone_same_card" };
  }
  return base;
}

/**
 * Errors of choosing a sources list (the starter set, an imported file) in the app's three-part voice. A file that is not a sources
 * list (`invalid_argument`, `not_found`) gets its own sentences; busy and cancelled keep theirs; everything else (the starter list or
 * the data folder cannot be read or written) is `sources_failed`.
 */
export function mapSourcesError(raw: unknown): UiError {
  const base = mapRustError(raw);
  const code = typeof raw === "object" && raw !== null ? (raw as RustApiError).code : undefined;
  if (code === "busy" || code === "cancelled") return base;
  if (code === "invalid_argument" || code === "not_found") return { ...base, kind: "sources_invalid" };
  return { ...base, kind: "sources_failed" };
}

/** Errors of looking at or changing the first-run setup (cards, folders, the keys folder): one set of sentences, the engine's words under Details. */
export function mapSetupError(raw: unknown): UiError {
  const base = mapRustError(raw);
  if (base.kind === "busy" || base.kind === "cancelled" || base.kind === "path_not_allowed") return base;
  return { ...base, kind: "setup_failed" };
}

/**
 * Errors of looking at or freeing what the app keeps on this computer. A list that no longer matches the folder (`confirmation_required`) has its own
 * sentences (look again, nothing was removed); busy and cancelled keep theirs; everything else is `storage_failed`.
 */
export function mapStorageError(raw: unknown): UiError {
  const base = mapRustError(raw);
  const code = typeof raw === "object" && raw !== null ? (raw as RustApiError).code : undefined;
  if (code === "busy" || code === "cancelled") return base;
  return { ...base, kind: code === "confirmation_required" ? "storage_stale" : "storage_failed" };
}
