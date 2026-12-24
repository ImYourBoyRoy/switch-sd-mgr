// ./src/components/native/ContextMenu.tsx
/**
 * The context menu: opens at the pointer on a right click, or beside the row on the context-menu key (Shift+F10). A real menu: Up and Down move (and wrap), Home and End jump,
 * a letter jumps to the item that starts with it, Enter or Space chooses, Esc closes and puts focus back where it was. It stays inside the window (it flips and slides instead of being
 * cut off), an item that cannot be used says why instead of disappearing, and groups are separated by a line. Choosing an item closes the menu first and then runs it, so a window
 * the item opens takes the focus.
 */
import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { MenuItem } from "./menuModel";

const EDGE = 8;

export interface ContextMenuProps {
  label: string;
  groups: ReadonlyArray<ReadonlyArray<MenuItem>>;
  anchor: { x: number; y: number } | HTMLElement;
  /** `restoreFocus` is true when the menu was closed without choosing anything (Esc, Tab, an outside click is false). */
  onClose: (restoreFocus: boolean) => void;
}

function anchorPoint(anchor: ContextMenuProps["anchor"]): { x: number; y: number } {
  if (!(anchor instanceof HTMLElement)) return anchor;
  const box = anchor.getBoundingClientRect();
  return { x: box.left + Math.min(box.width / 2, 48), y: box.top + box.height * 0.6 };
}

/** Where the menu goes: at the point, slid back inside the window on the right and flipped above the point when there is no room below. Pure, so it is tested without a browser. */
export function placeMenu(point: { x: number; y: number }, size: { width: number; height: number }, view: { width: number; height: number }): { left: number; top: number; maxHeight: number } {
  const maxHeight = Math.max(120, view.height - EDGE * 2);
  const height = Math.min(size.height, maxHeight);
  let left = point.x;
  if (left + size.width > view.width - EDGE) left = Math.max(EDGE, view.width - EDGE - size.width);
  let top = point.y;
  if (top + height > view.height - EDGE) top = point.y - height >= EDGE ? point.y - height : Math.max(EDGE, view.height - EDGE - height);
  return { left: Math.max(EDGE, left), top: Math.max(EDGE, top), maxHeight };
}

export function ContextMenu({ label, groups, anchor, onClose }: ContextMenuProps) {
  const root = useRef<HTMLDivElement>(null);
  const items = useMemo(() => groups.flat(), [groups]);
  const first = Math.max(
    0,
    items.findIndex((item) => !item.disabled),
  );
  const [active, setActive] = useState(first);
  const [place, setPlace] = useState<{ left: number; top: number; maxHeight: number } | null>(null);
  const idBase = useId();

  // Measured once it is drawn (hidden until then), then placed inside the window.
  useLayoutEffect(() => {
    const node = root.current;
    if (!node) return;
    const box = node.getBoundingClientRect();
    setPlace(placeMenu(anchorPoint(anchor), { width: box.width, height: box.height }, { width: window.innerWidth, height: window.innerHeight }));
  }, [anchor, items]);

  // Focus follows the active item (and the first one when the menu opens).
  useEffect(() => {
    if (!place) return;
    root.current?.querySelectorAll<HTMLElement>('[role="menuitem"]')[active]?.focus({ preventScroll: true });
  }, [active, place]);

  useEffect(() => {
    const outside = (event: Event) => {
      if (root.current && event.target instanceof Node && root.current.contains(event.target)) return;
      onClose(false);
    };
    const away = () => onClose(false);
    const scrolled = (event: Event) => {
      if (root.current && event.target instanceof Node && root.current.contains(event.target)) return;
      onClose(false);
    };
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("contextmenu", outside, true);
    document.addEventListener("scroll", scrolled, true);
    window.addEventListener("blur", away);
    window.addEventListener("resize", away);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("contextmenu", outside, true);
      document.removeEventListener("scroll", scrolled, true);
      window.removeEventListener("blur", away);
      window.removeEventListener("resize", away);
    };
  }, [onClose]);

  const choose = (item: MenuItem) => {
    if (item.disabled) return;
    onClose(true);
    item.run();
  };

  const onKeyDown = (event: React.KeyboardEvent) => {
    const last = items.length - 1;
    const go = (to: number) => {
      event.preventDefault();
      event.stopPropagation();
      setActive(to);
    };
    switch (event.key) {
      case "ArrowDown":
        return go(active >= last ? 0 : active + 1);
      case "ArrowUp":
        return go(active <= 0 ? last : active - 1);
      case "Home":
        return go(0);
      case "End":
        return go(last);
      case "Escape":
        event.preventDefault();
        event.stopPropagation();
        return onClose(true);
      case "Tab":
        event.preventDefault();
        return onClose(true);
      case "Enter":
      case " ":
        event.preventDefault();
        event.stopPropagation();
        return choose(items[active]);
      default:
        if (event.key.length === 1 && !event.ctrlKey && !event.metaKey && !event.altKey) {
          const letter = event.key.toLowerCase();
          const order = [...items.keys()].map((i) => (i + active + 1) % items.length);
          const hit = order.find((i) => items[i].label.toLowerCase().startsWith(letter));
          if (hit !== undefined) go(hit);
        }
    }
  };

  let index = -1;
  return createPortal(
    <div
      ref={root}
      className="ctx-menu"
      role="menu"
      tabIndex={-1}
      aria-label={label}
      data-placed={place ? "true" : "false"}
      style={place ? { left: place.left, top: place.top, maxHeight: place.maxHeight } : { left: 0, top: 0 }}
      onKeyDown={onKeyDown}
      onContextMenu={(event) => event.preventDefault()}
    >
      {groups.map((group, g) => (
        <div role="group" className="ctx-group" key={g}>
          {group.map((item) => {
            index += 1;
            const mine = index;
            const Icon = item.icon;
            const reason = item.disabled ? `${idBase}-${item.id}` : undefined;
            return (
              <button
                key={item.id}
                type="button"
                role="menuitem"
                className="ctx-item"
                tabIndex={mine === active ? 0 : -1}
                aria-disabled={item.disabled ? "true" : undefined}
                aria-describedby={reason}
                data-danger={item.danger ? "true" : undefined}
                onMouseMove={() => active !== mine && setActive(mine)}
                onClick={() => choose(item)}
              >
                <span className="ctx-icon" aria-hidden="true">
                  {Icon ? <Icon size={16} /> : null}
                </span>
                <span className="ctx-text">
                  <span className="ctx-label">{item.label}</span>
                  {item.disabled ? (
                    <span className="ctx-reason" id={reason}>
                      {item.disabled}
                    </span>
                  ) : null}
                </span>
                {item.hint ? (
                  <kbd className="ctx-hint" aria-hidden="true">
                    {item.hint}
                  </kbd>
                ) : null}
              </button>
            );
          })}
        </div>
      ))}
    </div>,
    document.body,
  );
}
