// ./src-tauri/src/core/inimerge.rs
//! Merges a user's settings into the INI a new release ships. Operational Notes: the new file is
//! the base, so new options, sections and documentation arrive. Every setting the user had
//! switched on keeps its value. A user setting the new file no longer has is not lost: it is
//! kept as a comment that says so. Only `.ini` files under `config/` and `atmosphere/config/`
//! are merged; everything else a release ships simply replaces the old file.
use super::ini_parser::SwitchIni;
use super::utils;
use anyhow::Result;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct MergeReport {
    /// User settings that replaced a different default in the new file.
    pub kept_user_values: usize,
    /// "[section] key = value" for user settings the new file does not have any more.
    pub retained_removed: Vec<String>,
    /// "[section] key" for options the new file has and the old one did not.
    pub new_options: Vec<String>,
}

impl MergeReport {
    pub fn is_noop(&self) -> bool {
        self.kept_user_values == 0
            && self.retained_removed.is_empty()
            && self.new_options.is_empty()
    }
}

fn has_key(ini: &SwitchIni, section: &str, key: &str) -> bool {
    ini.get_value(section, key).is_some()
}

/// Returns the merged text and what happened. `new_text` is the release's file, `old_text` the
/// user's current file.
pub fn merge_user_settings(new_text: &str, old_text: &str) -> Result<(String, MergeReport)> {
    let mut merged = SwitchIni::from_text(PathBuf::from("merged.ini"), new_text)?;
    let old = SwitchIni::from_text(PathBuf::from("old.ini"), old_text)?;
    let mut report = MergeReport::default();
    let mut orphan_sections: Vec<(String, Vec<(String, String)>)> = Vec::new();

    for section in &old.sections_order {
        let Some(entries) = old.sections.get(section) else {
            continue;
        };
        let mut ordered: Vec<_> = entries.iter().collect();
        ordered.sort_by_key(|(_, entry)| entry.line_idx);
        let mut orphans: Vec<(String, String)> = Vec::new();
        for (key, entry) in ordered {
            if !entry.enabled {
                continue;
            }
            let present_in_new = has_key(&merged, section, key);
            if present_in_new {
                let differs = merged
                    .get_value(section, key)
                    .is_none_or(|current| !current.enabled || current.value != entry.value);
                if differs {
                    merged.set_value(
                        section,
                        key,
                        &entry.value,
                        entry.value_type.as_deref(),
                        true,
                    );
                    report.kept_user_values += 1;
                }
            } else if merged.has_section(section) {
                merged.append_to_section(
                    section,
                    &format!(
                        "; kept from your previous config (no longer in the new default): {key} = {}",
                        entry.raw_value
                    ),
                );
                report
                    .retained_removed
                    .push(format!("[{section}] {key} = {}", entry.raw_value));
            } else {
                orphans.push((key.clone(), entry.raw_value.clone()));
            }
        }
        if !orphans.is_empty() {
            orphan_sections.push((section.clone(), orphans));
        }
    }

    for (section, orphans) in orphan_sections {
        let mut block = vec![
            String::new(),
            format!(
                "; kept from your previous config (section no longer in the new default): [{section}]"
            ),
        ];
        for (key, raw) in orphans {
            block.push(format!("; {key} = {raw}"));
            report
                .retained_removed
                .push(format!("[{section}] {key} = {raw}"));
        }
        merged.push_lines(block);
    }

    for section in &merged.sections_order {
        let Some(entries) = merged.sections.get(section) else {
            continue;
        };
        for key in entries.keys() {
            if !has_key(&old, section, key) {
                report.new_options.push(format!("[{section}] {key}"));
            }
        }
    }
    report.new_options.sort();
    report.retained_removed.sort();
    Ok((merged.to_text(), report))
}

/// Config files that are merged instead of replaced.
pub fn is_mergeable(relative: &str) -> bool {
    let lower = relative.replace('\\', "/").to_lowercase();
    lower.ends_with(".ini")
        && (lower.starts_with("config/") || lower.starts_with("atmosphere/config/"))
}

/// For every staged file that is mergeable and already exists on the live card, rewrites the
/// staged copy with the user's settings merged in. Returns one human-readable note per file.
pub fn merge_staged_files(
    staged: &[PathBuf],
    stage_root: &Path,
    live_root: &Path,
) -> Result<Vec<String>> {
    let mut notes = Vec::new();
    for file in staged {
        let Ok(relative) = file.strip_prefix(stage_root) else {
            continue;
        };
        let relative = relative.to_string_lossy().replace('\\', "/");
        if !is_mergeable(&relative) {
            continue;
        }
        let live = live_root.join(&relative);
        let (Ok(new_text), Ok(old_text)) = (
            std::fs::read_to_string(file),
            std::fs::read_to_string(&live),
        ) else {
            continue;
        };
        let (merged, report) = match merge_user_settings(&new_text, &old_text) {
            Ok(result) => result,
            Err(_) => continue,
        };
        if merged != new_text {
            utils::atomic_write(file, merged.as_bytes())?;
        }
        if !report.is_noop() {
            notes.push(format!(
                "{relative}: kept {} of your setting(s), {} new option(s), {} old setting(s) kept as comments",
                report.kept_user_values,
                report.new_options.len(),
                report.retained_removed.len()
            ));
        }
    }
    Ok(notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_values_win_and_new_options_arrive() {
        let new = "[options]\n; docs\nauto_patch=1\nbrand_new=7\n\n[fs]\nverify=0\n";
        let old = "[options]\nauto_patch=0\n\n[fs]\nverify=0\n";
        let (merged, report) = merge_user_settings(new, old).unwrap();
        let ini = SwitchIni::from_text("m.ini".into(), &merged).unwrap();
        assert_eq!(ini.get_value("options", "auto_patch").unwrap().value, "0");
        assert_eq!(ini.get_value("options", "brand_new").unwrap().value, "7");
        assert!(
            merged.contains("; docs"),
            "the new file's documentation is kept"
        );
        assert_eq!(report.kept_user_values, 1);
        assert_eq!(report.new_options, vec!["[options] brand_new"]);
        assert!(report.retained_removed.is_empty());
    }

    #[test]
    fn settings_the_new_default_dropped_are_kept_as_comments_not_lost() {
        let new = "[options]\nauto_patch=1\n";
        let old = "[options]\nauto_patch=1\nold_flag=5\n\n[retired]\nsetting=abc\n";
        let (merged, report) = merge_user_settings(new, old).unwrap();
        assert!(merged.contains(
            "; kept from your previous config (no longer in the new default): old_flag = 5"
        ));
        assert!(merged.contains("; setting = abc"));
        let ini = SwitchIni::from_text("m.ini".into(), &merged).unwrap();
        assert!(
            ini.get_value("options", "old_flag").is_none(),
            "must not be live in the new file"
        );
        assert!(!ini.has_section("retired"));
        assert_eq!(report.retained_removed.len(), 2);
    }

    #[test]
    fn a_user_enabling_a_commented_default_is_honoured_and_commented_user_lines_are_not() {
        let new = "[a]\n; opt = 1\n; other = 2\n";
        let old = "[a]\nopt = 9\n; other = 3\n";
        let (merged, _) = merge_user_settings(new, old).unwrap();
        let ini = SwitchIni::from_text("m.ini".into(), &merged).unwrap();
        let opt = ini.get_value("a", "opt").unwrap();
        assert!(opt.enabled);
        assert_eq!(opt.value, "9");
        assert!(!ini.get_value("a", "other").unwrap().enabled);
    }

    #[test]
    fn typed_switch_values_keep_their_type() {
        let new = "[atmosphere]\n; enable_htc = u8!0x0\n";
        let old = "[atmosphere]\nenable_htc = u8!0x1\n";
        let (merged, _) = merge_user_settings(new, old).unwrap();
        assert!(merged.contains("enable_htc = u8!0x1"), "{merged}");
    }

    #[test]
    fn identical_files_merge_to_a_noop() {
        let text = "[s]\nk=1\n";
        let (merged, report) = merge_user_settings(text, text).unwrap();
        assert!(report.is_noop());
        assert_eq!(merged.trim_end(), text.trim_end());
    }

    #[test]
    fn only_ini_files_under_config_folders_are_mergeable() {
        assert!(is_mergeable("config/sys-ftpd/config.ini"));
        assert!(is_mergeable("atmosphere/config/system_settings.ini"));
        assert!(!is_mergeable("config/fusecheck/fusecheck_db.txt"));
        assert!(!is_mergeable("bootloader/hekate_ipl.ini"));
        assert!(!is_mergeable("atmosphere/config_templates/exosphere.ini"));
        assert!(!is_mergeable("switch/app/config.ini"));
    }

    #[test]
    fn staged_files_are_merged_against_the_live_card() {
        let root =
            std::env::temp_dir().join(format!("switch-sd-mgr-inimerge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let stage = root.join("stage");
        let live = root.join("live");
        std::fs::create_dir_all(stage.join("config/app")).unwrap();
        std::fs::create_dir_all(live.join("config/app")).unwrap();
        std::fs::write(stage.join("config/app/config.ini"), "[a]\nport=21\nnew=1\n").unwrap();
        std::fs::write(live.join("config/app/config.ini"), "[a]\nport=5000\n").unwrap();
        std::fs::write(stage.join("config/app/data.txt"), "release data").unwrap();
        std::fs::write(live.join("config/app/data.txt"), "old data").unwrap();
        let staged = vec![
            stage.join("config/app/config.ini"),
            stage.join("config/app/data.txt"),
        ];
        let notes = merge_staged_files(&staged, &stage, &live).unwrap();
        let merged = std::fs::read_to_string(stage.join("config/app/config.ini")).unwrap();
        let data = std::fs::read_to_string(stage.join("config/app/data.txt")).unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            merged.contains("port = 5000") || merged.contains("port=5000"),
            "{merged}"
        );
        assert!(merged.contains("new=1"));
        assert_eq!(
            data, "release data",
            "non-ini files are replaced by the release"
        );
        assert_eq!(notes.len(), 1);
    }
}
