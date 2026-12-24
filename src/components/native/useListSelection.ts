// ./src/components/native/useListSelection.ts
/**
 * Lists the way a file manager works, for the lists of games, apps and folders. One hook, wired into a list by spreading `rowProps(id)` on each row and calling `pointer(...)` from the
 * row's main button:
 *  - a click opens the row (or, while choosing, chooses it); Ctrl- or Command-click chooses just that row; Shift-click chooses the run from the last row touched;
 *  - the arrow keys, Home, End, PageUp and PageDown move one focused row (a "roving" focus: the Tab key enters the list once and leaves it again); Shift with an arrow chooses as it moves;
 *  - Space chooses the focused row, Ctrl+A (Command+A) every row, Enter opens, Delete starts the screen's own removal REVIEW (it never removes anything itself), Esc clears the choice;
 *  - the context-menu key (or Shift+F10) opens the row's menu where the row is.
 * The screen owns its choice (`selected`, `selecting`), so the "Select" buttons it already has keep working. The list names every row in reading order (`ids`), also the ones a windowed list has
 * not drawn; `reveal` scrolls one into view when an arrow key lands on a row that is not drawn.
 */
import { useCallback, useEffect, useId, useRef, useState } from "react";
import type { HTMLAttributes, KeyboardEvent, MouseEvent } from "react";
import { isTypingTarget } from "../../lib/pageFocus";
import { allSelectable, clickSelection, isNavKey, moveFocus, rangeBetween } from "../../lib/nativeSelection";
import { useContextMenu } from "./NativeContext";
import { compactGroups } from "./menuModel";
import type { MenuGroup } from "./menuModel";

export type RowProps = HTMLAttributes<HTMLElement> & { "data-row-id": string; "data-row-scope": string };

/** What a row needs from its list: the props for its element, and the click for its main button. */
export interface RowNative {
  rowProps: (id: string) => RowProps;
  pointer: (id: string, event: MouseEvent, open: () => void) => void;
}

export interface RowMenu {
  /** The menu's spoken name ("Actions for Zelda"). */
  label: string;
  groups: ReadonlyArray<MenuGroup>;
}

export interface ListSelectionOptions {
  /** Every row that can be reached, in the order they are read. */
  ids: readonly string[];
  /** The ids of the rows that are drawn right now (a windowed list); the Tab stop is among them. Defaults to `ids`. */
  rendered?: readonly string[];
  /** Rows side by side (pictures); 1 for a list. */
  columns?: number;
  /** False for a list with nothing to do with a choice (the folders): focus, Enter, Delete and the menu only. */
  multi?: boolean;
  /** False when choosing is not allowed right now (a card the app may not change): Ctrl-click, Ctrl+A and Space then do nothing. */
  enabled?: boolean;
  selected?: ReadonlySet<string>;
  onSelectedChange?: (next: ReadonlySet<string>) => void;
  selecting?: boolean;
  onSelectingChange?: (on: boolean) => void;
  canSelect?: (id: string) => boolean;
  /** A shared "last row touched" (the screen's own Shift-click on its boxes counts from the same row). */
  anchor?: { current: string | null };
  onOpen?: (id: string) => void;
  /** Delete: opens the screen's removal review for these rows (the chosen ones, or the focused row when none is chosen). */
  onDelete?: (ids: string[]) => void;
  /** The menu of a row; `targets` are the rows it acts on (the whole choice when the row is part of it, else just the row). Null: no menu here. */
  menuFor?: (id: string, targets: string[]) => RowMenu | null;
  /** Scrolls a row that is not drawn into view. */
  reveal?: (id: string) => void;
}

const attr = (value: string) => value.replace(/["\\]/g, "\\$&");

export function useListSelection(options: ListSelectionOptions) {
  const scope = useId();
  const menu = useContextMenu();
  const [focusId, setFocusId] = useState<string | null>(null);
  const ownAnchor = useRef<string | null>(null);
  const latest = useRef({ options, menu, focusId });
  useEffect(() => {
    latest.current = { options, menu, focusId };
  });

  const findRow = useCallback((id: string) => document.querySelector<HTMLElement>(`[data-row-scope="${attr(scope)}"][data-row-id="${attr(id)}"]`), [scope]);

  /** Focus the row now if it is drawn, or as soon as it is (a windowed list scrolls first). */
  const focusRow = useCallback(
    (id: string) => {
      const now = findRow(id);
      if (now) {
        now.focus();
        return;
      }
      let tries = 0;
      const attempt = () => {
        const node = findRow(id);
        if (node) node.focus();
        else if ((tries += 1) < 30) window.requestAnimationFrame(attempt);
      };
      window.requestAnimationFrame(attempt);
    },
    [findRow],
  );

  const anchorOf = () => latest.current.options.anchor ?? ownAnchor;
  const mayChoose = () => {
    const o = latest.current.options;
    return (o.multi ?? true) && (o.enabled ?? true);
  };
  const selectedNow = () => latest.current.options.selected ?? new Set<string>();

  const choose = useCallback((id: string, mods: { shift: boolean; toggle: boolean }) => {
    const o = latest.current.options;
    const anchor = o.anchor ?? ownAnchor;
    // A row that cannot be chosen is not made a start of anything: the choice (and the screen's choosing mode) stay as they are.
    if (!mods.shift && !(o.selected ?? new Set()).has(id) && o.canSelect && !o.canSelect(id)) return;
    const result = clickSelection({ ids: o.ids, selected: o.selected ?? new Set(), anchor: anchor.current, id, mods, canSelect: o.canSelect });
    anchor.current = result.anchor;
    o.onSelectingChange?.(true);
    o.onSelectedChange?.(result.selected);
  }, []);

  const selectAll = useCallback(() => {
    const o = latest.current.options;
    o.onSelectingChange?.(true);
    o.onSelectedChange?.(new Set(allSelectable(o.ids, o.canSelect)));
  }, []);

  const clear = useCallback(() => {
    const o = latest.current.options;
    (o.anchor ?? ownAnchor).current = null;
    o.onSelectedChange?.(new Set());
    o.onSelectingChange?.(false);
  }, []);

  const openMenu = useCallback(
    (id: string, anchor: { x: number; y: number } | HTMLElement, opener: HTMLElement | null) => {
      const { options: o, menu: m } = latest.current;
      if (!m.available || !o.menuFor) return false;
      const selected = o.selected ?? new Set<string>();
      const built = o.menuFor(id, selected.has(id) ? [...selected] : [id]);
      if (!built || compactGroups(built.groups).length === 0) return false;
      m.openMenu({ label: built.label, groups: built.groups, anchor, opener });
      return true;
    },
    [],
  );

  const onKeyDown = useCallback(
    (event: KeyboardEvent<HTMLElement>, id: string) => {
      if (event.defaultPrevented || event.nativeEvent.isComposing) return;
      if (isTypingTarget(event.target as HTMLElement)) return;
      const o = latest.current.options;
      const own = event.target === event.currentTarget;
      const mod = event.ctrlKey || event.metaKey;
      if (mod && !event.altKey && !event.shiftKey && event.key.toLowerCase() === "a") {
        if (mayChoose()) {
          event.preventDefault();
          selectAll();
        }
        return;
      }
      if (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) {
        if (openMenu(id, event.currentTarget, event.currentTarget)) event.preventDefault();
        return;
      }
      // The rest is for the row itself: a key pressed on a button inside it belongs to that button.
      if (!own || mod || event.altKey) return;
      const selected = selectedNow();
      if (isNavKey(event.key)) {
        const to = moveFocus(o.ids, id, event.key, o.columns ?? 1);
        if (to === null) return;
        event.preventDefault();
        if (to === id) return;
        if (event.shiftKey && mayChoose()) {
          const a = anchorOf();
          if (a.current === null) a.current = id;
          o.onSelectingChange?.(true);
          o.onSelectedChange?.(new Set([...selected, ...rangeBetween(o.ids, a.current, to).filter((row) => (o.canSelect ?? (() => true))(row))]));
        }
        o.reveal?.(to);
        focusRow(to);
        return;
      }
      switch (event.key) {
        case "Enter":
          if (o.onOpen) {
            event.preventDefault();
            o.onOpen(id);
          }
          return;
        case " ":
          event.preventDefault();
          if (mayChoose()) choose(id, { shift: event.shiftKey, toggle: !event.shiftKey });
          return;
        case "Delete":
          if (o.onDelete) {
            event.preventDefault();
            o.onDelete(selected.size > 0 ? [...selected] : [id]);
          }
          return;
        case "Escape":
          if (selected.size > 0 || o.selecting) {
            event.preventDefault();
            clear();
          }
          return;
      }
    },
    [choose, clear, focusRow, openMenu, selectAll],
  );

  const pointer = useCallback(
    (id: string, event: MouseEvent, open: () => void) => {
      const o = latest.current.options;
      const mods = { shift: event.shiftKey, toggle: event.ctrlKey || event.metaKey };
      if ((mods.shift || mods.toggle) && mayChoose()) {
        event.preventDefault();
        choose(id, mods);
      } else if (o.selecting && mayChoose()) choose(id, { shift: false, toggle: true });
      else open();
    },
    [choose],
  );

  const rowProps = (id: string): RowProps => {
    const pool = options.rendered ?? options.ids;
    const stop = focusId !== null && pool.includes(focusId) ? focusId : (pool[0] ?? null);
    return {
      "data-row-id": id,
      "data-row-scope": scope,
      tabIndex: id === stop ? 0 : -1,
      onFocus: (event) => {
        if (event.target === event.currentTarget) setFocusId(id);
      },
      onKeyDown: (event) => onKeyDown(event, id),
      onContextMenu: (event) => {
        if (isTypingTarget(event.target as HTMLElement)) return;
        const { menu: m, options: o } = latest.current;
        if (!m.available || !o.menuFor) return;
        const fromKeyboard = event.button === 0 && event.clientX === 0 && event.clientY === 0;
        const row = event.currentTarget;
        if (openMenu(id, fromKeyboard ? row : { x: event.clientX, y: event.clientY }, row)) {
          event.preventDefault();
          setFocusId(id);
          row.focus({ preventScroll: true });
        }
      },
    };
  };

  return { rowProps, pointer, selectAll, clear, focusRow, focusId };
}
