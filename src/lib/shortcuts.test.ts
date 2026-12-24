// ./src/lib/shortcuts.test.ts
import { describe, expect, it } from "vitest";
import { t } from "../i18n";
import { TAB_LABELS } from "../utils/pageTitle";
import {
  GO_KEYS,
  SHORTCUTS,
  chordOf,
  describeKeys,
  describeKeysText,
  resolveShortcut,
  shortcutForCommand,
  shortcutsAfter,
} from "./shortcuts";

const key = (
  k: string,
  extra: Partial<Parameters<typeof chordOf>[0]> = {},
) => ({
  key: k,
  ctrlKey: false,
  metaKey: false,
  altKey: false,
  shiftKey: false,
  ...extra,
});

describe("the shortcut registry", () => {
  it("has a second key for every screen, and no two screens share one", () => {
    expect(Object.keys(GO_KEYS).sort()).toEqual(Object.keys(TAB_LABELS).sort());
    expect(new Set(Object.values(GO_KEYS)).size).toBe(
      Object.values(GO_KEYS).length,
    );
  });

  it("never gives one key sequence to two shortcuts, and never makes one sequence the start of another", () => {
    const sequences = SHORTCUTS.map((s) => s.keys.join(" "));
    expect(new Set(sequences).size).toBe(sequences.length);
    for (const a of SHORTCUTS) {
      for (const b of SHORTCUTS) {
        if (a !== b && a.keys.length < b.keys.length)
          expect(
            b.keys.slice(0, a.keys.length).join(" "),
            `${a.id} / ${b.id}`,
          ).not.toBe(a.keys.join(" "));
      }
    }
  });

  it("words every shortcut with a real string", () => {
    for (const shortcut of SHORTCUTS)
      expect(t(shortcut.label), shortcut.id).not.toBe(shortcut.label);
  });

  it('finds a shortcut from its command, and the go-to keys from "g"', () => {
    expect(shortcutForCommand("go.backups")?.keys).toEqual(["g", "k"]);
    expect(shortcutsAfter(["g"])).toHaveLength(Object.keys(GO_KEYS).length);
  });
});

describe("keys", () => {
  it("turns a key press into a chord, and ignores what must not be a shortcut", () => {
    expect(chordOf(key("k", { ctrlKey: true }), false)).toBe("mod+k");
    expect(chordOf(key("k", { metaKey: true }), true)).toBe("mod+k");
    expect(chordOf(key("k", { metaKey: true }), false)).toBeNull();
    expect(chordOf(key("g"), false)).toBe("g");
    expect(chordOf(key("?", { shiftKey: true }), false)).toBe("?");
    expect(chordOf(key("G", { shiftKey: true }), false)).toBeNull();
    expect(chordOf(key("Shift"), false)).toBeNull();
    expect(chordOf(key("e", { altKey: true }), false)).toBeNull();
  });

  it('waits for the second key of "g then ...", and a stray key starts over', () => {
    expect(resolveShortcut([], "g").kind).toBe("pending");
    const run = resolveShortcut(["g"], "b");
    expect(run.kind === "run" && run.shortcut.command).toBe("go.boot");
    expect(resolveShortcut(["g"], "x").kind).toBe("none");
    const again = resolveShortcut(["g"], "?");
    expect(again.kind === "run" && again.shortcut.command).toBe("go.help");
    const help = resolveShortcut([], "?");
    expect(help.kind === "run" && help.shortcut.command).toBe("help.open");
  });

  it("draws key caps for this computer", () => {
    expect(describeKeys(["mod+k"], false)).toEqual([["Ctrl", "K"]]);
    expect(describeKeys(["mod+k"], true)).toEqual([["⌘", "K"]]);
    expect(describeKeysText(["g", "h"], false, "then")).toBe("G then H");
  });
});

describe("the native behaviours' shortcuts", () => {
  it("runs Look again on F5 and on Ctrl+R, and shows F5 as its hint", () => {
    const f5 = resolveShortcut([], "F5");
    expect(f5.kind === "run" && f5.shortcut.command).toBe("page.refresh");
    const r = resolveShortcut([], "mod+r");
    expect(r.kind === "run" && r.shortcut.command).toBe("page.refresh");
    expect(shortcutForCommand("page.refresh")?.keys).toEqual(["F5"]);
  });

  it("only describes the list keys: pressing them in the shortcut layer runs nothing", () => {
    const lists = SHORTCUTS.filter((s) => s.group === "lists");
    expect(lists.map((s) => s.id)).toEqual(["list-open", "list-toggle", "list-all", "list-remove", "list-menu", "list-one", "list-run"]);
    for (const shortcut of lists) expect(shortcut.command, shortcut.id).toBeNull();
    expect(resolveShortcut([], "Delete").kind).toBe("none");
    expect(resolveShortcut([], "mod+a").kind).toBe("none");
  });

  it("draws the list keys as key caps", () => {
    expect(describeKeys([" "], false)).toEqual([["Space"]]);
    expect(describeKeys(["shift+F10"], false)).toEqual([["Shift", "F10"]]);
    expect(describeKeys(["mod+Click"], true)).toEqual([["⌘", "Click"]]);
  });
});
