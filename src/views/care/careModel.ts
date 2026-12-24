// ./src/views/care/careModel.ts
/**
 * The pure side of My SD: which sentence a card gets, how a row's version and state are said, how the apps are grouped and filtered, what
 * "Make this card current" would do (as a plan sentence, nothing is built yet), and how a time or an age is written. Words come from `t()`;
 * decisions come from the engine's own states and codes, so nothing here compares a version or reads a file.
 */
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { formatBytes } from "../../api/format";
import type { AppState, CardStatus, CareApp, CareKind, CarePlan, CarePlanStep, HekateSet, OnlineState, StartUpItem } from "../../api/careTypes";
import type { Mood, PillTone } from "../../components/kit";

/** What the page is about, in one word: the card is a Switch card with things to update, nothing to do, empty, or something else. */
export type CareMood = "behind" | "current" | "blank" | "format" | "closed" | "other";

export function moodOf(status: CardStatus): CareMood {
  const kind: CareKind = status.card.kind;
  if (kind === "blank") return "blank";
  if (kind === "needs_format") return "format";
  if (kind === "not_mounted") return "closed";
  if (kind !== "switch_card") return "other";
  return behindCount(status) > 0 ? "behind" : "current";
}

/** The things that are behind: the start-up files, the firmware when it is ready to update, and the apps with a proven newer version. */
export function behindCount(status: CardStatus): number {
  // A thing the card's record says to leave alone is not counted: it is skipped by every plan until the person says otherwise.
  const startUp = [status.start_up.atmosphere, status.start_up.hekate].filter((item) => item.status === "behind" && !item.left_alone).length;
  const system = status.firmware.verdict.code === "update_ready" && !status.firmware.left_alone ? 1 : 0;
  return startUp + system + status.apps.counts.behind;
}

const WORD: Record<AppState | "unknown_version" | "not_on_card", StringKey> = {
  current: "care.state.current",
  behind: "care.state.behind",
  not_installed: "care.state.not_installed",
  different: "care.state.different",
  version_unknown: "care.state.version_unknown",
  latest_unknown: "care.state.latest_unknown",
  ahead: "care.state.ahead",
  by_hand: "care.state.by_hand",
  unknown_version: "care.state.version_unknown",
  not_on_card: "care.state.not_installed",
};

/** The one status word of a row (never colour alone: the screen puts a mark beside it). */
export function stateWord(state: AppState | StartUpItem["status"]): string {
  return t(WORD[state]);
}

export type Tone = "good" | "warn" | "neutral" | "info";

/** The pill word of a state: short enough for one line ("Check this one"); the row's own line says why. */
const PILL_WORD: Record<AppState | StartUpItem["status"], StringKey> = {
  current: "care.pill.current",
  behind: "care.pill.behind",
  not_installed: "care.pill.not_installed",
  not_on_card: "care.pill.not_installed",
  different: "care.pill.look",
  version_unknown: "care.pill.look",
  unknown_version: "care.pill.look",
  latest_unknown: "care.pill.latest_unknown",
  ahead: "care.pill.installed",
  by_hand: "care.pill.by_hand",
};

/** An app the engine finds in no list but that Atmosphere itself wrote (Daybreak, USB File Transfer): it came in the Atmosphere download, not from the person. */
export function cameWithAtmosphere(app: CareApp): boolean {
  return app.status === "by_hand" && /^atmosphere-nx$/i.test((app.author ?? "").trim());
}

export function pillWord(state: AppState | StartUpItem["status"]): string {
  return t(PILL_WORD[state]);
}

/** Update ready is the accent (something to do, nothing wrong), up to date is good, a version that cannot be read is worth a look, the rest is information. */
export function pillToneOf(state: AppState | StartUpItem["status"]): PillTone {
  if (state === "current") return "good";
  if (state === "behind") return "accent";
  if (state === "different" || state === "version_unknown" || state === "unknown_version") return "warn";
  return "neutral";
}

/** An area's verdict tone as a pill tone. */
export function verdictPill(tone: Tone): PillTone {
  return tone === "good" ? "good" : tone === "warn" ? "accent" : "neutral";
}

/** How a card screen's panel feels, from the card's mood. */
export function panelMood(mood: CareMood, fresh: boolean): Mood {
  if (mood === "behind") return "behind";
  if (mood === "current") return fresh ? "current" : "neutral";
  if (mood === "format" || mood === "closed") return "attention";
  return "neutral";
}

export function toneOf(state: AppState | StartUpItem["status"]): Tone {
  if (state === "current") return "good";
  if (state === "behind") return "warn";
  if (state === "not_installed" || state === "not_on_card" || state === "by_hand") return "neutral";
  return "info";
}

/** "1.12.1 to 1.12.2" when the card is behind, otherwise the version on the card, otherwise nothing. */
export function versionText(installed: string | null, latest: string | null, behind: boolean): string {
  if (behind && installed && latest) return t("care.version.change", { from: installed, to: latest });
  // On the card but its version cannot be read: say so in plain words instead of leaving a gap.
  if (behind && !installed && latest) return t("care.version.unreadable", { to: latest });
  if (installed) return installed;
  return "";
}

export function appVersionText(app: CareApp): string {
  const have = app.installed?.version ?? null;
  const newest = app.latest?.version ?? null;
  if (app.status === "behind") return versionText(have, newest, true);
  if (app.status === "not_installed") return newest ? t("care.version.newest", { version: newest }) : "";
  if (app.status === "different" && have && newest) return t("care.version.differs", { have, newest });
  return have ?? "";
}

/**
 * The chips of the Homebrew toolbar, in plain words. `behind` is Update ready; `installed` is what is on the card and needs nothing (up to date, or newer than every
 * list I know, and boot payloads that carry no version to read); `not_installed` is More to add; `by_hand` is Other apps (added by the person); `unclear` is a version
 * that cannot be put in order or cannot be read (shown as a chip only when something is in it).
 */
export type AppFilter = "all" | "behind" | "installed" | "not_installed" | "by_hand" | "unclear";

export const APP_FILTERS: AppFilter[] = ["all", "behind", "installed", "not_installed", "by_hand", "unclear"];

/** A boot payload (a `.bin` in the payload folder) whose version the card cannot tell: it has no label to read, so nothing is unclear about it, it is simply on the card. */
export function isUnreadablePayload(app: CareApp): boolean {
  return app.kind === "payload" && app.status === "version_unknown";
}

/** The group an app belongs to on the Homebrew screen (the one the chips and the sections share). */
export type AppGroup = "behind" | "installed" | "unclear" | "not_installed" | "by_hand";

/** The state of an app or start-up file as one of the screen's groups. The engine's state decides; nothing is compared here. */
export function groupOfState(state: AppState | StartUpItem["status"], unreadablePayload = false): AppGroup {
  switch (state) {
    case "behind":
      return "behind";
    case "current":
    case "ahead":
      return "installed";
    case "not_installed":
    case "not_on_card":
      return "not_installed";
    case "by_hand":
      return "by_hand";
    case "version_unknown":
      return unreadablePayload ? "installed" : "unclear";
    default:
      return "unclear"; // different, latest_unknown, unknown_version
  }
}

export function matchesFilter(app: CareApp, filter: AppFilter): boolean {
  return filter === "all" || groupOfState(app.status, isUnreadablePayload(app)) === filter;
}

export function matchesQuery(app: CareApp, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  return [app.name, app.summary ?? "", app.author ?? "", app.category ?? ""].some((text) => text.toLowerCase().includes(q));
}

export interface AppGroups {
  /** Needs a look, update ready: always open. */
  attention: CareApp[];
  /** In the list but not on the card (the recommended ones). */
  recommended: CareApp[];
  /** Up to date: one quiet line, open on request. */
  quiet: CareApp[];
  /** Found on the card, in no list. */
  byHand: CareApp[];
}

/** Splits the (already filtered) apps into what the screen shows, in the order the person needs it. The engine already sorted by need. */
export function groupApps(apps: CareApp[]): AppGroups {
  return {
    attention: apps.filter((a) => a.status === "behind" || a.status === "different" || a.status === "version_unknown" || a.status === "latest_unknown" || a.status === "ahead"),
    recommended: apps.filter((a) => a.status === "not_installed"),
    quiet: apps.filter((a) => a.status === "current"),
    byHand: apps.filter((a) => a.status === "by_hand"),
  };
}

export interface PlanPreview {
  /** How many things it would update. */
  updates: number;
  /** For a blank card: how many starter apps it would add. */
  adds: number;
  /** Home Menu themes that would be switched off first because the firmware or Atmosphere changes. */
  themes: number;
}

/** What "Make this card current" would do, counted from the same states the rows show. Nothing is planned or built: this is only a sentence. */
export function planPreview(status: CardStatus): PlanPreview {
  const blank = status.card.kind === "blank";
  const updates = blank ? 0 : behindCount(status);
  const systemChange = (status.start_up.atmosphere.status === "behind" && !status.start_up.atmosphere.left_alone) || (status.firmware.verdict.code === "update_ready" && !status.firmware.left_alone);
  return {
    updates,
    adds: blank ? status.apps.counts.not_installed + 2 : 0,
    themes: systemChange && !blank ? (status.contents?.themes.length ?? 0) : 0,
  };
}

/**
 * The plan as one plain sentence, or null when there is nothing beyond what the headline already says ("4 updates are ready"). Plain updates are not
 * repeated; adding the starter files or switching off Home Menu themes is said in advance because it is the part nobody expects.
 */
export function planSentence(preview: PlanPreview): string | null {
  if (preview.adds === 0 && preview.themes === 0) return null;
  const parts: string[] = [];
  if (preview.adds > 0) parts.push(t("care.plan.adds", { count: preview.adds }));
  if (preview.updates > 0) parts.push(t("care.plan.updates", { count: preview.updates }));
  if (preview.themes > 0) parts.push(t("care.plan.themes", { count: preview.themes }));
  if (parts.length === 0) return null;
  return t("care.plan.preview", { what: parts.join(", ") });
}

/** "just now", "3 minutes ago", "5 hours ago", "2 days ago". */
export function ageText(seconds: number | null): string {
  if (seconds === null) return "";
  if (seconds < 90) return t("care.age.now");
  if (seconds < 5400) return t("care.age.minutes", { count: Math.round(seconds / 60) });
  if (seconds < 129_600) return t("care.age.hours", { count: Math.round(seconds / 3600) });
  return t("care.age.days", { count: Math.round(seconds / 86_400) });
}

/** The local clock time of an RFC 3339 instant, `18:42` (the engine names the instant; the person's clock says it). */
export function clockText(instant: string | null): string {
  if (!instant) return "";
  const date = new Date(instant);
  if (Number.isNaN(date.getTime())) return "";
  return date.toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
}

/** The calm line about how fresh the online facts are, in three parts when something is wrong (what happened, what is shown, what to do). */
export function onlineLine(online: OnlineState): { text: string; tone: "ok" | "wait" | "off" } {
  const age = ageText(online.age_seconds);
  switch (online.state) {
    case "checked":
      return { text: t("care.online.checked", { age }), tone: "ok" };
    case "cached":
      // Not asked this time, but a host has asked this app to wait: say so, so Look again is not a mystery.
      return online.limited_until ? { text: t("care.online.limited", { time: clockText(online.limited_until), age }), tone: "wait" } : { text: t("care.online.cached", { age }), tone: "ok" };
    case "partial":
      return online.limited_until ? { text: t("care.online.limited", { time: clockText(online.limited_until), age }), tone: "wait" } : { text: t("care.online.partial", { age }), tone: "wait" };
    case "limited":
      return { text: t("care.online.limited", { time: clockText(online.limited_until), age: age || t("care.age.never") }), tone: "wait" };
    case "offline":
      return { text: age ? t("care.online.offline", { age }) : t("care.online.offlineNothing"), tone: "off" };
    default:
      return { text: t("care.online.notChecked"), tone: "off" };
  }
}

// ---- The status rows of My SD: one verdict and one plain line per area --------------------------------------------------------------------

/** One area's verdict: a tone (never colour alone: the screen puts a mark and these words beside it). */
export interface AreaVerdict {
  tone: Tone;
  word: string;
}

const CURRENT: AreaVerdict = { tone: "good", word: "" };

/** The words of the four verdicts an area can have. */
function verdict(tone: Tone): AreaVerdict {
  const word = tone === "good" ? t("care.state.current") : tone === "warn" ? t("care.state.behind") : tone === "neutral" ? t("care.state.not_installed") : t("care.area.look");
  return { ...CURRENT, tone, word };
}

/**
 * Which of Hekate's files are old, in plain words, from the engine's own list (`start_up.hekate.set.old`): "the menu (Nyx) is 1.7.0, and 1.9.5 is the newest; an old copy
 * (hekate_ctcaer_6.3.1.bin) is left in the main folder; 5 support files are from an older release". Empty when nothing is old. The engine decides what is old; this only words it.
 */
export function hekateOldWords(set: HekateSet | undefined): string {
  if (!set || set.old.length === 0) return "";
  const parts: string[] = [];
  let support = 0;
  for (const file of set.old) {
    if (file.part === "menu") parts.push(file.found && file.newest ? t("care.hekate.old.menu", { found: file.found, newest: file.newest }) : t("care.hekate.old.menuPlain"));
    else if (file.part === "start_up_copy" || file.part === "restart_copy") parts.push(t(file.part === "start_up_copy" ? "care.hekate.old.start_up_copy" : "care.hekate.old.restart_copy", { found: file.found ?? "" }));
    else if (file.part === "extra_copy") parts.push(t("care.hekate.old.extra_copy", { path: file.path }));
    else support += 1;
  }
  if (support > 0) parts.push(t("care.hekate.old.support", { count: support }));
  return parts.join("; ");
}

/** Hekate says "behind" while its own version is already the newest (some other file of its set is old): the version change chip would say nothing. */
export function hekateFilesOnly(item: StartUpItem): boolean {
  return item.status === "behind" && item.installed !== null && item.installed === item.latest;
}

/** Atmosphere and Hekate together: anything behind wins, then anything missing, then anything unreadable, else current. */
export function startUpVerdict(status: CardStatus): AreaVerdict {
  const items = [status.start_up.atmosphere, status.start_up.hekate];
  if (items.some((i) => i.status === "behind" && !i.left_alone)) return verdict("warn");
  if (items.some((i) => i.status === "not_on_card")) return verdict("neutral");
  if (items.some((i) => i.status === "unknown_version")) return verdict("info");
  return verdict("good");
}

/** "Atmosphere 1.12.1 to 1.12.2, Hekate 6.5.5": the start-up files in one line. */
export function startUpLine(status: CardStatus): string {
  const part = (name: string, item: StartUpItem) => {
    if (item.status === "not_on_card") return t("care.area.startup.missing", { name });
    if (item.status === "unknown_version") return t("care.area.startup.unreadable", { name });
    if (item.status === "behind" && item.left_alone) return t("care.area.startup.leftAlone", { name, version: item.installed ?? "" }).trim();
    if (hekateFilesOnly(item)) return t("care.area.startup.partOld", { name, version: item.installed ?? "" });
    return `${name} ${versionText(item.installed, item.latest, item.status === "behind")}`.trim();
  };
  return `${part(t("care.row.atmosphere"), status.start_up.atmosphere)}, ${part(t("care.row.hekate"), status.start_up.hekate)}`;
}

/** The apps in one verdict: updates ready win, then apps whose version is unclear, else current (an app newer than every list is never a problem: it counts as up to date). */
export function appsVerdict(status: CardStatus): AreaVerdict {
  const c = status.apps.counts;
  if (c.behind > 0) return verdict("warn");
  if (c.unknown > 0) return verdict("info");
  return verdict("good");
}

/** "3 ready to update, 6 up to date, 4 recommended": only the counts that are not zero. */
export function appsLine(status: CardStatus): string {
  const c = status.apps.counts;
  const parts: string[] = [];
  if (c.behind > 0) parts.push(t("care.area.apps.behind", { count: c.behind }));
  if (c.current + c.ahead > 0) parts.push(t("care.area.apps.current", { count: c.current + c.ahead }));
  if (c.not_installed > 0) parts.push(t("care.area.apps.recommended", { count: c.not_installed }));
  if (c.by_hand > 0) parts.push(t("care.area.apps.byHand", { count: c.by_hand }));
  if (c.left_alone > 0) parts.push(t("care.area.apps.leftAlone", { count: c.left_alone }));
  if (c.unknown > 0) parts.push(t("care.area.apps.look", { count: c.unknown }));
  return parts.length > 0 ? parts.join(", ") : t("care.area.apps.none");
}

/** The things the card's own cheap checks found that deserve a look (the same list the page has always shown). */
export function lookIssues(status: CardStatus) {
  return status.issues.filter((i) => i.category === "attention" || i.severity === "problem" || i.severity === "warning");
}

/** The card checks in one verdict: something to look at, or nothing seen (the deeper check lives on Card health). */
export function checksVerdict(status: CardStatus): AreaVerdict | null {
  const found = lookIssues(status).length;
  return found > 0 ? verdict("warn") : null;
}

/** The firmware in words: the verdict's own codes put into a sentence that names who limits what, with the version and one mark. */
export interface SystemFacts {
  /** One or two plain sentences. */
  summary: string;
  /** The one short line of status, without what an update would do (the Firmware page shows this; the long form is in the "What this does" fold). */
  line: string;
  /** "23.0.1 to 23.5.0", "up to 23.5.0" or the version on the card; empty when nothing is known. */
  version: string;
  verdict: AreaVerdict;
  /** The emuMMC's console software was not read yet and may be read on request (Look closer). */
  canLookCloser: boolean;
  /** The firmware the row offers to put in the card's firmware folder (the engine's recommended one that is not already there or installed); null when there is nothing to offer. */
  getable: string | null;
  /** The version already in the card's firmware folder, as the card's own record says (and the folder still holds that many files). */
  placed: string | null;
  /** How the firmware reaches the console for this card, found from the card: `emummc` (installed into its emuMMC offline) or `folder` (the files go in the firmware folder for Daybreak). */
  route: "emummc" | "folder";
  /** Where the card keeps its emuMMC, from the card itself: `partition` (its own partition) or `files` (stored as files on the card); null with none. */
  layout: "partition" | "files" | null;
  /** The card has an emuMMC stored as files that cannot be used (a part missing or the wrong size): its files then go in the firmware folder. */
  emummcProblem: boolean;
}

export function systemFacts(status: CardStatus): SystemFacts {
  const v = status.firmware.verdict;
  const have = status.firmware.installed;
  const ready = v.code === "update_ready";
  const stayOn = v.stay_on !== null && v.official_latest !== null;
  let sub: string;
  if (stayOn) sub = t("care.system.stayOn", { latest: v.official_latest ?? "", who: t(v.limited_by === "hekate" ? "care.row.hekate" : "care.row.atmosphere"), version: v.stay_on ?? "" });
  else if (ready && v.start_up_update_first) sub = t("care.system.startUpFirst");
  else if (ready) sub = t("care.system.safe", { version: v.wanted ?? "" });
  else if (v.code === "up_to_date") sub = t("care.system.upToDate");
  else if (v.code === "ahead_of_support") sub = t("care.system.ahead");
  else if (v.code === "unknown_latest" || v.code === "unknown_support") sub = t("care.system.unknown");
  else sub = t(`care.system.note.${status.firmware.installed_note ?? "not_asked"}` as StringKey);
  const recorded = status.record.items.find((i) => i.id === "system_software");
  const placed = recorded && recorded.version !== null && recorded.version === v.recommended && recorded.files > 0 && status.firmware.folder.nca_files >= recorded.files ? recorded.version : null;
  const emummc = status.card.facts?.emummc;
  // The card's own files say where the emuMMC is: on its own partition, or stored as files on the card (then only when its parts add up).
  const updatable = emummc?.kind === "partition" || (emummc?.kind === "files" && (emummc.can ?? []).includes("update_system"));
  const route: "emummc" | "folder" = updatable && emummc?.enabled !== false ? "emummc" : "folder";
  const layout: "partition" | "files" | null = emummc?.kind === "partition" || emummc?.kind === "files" ? emummc.kind : null;
  // Into an emuMMC the update is done by this app, so the files left in a firmware folder do not matter: it is offered whenever the emuMMC is behind.
  const getable = v.recommended !== null && (route === "emummc" || placed === null) && have !== v.recommended ? v.recommended : null;
  const wanted = v.wanted ?? v.recommended;
  const version = ready && have && wanted ? versionText(have, wanted, true) : (have ?? (wanted ? t("care.version.newestUsable", { version: wanted }) : ""));
  const cantSee = have === null && !ready && v.code !== "up_to_date";
  const tone: Tone = ready ? "warn" : v.code === "up_to_date" ? "good" : "info";
  const word = cantSee ? t("care.state.cantSee") : stateWord(ready ? "behind" : v.code === "up_to_date" ? "current" : "version_unknown");
  const canLookCloser = have === null && status.firmware.installed_note !== "no_emummc" && status.card.readable;
  // Files are ready in the firmware folder: that is the answer this row gives (the console is updated with Daybreak, which this app never runs).
  if (placed !== null && route === "folder") {
    return { summary: t("care.system.ready", { version: placed }), line: t("care.system.ready", { version: placed }), version: t("care.version.newestUsable", { version: placed }), verdict: { tone: "good", word: t("care.state.ready") }, canLookCloser, getable: null, placed, route, layout, emummcProblem: Boolean(emummc?.problem) };
  }
  return {
    line: sub,
    summary: ready ? `${sub} ${t(route === "emummc" ? (layout === "files" ? "care.system.onCard.files" : "care.system.onCard") : "care.system.onConsole")}` : sub,
    version,
    verdict: { tone, word },
    canLookCloser,
    getable,
    placed: null,
    route,
    layout,
    emummcProblem: Boolean(emummc?.problem),
  };
}

/** The steps of a plan that take an app off the card. */
export function removalsIn(plan: CarePlan): CarePlanStep[] {
  return plan.steps.filter((step) => step.action === "remove");
}

/** A plan that only takes apps off the card (nothing is added, updated or switched off): its review and result are worded for a removal, and its confirm button is the red one. */
export function isRemovalOnly(plan: CarePlan): boolean {
  return plan.steps.length > 0 && plan.steps.every((step) => step.action === "remove");
}

/** The ids of the tidy-up steps Card health asks for (`tidy`): the old signature patches and the empty folders on the memory card. */
export const TIDY_IDS: readonly string[] = ["static_patches", "empty_folders"];

/** A plan that only tidies the card (the old signature patches, empty folders): its review and result are worded for a tidy-up, not for taking apps off. */
export function isTidyPlan(plan: CarePlan): boolean {
  return plan.steps.length > 0 && plan.steps.every((step) => TIDY_IDS.includes(step.id));
}

/** How many things a tidy step takes off the card (the engine's own count). */
export function tidyCount(step: CarePlanStep): number {
  return step.changes_total > 0 ? step.changes_total : step.changes.length;
}

/** The name of a tidy step: the engine's, else the plain words this app has for it. */
export function tidyName(step: CarePlanStep): string {
  return step.name.trim() || t(step.id === "static_patches" ? "fix.name.static_patches" : "fix.name.empty_folders");
}

/** The folders a tidy step keeps, by their own names ("bluetooth_patches"): the last part of each path the engine lists as staying. */
export function keptFolderNames(step: CarePlanStep): string[] {
  const names = (step.kept ?? []).map((path) => path.replace(/\/+$/, "").split("/").pop() ?? "").filter(Boolean);
  return [...new Set(names)];
}

/** One step of a plan in words: its title, one plain line and its size (the review lists the steps, and the checklist rows use the same words). */
/** How the card keeps its emuMMC: as files in a folder, or in a partition of its own. */
export type EmummcLayout = "partition" | "files" | null;

/** How this card keeps its emuMMC, read from its own files (null: none, or not known). */
export function emummcLayoutOf(status: CardStatus): EmummcLayout {
  const kind = status.card.facts?.emummc?.kind;
  return kind === "partition" || kind === "files" ? kind : null;
}

/** `layout` is how the card keeps its emuMMC (`files` or a `partition`); the words follow it when it is known and stay plain "emuMMC" when it is not. */
export function stepLine(step: CarePlanStep, layout: EmummcLayout = null): { title: string; sub: string; size: string } {
  // A tidy-up (Card health): the engine's name and count, said as what goes, never as an app taken off.
  if (TIDY_IDS.includes(step.id)) return { title: tidyName(step), sub: step.note ?? t("care.review.tidy.sub", { count: tidyCount(step) }), size: "" };
  // An app taken off the card: the plan names it, what it was, and (in the details) every file that goes and every setting that stays. Never worded as a change that already happened.
  if (step.action === "remove") return { title: t("care.review.step.remove", { name: step.name }), sub: [t("care.review.step.remove.sub"), step.from ? t("care.review.step.remove.was", { version: step.from }) : ""].filter(Boolean).join(" · "), size: "" };
  if (step.kind === "cleanup") return { title: t("care.review.step.themes", { count: step.themes.length }), sub: t("care.review.step.themes.note"), size: "" };
  if (step.kind === "system" && step.action === "emummc_update") {
    const where = step.origin ? t("care.review.from", { host: step.origin.host }) : "";
    return { title: t("care.review.step.system.emummc", { version: step.to ?? "" }), sub: [t(layout === "files" ? "care.review.step.system.emummc.sub.files" : "care.review.step.system.emummc.sub"), where].filter(Boolean).join(" · "), size: step.bytes !== null ? formatBytes(step.bytes) : "" };
  }
  if (step.kind === "system" && step.action === "place") {
    const where = step.origin ? t("care.review.from", { host: step.origin.host }) : "";
    return { title: t("care.review.step.system.place", { version: step.to ?? "" }), sub: [t("care.review.step.system.place.sub"), where].filter(Boolean).join(" · "), size: step.bytes !== null ? formatBytes(step.bytes) : "" };
  }
  if (step.kind === "system") return { title: t("care.review.step.system", { from: step.from ?? "", to: step.to ?? "" }), sub: t("care.review.step.system.note"), size: "" };
  const version = versionText(step.from, step.to, step.action === "update");
  const where = step.origin ? t("care.review.from", { host: step.origin.host }) : "";
  return { title: step.name, sub: [version, where].filter(Boolean).join(" · "), size: step.bytes !== null ? formatBytes(step.bytes) : "" };
}

/** The card's firmware was not read yet and may be (the emuMMC's console software): My SD reads it by itself, and the tile offers "Read it" if that did not work. */
export function firmwareUnread(status: CardStatus): boolean {
  const facts = systemFacts(status);
  return facts.canLookCloser && !(facts.placed !== null && facts.route === "folder");
}
