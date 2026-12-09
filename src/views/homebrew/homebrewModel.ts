// ./src/views/homebrew/homebrewModel.ts
/**
 * The pure side of the Homebrew screen: what is on the card by what the engine read from the card's own files (never a manifest), split into the
 * sections a person reads (updates ready, worth a look, on your card, added by you, can be added), what "Update everything" would change, and where
 * the answers come from. Decisions come from the engine's own states; nothing here compares a version or reads a file.
 */
import { t } from "../../i18n";
import type { CardStatus, CareApp, StartUpItem } from "../../api/careTypes";
import { matchesFilter, matchesQuery } from "../care/careModel";
import type { AppFilter } from "../care/careModel";

export type StartUpId = "atmosphere" | "hekate";

/** One line of the screen: a start-up file (Atmosphere, Hekate) or an app. */
export type HomebrewRow = { kind: "startup"; id: StartUpId; item: StartUpItem } | { kind: "app"; app: CareApp };

export const rowKey = (row: HomebrewRow) => (row.kind === "startup" ? row.id : row.app.id);

export interface HomebrewSections {
  /** A newer version is proven: Update. */
  updates: HomebrewRow[];
  /** A newer version is proven, but the card's record says to leave it alone: it is skipped by every plan until the person says otherwise. */
  leftAlone: HomebrewRow[];
  /** On the card, but the two versions cannot be put in order or one is unreadable: said, never claimed. */
  look: HomebrewRow[];
  /** On the card and the newest. */
  installed: HomebrewRow[];
  /** On the card, in no list this app knows. */
  byHand: CareApp[];
  /** Not on the card: Install. Start-up files first, then the recommended apps, then the rest of the catalogue. */
  add: HomebrewRow[];
}

const STARTUP: StartUpId[] = ["atmosphere", "hekate"];

function startUpRows(status: CardStatus): HomebrewRow[] {
  return STARTUP.map((id) => ({ kind: "startup" as const, id, item: status.start_up[id] }));
}

function startUpFilter(item: StartUpItem, filter: AppFilter): boolean {
  if (filter === "all") return true;
  if (filter === "behind") return item.status === "behind";
  if (filter === "not_installed") return item.status === "not_on_card";
  if (filter === "look") return item.status === "unknown_version" || item.status === "latest_unknown" || item.status === "ahead";
  return false;
}

/** Splits the card's homebrew into the screen's sections. A search or a filter narrows every section; the start-up files follow the same rules. */
export function sectionsOf(status: CardStatus, query: string, filter: AppFilter): HomebrewSections {
  const q = query.trim().toLowerCase();
  const startUp = startUpRows(status).filter((row) => row.kind === "startup" && startUpFilter(row.item, filter) && (q === "" || t(row.id === "atmosphere" ? "care.row.atmosphere" : "care.row.hekate").toLowerCase().includes(q)));
  const apps = status.apps.items.filter((a) => matchesFilter(a, filter) && matchesQuery(a, query));
  const all: HomebrewRow[] = [...startUp, ...apps.map((app) => ({ kind: "app" as const, app }))];
  const stateOf = (row: HomebrewRow) => (row.kind === "startup" ? row.item.status : row.app.status);
  const pick = (...states: string[]) => all.filter((row) => states.includes(stateOf(row)));
  const left = (row: HomebrewRow) => (row.kind === "startup" ? row.item.left_alone : row.app.left_alone);
  return {
    updates: pick("behind").filter((row) => !left(row)),
    leftAlone: pick("behind").filter(left),
    look: pick("different", "version_unknown", "unknown_version", "latest_unknown", "ahead"),
    installed: pick("current"),
    byHand: apps.filter((a) => a.status === "by_hand"),
    add: pick("not_installed", "not_on_card"),
  };
}

/** How many things a filter of the toolbar shows, counted the way the sections are, so the number in the menu is the number on the screen. */
export function filterCount(status: CardStatus, filter: AppFilter): number {
  const s = sectionsOf(status, "", filter);
  return s.updates.length + s.leftAlone.length + s.look.length + s.installed.length + s.byHand.length + s.add.length;
}

/** The things "Update everything" changes: start-up files and apps that are proven behind (the firmware has its own screen). */
export function behindItems(status: CardStatus): string[] {
  const startUp = STARTUP.filter((id) => status.start_up[id].status === "behind" && !status.start_up[id].left_alone);
  return [...startUp, ...status.apps.items.filter((a) => a.status === "behind" && !a.left_alone).map((a) => a.id)];
}

export interface Origins {
  /** The catalogue the apps are compared with, when it was read. */
  catalogue: { from: "appstore" | "mirror"; packages: number } | null;
  /** Apps whose newest version came from the Homebrew App Store. */
  store: number;
  /** Apps whose newest version came from their own GitHub releases. */
  github: number;
  /** Apps on the card in no list: nothing to compare them with. */
  byHand: number;
  /** In a list, but no newest version was found yet (not looked up online). */
  unchecked: number;
}

/** Where the newest versions came from, counted from the apps themselves. */
export function originsOf(status: CardStatus): Origins {
  const items = status.apps.items;
  const cat = status.apps.catalogue;
  return {
    catalogue: cat.available && cat.from ? { from: cat.from, packages: cat.packages } : null,
    store: items.filter((a) => a.latest?.from === "appstore").length,
    github: items.filter((a) => a.latest?.from === "github").length,
    byHand: items.filter((a) => a.status === "by_hand").length,
    unchecked: items.filter((a) => a.status !== "by_hand" && a.latest === null).length,
  };
}

/** The one-line summary under the heading: "1 start-up file and 2 apps ready to update, 6 up to date, 4 you can add". Only the counts that are not zero. */
export function homebrewLine(sections: HomebrewSections): string {
  const parts: string[] = [];
  if (sections.updates.length > 0) parts.push(t("homebrew.line.updates", { count: sections.updates.length }));
  if (sections.installed.length > 0) parts.push(t("homebrew.line.current", { count: sections.installed.length }));
  if (sections.leftAlone.length > 0) parts.push(t("homebrew.line.leftAlone", { count: sections.leftAlone.length }));
  if (sections.look.length > 0) parts.push(t("homebrew.line.look", { count: sections.look.length }));
  if (sections.byHand.length > 0) parts.push(t("homebrew.line.byHand", { count: sections.byHand.length }));
  if (sections.add.length > 0) parts.push(t("homebrew.line.add", { count: sections.add.length }));
  return parts.join(", ");
}

/** The hero's second line: the names of what is ready to update (up to three, then "and 2 more"), so it adds what the filter chips below cannot. */
export function updateNames(rows: HomebrewRow[]): string {
  const names = rows.map((row) => (row.kind === "startup" ? t(row.id === "atmosphere" ? "care.row.atmosphere" : "care.row.hekate") : row.app.name));
  const shown = names.slice(0, 3);
  const more = names.length - shown.length;
  if (more > 0) return t("homebrew.names.more", { names: shown.join(", "), count: more });
  if (shown.length < 2) return `${shown.join("")}.`;
  return t("homebrew.names.and", { names: shown.slice(0, -1).join(", "), last: shown[shown.length - 1] });
}
