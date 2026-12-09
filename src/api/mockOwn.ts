// ./src/api/mockOwn.ts
/**
 * The "Your own files" engine for the browser preview and the tests: a small fake folder of the person's own files set against whatever card is
 * chosen, with the same JSON the Rust engine returns (`own_files_status`, `own_files_plan`, `own_files_apply`, `own_files_undo`, `own_files_save_plan`,
 * `own_files_save`). The first card has some of the files already, one that differs and one that is missing; every other card has none. An apply
 * puts the files on the mock card and an undo takes them off again, so the screens can be walked end to end without a card.
 */
import type { CareUndoView } from "./careTypes";
import type { OwnApplyView, OwnCounts, OwnFileRow, OwnFilesView, OwnGroup, OwnKind, OwnLeftOut, OwnSaveView, OwnState } from "./ownTypes";

interface LibFile {
  rel: string;
  path: string;
  kind: OwnKind;
  size: number;
}

const FOLDER = "/home/demo/Custom_stuff";

const LIBRARY: LibFile[] = [
  { rel: "Themes/ThemezerNX/Home Menu - Tanjiro.nxtheme", path: "themes/ThemezerNX/Home Menu - Tanjiro.nxtheme", kind: "theme", size: 157_508 },
  { rel: "Themes/ThemezerNX/Lock Screen - Kamado Brothers.nxtheme", path: "themes/ThemezerNX/Lock Screen - Kamado Brothers.nxtheme", kind: "theme", size: 312_990 },
  { rel: "Themes/ThemezerNX/All Apps - Nezuko.nxtheme", path: "themes/ThemezerNX/All Apps - Nezuko.nxtheme", kind: "theme", size: 220_788 },
  { rel: "Themes/Downloads/Pokemon Violet/0.nxtheme", path: "themes/Downloads/Pokemon Violet/0.nxtheme", kind: "theme", size: 720_150 },
  { rel: "scripts/SystemRestoreV3.te", path: "scripts/SystemRestoreV3.te", kind: "script", size: 6_035 },
  { rel: "scripts/Dump_saves.te", path: "scripts/Dump_saves.te", kind: "script", size: 748 },
  { rel: "bootloader/bootlogo.bmp", path: "bootloader/bootlogo.bmp", kind: "boot_picture", size: 3_686_454 },
  { rel: "bootloader/res/background.bmp", path: "bootloader/res/background.bmp", kind: "boot_picture", size: 3_686_454 },
  { rel: "switch/appstore/.appstore.nro.star", path: "switch/appstore/.appstore.nro.star", kind: "other", size: 0 },
];

const LEFT_OUT: OwnLeftOut[] = [
  {
    path: "bootloader/hekate_ipl.ini",
    code: "boot_menu",
    what_happened: "bootloader/hekate_ipl.ini is the boot menu's own file, which the Boot menu screen changes.",
    still_safe: "Nothing was changed on your card, and the file in your folder is untouched.",
    what_to_do: "change the boot menu on the Boot menu screen",
  },
];

/** What a card had before anything was put on it: the first six files are there, the seventh is there with other bytes. */
const FIRST_CARD = "SWITCHTEST";
const EXTRAS_ON_CARD = ["themes/ThemezerNX/Smash Bros Home Menu.nxtheme", "themes/ThemezerNX/Smash Bros Lock Screen.nxtheme"];

interface CardState {
  same: Set<string>;
  different: Set<string>;
}

interface Saved {
  hash: string;
  card: string;
  replace: boolean;
}

interface Run {
  run: string;
  hash: string;
  card: string;
  added: string[];
  replaced: string[];
}

const sizeOf = (path: string) => LIBRARY.find((f) => f.path === path)?.size ?? 0;

export function createOwnMock() {
  const cards = new Map<string, CardState>();
  const plans = new Map<string, Saved>();
  const runs: Run[] = [];
  let folderSaved = new Set<string>();
  let counter = 0;

  const label = (cardRef: string) => cardRef.replace(/^card:/, "");
  const stateOf = (name: string): CardState => {
    let found = cards.get(name);
    if (!found) {
      found = name === FIRST_CARD ? { same: new Set(LIBRARY.slice(0, 6).map((f) => f.path)), different: new Set([LIBRARY[6].path]) } : { same: new Set(), different: new Set() };
      cards.set(name, found);
    }
    return found;
  };
  const stateFor = (card: CardState, path: string): OwnState => (card.same.has(path) ? "same" : card.different.has(path) ? "different" : "missing");

  const view = (cardRef: string, writable: boolean, isMain: boolean, replace: boolean, plan: boolean): OwnFilesView => {
    const name = label(cardRef);
    const card = stateOf(name);
    const rows: OwnFileRow[] = LIBRARY.map((f) => {
      const state = stateFor(card, f.path);
      return { path: f.path, rel: f.rel, kind: f.kind, size: f.size, state, will_put: state === "missing" || (state === "different" && replace) };
    });
    const count = (state: OwnState) => rows.filter((r) => r.state === state).length;
    const willPut = rows.filter((r) => r.will_put);
    const counts: OwnCounts = {
      total: rows.length,
      same: count("same"),
      missing: count("missing"),
      different: count("different"),
      left_out: LEFT_OUT.length,
      will_put: willPut.length,
      replaces: willPut.filter((r) => r.state === "different").length,
      kept: replace ? 0 : count("different"),
    };
    const groups: OwnGroup[] = [];
    for (const r of rows) {
      let g = groups.find((x) => x.kind === r.kind);
      if (!g) groups.push((g = { kind: r.kind, total: 0, same: 0, missing: 0, different: 0 }));
      g.total += 1;
      g[r.state] += 1;
    }
    const files = (n: number) => (n === 1 ? "1 file" : `${n} files`);
    let sentence: string;
    if (counts.will_put === 0) sentence = counts.kept > 0 ? `${counts.same} of your ${files(counts.total)} are already on this card; ${files(counts.kept)} on the card differ from yours and are kept as they are.` : `All ${files(counts.total)} are already on this card.`;
    else {
      sentence = `This puts ${files(counts.will_put)} on the card${counts.replaces > 0 ? ` (${counts.replaces} ${counts.replaces === 1 ? "replaces" : "replace"} a different file, saved first)` : ""}.`;
      if (counts.same > 0) sentence += ` ${files(counts.same)} already there.`;
      if (counts.kept > 0 && !replace) sentence += ` ${files(counts.kept)} on the card differ from yours and are kept.`;
    }
    let hash = "";
    if (plan && writable && counts.will_put > 0) {
      hash = `own-mock-${(counter += 1)}`;
      plans.set(hash, { hash, card: name, replace });
    }
    return {
      card: cardRef,
      is_main: isMain,
      writable,
      writable_reason: writable ? null : isMain ? "main_card" : "not_a_switch_card",
      folder: FOLDER,
      folder_exists: true,
      plan_hash: hash,
      executable: hash !== "",
      replace_different: replace,
      sentence,
      undo: "Undo puts every replaced file back exactly as it was and removes every file this added.",
      counts,
      groups: groups.sort((a, b) => a.kind.localeCompare(b.kind)),
      files: rows,
      left_out: LEFT_OUT,
      bytes_new: willPut.reduce((sum, r) => sum + r.size, 0),
    };
  };

  const saveView = (cardRef: string, added: string[]): OwnSaveView => {
    const files = EXTRAS_ON_CARD.map((path) => ({ path, rel: path.replace(/^themes\//, "Themes/"), kind: "theme" as OwnKind, size: 214_000, state: (folderSaved.has(path) ? "same" : "missing") as OwnState }));
    const fresh = files.filter((f) => f.state === "missing").length;
    return {
      card: cardRef,
      folder: FOLDER,
      plan_hash: fresh > 0 ? "ownsave-mock" : "",
      executable: fresh > 0,
      sentence: added.length > 0 ? `Done. ${added.length} files were added to your folder.` : fresh > 0 ? `This adds ${fresh} files from the card to your folder. Nothing on the card changes, and nothing in your folder is replaced.` : "Everything of yours on this card is already in your folder.",
      new: fresh,
      same: files.length - fresh,
      different: 0,
      files,
      added,
    };
  };

  return {
    status: (cardRef: string, writable: boolean, isMain: boolean) => view(cardRef, writable, isMain, false, false),
    plan: (cardRef: string, replace: boolean) => view(cardRef, true, false, replace, true),
    apply(cardRef: string, hash: string): OwnApplyView {
      const saved = plans.get(hash);
      if (!saved || saved.card !== label(cardRef)) throw new Error("no such plan");
      const card = stateOf(saved.card);
      const added: string[] = [];
      const replaced: string[] = [];
      for (const f of LIBRARY) {
        if (!card.same.has(f.path) && !card.different.has(f.path)) {
          card.same.add(f.path);
          added.push(f.path);
        } else if (card.different.has(f.path) && saved.replace) {
          card.different.delete(f.path);
          card.same.add(f.path);
          replaced.push(f.path);
        }
      }
      const run = `own-run-${(counter += 1)}`;
      runs.push({ run, hash, card: saved.card, added, replaced });
      const put = [...added, ...replaced];
      return {
        plan_hash: hash,
        card: cardRef,
        undo_id: run,
        run,
        resumed: false,
        files_written: put.length,
        bytes_written: put.reduce((sum, p) => sum + sizeOf(p), 0),
        verified: { ok: true, checked: put.length, files: put.map((path) => ({ path, expected_sha256: "00", found_sha256: "00", same: true })) },
        summary: `Done. ${put.length === 1 ? "1 file was" : `${put.length} files were`} put on the card and read back exactly as planned.`,
      };
    },
    owns: (run: string) => runs.some((r) => r.run === run),
    undo(cardRef: string, run: string): CareUndoView {
      const found = runs.find((r) => r.run === run && r.card === label(cardRef));
      if (!found) throw new Error("no such run");
      const card = stateOf(found.card);
      for (const path of found.added) card.same.delete(path);
      for (const path of found.replaced) {
        card.same.delete(path);
        card.different.add(path);
      }
      runs.splice(runs.indexOf(found), 1);
      return { run, card: cardRef, state: "undone", files_restored: found.replaced.length, files_removed: found.added.length, themes_switched_on: 0, summary: "Your card is back as it was." };
    },
    undoable: (cardRef: string) => runs.filter((r) => r.card === label(cardRef)).map((r) => ({ run: r.run, hash: r.hash, files: r.added.length + r.replaced.length })),
    savePlan: (cardRef: string) => saveView(cardRef, []),
    save(cardRef: string): OwnSaveView {
      const added = EXTRAS_ON_CARD.filter((p) => !folderSaved.has(p));
      folderSaved = new Set([...folderSaved, ...added]);
      return saveView(cardRef, added);
    },
  };
}
