// ./src/components/palette/CommandPalette.tsx
/**
 * The command palette (Ctrl or Command + K): one box to go to any screen, choose a card, pick the colours or open help, found by typing a few letters.
 * It is a combobox on one input with a listbox of options; focus stays in the input and the arrow keys move `aria-activedescendant`. It only moves
 * around (see lib/commands.ts): it never changes a card, and it says so at the bottom.
 */
import { useEffect, useId, useMemo, useRef, useState } from "react";
import { Search } from "lucide-react";
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import { useFocusTrap } from "../kit/Dialogs";
import type { Command, CommandGroup } from "../../lib/commands";
import { normalize, rank, tokenize } from "../../lib/fuzzy";
import {
  describeKeys,
  describeKeysText,
  isMacPlatform,
  shortcutForCommand,
} from "../../lib/shortcuts";
import type { CommandLayers } from "../../hooks/useCommandLayers";

const MAX_RESULTS = 12;
const PAGE_STEP = 5;

const GROUP_ORDER: CommandGroup[] = ["go", "card", "look", "help"];
const GROUP_LABEL: Record<CommandGroup | "recent", StringKey> = {
  recent: "palette.group.recent",
  go: "palette.group.go",
  card: "palette.group.card",
  look: "palette.group.look",
  help: "palette.group.help",
};

interface Row {
  key: string;
  group: CommandGroup | "recent";
  command: Command;
}

/** The key caps of a command's shortcut, drawn small at the end of its row. */
export function KeyCaps({
  keys,
  mac,
}: {
  keys: readonly string[];
  mac: boolean;
}) {
  return (
    <span className="palette-keys" aria-hidden="true">
      {describeKeys(keys, mac).map((chord, index) => (
        <span key={index}>
          {index > 0 ? <i>{t("keys.then")}</i> : null}
          {chord.map((cap) => (
            <kbd key={cap}>{cap}</kbd>
          ))}
        </span>
      ))}
    </span>
  );
}

export function CommandPalette({
  commands,
  layers,
}: {
  commands: readonly Command[];
  layers: CommandLayers;
}) {
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const ref = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const baseId = useId();
  const mac = isMacPlatform();
  useFocusTrap(ref, layers.closePalette, inputRef);

  const usable = useMemo(
    () =>
      commands.filter(
        (command) => command.enabled && command.inPalette !== false,
      ),
    [commands],
  );
  const tokens = useMemo(() => tokenize(query), [query]);

  const rows: Row[] = useMemo(() => {
    if (tokens.length === 0) {
      const recent = layers.recents
        .map((id) => usable.find((command) => command.id === id))
        .filter((command): command is Command => Boolean(command));
      const recentIds = new Set(recent.map((command) => command.id));
      const rest = GROUP_ORDER.flatMap((group) =>
        usable.filter(
          (command) => command.group === group && !recentIds.has(command.id),
        ),
      );
      return [
        ...recent.map((command): Row => ({
          key: `recent:${command.id}`,
          group: "recent",
          command,
        })),
        ...rest.map((command): Row => ({
          key: command.id,
          group: command.group,
          command,
        })),
      ];
    }
    const found = rank(
      usable,
      tokens,
      (command) => [
        { text: normalize(command.title), weight: 1, fuzzy: true },
        {
          text: normalize(`${command.keywords ?? ""} ${command.detail ?? ""}`),
          weight: 0.6,
          fuzzy: false,
        },
      ],
      MAX_RESULTS,
    );
    return found.items.map((command): Row => ({
      key: command.id,
      group: command.group,
      command,
    }));
  }, [layers.recents, tokens, usable]);

  const activeIndex = Math.min(active, Math.max(0, rows.length - 1));
  const optionId = (index: number) => `${baseId}-option-${index}`;
  useEffect(() => {
    listRef.current
      ?.querySelector(`[id="${baseId}-option-${activeIndex}"]`)
      ?.scrollIntoView?.({ block: "nearest" });
  }, [activeIndex, baseId, rows.length]);

  function choose(row: Row | undefined) {
    if (!row) return;
    layers.remember(row.command.id);
    // Close first: the window is gone (and focus is back where it was) before the command moves focus somewhere new.
    layers.closePalette();
    row.command.run();
  }

  function onKeyDown(event: React.KeyboardEvent<HTMLInputElement>) {
    if (event.nativeEvent.isComposing) return;
    const move = (to: number) => {
      event.preventDefault();
      setActive(rows.length ? (to + rows.length) % rows.length : 0);
    };
    switch (event.key) {
      case "ArrowDown":
        move(activeIndex + 1);
        break;
      case "ArrowUp":
        move(activeIndex - 1);
        break;
      case "PageDown":
        event.preventDefault();
        setActive(Math.min(rows.length - 1, activeIndex + PAGE_STEP));
        break;
      case "PageUp":
        event.preventDefault();
        setActive(Math.max(0, activeIndex - PAGE_STEP));
        break;
      case "Enter":
        event.preventDefault();
        choose(rows[activeIndex]);
        break;
      default:
        break;
    }
  }

  const sections: {
    group: Row["group"];
    items: { row: Row; index: number }[];
  }[] = [];
  rows.forEach((row, index) => {
    const last = sections[sections.length - 1];
    if (last?.group === row.group) last.items.push({ row, index });
    else sections.push({ group: row.group, items: [{ row, index }] });
  });
  const summary =
    rows.length === 0
      ? t("palette.none")
      : t("palette.count", { count: rows.length });

  return (
    <div
      className="palette-overlay"
      role="presentation"
      onMouseDown={(event) =>
        event.target === event.currentTarget && layers.closePalette()
      }
    >
      <div
        className="palette"
        role="dialog"
        aria-modal="true"
        aria-label={t("palette.title")}
        data-layer="palette"
        ref={ref}
      >
        <div className="palette-input">
          <Search size={18} aria-hidden="true" />
          <input
            ref={inputRef}
            type="text"
            role="combobox"
            aria-label={t("palette.search")}
            aria-expanded="true"
            aria-controls={`${baseId}-list`}
            aria-activedescendant={
              rows.length ? optionId(activeIndex) : undefined
            }
            aria-autocomplete="list"
            autoComplete="off"
            spellCheck={false}
            placeholder={t("palette.placeholder")}
            value={query}
            onChange={(event) => {
              setQuery(event.target.value);
              setActive(0);
            }}
            onKeyDown={onKeyDown}
          />
          <kbd aria-hidden="true">{t("keys.cap.esc")}</kbd>
        </div>
        <div
          className="palette-list"
          ref={listRef}
          id={`${baseId}-list`}
          role="listbox"
          aria-label={t("palette.results")}
        >
          {sections.map(({ group, items }) => (
            <div
              key={group}
              role="group"
              aria-labelledby={`${baseId}-group-${group}`}
            >
              <div className="palette-group" id={`${baseId}-group-${group}`}>
                {t(GROUP_LABEL[group])}
              </div>
              {items.map(({ row, index }) => {
                const Icon = row.command.icon;
                const shortcut = shortcutForCommand(row.command.id);
                return (
                  // A combobox option is not a tab stop: the input keeps focus and names the active option (aria-activedescendant), and Enter or the mouse choose it.
                  // eslint-disable-next-line jsx-a11y/click-events-have-key-events, jsx-a11y/interactive-supports-focus
                  <div
                    key={row.key}
                    id={optionId(index)}
                    role="option"
                    aria-selected={index === activeIndex}
                    aria-keyshortcuts={
                      shortcut
                        ? describeKeysText(shortcut.keys, mac, t("keys.then"))
                        : undefined
                    }
                    className="palette-option"
                    data-active={index === activeIndex ? "true" : undefined}
                    onMouseMove={() =>
                      index !== activeIndex && setActive(index)
                    }
                    onClick={() => choose(row)}
                  >
                    <span className="palette-icon" aria-hidden="true">
                      <Icon size={18} />
                    </span>
                    <span className="palette-text">
                      <strong>{row.command.title}</strong>
                      {row.command.detail ? (
                        <small>{row.command.detail}</small>
                      ) : null}
                    </span>
                    {shortcut ? (
                      <KeyCaps keys={shortcut.keys} mac={mac} />
                    ) : null}
                  </div>
                );
              })}
            </div>
          ))}
          {rows.length === 0 ? (
            <p className="palette-empty">
              {t("palette.empty", { query: query.trim() })}
            </p>
          ) : null}
        </div>
        <div className="palette-footer">
          <span>{t("palette.safe")}</span>
          <span aria-hidden="true">{t("palette.footer")}</span>
        </div>
        <div className="sr-only" role="status" aria-live="polite">
          {summary}
        </div>
      </div>
    </div>
  );
}
