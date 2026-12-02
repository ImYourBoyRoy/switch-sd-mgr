// ./src/api/mockBoot.ts
/**
 * Made-up boot menus for the mock engine (`?mock=1`, tests, the browser preview): one menu per card in the engine's own JSON shape, and a small copy of
 * the engine's rules (an emuMMC entry needs an emuMMC, the original firmware is never the default, the last entry stays, a waiting time of 0 is refused,
 * the default follows its own entry). The real engine does all of this on the card's file; this is only what the screens are shown and tested against.
 */
import type { BootApplyView, BootChange, BootEntry, BootKind, BootMenuStatus, BootNote, BootPlan, BootStatus, BootTemplate, BootUndoView } from "./bootTypes";

const MAIN_INI = "bootloader/hekate_ipl.ini";
const FUSE =
  "Starting the original system software after an update you may want to roll back can burn fuses, and burnt fuses cannot be undone. Never make this the entry that starts by itself.";
export const MOCK_ICONS = ["bootloader/res/icon_payload.bmp", "bootloader/res/icon_switch.bmp"];

const KIND_WORDS: Record<BootKind, string> = {
  emummc_cfw: "emuMMC with custom firmware",
  sysnand_cfw: "SysNAND with custom firmware",
  stock: "Original firmware (stock)",
  payload: "Starts a program (payload)",
  other: "Another way to start",
};

const EXPLAIN: Record<BootKind, string> = {
  emummc_cfw: "Starts the console from the copy of its system software kept on this memory card (the emuMMC), with Atmosphere.",
  sysnand_cfw: "Starts the console from its own built-in storage (SysNAND) with Atmosphere. Use it to update the console's own software.",
  stock: "Starts the original system software with no custom firmware. After an update you may want to roll back this can burn fuses.",
  payload: "Runs the program bootloader/payloads/tools.bin.",
  other: "A start-up option this app keeps exactly as it is.",
};

interface MockEntry {
  name: string;
  caption: string | null;
  kind: BootKind;
  icon: string | null;
  list: "main" | "ini_folder";
  /** A file the entry needs that the card does not have (a made-up problem for the preview). */
  missing?: string;
}

interface MockMenu {
  entries: MockEntry[];
  defaultName: string | null;
  wait: number;
}

const note = (code: string, severity: BootNote["severity"], what: string, safe: string, todo: string, entry?: string): BootNote => ({ code, severity, what_happened: what, still_safe: safe, what_to_do: todo, ...(entry ? { entry } : {}) });
const refusal = (code: string, what: string, todo: string) => note(code, "problem", what, "Nothing was changed on your card.", todo);

function initialMenu(): MockMenu {
  return {
    entries: [
      { name: "CFW - emuMMC", caption: "My games, on the memory card", kind: "emummc_cfw", icon: MOCK_ICONS[1], list: "main" },
      { name: "CFW - SysNAND", caption: "The console's own storage: back it up first", kind: "sysnand_cfw", icon: MOCK_ICONS[0], list: "main" },
      { name: "Stock - original firmware", caption: null, kind: "stock", icon: null, list: "main" },
      { name: "Hekate tools", caption: null, kind: "payload", icon: null, list: "ini_folder" },
    ],
    defaultName: "CFW - emuMMC",
    wait: 3,
  };
}

const clone = (m: MockMenu): MockMenu => ({ entries: m.entries.map((e) => ({ ...e })), defaultName: m.defaultName, wait: m.wait });
const idOf = (e: MockEntry) => `${e.list === "main" ? MAIN_INI : "bootloader/ini/more.ini"}#0#${e.name}`;
const ordered = (m: MockMenu) => [...m.entries.filter((e) => e.list === "main"), ...m.entries.filter((e) => e.list === "ini_folder")];

function templates(emummc: boolean, hekate: boolean): BootTemplate[] {
  const gone = (code: string, what: string, todo: string): BootNote => refusal(code, what, todo);
  const base: Array<Omit<BootTemplate, "available" | "why_not">> = [
    { id: "emummc", name: "CFW - emuMMC", kind: "emummc_cfw", words: "Start the console from the emuMMC kept on this memory card, with Atmosphere. The everyday way to play and to try things safely.", warning: null, can_be_default: true, keys: ["pkg3=atmosphere/package3", "atmosphere=1", "emummcforce=1"] },
    { id: "sysnand", name: "CFW - SysNAND", kind: "sysnand_cfw", words: "Start the console from its own built-in storage with Atmosphere. Choose this to update the console's own software.", warning: null, can_be_default: true, keys: ["pkg3=atmosphere/package3", "atmosphere=1", "emummc_force_disable=1"] },
    { id: "stock", name: "Stock - original firmware", kind: "stock", words: "Start the original system software with nothing added.", warning: FUSE, can_be_default: false, keys: ["stock=1", "emummc_force_disable=1"] },
  ];
  return base.map((tpl) => {
    const why = !hekate
      ? gone("no_hekate", "This card has no Hekate (its start-up menu), so there is no menu to change.", "Put Hekate on the card first (Homebrew, then Make current), then come back here.")
      : tpl.id === "emummc" && !emummc
        ? gone("no_emummc", "This card has no emuMMC (a copy of the console's system software kept on the card).", "Set up an emuMMC first, or add the SysNAND entry to start the console's own storage instead.")
        : null;
    return { ...tpl, available: why === null, why_not: why };
  });
}

function problemsOf(e: MockEntry, emummc: boolean): BootNote[] {
  const id = idOf(e);
  const out: BootNote[] = [];
  if (e.kind === "emummc_cfw" && !emummc) out.push(note("emummc_missing", "problem", `"${e.name}" starts the emuMMC, but this card has no emuMMC this app can use.`, "Nothing is changed by looking; if you pick it on the console it will show an error and nothing starts.", "Choose another entry, remove this one, or set up an emuMMC first.", id));
  if (e.kind === "stock") out.push(note("stock_fuses", "warning", `"${e.name}" starts the original system software.`, FUSE, "Use it only to look at the console as it is. Keep your custom firmware entry for everyday use.", id));
  if (e.missing) out.push(note("package3_missing", "problem", `"${e.name}" needs ${e.missing}, and it is not on the card.`, "Nothing is changed by looking; this entry will not start on the console until the file is back.", "Put Atmosphere on the card (Homebrew, then Make current), or remove this entry.", id));
  return out;
}

function statusOf(m: MockMenu, emummc: boolean, hekate: boolean): BootStatus {
  const list = ordered(m);
  const perList = { main: 0, ini_folder: 0 };
  const entries: BootEntry[] = list.map((e) => {
    perList[e.list] += 1;
    const siblings = list.filter((x) => x.list === e.list);
    const at = siblings.indexOf(e);
    const problems = problemsOf(e, emummc);
    return {
      id: idOf(e),
      file: e.list === "main" ? MAIN_INI : "bootloader/ini/more.ini",
      list: e.list,
      position: perList[e.list],
      name: e.name,
      caption: e.caption,
      kind: e.kind,
      kind_words: KIND_WORDS[e.kind],
      explain: EXPLAIN[e.kind],
      is_default: m.defaultName === e.name,
      icon: e.icon,
      files: e.kind === "payload" ? [{ role: "payload", path: "bootloader/payloads/tools.bin", exists: true }] : e.kind === "stock" ? [] : [{ role: "package3", path: "atmosphere/package3", exists: !e.missing }],
      problems,
      can_move_up: at > 0,
      can_move_down: at + 1 < siblings.length,
      can_be_default: e.kind !== "stock" && !problems.some((p) => p.severity === "problem"),
      can_remove: list.length > 1,
    };
  });
  const def = entries.find((e) => e.is_default) ?? null;
  const problems: BootNote[] = [];
  const blocked = entries.filter((e) => e.problems.some((p) => p.severity === "problem")).length;
  const summary = !hekate
    ? "This card has no start-up menu (Hekate) yet."
    : entries.length === 0
      ? "The start-up menu has no entries."
      : `Your start-up menu has ${entries.length} ${entries.length === 1 ? "way" : "ways"} to start the console${def ? `; "${def.name}" starts by itself after ${m.wait} seconds.` : "; none starts by itself, so the menu waits for you."}${blocked > 0 ? ` ${blocked} of them need a look.` : ""}`;
  return {
    state: !hekate ? "no_hekate" : entries.length === 0 ? "no_entries" : "ready",
    summary,
    explain: !hekate ? note("no_hekate", "note", "This card has no Hekate, the program that shows the start-up menu, so there are no boot entries to look at.", "Nothing on this card is changed by looking.", "To start your console from this card with a menu, put Hekate on it first (Homebrew, then Make current).") : null,
    facts: { emummc: emummc ? "partition" : null, emummc_usable: emummc, emummc_enabled: emummc ? true : null, emummc_problem: null, package3: true, atmosphere: "1.12.2" },
    files: hekate ? [{ path: MAIN_INI, bytes: 612, sha256: "15462c0ae3f99c0df065b11caa418d6511f4784e0261f44ce8a69d87a8cb30c1", line_endings: "mixed", readable: true, entries: entries.filter((e) => e.list === "main").length }] : [],
    entries: hekate ? entries : [],
    default: def ? { entry: def.id, name: def.name, position: def.position, list: def.list } : null,
    autoboot: def ? def.position : 0,
    autoboot_list: def?.list === "ini_folder",
    wait_seconds: m.wait,
    wait_is_set: true,
    icons: hekate ? MOCK_ICONS : [],
    templates: templates(emummc, hekate),
    problems,
  };
}

function hashOf(text: string): string {
  let h = 2166136261;
  for (let i = 0; i < text.length; i += 1) {
    h ^= text.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return `boot-${(h >>> 0).toString(16).padStart(8, "0")}${text.length.toString(16).padStart(8, "0")}`;
}

const TEMPLATE_KIND: Record<string, BootKind> = { emummc: "emummc_cfw", sysnand: "sysnand_cfw", stock: "stock" };
const TEMPLATE_NAME: Record<string, string> = { emummc: "CFW - emuMMC", sysnand: "CFW - SysNAND", stock: "Stock - original firmware" };

interface Planned {
  plan: BootPlan;
  next: MockMenu | null;
}

function plan(card: string, m: MockMenu, emummc: boolean, hekate: boolean, change: BootChange): Planned {
  const next = clone(m);
  const sentence: { text: string } = { text: "" };
  const changes: BootPlan["changes"] = [];
  const warnings: BootNote[] = [];
  const refusals: BootNote[] = [];
  let nothing = false;
  let lines = { kept: 18, removed: 0, added: 0 };
  const byId = (id: string) => next.entries.find((e) => idOf(e) === id);
  const finish = (): Planned => {
    const executable = refusals.length === 0 && !nothing;
    const after = executable ? statusOf(next, emummc, hekate).entries : [];
    const body: BootPlan = {
      card,
      plan_hash: executable ? hashOf(JSON.stringify([card, change, m])) : "",
      executable,
      undo: "Undo puts the menu file back exactly as it is now, byte for byte.",
      sentence: nothing ? "Nothing to change: the menu already is that way." : sentence.text,
      changes,
      files: executable ? [{ path: MAIN_INI, old: { sha256: "15462c0a", size: 612 }, new: { sha256: hashOf(JSON.stringify(next)).slice(5), size: 640 }, lines }] : [],
      entries_after: after.map((e) => ({ position: e.position, name: e.name, kind_words: e.kind_words, is_default: e.is_default })),
      warnings,
      refusals,
      nothing_to_do: nothing,
      kept: executable ? `Everything else stays exactly as it is: ${lines.kept} of the ${lines.kept + lines.removed} lines already in the file are not touched, including your other entries, settings and comments.` : "",
    };
    return { plan: body, next: executable ? next : null };
  };
  if (!hekate) {
    refusals.push(refusal("no_hekate", "This card has no Hekate (its start-up menu), so there is no menu to change.", "Put Hekate on the card first (Homebrew, then Make current), then come back here."));
    return finish();
  }
  const gone = (id: string) => refusals.push(refusal("no_such_entry", `There is no entry called "${id}" in the menu any more.`, "Look at the menu again and pick an entry from the list."));
  switch (change.action) {
    case "add": {
      if (!["emummc", "sysnand", "stock"].includes(change.template)) {
        refusals.push(refusal("bad_template", `"${change.template}" is not one of the ways to start the console this app knows.`, "Use emummc, sysnand or stock."));
        break;
      }
      if (change.template === "emummc" && !emummc) {
        refusals.push(refusal("no_emummc", "This card has no emuMMC (a copy of the console's system software kept on the card).", "Set up an emuMMC first, or add the SysNAND entry to start the console's own storage instead."));
        break;
      }
      if (change.template === "stock" && change.make_default) {
        refusals.push(refusal("stock_not_default", "The original firmware entry can never be the one that starts by itself.", "Add it without the default, or make a custom firmware entry the default."));
        break;
      }
      const names = next.entries.map((e) => e.name);
      let name = (change.name ?? "").trim();
      if (!name) {
        name = TEMPLATE_NAME[change.template];
        for (let n = 2; names.includes(name); n += 1) name = `${TEMPLATE_NAME[change.template]} ${n}`;
      }
      if (name.length > 40 || /[[\]{}]/.test(name)) {
        refusals.push(refusal(name.length > 40 ? "name_long" : "name_chars", name.length > 40 ? "The name is longer than 40 characters." : "The name has a character the menu file cannot hold.", name.length > 40 ? "Use fewer words." : "Use letters, numbers, spaces and simple punctuation (no square or curly brackets)."));
        break;
      }
      if (names.includes(name) || name === "config") {
        refusals.push(refusal("name_taken", `There is already an entry called "${name}".`, "Pick a different name."));
        break;
      }
      next.entries.splice(next.entries.filter((e) => e.list === "main").length, 0, { name, caption: change.caption?.trim() || null, kind: TEMPLATE_KIND[change.template], icon: change.icon ?? null, list: "main" });
      changes.push({ kind: "add", text: `Add "${name}" at the end of the menu` });
      sentence.text = `Add "${name}" to your start-up menu.`;
      lines = { kept: 18, removed: 0, added: 4 + (change.caption ? 2 : 1) };
      if (change.template === "stock") warnings.push(note("stock_fuses", "warning", "The original firmware entry can burn fuses.", FUSE, "Do not make it the entry that starts by itself, and use it only when you know you need it."));
      if (change.make_default) {
        next.defaultName = name;
        changes.push({ kind: "default", text: `"${name}" will start by itself` });
        sentence.text += " It will start by itself.";
        lines = { ...lines, removed: lines.removed + 1, added: lines.added + 1 };
      }
      break;
    }
    case "rename": {
      const e = byId(change.entry);
      if (!e) return (gone(change.entry), finish());
      const wanted = change.name.trim();
      if (!wanted) refusals.push(refusal("name_empty", "The name is empty.", "Type a few words."));
      else if (wanted === e.name) nothing = true;
      else if (next.entries.some((x) => x.name === wanted) || wanted === "config") refusals.push(refusal("name_taken", `There is already an entry called "${wanted}".`, "Pick a different name."));
      else {
        const was = e.name;
        if (next.defaultName === was) next.defaultName = wanted;
        e.name = wanted;
        changes.push({ kind: "rename", text: `Rename "${was}" to "${wanted}"` });
        sentence.text = `Rename "${was}" to "${wanted}".`;
        lines = { kept: 17, removed: 1, added: 1 };
      }
      break;
    }
    case "caption": {
      const e = byId(change.entry);
      if (!e) return (gone(change.entry), finish());
      const wanted = change.caption?.trim() || null;
      if (wanted === e.caption) nothing = true;
      else {
        e.caption = wanted;
        changes.push({ kind: "caption", text: wanted ? `Show "${wanted}" above "${e.name}"` : `Remove the note above "${e.name}"` });
        sentence.text = wanted ? `Change the note shown above "${e.name}".` : `Remove the note shown above "${e.name}".`;
        lines = { kept: 17, removed: 1, added: wanted ? 1 : 0 };
      }
      break;
    }
    case "move_up":
    case "move_down": {
      const e = byId(change.entry);
      if (!e) return (gone(change.entry), finish());
      const up = change.action === "move_up";
      const siblings = next.entries.filter((x) => x.list === e.list);
      const at = siblings.indexOf(e);
      const other = siblings[up ? at - 1 : at + 1];
      if (!other) {
        refusals.push(refusal(up ? "already_first" : "already_last", `"${e.name}" is already ${up ? "first" : "last"} in its list.`, "Pick another entry to move."));
        break;
      }
      const a = next.entries.indexOf(e);
      const b = next.entries.indexOf(other);
      [next.entries[a], next.entries[b]] = [next.entries[b], next.entries[a]];
      changes.push({ kind: "move", text: `Move "${e.name}" one place ${up ? "up" : "down"}` });
      sentence.text = `Move "${e.name}" one place ${up ? "up" : "down"} in your menu.`;
      lines = { kept: 16, removed: 1, added: 1 };
      break;
    }
    case "set_default": {
      const e = byId(change.entry);
      if (!e) return (gone(change.entry), finish());
      if (e.kind === "stock") refusals.push(refusal("stock_not_default", `"${e.name}" is the original firmware entry, and it can never be the one that starts by itself.`, "Pick a custom firmware entry to start by itself."));
      else if (problemsOf(e, emummc).some((p) => p.severity === "problem")) refusals.push(refusal("entry_not_ready", `"${e.name}" cannot start right now: ${problemsOf(e, emummc)[0].what_happened}`, "Fix that first, or pick another entry."));
      else if (next.defaultName === e.name) nothing = true;
      else {
        next.defaultName = e.name;
        changes.push({ kind: "default", text: `"${e.name}" will start by itself` });
        sentence.text = `Make "${e.name}" start by itself.`;
        lines = { kept: 17, removed: 1, added: 1 };
      }
      break;
    }
    case "clear_default":
      if (next.defaultName === null) nothing = true;
      else {
        next.defaultName = null;
        changes.push({ kind: "default", text: "No entry will start by itself; the menu waits for you" });
        sentence.text = "Stop any entry starting by itself.";
        lines = { kept: 17, removed: 1, added: 1 };
      }
      break;
    case "wait":
      if (change.seconds < 1 || change.seconds > 20) refusals.push(refusal("bad_wait", change.seconds === 0 ? "A waiting time of 0 would hide the menu, and then you could never choose an entry." : `${change.seconds} seconds is longer than the menu allows (20 at most).`, "Pick a number from 1 to 20."));
      else if (change.seconds === next.wait) nothing = true;
      else {
        changes.push({ kind: "wait", text: `The menu waits ${change.seconds} second${change.seconds === 1 ? "" : "s"} for you (it waited ${next.wait})` });
        sentence.text = `Make the menu wait ${change.seconds} second${change.seconds === 1 ? "" : "s"} before it starts the default.`;
        next.wait = change.seconds;
        lines = { kept: 17, removed: 1, added: 1 };
      }
      break;
    case "icon": {
      const e = byId(change.entry);
      if (!e) return (gone(change.entry), finish());
      const wanted = change.icon?.trim() || null;
      if (wanted && !MOCK_ICONS.includes(wanted)) refusals.push(refusal("icon_missing", `${wanted} is not one of the pictures in the card's bootloader/res folder.`, "Pick one of the pictures the card has."));
      else if (wanted === e.icon) nothing = true;
      else {
        e.icon = wanted;
        changes.push({ kind: "icon", text: wanted ? `"${e.name}" will show the picture ${wanted}` : `"${e.name}" will show the plain picture` });
        sentence.text = wanted ? `Change the picture of "${e.name}".` : `Remove the picture of "${e.name}".`;
        lines = { kept: 17, removed: 1, added: wanted ? 1 : 0 };
      }
      break;
    }
    case "remove": {
      const e = byId(change.entry);
      if (!e) return (gone(change.entry), finish());
      if (next.entries.length <= 1) {
        refusals.push(refusal("last_entry", `"${e.name}" is the only entry in the menu, and a menu with nothing in it cannot start the console.`, "Add another way to start the console first, then remove this one."));
        break;
      }
      next.entries = next.entries.filter((x) => x !== e);
      changes.push({ kind: "remove", text: `Remove "${e.name}" from the menu (its lines go with it)` });
      sentence.text = `Remove "${e.name}" from your start-up menu.`;
      lines = { kept: 18 - 4, removed: 4 + (e.caption ? 1 : 0), added: 0 };
      if (next.defaultName === e.name) {
        next.defaultName = null;
        warnings.push(note("default_removed", "warning", `"${e.name}" was the entry that starts by itself.`, "Undo puts the entry and the setting back exactly.", "After this, no entry starts by itself and the menu waits for you; pick a new one if you want."));
        lines = { ...lines, removed: lines.removed + 1, added: 1 };
      }
      break;
    }
  }
  return finish();
}

interface MockRun {
  run: string;
  hash: string;
  before: MockMenu;
}

/** The boot menus of the mock cards. `emummc` says whether the mock cards have an emuMMC (so the first entry works). */
export function createBootMock(emummc: () => boolean) {
  const menus = new Map<string, MockMenu>();
  const runs = new Map<string, MockRun[]>();
  const plans = new Map<string, { next: MockMenu; card: string }>();
  const menuOf = (label: string) => {
    let m = menus.get(label);
    if (!m) {
      m = initialMenu();
      menus.set(label, m);
    }
    return m;
  };
  const labelOf = (card: string) => card.replace(/^card:/, "");
  const hekateOf = (label: string) => label !== "NEWCARD";
  return {
    status(card: string, writable: boolean, isMain: boolean): BootMenuStatus {
      const label = labelOf(card);
      return { card: `card:${label}`, is_main: isMain, writable, writable_reason: isMain ? "main_card" : null, ...statusOf(menuOf(label), emummc(), hekateOf(label)) };
    },
    plan(card: string, change: BootChange): BootPlan {
      const label = labelOf(card);
      const { plan: p, next } = plan(`card:${label}`, menuOf(label), emummc(), hekateOf(label), change);
      if (next && p.plan_hash) plans.set(p.plan_hash, { next, card: label });
      return p;
    },
    apply(card: string, hash: string): BootApplyView {
      const label = labelOf(card);
      const saved = plans.get(hash);
      if (!saved || saved.card !== label) throw new Error("plan_not_found");
      const before = clone(menuOf(label));
      menus.set(label, saved.next);
      const run = `20261201-1200${(runs.get(label)?.length ?? 0) + 10}-${hash.slice(5, 13)}`;
      runs.set(label, [...(runs.get(label) ?? []), { run, hash, before }]);
      plans.delete(hash);
      return {
        plan_hash: hash,
        card: `card:${label}`,
        undo_id: run,
        run,
        resumed: false,
        files_written: 1,
        bytes_written: 640,
        verified: { ok: true, files: [{ path: MAIN_INI, expected_sha256: "aa", found_sha256: "aa", same: true }], lines_kept: 17, lines_changed: 2, unknown_content_preserved: true },
        status: statusOf(saved.next, emummc(), hekateOf(label)),
        summary: "Done. The menu file was read back from the card exactly as planned; 17 lines you did not touch are exactly as they were.",
      };
    },
    undo(card: string, run: string): BootUndoView {
      const label = labelOf(card);
      const list = runs.get(label) ?? [];
      const found = list.find((r) => r.run === run);
      if (!found) throw new Error("run_not_found");
      menus.set(label, found.before);
      runs.set(label, list.filter((r) => r !== found));
      return { run, card: `card:${label}`, state: "undone", files_restored: 1, files_removed: 0, themes_switched_on: 0, summary: "Your card is back as it was: 1 file restored, 0 added files removed, 0 themes switched back on.", status: statusOf(found.before, emummc(), hekateOf(label)) };
    },
    /** The runs of a card that can still be undone (newest last). */
    undoable(card: string): MockRun[] {
      return runs.get(labelOf(card)) ?? [];
    },
  };
}

export type BootMock = ReturnType<typeof createBootMock>;
