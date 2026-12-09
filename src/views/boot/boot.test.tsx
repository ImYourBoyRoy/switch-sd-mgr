// @vitest-environment jsdom
// ./src/views/boot/boot.test.tsx
/**
 * The Boot menu screen against the mock engine: the entries in plain words with their pills, the one filled button, the three ways to add (and why one
 * may not be offered), the plan before anything is written ("Before you confirm"), the work, the result with Undo, reorder with plain buttons, the original
 * firmware that can never start by itself, refusals shown in three parts with no confirm button, a card with no Hekate, and a look-only main card. The
 * engine's real checks are proven in Rust; this proves what the person sees.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider, UiErrorException } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import type { MockOptions } from "../../api/mockApi";
import { ToastProvider } from "../../components/kit";
import { GamesProvider } from "../games/GamesContext";
import { BootMenuView } from "./BootMenuView";

function Providers({ api, children }: { api: GamesApi; children: ReactNode }) {
  return (
    <GamesApiProvider api={api}>
      <ToastProvider>
        <GamesProvider>{children}</GamesProvider>
      </ToastProvider>
    </GamesApiProvider>
  );
}

const mock = (options: MockOptions = {}) => createMockApi({ delayMs: 0, extraCards: true, ...options });
const view = (api: GamesApi, openHomebrew: () => void = () => undefined) =>
  render(
    <Providers api={api}>
      <BootMenuView openHomebrew={openHomebrew} />
    </Providers>,
  );
const choose = (cardId: string) => window.localStorage.setItem("ssm.selectedCard", cardId);
const filled = () => [...document.querySelectorAll(".btn-primary")].map((b) => b.textContent?.trim());
const click = (name: string | RegExp) => fireEvent.click(screen.getByRole("button", { name }));
const ready = async () => {
  await screen.findByRole("heading", { level: 1, name: t("boot.title") });
  await screen.findByRole("heading", { name: t("boot.entries.title") });
};
const rowOf = (name: string) => screen.getByText(name, { selector: ".item-name" }).closest("li") as HTMLElement;

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

describe("the menu in plain words", () => {
  it("lists every entry with what it starts, marks the one that starts by itself and keeps Look again as the one filled button", async () => {
    choose("card-test");
    view(mock());
    await ready();
    const names = [...document.querySelectorAll(".item-name")].map((n) => n.textContent);
    expect(names).toEqual(["CFW - emuMMC", "CFW - SysNAND", "Stock - original firmware", "Hekate tools"]);
    expect(within(rowOf("CFW - emuMMC")).getByText(t("boot.pill.default"))).toBeTruthy();
    expect(within(rowOf("CFW - emuMMC")).getByText(t("boot.kind.emummc_cfw"))).toBeTruthy();
    expect(within(rowOf("CFW - SysNAND")).getByText(t("boot.kind.sysnand_cfw"))).toBeTruthy();
    expect(within(rowOf("Stock - original firmware")).getByText(t("boot.kind.stock"))).toBeTruthy();
    expect(screen.getByRole("heading", { name: t("boot.hero.default", { name: "CFW - emuMMC" }) })).toBeTruthy();
    // The row says what it starts, or its own note as plain text (no "Note shown above it" label), in one line.
    expect(within(rowOf("CFW - SysNAND")).getByText("The console's own storage: back it up first")).toBeTruthy();
    expect(screen.queryByText(/Note shown above/)).toBeNull();
    expect(filled()).toEqual([t("care.lookAgain")]);
    expect(screen.queryByRole("heading", { name: /advanced/i })).toBeNull();
  });

  it("puts the entries of the ini folder in their own list, because Hekate numbers them separately", async () => {
    choose("card-test");
    view(mock());
    await ready();
    const more = screen.getByRole("heading", { name: t("boot.more.title") }).closest("section") as HTMLElement;
    expect(within(more).getByText("Hekate tools")).toBeTruthy();
  });

  it("says in three parts what is wrong with an emuMMC entry on a card with no emuMMC, and does not offer to add another", async () => {
    choose("card-test");
    view(mock({ careEmummc: false }));
    await ready();
    expect(screen.getByRole("heading", { name: t("boot.hero.look", { count: 1 }) })).toBeTruthy();
    expect(within(rowOf("CFW - emuMMC")).getByText(t("boot.pill.problem"))).toBeTruthy();
    const look = screen.getByRole("heading", { name: t("boot.look.title") }).closest("section") as HTMLElement;
    expect(within(look).getByText(t("error.what"))).toBeTruthy();
    expect(within(look).getByText(t("error.safe"))).toBeTruthy();
    expect(within(look).getByText(t("error.next"))).toBeTruthy();
    const add = screen.getByRole("button", { name: t("boot.add.button", { name: "CFW - emuMMC" }) }) as HTMLButtonElement;
    expect(add.disabled).toBe(true);
    expect(add.getAttribute("aria-describedby")).toBe("boot-why-emummc");
    expect(document.getElementById("boot-why-emummc")?.textContent).toContain("no emuMMC");
  });

  it("is a calm explanation, not an error, for a card with no Hekate, and points to Homebrew", async () => {
    choose("card-blank");
    const open = vi.fn();
    view(mock(), open);
    await screen.findByRole("heading", { name: t("boot.hero.noHekate") });
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.queryByText(t("boot.entries.title"))).toBeNull();
    expect(screen.queryByRole("heading", { name: t("boot.add.title") })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: t("boot.hero.openHomebrew") }));
    expect(open).toHaveBeenCalled();
  });

  it("is look only on the main card: the banner says why once, and no button pretends", async () => {
    choose("card-main");
    view(mock());
    await ready();
    expect(screen.getByText(t("care.why.main"))).toBeTruthy();
    expect(screen.queryByRole("button", { name: /^Change / })).toBeNull();
    expect(screen.queryByRole("button", { name: /^Move / })).toBeNull();
    expect(screen.queryByRole("button", { name: /^Add CFW/ })).toBeNull();
    expect((screen.getByLabelText(t("boot.settings.wait")) as HTMLSelectElement).disabled).toBe(true);
  });
});

describe("adding a way to start", () => {
  it("shows the three ways in plain words, with the fuse warning on the original firmware", async () => {
    choose("card-test");
    view(mock());
    await ready();
    const section = screen.getByRole("heading", { name: t("boot.add.title") }).closest("section") as HTMLElement;
    expect(within(section).getAllByRole("listitem")).toHaveLength(3);
    expect(within(section).getByText(t("boot.template.emummc.words"))).toBeTruthy();
    expect(within(section).getByText(t("boot.template.sysnand.words"))).toBeTruthy();
    expect(within(section).getByText(t("boot.template.stock.warn"))).toBeTruthy();
  });

  it("shows the plan first (nothing written), then writes only after the confirm, reads it back and keeps Undo in sight", async () => {
    choose("card-test");
    const api = mock();
    const apply = vi.fn(api.bootMenuApply.bind(api));
    api.bootMenuApply = apply;
    view(api);
    await ready();
    click(t("boot.add.button", { name: "CFW - SysNAND" }));
    const form = await screen.findByRole("dialog", { name: t("boot.add.drawer", { name: "CFW - SysNAND" }) });
    // The name is already free: a second SysNAND entry gets a number.
    expect((within(form).getByLabelText(t("boot.edit.name")) as HTMLInputElement).value).toBe("CFW - SysNAND 2");
    fireEvent.click(within(form).getByRole("button", { name: t("boot.add.review") }));
    const plan = await screen.findByRole("dialog", { name: t("boot.title.add") });
    expect(within(plan).getByText(t("plan.eyebrow"))).toBeTruthy();
    expect(within(plan).getByText(t("plan.eyebrow.note"))).toBeTruthy();
    expect(within(plan).getByRole("heading", { name: 'Add "CFW - SysNAND 2" to your start-up menu.' })).toBeTruthy();
    expect(within(plan).getByRole("list", { name: t("boot.plan.after") }).querySelectorAll("li")).toHaveLength(5);
    expect(within(plan).getByText(/Everything else stays exactly as it is/)).toBeTruthy();
    expect(apply).not.toHaveBeenCalled();
    expect(screen.queryByText("CFW - SysNAND 2", { selector: ".item-name" })).toBeNull();
    fireEvent.click(within(plan).getByRole("button", { name: t("boot.confirm.add", { name: "CFW - SysNAND 2" }) }));
    const done = await screen.findByRole("heading", { name: t("boot.done.headline") });
    expect(done).toBeTruthy();
    expect(screen.getByText(t("care.done.eyebrow"))).toBeTruthy();
    expect(screen.getByText(/read back from the card exactly as planned/)).toBeTruthy();
    expect(apply).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: t("common.done") }));
    await waitFor(() => expect(screen.getByText("CFW - SysNAND 2", { selector: ".item-name" })).toBeTruthy());
    // The last change can be put back from the page, and the menu is the old one again afterwards.
    expect(await screen.findByText(t("boot.runs.undo"))).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("undo.bar.action") }));
    expect(await screen.findByRole("heading", { name: t("boot.undo.done") })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: t("common.done") }));
    await waitFor(() => expect(screen.queryByText("CFW - SysNAND 2", { selector: ".item-name" })).toBeNull());
  });

  it("never offers the original firmware as the entry that starts by itself, in the form or on its row", async () => {
    choose("card-test");
    view(mock());
    await ready();
    click(t("boot.add.button", { name: "Stock - original firmware" }));
    const form = await screen.findByRole("dialog", { name: t("boot.add.drawer", { name: "Stock - original firmware" }) });
    expect(within(form).queryByRole("checkbox")).toBeNull();
    expect(within(form).getByText(t("boot.add.neverDefault"))).toBeTruthy();
    expect(within(form).getByText(/can burn fuses/)).toBeTruthy();
    fireEvent.keyDown(form, { key: "Escape" });
    click(t("boot.row.change", { name: "Stock - original firmware" }));
    const edit = await screen.findByRole("dialog", { name: t("boot.title.change", { name: "Stock - original firmware" }) });
    expect((within(edit).getByRole("button", { name: t("boot.edit.default.button") }) as HTMLButtonElement).disabled).toBe(true);
    expect(within(edit).getByText(t("boot.edit.default.stock"))).toBeTruthy();
  });
});

describe("changing an entry", () => {
  it("moves at once with plain buttons: no review panel, one line says it moved, the default stays on its entry and the edges are disabled", async () => {
    choose("card-test");
    const api = mock();
    const plan = vi.spyOn(api, "bootMenuPlan");
    const apply = vi.spyOn(api, "bootMenuApply");
    view(api);
    await ready();
    expect((screen.getByRole("button", { name: t("boot.row.up", { name: "CFW - emuMMC" }) }) as HTMLButtonElement).disabled).toBe(true);
    expect((screen.getByRole("button", { name: t("boot.row.down", { name: "Stock - original firmware" }) }) as HTMLButtonElement).disabled).toBe(true);
    click(t("boot.row.down", { name: "CFW - emuMMC" }));
    expect(await screen.findByText(t("boot.moved.down", { name: "CFW - emuMMC" }))).toBeTruthy();
    // The engine's usual plan and apply both ran, and no panel was opened.
    expect(plan).toHaveBeenCalledTimes(1);
    expect(apply).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("dialog")).toBeNull();
    await waitFor(() => expect([...document.querySelectorAll(".item-name")].map((n) => n.textContent).slice(0, 2)).toEqual(["CFW - SysNAND", "CFW - emuMMC"]));
    expect(within(rowOf("CFW - emuMMC")).getByText(t("boot.pill.default"))).toBeTruthy();
  });

  it("puts a move back from the same line, and says so", async () => {
    choose("card-test");
    view(mock());
    await ready();
    click(t("boot.row.up", { name: "CFW - SysNAND" }));
    await screen.findByText(t("boot.moved.up", { name: "CFW - SysNAND" }));
    await waitFor(() => expect([...document.querySelectorAll(".item-name")].map((n) => n.textContent).slice(0, 2)).toEqual(["CFW - SysNAND", "CFW - emuMMC"]));
    click(t("boot.moved.putBack"));
    expect(await screen.findByText(t("boot.movePutBack", { name: "CFW - SysNAND" }))).toBeTruthy();
    await waitFor(() => expect([...document.querySelectorAll(".item-name")].map((n) => n.textContent).slice(0, 2)).toEqual(["CFW - emuMMC", "CFW - SysNAND"]));
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("opens the usual review for a move whose plan has a warning, and never writes before it is confirmed", async () => {
    choose("card-test");
    const api = mock();
    const real = api.bootMenuPlan.bind(api);
    api.bootMenuPlan = async (card, change) => {
      const plan = await real(card, change);
      return { ...plan, warnings: [{ code: "default_moves", severity: "warning", what_happened: "The entry that starts by itself changes place.", still_safe: "Nothing is lost.", what_to_do: "Check the menu afterwards." }] };
    };
    const apply = vi.spyOn(api, "bootMenuApply");
    view(api);
    await ready();
    click(t("boot.row.down", { name: "CFW - emuMMC" }));
    const panel = await screen.findByRole("dialog", { name: t("boot.title.move", { name: "CFW - emuMMC" }) });
    expect(within(panel).getByRole("button", { name: t("boot.confirm.move", { name: "CFW - emuMMC" }) })).toBeTruthy();
    expect(apply).not.toHaveBeenCalled();
    expect(screen.queryByText(t("boot.moved.down", { name: "CFW - emuMMC" }))).toBeNull();
  });

  it("renames, and shows a refusal in three parts with no confirm button when the name is taken", async () => {
    choose("card-test");
    const api = mock();
    const apply = vi.fn(api.bootMenuApply.bind(api));
    api.bootMenuApply = apply;
    view(api);
    await ready();
    click(t("boot.row.change", { name: "CFW - SysNAND" }));
    let edit = await screen.findByRole("dialog", { name: t("boot.title.change", { name: "CFW - SysNAND" }) });
    fireEvent.change(within(edit).getByLabelText(t("boot.edit.name")), { target: { value: "CFW - emuMMC" } });
    fireEvent.click(within(edit).getByRole("button", { name: t("boot.edit.name.button") }));
    const refused = await screen.findByRole("dialog", { name: t("boot.title.change", { name: "CFW - SysNAND" }) });
    expect(await within(refused).findByRole("heading", { name: t("boot.plan.blocked") })).toBeTruthy();
    expect(within(refused).getByText(/already an entry called/)).toBeTruthy();
    expect(within(refused).queryByRole("button", { name: /^Rename it to/ })).toBeNull();
    fireEvent.click(within(refused).getByRole("button", { name: t("plan.back") }));
    expect(apply).not.toHaveBeenCalled();
    click(t("boot.row.change", { name: "CFW - SysNAND" }));
    edit = await screen.findByRole("dialog", { name: t("boot.title.change", { name: "CFW - SysNAND" }) });
    fireEvent.change(within(edit).getByLabelText(t("boot.edit.name")), { target: { value: "Update my console" } });
    fireEvent.click(within(edit).getByRole("button", { name: t("boot.edit.name.button") }));
    const plan = await screen.findByRole("dialog", { name: t("boot.title.change", { name: "CFW - SysNAND" }) });
    fireEvent.click(await within(plan).findByRole("button", { name: t("boot.confirm.rename", { name: "Update my console" }) }));
    await screen.findByRole("heading", { name: t("boot.done.headline") });
    fireEvent.click(screen.getByRole("button", { name: t("common.done") }));
    await waitFor(() => expect(screen.getByText("Update my console", { selector: ".item-name" })).toBeTruthy());
  });

  it("removes an ordinary entry in one click from its row: no review panel, one line says so, and Put it back restores it", async () => {
    choose("card-test");
    const api = mock();
    const plan = vi.spyOn(api, "bootMenuPlan");
    const apply = vi.spyOn(api, "bootMenuApply");
    view(api);
    await ready();
    click(t("boot.row.remove", { name: "CFW - SysNAND" }));
    expect(await screen.findByText(t("boot.moved.removed", { name: "CFW - SysNAND" }))).toBeTruthy();
    expect(plan).toHaveBeenCalledTimes(1);
    expect(apply).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("dialog")).toBeNull();
    await waitFor(() => expect(screen.queryByText("CFW - SysNAND", { selector: ".item-name" })).toBeNull());
    click(t("boot.moved.putBack"));
    expect(await screen.findByText(t("boot.movePutBack", { name: "CFW - SysNAND" }))).toBeTruthy();
    await waitFor(() => expect(screen.getByText("CFW - SysNAND", { selector: ".item-name" })).toBeTruthy());
  });

  it("still shows the review before removing the entry that starts by itself, from the row too", async () => {
    choose("card-test");
    const api = mock();
    const apply = vi.spyOn(api, "bootMenuApply");
    view(api);
    await ready();
    click(t("boot.row.remove", { name: "CFW - emuMMC" }));
    const panel = await screen.findByRole("dialog", { name: t("boot.title.remove", { name: "CFW - emuMMC" }) });
    expect(within(panel).getByRole("button", { name: t("boot.confirm.remove", { name: "CFW - emuMMC" }) })).toBeTruthy();
    expect(apply).not.toHaveBeenCalled();
  });

  it("removes with a red button that names the entry, and warns that the default goes", async () => {
    choose("card-test");
    view(mock());
    await ready();
    click(t("boot.row.change", { name: "CFW - emuMMC" }));
    const edit = await screen.findByRole("dialog", { name: t("boot.title.change", { name: "CFW - emuMMC" }) });
    fireEvent.click(within(edit).getByRole("button", { name: t("boot.edit.remove.button") }));
    // The entry that starts by itself is not removed at once: the usual review comes first.
    const plan = await screen.findByRole("dialog", { name: t("boot.title.remove", { name: "CFW - emuMMC" }) });
    const confirm = await within(plan).findByRole("button", { name: t("boot.confirm.remove", { name: "CFW - emuMMC" }) });
    expect(confirm.className).toContain("btn-danger");
    expect(within(plan).getByText(/was the entry that starts by itself/)).toBeTruthy();
  });

  it("changes the waiting time (1 to 20 seconds) through the same plan", async () => {
    choose("card-test");
    view(mock());
    await ready();
    const select = screen.getByLabelText(t("boot.settings.wait")) as HTMLSelectElement;
    expect([...select.options].map((o) => o.value)).toEqual(Array.from({ length: 20 }, (_, i) => String(i + 1)));
    fireEvent.change(select, { target: { value: "4" } });
    const plan = await screen.findByRole("dialog", { name: t("boot.title.wait") });
    expect(within(plan).getByText(/wait 4 seconds/)).toBeTruthy();
    expect(within(plan).getByRole("button", { name: t("boot.confirm.wait", { count: 4 }) })).toBeTruthy();
  });

  it("chooses what starts by itself from one small select, through the same plan, with no prose beside it", async () => {
    choose("card-test");
    view(mock());
    await ready();
    const select = screen.getByLabelText(t("boot.settings.default")) as HTMLSelectElement;
    expect(select.selectedOptions[0]?.textContent).toBe("CFW - emuMMC");
    expect([...select.options].map((o) => o.textContent)).toContain(t("boot.settings.default.none"));
    expect(document.querySelector(".boot-timing p")).toBeNull();
    fireEvent.change(select, { target: { value: "" } });
    const plan = await screen.findByRole("dialog", { name: t("boot.title.default") });
    expect(within(plan).getByRole("button", { name: t("boot.confirm.noDefault") })).toBeTruthy();
  });

  it("says in three parts when a change could not be written, and nothing was changed", async () => {
    choose("card-test");
    const api = mock();
    api.bootMenuApply = () => Promise.reject(new UiErrorException({ kind: "card_changed", detail: "The card is not as it was when the plan was made.", stillSafe: "Nothing was written to your card." }));
    view(api);
    await ready();
    click(t("boot.row.down", { name: "CFW - emuMMC" }));
    expect(await screen.findByText("Nothing was written to your card.")).toBeTruthy();
  });
});
