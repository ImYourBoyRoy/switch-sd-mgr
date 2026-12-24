// ./src/lib/shortcuts.ts
/**
 * The one shortcut registry (adapted from NXVault). The key handler (`useShortcuts`), the help window and the hints in the command palette are all
 * generated from `SHORTCUTS`, so a shortcut is written exactly once.
 *
 * A shortcut is a sequence of chords. A chord is a key name with an optional `mod+` prefix, where `mod` is Command on a Mac and Control elsewhere.
 * `g` then `h` is `["g", "h"]`. Letters are matched by the character the key makes, so other keyboard layouts work.
 */
import type { StringKey } from "../i18n";
import type { ActiveTab } from "../app-types";
import { TAB_LABELS } from "../utils/pageTitle";

export type ShortcutGroup = "general" | "lists" | "goto";

export interface ShortcutDef {
  id: string;
  group: ShortcutGroup;
  /** The words shown in the help window: a string key, so the wording stays in en.json. */
  label: StringKey;
  keys: readonly string[];
  /** The palette command this runs. Null for an entry that only describes built-in behaviour. */
  command: string | null;
  /** Fires even while a text field has focus (modifier chords only). */
  inInput?: boolean;
}

/** The second key of "g then ...", one per screen, in the sidebar's order. A test keeps this complete and free of repeats. */
export const GO_KEYS: Record<ActiveTab, string> = {
  mysd: "m",
  homebrew: "h",
  boot: "b",
  system: "f",
  games: "g",
  makeroom: "r",
  cardhealth: "c",
  backups: "k",
  clone: "l",
  queue: "q",
  settings: "s",
  help: "?",
};

const GENERAL: ShortcutDef[] = [
  {
    id: "palette",
    group: "general",
    label: "keys.palette",
    keys: ["mod+k"],
    command: "palette.open",
    inInput: true,
  },
  {
    id: "help",
    group: "general",
    label: "keys.help",
    keys: ["?"],
    command: "help.open",
  },
  {
    id: "search",
    group: "general",
    label: "keys.search",
    keys: ["/"],
    command: "search.focus",
  },
  {
    id: "refresh",
    group: "general",
    label: "keys.refresh",
    keys: ["F5"],
    command: "page.refresh",
    inInput: true,
  },
  {
    // The same action on the key that a browser or a file manager would also use.
    id: "refresh-alt",
    group: "general",
    label: "keys.refresh",
    keys: ["mod+r"],
    command: "page.refresh",
  },
  {
    id: "escape",
    group: "general",
    label: "keys.escape",
    keys: ["Escape"],
    command: null,
  },
];

/**
 * How a list of games, apps or folders is used from the keyboard. These only DESCRIBE what a focused row does (`useListSelection` handles the keys), so they have no command and
 * the key handler never runs them; they are here so the help window and the hints next to the controls come from the same place.
 */
const LISTS: ShortcutDef[] = [
  { id: "list-open", group: "lists", label: "keys.list.open", keys: ["Enter"], command: null },
  { id: "list-toggle", group: "lists", label: "keys.list.toggle", keys: [" "], command: null },
  { id: "list-all", group: "lists", label: "keys.list.all", keys: ["mod+a"], command: null },
  { id: "list-remove", group: "lists", label: "keys.list.remove", keys: ["Delete"], command: null },
  { id: "list-menu", group: "lists", label: "keys.list.menu", keys: ["shift+F10"], command: null },
  { id: "list-one", group: "lists", label: "keys.list.one", keys: ["mod+Click"], command: null },
  { id: "list-run", group: "lists", label: "keys.list.run", keys: ["shift+Click"], command: null },
];

export const SHORTCUTS: readonly ShortcutDef[] = [
  ...GENERAL,
  ...LISTS,
  ...(Object.keys(GO_KEYS) as ActiveTab[]).map((tab): ShortcutDef => ({
    id: `go-${tab}`,
    group: "goto",
    label: TAB_LABELS[tab],
    keys: ["g", GO_KEYS[tab]],
    command: `go.${tab}`,
  })),
];

export function isMacPlatform(): boolean {
  if (typeof navigator === "undefined") return false;
  return /mac|iphone|ipad/i.test(navigator.platform || navigator.userAgent);
}

const MODIFIER_KEYS = new Set([
  "Shift",
  "Control",
  "Alt",
  "Meta",
  "AltGraph",
  "CapsLock",
]);

/**
 * Turns a key event into a chord, or null when it cannot be part of a shortcut: a bare modifier key, an Alt or AltGr combination (those type characters
 * on many layouts), the other platform's modifier, or Shift with a letter.
 */
export function chordOf(
  event: Pick<
    KeyboardEvent,
    "key" | "ctrlKey" | "metaKey" | "altKey" | "shiftKey"
  >,
  mac: boolean,
): string | null {
  if (MODIFIER_KEYS.has(event.key) || event.altKey) return null;
  const name = event.key.length === 1 ? event.key.toLowerCase() : event.key;
  const mod = mac ? event.metaKey : event.ctrlKey;
  const foreign = mac ? event.ctrlKey : event.metaKey;
  if (foreign) return null;
  if (mod) return `mod+${name}`;
  if (event.shiftKey && /^[a-z]$/.test(name)) return null;
  return name;
}

export type Resolution =
  | { kind: "run"; shortcut: ShortcutDef }
  | { kind: "pending"; prefix: string[]; next: ShortcutDef[] }
  | { kind: "none" };

const startsWith = (keys: readonly string[], prefix: readonly string[]) =>
  prefix.every((chord, index) => keys[index] === chord);

/** Feed one chord, given the chords already typed in the current sequence. */
export function resolveShortcut(
  history: readonly string[],
  chord: string,
  shortcuts: readonly ShortcutDef[] = SHORTCUTS,
): Resolution {
  const attempt = (sequence: string[]): Resolution => {
    const exact = shortcuts.find(
      (entry) =>
        entry.command &&
        entry.keys.length === sequence.length &&
        startsWith(entry.keys, sequence),
    );
    if (exact) return { kind: "run", shortcut: exact };
    const longer = shortcuts.filter(
      (entry) =>
        entry.command &&
        entry.keys.length > sequence.length &&
        startsWith(entry.keys, sequence),
    );
    return longer.length
      ? { kind: "pending", prefix: sequence, next: longer }
      : { kind: "none" };
  };
  const continued = history.length
    ? attempt([...history, chord])
    : ({ kind: "none" } as const);
  return continued.kind === "none" ? attempt([chord]) : continued;
}

/** The shortcuts that continue a sequence, for the "g then ..." hint. */
export function shortcutsAfter(prefix: readonly string[]): ShortcutDef[] {
  return SHORTCUTS.filter(
    (entry) =>
      entry.command &&
      entry.keys.length > prefix.length &&
      startsWith(entry.keys, prefix),
  );
}

export function shortcutForCommand(commandId: string): ShortcutDef | undefined {
  return SHORTCUTS.find((entry) => entry.command === commandId);
}

/** The key cap labels of one chord: `mod+k` is `Ctrl`, `K` (or the command symbol, `K` on a Mac). */
export function chordKeys(chord: string, mac: boolean): string[] {
  return chord.split("+").map((part) => {
    if (part === "mod") return mac ? "⌘" : "Ctrl";
    if (part === "Escape") return "Esc";
    if (part === " ") return "Space";
    if (part === "shift") return "Shift";
    return part.length === 1 ? part.toUpperCase() : part;
  });
}

/** The key caps of a whole sequence, one entry per chord (`g h` is `[["G"], ["H"]]`). */
export function describeKeys(
  keys: readonly string[],
  mac: boolean,
): string[][] {
  return keys.map((chord) => chordKeys(chord, mac));
}

/** One line of plain text for a screen reader or a tooltip: `Ctrl+K`, `G then H`. */
export function describeKeysText(
  keys: readonly string[],
  mac: boolean,
  then: string,
): string {
  return describeKeys(keys, mac)
    .map((chord) => chord.join(mac ? "" : "+"))
    .join(` ${then} `);
}
