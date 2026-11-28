// ./src/views/SourcesView.tsx
/** Source catalog editor, ordering controls, and repository actions. */
import { useState } from "react";
import type { Dispatch, SetStateAction } from "react";
import { ArrowDown, ArrowUp, ExternalLink, FileCode, GripVertical, Plus, Search, Sparkles, Trash2 } from "lucide-react";
import { EmptyStateCard, PageHeader } from "../components/ui";
import { ConfirmDialog } from "../components/kit";
import { t } from "../i18n";
import type { SourceRecord } from "../app-types";
import { repoUrlForSource } from "../source-utils";

interface SourcesViewProps {
  allSources: SourceRecord[];
  filteredSources: SourceRecord[];
  filteredSourceQuery: string;
  setFilteredSourceQuery: (value: string) => void;
  selectedSourceIds: string[];
  setSelectedSourceIds: Dispatch<SetStateAction<string[]>>;
  bulkDeleteSources: () => void;
  openRawSources: () => void;
  openAddSource: () => void;
  openEditSource: (source: SourceRecord) => void;
  deleteSource: (id: string) => Promise<void>;
  moveSourcePriority: (source: SourceRecord, direction: "up" | "down") => void;
  reorderSources: (draggedId: string, targetId: string) => Promise<void>;
  openExternal: (url: string) => void;
  openStarterSources: () => void;
}

export function SourcesView({
  allSources,
  filteredSources,
  filteredSourceQuery,
  setFilteredSourceQuery,
  selectedSourceIds,
  setSelectedSourceIds,
  bulkDeleteSources,
  openRawSources,
  openAddSource,
  openEditSource,
  deleteSource,
  moveSourcePriority,
  reorderSources,
  openExternal,
  openStarterSources,
}: SourcesViewProps) {
  const [draggedId, setDraggedId] = useState<string | null>(null);
  const [dropTargetId, setDropTargetId] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<{ kind: "one"; id: string; name: string } | { kind: "many" } | null>(null);
  const noSources = filteredSources.length === 0 && !filteredSourceQuery.trim();
  const dragEnabled = !filteredSourceQuery.trim() && allSources.length > 1;

  return (
    <section className="view fade-in">
      <PageHeader
        title="Sources"
        subtitle="Manage portable source definitions with URL autofill, blacklist rules, install ordering, and starter-source recovery."
        actions={
          <div className="button-row compact-row">
            <button className="btn-secondary" onClick={openStarterSources}>
              <Sparkles size={16} />
              Choose source setup
            </button>
            <button className="btn-secondary" onClick={openRawSources}>
              <FileCode size={16} />
              Raw JSON
            </button>
            <button className="btn-primary" onClick={openAddSource}>
              <Plus size={16} />
              Add source
            </button>
          </div>
        }
      />
      <div className="toolbar">
        <div className="search-box">
          <Search size={16} />
          <input
            value={filteredSourceQuery}
            onChange={(e) => setFilteredSourceQuery(e.target.value)}
            placeholder="Search sources"
          />
        </div>
        {filteredSourceQuery.trim() ? (
          <small className="inline-helper">Clear the search filter to drag and drop the full source order.</small>
        ) : dragEnabled ? (
          <small className="inline-helper">Drag the grip handle to reorder sources. Core install phases still stay pinned first.</small>
        ) : null}
        <button className="btn-danger" disabled={!selectedSourceIds.length} onClick={() => setConfirm({ kind: "many" })}>
          <Trash2 size={16} />
          Delete selected
        </button>
      </div>

      {noSources ? (
        <EmptyStateCard
          title="No sources yet"
          description="Paste a GitHub or Codeberg URL to auto-fill a source, import an existing JSON file, or load the bundled starter list for a clean baseline."
          actions={
            <div className="button-row compact-row">
              <button className="btn-primary" onClick={openStarterSources}>
                Choose source setup
              </button>
              <button className="btn-secondary" onClick={openAddSource}>
                Add source manually
              </button>
            </div>
          }
        />
      ) : (
        <ul className="source-table" aria-label={t("sources.list")}>
          {filteredSources.map((source) => {
            const repoUrl = repoUrlForSource(source);
            const blacklisted = (source.blacklist || []).length;
            return (
              // Drag and drop is a pointer extra; keyboard and screen reader users reorder with the "Move earlier / later" buttons in the row.
              // eslint-disable-next-line jsx-a11y/no-noninteractive-element-interactions
              <li
                key={source.id}
                className={`source-row ${draggedId === source.id ? "dragging" : ""} ${dropTargetId === source.id ? "drop-target" : ""}`}
                draggable={dragEnabled}
                onDragStart={() => {
                  if (dragEnabled) setDraggedId(source.id);
                }}
                onDragEnd={() => {
                  setDraggedId(null);
                  setDropTargetId(null);
                }}
                onDragOver={(event) => {
                  if (!dragEnabled || draggedId === source.id) return;
                  event.preventDefault();
                  setDropTargetId(source.id);
                }}
                onDragLeave={() => {
                  if (dropTargetId === source.id) setDropTargetId(null);
                }}
                onDrop={async (event) => {
                  event.preventDefault();
                  if (!dragEnabled || !draggedId || draggedId === source.id) {
                    setDropTargetId(null);
                    return;
                  }
                  await reorderSources(draggedId, source.id);
                  setDraggedId(null);
                  setDropTargetId(null);
                }}
              >
                <input
                  type="checkbox"
                  aria-label={t("sources.select", { name: source.name })}
                  checked={selectedSourceIds.includes(source.id)}
                  onChange={(e) => setSelectedSourceIds((prev) => (e.target.checked ? [...prev, source.id] : prev.filter((item) => item !== source.id)))}
                />
                <span className={`source-handle ${dragEnabled ? "draggable" : "disabled"}`} title={dragEnabled ? "Drag to reorder source priority" : "Drag-and-drop is available when the full list is visible"} aria-hidden="true">
                  <GripVertical size={16} />
                </span>
                <div className="card-title-stack">
                  <strong>{source.name}</strong>
                  <small>{repoUrl || source.source?.repo || source.id}</small>
                  {blacklisted ? <small>{t("sources.blacklist", { count: blacklisted })}</small> : null}
                </div>
                <div className="status-stack">
                  <span className={`status-pill ${source._installed ? "up_to_date" : "not_installed"}`}>{source._installed ? t("sources.installed", { version: source._installed_version || "" }) : t("sources.notInstalled")}</span>
                  <small>
                    {source.install_dir || "Default smart path"} · {source.install_phase || "standard"} · #{source.install_priority ?? 1000}
                  </small>
                </div>
                <div className="source-card-actions">
                  <button type="button" className="btn-ghost icon-only" onClick={() => moveSourcePriority(source, "up")} title="Move earlier in the install order" aria-label={t("sources.up", { name: source.name })}>
                    <ArrowUp size={16} aria-hidden="true" />
                  </button>
                  <button type="button" className="btn-ghost icon-only" onClick={() => moveSourcePriority(source, "down")} title="Move later in the install order" aria-label={t("sources.down", { name: source.name })}>
                    <ArrowDown size={16} aria-hidden="true" />
                  </button>
                  {repoUrl ? (
                    <button type="button" className="btn-ghost icon-only" onClick={() => openExternal(repoUrl)} title={t("sources.openRepo")} aria-label={t("sources.openRepoFor", { name: source.name })}>
                      <ExternalLink size={16} aria-hidden="true" />
                    </button>
                  ) : null}
                  <button type="button" className="btn-secondary" onClick={() => openEditSource(source)}>
                    {t("common.edit")}
                  </button>
                  <button type="button" className="btn-danger" onClick={() => setConfirm({ kind: "one", id: source.id, name: source.name })}>
                    {t("common.delete")}
                  </button>
                </div>
              </li>
            );
          })}
        </ul>
      )}
      {confirm ? (
        <ConfirmDialog
          title={confirm.kind === "one" ? t("sources.confirm.one", { name: confirm.name }) : t("sources.confirm.many", { count: selectedSourceIds.length })}
          body={t("sources.confirm.body")}
          confirmLabel={t("common.delete")}
          cancelLabel={t("sources.keep")}
          danger
          onCancel={() => setConfirm(null)}
          onConfirm={() => {
            const asked = confirm;
            setConfirm(null);
            if (asked.kind === "one") void deleteSource(asked.id);
            else bulkDeleteSources();
          }}
        />
      ) : null}
    </section>
  );
}
