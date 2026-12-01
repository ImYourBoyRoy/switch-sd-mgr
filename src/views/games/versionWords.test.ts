// ./src/views/games/versionWords.test.ts
/** One version vocabulary for both game drawers: the same part reads the same in My Games and in the Game library. */
import { describe, expect, it } from "vitest";
import { t } from "../../i18n";
import type { GamePart, LibraryPart } from "../../api/types";
import { baseWords, numberWords, partWords, updateTitle, updateWords } from "./versionWords";
import { cardVersionText } from "./libraryModel";

describe("versionWords", () => {
  it("says a game's version as its label, else Original release or Version n", () => {
    expect(baseWords({ version: 0, display: "1.4.7" })).toBe("1.4.7");
    expect(baseWords({ version: 0 })).toBe("Original release");
    expect(baseWords({ version: 3 })).toBe("Version 3");
    expect(baseWords(undefined)).toBe(t("library.none"));
  });

  it("says an update as its label, else Release n, else Version n", () => {
    expect(updateWords({ version: 393216, release: 6, display: "1.0.2" })).toBe("1.0.2");
    expect(updateWords({ version: 393216, release: 6 })).toBe("Release 6");
    expect(updateWords({ version: 7 })).toBe("Version 7");
  });

  it("reads a raw card version the same way for a game and for an update", () => {
    expect(numberWords("base", 0)).toBe("Original release");
    expect(numberWords("base", 65536)).toBe("Version 65536");
    expect(numberWords("update", 393216)).toBe("Release 6");
    expect(numberWords("update", 7)).toBe("Version 7");
    expect(cardVersionText("update", 393216)).toBe("Release 6");
  });

  it("gives the card's drawer and the library's drawer the same words for the same part", () => {
    const cardPart: GamePart = { titleId: "0100aaaa0000a800", kind: "update", version: 393216, release: 6, storage: "card", sizeBytes: 1 };
    const libraryPart: LibraryPart = { titleId: "0100aaaa0000a800", kind: "update", version: 393216, release: 6, shortId: "a800", sizeBytes: 1, label: "x", inLibrary: true, compressed: false, damaged: false, addable: false, selectedByDefault: false };
    expect(partWords(cardPart)).toBe(partWords(libraryPart));
    expect(partWords(cardPart)).toBe("Release 6");
    expect(partWords({ kind: "base", version: 0 })).toBe("Original release");
  });

  it("titles an update's row by its label or its release, never by 'Base' or a bare number", () => {
    expect(updateTitle({ version: 393216, displayVersion: "1.4.7" })).toBe("Update 1.4.7");
    expect(updateTitle({ version: 393216, release: 6 })).toBe("Update, release 6");
    expect(updateTitle({ version: 393216 })).toBe("Update, release 6");
    expect(updateTitle({ version: 5 })).toBe("Update");
  });

  it("no longer has the word 'Base' as a version, and the tags name their object", () => {
    expect(t("library.version.original")).not.toBe("Base");
    expect(t("library.tag.complete")).toBe("Has everything");
    expect(t("library.tag.not_on_card")).toBe("Not on your card");
    expect(t("library.tag.not_on_card")).not.toMatch(/[A-Z]{4,}/);
  });
});
