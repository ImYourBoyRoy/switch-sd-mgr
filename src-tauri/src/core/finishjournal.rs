// ./src-tauri/src/core/finishjournal.rs
//! The finish journal: remembers the changes whose second half runs AFTER the delta was applied.
//! Operational Notes: a move and the removal of a game stored on the memory card both write the
//! memory card's files directly, which a delta cannot cover, so they have a finish step
//! (`move_finish`, `uninstall_finish`) that runs once the delta is on the card. Two things need a
//! record of them:
//! * a removal's finish must know WHAT to delete from the card (the title ids and content ids), and
//!   the console records that named them are gone by then, so the build writes them here first;
//! * once a finish ran, the old files are gone, so the undo file of that delta (kept only as the
//!   card writer's low-level safety net) would put back records that point at missing files. The
//!   journal recognises such an undo file by a fingerprint of what its delta leaves on the card
//!   (offsets, lengths and new hashes; an undo file has the same value over its OLD hashes), never
//!   by a name, and `apply_delta` refuses it in plain words.
//!
//! The file is JSON (`<backups>/finish-journal.json`), written atomically and owner-only. A damaged
//! file is an error, never guessed at. Nothing here touches a card.
use super::overlay::DeltaManifest;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

const VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Move,
    Uninstall,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub kind: Kind,
    /// Label of the card the change was built for (None for an image file).
    pub label: Option<String>,
    /// 16 hex digits of the application.
    pub application_id: String,
    /// A move: where the game was moved to, `nand` or `sd`.
    #[serde(default)]
    pub to: Option<String>,
    /// A removal: the title ids whose records the delta removes.
    #[serde(default)]
    pub titles: Vec<String>,
    /// A removal: the content ids (32 hex digits) the finish deletes from the memory card.
    #[serde(default)]
    pub content: Vec<String>,
    pub built_at: u64,
    #[serde(default)]
    pub delta_path: Option<String>,
    #[serde(default)]
    pub delta_id: Option<String>,
    /// Fingerprint of the bytes the delta leaves on the card (see `fingerprint_new`).
    #[serde(default)]
    pub result_fingerprint: Option<String>,
    /// Set when the finish step completed (the card's old files were removed).
    #[serde(default)]
    pub finished_at: Option<u64>,
}

impl Entry {
    /// For a move: the storage the game came from (`nand` or `sd`).
    pub fn from_storage(&self) -> &'static str {
        if self.to.as_deref() == Some("sd") {
            "nand"
        } else {
            "sd"
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Journal {
    pub version: u32,
    pub entries: Vec<Entry>,
}

impl Default for Journal {
    fn default() -> Self {
        Self {
            version: VERSION,
            entries: Vec::new(),
        }
    }
}

fn digest(rows: impl Iterator<Item = (u64, u64, String)>) -> String {
    let mut hasher = Sha256::new();
    for (offset, length, hash) in rows {
        hasher.update(offset.to_le_bytes());
        hasher.update(length.to_le_bytes());
        hasher.update(hash.as_bytes());
    }
    hasher.finalize()[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// What a delta leaves on the card: its ranges with their NEW hashes.
pub fn fingerprint_new(manifest: &DeltaManifest) -> String {
    digest(
        manifest
            .ranges
            .iter()
            .map(|r| (r.offset, r.length, r.new_sha256.clone())),
    )
}

/// What an undo file expects to find on the card: its ranges with their OLD hashes. An undo file
/// of delta D has the same fingerprint here as D has from `fingerprint_new`.
pub fn fingerprint_old(manifest: &DeltaManifest) -> String {
    digest(
        manifest
            .ranges
            .iter()
            .map(|r| (r.offset, r.length, r.old_sha256.clone())),
    )
}

/// The delta a build wrote: (path, delta id, manifest).
pub type BuiltDelta<'a> = (&'a str, &'a str, &'a DeltaManifest);

fn same_card(entry: &Entry, label: Option<&str>) -> bool {
    match (&entry.label, label) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        (None, None) => true,
        _ => false,
    }
}

impl Journal {
    /// A missing file is an empty journal; a damaged one is an error (it is a safety record).
    pub fn load(path: &Path) -> Result<Self, String> {
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| {
                format!(
                    "the finish journal {} is damaged ({e}); move it aside to start a new one",
                    path.display()
                )
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!(
                "cannot read the finish journal {}: {e}",
                path.display()
            )),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let fail =
            |e: std::io::Error| format!("cannot write the finish journal {}: {e}", path.display());
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(fail)?;
        }
        let text = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        let temporary = path.with_extension("json.tmp");
        write_private(&temporary, &text).map_err(fail)?;
        std::fs::rename(&temporary, path).map_err(fail)
    }

    fn push(&mut self, mut entry: Entry, delta: Option<BuiltDelta<'_>>) -> String {
        entry.id = format!(
            "{}-{}-{}",
            entry.built_at,
            entry.application_id,
            self.entries.len() + 1
        );
        entry.delta_path = delta.map(|(p, _, _)| p.to_string());
        entry.delta_id = delta.map(|(_, i, _)| i.to_string());
        entry.result_fingerprint = delta.map(|(_, _, m)| fingerprint_new(m));
        let id = entry.id.clone();
        self.entries.push(entry);
        id
    }

    /// Records a built move. Returns the new entry's id.
    pub fn record_move(
        &mut self,
        label: Option<&str>,
        application_id: &str,
        to: &str,
        delta: Option<BuiltDelta<'_>>,
        now: u64,
    ) -> String {
        self.push(
            Entry {
                id: String::new(),
                kind: Kind::Move,
                label: label.map(str::to_string),
                application_id: application_id.to_string(),
                to: Some(to.to_string()),
                titles: Vec::new(),
                content: Vec::new(),
                built_at: now,
                delta_path: None,
                delta_id: None,
                result_fingerprint: None,
                finished_at: None,
            },
            delta,
        )
    }

    /// Records a built removal whose card files are still to be deleted by the finish step.
    pub fn record_uninstall(
        &mut self,
        label: Option<&str>,
        application_id: &str,
        titles: Vec<String>,
        content: Vec<String>,
        delta: Option<BuiltDelta<'_>>,
        now: u64,
    ) -> String {
        self.push(
            Entry {
                id: String::new(),
                kind: Kind::Uninstall,
                label: label.map(str::to_string),
                application_id: application_id.to_string(),
                to: None,
                titles,
                content,
                built_at: now,
                delta_path: None,
                delta_id: None,
                result_fingerprint: None,
                finished_at: None,
            },
            delta,
        )
    }

    /// Marks the newest unfinished move of the application to `to` on this card as finished.
    /// Returns the entry, None when no built move was recorded for it (for example a move made with
    /// the command line).
    pub fn record_move_finished(
        &mut self,
        label: Option<&str>,
        application_id: &str,
        to: &str,
        now: u64,
    ) -> Option<Entry> {
        let index = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                e.kind == Kind::Move
                    && same_card(e, label)
                    && e.application_id == application_id
                    && e.to.as_deref() == Some(to)
                    && e.finished_at.is_none()
            })
            .max_by_key(|(_, e)| e.built_at)
            .map(|(i, _)| i)?;
        self.entries[index].finished_at = Some(now);
        Some(self.entries[index].clone())
    }

    /// The newest removal on this card that still has card files to delete and names `title` (a title
    /// id or the application id).
    pub fn pending_uninstall(&self, label: Option<&str>, title: &str) -> Option<&Entry> {
        self.entries
            .iter()
            .filter(|e| {
                e.kind == Kind::Uninstall
                    && e.finished_at.is_none()
                    && same_card(e, label)
                    && (e.application_id == title || e.titles.iter().any(|t| t == title))
            })
            .max_by_key(|e| e.built_at)
    }

    /// Marks every unfinished removal on this card that names one of `titles` as finished (an older
    /// one that was undone before it was finished is stale the moment the game is removed again).
    pub fn record_uninstall_finished(
        &mut self,
        label: Option<&str>,
        titles: &[String],
        now: u64,
    ) -> usize {
        let mut marked = 0;
        for e in &mut self.entries {
            if e.kind == Kind::Uninstall
                && e.finished_at.is_none()
                && same_card(e, label)
                && e.titles.iter().any(|t| titles.contains(t))
            {
                e.finished_at = Some(now);
                marked += 1;
            }
        }
        marked
    }

    /// The finished change an undo file belongs to, if any: the undo file expects exactly the bytes
    /// that the delta left behind.
    pub fn finished_entry_of_undo(&self, undo: &DeltaManifest) -> Option<&Entry> {
        if undo.kind != "undo" {
            return None;
        }
        let fingerprint = fingerprint_old(undo);
        self.entries.iter().find(|e| {
            e.finished_at.is_some() && e.result_fingerprint.as_deref() == Some(fingerprint.as_str())
        })
    }
}

#[cfg(unix)]
fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(data)?;
    file.sync_all()
}

#[cfg(not(unix))]
fn write_private(path: &Path, data: &[u8]) -> std::io::Result<()> {
    std::fs::write(path, data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::deltaapply::undo_manifest;
    use crate::core::overlay::{DeltaRange, DeltaTarget};

    fn manifest(new_seed: &str) -> DeltaManifest {
        DeltaManifest {
            format: 1,
            kind: "install".into(),
            created: 7,
            tool: "t".into(),
            description: "move".into(),
            target: DeltaTarget {
                label: Some("SWITCHTEST".into()),
                source: "block_device".into(),
                device_size: 1,
                mbr_signature: "x".into(),
                first_sector_sha256: "y".into(),
                base_offset: 0,
                layout: None,
            },
            window: [0, 100],
            partitions: Vec::new(),
            ranges: vec![
                DeltaRange {
                    offset: 0,
                    length: 512,
                    data_offset: 0,
                    old_sha256: "old0".into(),
                    new_sha256: format!("{new_seed}0"),
                },
                DeltaRange {
                    offset: 4096,
                    length: 512,
                    data_offset: 512,
                    old_sha256: "old1".into(),
                    new_sha256: format!("{new_seed}1"),
                },
            ],
            total_bytes: 1024,
        }
    }

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "switch-sd-mgr-journal-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("finish-journal.json")
    }

    #[test]
    fn an_undo_file_has_the_same_fingerprint_as_the_delta_it_undoes_and_no_other() {
        let delta = manifest("new");
        let undo = undo_manifest(&delta);
        assert_eq!(fingerprint_new(&delta), fingerprint_old(&undo));
        assert_ne!(fingerprint_new(&manifest("other")), fingerprint_old(&undo));
        assert_ne!(fingerprint_old(&delta), fingerprint_new(&delta));
    }

    #[test]
    fn a_finished_move_makes_its_undo_file_recognisable_and_an_unfinished_one_does_not() {
        let delta = manifest("new");
        let undo = undo_manifest(&delta);
        let mut journal = Journal::default();
        let id = journal.record_move(
            Some("SWITCHTEST"),
            "0100000000001000",
            "nand",
            Some(("/d/a.delta", "abc", &delta)),
            100,
        );
        assert!(
            journal.finished_entry_of_undo(&undo).is_none(),
            "before the finish the undo file is fine to apply"
        );
        let entry = journal
            .record_move_finished(Some("switchtest"), "0100000000001000", "nand", 200)
            .unwrap();
        assert_eq!(entry.id, id);
        assert_eq!(entry.from_storage(), "sd");
        assert_eq!(journal.finished_entry_of_undo(&undo).unwrap().id, id);
        // A delta (not an undo file) is never matched, nor an undo of something else.
        assert!(journal.finished_entry_of_undo(&delta).is_none());
        assert!(
            journal
                .finished_entry_of_undo(&undo_manifest(&manifest("x")))
                .is_none()
        );
        // Finishing twice, or on another card, finds nothing.
        assert!(
            journal
                .record_move_finished(Some("SWITCHTEST"), "0100000000001000", "nand", 300)
                .is_none()
        );
        assert!(
            journal
                .record_move_finished(Some("OTHER"), "0100000000001000", "nand", 300)
                .is_none()
        );
    }

    #[test]
    fn a_pending_removal_is_found_by_any_of_its_titles_and_finishing_it_arms_the_undo_gate() {
        let delta = manifest("gone");
        let undo = undo_manifest(&delta);
        let mut journal = Journal::default();
        let titles = vec![
            "0100000000001000".to_string(),
            "0100000000001800".to_string(),
        ];
        let id = journal.record_uninstall(
            Some("SWITCHTEST"),
            "0100000000001000",
            titles.clone(),
            vec!["aa".repeat(16)],
            Some(("/d/u.delta", "id", &delta)),
            50,
        );
        for title in ["0100000000001000", "0100000000001800"] {
            let found = journal
                .pending_uninstall(Some("SWITCHTEST"), title)
                .unwrap();
            assert_eq!(found.id, id);
            assert_eq!(found.content, vec!["aa".repeat(16)]);
        }
        assert!(
            journal
                .pending_uninstall(Some("OTHER"), "0100000000001000")
                .is_none()
        );
        assert!(
            journal
                .pending_uninstall(None, "0100000000001000")
                .is_none()
        );
        assert!(
            journal
                .pending_uninstall(Some("SWITCHTEST"), "0100000000009000")
                .is_none()
        );
        // Not finished: the undo file may still be used (the card's files are all still there).
        assert!(journal.finished_entry_of_undo(&undo).is_none());
        assert_eq!(
            journal.record_uninstall_finished(Some("SWITCHTEST"), &titles, 60),
            1
        );
        assert!(
            journal
                .pending_uninstall(Some("SWITCHTEST"), "0100000000001000")
                .is_none()
        );
        let refused = journal.finished_entry_of_undo(&undo).unwrap();
        assert_eq!(refused.kind, Kind::Uninstall);
        assert_eq!(
            journal.record_uninstall_finished(Some("SWITCHTEST"), &titles, 70),
            0
        );
    }

    #[test]
    fn the_file_round_trips_atomically_is_private_and_a_damaged_one_is_reported() {
        let path = temp("file");
        assert!(Journal::load(&path).unwrap().entries.is_empty());
        let mut journal = Journal::default();
        journal.record_move(None, "01", "sd", None, 1);
        journal.save(&path).unwrap();
        assert!(!path.with_extension("json.tmp").exists());
        assert_eq!(Journal::load(&path).unwrap().entries.len(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        std::fs::write(&path, b"{nope").unwrap();
        assert!(Journal::load(&path).unwrap_err().contains("damaged"));
    }
}
