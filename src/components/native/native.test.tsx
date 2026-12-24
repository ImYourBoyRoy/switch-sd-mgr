// @vitest-environment jsdom
// ./src/components/native/native.test.tsx
/**
 * The native behaviours: the context menu (keyboard, focus, reasons, the window edge), choosing rows like a file manager, the rule about the browser's own menu, remembered state, and the
 * drop overlay and its window wired to a pretend webview (the real drag and drop only exists in the Tauri window).
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, renderHook, screen, waitFor, within } from "@testing-library/react";
import { useState } from "react";
import type { ReactNode } from "react";
import { t } from "../../i18n";
import { GamesApiProvider } from "../../api/gamesApi";
import type { GamesApi } from "../../api/gamesApi";
import { createMockApi } from "../../api/mockApi";
import type { LibraryFolders } from "../../api/types";
import type { DropEvent, DropSource } from "../../lib/nativeDrop";
import { ToastProvider } from "../kit";
import { NativeBehaviours, placeMenu, useContextMenu, useListSelection, useRememberedState } from ".";
import type { MenuGroup } from ".";

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

const shell = (children: ReactNode, props: Partial<Parameters<typeof NativeBehaviours>[0]> = {}) => (
  <NativeBehaviours dropSource={null} rememberWindow={false} {...props}>
    {children}
  </NativeBehaviours>
);

function MenuButton({ groups, onClose }: { groups: ReadonlyArray<MenuGroup>; onClose?: () => void }) {
  const menu = useContextMenu();
  return (
    <button type="button" onClick={(event) => menu.openMenu({ label: "Actions", groups, anchor: event.currentTarget })} onBlur={onClose}>
      open
    </button>
  );
}

describe("the context menu", () => {
  const run = vi.fn();
  const groups: MenuGroup[] = [
    [
      { id: "open", label: "Open details", hint: "Enter", run: () => run("open") },
      { id: "move", label: "Move to the card", disabled: "This card is look only.", run: () => run("move") },
    ],
    [{ id: "remove", label: "Remove this game", danger: true, hint: "Del", run: () => run("remove") }],
  ];
  beforeEach(() => run.mockClear());

  const openIt = () => {
    render(shell(<MenuButton groups={groups} />));
    const opener = screen.getByRole("button", { name: "open" });
    opener.focus();
    fireEvent.click(opener);
    return opener;
  };

  it("opens as a named menu with its items, a shortcut hint on the right, groups and the first item focused", () => {
    openIt();
    const menu = screen.getByRole("menu", { name: "Actions" });
    const items = within(menu).getAllByRole("menuitem");
    expect(items.map((i) => i.textContent)).toEqual(["Open details" + "Enter", "Move to the cardThis card is look only.", "Remove this gameDel"]);
    expect(within(menu).getAllByRole("group")).toHaveLength(2);
    expect(document.activeElement).toBe(items[0]);
    expect(items[2].getAttribute("data-danger")).toBe("true");
  });

  it("says why an item cannot be used, keeps it focusable, and does not run it", () => {
    openIt();
    const move = screen.getByRole("menuitem", { name: /Move to the card/ });
    expect(move.getAttribute("aria-disabled")).toBe("true");
    expect(move.getAttribute("aria-describedby")).toBeTruthy();
    expect(document.getElementById(move.getAttribute("aria-describedby") ?? "")?.textContent).toBe("This card is look only.");
    fireEvent.click(move);
    expect(run).not.toHaveBeenCalled();
    expect(screen.getByRole("menu")).toBeTruthy();
  });

  it("moves with the arrow keys (wrapping), Home and End, and jumps to a letter", () => {
    openIt();
    const items = screen.getAllByRole("menuitem");
    const menu = screen.getByRole("menu");
    fireEvent.keyDown(menu, { key: "ArrowDown" });
    expect(document.activeElement).toBe(items[1]);
    fireEvent.keyDown(menu, { key: "ArrowDown" });
    fireEvent.keyDown(menu, { key: "ArrowDown" });
    expect(document.activeElement).toBe(items[0]);
    fireEvent.keyDown(menu, { key: "ArrowUp" });
    expect(document.activeElement).toBe(items[2]);
    fireEvent.keyDown(menu, { key: "Home" });
    expect(document.activeElement).toBe(items[0]);
    fireEvent.keyDown(menu, { key: "End" });
    expect(document.activeElement).toBe(items[2]);
    fireEvent.keyDown(menu, { key: "o" });
    expect(document.activeElement).toBe(items[0]);
  });

  it("runs the chosen item after closing, and puts focus back on what had it", () => {
    const opener = openIt();
    fireEvent.keyDown(screen.getByRole("menu"), { key: "End" });
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Enter" });
    expect(run).toHaveBeenCalledWith("remove");
    expect(screen.queryByRole("menu")).toBeNull();
    expect(document.activeElement).toBe(opener);
  });

  it("closes on Escape with focus back, and on a click outside or Tab", () => {
    const opener = openIt();
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    expect(screen.queryByRole("menu")).toBeNull();
    expect(document.activeElement).toBe(opener);
    fireEvent.click(opener);
    fireEvent.pointerDown(document.body);
    expect(screen.queryByRole("menu")).toBeNull();
    fireEvent.click(opener);
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Tab" });
    expect(screen.queryByRole("menu")).toBeNull();
    expect(run).not.toHaveBeenCalled();
  });

  it("is not drawn at all when every group is empty", () => {
    render(shell(<MenuButton groups={[[null, false], []]} />));
    fireEvent.click(screen.getByRole("button", { name: "open" }));
    expect(screen.queryByRole("menu")).toBeNull();
  });
});

describe("where the menu goes", () => {
  const view = { width: 1000, height: 700 };
  it("opens at the point when there is room", () => {
    expect(placeMenu({ x: 100, y: 120 }, { width: 220, height: 160 }, view)).toMatchObject({ left: 100, top: 120 });
  });
  it("slides back inside the window at the right edge and flips above the point at the bottom", () => {
    expect(placeMenu({ x: 950, y: 120 }, { width: 220, height: 160 }, view).left).toBe(1000 - 8 - 220);
    expect(placeMenu({ x: 100, y: 650 }, { width: 220, height: 160 }, view).top).toBe(650 - 160);
  });
  it("shrinks a menu taller than the window and keeps it on screen", () => {
    const place = placeMenu({ x: 5, y: 300 }, { width: 220, height: 900 }, { width: 1000, height: 400 });
    expect(place.top).toBe(8);
    expect(place.maxHeight).toBe(384);
  });
});

describe("the browser's own menu", () => {
  it("is cancelled everywhere except in a text field", () => {
    render(
      shell(
        <div>
          <p data-testid="text">words</p>
          <input aria-label="name" />
          <textarea aria-label="note" />
        </div>,
      ),
    );
    expect(fireEvent.contextMenu(screen.getByTestId("text"))).toBe(false);
    expect(fireEvent.contextMenu(screen.getByLabelText("name"))).toBe(true);
    expect(fireEvent.contextMenu(screen.getByLabelText("note"))).toBe(true);
  });
});

/** Five rows chosen like a file manager; the harness reports what the list asked for. */
function Rows({ log, enabled = true }: { log: (what: string, ids?: string[]) => void; enabled?: boolean }) {
  const ids = ["a", "b", "c", "d", "e"];
  const [selected, setSelected] = useState<ReadonlySet<string>>(new Set());
  const [selecting, setSelecting] = useState(false);
  const sel = useListSelection({
    ids,
    selected,
    onSelectedChange: setSelected,
    selecting,
    onSelectingChange: setSelecting,
    enabled,
    onOpen: (id) => log("open", [id]),
    onDelete: (rows) => log("delete", rows),
    menuFor: (id, targets) => ({
      label: `Actions for ${id}`,
      groups: [[{ id: "remove", label: "Remove", danger: true, run: () => log("menu-remove", targets) }]],
    }),
  });
  return (
    <div role="list" aria-label="rows" data-choosing={selecting ? "true" : undefined}>
      {ids.map((id) => (
        <div key={id} role="listitem" aria-label={id} {...sel.rowProps(id)} data-selected={selected.has(id) ? "true" : undefined}>
          <button type="button" tabIndex={-1} onClick={(event) => sel.pointer(id, event, () => log("click-open", [id]))}>
            {id}
          </button>
        </div>
      ))}
    </div>
  );
}
const row = (id: string) => screen.getByRole("listitem", { name: id });
const chosen = () => screen.getAllByRole("listitem").filter((r) => r.getAttribute("data-selected") === "true").map((r) => r.getAttribute("aria-label"));

describe("choosing rows like a file manager", () => {
  const log = vi.fn();
  beforeEach(() => log.mockClear());
  const mount = (props: Partial<Parameters<typeof Rows>[0]> = {}) => render(shell(<Rows log={log} {...props} />));

  it("is one tab stop: the first row, then the row that last had focus", () => {
    mount();
    expect(screen.getAllByRole("listitem").map((r) => r.tabIndex)).toEqual([0, -1, -1, -1, -1]);
    act(() => row("c").focus());
    expect(screen.getAllByRole("listitem").map((r) => r.tabIndex)).toEqual([-1, -1, 0, -1, -1]);
  });

  it("moves focus with the arrow keys, Home and End", () => {
    mount();
    row("a").focus();
    fireEvent.keyDown(row("a"), { key: "ArrowDown" });
    expect(document.activeElement).toBe(row("b"));
    fireEvent.keyDown(row("b"), { key: "End" });
    expect(document.activeElement).toBe(row("e"));
    fireEvent.keyDown(row("e"), { key: "ArrowUp" });
    expect(document.activeElement).toBe(row("d"));
    fireEvent.keyDown(row("d"), { key: "Home" });
    expect(document.activeElement).toBe(row("a"));
  });

  it("opens on a plain click and on Enter, never choosing anything", () => {
    mount();
    fireEvent.click(within(row("b")).getByRole("button"));
    expect(log).toHaveBeenCalledWith("click-open", ["b"]);
    row("c").focus();
    fireEvent.keyDown(row("c"), { key: "Enter" });
    expect(log).toHaveBeenCalledWith("open", ["c"]);
    expect(chosen()).toEqual([]);
  });

  it("chooses one row with Ctrl-click (or Command), a run with Shift-click, and a plain click then flips one", () => {
    mount();
    fireEvent.click(within(row("b")).getByRole("button"), { ctrlKey: true });
    expect(chosen()).toEqual(["b"]);
    expect(screen.getByRole("list", { name: "rows" }).getAttribute("data-choosing")).toBe("true");
    fireEvent.click(within(row("e")).getByRole("button"), { shiftKey: true });
    expect(chosen()).toEqual(["b", "c", "d", "e"]);
    fireEvent.click(within(row("c")).getByRole("button"), { metaKey: true });
    expect(chosen()).toEqual(["b", "d", "e"]);
    fireEvent.click(within(row("a")).getByRole("button"));
    expect(chosen()).toEqual(["a", "b", "d", "e"]);
    expect(log).not.toHaveBeenCalledWith("click-open", expect.anything());
  });

  it("chooses with Space, with Shift and an arrow, and every row with Ctrl+A", () => {
    mount();
    row("b").focus();
    fireEvent.keyDown(row("b"), { key: " " });
    expect(chosen()).toEqual(["b"]);
    fireEvent.keyDown(row("b"), { key: "ArrowDown", shiftKey: true });
    fireEvent.keyDown(row("c"), { key: "ArrowDown", shiftKey: true });
    expect(chosen()).toEqual(["b", "c", "d"]);
    fireEvent.keyDown(row("d"), { key: "a", ctrlKey: true });
    expect(chosen()).toEqual(["a", "b", "c", "d", "e"]);
  });

  it("clears the choice and leaves choosing with Esc", () => {
    mount();
    row("a").focus();
    fireEvent.keyDown(row("a"), { key: "a", metaKey: true });
    expect(chosen()).toHaveLength(5);
    fireEvent.keyDown(row("a"), { key: "Escape" });
    expect(chosen()).toEqual([]);
    expect(screen.getByRole("list", { name: "rows" }).getAttribute("data-choosing")).toBeNull();
  });

  it("asks for a removal review on Delete: for the chosen rows, or the row you are on, and removes nothing itself", () => {
    mount();
    row("c").focus();
    fireEvent.keyDown(row("c"), { key: "Delete" });
    expect(log).toHaveBeenLastCalledWith("delete", ["c"]);
    fireEvent.click(within(row("a")).getByRole("button"), { ctrlKey: true });
    fireEvent.click(within(row("b")).getByRole("button"), { ctrlKey: true });
    fireEvent.keyDown(row("c"), { key: "Delete" });
    expect(log).toHaveBeenLastCalledWith("delete", ["a", "b"]);
    expect(log.mock.calls.every(([what]) => what !== "menu-remove")).toBe(true);
  });

  it("leaves a key pressed on a button inside a row to that button", () => {
    mount();
    const button = within(row("b")).getByRole("button");
    fireEvent.keyDown(button, { key: "ArrowDown" });
    fireEvent.keyDown(button, { key: "Delete" });
    fireEvent.keyDown(button, { key: " " });
    expect(log).not.toHaveBeenCalled();
    expect(chosen()).toEqual([]);
  });

  it("chooses nothing where choosing is not allowed (a card the app may not change)", () => {
    mount({ enabled: false });
    fireEvent.click(within(row("b")).getByRole("button"), { ctrlKey: true });
    expect(chosen()).toEqual([]);
    expect(log).toHaveBeenCalledWith("click-open", ["b"]);
    row("a").focus();
    fireEvent.keyDown(row("a"), { key: "a", ctrlKey: true });
    fireEvent.keyDown(row("a"), { key: " " });
    expect(chosen()).toEqual([]);
  });

  it("opens the row's menu on a right click, on the menu key and on Shift+F10, for the whole choice when the row is part of it", () => {
    mount();
    fireEvent.contextMenu(row("c"), { clientX: 40, clientY: 60 });
    expect(screen.getByRole("menu", { name: "Actions for c" })).toBeTruthy();
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Enter" });
    expect(log).toHaveBeenLastCalledWith("menu-remove", ["c"]);
    expect(document.activeElement).toBe(row("c"));

    fireEvent.click(within(row("a")).getByRole("button"), { ctrlKey: true });
    fireEvent.click(within(row("b")).getByRole("button"), { ctrlKey: true });
    row("b").focus();
    fireEvent.keyDown(row("b"), { key: "ContextMenu" });
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Enter" });
    expect(log).toHaveBeenLastCalledWith("menu-remove", ["a", "b"]);

    row("d").focus();
    fireEvent.keyDown(row("d"), { key: "F10", shiftKey: true });
    expect(screen.getByRole("menu", { name: "Actions for d" })).toBeTruthy();
    fireEvent.keyDown(screen.getByRole("menu"), { key: "Escape" });
    expect(document.activeElement).toBe(row("d"));
  });
});

describe("remembered state", () => {
  it("starts from what was remembered, writes every change under ssm.ui.<name>.v1, and ignores a value of the wrong shape", () => {
    window.localStorage.setItem("ssm.ui.sort.v1", '"size"');
    const valid = (v: unknown): v is string => v === "name" || v === "size";
    const first = renderHook(() => useRememberedState("sort", "name", valid));
    expect(first.result.current[0]).toBe("size");
    act(() => first.result.current[1]("name"));
    expect(first.result.current[0]).toBe("name");
    expect(window.localStorage.getItem("ssm.ui.sort.v1")).toBe('"name"');
    act(() => first.result.current[1]((now) => (now === "name" ? "size" : "name")));
    expect(window.localStorage.getItem("ssm.ui.sort.v1")).toBe('"size"');
    window.localStorage.setItem("ssm.ui.sort.v1", '"sideways"');
    expect(renderHook(() => useRememberedState("sort", "name", valid)).result.current[0]).toBe("name");
  });

  it("works where storage is blocked", () => {
    const spy = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new Error("blocked");
    });
    const hook = renderHook(() => useRememberedState("x", 1));
    act(() => hook.result.current[1](2));
    expect(hook.result.current[0]).toBe(2);
    spy.mockRestore();
  });
});

describe("dropping on the window", () => {
  /** A pretend webview: the test sends the events the Tauri window would. */
  function fakeSource() {
    let handler: ((event: DropEvent) => void) | null = null;
    const source: DropSource = async (next) => {
      handler = next;
      return () => {
        handler = null;
      };
    };
    return {
      source,
      send: (event: DropEvent) => act(() => handler?.(event)),
      ready: () => waitFor(() => expect(handler).not.toBeNull()),
      listening: () => handler !== null,
    };
  }
  const mount = (drop: ReturnType<typeof fakeSource>, api: GamesApi, onShowGames?: () => void) =>
    render(
      <GamesApiProvider api={api}>
        <ToastProvider>{shell(<p>screen</p>, { dropSource: drop.source, onShowGames })}</ToastProvider>
      </GamesApiProvider>,
    );

  it("shows the drop overlay for game files or a folder, and never for what the app has no use for", async () => {
    const drop = fakeSource();
    mount(drop, createMockApi({ delayMs: 0 }));
    await drop.ready();
    await drop.send({ type: "enter", paths: ["/x/pack.zip", "/x/photo.png"] });
    expect(screen.queryByTestId("drop-overlay")).toBeNull();
    await drop.send({ type: "leave" });
    await drop.send({ type: "enter", paths: ["/x/Zelda.nsp"] });
    expect(screen.getByTestId("drop-overlay").textContent).toContain(t("native.drop.title"));
    await drop.send({ type: "leave" });
    expect(screen.queryByTestId("drop-overlay")).toBeNull();
    await drop.send({ type: "enter", paths: ["/x/My games"] });
    expect(screen.getByTestId("drop-overlay")).toBeTruthy();
  });

  it("says before it adds: a dropped folder is offered, and nothing is saved until the person agrees", async () => {
    const drop = fakeSource();
    const base = createMockApi({ delayMs: 0 });
    const save = vi.fn(base.saveLibraryFolders.bind(base));
    const onShowGames = vi.fn();
    mount(drop, { ...base, saveLibraryFolders: save }, onShowGames);
    await drop.ready();
    await drop.send({ type: "drop", paths: ["/home/me/Switch games"] });
    expect(screen.queryByTestId("drop-overlay")).toBeNull();
    const offer = await screen.findByRole("dialog", { name: t("native.drop.offer.title", { count: 1 }) });
    expect(within(offer).getByText("/home/me/Switch games")).toBeTruthy();
    expect(save).not.toHaveBeenCalled();
    fireEvent.click(within(offer).getByRole("button", { name: t("native.drop.add", { count: 1 }) }));
    const done = await screen.findByRole("dialog", { name: t("native.drop.added.title", { count: 1 }) });
    expect(save).toHaveBeenCalledTimes(1);
    const sent = save.mock.calls[0][0];
    expect(sent.find((f) => f.path === "/home/me/Switch games")).toMatchObject({ label: "Switch games", purpose: "games", enabled: true });
    fireEvent.click(within(done).getByRole("button", { name: t("native.drop.look") }));
    expect(onShowGames).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("offers the folder a dropped game file sits in, and says so", async () => {
    const drop = fakeSource();
    mount(drop, createMockApi({ delayMs: 0 }));
    await drop.ready();
    await drop.send({ type: "drop", paths: ["/media/usb/Games/Zelda.nsp", "/media/usb/Games/Mario.xci"] });
    const offer = await screen.findByRole("dialog", { name: t("native.drop.offer.title", { count: 1 }) });
    expect(within(offer).getAllByRole("listitem").map((li) => li.textContent)).toEqual(["/media/usb/Games"]);
    expect(within(offer).getByText(t("native.drop.offer.files"))).toBeTruthy();
    fireEvent.click(within(offer).getByRole("button", { name: t("native.drop.notNow") }));
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("does nothing for a drop of files it cannot use, and ignores a drop while a window is open", async () => {
    const drop = fakeSource();
    const base = createMockApi({ delayMs: 0 });
    const save = vi.fn(base.saveLibraryFolders.bind(base));
    render(
      <GamesApiProvider api={{ ...base, saveLibraryFolders: save }}>
        <ToastProvider>
          {shell(
            <div role="dialog" aria-modal="true" aria-label="Something else">
              question
            </div>,
            { dropSource: drop.source },
          )}
        </ToastProvider>
      </GamesApiProvider>,
    );
    await drop.ready();
    await drop.send({ type: "enter", paths: ["/x/Zelda.nsp"] });
    expect(screen.queryByTestId("drop-overlay")).toBeNull();
    await drop.send({ type: "drop", paths: ["/x/Zelda.nsp"] });
    expect(screen.getAllByRole("dialog")).toHaveLength(1);
    expect(save).not.toHaveBeenCalled();
  });

  it("says in three parts when the engine cannot reach the path, and takes it out of the list again", async () => {
    const drop = fakeSource();
    const base = createMockApi({ delayMs: 0 });
    const save = vi.fn(async (edits: Parameters<GamesApi["saveLibraryFolders"]>[0]): Promise<LibraryFolders> => {
      const saved = await base.saveLibraryFolders(edits);
      return { ...saved, folders: saved.folders.map((f) => (f.path === "/x/not-a-folder" ? { ...f, reachable: false } : f)) };
    });
    mount(drop, { ...base, saveLibraryFolders: save });
    await drop.ready();
    await drop.send({ type: "drop", paths: ["/x/not-a-folder"] });
    fireEvent.click(within(await screen.findByRole("dialog")).getByRole("button", { name: t("native.drop.add", { count: 1 }) }));
    const failed = await screen.findByRole("alert");
    expect(failed.textContent).toContain(t("native.drop.err.what"));
    expect(failed.textContent).toContain(t("native.drop.err.safe"));
    expect(failed.textContent).toContain(t("native.drop.err.next"));
    expect(save).toHaveBeenCalledTimes(2);
    expect(save.mock.calls[1][0].some((f) => f.path === "/x/not-a-folder")).toBe(false);
  });

  it("stops listening when it goes away, and does nothing at all without a drop source (the browser preview)", async () => {
    const drop = fakeSource();
    const view = mount(drop, createMockApi({ delayMs: 0 }));
    await drop.ready();
    view.unmount();
    expect(drop.listening()).toBe(false);
    cleanup();
    render(shell(<p>plain</p>));
    expect(screen.queryByTestId("drop-overlay")).toBeNull();
  });
});
