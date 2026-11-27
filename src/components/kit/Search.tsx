// ./src/components/kit/Search.tsx
/** SearchBox, FilterChips, SortSelect and ViewToggle: the controls above any list of games. */
import { useId } from "react";
import { LayoutGrid, List, Search } from "lucide-react";
import { t } from "../../i18n";

export function SearchBox({ value, onChange, placeholder }: { value: string; onChange: (value: string) => void; placeholder?: string }) {
  const id = useId();
  return (
    <div className="search-box" role="search">
      <label htmlFor={id} className="sr-only">
        {t("common.search")}
      </label>
      <Search size={18} aria-hidden="true" />
      <input id={id} type="search" value={value} onChange={(e) => onChange(e.target.value)} placeholder={placeholder ?? t("games.search.placeholder")} autoComplete="off" />
    </div>
  );
}

export interface ChipOption<T extends string> {
  id: T;
  label: string;
  count?: number;
}

export function FilterChips<T extends string>({ options, active, onToggle, label }: { options: Array<ChipOption<T>>; active: ReadonlySet<T>; onToggle: (id: T) => void; label: string }) {
  return (
    <div className="chip-row" role="group" aria-label={label}>
      {options.map((o) => (
        <button key={o.id} type="button" className="chip" aria-pressed={active.has(o.id)} onClick={() => onToggle(o.id)}>
          {o.label}
          {o.count !== undefined ? ` (${o.count})` : ""}
        </button>
      ))}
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
    <div className="view-toggle" role="group" aria-label={t("games.view.grid") + " / " + t("games.view.list")}>
      <button type="button" aria-pressed={mode === "grid"} onClick={() => onChange("grid")}>
        <LayoutGrid size={16} aria-hidden="true" /> {t("games.view.grid")}
      </button>
      <button type="button" aria-pressed={mode === "list"} onClick={() => onChange("list")}>
        <List size={16} aria-hidden="true" /> {t("games.view.list")}
      </button>
    </div>
  );
}
