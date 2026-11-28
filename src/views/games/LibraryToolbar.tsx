// ./src/views/games/LibraryToolbar.tsx
/** One quiet toolbar above the game list: search, filter menu with live counts, folder, sort and "group by". Shared by the Game library screen. */
import { t } from "../../i18n";
import type { StringKey } from "../../i18n";
import type { LibraryCounts, LibraryFilterId, LibraryGroup, LibrarySort } from "../../api/types";
import { FilterMenu, SearchBox, SortSelect } from "../../components/kit";
import { CARD_FILTERS, LIBRARY_FILTERS } from "./libraryModel";

export interface LibraryToolbarProps {
  query: string;
  onQuery: (value: string) => void;
  filters: ReadonlySet<LibraryFilterId>;
  onToggleFilter: (id: LibraryFilterId) => void;
  onClearFilters: () => void;
  counts: LibraryCounts;
  /** The card filters (On this card, Not on this card) only make sense when games are compared with a card. */
  withCard: boolean;
  sort: LibrarySort;
  onSort: (value: LibrarySort) => void;
  group: LibraryGroup;
  onGroup: (value: LibraryGroup) => void;
  folders: Array<{ label: string; games: number }>;
  folder: string;
  onFolder: (value: string) => void;
  /** "520 games" or "12 of 520 games", kept in the toolbar's own row. */
  countText: string;
}

export function LibraryToolbar({ query, onQuery, filters, onToggleFilter, onClearFilters, counts, withCard, sort, onSort, group, onGroup, folders, folder, onFolder, countText }: LibraryToolbarProps) {
  const options = LIBRARY_FILTERS.filter((id) => withCard || !CARD_FILTERS.includes(id))
    .filter((id) => counts[id] > 0 || filters.has(id))
    .map((id) => ({ id, label: t(`library.filter.${id}` as StringKey), count: counts[id] }));
  return (
    <div className="toolbar lib-toolbar">
      <SearchBox value={query} onChange={onQuery} placeholder={t("library.search")} />
      <FilterMenu<LibraryFilterId> label={t("library.filter.button")} active={filters} onToggle={onToggleFilter} onClear={onClearFilters} options={options} />
      {folders.length > 1 ? (
        <div>
          <label htmlFor="library-folder" className="sr-only">
            {t("library.filter.folder")}
          </label>
          <select id="library-folder" className="sort-select" value={folder} onChange={(e) => onFolder(e.target.value)}>
            <option value="">{t("library.filter.folder.all")}</option>
            {folders.map((f) => (
              <option key={f.label} value={f.label}>
                {`${f.label} (${f.games})`}
              </option>
            ))}
          </select>
        </div>
      ) : null}
      <SortSelect<LibrarySort>
        label={t("library.sort.label")}
        value={sort}
        onChange={onSort}
        options={[
          { id: "name", label: t("library.sort.name") },
          { id: "newest", label: t("library.sort.newest") },
          { id: "size", label: t("library.sort.size") },
        ]}
      />
      <span className="toolbar-end lib-toolbar-end">
        <span className="lib-count" aria-live="polite">
          {countText}
        </span>
        <SortSelect<LibraryGroup>
          label={t("library.group.label")}
          value={group}
          onChange={onGroup}
          options={[
            { id: "none", label: t("library.group.none") },
            { id: "letter", label: t("library.group.letter") },
            { id: "folder", label: t("library.group.folder") },
            { id: "status", label: t("library.group.status") },
          ]}
        />
      </span>
    </div>
  );
}
