// ./src-tauri/src/core/firmware.rs
//! Firmware catalog and comparison helpers shared by the CLI and GUI backends.
//! Operational Notes: the catalog is the stable (non-draft, non-prerelease) GitHub releases of a
//! community firmware repository; each ZIP carries the SHA-256 digest GitHub computed, which the
//! download is checked against. Compatibility with Atmosphere is never guessed: the helper only
//! quotes what the Atmosphere release notes say so a person can judge.
use super::downloader::ReleaseMetadata;
use serde::Serialize;
use std::cmp::Ordering;

pub const DEFAULT_FIRMWARE_REPO: &str = "THZoria/NX_Firmware";

#[derive(Debug, Clone, Serialize)]
pub struct FirmwareRelease {
    pub version: String,
    pub asset_name: String,
    pub url: String,
    pub sha256: Option<String>,
    /// The archive's size in bytes as the host reports it.
    pub size: Option<u64>,
    pub published: Option<String>,
}

pub fn parse_version(raw: &str) -> Option<(u32, u32, u32)> {
    let mut parts = raw.trim().trim_start_matches('v').split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let micro = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, micro))
}

pub fn compare_versions(left: &str, right: &str) -> Option<Ordering> {
    Some(parse_version(left)?.cmp(&parse_version(right)?))
}

/// True for a file name that is, or looks like, a console key file or other private console data: key files
/// (`prod.keys`, `title.keys`, `dev.keys`, any `.keys`), console dumps (`PRODINFO`, `PRODINFOF`), certificates and key
/// material. Such a name is never listed in a firmware catalogue and never downloaded (docs/DESIGN_SD_CARE.md 21.6).
pub fn is_key_file_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let stem = lower.rsplit(['/', '\\']).next().unwrap_or(&lower);
    stem.contains("keys")
        || stem.contains("prodinfo")
        || stem.contains("certificat")
        || stem.contains("biskey")
        || stem.contains("tsec")
        || stem.ends_with(".pem")
        || stem.ends_with(".key")
}

/// Keeps releases whose tag is a plain x.y.z version and that ship a firmware ZIP (never a key file), newest first.
pub fn releases_from_metadata(metadata: Vec<ReleaseMetadata>) -> Vec<FirmwareRelease> {
    let mut releases: Vec<FirmwareRelease> = metadata
        .into_iter()
        .filter_map(|release| {
            let (major, minor, micro) = parse_version(&release.tag_name)?;
            let asset = release.assets.iter().find(|asset| {
                asset.name.to_lowercase().ends_with(".zip") && !is_key_file_name(&asset.name)
            })?;
            Some(FirmwareRelease {
                version: format!("{major}.{minor}.{micro}"),
                asset_name: asset.name.clone(),
                url: asset.browser_download_url.clone(),
                sha256: asset
                    .sha256
                    .as_deref()
                    .map(|digest| digest.trim_start_matches("sha256:").to_ascii_lowercase()),
                size: asset.size,
                published: release
                    .published_at
                    .map(|date| date.format("%Y-%m-%d").to_string()),
            })
        })
        .collect();
    releases.sort_by_key(|release| std::cmp::Reverse(parse_version(&release.version)));
    releases.dedup_by(|a, b| a.version == b.version);
    releases
}

#[derive(Debug, Clone, Serialize)]
pub struct FirmwareAssessment {
    pub installed: Option<String>,
    pub latest: Option<String>,
    pub status: &'static str,
    pub releases_behind: usize,
}

/// Compares the installed version with the catalog; `releases_behind` counts newer catalog entries.
pub fn assess(installed: Option<&str>, catalog: &[FirmwareRelease]) -> FirmwareAssessment {
    let latest = catalog.first().map(|release| release.version.clone());
    let (status, behind) = match (installed, latest.as_deref()) {
        (Some(installed), Some(latest)) => match compare_versions(installed, latest) {
            Some(Ordering::Less) => (
                "behind",
                catalog
                    .iter()
                    .filter(|release| {
                        compare_versions(&release.version, installed) == Some(Ordering::Greater)
                    })
                    .count(),
            ),
            Some(Ordering::Equal) => ("up_to_date", 0),
            Some(Ordering::Greater) => ("ahead_of_catalog", 0),
            None => ("unknown", 0),
        },
        _ => ("unknown", 0),
    };
    FirmwareAssessment {
        installed: installed.map(str::to_string),
        latest,
        status,
        releases_behind: behind,
    }
}

/// Lines of a release body that talk about firmware support, plus the highest firmware-looking
/// version they mention. Quoted for a person to read; this is not a compatibility guarantee.
pub fn support_notes(body: &str) -> (Vec<String>, Option<String>) {
    let mut lines = Vec::new();
    let mut highest: Option<(u32, u32, u32)> = None;
    for line in body.lines() {
        let lower = line.to_lowercase();
        if !lower.contains("support") && !lower.contains("firmware") && !lower.contains("nogc") {
            continue;
        }
        let mut mentioned = false;
        for token in line.split(|c: char| !(c.is_ascii_digit() || c == '.')) {
            if let Some(version) = parse_version(token.trim_matches('.'))
                && version.0 >= 10
                && version.0 < 100
            {
                mentioned = true;
                highest = highest.max(Some(version));
            }
        }
        if mentioned && lines.len() < 6 {
            lines.push(line.trim().trim_start_matches(['*', '-', ' ']).to_string());
        }
    }
    (
        lines,
        highest.map(|(major, minor, micro)| format!("{major}.{minor}.{micro}")),
    )
}

/// Tools whose behaviour depends on the firmware or Atmosphere version, as (name, repository).
pub const FIRMWARE_SENSITIVE_TOOLS: [(&str, &str); 12] = [
    ("Atmosphere", "Atmosphere-NX/Atmosphere"),
    ("Hekate", "CTCaer/hekate"),
    ("sys-patch", "impeeza/sys-patch"),
    ("sys-clk", "retronx-team/sys-clk"),
    ("ldn_mitm (maintained fork)", "DefenderOfHyrule/ldn_mitm"),
    ("MissionControl", "ndeadly/MissionControl"),
    ("SaltyNX", "masagrator/SaltyNX"),
    ("Ultrahand", "ppkantorski/Ultrahand-Overlay"),
    ("nx-ovlloader", "ppkantorski/nx-ovlloader"),
    ("sys-ftpd", "cathery/sys-ftpd"),
    ("DBI", "rashevskyv/dbi"),
    ("FPSLocker", "masagrator/FPSLocker"),
];

#[derive(Debug, Clone, Serialize)]
pub struct Readiness {
    pub tool: String,
    pub latest: String,
    pub published: Option<String>,
    pub mentions_up_to: Option<String>,
    pub verdict: &'static str,
}

/// Judges one tool against a target firmware from public facts only: whether its release notes
/// name the target (or newer), and whether the release is newer than the firmware itself.
/// "predates_firmware" means nothing states support, so it must be verified on the console.
pub fn assess_readiness(
    tool: &str,
    notes: &[(String, String, Option<String>)],
    target: &str,
    target_date: Option<&str>,
) -> Readiness {
    let latest = notes.first();
    let mut highest: Option<(u32, u32, u32)> = None;
    for (_, body, _) in notes {
        if let (_, Some(top)) = support_notes(body)
            && let Some(version) = parse_version(&top)
        {
            highest = highest.max(Some(version));
        }
    }
    let target_version = parse_version(target);
    let published = latest.and_then(|(_, _, date)| date.clone());
    let verdict = if highest.is_some() && highest >= target_version {
        "states_support"
    } else if matches!((published.as_deref(), target_date), (Some(release), Some(firmware)) if release > firmware)
    {
        "released_after_firmware"
    } else {
        "predates_firmware"
    };
    Readiness {
        tool: tool.to_string(),
        latest: latest.map(|(tag, _, _)| tag.clone()).unwrap_or_default(),
        published,
        mentions_up_to: highest.map(|(a, b, c)| format!("{a}.{b}.{c}")),
        verdict,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::downloader::Asset;

    fn release(tag: &str, zip: &str, digest: Option<&str>) -> ReleaseMetadata {
        ReleaseMetadata {
            repo: None,
            tag_name: tag.to_string(),
            assets: vec![Asset {
                name: zip.to_string(),
                browser_download_url: format!("https://example.test/{zip}"),
                sha256: digest.map(str::to_string),
                size: None,
            }],
            published_at: None,
        }
    }

    #[test]
    fn versions_parse_and_compare_numerically() {
        assert_eq!(parse_version("v23.5.0"), Some((23, 5, 0)));
        assert_eq!(parse_version("23.5"), None);
        assert_eq!(parse_version("23.5.0.1"), None);
        assert_eq!(compare_versions("21.2.0", "23.0.1"), Some(Ordering::Less));
        assert_eq!(
            compare_versions("9.0.0", "21.0.0"),
            Some(Ordering::Less),
            "not a string compare"
        );
    }

    #[test]
    fn catalog_keeps_zip_releases_newest_first_with_normalised_digests() {
        let catalog = releases_from_metadata(vec![
            release("22.5.0", "Firmware.22.5.0.zip", None),
            release("23.5.0", "Firmware.23.5.0.zip", Some("sha256:ABCDEF")),
            release("not-a-version", "x.zip", None),
            release("23.0.1", "notes.txt", None),
        ]);
        let versions: Vec<&str> = catalog.iter().map(|r| r.version.as_str()).collect();
        assert_eq!(versions, vec!["23.5.0", "22.5.0"]);
        assert_eq!(catalog[0].sha256.as_deref(), Some("abcdef"));
    }

    #[test]
    fn key_files_are_never_listed_in_the_catalog() {
        for name in [
            "prod.keys",
            "Prod.Keys.zip",
            "title.keys",
            "PRODINFO.bin",
            "certificat.pem",
            "keys/dev.keys",
            "console.key",
        ] {
            assert!(is_key_file_name(name), "{name}");
        }
        for name in [
            "Firmware.23.5.0.zip",
            "Atmosphere-config.zip",
            "hactool-linux",
        ] {
            assert!(!is_key_file_name(name), "{name}");
        }
        let catalog = releases_from_metadata(vec![
            release("23.5.0", "prod.keys.zip", Some("sha256:aa")),
            release("23.0.1", "Firmware.23.0.1.zip", None),
        ]);
        let versions: Vec<&str> = catalog.iter().map(|r| r.version.as_str()).collect();
        assert_eq!(
            versions,
            vec!["23.0.1"],
            "a release whose only archive is a key file is not offered"
        );
    }

    #[test]
    fn assessment_counts_newer_catalog_entries() {
        let catalog = releases_from_metadata(vec![
            release("23.5.0", "a.zip", None),
            release("23.0.1", "b.zip", None),
            release("22.5.0", "c.zip", None),
            release("21.2.0", "d.zip", None),
        ]);
        let behind = assess(Some("21.2.0"), &catalog);
        assert_eq!((behind.status, behind.releases_behind), ("behind", 3));
        assert_eq!(assess(Some("23.5.0"), &catalog).status, "up_to_date");
        assert_eq!(assess(Some("24.0.0"), &catalog).status, "ahead_of_catalog");
        assert_eq!(assess(None, &catalog).status, "unknown");
    }

    #[test]
    fn readiness_separates_stated_support_newer_releases_and_unknowns() {
        let stated = vec![(
            "v2".to_string(),
            "Support was added for 23.5.0.".to_string(),
            Some("2026-11-12".to_string()),
        )];
        assert_eq!(
            assess_readiness("a", &stated, "23.5.0", Some("2026-11-10")).verdict,
            "states_support"
        );
        let newer = vec![(
            "v3".to_string(),
            "Rebuilt with latest libs".to_string(),
            Some("2026-11-11".to_string()),
        )];
        assert_eq!(
            assess_readiness("b", &newer, "23.5.0", Some("2026-11-10")).verdict,
            "released_after_firmware"
        );
        let older = vec![(
            "v1".to_string(),
            "Bug fixes".to_string(),
            Some("2026-10-19".to_string()),
        )];
        assert_eq!(
            assess_readiness("c", &older, "23.5.0", Some("2026-11-10")).verdict,
            "predates_firmware"
        );
        let lower = vec![(
            "v1".to_string(),
            "Support for firmware 21.2.0".to_string(),
            Some("2026-02-10".to_string()),
        )];
        let result = assess_readiness("d", &lower, "23.5.0", Some("2026-11-10"));
        assert_eq!(
            (result.verdict, result.mentions_up_to.as_deref()),
            ("predates_firmware", Some("21.2.0"))
        );
        assert_eq!(
            assess_readiness("e", &[], "23.5.0", None).verdict,
            "predates_firmware"
        );
    }

    #[test]
    fn support_notes_quote_lines_and_report_the_highest_version_mentioned() {
        let body = "* Support was added for 23.0.0.\n* Basic support was added for 22.5.0.\n* Unrelated change to 1.2.3 things.\n**Note**: fusee was updated to fix a failure to apply a nogc patch on 23.5.0.";
        let (lines, highest) = support_notes(body);
        assert_eq!(highest.as_deref(), Some("23.5.0"));
        assert!(lines.iter().any(|line| line.contains("23.0.0")));
        assert!(!lines.iter().any(|line| line.contains("1.2.3")));
    }
}
