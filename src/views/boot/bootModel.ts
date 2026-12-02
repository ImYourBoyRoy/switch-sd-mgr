// ./src/views/boot/bootModel.ts
/**
 * The pure side of the Boot menu screen: the sentence at the top, the pills of a row, which findings are listed under "Needs a look", the words on the
 * confirm button of each change and the waiting-time choices. The engine decides everything (what an entry is, what is refused); this only picks words.
 */
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import type { Mood } from "../../components/kit";
import type { PillTone } from "../../components/kit";
import type { BootChange, BootEntry, BootKind, BootNote, BootStatus } from "../../api/bootTypes";

export const KIND_KEY: Record<BootKind, StringKey> = {
  emummc_cfw: "boot.kind.emummc_cfw",
  sysnand_cfw: "boot.kind.sysnand_cfw",
  stock: "boot.kind.stock",
  payload: "boot.kind.payload",
  other: "boot.kind.other",
};

export const KIND_TONE: Record<BootKind, PillTone> = { emummc_cfw: "accent", sysnand_cfw: "accent", stock: "warn", payload: "neutral", other: "neutral" };

/** The seconds a person may pick for the waiting time (the engine refuses 0, which would hide the menu, and anything over 20). */
export const WAIT_CHOICES = Array.from({ length: 20 }, (_, i) => i + 1);

/** Findings that are only information stay out of the "Needs a look" list (the fuse warning is already on the original firmware row). */
export function needsLook(status: BootStatus): BootNote[] {
  const entryNotes = status.entries.flatMap((e) => e.problems);
  return [...status.problems, ...entryNotes].filter((n) => n.severity !== "note" && n.code !== "stock_fuses");
}

export function hasProblem(entry: BootEntry): boolean {
  return entry.problems.some((p) => p.severity === "problem");
}

/** The second pill of a row: it starts by itself, it will not start, or something to take care of; none when there is nothing to say. */
export function rowPill(entry: BootEntry): { tone: PillTone; text: string } | null {
  if (hasProblem(entry)) return { tone: "danger", text: t("boot.pill.problem") };
  if (entry.is_default) return { tone: "good", text: t("boot.pill.default") };
  if (entry.problems.some((p) => p.severity === "warning" && p.code !== "stock_fuses")) return { tone: "warn", text: t("boot.pill.look") };
  return null;
}

export interface BootHero {
  mood: Mood;
  title: string;
  detail: string;
  /** What the one filled button does: show the three ways to add, or open Homebrew for a card with no Hekate. */
  action: "add" | "homebrew" | null;
}

export function heroOf(status: BootStatus, canChange: boolean): BootHero {
  if (status.state === "no_hekate") return { mood: "neutral", title: t("boot.hero.noHekate"), detail: [status.explain?.what_happened, status.explain?.what_to_do].filter(Boolean).join(" "), action: "homebrew" };
  if (status.state === "unreadable") return { mood: "attention", title: t("boot.hero.unreadable"), detail: status.problems[0]?.what_happened ?? status.summary, action: null };
  if (status.state === "no_menu_file" || status.state === "no_entries") return { mood: "neutral", title: t("boot.hero.empty"), detail: [status.explain?.what_happened, status.explain?.what_to_do].filter(Boolean).join(" "), action: canChange ? "add" : null };
  const needing = status.entries.filter(hasProblem).length;
  const serious = status.problems.some((p) => p.severity === "problem");
  if (needing > 0 || serious) return { mood: "attention", title: needing > 0 ? t("boot.hero.look", { count: needing }) : t("boot.hero.lookMenu"), detail: status.summary, action: null };
  if (status.default) return { mood: "current", title: t("boot.hero.default", { name: status.default.name }), detail: status.summary, action: null };
  return { mood: "neutral", title: t("boot.hero.waits"), detail: status.summary, action: null };
}

/** A button that confirms a change names the act and its object ("Remove CFW - SysNAND"), never "Do it". */
export function confirmLabel(change: BootChange, nameOf: (id: string) => string): string {
  switch (change.action) {
    case "add":
      return t("boot.confirm.add", { name: change.name?.trim() || t(`boot.template.${change.template}.name` as StringKey) });
    case "rename":
      return t("boot.confirm.rename", { name: change.name });
    case "caption":
      return change.caption ? t("boot.confirm.caption") : t("boot.confirm.caption.remove");
    case "move_up":
    case "move_down":
      return t("boot.confirm.move", { name: nameOf(change.entry) });
    case "set_default":
      return t("boot.confirm.default", { name: nameOf(change.entry) });
    case "clear_default":
      return t("boot.confirm.noDefault");
    case "wait":
      return t("boot.confirm.wait", { count: change.seconds });
    case "icon":
      return change.icon ? t("boot.confirm.icon", { name: nameOf(change.entry) }) : t("boot.confirm.icon.remove", { name: nameOf(change.entry) });
    case "remove":
      return t("boot.confirm.remove", { name: nameOf(change.entry) });
  }
}

/** The drawer's title and the plan's own heading for a change, before the engine's sentence arrives. */
export function changeTitle(change: BootChange, nameOf: (id: string) => string): string {
  switch (change.action) {
    case "add":
      return t("boot.title.add");
    case "rename":
    case "caption":
    case "icon":
      return t("boot.title.change", { name: nameOf(change.entry) });
    case "move_up":
    case "move_down":
      return t("boot.title.move", { name: nameOf(change.entry) });
    case "set_default":
    case "clear_default":
      return t("boot.title.default");
    case "wait":
      return t("boot.title.wait");
    case "remove":
      return t("boot.title.remove", { name: nameOf(change.entry) });
  }
}

/** The file name of a picture path ("icon_switch.bmp"), for the picture picker. */
export function pictureName(path: string | null): string {
  if (!path) return "";
  return path.split("/").pop() ?? path;
}

/** "5 seconds" or "1 second". */
export function seconds(count: number): string {
  return t("boot.seconds", { count });
}
