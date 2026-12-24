// @vitest-environment jsdom
// ./src/components/kit/kit.test.tsx
import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { t } from "../../i18n";
import type { Plan, SpaceCheck, UiError } from "../../api/types";
import { ART_TONES, COMPLETE, ConfirmDialog, ErrorPanel, FilterMenu, GameArt, GameCard, GameGrid, Modal, PlanReview, SpaceBar, SpaceCheckBar, Stepper, Term, artLetter, artTone, gameStatuses, windowRange } from "./index";
import { buildGames } from "../../api/mockData";

afterEach(cleanup);

/** Every confirm button names its act and object (docs/UX.md 8.3), so a test gives one too. */
const CONFIRM = "Add 2 games";

const basePlan: Plan = {
  id: "p1",
  kind: "add",
  items: [{ gameName: "Garden Friends", what: "The game", sizeBytes: 2_000_000_000 }],
  bytesAdded: 2_000_000_000,
  bytesFreed: 0,
  freeAfterBytes: 10_000_000_000,
  refusals: [],
  warnings: [],
  changesCard: true,
  needsHelper: false,
  details: ["plan add"],
};

describe("windowRange", () => {
  it("renders only the visible rows plus overscan", () => {
    const r = windowRange(1000, 5, 100, 0, 300);
    expect(r.rows).toBe(200);
    expect(r.start).toBe(0);
    expect(r.end).toBe(5 * 4);
    expect(r.total).toBe(20_000);
    const mid = windowRange(1000, 5, 100, 5000, 300);
    expect(mid.first).toBe(49);
    expect(mid.offset).toBe(4900);
    expect(windowRange(3, 5, 100, 0, 300).end).toBe(3);
  });
});

describe("GameGrid", () => {
  it("keeps the page light with 1500 games and still lists real items", () => {
    const base = buildGames();
    const many = Array.from({ length: 1500 }, (_, i) => ({ ...base[i % base.length], id: `g${i}` }));
    render(<GameGrid games={many} mode="grid" favourites={new Set()} onOpen={() => undefined} onToggleFavourite={() => undefined} />);
    const items = screen.getAllByRole("listitem");
    expect(items.length).toBeGreaterThan(5);
    expect(items.length).toBeLessThan(60);
  });

  it("opens a game from the picture and toggles favourites separately", () => {
    const game = buildGames()[0];
    const open = vi.fn();
    const fav = vi.fn();
    render(<GameCard game={game} favourite={false} onOpen={open} onToggleFavourite={fav} />);
    fireEvent.click(screen.getByRole("button", { name: t("games.open", { name: game.name }) }));
    expect(open).toHaveBeenCalledWith(game);
    const star = screen.getByRole("button", { name: t("games.favourite.add", { name: game.name }) });
    expect(star.getAttribute("aria-pressed")).toBe("false");
    fireEvent.click(star);
    expect(fav).toHaveBeenCalledTimes(1);
    expect(open).toHaveBeenCalledTimes(1);
  });
});

describe("ConfirmDialog", () => {
  it("focuses the safe choice and needs the exact name before the danger button works", () => {
    const onConfirm = vi.fn();
    const onCancel = vi.fn();
    render(<ConfirmDialog title="Remove it?" body="Body" confirmLabel="Remove it" requireText="Garden Friends" onConfirm={onConfirm} onCancel={onCancel} />);
    const dialog = screen.getByRole("alertdialog");
    expect(document.activeElement).toBe(within(dialog).getByRole("button", { name: t("remove.keep") }));
    const danger = within(dialog).getByRole("button", { name: "Remove it" }) as HTMLButtonElement;
    expect(danger.disabled).toBe(true);
    fireEvent.change(within(dialog).getByRole("textbox"), { target: { value: "garden friends" } });
    expect(danger.disabled).toBe(false);
    fireEvent.click(danger);
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });

  it("closes on Escape and keeps Tab inside", () => {
    const onCancel = vi.fn();
    render(<ConfirmDialog title="Sure?" body="b" confirmLabel="Yes" onConfirm={() => undefined} onCancel={onCancel} />);
    const dialog = screen.getByRole("alertdialog");
    const buttons = within(dialog).getAllByRole("button");
    buttons[buttons.length - 1].focus();
    fireEvent.keyDown(dialog, { key: "Tab" });
    expect(document.activeElement).toBe(buttons[0]);
    fireEvent.keyDown(dialog, { key: "Escape" });
    expect(onCancel).toHaveBeenCalled();
  });
});

describe("ErrorPanel", () => {
  it("always shows what happened, what is safe and what to do, and hides the technical text", () => {
    const error: UiError = { kind: "card_removed", detail: "ENODEV on /dev/sda" };
    render(<ErrorPanel error={error} onRetry={() => undefined} />);
    expect(screen.getByText(t("error.card_removed.what"))).toBeTruthy();
    expect(screen.getByText(t("error.card_removed.safe"))).toBeTruthy();
    expect(screen.getByText(t("error.card_removed.next"))).toBeTruthy();
    expect(screen.queryByText("ENODEV on /dev/sda")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: t("error.details") }));
    expect(screen.getByText("ENODEV on /dev/sda")).toBeTruthy();
  });

  it("offers the specific fix button when there is one", () => {
    const onAction = vi.fn();
    render(<ErrorPanel error={{ kind: "no_space" }} onAction={onAction} onRetry={() => undefined} />);
    fireEvent.click(screen.getByRole("button", { name: t("error.no_space.action") }));
    expect(onAction).toHaveBeenCalledWith("no_space");
  });

  it("has all three parts for every error kind", () => {
    const kinds: UiError["kind"][] = ["card_removed", "no_space", "damaged", "needs_newer_system", "personal_ticket", "helper_missing", "helper_outdated", "busy", "cancelled", "protected", "unsupported", "card_changed", "move_back", "removal_final", "export_failed", "not_found", "keys_missing", "no_emummc", "emummc_unusable", "games_not_changeable", "refused", "io", "path_not_allowed", "invalid", "update_offline", "update_refused", "update_stale", "update_failed", "clone_main_card", "clone_same_card", "sources_failed", "sources_invalid", "setup_failed", "storage_stale", "storage_failed", "unknown"];
    for (const kind of kinds) {
      for (const part of ["what", "safe", "next"]) {
        const key = `error.${kind}.${part}` as Parameters<typeof t>[0];
        expect(t(key), `${kind} ${part}`).not.toBe(key);
      }
    }
  });
});

describe("PlanReview", () => {
  it("shows one plain sentence and exactly one primary button", () => {
    const { container } = render(<PlanReview plan={basePlan} confirmLabel={CONFIRM} onConfirm={() => undefined} onBack={() => undefined} />);
    expect(screen.getByRole("heading", { level: 2 }).textContent).toContain("Garden Friends");
    expect(container.querySelectorAll(".btn-primary")).toHaveLength(1);
    expect((screen.getByRole("button", { name: CONFIRM }) as HTMLButtonElement).disabled).toBe(false);
  });

  it("blocks with friendly words when something is refused and keeps details hidden", () => {
    const plan: Plan = { ...basePlan, refusals: [{ code: "personal_ticket", gameName: "Garden Friends" }, { code: "no_space" }] };
    render(<PlanReview plan={plan} confirmLabel={CONFIRM} onConfirm={() => undefined} />);
    expect(screen.getByRole("alert").textContent).toContain("tied to another console");
    expect((screen.getByRole("button", { name: CONFIRM }) as HTMLButtonElement).disabled).toBe(true);
    expect(screen.queryByText("plan add")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: t("common.details") }));
    expect(screen.getByText("plan add")).toBeTruthy();
  });
});

describe("PlanReview rows", () => {
  const parts = [
    { gameName: "Pokémon Café ReMix", iconUrl: "data:image/png;base64,AAAA", what: "The game", sizeBytes: 111_000_000 },
    { gameName: "Pokémon Café ReMix", iconUrl: "data:image/png;base64,AAAA", what: "Update", sizeBytes: 383_000_000 },
    { gameName: "Aery", what: "The game", sizeBytes: 5_200_000_000 },
  ];

  it("adding: a game and its update are one row with one picture, each part and its size under the name, and the total on the right", () => {
    const plan: Plan = { ...basePlan, kind: "add", items: parts };
    const { container } = render(<PlanReview plan={plan} confirmLabel={CONFIRM} onConfirm={() => undefined} />);
    const rows = container.querySelectorAll(".plan-game");
    expect(rows).toHaveLength(2);
    expect(rows[0].querySelector("img")?.getAttribute("src")).toBe("data:image/png;base64,AAAA");
    expect(rows[0].querySelectorAll(".plan-part")).toHaveLength(2);
    expect(rows[0].querySelector(".plan-game-size")?.textContent).toBe("494 MB");
    // A game with one part shows no per-part size (the total says it).
    expect(rows[1].querySelector(".plan-part-size")).toBeNull();
  });

  it("removing: every line stays its own row (a game can have 99 extras)", () => {
    const plan: Plan = { ...basePlan, kind: "remove", items: parts };
    const { container } = render(<PlanReview plan={plan} confirmLabel={CONFIRM} onConfirm={() => undefined} />);
    expect(container.querySelectorAll(".plan-game")).toHaveLength(3);
  });

  it("says the room left once: the space bar when there is one, the sentence when there is not", () => {
    const space: SpaceCheck = { storage: "card", neededBytes: 5e9, freeBytes: 20e9, overByBytes: 0, fits: true, suggestions: [] };
    const { rerender } = render(<PlanReview plan={{ ...basePlan, space, freeAfterBytes: 15e9 }} confirmLabel={CONFIRM} onConfirm={() => undefined} />);
    expect(screen.queryByText(/will be free/)).toBeNull();
    rerender(<PlanReview plan={{ ...basePlan, space: undefined, freeAfterBytes: 15e9 }} confirmLabel={CONFIRM} onConfirm={() => undefined} />);
    expect(screen.getByText(/will be free/)).toBeTruthy();
  });
});

describe("PlanReview for a move", () => {
  it("lists the four plain steps and explains the one-time permission", () => {
    const plan: Plan = { ...basePlan, kind: "move", needsHelper: true, bytesAdded: 0, steps: ["Copy.", "Permission.", "Tidy.", "Check."] };
    render(<PlanReview plan={plan} confirmLabel={CONFIRM} onConfirm={() => undefined} />);
    expect(screen.getByRole("heading", { name: t("plan.steps.title") })).toBeTruthy();
    expect(screen.getAllByRole("listitem").map((li) => li.textContent)).toEqual(expect.arrayContaining(["Copy.", "Permission.", "Tidy.", "Check."]));
    expect(screen.getByText(t("plan.helper"))).toBeTruthy();
  });

  it("has words for every refusal and warning code, with the engine text as the fallback", () => {
    const refusals = ["damaged", "compressed", "personal_ticket", "unknown_ticket", "missing_keys", "missing_content", "not_a_game", "already_installed", "not_newer", "no_space", "no_ticket_slot", "empty", "card_protected", "already_there", "not_installed", "unsupported_storage", "sd_unavailable", "no_direct_write", "other"] as const;
    const warnings = ["no_base_game", "needs_newer_system", "space_unchecked", "untested", "other"] as const;
    render(<PlanReview plan={{ ...basePlan, refusals: refusals.map((code) => ({ code, gameName: "G", detail: "engine words" })), warnings: warnings.map((code) => ({ code, gameName: "G", detail: "engine words" })) }} confirmLabel={CONFIRM} onConfirm={() => undefined} />);
    const text = document.body.textContent ?? "";
    expect(text).not.toMatch(/plan\.(refusal|warning)\./);
    expect(text).toContain("engine words");
  });
});

describe("space check", () => {
  const check = (over: number) => ({ storage: "card" as const, neededBytes: 4_200_000_000, freeBytes: 4_200_000_000 - over, overByBytes: over, fits: over === 0, suggestions: over > 0 ? [{ id: "a", name: "Big Game", sizeBytes: 3_000_000_000 }, { id: "b", name: "Other Game", sizeBytes: 2_000_000_000 }] : [] });

  it("draws needed against free, the part that does not fit, and what to deselect with one click", () => {
    const onDeselect = vi.fn();
    render(<SpaceCheckBar check={check(1_000_000_000)} onDeselect={onDeselect} />);
    expect(screen.getByRole("img").getAttribute("aria-label")).toContain("You need 1.00 GB more.");
    expect(screen.getByText("You need 1.00 GB more.")).toBeTruthy();
    expect(screen.getByText("Deselect these games to fit: Big Game, Other Game")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("space.deselect") }));
    expect(onDeselect).toHaveBeenCalledWith(["a", "b"]);
    expect(document.querySelector("[data-part='over']")).toBeTruthy();
  });

  it("says it fits, with room to spare, and shows nothing at all when the free space is unknown", () => {
    const { container, rerender } = render(<SpaceCheckBar check={check(0)} />);
    expect(screen.getByText(/This fits, with 0 B to spare\./)).toBeTruthy();
    expect(container.querySelector("[data-part='over']")).toBeNull();
    rerender(<SpaceCheckBar check={{ ...check(0), freeBytes: null }} />);
    expect(container.firstChild).toBeNull();
  });

  it("blocks the review's primary button while it does not fit", () => {
    const plan: Plan = { ...basePlan, space: check(500), refusals: [{ code: "no_space" }] };
    render(<PlanReview plan={plan} confirmLabel={CONFIRM} onConfirm={() => undefined} />);
    expect(screen.getByText("You need 500 B more.")).toBeTruthy();
    expect((screen.getByRole("button", { name: CONFIRM }) as HTMLButtonElement).disabled).toBe(true);
  });
});

describe("removal confirmation pieces", () => {
  it("a danger confirm button is never primary and the safe button has the focus", () => {
    render(
      <ConfirmDialog title="Are you sure?" body="You are about to delete A, B. Are you sure?" confirmLabel="Delete" cancelLabel="Keep them" danger onConfirm={() => undefined} onCancel={() => undefined}>
        <ul>
          <li>A</li>
        </ul>
      </ConfirmDialog>,
    );
    const confirm = screen.getByRole("button", { name: "Delete" });
    expect(confirm.className).toContain("btn-danger");
    expect(confirm.className).not.toContain("btn-primary");
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Keep them" }));
    expect(screen.getByRole("listitem").textContent).toBe("A");
  });

  it("a removal's review says it can't be undone and uses a danger button when asked", () => {
    const plan: Plan = { ...basePlan, kind: "remove", bytesAdded: 0, bytesFreed: 3_000_000_000, freeAfterBytes: -1 };
    const { container } = render(<PlanReview plan={plan} confirmTone="danger" confirmLabel="Remove…" onConfirm={() => undefined} />);
    expect(screen.getByRole("heading", { level: 2 }).textContent).toBe("This removes Garden Friends and frees 3.00 GB.");
    expect(screen.getByText(t("plan.safe.remove"))).toBeTruthy();
    expect(container.querySelectorAll(".btn-primary")).toHaveLength(0);
    expect(container.querySelectorAll(".btn-danger")).toHaveLength(1);
  });
});

describe("ErrorPanel permission step", () => {
  it("shows the one-time setup command for a missing permission", () => {
    render(<ErrorPanel error={{ kind: "helper_missing", hint: "sudo bash setup.sh" }} onRetry={() => undefined} />);
    expect(screen.getByText("sudo bash setup.sh", { selector: "code" })).toBeTruthy();
  });
});

describe("ErrorPanel out-of-date permission step", () => {
  it("says the permission is out of date and shows the one command to refresh it", () => {
    render(<ErrorPanel error={{ kind: "helper_outdated", hint: "run once: sudo switch-sd-mgr helper-install" }} onRetry={() => undefined} />);
    expect(screen.getByText(t("error.helper_outdated.what"))).toBeTruthy();
    expect(screen.getByText("run once: sudo switch-sd-mgr helper-install", { selector: "code" })).toBeTruthy();
  });
});

describe("small pieces", () => {
  it("marks the current step", () => {
    render(<Stepper label="Steps" current="b" steps={[{ id: "a", label: "A" }, { id: "b", label: "B" }, { id: "c", label: "C" }]} />);
    const current = screen.getByText("B").closest("li");
    expect(current?.getAttribute("aria-current")).toBe("step");
    expect(screen.getByText("A").closest("li")?.getAttribute("aria-current")).toBeNull();
  });

  it("a finished step is a button that goes back and says what was decided; the current and later ones are not", () => {
    const picked: string[] = [];
    render(<Stepper label="Steps" current="c" onSelect={(id) => picked.push(id)} steps={[{ id: "a", label: "A", hint: "2 folders" }, { id: "b", label: "B" }, { id: "c", label: "C" }, { id: "d", label: "D" }]} />);
    fireEvent.click(screen.getByRole("button", { name: "A: 2 folders" }));
    fireEvent.click(screen.getByRole("button", { name: "B" }));
    expect(picked).toEqual(["a", "b"]);
    expect(screen.queryByRole("button", { name: "C" })).toBeNull();
    expect(screen.queryByRole("button", { name: "D" })).toBeNull();
    expect(screen.getByText("2 folders")).toBeTruthy();
  });

  it("with no way back, finished steps are plain text, and COMPLETE marks every step done", () => {
    render(<Stepper label="Steps" current={COMPLETE} steps={[{ id: "a", label: "A" }, { id: "b", label: "B" }]} />);
    expect(screen.queryAllByRole("button")).toHaveLength(0);
    for (const label of ["A", "B"]) expect(screen.getByText(label).closest("li")?.getAttribute("data-state")).toBe("done");
    expect(document.querySelector("[aria-current]")).toBeNull();
  });

  it("draws the space bar with a readable label", () => {
    render(<SpaceBar total={100} segments={[{ id: "g", label: "Garden", bytes: 40, kind: "game" }, { id: "free", label: "Free", bytes: 60, kind: "free" }]} />);
    expect(screen.getByRole("img").getAttribute("aria-label")).toContain("of");
  });

  it("shows a friendly definition for a term when focused", () => {
    render(<Term glossary="glossary.undo">undo</Term>);
    const term = screen.getByRole("button", { name: "undo" });
    fireEvent.focus(term);
    expect(screen.getByRole("tooltip").textContent).toBe(t("glossary.undo"));
    fireEvent.blur(term);
    expect(screen.queryByRole("tooltip")).toBeNull();
  });

  it("handles plurals and missing strings", () => {
    expect(t("games.count", { count: 1 })).toBe("1 game");
    expect(t("games.count", { count: 3 })).toBe("3 games");
    expect(t("no.such.key" as Parameters<typeof t>[0])).toBe("no.such.key");
  });
});

describe("My Games list and marks", () => {
  it("shows one status pill under a picture (the most important) and says it in words for screen readers", () => {
    const base = buildGames()[0];
    const game = { ...base, problems: [{ code: "content_missing" as const }], update: { toVersion: "2.0.0", sizeBytes: 1, sourceLabel: "x" }, parts: [...base.parts, { titleId: "e1", kind: "extra" as const, version: 0, storage: "card" as const, sizeBytes: 1 }] };
    expect(gameStatuses(game)).toEqual(["problem", "update", "extra"]);
    render(<GameCard game={game} favourite={false} onOpen={() => undefined} onToggleFavourite={() => undefined} />);
    expect(document.querySelectorAll(".game-tile-status .pill")).toHaveLength(1);
    const open = screen.getByRole("button", { name: t("games.open", { name: game.name }) });
    const described = document.getElementById(open.getAttribute("aria-describedby") ?? "");
    expect(described?.textContent).toBe(t("games.badge.problem"));
  });

  it("shows the list with a column heading row and a generated tile (a colour and the first letter) when there is no picture", () => {
    const game = { ...buildGames()[0], iconUrl: undefined };
    render(<GameGrid games={[game]} mode="list" favourites={new Set()} onOpen={() => undefined} onToggleFavourite={() => undefined} />);
    expect(screen.getByText(t("games.col.size"))).toBeTruthy();
    expect(document.querySelector(".kit-art img")).toBeNull();
    const tile = document.querySelector(".kit-art");
    expect(tile?.getAttribute("data-art")).toBe("generated");
    expect(tile?.textContent).toBe(game.name.charAt(0).toUpperCase());
  });
});

describe("FilterMenu", () => {
  const options = [
    { id: "a", label: "Has an update", count: 2 },
    { id: "b", label: "On the card", count: 5 },
  ];

  it("opens a list of checkboxes with counts, toggles one, and closes on Escape with focus back on the button", () => {
    const onToggle = vi.fn();
    render(<FilterMenu options={options} active={new Set(["a"])} onToggle={onToggle} onClear={() => undefined} label="Filter" />);
    const button = screen.getByRole("button", { name: /Filter/ });
    expect(button.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(button);
    expect(button.getAttribute("aria-expanded")).toBe("true");
    const box = screen.getByRole("checkbox", { name: /On the card/ });
    fireEvent.click(box);
    expect(onToggle).toHaveBeenCalledWith("b");
    expect((screen.getByRole("checkbox", { name: /Has an update/ }) as HTMLInputElement).checked).toBe(true);
    fireEvent.keyDown(document, { key: "Escape" });
    expect(screen.queryByRole("checkbox", { name: /On the card/ })).toBeNull();
    expect(document.activeElement).toBe(button);
  });

  it("offers Clear filters only while something is chosen", () => {
    const onClear = vi.fn();
    const { rerender } = render(<FilterMenu options={options} active={new Set<string>()} onToggle={() => undefined} onClear={onClear} label="Filter" />);
    fireEvent.click(screen.getByRole("button", { name: /Filter/ }));
    expect(screen.queryByRole("button", { name: t("games.filter.clear") })).toBeNull();
    rerender(<FilterMenu options={options} active={new Set(["b"])} onToggle={() => undefined} onClear={onClear} label="Filter" />);
    fireEvent.click(screen.getByRole("button", { name: t("games.filter.clear") }));
    expect(onClear).toHaveBeenCalled();
  });
});

describe("Modal (the older tool dialogs)", () => {
  it("is a real dialog: named, focus goes inside, Escape closes it", () => {
    const onClose = vi.fn();
    render(
      <Modal label="Edit the sources file" onClose={onClose}>
        <button type="button">First</button>
      </Modal>,
    );
    const dialog = screen.getByRole("dialog", { name: "Edit the sources file" });
    expect(dialog.getAttribute("aria-modal")).toBe("true");
    expect(document.activeElement).toBe(within(dialog).getByRole("button", { name: "First" }));
    fireEvent.keyDown(dialog, { key: "Escape" });
    expect(onClose).toHaveBeenCalled();
  });
});

describe("the picture of a game or an app with none of its own", () => {
  it("is a generated tile: the first letter on a colour chosen by the name (owner direction 2026-12-20), the same every time, with no picture fetched", () => {
    render(<GameArt name="Castle Builders" />);
    const tile = document.querySelector(".kit-art");
    expect(tile?.getAttribute("data-art")).toBe("generated");
    expect(tile?.textContent).toBe("C");
    expect(tile?.querySelector("img")).toBeNull();
    const tone = tile?.getAttribute("data-tone");
    cleanup();
    render(<GameArt name="  castle builders" />);
    expect(document.querySelector(".kit-art")?.getAttribute("data-tone")).toBe(tone);
  });

  it("a real picture wins and is not a generated tile", () => {
    render(<GameArt name="Castle Builders" url="data:image/png;base64,AAAA" />);
    const tile = document.querySelector(".kit-art");
    expect(tile?.querySelector("img")).not.toBeNull();
    expect(tile?.hasAttribute("data-art")).toBe(false);
  });
});

describe("artTone and artLetter", () => {
  it("always give the same tone from 0 to 5, ignore case and accents, and cover the palette", () => {
    expect(artTone("Zelda")).toBe(artTone("zelda "));
    expect(artTone("Éclair")).toBe(artTone("eclair"));
    const tones = new Set(Array.from({ length: 200 }, (_, i) => artTone(`App number ${i}`)));
    expect(tones.size).toBe(ART_TONES);
    for (const tone of tones) expect(tone).toBeGreaterThanOrEqual(0);
  });

  it("takes the first letter or digit, upper case, and never an empty tile", () => {
    expect(artLetter("castle")).toBe("C");
    expect(artLetter("  éclair")).toBe("E");
    expect(artLetter("3D Maker")).toBe("3");
    expect(artLetter("...")).toBe("·");
    expect(artLetter("")).toBe("·");
  });
});
