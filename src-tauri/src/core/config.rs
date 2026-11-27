// ./src-tauri/src/core/config.rs
//! Workspace configuration, path resolution, and managed configuration-file helpers.
//! Operational Notes: User-provided paths are resolved against configured workspace roots
//! before filesystem access; invalid paths are returned as errors instead of being accepted.
use super::ini_parser::SwitchIni;
use super::utils;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use tracing::info;
use walkdir::WalkDir;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ConfigSettingSchema {
    #[serde(rename = "type")]
    pub kind: String,
    pub default: Value,
    pub options: Option<Vec<Value>>,
    pub description: Option<String>,
    pub switch_type: Option<String>,
    /// Older names for this key. A file that still uses one is renamed to the current key
    /// (value and position kept) instead of gaining a duplicate.
    #[serde(default)]
    pub legacy_keys: Option<Vec<String>>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ConfigSectionSchema {
    pub display_name: String,
    pub settings: HashMap<String, ConfigSettingSchema>,
}

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct AppConfig {
    pub paths: HashMap<String, String>,
    pub network: HashMap<String, Value>,
    pub archive_rules: ArchiveRules,
    pub smart_paths: HashMap<String, String>,
}

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct ArchiveRules {
    pub valid_tops: Vec<String>,
    pub global_blacklist: Vec<String>,
    pub allowed_root_exts: Vec<String>,
    pub skip_root_stems: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ConfigSchema {
    pub display_name: String,
    pub description: Option<String>,
    pub requires_package: Option<String>,
    pub destination: String,
    pub template_path: Option<String>,
    pub section: Option<String>,
    pub settings: Option<HashMap<String, ConfigSettingSchema>>,
    pub multi_section: Option<bool>,
    pub sections: Option<HashMap<String, ConfigSectionSchema>>,
    pub editable_as_text: Option<bool>,
    pub file_type: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct WorkspacePaths {
    pub workspace_root: PathBuf,
    pub data_root: PathBuf,
    pub sd_root: PathBuf,
    pub rcm_root: PathBuf,
    pub custom_stuff_root: PathBuf,
}

pub struct ConfigManager {
    pub workspace_root: PathBuf,
    pub data_root: PathBuf,
    pub sd_root: PathBuf,
    pub rcm_root: PathBuf,
    pub custom_dir: PathBuf,
    pub schema_path: PathBuf,
}

pub fn normalize_drive_path(p: PathBuf) -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(s) = p.to_str() {
            let trimmed = s.trim();
            if trimmed.len() == 2 && trimmed.ends_with(':') {
                return PathBuf::from(format!("{}\\", trimmed));
            }
        }
    }
    p
}

impl ConfigManager {
    pub fn new(
        workspace_root: PathBuf,
        data_root: Option<PathBuf>,
        sd_root: Option<PathBuf>,
        rcm_root: Option<PathBuf>,
        custom_dir: Option<PathBuf>,
    ) -> Self {
        let data_root = data_root.unwrap_or_else(|| workspace_root.join("configs"));
        let sd_root = sd_root
            .map(normalize_drive_path)
            .unwrap_or_else(|| workspace_root.join("SD"));
        let rcm_root = rcm_root
            .map(normalize_drive_path)
            .unwrap_or_else(|| workspace_root.join("RCMLoader"));
        let custom_dir = custom_dir.unwrap_or_else(|| workspace_root.join("Custom_stuff"));
        let schema_path = data_root.join("switch_configs.json");
        Self {
            workspace_root,
            data_root,
            sd_root,
            rcm_root,
            custom_dir,
            schema_path,
        }
    }

    pub fn workspace_paths(&self) -> WorkspacePaths {
        WorkspacePaths {
            workspace_root: self.workspace_root.clone(),
            data_root: self.data_root.clone(),
            sd_root: self.sd_root.clone(),
            rcm_root: self.rcm_root.clone(),
            custom_stuff_root: self.custom_dir.clone(),
        }
    }

    pub fn apply_workspace_paths(&mut self, paths: WorkspacePaths) {
        self.workspace_root = paths.workspace_root;
        self.data_root = paths.data_root;
        self.sd_root = normalize_drive_path(paths.sd_root);
        self.rcm_root = normalize_drive_path(paths.rcm_root);
        self.custom_dir = paths.custom_stuff_root;
        self.schema_path = self.data_root.join("switch_configs.json");
    }

    pub fn resolve_workspace_relative(&self, raw: &str) -> PathBuf {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return self.workspace_root.clone();
        }

        let path = PathBuf::from(trimmed);
        if path.is_absolute() {
            return path;
        }

        let normalized = trimmed.replace('\\', "/");
        let lower = normalized.to_lowercase();

        if lower == "sd" || lower.starts_with("sd/") {
            let rest = normalized
                .split_once('/')
                .map(|(_, tail)| tail)
                .unwrap_or("");
            return if rest.is_empty() {
                self.sd_root.clone()
            } else {
                self.sd_root.join(rest)
            };
        }

        if lower == "rcmloader" || lower.starts_with("rcmloader/") {
            let rest = normalized
                .split_once('/')
                .map(|(_, tail)| tail)
                .unwrap_or("");
            return if rest.is_empty() {
                self.rcm_root.clone()
            } else {
                self.rcm_root.join(rest)
            };
        }

        if lower == "data"
            || lower.starts_with("data/")
            || lower == "configs"
            || lower.starts_with("configs/")
        {
            let rest = normalized
                .split_once('/')
                .map(|(_, tail)| tail)
                .unwrap_or("");
            return if rest.is_empty() {
                self.data_root.clone()
            } else {
                self.data_root.join(rest)
            };
        }

        if lower == "custom_stuff" || lower.starts_with("custom_stuff/") {
            let rest = normalized
                .split_once('/')
                .map(|(_, tail)| tail)
                .unwrap_or("");
            return if rest.is_empty() {
                self.custom_dir.clone()
            } else {
                self.custom_dir.join(rest)
            };
        }

        self.workspace_root.join(path)
    }

    /// Resolve a data file while rejecting paths outside configured workspace roots.
    ///
    /// This compatibility wrapper preserves the historical `PathBuf` API for UI-only
    /// callers. Invalid configured values fall back to the safe default and are logged;
    /// callers that need to surface configuration errors should use the checked variant.
    pub fn resolve_data_file(&self, configured: Option<&str>, default_name: &str) -> PathBuf {
        match self.resolve_data_file_checked(configured, default_name) {
            Ok(path) => path,
            Err(error) => {
                tracing::warn!(
                    configured = ?configured,
                    default_name,
                    %error,
                    "Ignoring invalid configured data-file path"
                );
                self.data_root.join(
                    utils::safe_relative_path(default_name)
                        .unwrap_or_else(|_| PathBuf::from("data-file")),
                )
            }
        }
    }

    /// Fallible form of [`Self::resolve_data_file`] for security-sensitive callers.
    pub fn resolve_data_file_checked(
        &self,
        configured: Option<&str>,
        default_name: &str,
    ) -> Result<PathBuf> {
        let default_relative = utils::safe_relative_path(default_name)?;
        if let Some(raw) = configured
            && !raw.trim().is_empty()
        {
            let resolved = self.resolve_target_path_checked(raw)?;
            if resolved.exists() || Path::new(raw).is_absolute() {
                return Ok(resolved);
            }
            let fallback = if self.data_root.exists() {
                utils::safe_join(&self.data_root, &utils::safe_relative_path(raw)?)?
            } else {
                self.data_root.join(utils::safe_relative_path(raw)?)
            };
            if fallback.exists() {
                return Ok(fallback);
            }
        }
        if self.data_root.exists() {
            utils::safe_join(&self.data_root, &default_relative)
        } else {
            Ok(self.data_root.join(default_relative))
        }
    }

    pub fn resolve_target_path(&self, raw: &str) -> PathBuf {
        self.resolve_workspace_relative(raw)
    }

    /// Resolve a target path and prove that it remains inside one of the
    /// configured workspace roots before it is used for filesystem I/O.
    pub fn resolve_target_path_checked(&self, raw: &str) -> Result<PathBuf> {
        let resolved = self.resolve_workspace_relative(raw);
        let roots = [
            &self.workspace_root,
            &self.data_root,
            &self.sd_root,
            &self.rcm_root,
            &self.custom_dir,
        ];

        for root in roots {
            if resolved == *root {
                return Ok(root.clone());
            }
            if let Ok(relative) = resolved.strip_prefix(root) {
                let relative = utils::safe_relative_path(&relative.to_string_lossy())?;
                return if root.exists() {
                    utils::safe_join(root, &relative)
                } else {
                    Ok(root.join(relative))
                };
            }
        }

        Err(anyhow::anyhow!(
            "Configured target path is outside the workspace: {raw}"
        ))
    }

    /// Returns the most specific configured workspace root that contains `path`.
    /// Remote transfers use it as the approved download root so a download can
    /// never land outside the workspace area the user configured.
    pub fn approved_root_for(&self, path: &Path) -> Result<PathBuf> {
        let validated = self.validate_local_path(path)?;
        [
            &self.workspace_root,
            &self.data_root,
            &self.sd_root,
            &self.rcm_root,
            &self.custom_dir,
        ]
        .into_iter()
        .filter(|root| validated.starts_with(root))
        .max_by_key(|root| root.components().count())
        .cloned()
        .ok_or_else(|| {
            anyhow::anyhow!(
                "Path is outside all configured workspace roots: {}",
                path.display()
            )
        })
    }

    /// Validate an absolute local path against the configured workspace roots.
    /// This is used by local file-browser commands so the frontend cannot turn
    /// a convenience operation into arbitrary filesystem access.
    pub fn validate_local_path(&self, path: &Path) -> Result<PathBuf> {
        if !path.is_absolute() {
            return Err(anyhow::anyhow!("Local paths must be absolute"));
        }

        for root in [
            &self.workspace_root,
            &self.data_root,
            &self.sd_root,
            &self.rcm_root,
            &self.custom_dir,
        ] {
            if path == root {
                return Ok(root.clone());
            }
            if let Ok(relative) = path.strip_prefix(root) {
                let relative = utils::safe_relative_path(&relative.to_string_lossy())?;
                return if root.exists() {
                    utils::safe_join(root, &relative)
                } else {
                    Ok(root.join(relative))
                };
            }
        }

        Err(anyhow::anyhow!(
            "Path is outside all configured workspace roots: {}",
            path.display()
        ))
    }

    pub fn is_workspace_root(&self, path: &Path) -> bool {
        [
            &self.workspace_root,
            &self.data_root,
            &self.sd_root,
            &self.rcm_root,
            &self.custom_dir,
        ]
        .iter()
        .any(|root| path == *root || root.canonicalize().is_ok_and(|resolved| path == resolved))
    }

    pub fn load_schema(&self) -> Result<HashMap<String, ConfigSchema>> {
        let content = fs::read_to_string(&self.schema_path)?;
        let mut full_schema: HashMap<String, Value> = serde_json::from_str(&content)?;

        full_schema.remove("_schema_version");
        full_schema.remove("_description");

        let mut result = HashMap::new();
        for (k, v) in full_schema {
            let schema = serde_json::from_value(v)
                .map_err(|error| anyhow::anyhow!("Invalid config schema {k}: {error}"))?;
            result.insert(k, schema);
        }
        Ok(result)
    }

    pub fn load_app_config(&self) -> Result<AppConfig> {
        let path = self.data_root.join("config.json");
        let content = fs::read_to_string(path)?;
        Ok(serde_json::from_str(&content)?)
    }

    pub fn save_app_config(&self, config: &AppConfig) -> Result<()> {
        let content = serde_json::to_string_pretty(config)?;
        utils::atomic_write(&self.data_root.join("config.json"), content.as_bytes())
    }

    pub fn compute_hash<P: AsRef<Path>>(path: P) -> Result<String> {
        let mut file = fs::File::open(path)?;
        let mut hasher = Sha256::new();
        let mut buffer = [0u8; 8192];
        use std::io::Read;
        loop {
            let n = file.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            hasher.update(&buffer[..n]);
        }
        Ok(hex::encode(hasher.finalize()))
    }

    pub fn apply_custom_stuff(&self) -> Result<Vec<String>> {
        if !self.custom_dir.exists() {
            return Ok(Vec::new());
        }
        fs::create_dir_all(&self.sd_root)?;
        fs::create_dir_all(&self.data_root)?;
        let work_dir = utils::safe_join(&self.data_root, Path::new("temp"))?;
        super::transaction::FileTransaction::recover_pending(
            &work_dir,
            &[&self.sd_root, &self.rcm_root, &self.data_root],
        )?;
        let mut staged = Vec::new();
        let mut applied = Vec::new();
        for entry in WalkDir::new(&self.custom_dir) {
            let entry = entry?;
            if entry.file_type().is_symlink() {
                return Err(anyhow::anyhow!(
                    "Custom overrides must not contain symbolic links"
                ));
            }
            if !entry.file_type().is_file() {
                continue;
            }
            let relative = utils::safe_relative_path(
                &entry
                    .path()
                    .strip_prefix(&self.custom_dir)?
                    .to_string_lossy(),
            )?;
            if utils::is_protected_sd_path(&relative) {
                return Err(anyhow::anyhow!(
                    "Custom override targets protected console data"
                ));
            }
            let source = utils::safe_join(&self.custom_dir, &relative)?;
            let destination = utils::safe_join(&self.sd_root, &relative)?;
            staged.push((source, destination));
            applied.push(relative.to_string_lossy().to_string());
        }
        if !staged.is_empty() {
            let mut transaction = super::transaction::FileTransaction::new(&work_dir)?;
            transaction.commit(&staged, &[])?;
            transaction.finish()?;
        }
        Ok(applied)
    }

    pub fn check_and_apply_after_update(
        &self,
        installed_files: &[PathBuf],
        package_id: &str,
    ) -> Result<Vec<String>> {
        let mut reapplied = Vec::new();

        if self.custom_dir.exists() {
            for installed in installed_files {
                if let Ok(rel_to_sd) = installed.strip_prefix(&self.sd_root) {
                    let relative = utils::safe_relative_path(&rel_to_sd.to_string_lossy())?;
                    let custom_source = utils::safe_join(&self.custom_dir, &relative)?;
                    if custom_source.is_file() {
                        info!("   [SYNC] Re-applying custom override: {:?}", rel_to_sd);
                        utils::retry_op(
                            || fs::copy(&custom_source, installed),
                            5,
                            std::time::Duration::from_millis(1000),
                        )?;
                        reapplied.push(rel_to_sd.to_string_lossy().to_string());
                    }
                }
            }
        }

        if self.schema_path.exists() {
            let schema_map = self.load_schema()?;
            for (cid, schema) in schema_map {
                if let Some(pkg) = &schema.requires_package
                    && (pkg == package_id || package_id.is_empty())
                {
                    self.enforce_config_defaults_mode(&cid, &schema, EnforceMode::FillMissing)?;
                }
            }
        }

        Ok(reapplied)
    }

    pub fn apply_custom_overrides_to_staged(
        &self,
        staged_files: &[PathBuf],
        staged_sd_root: &Path,
    ) -> Result<Vec<PathBuf>> {
        let mut applied = Vec::new();
        if !self.custom_dir.exists() {
            return Ok(applied);
        }

        for staged_file in staged_files {
            let Ok(relative) = staged_file.strip_prefix(staged_sd_root) else {
                continue;
            };
            let relative = utils::safe_relative_path(&relative.to_string_lossy())?;
            let custom_source = utils::safe_join(&self.custom_dir, &relative)?;
            if custom_source.is_file() {
                utils::retry_op(
                    || fs::copy(&custom_source, staged_file),
                    5,
                    std::time::Duration::from_millis(1000),
                )?;
                applied.push(relative);
            }
        }
        Ok(applied)
    }

    pub fn enforce_config_defaults_for_package(&self, package_id: &str) -> Result<Vec<String>> {
        let mut notes = Vec::new();
        if self.schema_path.exists() {
            let schema_map = self.load_schema()?;
            let mut ids: Vec<&String> = schema_map.keys().collect();
            ids.sort();
            for cid in ids {
                let schema = &schema_map[cid];
                if let Some(pkg) = &schema.requires_package
                    && (pkg == package_id || package_id.is_empty())
                {
                    let (_, found) =
                        self.enforce_config_defaults_report(cid, schema, EnforceMode::FillMissing)?;
                    notes.extend(found);
                }
            }
        }
        Ok(notes)
    }

    pub fn config_paths_for_package(&self, package_id: &str) -> Result<Vec<PathBuf>> {
        if !self.schema_path.exists() {
            return Ok(Vec::new());
        }
        let schema_map = self.load_schema()?;
        schema_map
            .into_values()
            .filter(|schema| {
                schema
                    .requires_package
                    .as_deref()
                    .is_some_and(|package| package == package_id || package_id.is_empty())
            })
            .map(|schema| self.resolve_target_path_checked(&schema.destination))
            .collect()
    }

    pub fn enforce_config_defaults_all(&self) -> Result<()> {
        let _ = self.enforce_config_defaults_all_with_count()?;
        Ok(())
    }

    pub fn enforce_config_defaults_all_with_count(&self) -> Result<usize> {
        let schemas = self.load_schema()?;
        let mut changed_count = 0usize;
        for (id, schema) in schemas {
            if self.enforce_config_defaults(&id, &schema)? {
                changed_count += 1;
            }
        }
        Ok(changed_count)
    }

    /// Explicit "enforce defaults" action: overwrites existing values and adds any
    /// missing section. Used when the user asks for it, never silently after an update.
    pub fn enforce_config_defaults(&self, id: &str, schema: &ConfigSchema) -> Result<bool> {
        self.enforce_config_defaults_mode(id, schema, EnforceMode::Overwrite)
    }

    pub fn enforce_config_defaults_mode(
        &self,
        id: &str,
        schema: &ConfigSchema,
        mode: EnforceMode,
    ) -> Result<bool> {
        Ok(self.enforce_config_defaults_report(id, schema, mode)?.0)
    }

    /// Applies managed defaults and returns whether the file changed plus a note for
    /// every option that was newly discovered in the upstream template. After an
    /// Atmosphere update the shipped `config_templates/*.ini` is the source of truth for
    /// keys this app's schema does not know yet, so they are merged in (never overwritten).
    pub fn enforce_config_defaults_report(
        &self,
        id: &str,
        schema: &ConfigSchema,
        mode: EnforceMode,
    ) -> Result<(bool, Vec<String>)> {
        let dest = self.resolve_target_path_checked(&schema.destination)?;
        if !dest.exists()
            && let Some(template) = &schema.template_path
        {
            let t_path = self.resolve_target_path_checked(template)?;
            if t_path.exists() {
                if let Some(parent) = dest.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::copy(t_path, &dest)?;
            }
        }

        if !dest.exists() {
            return Ok((false, Vec::new()));
        }

        let mut ini = SwitchIni::parse(&dest)?;
        let mut changed = false;
        let mut notes = Vec::new();

        if let Some(true) = schema.multi_section {
            if let Some(sections) = &schema.sections {
                let mut names: Vec<&String> = sections.keys().collect();
                names.sort();
                for name in names {
                    changed |=
                        apply_section_defaults(&mut ini, name, &sections[name].settings, mode);
                }
            }
        } else {
            let name = schema.section.as_deref().unwrap_or("config");
            if let Some(settings) = &schema.settings {
                changed |= apply_section_defaults(&mut ini, name, settings, mode);
            }
        }

        if mode == EnforceMode::FillMissing
            && let Some(template) = &schema.template_path
        {
            let template_path = self.resolve_target_path_checked(template)?;
            if template_path.is_file()
                && let Ok(template_ini) = SwitchIni::parse(&template_path)
            {
                notes = merge_upstream_template(&mut ini, &template_ini, &schema.destination);
                changed |= !notes.is_empty();
            }
        }

        if changed {
            info!("   [CONFIG] Enforced defaults for {}", id);
            ini.write()?;
        }
        Ok((changed, notes))
    }

    pub fn validate_portable_workspace(&self, manifest_path: &Path) -> Result<WorkspaceValidation> {
        let mut issues = Vec::new();
        let manifest = super::manifest::ManifestManager::new(manifest_path.to_path_buf())?;
        let mut missing_tracked_files = 0usize;

        for entry in manifest.data.entries.values() {
            for file in &entry.files {
                match super::utils::resolve_manifest_path(file, &self.sd_root, Some(&self.rcm_root))
                {
                    Ok(resolved) if resolved.exists() => {}
                    Ok(_) | Err(_) => missing_tracked_files += 1,
                }
            }
        }

        if missing_tracked_files > 0 {
            issues.push(format!(
                "Manifest tracks {} missing files.",
                missing_tracked_files
            ));
        }

        if self.data_root.join("configs").exists() {
            issues.push(
                "Nested configs/configs directory detected in portable workspace.".to_string(),
            );
        }
        if self.custom_dir.join("Custom_stuff").exists() {
            issues.push(
                "Nested Custom_stuff/Custom_stuff directory detected in portable workspace."
                    .to_string(),
            );
        }

        Ok(WorkspaceValidation {
            missing_tracked_files,
            issues,
        })
    }

    pub fn backup_file(&self, path: &Path, label: &str) -> Result<Option<PathBuf>> {
        if !path.exists() {
            return Ok(None);
        }

        let safe_label = label
            .chars()
            .map(|character| {
                if character.is_ascii_alphanumeric() {
                    character
                } else {
                    '_'
                }
            })
            .collect::<String>();
        let timestamp = chrono::Utc::now().format("%Y%m%d-%H%M%S-%f").to_string();
        let backup_root = self.data_root.join("backups");
        fs::create_dir_all(&backup_root)?;
        let mut backup_dir = backup_root.join(&timestamp);
        let mut suffix = 1u32;
        while backup_dir.exists() {
            backup_dir = backup_root.join(format!("{timestamp}-{suffix}"));
            suffix += 1;
        }
        fs::create_dir_all(&backup_dir)?;
        let target = backup_dir.join(format!("{}.bak", safe_label));
        fs::copy(path, &target)?;
        Ok(Some(target))
    }
}

/// How managed defaults are applied to an existing INI file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnforceMode {
    /// Replace existing values and create missing sections (explicit user action).
    Overwrite,
    /// After an update: only fill keys that are absent or commented out, inside
    /// sections the file already has. User choices and custom boot entries stay untouched.
    FillMissing,
}

/// Adds options that the upstream template defines but the user's file lacks entirely
/// (neither set nor commented out). Existing lines are never touched. A section the file
/// does not have yet is only added when the template ships it fully commented out, so
/// nothing in the console's behaviour can change without the user opting in.
fn merge_upstream_template(
    ini: &mut SwitchIni,
    template: &SwitchIni,
    file_label: &str,
) -> Vec<String> {
    let mut notes = Vec::new();
    for section in &template.sections_order {
        let Some(entries) = template.sections.get(section) else {
            continue;
        };
        let section_exists = ini.has_section(section);
        let mut ordered: Vec<(&String, &super::ini_parser::IniEntry)> = entries.iter().collect();
        ordered.sort_by_key(|(_, entry)| entry.line_idx);
        for (key, entry) in ordered {
            let plausible_key = !key.is_empty()
                && key
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'));
            if !plausible_key
                || ini.get_value(section, key).is_some()
                || (!section_exists && entry.enabled)
            {
                continue;
            }
            if ini.set_value(
                section,
                key,
                &entry.value,
                entry.value_type.as_deref(),
                entry.enabled,
            ) {
                notes.push(format!(
                    "{file_label}: new upstream option [{section}] {key} = {}{}",
                    entry.raw_value,
                    if entry.enabled {
                        ""
                    } else {
                        " (added commented out)"
                    }
                ));
            }
        }
    }
    notes
}

fn apply_section_defaults(
    ini: &mut SwitchIni,
    section: &str,
    settings: &HashMap<String, ConfigSettingSchema>,
    mode: EnforceMode,
) -> bool {
    if mode == EnforceMode::FillMissing && !ini.has_section(section) {
        return false;
    }
    let mut keys: Vec<&String> = settings.keys().collect();
    keys.sort();
    let mut changed = false;
    for key in keys {
        if let Some(legacy) = &settings[key].legacy_keys {
            for old in legacy {
                if ini.get_value(section, key).is_none()
                    && ini
                        .get_value(section, old)
                        .is_some_and(|entry| entry.enabled)
                    && ini.rename_key(section, old, key)
                {
                    info!("   [CONFIG] Renamed legacy key {old} to {key} in [{section}]");
                    changed = true;
                }
            }
        }
        if mode == EnforceMode::FillMissing
            && ini
                .get_value(section, key)
                .is_some_and(|entry| entry.enabled)
        {
            continue;
        }
        let setting = &settings[key];
        let value = setting.default.to_string().trim_matches('"').to_string();
        changed |= ini.set_value(section, key, &value, setting.switch_type.as_deref(), true);
    }
    changed
}

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct WorkspaceValidation {
    pub missing_tracked_files: usize,
    pub issues: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setting(default: Value) -> ConfigSettingSchema {
        ConfigSettingSchema {
            kind: "int".to_string(),
            default,
            options: None,
            description: None,
            switch_type: None,
            legacy_keys: None,
        }
    }

    fn hekate_schema() -> ConfigSchema {
        let mut sections = HashMap::new();
        sections.insert(
            "config".to_string(),
            ConfigSectionSchema {
                display_name: "Config".to_string(),
                settings: HashMap::from([
                    ("autoboot".to_string(), setting(Value::from(0))),
                    ("bootwait".to_string(), setting(Value::from(1))),
                ]),
            },
        );
        sections.insert(
            "Stock - sysMMC".to_string(),
            ConfigSectionSchema {
                display_name: "Stock".to_string(),
                settings: HashMap::from([("stock".to_string(), setting(Value::from(1)))]),
            },
        );
        ConfigSchema {
            display_name: "Hekate".to_string(),
            description: None,
            requires_package: Some("hekate".to_string()),
            destination: "sd/bootloader/hekate_ipl.ini".to_string(),
            template_path: None,
            section: None,
            settings: None,
            multi_section: Some(true),
            sections: Some(sections),
            editable_as_text: None,
            file_type: None,
        }
    }

    fn workspace(name: &str) -> (ConfigManager, PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "switch-sd-mgr-config-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("SD/bootloader")).unwrap();
        let file = root.join("SD/bootloader/hekate_ipl.ini");
        fs::write(
            &file,
            "[config]\nautoboot=1\n\n[My Custom Entry]\nfss0=atmosphere/package3\nemummcforce=1\n",
        )
        .unwrap();
        (ConfigManager::new(root, None, None, None, None), file)
    }

    #[test]
    fn post_update_enforcement_keeps_user_values_and_custom_entries() {
        let (manager, file) = workspace("fill");
        let changed = manager
            .enforce_config_defaults_mode("hekate_ipl", &hekate_schema(), EnforceMode::FillMissing)
            .unwrap();
        let ini = SwitchIni::parse(&file).unwrap();
        let root = manager.workspace_root.clone();
        let _ = fs::remove_dir_all(root);

        assert!(
            changed,
            "the absent bootwait key should have been filled in"
        );
        assert_eq!(ini.get_value("config", "autoboot").unwrap().value, "1");
        assert_eq!(ini.get_value("config", "bootwait").unwrap().value, "1");
        assert!(!ini.has_section("Stock - sysMMC"));
        assert!(ini.get_value("My Custom Entry", "stock").is_none());
    }

    #[test]
    fn update_merges_new_upstream_template_keys_without_touching_existing_lines() {
        let root = std::env::temp_dir().join(format!(
            "switch-sd-mgr-config-{}-template",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("SD/atmosphere/config_templates")).unwrap();
        fs::write(
            root.join("SD/atmosphere/config_templates/exosphere.ini"),
            "# Key: enable_mem_mode\n[exosphere]\ndebugmode=1\nenable_mem_mode=0\n\n[brand_new]\nrisky=1\n\n[docs_only]\n; harmless = u8!0x0\n",
        )
        .unwrap();
        fs::write(
            root.join("SD/exosphere.ini"),
            "[exosphere]\ndebugmode=0\n; user note\n",
        )
        .unwrap();
        let manager = ConfigManager::new(root.clone(), None, None, None, None);
        let schema = ConfigSchema {
            display_name: "Exosphere".to_string(),
            description: None,
            requires_package: Some("atmosphere".to_string()),
            destination: "sd/exosphere.ini".to_string(),
            template_path: Some("sd/atmosphere/config_templates/exosphere.ini".to_string()),
            section: Some("exosphere".to_string()),
            settings: Some(HashMap::from([(
                "debugmode".to_string(),
                setting(Value::from(1)),
            )])),
            multi_section: None,
            sections: None,
            editable_as_text: None,
            file_type: None,
        };

        let (changed, notes) = manager
            .enforce_config_defaults_report("exosphere", &schema, EnforceMode::FillMissing)
            .unwrap();
        let written = fs::read_to_string(root.join("SD/exosphere.ini")).unwrap();
        let ini = SwitchIni::parse(root.join("SD/exosphere.ini")).unwrap();
        let _ = fs::remove_dir_all(&root);

        assert!(changed);
        assert_eq!(ini.get_value("exosphere", "debugmode").unwrap().value, "0");
        assert_eq!(
            ini.get_value("exosphere", "enable_mem_mode").unwrap().value,
            "0"
        );
        assert!(
            ini.get_value("exosphere", "enable_mem_mode")
                .unwrap()
                .enabled
        );
        assert!(
            !ini.has_section("brand_new"),
            "an enabled new section must not be added"
        );
        assert!(!ini.get_value("docs_only", "harmless").unwrap().enabled);
        assert!(written.contains("; user note"));
        assert_eq!(notes.len(), 2, "{notes:?}");
    }

    #[test]
    fn legacy_fss0_entries_are_renamed_to_pkg3_in_place_without_duplicates() {
        let (manager, file) = workspace("pkg3");
        fs::write(
            &file,
            "[config]\nautoboot=1\n\n[Mine]\nfss0 = atmosphere/package3\nemummcforce = 1\n\n[Newer]\npkg3 = atmosphere/package3\nfss0 = stale\n",
        )
        .unwrap();
        let mut schema = hekate_schema();
        let sections = schema.sections.as_mut().unwrap();
        for entry in ["Mine", "Newer"] {
            sections.insert(
                entry.to_string(),
                ConfigSectionSchema {
                    display_name: entry.to_string(),
                    settings: HashMap::from([(
                        "pkg3".to_string(),
                        ConfigSettingSchema {
                            legacy_keys: Some(vec!["fss0".to_string()]),
                            ..setting(Value::from("atmosphere/package3"))
                        },
                    )]),
                },
            );
        }
        manager
            .enforce_config_defaults_mode("hekate_ipl", &schema, EnforceMode::FillMissing)
            .unwrap();
        let written = fs::read_to_string(&file).unwrap();
        let ini = SwitchIni::parse(&file).unwrap();
        let root = manager.workspace_root.clone();
        let _ = fs::remove_dir_all(root);

        assert_eq!(
            ini.get_value("Mine", "pkg3").unwrap().value,
            "atmosphere/package3"
        );
        assert!(ini.get_value("Mine", "fss0").is_none(), "{written}");
        assert_eq!(ini.get_value("Mine", "emummcforce").unwrap().value, "1");
        assert!(
            ini.get_value("Newer", "fss0").is_some(),
            "an entry that already has pkg3 is left alone"
        );
    }

    #[test]
    fn explicit_enforcement_overwrites_and_adds_sections_with_headers() {
        let (manager, file) = workspace("overwrite");
        manager
            .enforce_config_defaults("hekate_ipl", &hekate_schema())
            .unwrap();
        let ini = SwitchIni::parse(&file).unwrap();
        let root = manager.workspace_root.clone();
        let _ = fs::remove_dir_all(root);

        assert_eq!(ini.get_value("config", "autoboot").unwrap().value, "0");
        assert_eq!(ini.get_value("Stock - sysMMC", "stock").unwrap().value, "1");
        assert!(ini.get_value("My Custom Entry", "stock").is_none());
    }
}
