// src/hooks/useSources.ts
// ./src/hooks/useSources.ts
/** Owns source CRUD, import, ordering, and starter-catalog state. */
import { useState, useMemo, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import type { SourceRecord } from "../app-types";
import { emptySource } from "../source-utils";

/** The readable text of whatever a command rejected with (the engine's errors are objects with a message). */
function errorText(error: unknown): string {
  if (typeof error === "object" && error !== null && "message" in error) {
    return String((error as { message: unknown }).message);
  }
  return String(error);
}

export function useSources(
  addLog: (message: string, type?: "info" | "warn" | "error" | "success") => void,
  loadInstallPlans: () => Promise<void>,
) {
  const [sources, setSources] = useState<SourceRecord[]>([]);
  const [filteredSourceQuery, setFilteredSourceQuery] = useState("");
  const [selectedSourceIds, setSelectedSourceIds] = useState<string[]>([]);
  const [sourceDraft, setSourceDraft] = useState<SourceRecord>(emptySource());
  const [editingSourceId, setEditingSourceId] = useState<string | null>(null);
  const [showSourceEditor, setShowSourceEditor] = useState(false);
  const [rawSources, setRawSources] = useState("");
  const [showRawEditor, setShowRawEditor] = useState(false);
  const [showStarterSourcesModal, setShowStarterSourcesModal] = useState(false);
  const starterChoicePrompted = useRef(false);

  const filteredSources = useMemo(
    () =>
      sources.filter((source) =>
        `${source.name} ${source.id}`.toLowerCase().includes(filteredSourceQuery.toLowerCase()),
      ),
    [sources, filteredSourceQuery],
  );

  const loadSources = async () => setSources(await invoke<SourceRecord[]>("cmd_list_sources"));

  /**
   * Refreshes the install plans in the background. Building them can start a full online check of every source, which takes a while, so a
   * dialog or button must never wait for it: the list is already saved and shown, and the plans fill in when they are ready.
   */
  const refreshPlans = () => {
    loadInstallPlans().catch((error) => addLog(`Could not refresh the install plans: ${errorText(error)}`, "warn"));
  };

  const saveSource = async () => {
    const normalized: SourceRecord = {
      ...sourceDraft,
      blacklist: (sourceDraft.blacklist || []).filter(Boolean),
      source: { ...sourceDraft.source },
      alt_source: sourceDraft.alt_source?.repo ? sourceDraft.alt_source : undefined,
      payload_info:
        sourceDraft.payload_info?.folder && sourceDraft.payload_info?.pattern
          ? sourceDraft.payload_info
          : undefined,
    };
    if (!normalized.id || !normalized.name) {
      return addLog("Source id and name are required.", "warn");
    }
    if (editingSourceId) {
      await invoke("cmd_update_source", { id: editingSourceId, source: normalized });
    } else {
      await invoke("cmd_add_source", { source: normalized });
    }
    await loadSources();
    refreshPlans();
    setShowSourceEditor(false);
    setEditingSourceId(null);
    setSourceDraft(emptySource());
    addLog("Source saved.", "success");
  };

  const parseSourceUrl = async (value: string) => {
    if (!value.startsWith("http")) {
      return;
    }
    try {
      const parsed = await invoke<{ id: string; name: string; repo: string; type: string }>(
        "cmd_parse_source_url",
        { url: value },
      );
      setSourceDraft((draft) => ({
        ...draft,
        id: draft.id || parsed.id,
        name: draft.name || parsed.name,
        source: { ...(draft.source || {}), type: parsed.type, repo: parsed.repo },
      }));
      addLog(`Autofilled source metadata for ${parsed.repo}.`, "success");
    } catch {
      addLog("Could not autofill that source URL.", "warn");
    }
  };

  const saveRawSources = async () => {
    await invoke("cmd_save_sources_raw", { content: rawSources });
    await loadSources();
    setShowRawEditor(false);
    addLog("Raw sources saved.", "success");
  };

  const openRawSources = async () => {
    setRawSources(await invoke<string>("cmd_get_sources_raw"));
    setShowRawEditor(true);
  };

  const bulkDeleteSources = async () => {
    await invoke("cmd_bulk_delete_sources", { ids: selectedSourceIds });
    setSelectedSourceIds([]);
    await loadSources();
    refreshPlans();
    addLog("Selected sources deleted.", "success");
  };

  /**
   * Fills the list with the starter set; resolves with how many sources it now holds. A failure is logged and thrown again, so the dialog
   * that asked can show it in three parts (the Logs screen keeps a record, but it is never the only place the person hears about it).
   */
  const restoreDefaultSources = async (): Promise<number> => {
    try {
      const count = await invoke<number>("cmd_restore_default_sources");
      await loadSources();
      refreshPlans();
      addLog(`Added ${count} starter source(s).`, "success");
      return count;
    } catch (error) {
      addLog(`Could not set up the starter sources: ${errorText(error)}`, "error");
      throw error;
    }
  };

  /** Asks for a sources file and imports it; resolves with how many sources it held, or null when no file was chosen. Failures are logged and thrown again. */
  const importSourcesFromFile = async (): Promise<number | null> => {
    try {
      const selected = await open({
        multiple: false,
        filters: [{ name: "JSON", extensions: ["json"] }],
      });
      if (!selected) {
        return null;
      }
      const count = await invoke<number>("cmd_import_sources_file", {
        path: selected as string,
      });
      await loadSources();
      refreshPlans();
      addLog(`Imported ${count} source(s) from file.`, "success");
      return count;
    } catch (error) {
      addLog(`Could not import the sources file: ${errorText(error)}`, "error");
      throw error;
    }
  };

  return {
    sources,
    setSources,
    filteredSourceQuery,
    setFilteredSourceQuery,
    selectedSourceIds,
    setSelectedSourceIds,
    sourceDraft,
    setSourceDraft,
    editingSourceId,
    setEditingSourceId,
    showSourceEditor,
    setShowSourceEditor,
    rawSources,
    setRawSources,
    showRawEditor,
    setShowRawEditor,
    showStarterSourcesModal,
    setShowStarterSourcesModal,
    starterChoicePrompted,
    filteredSources,
    loadSources,
    saveSource,
    parseSourceUrl,
    saveRawSources,
    openRawSources,
    bulkDeleteSources,
    restoreDefaultSources,
    importSourcesFromFile,
  };
}
