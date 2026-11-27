// ./src-tauri/src/core/catalogaudit.rs
//! Read-only health audit of the update catalog.
//! Operational Notes: for every source and alternate it asks GitHub for the repository and its
//! newest published release and rates it ok / aging / stale / dead, then reports which sources have
//! no healthy secondary. For a stale or dead primary it lists active forks as SUGGESTIONS for a
//! person to review; nothing here edits the catalog. The rating rules are pure functions
//! (`classify`, `coverage`) so they are tested without a network. Set `GITHUB_TOKEN` to avoid the
//! anonymous rate limit; it is read from the environment and never printed.
use anyhow::{Result, anyhow};
use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;

pub const AGING_DAYS: i64 = 180;
pub const STALE_DAYS: i64 = 365;

#[derive(Debug, Clone, Default)]
pub struct RepoFacts {
    /// Set when the repository could not be read (not found, blocked, rate limited).
    pub error: Option<String>,
    pub archived: bool,
    pub disabled: bool,
    pub pushed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone)]
pub struct ReleaseFacts {
    pub tag: String,
    pub published_at: DateTime<Utc>,
    pub prerelease: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Rating {
    /// ok, aging, stale or dead.
    pub rating: &'static str,
    pub reason: String,
    pub age_days: Option<i64>,
    pub tag: Option<String>,
}

/// Rates one repository from facts about it and its newest release.
pub fn classify(repo: &RepoFacts, release: Option<&ReleaseFacts>, now: DateTime<Utc>) -> Rating {
    let dead = |reason: String| Rating {
        rating: "dead",
        reason,
        age_days: None,
        tag: None,
    };
    if let Some(error) = &repo.error {
        return dead(error.clone());
    }
    if repo.archived {
        return dead("repository is archived".into());
    }
    if repo.disabled {
        return dead("repository is disabled".into());
    }
    let Some(release) = release else {
        return dead("no published release".into());
    };
    let age = (now - release.published_at).num_days();
    let (rating, reason) = if age > STALE_DAYS {
        ("stale", format!("newest release is {age} days old"))
    } else if age > AGING_DAYS {
        ("aging", format!("newest release is {age} days old"))
    } else {
        ("ok", format!("released {age} days ago"))
    };
    Rating {
        rating,
        reason,
        age_days: Some(age),
        tag: Some(release.tag.clone()),
    }
}

fn healthy(rating: &Rating) -> bool {
    matches!(rating.rating, "ok" | "aging")
}

/// A source is covered when it, or its alternate, is rated ok or aging.
pub fn coverage(primary: &Rating, alt: Option<&Rating>) -> &'static str {
    match (healthy(primary), alt.map(healthy)) {
        (true, Some(true)) => "primary+alternate",
        (true, Some(false)) => "primary only (alternate unhealthy)",
        (true, None) => "primary only (NO alternate)",
        (false, Some(true)) => "alternate only (primary unhealthy)",
        (false, _) => "NONE healthy",
    }
}

/// An alternate that is not a GitHub release cannot be audited; it counts as healthy.
fn skipped_alt() -> Rating {
    Rating {
        rating: "ok",
        reason: "alternate is not a GitHub release (not audited)".into(),
        age_days: None,
        tag: None,
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ForkSuggestion {
    pub repo: String,
    pub stars: u64,
    pub tag: String,
    pub published: String,
    pub license: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct AuditRow {
    pub id: String,
    pub primary: Option<Rating>,
    pub alt: Option<Rating>,
    pub coverage: Option<&'static str>,
    pub skipped: Option<String>,
    pub fork_suggestions: Vec<ForkSuggestion>,
}

pub struct GitHub {
    client: reqwest::Client,
    token: Option<String>,
}

impl GitHub {
    pub fn new() -> Result<Self> {
        Ok(Self {
            client: reqwest::Client::builder()
                .user_agent("switch-sd-mgr-catalog-audit")
                .timeout(std::time::Duration::from_secs(30))
                .build()?,
            token: std::env::var("GITHUB_TOKEN").ok().filter(|t| !t.is_empty()),
        })
    }

    async fn get(&self, path: &str) -> std::result::Result<Value, String> {
        let mut request = self
            .client
            .get(format!("https://api.github.com/{path}"))
            .header("Accept", "application/vnd.github+json");
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        let response = request.send().await.map_err(|e| e.to_string())?;
        if !response.status().is_success() {
            return Err(format!("HTTP {}", response.status().as_u16()));
        }
        response.json().await.map_err(|e| e.to_string())
    }

    pub async fn repo(&self, name: &str) -> (RepoFacts, Option<Value>) {
        match self.get(&format!("repos/{name}")).await {
            Err(error) => (
                RepoFacts {
                    error: Some(error),
                    ..Default::default()
                },
                None,
            ),
            Ok(value) => (
                RepoFacts {
                    error: None,
                    archived: value["archived"].as_bool().unwrap_or(false),
                    disabled: value["disabled"].as_bool().unwrap_or(false),
                    pushed_at: parse_time(&value["pushed_at"]),
                },
                Some(value),
            ),
        }
    }

    /// Newest stable release; a prerelease only when nothing else exists.
    pub async fn latest_release(&self, name: &str) -> Option<(ReleaseFacts, Value)> {
        let list = self
            .get(&format!("repos/{name}/releases?per_page=8"))
            .await
            .ok()?;
        let releases: Vec<(ReleaseFacts, Value)> = list
            .as_array()?
            .iter()
            .filter(|r| !r["draft"].as_bool().unwrap_or(false))
            .filter_map(|r| {
                Some((
                    ReleaseFacts {
                        tag: r["tag_name"].as_str()?.to_string(),
                        published_at: parse_time(&r["published_at"])?,
                        prerelease: r["prerelease"].as_bool().unwrap_or(false),
                    },
                    r.clone(),
                ))
            })
            .collect();
        let pick = releases
            .iter()
            .position(|(r, _)| !r.prerelease)
            .unwrap_or(0);
        releases.into_iter().nth(pick)
    }

    pub async fn inspect(&self, name: &str, now: DateTime<Utc>) -> Rating {
        let (repo, _) = self.repo(name).await;
        let release = if repo.error.is_none() {
            self.latest_release(name).await
        } else {
            None
        };
        classify(&repo, release.as_ref().map(|(r, _)| r), now)
    }

    async fn fork_suggestions(&self, name: &str, since: DateTime<Utc>) -> Vec<ForkSuggestion> {
        let Ok(forks) = self
            .get(&format!("repos/{name}/forks?sort=stargazers&per_page=8"))
            .await
        else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for fork in forks.as_array().into_iter().flatten() {
            let Some(full_name) = fork["full_name"].as_str() else {
                continue;
            };
            if fork["archived"].as_bool().unwrap_or(false)
                || parse_time(&fork["pushed_at"]).is_none_or(|t| t <= since)
            {
                continue;
            }
            let Some((release, _)) = self.latest_release(full_name).await else {
                continue;
            };
            if release.published_at <= since {
                continue;
            }
            out.push(ForkSuggestion {
                repo: full_name.to_string(),
                stars: fork["stargazers_count"].as_u64().unwrap_or(0),
                tag: release.tag,
                published: release.published_at.format("%Y-%m-%d").to_string(),
                license: fork["license"]["spdx_id"]
                    .as_str()
                    .unwrap_or("none")
                    .to_string(),
            });
        }
        out.truncate(3);
        out
    }

    /// Evidence for one repository: licence, newest release, assets, notes and firmware mentions.
    pub async fn detail(&self, name: &str) -> String {
        let (facts, value) = self.repo(name).await;
        let Some(repo) = value else {
            return format!("{name}: {}", facts.error.unwrap_or_default());
        };
        let mut lines = vec![format!(
            "{}  ({}, {} stars, {}last push {})",
            repo["full_name"].as_str().unwrap_or(name),
            repo["license"]["spdx_id"].as_str().unwrap_or("no licence"),
            repo["stargazers_count"].as_u64().unwrap_or(0),
            if facts.archived { "ARCHIVED, " } else { "" },
            facts
                .pushed_at
                .map(|t| t.format("%Y-%m-%d").to_string())
                .unwrap_or_default()
        )];
        if let Some(parent) = repo["parent"]["full_name"].as_str() {
            lines.push(format!("  fork of {parent}"));
        }
        let Some((release, raw)) = self.latest_release(name).await else {
            lines.push("  no published release".into());
            return lines.join("\n");
        };
        let assets: Vec<String> = raw["assets"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|a| {
                format!(
                    "{} {}KB",
                    a["name"].as_str().unwrap_or("?"),
                    a["size"].as_u64().unwrap_or(0) / 1024
                )
            })
            .collect();
        lines.push(format!(
            "  release {} ({}{}): {}",
            release.tag,
            release.published_at.format("%Y-%m-%d"),
            if release.prerelease {
                ", prerelease"
            } else {
                ""
            },
            assets.join(", ")
        ));
        let body: Vec<&str> = raw["body"]
            .as_str()
            .unwrap_or("")
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        for line in body.iter().take(4) {
            lines.push(format!(
                "  | {}",
                line.chars().take(150).collect::<String>()
            ));
        }
        for line in body.iter().filter(|l| mentions_firmware(l)).take(3) {
            lines.push(format!(
                "  firmware note: {}",
                line.chars().take(150).collect::<String>()
            ));
        }
        lines.join("\n")
    }
}

fn mentions_firmware(line: &str) -> bool {
    let lower = line.to_lowercase();
    lower.contains("firmware")
        || lower
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '.')
            .any(|w| w == "fw" || is_firmware_number(w))
}

fn is_firmware_number(word: &str) -> bool {
    let parts: Vec<&str> = word.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
        && parts[0]
            .parse::<u32>()
            .is_ok_and(|major| (20..30).contains(&major))
}

fn parse_time(value: &Value) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value.as_str()?)
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

fn github_repo(spec: &Value) -> Option<&str> {
    (spec["type"].as_str() == Some("github_release"))
        .then(|| spec["repo"].as_str())
        .flatten()
}

/// Audits every source of a catalog file (the JSON array of source objects).
pub async fn audit(
    sources: &[Value],
    only: &[String],
    forks: bool,
    github: &GitHub,
) -> Result<Vec<AuditRow>> {
    let now = Utc::now();
    let mut rows = Vec::new();
    for source in sources {
        let id = source["id"]
            .as_str()
            .ok_or_else(|| anyhow!("source without id"))?;
        if !only.is_empty() && !only.iter().any(|o| o == id) {
            continue;
        }
        let Some(primary_repo) = github_repo(&source["source"]) else {
            rows.push(AuditRow {
                id: id.to_string(),
                primary: None,
                alt: None,
                coverage: None,
                skipped: Some(format!(
                    "source type {}",
                    source["source"]["type"].as_str().unwrap_or("?")
                )),
                fork_suggestions: Vec::new(),
            });
            continue;
        };
        let primary = github.inspect(primary_repo, now).await;
        let alt = match (
            source["alt_source"].is_object(),
            github_repo(&source["alt_source"]),
        ) {
            (false, _) => None,
            (true, Some(repo)) => Some(github.inspect(repo, now).await),
            (true, None) => Some(skipped_alt()),
        };
        let mut fork_suggestions = Vec::new();
        if forks && matches!(primary.rating, "stale" | "dead") {
            let since = primary
                .age_days
                .map(|d| now - chrono::Duration::days(d))
                .unwrap_or(now - chrono::Duration::days(365));
            fork_suggestions = github.fork_suggestions(primary_repo, since).await;
        }
        rows.push(AuditRow {
            id: id.to_string(),
            coverage: Some(coverage(&primary, alt.as_ref())),
            primary: Some(primary),
            alt,
            skipped: None,
            fork_suggestions,
        });
    }
    Ok(rows)
}

fn cell(rating: Option<&Rating>) -> String {
    let Some(r) = rating else {
        return "-".into();
    };
    format!(
        "{}{}{}",
        r.rating,
        r.tag.as_ref().map(|t| format!(" {t}")).unwrap_or_default(),
        r.age_days.map(|d| format!(" ({d}d)")).unwrap_or_default()
    )
}

/// The worst rows first: dead, stale, aging, ok; a source with no healthy alternate ranks as dead.
pub fn sort_rows(rows: &mut [AuditRow]) {
    let worst = |row: &AuditRow| -> i32 {
        let rank = match row.primary.as_ref().map(|p| p.rating) {
            Some("dead") => 0,
            Some("stale") => 1,
            Some("aging") => 2,
            Some("ok") => 3,
            _ => 9,
        };
        let uncovered = row
            .coverage
            .is_some_and(|c| c.contains("NO") || c == "NONE healthy");
        if uncovered { 0 } else { rank }
    };
    rows.sort_by_key(worst);
}

/// One printable line per row (plus fork suggestions), and a closing summary line.
pub fn render(rows: &[AuditRow]) -> Vec<String> {
    let mut lines = Vec::new();
    for row in rows {
        if let Some(why) = &row.skipped {
            lines.push(format!("{:<24} skipped: {why}", row.id));
            continue;
        }
        lines.push(format!(
            "{:<24} {:<26} alt: {:<26} {}",
            row.id,
            cell(row.primary.as_ref()),
            cell(row.alt.as_ref()),
            row.coverage.unwrap_or("")
        ));
        for f in &row.fork_suggestions {
            lines.push(format!(
                "{:<26}suggestion: {} {} ({}, {} stars, {})",
                "", f.repo, f.tag, f.published, f.stars, f.license
            ));
        }
    }
    let mut counts = std::collections::BTreeMap::new();
    for r in rows.iter().filter_map(|r| r.primary.as_ref()) {
        *counts.entry(r.rating).or_insert(0usize) += 1;
    }
    let weak = rows
        .iter()
        .filter(|r| {
            r.coverage
                .is_some_and(|c| c.contains("NO") || c.starts_with("primary only"))
        })
        .count();
    lines.push(format!(
        "\nprimary ratings: {counts:?}; without a healthy alternate: {weak}"
    ));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-11-26T00:00:00Z")
            .unwrap()
            .with_timezone(&Utc)
    }
    fn released(days: i64) -> ReleaseFacts {
        ReleaseFacts {
            tag: "v1".into(),
            published_at: now() - chrono::Duration::days(days),
            prerelease: false,
        }
    }

    #[test]
    fn a_recent_release_is_ok_an_older_one_aging_and_a_year_old_one_stale() {
        let repo = RepoFacts::default();
        assert_eq!(classify(&repo, Some(&released(30)), now()).rating, "ok");
        assert_eq!(classify(&repo, Some(&released(200)), now()).rating, "aging");
        assert_eq!(classify(&repo, Some(&released(400)), now()).rating, "stale");
    }

    #[test]
    fn archived_blocked_missing_and_release_less_repositories_are_dead() {
        let archived = RepoFacts {
            archived: true,
            ..Default::default()
        };
        let blocked = RepoFacts {
            error: Some("HTTP 451".into()),
            ..Default::default()
        };
        assert_eq!(
            classify(&archived, Some(&released(1)), now()).rating,
            "dead"
        );
        assert_eq!(classify(&blocked, None, now()).rating, "dead");
        assert_eq!(classify(&RepoFacts::default(), None, now()).rating, "dead");
    }

    #[test]
    fn coverage_names_the_weak_spots() {
        let r = |rating| Rating {
            rating,
            reason: String::new(),
            age_days: None,
            tag: None,
        };
        let (ok, stale) = (r("ok"), r("stale"));
        assert_eq!(coverage(&ok, Some(&ok)), "primary+alternate");
        assert!(coverage(&ok, None).contains("NO alternate"));
        assert!(coverage(&ok, Some(&stale)).contains("alternate unhealthy"));
        assert!(coverage(&stale, Some(&ok)).contains("alternate only"));
        assert_eq!(coverage(&stale, Some(&stale)), "NONE healthy");
    }

    #[test]
    fn release_notes_mentioning_firmware_are_recognised() {
        assert!(mentions_firmware("Supports firmware 21.0.0"));
        assert!(mentions_firmware("tested on 22.1.0"));
        assert!(mentions_firmware("FW 19 ok"));
        assert!(!mentions_firmware("Fixed a crash in the 1.2.3 menu"));
    }

    #[test]
    fn worst_rows_sort_first_and_render_marks_missing_alternates() {
        let r = |rating| Rating {
            rating,
            reason: String::new(),
            age_days: Some(1),
            tag: Some("v".into()),
        };
        let row = |id: &str, p: Rating, alt: Option<Rating>| AuditRow {
            id: id.into(),
            coverage: Some(coverage(&p, alt.as_ref())),
            primary: Some(p),
            alt,
            skipped: None,
            fork_suggestions: Vec::new(),
        };
        let mut rows = vec![
            row("fine", r("ok"), Some(r("ok"))),
            row("lonely", r("ok"), None),
            row("old", r("stale"), Some(r("ok"))),
        ];
        sort_rows(&mut rows);
        assert_eq!(rows[0].id, "lonely");
        assert_eq!(rows[2].id, "fine");
        let text = render(&rows).join("\n");
        assert!(text.contains("primary only (NO alternate)"));
        assert!(text.contains("without a healthy alternate: 1"));
    }
}
