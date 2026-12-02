// ./src/views/boot/bootModel.test.ts
import { describe, expect, it } from "vitest";
import { t } from "../../i18n";
import type { BootEntry, BootNote, BootStatus } from "../../api/bootTypes";
import { createBootMock } from "../../api/mockBoot";
import { WAIT_CHOICES, confirmLabel, heroOf, hasProblem, needsLook, rowPill } from "./bootModel";

const status = (emummc = true, card = "SWITCHTEST"): BootStatus => createBootMock(() => emummc).status(`card:${card}`, true, false);
const entry = (s: BootStatus, name: string): BootEntry => s.entries.find((e) => e.name === name) as BootEntry;
const note = (over: Partial<BootNote>): BootNote => ({ code: "x", severity: "problem", what_happened: "a", still_safe: "b", what_to_do: "c", ...over });

describe("the sentence at the top", () => {
  it("says which entry starts by itself when all is well", () => {
    const hero = heroOf(status(), true);
    expect(hero.mood).toBe("current");
    expect(hero.title).toContain("CFW - emuMMC");
  });

  it("asks for a look when an entry cannot start (an emuMMC entry on a card with no emuMMC)", () => {
    const hero = heroOf(status(false), true);
    expect(hero.mood).toBe("attention");
    expect(hero.title).toBe(t("boot.hero.look", { count: 1 }));
    expect(hero.action).toBeNull();
  });

  it("is calm for a card with no Hekate: an explanation and a way to Homebrew, no error", () => {
    const hero = heroOf(status(true, "NEWCARD"), true);
    expect(hero.mood).toBe("neutral");
    expect(hero.title).toBe(t("boot.hero.noHekate"));
    expect(hero.action).toBe("homebrew");
    expect(hero.detail).toContain("Hekate");
  });

  it("offers Add as the one button only when the menu has no entries and the card may change", () => {
    const empty = { ...status(), state: "no_entries" as const, entries: [], default: null, explain: note({ severity: "note", what_happened: "No entries.", what_to_do: "Add one." }) };
    expect(heroOf(empty, true).action).toBe("add");
    expect(heroOf(empty, false).action).toBeNull();
  });

  it("says the menu waits when nothing starts by itself", () => {
    const s = { ...status(), default: null };
    expect(heroOf(s, true).title).toBe(t("boot.hero.waits"));
  });
});

describe("rows and findings", () => {
  it("marks the default, a broken entry and takes care with the original firmware", () => {
    const s = status();
    expect(rowPill(entry(s, "CFW - emuMMC"))).toEqual({ tone: "good", text: t("boot.pill.default") });
    expect(rowPill(entry(s, "CFW - SysNAND"))).toBeNull();
    expect(rowPill(entry(s, "Stock - original firmware"))).toBeNull();
    const broken = entry(status(false), "CFW - emuMMC");
    expect(hasProblem(broken)).toBe(true);
    expect(rowPill(broken)).toEqual({ tone: "danger", text: t("boot.pill.problem") });
  });

  it("lists only what needs a look: no notes, and not the fuse warning that sits on its own row", () => {
    expect(needsLook(status())).toEqual([]);
    const looks = needsLook(status(false));
    expect(looks.map((n) => n.code)).toEqual(["emummc_missing"]);
    const s = status();
    s.problems = [note({ severity: "note", code: "name_twice" }), note({ severity: "warning", code: "menu_hidden" })];
    expect(needsLook(s).map((n) => n.code)).toEqual(["menu_hidden"]);
  });
});

describe("the confirm button names its act and its object", () => {
  const nameOf = (id: string) => id.split("#")[2];
  it("never says Do it", () => {
    const id = "bootloader/hekate_ipl.ini#0#CFW - SysNAND";
    const labels = [
      confirmLabel({ action: "add", template: "sysnand" }, nameOf),
      confirmLabel({ action: "add", template: "stock", name: "Look at stock" }, nameOf),
      confirmLabel({ action: "rename", entry: id, name: "Update" }, nameOf),
      confirmLabel({ action: "move_up", entry: id }, nameOf),
      confirmLabel({ action: "set_default", entry: id }, nameOf),
      confirmLabel({ action: "clear_default" }, nameOf),
      confirmLabel({ action: "wait", seconds: 1 }, nameOf),
      confirmLabel({ action: "wait", seconds: 5 }, nameOf),
      confirmLabel({ action: "remove", entry: id }, nameOf),
    ];
    expect(labels).toEqual(["Add CFW - SysNAND", "Add Look at stock", "Rename it to Update", "Move CFW - SysNAND", "Start CFW - SysNAND by itself", "Start none by itself", "Wait 1 second", "Wait 5 seconds", "Remove CFW - SysNAND"]);
  });

  it("offers waiting times from 1 to 20 seconds, never 0 (which would hide the menu)", () => {
    expect(WAIT_CHOICES[0]).toBe(1);
    expect(WAIT_CHOICES.at(-1)).toBe(20);
    expect(WAIT_CHOICES).not.toContain(0);
  });
});
