// ./src-tauri/src/core/catalog.rs
//! The app catalogue, read-only: the Homebrew App Store's public package list (`repo.json`) merged with the built-in starter list.
//! Operational Notes: phase 2 groundwork of docs/DESIGN_SD_CARE.md section 9 (the reader; installing from it is phase 4). This
//! module is pure: it parses a `repo.json` text (the network and the cache are `careonline`), keeps the fields the screens show
//! (name, title, author, category, version, licence, summary, project page, main file, size, date), compares free-text versions
//! without ever claiming "newer" it cannot prove, and merges the 49 starter apps (`configs/sources.defaults.json`) with the
//! catalogue by canonical id so an app that is in both is one row that lists both origins. Package names are checked before they
//! are ever put into an address. Nothing here writes a file or sends anything.
use super::downloader::Source;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// The Homebrew App Store's own package list (design 9.1), and its mirror (older: only a fallback).
pub const CATALOGUE_URL: &str = "https://switch.cdn.fortheusers.org/repo.json";
pub const MIRROR_URL: &str = "https://switchbru.com/appstore/repo.json";
/// The address of a package's icon.
pub fn icon_url(name: &str) -> Option<String> {
    safe_package_name(name)
        .then(|| format!("https://switch.cdn.fortheusers.org/packages/{name}/icon.png"))
}

/// The address of a package's zip (the files an install puts on the card, with libget's own `info.json` and `manifest.install`).
pub fn zip_url(name: &str) -> Option<String> {
    safe_package_name(name).then(|| format!("https://switch.cdn.fortheusers.org/zips/{name}.zip"))
}

/// One package of the catalogue, with what the screens show (the long `details` and `changelog` texts are not kept).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CatalogPackage {
    /// The catalogue's own name for it (`Checkpoint`).
    pub name: String,
    pub title: String,
    pub author: Option<String>,
    pub category: Option<String>,
    /// Free text: the store does not promise numbers.
    pub version: String,
    pub license: Option<String>,
    /// One line about it.
    pub summary: Option<String>,
    /// The project page.
    pub url: Option<String>,
    /// The main file below the card root, `switch/Checkpoint/Checkpoint.nro` (no leading slash).
    pub binary: Option<String>,
    pub md5: Option<String>,
    pub bytes: Option<u64>,
    /// As the store writes it (`12/11/2026`).
    pub updated: Option<String>,
    pub downloads: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Catalogue {
    pub packages: Vec<CatalogPackage>,
}

impl Catalogue {
    /// A package by name (case does not matter).
    pub fn find(&self, name: &str) -> Option<&CatalogPackage> {
        self.packages
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
    }
}

/// A package name that is safe to put into an address and a file name: letters, digits, `-`, `_` and `.`, no `..`.
pub fn safe_package_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 80
        && !name.contains("..")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn text_of(value: &Value, key: &str) -> Option<String> {
    let text = match value.get(key)? {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    let text: String = text
        .chars()
        .filter(|c| !c.is_control() || *c == ' ')
        .collect::<String>()
        .trim()
        .to_string();
    (!text.is_empty()).then_some(text)
}

fn number_of(value: &Value, key: &str) -> Option<u64> {
    match value.get(key)? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn short(text: String, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text;
    }
    let mut cut: String = text.chars().take(limit.saturating_sub(1)).collect();
    cut.push('\u{2026}');
    cut
}

/// Reads a `repo.json`: an object with `packages` (the store's format) or a bare list. A package with no safe name or no version is
/// skipped (it could not be shown or compared). None when the text is not a catalogue at all.
pub fn parse_repo(text: &str) -> Option<Catalogue> {
    let value: Value = serde_json::from_str(text).ok()?;
    let list = match &value {
        Value::Object(map) => map.get("packages")?.as_array()?,
        Value::Array(list) => list,
        _ => return None,
    };
    let mut seen = std::collections::BTreeSet::new();
    let packages = list
        .iter()
        .filter_map(|p| {
            let name = text_of(p, "name")?;
            if !safe_package_name(&name) || !seen.insert(name.to_ascii_lowercase()) {
                return None;
            }
            let version = text_of(p, "version")?;
            Some(CatalogPackage {
                title: text_of(p, "title").unwrap_or_else(|| name.clone()),
                author: text_of(p, "author"),
                category: text_of(p, "category").map(|c| c.to_ascii_lowercase()),
                version,
                license: text_of(p, "license"),
                summary: text_of(p, "description").map(|s| short(s, 240)),
                url: text_of(p, "url")
                    .filter(|u| u.starts_with("https://") || u.starts_with("http://")),
                binary: text_of(p, "binary").map(|b| b.trim_start_matches('/').to_string()),
                md5: text_of(p, "md5"),
                bytes: number_of(p, "filesize"),
                updated: text_of(p, "updated"),
                downloads: number_of(p, "app_dls"),
                name,
            })
        })
        .collect();
    Some(Catalogue { packages })
}

// ---------------------------------------------------------------------------------------------
// Versions

/// How the version on a card relates to the newest one the catalogue or a release names.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum VersionOrder {
    /// The card's is older: an update is ready.
    Older,
    Same,
    /// The card's is newer than the list says.
    Newer,
    /// Different, and it cannot be proven which is newer (free-text versions, dates, a letter suffix).
    Unknown,
}

/// Words a version may start with (`nxt-3.0.2`, `version 2.1`, `release-1.0`): dropped when a number follows.
const VERSION_WORDS: [&str; 6] = ["version", "ver", "release", "rel", "nxt", "tag"];

/// Drops what only decorates a version: a leading `v` (`v1.2`) and a known word with a separator (`nxt-3.0.2`, `version 2.1`, `release_1.0`).
fn normalise_version(text: &str) -> String {
    let mut text = text.trim();
    loop {
        if let Some(rest) = text
            .strip_prefix(['v', 'V'])
            .filter(|r| r.starts_with(|c: char| c.is_ascii_digit()))
        {
            text = rest;
            continue;
        }
        let lower = text.to_ascii_lowercase();
        let cut = VERSION_WORDS.iter().find_map(|word| {
            let after = lower.strip_prefix(word)?;
            let rest = after.trim_start_matches(['-', '_', ' ', '.']);
            let digits = rest.strip_prefix('v').unwrap_or(rest);
            (rest.len() < after.len() && digits.starts_with(|c: char| c.is_ascii_digit()))
                .then(|| lower.len() - rest.len())
        });
        match cut {
            Some(cut) => text = &text[cut..],
            None => break,
        }
    }
    // A date written with slashes (`12/02/2025`) is the same date as the one written with dots (`12.02.2025`).
    if text.contains('/') && text.chars().all(|c| c.is_ascii_digit() || c == '/') {
        return text.replace('/', ".");
    }
    text.to_string()
}

/// A leading date and the version after it (`20241005-1.2.3`, `2024-10-05_v1.2`): the date as one number, and the rest. None unless a
/// dotted version follows the date (a lone date, `2024-10-05-1`, stays what it is).
fn split_date_prefix(text: &str) -> Option<(u64, &str)> {
    let bytes = text.as_bytes();
    let digits = |from: usize, count: usize| {
        bytes.len() >= from + count && bytes[from..from + count].iter().all(u8::is_ascii_digit)
    };
    let sep = |at: usize| {
        bytes
            .get(at)
            .is_some_and(|b| matches!(b, b'-' | b'.' | b'_'))
    };
    let (end, date) = if digits(0, 8) && !digits(0, 9) {
        (8, text[..8].parse::<u64>().ok()?)
    } else if digits(0, 4) && sep(4) && digits(5, 2) && sep(7) && digits(8, 2) {
        (
            10,
            format!("{}{}{}", &text[..4], &text[5..7], &text[8..10])
                .parse()
                .ok()?,
        )
    } else {
        return None;
    };
    let rest = text[end..].trim_start_matches(['-', '_', ' ']);
    let version = rest
        .strip_prefix(['v', 'V'])
        .filter(|r| r.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or(rest);
    (rest.len() < text.len() - end
        && version.contains('.')
        && version.starts_with(|c: char| c.is_ascii_digit()))
    .then_some((date, version))
}

/// The numbers at the start of a version (`1.2.3` of `1.2.3-beta`) and what follows them (`-beta`).
fn split_numbers(text: &str) -> Option<(Vec<u64>, String)> {
    let end = text
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(text.len());
    let (numbers, rest) = text.split_at(end);
    let numbers = numbers.trim_end_matches('.');
    if numbers.is_empty() || !numbers.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let parts: Option<Vec<u64>> = numbers
        .split('.')
        .map(|p| {
            if p.is_empty() || p.len() > 12 {
                None
            } else {
                p.parse().ok()
            }
        })
        .collect();
    Some((parts?, rest.trim().to_ascii_lowercase()))
}

fn compare_numbers(a: &[u64], b: &[u64]) -> std::cmp::Ordering {
    let len = a.len().max(b.len());
    for i in 0..len {
        let (x, y) = (
            a.get(i).copied().unwrap_or(0),
            b.get(i).copied().unwrap_or(0),
        );
        if x != y {
            return x.cmp(&y);
        }
    }
    std::cmp::Ordering::Equal
}

/// A first number this large is a date (`20240501`), not a version: it is never ordered against a real version number.
fn date_like(numbers: &[u64]) -> bool {
    numbers.first().is_some_and(|n| *n >= 1_000_000)
}

/// What follows a version's numbers without the build information that never changes which version it is: semver metadata (`+r5`) and a
/// git-describe tail (`-a12ce33`, seven to forty hex digits with a letter and a digit in them).
fn without_build(rest: &str) -> &str {
    let rest = rest.split('+').next().unwrap_or_default();
    match rest.strip_prefix('-') {
        Some(hash)
            if (7..=40).contains(&hash.len())
                && hash.chars().all(|c| c.is_ascii_hexdigit())
                && hash.chars().any(|c| c.is_ascii_digit())
                && hash.chars().any(|c| c.is_ascii_alphabetic()) =>
        {
            ""
        }
        _ => rest,
    }
}

/// A packaging revision after the same numbers (`3.2.1-2` is the second build of `3.2.1`): `-` and one to three digits, nothing else.
fn revision_tail(rest: &str) -> Option<u64> {
    let digits = rest.strip_prefix('-')?;
    (!digits.is_empty() && digits.len() <= 3 && digits.chars().all(|c| c.is_ascii_digit()))
        .then(|| digits.parse().ok())
        .flatten()
}

/// Whether `installed` is a later packaging build of the very version `latest` names (`3.2.1-2` of `3.2.1`): the same numbers and a bare build number after
/// them. It is the same version of the program, so it is never "newer than the list".
pub fn is_later_build_of(installed: &str, latest: &str) -> bool {
    let (installed, latest) = (normalise_version(installed), normalise_version(latest));
    let (Some((a, a_rest)), Some((b, b_rest))) =
        (split_numbers(&installed), split_numbers(&latest))
    else {
        return false;
    };
    !date_like(&a)
        && compare_numbers(&a, &b) == std::cmp::Ordering::Equal
        && revision_tail(&a_rest).is_some()
        && b_rest.is_empty()
}

/// A tail that says "a fix of this version": `-fix`, `-hotfix`, `.fix`, `-patch`, `-fix2` (a bare `fix` counts as the first).
fn fix_tail(rest: &str) -> Option<(String, u64)> {
    let rest = rest.trim_start_matches(['-', '_', '.', ' ', '+']);
    let word: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect();
    if !matches!(word.as_str(), "fix" | "hotfix" | "patch") {
        return None;
    }
    let digits = rest[word.len()..].trim_start_matches(['-', '_', '.', ' ']);
    if digits.is_empty() {
        return Some((word, 1));
    }
    digits.parse::<u64>().ok().map(|n| (word, n))
}

/// A version that starts with a word (`beta129.09`, `build-12`, `rc2`): the word in lower case and what follows it (the separators after the word
/// are dropped). None unless the word is at least two letters and a digit follows it.
fn split_word_prefix(text: &str) -> Option<(String, &str)> {
    let end = text
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(text.len());
    if end < 2 {
        return None;
    }
    let rest = text[end..].trim_start_matches(['-', '_', ' ', '.']);
    rest.starts_with(|c: char| c.is_ascii_digit())
        .then(|| (text[..end].to_ascii_lowercase(), rest))
}

/// Two normalised versions, by their numbers: any number of dotted parts (a missing part is 0, `1.14` is after `1.0.13`, a four-part version after
/// `1.5.6`), then the tail. A fix tail (`-fix`, `-hotfix`, `-patch`) is after the same numbers without one.
fn compare_plain(installed: &str, latest: &str) -> VersionOrder {
    let (Some((a, a_rest)), Some((b, b_rest))) = (split_numbers(installed), split_numbers(latest))
    else {
        return VersionOrder::Unknown;
    };
    if date_like(&a) != date_like(&b) {
        return VersionOrder::Unknown;
    }
    match compare_numbers(&a, &b) {
        // Different numbers decide, whatever follows them (1.3-beta is still after 1.2).
        std::cmp::Ordering::Less => VersionOrder::Older,
        std::cmp::Ordering::Greater => VersionOrder::Newer,
        // The same numbers: equal text after them is the same version (semver build metadata, `1.4.1+r5`, never changes which version it is);
        // a fix tail puts a version after the same one without it; any other different tail (`1.3` and `1.3b`) cannot be ordered.
        std::cmp::Ordering::Equal => {
            if a_rest == b_rest || without_build(&a_rest) == without_build(&b_rest) {
                return VersionOrder::Same;
            }
            match (a_rest.is_empty(), b_rest.is_empty()) {
                (true, false)
                    if fix_tail(&b_rest).is_some() || revision_tail(&b_rest).is_some() =>
                {
                    VersionOrder::Older
                }
                (false, true)
                    if fix_tail(&a_rest).is_some() || revision_tail(&a_rest).is_some() =>
                {
                    VersionOrder::Newer
                }
                (false, false)
                    if revision_tail(&a_rest).is_some() && revision_tail(&b_rest).is_some() =>
                {
                    match revision_tail(&a_rest).cmp(&revision_tail(&b_rest)) {
                        std::cmp::Ordering::Less => VersionOrder::Older,
                        std::cmp::Ordering::Equal => VersionOrder::Same,
                        std::cmp::Ordering::Greater => VersionOrder::Newer,
                    }
                }
                (false, false) => match (fix_tail(&a_rest), fix_tail(&b_rest)) {
                    (Some((wa, na)), Some((wb, nb))) if wa == wb => match na.cmp(&nb) {
                        std::cmp::Ordering::Less => VersionOrder::Older,
                        std::cmp::Ordering::Equal => VersionOrder::Same,
                        std::cmp::Ordering::Greater => VersionOrder::Newer,
                    },
                    _ => VersionOrder::Unknown,
                },
                _ => VersionOrder::Unknown,
            }
        }
    }
}

/// Compares the version found on a card (`installed`) with the newest one named (`latest`). Free text is the rule in this world
/// (dates, `1.0b`, `n/a`), so the answer is `Older` or `Newer` only when it can be proven from the numbers; anything else that is
/// different is `Unknown`, and the caller then offers the newest version as the person's own choice, never as "update ready".
///
/// What is understood: a leading `v`, `nxt-`, `version ` or `release-` (`nxt-3.0.2` is `3.0.2`); a date before a version
/// (`20241005-1.2.3`; two dates order by the date first); the same word before the numbers on both sides (`beta108.4c` is older than
/// `beta129.09`; `beta` and `rc` versions are never ordered against each other); dotted numbers of any length compared one by one with a missing part as 0
/// (`1.0.13` is older than `1.14`, a three-part version older than a later four-part one); and a `-fix`, `-hotfix` or `-patch` tail, which is after the same numbers
/// without it (`2.0.1` is older than `2.0.1-fix`).
pub fn compare_versions(installed: &str, latest: &str) -> VersionOrder {
    let (installed, latest) = (normalise_version(installed), normalise_version(latest));
    if installed.eq_ignore_ascii_case(&latest) {
        return VersionOrder::Same;
    }
    match (split_date_prefix(&installed), split_date_prefix(&latest)) {
        (Some((x, _)), Some((y, _))) if x != y => {
            if x < y {
                VersionOrder::Older
            } else {
                VersionOrder::Newer
            }
        }
        (Some((_, a)), Some((_, b))) => compare_plain(a, b),
        (Some((_, a)), None) => compare_plain(a, &latest),
        (None, Some((_, b))) => compare_plain(&installed, b),
        // The same word before the numbers on both sides (`beta108.4c`, `beta129.09`): the numbers after it decide. A different word, or a
        // word on one side only, cannot be ordered (`compare_plain` finds no numbers to start from).
        (None, None) => match (split_word_prefix(&installed), split_word_prefix(&latest)) {
            (Some((word_a, a)), Some((word_b, b))) if word_a == word_b => compare_plain(a, b),
            _ => compare_plain(&installed, &latest),
        },
    }
}

// ---------------------------------------------------------------------------------------------
// The starter list and the merge

/// Removes pictures (emoji and symbols) from a display name: the app shows real icons, never emoji.
pub fn clean_name(name: &str) -> String {
    let kept: String = name
        .chars()
        .filter(|c| {
            c.is_alphanumeric() && (*c as u32) < 0x2000
                || c.is_ascii_graphic()
                || *c == ' '
                || ((*c as u32) >= 0x00A0 && (*c as u32) <= 0x024F)
        })
        .collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Lower case letters and digits only, for matching names written in different styles (`sys-clk`, `sys_clk`, `Sys Clk`).
pub fn squash(text: &str) -> String {
    text.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// `owner/repo` in lower case from a repository address (`https://github.com/Owner/Repo.git`), None for another host.
pub fn github_repo_of(url: &str) -> Option<String> {
    let rest = url
        .trim()
        .strip_prefix("https://github.com/")
        .or_else(|| url.trim().strip_prefix("http://github.com/"))
        .or_else(|| url.trim().strip_prefix("https://www.github.com/"))?;
    let mut parts = rest.split('/').filter(|p| !p.is_empty());
    let owner = parts.next()?;
    let repo = parts.next()?.trim_end_matches(".git");
    (!owner.is_empty() && !repo.is_empty()).then(|| format!("{owner}/{repo}").to_ascii_lowercase())
}

/// One entry of the reviewed starter list (the owner's recommended apps).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Starter {
    pub id: String,
    /// The display name with no emoji.
    pub name: String,
    /// What follows ` - ` in the name (`Game Hack`), a first one-line description.
    pub note: Option<String>,
    /// `owner/repo` of the GitHub release it comes from (its own case).
    pub repo: Option<String>,
    pub alt_repo: Option<String>,
    /// Title ids of the background modules it installs.
    pub title_ids: Vec<String>,
}

pub fn starters_from(sources: &[Source]) -> Vec<Starter> {
    sources
        .iter()
        .map(|s| {
            let cleaned = clean_name(&s.name);
            let (name, note) = match cleaned.split_once(" - ") {
                Some((name, note)) => (name.trim().to_string(), Some(note.trim().to_string())),
                None => (cleaned, None),
            };
            Starter {
                id: s.id.clone(),
                name: if name.is_empty() { s.id.clone() } else { name },
                note: note.filter(|n| !n.is_empty()),
                repo: s
                    .source
                    .as_ref()
                    .and_then(|d| d.repo.clone())
                    .or_else(|| s.github_repo.clone()),
                alt_repo: s
                    .alt_source
                    .as_ref()
                    .and_then(|d| d.repo.clone())
                    .or_else(|| s.alt_github_repo.clone()),
                title_ids: s.title_ids.clone().unwrap_or_default(),
            }
        })
        .collect()
}

/// One app of the merged list: a starter, a catalogue package, or both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppEntry {
    /// The canonical id: the starter's id, else the package name in lower case with `-` and `.` as `_`.
    pub id: String,
    pub name: String,
    pub summary: Option<String>,
    pub category: Option<String>,
    pub author: Option<String>,
    pub license: Option<String>,
    pub project_url: Option<String>,
    pub starter: Option<Starter>,
    pub package: Option<CatalogPackage>,
}

impl AppEntry {
    /// The repository of the GitHub release it can be looked up from, when it has one.
    pub fn repo(&self) -> Option<&str> {
        self.starter.as_ref().and_then(|s| s.repo.as_deref())
    }

    /// The title ids of the background modules it installs (empty for an ordinary app).
    pub fn title_ids(&self) -> &[String] {
        self.starter
            .as_ref()
            .map(|s| s.title_ids.as_slice())
            .unwrap_or_default()
    }

    /// The store lists ANOTHER project under this entry's name: the entry is a background module (it has `title_ids`) with a GitHub release of
    /// its own, and the package's project page is a different GitHub repository than that release's (or its alternative's). The merge matched
    /// them by name only, so the package can be a different program (or a different packaging: the store's `sys-ftpd` is a Hekate `.kip` from
    /// another project) and is not the one to take this entry's newest version from. False when either side does not say (no repository, a page
    /// on another host), so nothing is assumed.
    pub fn store_lists_another_project(&self) -> bool {
        let Some(starter) = &self.starter else {
            return false;
        };
        if starter.title_ids.is_empty() {
            return false;
        }
        let own: Vec<String> = [&starter.repo, &starter.alt_repo]
            .into_iter()
            .flatten()
            .map(|r| r.to_ascii_lowercase())
            .collect();
        let listed = self
            .package
            .as_ref()
            .and_then(|p| p.url.as_deref())
            .and_then(github_repo_of);
        !own.is_empty() && listed.is_some_and(|r| !own.contains(&r))
    }

    /// The origins this app can come from, in the order they are preferred (the starter list's GitHub release, then the store).
    pub fn origins(&self) -> Vec<(&'static str, Option<String>)> {
        let mut out = Vec::new();
        if let Some(starter) = &self.starter {
            out.push(("builtin", starter.repo.clone()));
        }
        if let Some(package) = &self.package {
            out.push(("appstore", Some(package.name.clone())));
        }
        out
    }
}

/// The id a catalogue-only package gets.
pub fn package_id(name: &str) -> String {
    name.to_ascii_lowercase().replace(['-', '.', ' '], "_")
}

fn entry_of_package(package: &CatalogPackage) -> AppEntry {
    AppEntry {
        id: package_id(&package.name),
        name: clean_name(&package.title),
        summary: package.summary.clone(),
        category: package.category.clone(),
        author: package.author.clone(),
        license: package.license.clone(),
        project_url: package.url.clone(),
        starter: None,
        package: Some(package.clone()),
    }
}

/// Finds the catalogue package a starter is the same app as: by repository address first, then by name written in any style.
fn package_for<'a>(starter: &Starter, catalogue: &'a Catalogue) -> Option<&'a CatalogPackage> {
    let repos: Vec<String> = [&starter.repo, &starter.alt_repo]
        .into_iter()
        .flatten()
        .map(|r| r.to_ascii_lowercase())
        .collect();
    if let Some(found) = catalogue.packages.iter().find(|p| {
        p.url
            .as_deref()
            .and_then(github_repo_of)
            .is_some_and(|r| repos.contains(&r))
    }) {
        return Some(found);
    }
    let mut names = vec![squash(&starter.id), squash(&starter.name)];
    for repo in repos.iter() {
        if let Some((_, name)) = repo.split_once('/') {
            names.push(squash(name));
        }
    }
    names.retain(|n| n.len() >= 3);
    catalogue
        .packages
        .iter()
        .find(|p| names.contains(&squash(&p.name)) || names.contains(&squash(&p.title)))
}

/// The starters, each merged with the catalogue package it is the same app as (when the catalogue is known). Order: the starter list's.
pub fn merge(starters: &[Starter], catalogue: Option<&Catalogue>) -> Vec<AppEntry> {
    starters
        .iter()
        .map(|starter| {
            let package = catalogue.and_then(|c| package_for(starter, c)).cloned();
            AppEntry {
                id: starter.id.clone(),
                name: starter.name.clone(),
                summary: package
                    .as_ref()
                    .and_then(|p| p.summary.clone())
                    .or_else(|| starter.note.clone()),
                category: package.as_ref().and_then(|p| p.category.clone()),
                author: package.as_ref().and_then(|p| p.author.clone()),
                license: package.as_ref().and_then(|p| p.license.clone()),
                project_url: package.as_ref().and_then(|p| p.url.clone()).or_else(|| {
                    starter
                        .repo
                        .as_ref()
                        .map(|r| format!("https://github.com/{r}"))
                }),
                starter: Some(starter.clone()),
                package,
            }
        })
        .collect()
}

/// Every catalogue package that no starter claimed, as entries of their own.
pub fn catalogue_only(starters: &[Starter], catalogue: &Catalogue) -> Vec<AppEntry> {
    let claimed: std::collections::BTreeSet<String> = starters
        .iter()
        .filter_map(|s| package_for(s, catalogue))
        .map(|p| p.name.to_ascii_lowercase())
        .collect();
    catalogue
        .packages
        .iter()
        .filter(|p| !claimed.contains(&p.name.to_ascii_lowercase()))
        .map(entry_of_package)
        .collect()
}

/// The whole merged list: starters (with their catalogue match) first, then the rest of the catalogue.
pub fn merged_all(starters: &[Starter], catalogue: Option<&Catalogue>) -> Vec<AppEntry> {
    let mut all = merge(starters, catalogue);
    if let Some(catalogue) = catalogue {
        all.extend(catalogue_only(starters, catalogue));
    }
    all
}

/// A one-letter stand-in for an app that has no icon to show.
pub fn monogram(name: &str) -> String {
    name.chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_else(|| "?".to_string())
}

/// One row of the browsable list.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CatalogRow {
    pub id: String,
    pub name: String,
    pub summary: Option<String>,
    pub author: Option<String>,
    pub category: Option<String>,
    pub license: Option<String>,
    /// The store's version (free text), when the store has the app.
    pub version: Option<String>,
    pub updated: Option<String>,
    pub downloads: Option<u64>,
    pub bytes: Option<u64>,
    /// In the reviewed starter list.
    pub recommended: bool,
    pub project_url: Option<String>,
    /// Where it can come from, preferred first: `builtin` (with the repository) and `appstore` (with the package name).
    pub origins: Vec<RowOrigin>,
    /// The store's picture name (`icon_get { kind: "catalog", name }`), None for an app the store does not carry.
    pub icon_name: Option<String>,
    pub letter: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct RowOrigin {
    pub kind: &'static str,
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CategoryCount {
    pub id: String,
    pub count: usize,
}

/// What a page of the list is asked.
#[derive(Debug, Clone, Default)]
pub struct ListQuery {
    pub query: Option<String>,
    pub category: Option<String>,
    pub recommended_only: bool,
    pub offset: usize,
    pub limit: usize,
}

/// A page of rows with the numbers a screen needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListPage {
    pub total: usize,
    pub matched: usize,
    pub rows: Vec<CatalogRow>,
    pub categories: Vec<CategoryCount>,
}

fn row_of(entry: &AppEntry) -> CatalogRow {
    CatalogRow {
        id: entry.id.clone(),
        name: entry.name.clone(),
        summary: entry.summary.clone(),
        author: entry.author.clone(),
        category: entry.category.clone(),
        license: entry.license.clone(),
        version: entry.package.as_ref().map(|p| p.version.clone()),
        updated: entry.package.as_ref().and_then(|p| p.updated.clone()),
        downloads: entry.package.as_ref().and_then(|p| p.downloads),
        bytes: entry.package.as_ref().and_then(|p| p.bytes),
        recommended: entry.starter.is_some(),
        project_url: entry.project_url.clone(),
        origins: entry
            .origins()
            .into_iter()
            .map(|(kind, name)| RowOrigin { kind, name })
            .collect(),
        icon_name: entry.package.as_ref().map(|p| p.name.clone()),
        letter: monogram(&entry.name),
    }
}

/// Searches (name, id, summary, author, store title), filters by category and starter list, orders (recommended first, then by
/// name) and cuts a page. The counts per category are those of the search before the category filter, so a menu can show them.
pub fn list_rows(entries: &[AppEntry], query: &ListQuery) -> ListPage {
    let needle = query
        .query
        .as_deref()
        .map(|q| q.trim().to_ascii_lowercase())
        .filter(|q| !q.is_empty());
    let searched: Vec<&AppEntry> = entries
        .iter()
        .filter(|e| !query.recommended_only || e.starter.is_some())
        .filter(|e| {
            needle.as_deref().is_none_or(|n| {
                [
                    Some(e.name.as_str()),
                    Some(e.id.as_str()),
                    e.summary.as_deref(),
                    e.author.as_deref(),
                    e.package.as_ref().map(|p| p.title.as_str()),
                ]
                .into_iter()
                .flatten()
                .any(|text| text.to_ascii_lowercase().contains(n))
            })
        })
        .collect();
    let mut by_category: BTreeMap<String, usize> = BTreeMap::new();
    for entry in &searched {
        if let Some(category) = &entry.category {
            *by_category.entry(category.clone()).or_insert(0) += 1;
        }
    }
    let mut matched: Vec<&AppEntry> = searched
        .into_iter()
        .filter(|e| {
            query
                .category
                .as_deref()
                .filter(|c| !c.is_empty())
                .is_none_or(|c| {
                    e.category
                        .as_deref()
                        .is_some_and(|ec| ec.eq_ignore_ascii_case(c))
                })
        })
        .collect();
    matched.sort_by(|a, b| {
        b.starter.is_some().cmp(&a.starter.is_some()).then_with(|| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        })
    });
    let limit = if query.limit == 0 {
        100
    } else {
        query.limit.min(200)
    };
    ListPage {
        total: entries.len(),
        matched: matched.len(),
        rows: matched
            .into_iter()
            .skip(query.offset)
            .take(limit)
            .map(row_of)
            .collect(),
        categories: by_category
            .into_iter()
            .map(|(id, count)| CategoryCount { id, count })
            .collect(),
    }
}

/// Counts per category, for a filter menu.
pub fn category_counts(entries: &[AppEntry]) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for entry in entries {
        if let Some(category) = &entry.category {
            *counts.entry(category.clone()).or_insert(0) += 1;
        }
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A trimmed `repo.json` in the store's format, with the awkward entries the real list has (a date as the version, a
    /// letter suffix, no licence, a number where text is expected, an unsafe name).
    const REPO: &str = r#"{"packages":[
      {"name":"Checkpoint","title":"Checkpoint","author":"FlagBrew","category":"tool","version":"3.8.0","license":"GPLv3","description":"Save Manager","url":"https://github.com/FlagBrew/Checkpoint","binary":"/switch/Checkpoint/Checkpoint.nro","md5":"abc","filesize":3557192,"updated":"13/11/2021","app_dls":120000},
      {"name":"hekate","title":"Hekate","author":"CTCaer","category":"advanced","version":"6.5.5","license":"GPLv2","description":"Bootloader","url":"https://github.com/CTCaer/hekate","binary":"/bootloader/update.bin","updated":"12/11/2026"},
      {"name":"sys-clk","title":"sys-clk","author":"retronx-team","category":"tool","version":"2.0.1","license":"Beerware","description":"Overclocking","url":"https://github.com/retronx-team/sys-clk"},
      {"name":"dated","title":"A dated one","version":20240501,"license":"n/a","description":"Version is a date"},
      {"name":"betaapp","title":"Beta App","version":"1.0b"},
      {"name":"../evil","title":"Evil","version":"1.0"},
      {"name":"noversion","title":"No version"},
      {"name":"Checkpoint","title":"Duplicate","version":"9.9.9"}
    ],"categories":[{"name":"tool"}]}"#;

    #[test]
    fn the_repo_list_is_parsed_with_the_fields_the_screens_show() {
        let catalogue = parse_repo(REPO).expect("a catalogue");
        // The unsafe name, the package with no version and the duplicate are skipped.
        assert_eq!(catalogue.packages.len(), 5);
        let checkpoint = catalogue.find("checkpoint").unwrap();
        assert_eq!(checkpoint.version, "3.8.0");
        assert_eq!(checkpoint.author.as_deref(), Some("FlagBrew"));
        assert_eq!(checkpoint.category.as_deref(), Some("tool"));
        assert_eq!(checkpoint.license.as_deref(), Some("GPLv3"));
        assert_eq!(checkpoint.bytes, Some(3_557_192));
        assert_eq!(
            checkpoint.binary.as_deref(),
            Some("switch/Checkpoint/Checkpoint.nro")
        );
        assert_eq!(checkpoint.downloads, Some(120_000));
        // A number where text is expected is kept as text.
        assert_eq!(catalogue.find("dated").unwrap().version, "20240501");
        assert_eq!(catalogue.find("betaapp").unwrap().license, None);
        // A bare list works too; text that is not a catalogue does not.
        assert_eq!(
            parse_repo(r#"[{"name":"A","version":"1"}]"#)
                .unwrap()
                .packages
                .len(),
            1
        );
        assert!(parse_repo("<html>").is_none());
        assert!(parse_repo(r#"{"nothing":1}"#).is_none());
        assert_eq!(parse_repo(r#"{"packages":[]}"#).unwrap().packages.len(), 0);
    }

    #[test]
    fn names_are_checked_before_they_reach_an_address() {
        assert!(safe_package_name("sys-clk"));
        assert!(!safe_package_name("../x"));
        assert!(!safe_package_name("a/b"));
        assert!(!safe_package_name(""));
        assert_eq!(
            icon_url("Checkpoint").as_deref(),
            Some("https://switch.cdn.fortheusers.org/packages/Checkpoint/icon.png")
        );
        assert_eq!(icon_url("a b"), None);
    }

    #[test]
    fn versions_are_ordered_only_when_it_can_be_proven() {
        use VersionOrder::*;
        assert_eq!(compare_versions("1.6.2", "1.6.3"), Older);
        assert_eq!(compare_versions("1.6.3", "1.6.3"), Same);
        assert_eq!(compare_versions("v1.6.3", "1.6.3"), Same);
        assert_eq!(compare_versions("1.7.0", "1.6.3"), Newer);
        assert_eq!(
            compare_versions("1.10.0", "1.9.9"),
            Newer,
            "numbers, not text"
        );
        assert_eq!(compare_versions("1.0", "1.0.0"), Same);
        // Parts of different lengths are compared one by one with a missing part as 0 (1.14 is after 1.13, and after 1.0.14).
        assert_eq!(compare_versions("1.0.14", "1.14"), Older);
        assert_eq!(compare_versions("0.9", "1.0.0"), Older);
        assert_eq!(compare_versions("1.14", "1.0.14"), Newer);
        assert_eq!(compare_versions("1.13", "1.14"), Older);
        assert_eq!(compare_versions("2.0", "2.0.1"), Older);
        assert_eq!(compare_versions("2", "2.0.1"), Older);
        // A suffix after different numbers still orders; a different suffix on the same numbers does not.
        assert_eq!(compare_versions("1.2", "1.3b"), Older);
        assert_eq!(compare_versions("1.3", "1.3b"), Unknown);
        assert_eq!(compare_versions("1.4.1+r5", "1.4.1"), Same);
        assert_eq!(compare_versions("1.3b", "1.3b"), Same);
        assert_eq!(compare_versions("1.3-beta", "1.3-BETA"), Same);
        // Dates against version numbers, words, and nothing are never ordered.
        assert_eq!(compare_versions("20240501", "20250102"), Older);
        assert_eq!(compare_versions("1.2.3", "20240501"), Unknown);
        assert_eq!(compare_versions("20240501", "1.2.3"), Unknown);
        assert_eq!(compare_versions("n/a", "1.0"), Unknown);
        assert_eq!(compare_versions("nightly", "stable"), Unknown);
        assert_eq!(compare_versions("2024-05-01", "2024-06-01"), Unknown);
        assert_eq!(compare_versions("", "1.0"), Unknown);
        assert_eq!(compare_versions("1.0", ""), Unknown);
    }

    /// The six cards the owner found under "Worth a look" (2026-12-02), with the exact strings the card and the list showed.
    #[test]
    fn the_strings_of_the_owners_worth_a_look_list_are_ordered_where_they_can_be_proven() {
        use VersionOrder::*;
        // Sigpatch Module: installed 1.5.6, list 1.6.3 with a fourth part 0 (parts of different lengths; the list's string is built from its four parts).
        let four = ["1", "6", "3", "0"].join(".");
        assert_eq!(compare_versions("1.5.6", &four), Older);
        assert_eq!(compare_versions(&four, "1.5.6"), Newer);
        assert_eq!(compare_versions("1.6.3", &four), Same);
        // Overclock Module: installed 2.0.1, list 2.0.1-fix (a fix is after the base).
        assert_eq!(compare_versions("2.0.1", "2.0.1-fix"), Older);
        assert_eq!(compare_versions("2.0.1-fix", "2.0.1"), Newer);
        assert_eq!(compare_versions("2.0.1", "2.0.1-hotfix"), Older);
        assert_eq!(compare_versions("2.0.1", "2.0.1.fix"), Older);
        assert_eq!(compare_versions("2.0.1-fix", "2.0.1-fix"), Same);
        assert_eq!(compare_versions("2.0.1-fix", "2.0.1-fix2"), Older);
        assert_eq!(compare_versions("2.0.1-fix", "2.0.1-hotfix"), Unknown);
        assert_eq!(compare_versions("2.0.1", "2.0.2-fix"), Older);
        assert_eq!(
            compare_versions("2.0.1", "2.0.1-beta"),
            Unknown,
            "a pre-release tail is not a fix"
        );
        // switch-ezremote-client: installed 1.0.13, list 1.14.
        assert_eq!(compare_versions("1.0.13", "1.14"), Older);
        assert_eq!(compare_versions("1.14", "1.13"), Newer);
        // switch_theme_injector: installed 2.8.2, list nxt-3.0.2 (the word is dropped).
        assert_eq!(compare_versions("2.8.2", "nxt-3.0.2"), Older);
        assert_eq!(compare_versions("nxt-3.0.2", "3.0.2"), Same);
        assert_eq!(compare_versions("NXT_3.0.2", "v3.0.2"), Same);
        assert_eq!(compare_versions("version 2.1", "release-2.2"), Older);
        // Overlay Loader and Breeze-Beta: nothing to compare (the card's version cannot be read), so nothing is claimed.
        assert_eq!(compare_versions("", "1.0.7"), Unknown);
        assert_eq!(compare_versions("", "beta129.06"), Unknown);
        // The same word before the numbers on both sides: the numbers decide (Breeze-Beta's `beta108.4c` is behind `beta129.09`).
        assert_eq!(compare_versions("beta108.4c", "beta129.06"), Older);
        assert_eq!(compare_versions("beta108.4c", "beta129.09"), Older);
    }

    #[test]
    fn a_word_before_the_numbers_orders_by_the_numbers_only_when_both_sides_use_the_same_word() {
        use VersionOrder::*;
        assert_eq!(compare_versions("beta129.09", "beta129.10"), Older);
        assert_eq!(compare_versions("beta129.10", "beta129.09"), Newer);
        assert_eq!(compare_versions("beta129.09", "beta129.9"), Same);
        assert_eq!(compare_versions("beta129.09", "BETA129.09"), Same);
        assert_eq!(compare_versions("Beta99t pr2", "beta129.09"), Older);
        assert_eq!(compare_versions("beta-2.0", "Beta_10.0"), Older);
        assert_eq!(compare_versions("build12", "build9"), Newer);
        // The numbers decide whatever letter follows them; the same numbers with different letters cannot be ordered.
        assert_eq!(compare_versions("beta129.4c", "beta129.4d"), Unknown);
        // A different word, or a word on one side only, is never ordered.
        assert_eq!(compare_versions("alpha5", "beta1"), Unknown);
        assert_eq!(compare_versions("beta5", "1.0"), Unknown);
        assert_eq!(compare_versions("1.0", "beta5"), Unknown);
        // One letter is not a word (`r5` stays unordered), and a word with no number after it is just text.
        assert_eq!(compare_versions("r5", "r6"), Unknown);
        assert_eq!(compare_versions("nightly", "stable"), Unknown);
    }

    #[test]
    fn dates_before_a_version_are_set_aside_and_two_dates_order_by_the_date() {
        use VersionOrder::*;
        assert_eq!(compare_versions("20241005-1.2.3", "1.3.0"), Older);
        assert_eq!(compare_versions("1.3.0", "2024-10-05_v1.2.3"), Newer);
        assert_eq!(compare_versions("20241005-1.2.3", "20250102-1.2.3"), Older);
        assert_eq!(compare_versions("20250102-1.0.0", "20241005-9.9.9"), Newer);
        assert_eq!(compare_versions("20241005-1.2.3", "20241005-1.2.4"), Older);
        // A lone date, or a date and a build number, is never turned into a version.
        assert_eq!(compare_versions("20241005", "1.2.3"), Unknown);
        assert_eq!(compare_versions("2024-10-05-1", "2024-10-06-1"), Unknown);
    }

    #[test]
    fn a_git_hash_tail_is_build_information_and_a_numeric_revision_is_after_the_same_numbers() {
        use VersionOrder::*;
        // EdiZon overlay and nx-hbmenu on a real card: `v1.0.15-a12ce33`, `3.5.1-2c53af5`.
        assert_eq!(compare_versions("v1.0.15-a12ce33", "1.0.15"), Same);
        assert_eq!(compare_versions("3.5.1-2c53af5", "3.5.1"), Same);
        assert_eq!(compare_versions("1.0.14-a12ce33", "1.0.15"), Older);
        // ftpd classic: `3.2.1-2` is the second build of 3.2.1.
        assert_eq!(compare_versions("3.2.1-2", "3.2.1"), Newer);
        assert_eq!(compare_versions("3.2.1", "3.2.1-2"), Older);
        assert_eq!(compare_versions("3.2.1-2", "3.2.1-3"), Older);
        assert_eq!(compare_versions("3.2.1-2", "3.2.1-2"), Same);
        // A word is still a word: `1.3` and `1.3b` cannot be ordered, a short hex-looking word is not a hash.
        assert_eq!(compare_versions("1.3b", "1.3"), Unknown);
        assert_eq!(compare_versions("1.3-beta", "1.3"), Unknown);
        assert_eq!(compare_versions("1.3-face", "1.3"), Unknown);
    }

    #[test]
    fn a_date_with_slashes_is_the_same_date_written_with_dots() {
        use VersionOrder::*;
        // JKSV: the card's file says `12.02.2025`, the store lists `12/02/2025`.
        assert_eq!(compare_versions("12.02.2025", "12/02/2025"), Same);
        assert_eq!(compare_versions("12.02.2025", "12/03/2025"), Older);
    }

    fn starters() -> Vec<Starter> {
        let json = r#"[
          {"id":"checkpoint","name":"📦 Checkpoint","source":{"type":"github_release","repo":"BernardoGiordano/Checkpoint"}},
          {"id":"sys_clk","name":"⚙️ Overclock Module","source":{"type":"github_release","repo":"retronx-team/sys-clk"},"title_ids":["00FF0000636C6BFF"]},
          {"id":"edizon_overlay","name":"💾 edizon_overlay - Game Hack","source":{"type":"github_release","repo":"proferabg/EdiZon-Overlay"}},
          {"id":"hekate","name":"🚀 Hekate Bootloader","source":{"type":"github_release","repo":"CTCaer/hekate"}}
        ]"#;
        let sources: Vec<Source> = serde_json::from_str(json).unwrap();
        starters_from(&sources)
    }

    #[test]
    fn display_names_never_carry_emoji() {
        let list = starters();
        assert_eq!(list[0].name, "Checkpoint");
        assert_eq!(list[1].name, "Overclock Module");
        assert_eq!(list[2].name, "edizon_overlay");
        assert_eq!(list[2].note.as_deref(), Some("Game Hack"));
        assert_eq!(clean_name("\u{1F30D} Atmosphere CFW"), "Atmosphere CFW");
        assert_eq!(clean_name("Plain name (v2)"), "Plain name (v2)");
        assert_eq!(
            clean_name("\u{26A1} Ultrahand Overlay"),
            "Ultrahand Overlay"
        );
    }

    #[test]
    fn a_starter_and_a_package_are_one_app_matched_by_repository_then_by_name() {
        let catalogue = parse_repo(REPO).unwrap();
        let list = starters();
        let merged = merge(&list, Some(&catalogue));
        // By repository address: the starter keeps its own id and gains the store's facts.
        let checkpoint = &merged[0];
        assert_eq!(checkpoint.id, "checkpoint");
        assert_eq!(checkpoint.package.as_ref().unwrap().name, "Checkpoint");
        assert_eq!(checkpoint.license.as_deref(), Some("GPLv3"));
        assert_eq!(checkpoint.summary.as_deref(), Some("Save Manager"));
        assert_eq!(
            checkpoint.origins(),
            vec![
                ("builtin", Some("BernardoGiordano/Checkpoint".to_string())),
                ("appstore", Some("Checkpoint".to_string()))
            ]
        );
        // By name written another way (sys_clk and sys-clk), even though the repository also matches.
        assert_eq!(merged[1].package.as_ref().unwrap().name, "sys-clk");
        // A starter the store does not carry is still a row, with the starter's own note and no store origin.
        assert!(merged[2].package.is_none());
        assert_eq!(merged[2].summary.as_deref(), Some("Game Hack"));
        assert_eq!(merged[2].origins().len(), 1);
        // Without a catalogue every starter is still there.
        assert_eq!(merge(&list, None).len(), 4);
        // The rest of the catalogue is listed once, under canonical ids, and nothing is claimed twice.
        let all = merged_all(&list, Some(&catalogue));
        let ids: Vec<&str> = all.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids.iter().filter(|i| **i == "checkpoint").count(), 1);
        assert!(ids.contains(&"dated") && ids.contains(&"betaapp"));
        assert_eq!(
            all.len(),
            4 + 2,
            "hekate and sys-clk and Checkpoint were claimed by starters"
        );
    }

    #[test]
    fn repository_addresses_are_normalised_and_other_hosts_are_not_github() {
        assert_eq!(
            github_repo_of("https://github.com/Owner/Repo.git").as_deref(),
            Some("owner/repo")
        );
        assert_eq!(
            github_repo_of("https://github.com/Owner/Repo/releases").as_deref(),
            Some("owner/repo")
        );
        assert_eq!(github_repo_of("https://gitlab.com/Owner/Repo"), None);
        assert_eq!(github_repo_of("https://github.com/Owner"), None);
    }

    #[test]
    fn the_list_is_searched_filtered_ordered_and_paged_by_the_engine() {
        let catalogue = parse_repo(REPO).unwrap();
        let all = merged_all(&starters(), Some(&catalogue));
        let page = list_rows(
            &all,
            &ListQuery {
                limit: 3,
                ..Default::default()
            },
        );
        assert_eq!(page.total, 6);
        assert_eq!(page.matched, 6);
        // The starter list comes first, each group by name.
        let names: Vec<&str> = page.rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["Checkpoint", "edizon_overlay", "Hekate Bootloader"]
        );
        assert!(
            page.rows[0].recommended && page.rows[0].icon_name.as_deref() == Some("Checkpoint")
        );
        assert_eq!(page.rows[1].icon_name, None);
        // A search looks in the name, the summary and the author; the category menu counts the search, not the filter.
        let found = list_rows(
            &all,
            &ListQuery {
                query: Some("flagbrew".into()),
                ..Default::default()
            },
        );
        assert_eq!(found.matched, 1);
        let tools = list_rows(
            &all,
            &ListQuery {
                category: Some("tool".into()),
                ..Default::default()
            },
        );
        assert_eq!(tools.matched, 2);
        assert!(
            tools
                .categories
                .iter()
                .any(|c| c.id == "advanced" && c.count == 1)
        );
        assert_eq!(
            list_rows(
                &all,
                &ListQuery {
                    recommended_only: true,
                    ..Default::default()
                }
            )
            .matched,
            4
        );
        // Paging: an offset past the end is an empty page, and a huge limit is capped.
        assert!(
            list_rows(
                &all,
                &ListQuery {
                    offset: 50,
                    ..Default::default()
                }
            )
            .rows
            .is_empty()
        );
        assert_eq!(
            list_rows(
                &all,
                &ListQuery {
                    limit: 100_000,
                    ..Default::default()
                }
            )
            .rows
            .len(),
            6
        );
    }

    #[test]
    fn a_stand_in_letter_is_one_clean_character() {
        assert_eq!(monogram("sys-patch"), "S");
        assert_eq!(monogram("\u{26A1} Ultrahand"), "U");
        assert_eq!(monogram("   "), "?");
    }

    #[test]
    fn the_real_starter_list_has_no_emoji_after_cleaning_and_every_id_is_unique() {
        let sources: Vec<Source> =
            serde_json::from_str(include_str!("../../../configs/sources.defaults.json")).unwrap();
        let list = starters_from(&sources);
        assert_eq!(list.len(), sources.len());
        assert!(
            list.iter()
                .all(|s| !s.name.is_empty() && s.name.chars().all(|c| (c as u32) < 0x2000))
        );
        let ids: std::collections::BTreeSet<&str> = list.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids.len(), list.len());
    }
    #[test]
    fn a_module_entry_knows_when_the_store_lists_another_project_under_its_name() {
        let sources: Vec<Source> = serde_json::from_str(
            r#"[
          {"id":"sys_ftpd","name":"FTP Server","source":{"type":"github_release","repo":"cathery/sys-ftpd"},"alt_source":{"type":"github_release","repo":"JohnDeved/sys-ftpd"},"title_ids":["420000000000000E"]},
          {"id":"ldn_mitm","name":"ldn_mitm","source":{"type":"github_release","repo":"spacemeowx2/ldn_mitm"},"alt_source":{"type":"github_release","repo":"DefenderOfHyrule/ldn_mitm"},"title_ids":["4200000000000010"]},
          {"id":"checkpoint","name":"Checkpoint","source":{"type":"github_release","repo":"BernardoGiordano/Checkpoint"}},
          {"id":"no_page","name":"No Page","source":{"type":"github_release","repo":"a/no-page"},"title_ids":["4200000000000099"]}
        ]"#,
        )
        .unwrap();
        let catalogue = parse_repo(
            r#"{"packages":[
          {"name":"sys-ftpd","title":"sys-ftpd","version":"not listed","url":"https://github.com/jakibaki/sys-ftpd/releases"},
          {"name":"ldn_mitm","title":"ldn_mitm","version":"1.22.3","url":"https://github.com/DefenderOfHyrule/ldn_mitm/releases"},
          {"name":"Checkpoint","title":"Checkpoint","version":"5.3.0","url":"https://github.com/FlagBrew/Checkpoint/releases"},
          {"name":"no-page","title":"No Page","version":"1.0"}
        ]}"#,
        )
        .unwrap();
        let merged = merge(&starters_from(&sources), Some(&catalogue));
        let find = |id: &str| merged.iter().find(|e| e.id == id).unwrap();
        // Matched by name only, and the store's project page is another repository: another project.
        assert!(find("sys_ftpd").store_lists_another_project());
        assert_eq!(
            find("sys_ftpd").title_ids(),
            ["420000000000000E".to_string()]
        );
        // The store's page is the entry's alternative repository, or the entry is no module, or a side does not say: nothing is assumed.
        assert!(!find("ldn_mitm").store_lists_another_project());
        assert!(!find("checkpoint").store_lists_another_project());
        assert!(!find("no_page").store_lists_another_project());
        assert!(find("checkpoint").title_ids().is_empty());
    }
}
