// ./src-tauri/src/core/downloader/models.rs
//! Data models representing Switch SD packages, update sources, release assets, and metadata.
//! Operational Notes: Included as a sub-module of the core downloader engine.
use crate::core::clock::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const MAX_SOURCE_COUNT: usize = 10_000;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct SourceDescriptor {
    #[serde(rename = "type")]
    pub kind: String,
    pub repo: Option<String>,
    pub prerelease: Option<bool>,
    pub blacklist: Option<Vec<String>>,
    pub use_if_newer_date: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Source {
    pub id: String,
    pub name: String,
    pub source: Option<SourceDescriptor>,
    pub alt_source: Option<SourceDescriptor>,
    // Legacy support or flat fields
    pub github_repo: Option<String>,
    pub alt_github_repo: Option<String>,
    pub category: Option<String>,
    pub description: Option<String>,
    pub tinfoil: Option<bool>,
    pub prerelease: Option<bool>,
    pub blacklist: Option<Vec<String>>,
    pub payload_info: Option<crate::core::payload::PayloadInfo>,
    pub install_dir: Option<String>,
    pub install_phase: Option<String>,
    pub install_priority: Option<i32>,
    /// Ordered, case-insensitive globs choosing the main release asset when a release
    /// ships several (for example Hekate's Nyx zip next to loose payload binaries).
    #[serde(default)]
    pub asset_pattern: Option<Vec<String>>,
    /// Additional release assets installed alongside the main one (Atmosphere's fusee.bin).
    #[serde(default)]
    pub extra_assets: Option<Vec<String>>,
    /// SD-relative files or folders this package owns. Before a new version is installed they
    /// are copied to `<id>.bak-<timestamp>` and purged (inside the install transaction), so
    /// files dropped by the new release do not linger. User data folders are refused.
    #[serde(default)]
    pub clean_paths: Option<Vec<String>>,
    /// Title ids of the sysmodules this package installs under `atmosphere/contents`, learned
    /// from the package itself. The contents audit uses them to recognise an owner reliably.
    #[serde(default)]
    pub title_ids: Option<Vec<String>>,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub browser_download_url: String,
    pub sha256: Option<String>,
    /// The size in bytes the host reports (None when it does not say).
    #[serde(default)]
    pub size: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ReleaseMetadata {
    pub tag_name: String,
    pub assets: Vec<Asset>,
    pub published_at: Option<Timestamp>,
    /// The repository this release was read from (the primary source or its alternate).
    #[serde(default)]
    pub repo: Option<String>,
}

const INSTALLABLE_EXTENSIONS: [&str; 5] = [".zip", ".nro", ".ovl", ".bin", ".kip"];

fn glob_matches(pattern: &str, name: &str) -> bool {
    wildmatch::WildMatch::new(&pattern.to_lowercase()).matches(&name.to_lowercase())
}

fn is_installable(asset: &Asset, blacklist: &[String]) -> bool {
    let name = asset.name.to_lowercase();
    INSTALLABLE_EXTENSIONS.iter().any(|ext| name.ends_with(ext))
        && !blacklist.iter().any(|pattern| glob_matches(pattern, &name))
}

/// Chooses the main asset of a release. `preferred` patterns are tried in order and the
/// first installable asset matching the earliest pattern wins; without a match (or without
/// patterns) the first installable, non-blacklisted asset is used.
pub fn select_asset<'a>(
    assets: &'a [Asset],
    blacklist: &[String],
    preferred: &[String],
) -> Option<&'a Asset> {
    for pattern in preferred {
        if let Some(asset) = assets
            .iter()
            .find(|asset| is_installable(asset, blacklist) && glob_matches(pattern, &asset.name))
        {
            return Some(asset);
        }
    }
    assets.iter().find(|asset| is_installable(asset, blacklist))
}

/// Resolves `extra_assets` globs to release assets, one per pattern, skipping the main asset.
pub fn select_extra_assets<'a>(
    assets: &'a [Asset],
    patterns: &[String],
    main: &Asset,
) -> Vec<&'a Asset> {
    let mut chosen: Vec<&Asset> = Vec::new();
    for pattern in patterns {
        if let Some(asset) = assets.iter().find(|asset| {
            asset.name != main.name
                && glob_matches(pattern, &asset.name)
                && !chosen.iter().any(|existing| existing.name == asset.name)
        }) {
            chosen.push(asset);
        }
    }
    chosen
}

pub fn validate_source(source: &Source) -> Result<(), String> {
    if source.id.trim().is_empty() {
        return Err("Source ID cannot be empty".to_string());
    }
    if source.id.chars().any(|character| {
        !(character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.'))
    }) {
        return Err(format!(
            "Invalid source ID '{}': use only letters, numbers, '.', '-' or '_'",
            source.id
        ));
    }
    if source.name.trim().is_empty() {
        return Err("Source name cannot be empty".to_string());
    }
    if let Some(ids) = &source.title_ids
        && (ids.len() > 16
            || ids
                .iter()
                .any(|id| id.len() != 16 || !id.chars().all(|c| c.is_ascii_hexdigit())))
    {
        return Err(format!(
            "Source {} has an invalid title_ids list",
            source.id
        ));
    }
    if let Some(paths) = &source.clean_paths {
        crate::core::cleaninstall::validate_clean_paths(paths).map_err(|error| {
            format!(
                "Source {} has an invalid clean_paths list: {error}",
                source.id
            )
        })?;
    }
    for (label, patterns) in [
        ("asset_pattern", &source.asset_pattern),
        ("extra_assets", &source.extra_assets),
    ] {
        if let Some(patterns) = patterns
            && (patterns.len() > 8
                || patterns.iter().any(|pattern| {
                    pattern.trim().is_empty()
                        || pattern.len() > 128
                        || pattern.contains(['/', '\\'])
                }))
        {
            return Err(format!("Source {} has an invalid {label} list", source.id));
        }
    }
    if source.github_repo.is_none()
        && source
            .source
            .as_ref()
            .and_then(|descriptor| descriptor.repo.as_ref())
            .is_none()
    {
        return Err("Source must define a repository".to_string());
    }

    for (label, repo) in [
        ("primary", source.github_repo.as_deref()),
        (
            "primary",
            source
                .source
                .as_ref()
                .and_then(|descriptor| descriptor.repo.as_deref()),
        ),
        ("alternate", source.alt_github_repo.as_deref()),
        (
            "alternate",
            source
                .alt_source
                .as_ref()
                .and_then(|descriptor| descriptor.repo.as_deref()),
        ),
    ] {
        if let Some(repo) = repo {
            let parts: Vec<&str> = repo.trim_matches('/').split('/').collect();
            if parts.len() != 2 || parts.iter().any(|part| part.is_empty()) {
                return Err(format!(
                    "Invalid {label} repository: expected an owner/name repository"
                ));
            }
            if parts.iter().flat_map(|part| part.chars()).any(|character| {
                !(character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.'))
            }) {
                return Err(format!(
                    "Invalid {label} repository: contains unsupported characters"
                ));
            }
        }
    }

    for (label, descriptor) in [
        ("primary", source.source.as_ref()),
        ("alternate", source.alt_source.as_ref()),
    ] {
        if let Some(descriptor) = descriptor
            && !matches!(
                descriptor.kind.as_str(),
                "github_release" | "codeberg_release"
            )
        {
            return Err(format!(
                "Unsupported {label} source type: {}",
                descriptor.kind
            ));
        }
    }
    Ok(())
}

pub fn validate_sources(sources: &[Source]) -> Result<(), String> {
    if sources.len() > MAX_SOURCE_COUNT {
        return Err(format!(
            "Source catalog exceeds the {} source safety limit",
            MAX_SOURCE_COUNT
        ));
    }
    let mut ids = HashSet::with_capacity(sources.len());
    for source in sources {
        validate_source(source)?;
        if !ids.insert(source.id.as_str()) {
            return Err(format!("Duplicate source ID: {}", source.id));
        }
    }
    Ok(())
}

#[cfg(test)]
mod asset_selection_tests {
    use super::*;

    fn assets(names: &[&str]) -> Vec<Asset> {
        names
            .iter()
            .map(|name| Asset {
                name: (*name).to_string(),
                browser_download_url: format!("https://example.test/{name}"),
                sha256: None,
                size: None,
            })
            .collect()
    }

    /// Asset lists copied from the real Hekate v6.5.5 and Atmosphere 1.12.2 releases.
    fn hekate() -> Vec<Asset> {
        assets(&[
            "hekate_ctcaer_6.5.5.bin",
            "hekate_ctcaer_6.5.5_Nyx_1.9.5.zip",
            "hekate_ctcaer_6.5.5__ram8GB.bin",
            "joiner_scripts_for_windows_linux_macos.zip",
            "nyx_usb_max_rate__run_only_once_per_windows_pc.reg",
        ])
    }

    fn atmosphere() -> Vec<Asset> {
        assets(&[
            "atmosphere-1.12.2-master-4e3f37038+hbl-2.4.5+hbmenu-3.6.1.zip",
            "fusee.bin",
        ])
    }

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn without_patterns_the_first_installable_asset_wins_which_is_wrong_for_hekate() {
        let all = hekate();
        let chosen = select_asset(&all, &[], &[]).unwrap();
        assert_eq!(chosen.name, "hekate_ctcaer_6.5.5.bin");
    }

    #[test]
    fn hekate_pattern_selects_the_nyx_package_not_a_loose_payload() {
        let all = hekate();
        let blacklist = strings(&["joiner_scripts*"]);
        let chosen =
            select_asset(&all, &blacklist, &strings(&["hekate_ctcaer_*_nyx_*.zip"])).unwrap();
        assert_eq!(chosen.name, "hekate_ctcaer_6.5.5_Nyx_1.9.5.zip");
    }

    #[test]
    fn unmatched_patterns_fall_back_to_the_default_choice() {
        let all = atmosphere();
        let chosen = select_asset(&all, &[], &strings(&["does-not-exist*"])).unwrap();
        assert!(chosen.name.ends_with(".zip"));
    }

    #[test]
    fn atmosphere_fusee_is_resolved_as_an_extra_asset() {
        let all = atmosphere();
        let main = select_asset(&all, &[], &[]).unwrap();
        let extras = select_extra_assets(
            &all,
            &strings(&["fusee.bin", "FUSEE.BIN", "missing*"]),
            main,
        );
        assert_eq!(extras.len(), 1);
        assert_eq!(extras[0].name, "fusee.bin");
    }

    #[test]
    fn the_main_asset_is_never_repeated_as_an_extra() {
        let all = atmosphere();
        let main = select_asset(&all, &[], &strings(&["fusee.bin"])).unwrap();
        assert!(select_extra_assets(&all, &strings(&["fusee.bin"]), main).is_empty());
    }
}
