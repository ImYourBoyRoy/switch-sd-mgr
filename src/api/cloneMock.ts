// ./src/api/cloneMock.ts
/**
 * The mock engine of "Clone to a new SD card": it answers like `clone-plan` (the engine's JSON, snake_case) for the demo cards, so the
 * screen can be looked at without hardware (`gui-dev`, tests). It plans only; nothing is ever written. The main demo card is a 512 GB
 * card with an emuMMC partition, categories with sizes, games and folders to leave out, and the three layouts. The space arithmetic is a
 * simplified copy of the engine's (data in whole clusters, a reserve, 16 MiB for the partition table, the emuMMC partition).
 */
import { formatBytes } from "./format";
import { buildGames } from "./mockData";
import type { RustCloneCategory, RustCloneDeselect, RustCloneItem, RustCloneLayout, RustClonePlan, RustCloneRequest } from "./cloneMap";
import type { CardInfo } from "./types";

const GB = 1_000_000_000;
const MIB16 = 16 * 1024 * 1024;

type CatId = "homebrew_system" | "settings" | "emummc" | "games_on_card" | "saves_backups" | "captures" | "sysnand_sd_content" | "other";
const ALL: CatId[] = ["homebrew_system", "settings", "emummc", "games_on_card", "saves_backups", "captures", "sysnand_sd_content", "other"];

const LABEL: Record<CatId, string> = {
  homebrew_system: "Homebrew and system files",
  settings: "Settings and configs",
  emummc: "The emuMMC",
  games_on_card: "Games on the memory card",
  saves_backups: "Saves and backups",
  captures: "Screenshots and videos",
  sysnand_sd_content: "Files of the console's own storage",
  other: "Everything else",
};

const EXPLAIN: Record<CatId, string> = {
  homebrew_system: "Atmosphere, Hekate and the apps, overlays and background services that make the card start. The card does not start without them.",
  settings: "Your Atmosphere and Hekate settings, the settings of your apps and the hosts file.",
  emummc: "The Switch system your card runs, with the games installed on console storage and their saves. It is copied as a whole, so single games inside it cannot be left out.",
  games_on_card: "Games stored on the memory card instead of console storage. They only work with the emuMMC that knows about them.",
  saves_backups: "Save backups kept by homebrew tools (JKSV, Checkpoint, EdiZon) and Hekate's backups of the console.",
  captures: "Your screenshots and video clips from the Album.",
  sysnand_sd_content: "Games and saves in the Nintendo folder that belong to the console's own storage, not to the emuMMC. They only work with that console's original storage.",
  other: "Your own files and every folder this program does not recognise: ROMs, RetroArch, notes.",
};

interface Folder {
  path: string;
  bytes: number;
  files: number;
  children?: Array<[string, number, number]>;
}

interface Scenario {
  label: string;
  isMain: boolean;
  emummc: { bytes: number; system: string; consoleGames: Array<[string, number]>; saves: { files: number; bytes: number } } | null;
  folders: Partial<Record<CatId, Folder[]>>;
  /** Games on the memory card: application id, name, bytes. */
  games: Array<[string, string, number]>;
  files: Partial<Record<CatId, number>>;
}

const f = (path: string, gb: number, files: number, children?: Array<[string, number, number]>): Folder => ({ path, bytes: Math.round(gb * GB), files, children: children?.map(([p, g, n]) => [p, Math.round(g * GB), n]) });

function mainScenario(): Scenario {
  const games = buildGames();
  const onCard = games.filter((g) => g.storage === "card");
  const onConsole = games.filter((g) => g.storage === "console");
  return {
    label: "SWITCH SD",
    isMain: true,
    emummc: { bytes: Math.round(58.2 * GB), system: "23.5.0", consoleGames: onConsole.slice(0, 10).map((g) => [g.name, Math.round(g.sizeBytes * 2.4)]), saves: { files: 214, bytes: Math.round(1.2 * GB) } },
    // Games are scaled up so the demo card looks like a well-used 512 GB card.
    games: onCard.map((g) => [g.id, g.name, Math.round(g.sizeBytes * 3.3)]),
    folders: {
      homebrew_system: [f("atmosphere", 0.9, 1480, [["atmosphere/contents", 0.5, 900], ["atmosphere/kips", 0.01, 2]]), f("switch", 0.8, 420), f("bootloader", 0.2, 90), f("firmware", 0.2, 240)],
      settings: [f("config", 0.02, 130)],
      saves_backups: [f("backup", 8.4, 40), f("JKSV", 6.1, 3100), f("switch/Checkpoint", 3.9, 1800)],
      captures: [f("Nintendo/Album", 6.3, 2400)],
      sysnand_sd_content: [f("Nintendo", 28, 9000)],
      other: [f("roms", 61, 2300, [["roms/snes", 24, 900], ["roms/gba", 19, 700], ["roms/n64", 18, 700]]), f("retroarch", 24, 5800), f("Music", 12, 800), f("Backups from my laptop", 5, 600), f("notes", 0.4, 90)],
    },
    files: { homebrew_system: 2300, settings: 130, games_on_card: 6400, saves_backups: 5000, captures: 2400, sysnand_sd_content: 9000, other: 9700 },
  };
}

/** The test card has no emuMMC: only the files-only layout makes sense for it. */
function testScenario(): Scenario {
  const games = buildGames().filter((g) => g.storage === "card").slice(0, 6);
  return {
    label: "SWITCHTEST",
    isMain: false,
    emummc: null,
    games: games.map((g) => [g.id, g.name, g.sizeBytes]),
    folders: {
      homebrew_system: [f("atmosphere", 0.6, 900), f("switch", 0.5, 300), f("bootloader", 0.1, 60)],
      settings: [f("config", 0.01, 60)],
      other: [f("roms", 3.2, 140)],
    },
    files: { homebrew_system: 1260, settings: 60, games_on_card: 900, other: 140 },
  };
}

export function mockCloneScenario(cardId: string): Scenario | null {
  if (cardId === "card-main") return mainScenario();
  if (cardId === "card-test") return testScenario();
  return null;
}

const sum = (xs: number[]) => xs.reduce((a, b) => a + b, 0);

export class MockCloneRefusal extends Error {
  readonly code: "refused" | "not_found";
  constructor(code: "refused" | "not_found", message: string) {
    super(message);
    this.code = code;
  }
}

interface Calc {
  eff: Set<CatId>;
  selected: Partial<Record<CatId, number>>;
  needed: number;
  minimum: number;
  free: number | null;
  fits: boolean | null;
  over: number | null;
  reason: string | null;
  emuPartition: number;
  data: number;
  slack: number;
  directory: number;
  tables: number;
  margin: number | null;
  capacity: number | null;
  folderSkips: string[];
}

const kept = (path: string, skips: string[]) => !skips.some((s) => path === s || path.startsWith(`${s}/`));

/** Bytes of a category's folders and games without what is left out. */
function selectedBytesOf(s: Scenario, cat: CatId, skipFolders: string[], skipGames: string[]): number {
  if (cat === "emummc") return s.emummc?.bytes ?? 0;
  if (cat === "games_on_card") return sum(s.games.filter(([id]) => !skipGames.includes(id)).map((g) => g[2]));
  return sum((s.folders[cat] ?? []).filter((x) => kept(x.path, skipFolders)).map((x) => x.bytes));
}

function totalOf(s: Scenario, cat: CatId): number {
  return cat === "emummc" ? (s.emummc?.bytes ?? 0) : cat === "games_on_card" ? sum(s.games.map((g) => g[2])) : sum((s.folders[cat] ?? []).map((x) => x.bytes));
}

const carriedBy = (s: Scenario, cat: CatId): Array<"A" | "B" | "C"> => (cat === "emummc" ? ["A", "B"] : cat === "games_on_card" && s.emummc ? ["A", "B"] : ["A", "B", "C"]);
const requiresOf = (s: Scenario, cat: CatId): CatId[] => (cat === "games_on_card" && s.emummc ? ["emummc"] : []);
const present = (s: Scenario, cat: CatId) => (cat === "emummc" ? s.emummc !== null : totalOf(s, cat) > 0);
const defaultKept = (s: Scenario, cat: CatId) => (cat === "emummc" ? s.emummc !== null : cat !== "sysnand_sd_content");

function calcLayout(s: Scenario, layout: "A" | "B" | "C", keep: Set<CatId> | null, skipFolders: string[], skipGames: string[], capacity: number | null, marginPercent: number, clusterKib: number): Calc {
  const eff = new Set<CatId>();
  for (const cat of ALL) {
    if (!present(s, cat) || !carriedBy(s, cat).includes(layout)) continue;
    const wanted = cat === "homebrew_system" || (keep ? keep.has(cat) : defaultKept(s, cat));
    if (wanted) eff.add(cat);
  }
  for (const cat of [...eff]) if (!requiresOf(s, cat).every((r) => eff.has(r))) eff.delete(cat);
  const selected: Partial<Record<CatId, number>> = {};
  for (const cat of eff) selected[cat] = selectedBytesOf(s, cat, skipFolders, skipGames);
  const data = sum(ALL.filter((c) => eff.has(c) && c !== "emummc").map((c) => selected[c] ?? 0));
  const files = sum(ALL.filter((c) => eff.has(c) && c !== "emummc").map((c) => s.files[c] ?? 0));
  const cluster = clusterKib * 1024;
  const slack = Math.round(data * 0.011);
  const directory = Math.ceil((files * 96) / cluster) * cluster;
  const tables = Math.round(((data + slack) / cluster) * 8);
  const emuRaw = eff.has("emummc") ? (s.emummc?.bytes ?? 0) : 0;
  const emuPartition = layout === "A" && emuRaw > 0 ? Math.ceil(emuRaw / MIB16) * MIB16 : 0;
  const emuFiles = layout === "B" ? Math.round(emuRaw * 1.002) : 0;
  const needed = data + slack + directory + tables + MIB16 + emuPartition + emuFiles;
  const requiredOnly = sum(ALL.filter((c) => c === "homebrew_system").map((c) => selectedBytesOf(s, c, [], [])));
  const minimum = Math.round(requiredOnly * 1.011) + MIB16 + (layout === "A" ? Math.ceil((s.emummc?.bytes ?? 0) / MIB16) * MIB16 : layout === "B" ? Math.round((s.emummc?.bytes ?? 0) * 1.002) : 0);
  const margin = capacity === null ? null : Math.round((capacity * marginPercent) / 100);
  const free = capacity === null || margin === null ? null : Math.max(0, capacity - margin);
  let fits: boolean | null = null;
  let over: number | null = null;
  let reason: string | null = null;
  if (free !== null) {
    if (layout === "A" && emuPartition > 0 && emuPartition >= free) {
      fits = false;
      over = needed - free;
      reason = `This card is too small for this layout: the emuMMC partition alone takes ${formatBytes(emuPartition)} and the card holds ${formatBytes(free)}, which leaves no room for the files.`;
    } else if (needed <= free) {
      fits = true;
      over = 0;
    } else {
      fits = false;
      over = needed - free;
      reason = `Too much space needed: the selection needs ${formatBytes(needed)} but the new card has room for ${formatBytes(free)}, so it is over by ${formatBytes(over)}.`;
      if (layout === "A") reason += ` The emuMMC partition alone takes ${formatBytes(emuPartition)} of the card.`;
      if (minimum > free) reason += ` Even with everything you may leave out removed this layout needs ${formatBytes(minimum)}: use a bigger card${layout === "A" ? " or the files-only layout" : ""}.`;
    }
  }
  return { eff, selected, needed, minimum, free, fits, over, reason, emuPartition, data, slack, directory, tables, margin, capacity, folderSkips: skipFolders };
}

/** The smallest thing that is enough on its own, else the biggest, until it fits (the engine's rule, with at most four suggestions). */
function suggest(s: Scenario, calc: Calc, skipFolders: string[], skipGames: string[]): RustCloneDeselect[] {
  if (calc.free === null || calc.fits !== false) return [];
  type Cand = RustCloneDeselect & { whole: boolean; frees_bytes: number; category: CatId };
  const pool: Cand[] = [];
  for (const cat of calc.eff) {
    if (cat === "homebrew_system") continue;
    const frees = Math.round((calc.selected[cat] ?? 0) * 1.011);
    if (frees > 0) pool.push({ kind: "category", id: cat, label: LABEL[cat], category: cat, frees_bytes: frees, whole: true });
    if (cat === "games_on_card") for (const [id, name, bytes] of s.games) if (!skipGames.includes(id)) pool.push({ kind: "game", id, label: name, category: cat, frees_bytes: Math.round(bytes * 1.011), whole: false });
    for (const folder of s.folders[cat] ?? []) if (kept(folder.path, skipFolders)) pool.push({ kind: "folder", id: folder.path, label: folder.path, category: cat, frees_bytes: Math.round(folder.bytes * 1.011), whole: false });
  }
  let remaining = calc.needed - calc.free;
  const out: RustCloneDeselect[] = [];
  let rest = [...pool];
  while (remaining > 0 && rest.length > 0 && out.length < 4) {
    const enough = rest.filter((c) => c.frees_bytes >= remaining).sort((a, b) => a.frees_bytes - b.frees_bytes)[0];
    const pick = enough ?? [...rest].sort((a, b) => b.frees_bytes - a.frees_bytes)[0];
    out.push({ kind: pick.kind, id: pick.id, label: pick.label, category: pick.category, frees_bytes: pick.frees_bytes });
    remaining -= pick.frees_bytes;
    rest = rest.filter((c) => !(c.id === pick.id && c.kind === pick.kind) && !(pick.whole && c.category === pick.category && !c.whole));
  }
  return out;
}

const LAYOUT_TEXT = {
  A: {
    name: "partition",
    label: "A card like yours: a partition for the emuMMC and a FAT32 partition for your files",
    summary:
      "The same layout as a Hekate-made card: a FAT32 partition for your files and, after it, a partition of its own for the emuMMC. The emuMMC is copied byte for byte into a partition as large as yours. Needs a card at least as large as that partition plus your files.",
  },
  B: {
    name: "file",
    label: "One FAT32 partition with the emuMMC stored as files",
    summary:
      "One FAT32 partition for everything. The emuMMC is stored as files, the way Hekate's file-based emuMMC is: boot0, boot1 and the NAND in parts no larger than the 4 GB a FAT32 file may hold. It needs no special partition and survives being copied with ordinary tools, but it is slower than a partition and must not be moved or defragmented.",
  },
  C: {
    name: "files-only",
    label: "Files only: FAT32 with no emuMMC",
    summary:
      "One FAT32 partition and no emuMMC. It carries your files: settings, homebrew, saves, screenshots and your own folders. Game files on a card alone do not show up on another console or on one whose storage was reset, so use this layout for files, not to move games.",
  },
} as const;

export function mockClonePlan(request: RustCloneRequest, cards: CardInfo[]): RustClonePlan {
  const source = cards.find((c) => c.id === request.source);
  const scenario = source ? mockCloneScenario(source.id) : null;
  if (!source || !scenario) throw new MockCloneRefusal("not_found", `No attached USB card has a partition labelled "${request.source}"`);
  // The destination: a card by id, or a size. The main card is refused, and so is the source itself.
  let capacity: number | null = null;
  let destLabel: string | null = null;
  const destKind: "none" | "card" | "size" = request.to ? "card" : request.to_size !== undefined ? "size" : "none";
  if (request.to) {
    const dest = cards.find((c) => c.id === request.to);
    if (!dest) throw new MockCloneRefusal("not_found", `No attached USB card has a partition labelled "${request.to}"`);
    if (dest.reason === "main") {
      throw new MockCloneRefusal("refused", `The main card (${dest.label}) is never offered as a clone destination. It can be chosen only on a separate confirmation step that asks for the card's name and size and needs a verified saved copy of that card made in this session.`);
    }
    if (dest.id === source.id) throw new MockCloneRefusal("refused", "The destination is the same card as the source: a clone copies from one card to another.");
    capacity = dest.sizeBytes;
    destLabel = dest.label;
  } else if (request.to_size !== undefined) {
    capacity = request.to_size;
  }
  const margin = request.margin_percent ?? 3;
  const clusterKib = request.cluster_kib ?? 64;
  const skipFolders = (request.skip_folder ?? []).filter((p) => p.length > 0);
  const skipGames = request.skip_game ?? [];
  const keep = request.keep ? new Set(request.keep.flatMap((k) => (k === "all" ? ALL : [k as CatId]))) : null;
  const layoutIds = ["A", "B", "C"] as const;
  const recommended = scenario.emummc ? "A" : "C";
  const chosen = layoutIds.find((l) => l === request.layout) ?? null;
  const viewed = chosen ?? recommended;
  const calcs = Object.fromEntries(layoutIds.map((l) => [l, calcLayout(scenario, l, keep, skipFolders, skipGames, capacity, margin, clusterKib)])) as Record<(typeof layoutIds)[number], Calc>;
  const view = calcs[viewed];
  const refusals: Array<{ code: string; message: string }> = [];
  if (!chosen) refusals.push({ code: "no_layout", message: "Choose how the new card is laid out: A (partition), B (file) or C (files only)." });
  else {
    if (chosen !== "C" && !scenario.emummc) refusals.push({ code: "layout_unavailable", message: "This card has no emuMMC, so a layout with an emuMMC cannot be made from it." });
    if (keep && chosen !== "C" && scenario.emummc && !keep.has("emummc")) refusals.push({ code: "layout_needs_emummc", message: "This layout exists to carry the emuMMC: keep it, or choose the files-only layout." });
    if (calcs[chosen].fits === false) refusals.push({ code: "does_not_fit", message: calcs[chosen].reason ?? "It does not fit." });
  }
  if (destKind === "none") refusals.push({ code: "no_destination", message: "Choose where the clone should go: a card (to), a disk image, or a size in bytes (to_size)." });
  const executable = chosen !== null && destKind !== "none" && refusals.length === 0 && calcs[chosen].fits === true;

  const itemsOf = (cat: CatId): RustCloneItem[] => {
    if (cat === "emummc") {
      return (scenario.emummc?.consoleGames ?? []).map(([name, bytes]) => ({ id: `emummc_game:${name}`, kind: "emummc_game", label: name, bytes, count: 1, selectable: false, skipped: false, details: { has_update: false, dlc_count: 0 } }));
    }
    if (cat === "games_on_card") {
      return [...scenario.games]
        .sort((a, b) => b[2] - a[2])
        .slice(0, 12)
        .map(([id, name, bytes]) => ({ id: `game:${id}`, kind: "game", label: name, application_id: id, bytes, count: 14, selectable: true, skipped: skipGames.includes(id), details: { has_update: bytes % 2 === 0, dlc_count: bytes % 3 } }));
    }
    return (scenario.folders[cat] ?? []).map((x) => ({
      id: `folder:${x.path}`,
      kind: "folder",
      label: x.path,
      path: x.path,
      bytes: x.bytes,
      count: x.files,
      selectable: true,
      skipped: !kept(x.path, skipFolders),
      children: (x.children ?? []).map(([path, bytes, count]) => ({ path, bytes, count, skipped: !kept(path, skipFolders) })),
    }));
  };

  const categories: RustCloneCategory[] = ALL.map((cat) => {
    const total = totalOf(scenario, cat);
    const selectedHere = view.eff.has(cat);
    const selectedBytes = selectedHere ? selectedBytesOf(scenario, cat, skipFolders, skipGames) : 0;
    const isGames = cat === "games_on_card";
    const listed = isGames ? Math.min(12, scenario.games.length) : cat === "emummc" ? scenario.emummc?.consoleGames.length ?? 0 : (scenario.folders[cat] ?? []).length;
    const details: Record<string, unknown> =
      cat === "emummc" && scenario.emummc
        ? { kind: "partition", enabled: true, size_known: true, raw_partition_bytes: scenario.emummc.bytes, system_software: scenario.emummc.system, games_listed: true, games_on_console_storage: scenario.emummc.consoleGames.length, games_bytes: sum(scenario.emummc.consoleGames.map((g) => g[1])), saves: { files: scenario.emummc.saves.files, bytes: scenario.emummc.saves.bytes, per_game_decodable: false }, inseparable: "The games and saves live inside the emuMMC's own storage: they are copied with it and cannot be left out one by one." }
        : cat === "homebrew_system"
          ? { apps: 41, overlays: 9, sysmodules: 12, game_mods: 6, required_to_start: true }
          : {};
    return {
      id: cat,
      label: LABEL[cat],
      explanation: EXPLAIN[cat],
      bytes: total,
      count: isGames ? scenario.games.length : cat === "emummc" ? (scenario.emummc?.consoleGames.length ?? null) : (scenario.files[cat] ?? 0),
      files: scenario.files[cat] ?? 0,
      size_known: true,
      present: present(scenario, cat),
      selectable: cat !== "homebrew_system",
      selected_by_default: defaultKept(scenario, cat),
      selected: selectedHere,
      selected_bytes: selectedBytes,
      skipped_bytes: selectedHere ? Math.max(0, total - selectedBytes) : 0,
      requires: requiresOf(scenario, cat),
      carried_by: carriedBy(scenario, cat),
      unavailable_reason: !carriedBy(scenario, cat).includes(viewed) ? (cat === "emummc" ? "This layout has no emuMMC." : "Game files on the card alone are not offered without the emuMMC that knows about them.") : null,
      items: itemsOf(cat),
      more: { count: isGames ? Math.max(0, scenario.games.length - listed) : 0, bytes: isGames ? sum([...scenario.games].sort((a, b) => b[2] - a[2]).slice(12).map((g) => g[2])) : 0 },
      details,
    };
  });

  const layouts: RustCloneLayout[] = layoutIds.map((id) => {
    const calc = calcs[id];
    const text = LAYOUT_TEXT[id];
    const available = id === "C" || scenario.emummc !== null;
    const carries = [...calc.eff].map((c) => (c === "emummc" ? "The emuMMC: the firmware, its games and saves" : LABEL[c]));
    const does: string[] = ["The console's own internal storage (it is never copied)"];
    for (const cat of ALL) {
      if (calc.eff.has(cat) || !present(scenario, cat)) continue;
      const why = !carriedBy(scenario, cat).includes(id) ? "not part of this layout" : keep && keep.has(cat) ? "needs something that is left out" : "left out";
      does.push(`${LABEL[cat]} (${why})`);
    }
    for (const path of skipFolders) does.push(`The folder ${path} (left out)`);
    if (skipGames.length > 0 && calc.eff.has("games_on_card")) does.push(`${skipGames.length} game(s) on the memory card (left out)`);
    const warnings: string[] = [];
    if (id === "C" && scenario.emummc) warnings.push("The emuMMC is not carried: entries in Hekate and Atmosphere that start it will not find one on a card made with C.", "Game files do not show up without the storage that registered them: use this layout for files, not to move games.");
    if (id === "B" && scenario.emummc) warnings.push("Your emuMMC is a partition; this layout writes it as files (boot0, boot1 and NAND parts).", `The NAND is stored in ${Math.ceil((scenario.emummc.bytes * 1.002) / 4_000_000_000)} part(s) no larger than 4 GB (the FAT32 file limit).`);
    return {
      id,
      name: text.name,
      label: text.label,
      plain_summary: text.summary,
      available,
      unavailable_reason: available ? null : "This card has no emuMMC to copy.",
      recommended: id === recommended,
      carries,
      does_not_carry: does,
      fit: {
        needed_bytes: calc.needed,
        free_bytes: calc.free,
        over_by_bytes: calc.over,
        fits: calc.fits,
        reason: calc.reason,
        minimum_needed_bytes: calc.minimum,
      },
      warnings,
      deselect_to_fit: suggest(scenario, calc, skipFolders, skipGames),
    };
  });

  const keepIds = ALL.filter((c) => view.eff.has(c));
  return {
    version: 1,
    source: {
      kind: "card",
      label: source.label,
      size_bytes: source.sizeBytes,
      is_main_card: scenario.isMain,
      has_emummc: scenario.emummc !== null,
      emummc: scenario.emummc ? { kind: "partition", raw_partition_bytes: scenario.emummc.bytes, system_software: scenario.emummc.system } : null,
      used_bytes: sum(ALL.filter((c) => c !== "emummc").map((c) => totalOf(scenario, c))),
      files: sum(Object.values(scenario.files).map((n) => n ?? 0)),
    },
    destination: { kind: destKind, label: destLabel, size_bytes: capacity, note: destKind === "card" ? "Everything on this card would be erased." : null },
    layouts,
    categories,
    selection: { layout: chosen, viewed_layout: viewed, keep: keepIds, skip_games: skipGames, skip_folders: skipFolders },
    deselect_to_fit: suggest(scenario, view, skipFolders, skipGames),
    executable,
    refusals,
    warnings: [],
    notes: ["A clone works in the same console only: the games on the memory card and the emuMMC are tied to that console's own keys. The console's internal storage is never copied.", ...(scenario.isMain ? ["The source is the main card: it is only read, never written."] : [])],
    plan_hash: `${Math.abs(hash(JSON.stringify([request, view.needed]))).toString(16).padStart(16, "0").slice(0, 16)}`,
  };
}

function hash(text: string): number {
  let h = 0;
  for (let i = 0; i < text.length; i += 1) h = (Math.imul(31, h) + text.charCodeAt(i)) | 0;
  return h;
}
