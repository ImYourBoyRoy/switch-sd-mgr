/** SearchBox, FilterMenu, SortSelect and ViewToggle: one quiet toolbar above any list of games. */
import { useEffect, useId, useRef, useState } from "react";
import { ChevronDown, LayoutGrid, List, ListFilter, Search } from "lucide-react";
import { t } from "../../i18n";
import { withShortcut } from "../../lib/nativeKeys";
import { Segmented } from "./Segmented";

export function SearchBox({ value, onChange, placeholder }: { value: string; onChange: (value: string) => void; placeholder?: string }) {
  const id = useId();
  return (
    <div className="kit-search" role="search">
      <label htmlFor={id} className="sr-only">
        {t("common.search")}
      </label>
      <Search size={18} aria-hidden="true" />
      <input id={id} type="search" title={withShortcut(t("common.search"), "search")} value={value} onChange={(e) => onChange(e.target.value)} placeholder={placeholder ?? t("games.search.placeholder")} autoComplete="off" />
    </div>
  );
}

export interface ChipOption<T extends string> {
  id: T;
  label: string;
  count?: number;
}

/** A "Filter" button that opens a short list of checkboxes with live counts. Escape or a click outside closes it. */
export function FilterMenu<T extends string>({ options, active, onToggle, onClear, label }: { options: Array<ChipOption<T>>; active: ReadonlySet<T>; onToggle: (id: T) => void; onClear: () => void; label: string }) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  const panelId = useId();

  useEffect(() => {
    if (!open) return;
    const onDown = (event: MouseEvent) => {
      if (root.current && !root.current.contains(event.target as Node)) setOpen(false);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        setOpen(false);
        button.current?.focus();
      }
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey, true);
    };
  }, [open]);

  return (
    <div className="filter-menu" ref={root}>
      <button ref={button} type="button" className="btn-secondary" aria-expanded={open} aria-controls={open ? panelId : undefined} onClick={() => setOpen(!open)}>
        <ListFilter size={16} aria-hidden="true" />
        {label}
        {active.size > 0 ? <span className="count-badge">{active.size}</span> : null}
        <ChevronDown size={14} aria-hidden="true" />
      </button>
      {open ? (
        <div className="filter-panel" id={panelId} role="group" aria-label={label}>
          {options.map((o) => (
            <label className="filter-option" key={o.id}>
              <input type="checkbox" checked={active.has(o.id)} onChange={() => onToggle(o.id)} />
              {o.label}
              {o.count !== undefined ? <span className="count">{o.count}</span> : null}
            </label>
          ))}
          {active.size > 0 ? (
            <button type="button" className="btn-ghost filter-clear" onClick={onClear}>
              {t("games.filter.clear")}
            </button>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

export function SortSelect<T extends string>({ value, options, onChange, label }: { value: T; options: Array<{ id: T; label: string }>; onChange: (value: T) => void; label: string }) {
  const id = useId();
  return (
    <div>
      <label htmlFor={id} className="sr-only">
        {label}
      </label>
      <select id={id} className="sort-select" value={value} onChange={(e) => onChange(e.target.value as T)}>
        {options.map((o) => (
          <option key={o.id} value={o.id}>
            {`${label}: ${o.label}`}
          </option>
        ))}
      </select>
    </div>
  );
}

export function ViewToggle({ mode, onChange }: { mode: "grid" | "list"; onChange: (mode: "grid" | "list") => void }) {
  return (
    <Segmented role="group" aria-label={t("games.view.label")}>
      <button type="button" aria-pressed={mode === "list"} onClick={() => onChange("list")}>
        <List size={16} aria-hidden="true" /> {t("games.view.list")}
      </button>
      <button type="button" aria-pressed={mode === "grid"} onClick={() => onChange("grid")}>
        <LayoutGrid size={16} aria-hidden="true" /> {t("games.view.grid")}
      </button>
    </Segmented>
  );
}
