// ./src-tauri/src/core/downloader/mod.rs
//! Core downloading, github scraping, and local file stream extract mechanisms.
//! Operational Notes: Integrates GitHub API queries, HTML selectors fallback scraping, and Codeberg API clients.
pub mod models;
pub use models::*;

use anyhow::{Result, anyhow};
use chrono::{DateTime, Duration, Utc};
use futures_util::StreamExt;
use reqwest::Client;
use scraper::{Html, Selector};
use sha2::Digest;
use std::collections::HashMap;
use std::env;
use std::path::Path;
use tokio::fs as tfs;
use tokio::io::AsyncWriteExt;
use tracing::{info, warn};

use super::utils;
use super::utils::compare_versions;

pub struct Downloader {
    client: Client,
    _user_agent: String,
    retry_attempts: u32,
    backoff_factor_seconds: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct DownloaderOptions {
    pub timeout_seconds: u64,
    pub retry_attempts: u32,
    pub backoff_factor_seconds: f64,
}

impl Default for DownloaderOptions {
    fn default() -> Self {
        Self {
            timeout_seconds: 30,
            retry_attempts: 3,
            backoff_factor_seconds: 0.5,
        }
    }
}

/// The tag in a release page URL such as `https://github.com/o/r/releases/tag/v1.2%2B3?x=1`.
pub(crate) fn tag_from_release_url(url: &str) -> Option<String> {
    let rest = url.split_once("/releases/tag/")?.1;
    let raw = rest.split(['?', '#']).next()?.trim_end_matches('/');
    if raw.is_empty() {
        return None;
    }
    Some(
        urlencoding::decode(raw)
            .map(|d| d.into_owned())
            .unwrap_or_else(|_| raw.to_string()),
    )
}

impl Downloader {
    pub fn new(user_agent: Option<&str>) -> Result<Self> {
        Self::new_with_options(user_agent, DownloaderOptions::default())
    }

    pub fn from_network_config(
        user_agent: Option<&str>,
        network: &HashMap<String, serde_json::Value>,
    ) -> Result<Self> {
        let defaults = DownloaderOptions::default();
        let options = DownloaderOptions {
            timeout_seconds: network
                .get("timeout")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(defaults.timeout_seconds)
                .clamp(5, 600),
            retry_attempts: network
                .get("retries")
                .and_then(serde_json::Value::as_u64)
                .and_then(|value| u32::try_from(value).ok())
                .unwrap_or(defaults.retry_attempts)
                .clamp(1, 10),
            backoff_factor_seconds: network
                .get("backoff_factor")
                .and_then(serde_json::Value::as_f64)
                .filter(|value| value.is_finite() && *value >= 0.0)
                .unwrap_or(defaults.backoff_factor_seconds)
                .min(30.0),
        };
        Self::new_with_options(user_agent, options)
    }

    pub fn new_with_options(user_agent: Option<&str>, options: DownloaderOptions) -> Result<Self> {
        let ua = user_agent
            .unwrap_or("Switch-SD-Manager/7.0")
            .replace(['\r', '\n'], " ");
        let mut headers = reqwest::header::HeaderMap::new();

        if let Ok(token) = env::var("GITHUB_TOKEN")
            && let Ok(val) = reqwest::header::HeaderValue::from_str(&format!("Bearer {}", token))
        {
            headers.insert(reqwest::header::AUTHORIZATION, val);
        }

        let client = Client::builder()
            .user_agent(&ua)
            .default_headers(headers)
            .connect_timeout(std::time::Duration::from_secs(
                options.timeout_seconds.min(60),
            ))
            // A total timeout would also cut off the response body, so any download longer than
            // the limit (firmware is hundreds of MB) always failed. The read timeout instead
            // aborts when no data has arrived for that long.
            .read_timeout(std::time::Duration::from_secs(options.timeout_seconds))
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if is_allowed_network_url(attempt.url()) {
                    attempt.follow()
                } else {
                    attempt.stop()
                }
            }))
            .build()
            .map_err(|error| anyhow!("Unable to construct HTTP client: {error}"))?;

        Ok(Self {
            client,
            _user_agent: ua,
            retry_attempts: options.retry_attempts,
            backoff_factor_seconds: options.backoff_factor_seconds,
        })
    }

    async fn get_with_retry(&self, url: &str) -> Result<reqwest::Response> {
        // A GitHub token (GITHUB_TOKEN) is part of the main client's headers and must never reach another host: a host that is not GitHub's (the
        // catalogue, the public image host of the Game names list) gets a client that carries nothing but the user agent.
        let other_host = url::Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_lowercase))
            .is_none_or(|host| !is_github_host(&host));
        let anonymous = if other_host {
            Some(self.anonymous_client()?)
        } else {
            None
        };
        let client = anonymous.as_ref().unwrap_or(&self.client);
        let mut last_error = None;
        for attempt in 0..self.retry_attempts {
            match client.get(url).send().await {
                Ok(response)
                    if !response.status().is_server_error()
                        && response.status() != reqwest::StatusCode::TOO_MANY_REQUESTS =>
                {
                    return Ok(response);
                }
                Ok(response) => {
                    last_error = Some(anyhow!("HTTP status {}", response.status()));
                }
                Err(error) => {
                    last_error = Some(anyhow!("HTTP request failed: {error}"));
                }
            }
            if attempt + 1 < self.retry_attempts {
                let delay = self.backoff_factor_seconds * 2f64.powi(attempt as i32);
                tokio::time::sleep(std::time::Duration::from_secs_f64(delay)).await;
            }
        }
        Err(last_error.unwrap_or_else(|| anyhow!("HTTP request failed")))
    }

    pub async fn get_release_metadata(
        &self,
        repo: &str,
        alt_repo: Option<&str>,
        s_type: &str,
        alt_type: Option<&str>,
        prerelease: bool,
    ) -> Result<ReleaseMetadata> {
        // 1. Fetch Primary
        let primary = self.fetch_source(repo, s_type, prerelease).await.ok();

        // 2. Fetch Alt
        let alt = if let Some(a) = alt_repo {
            let a_type = alt_type.unwrap_or("github_release");
            self.fetch_source(a, a_type, prerelease).await.ok()
        } else {
            None
        };

        // 3. Selection Logic (date-aware fallback with numeric version ordering)
        match (primary, alt) {
            (Some(p), Some(a)) => Ok(self.compare_metadata(p, a)),
            (Some(p), None) => Ok(p),
            (None, Some(a)) => {
                info!("   [INFO] Primary source failed. Switched to Alt.");
                Ok(a)
            }
            (None, None) => Err(anyhow!(
                "Both primary and alt metadata fetch failed for {}",
                repo
            )),
        }
    }

    pub async fn fetch_source(
        &self,
        repo: &str,
        s_type: &str,
        prerelease: bool,
    ) -> Result<ReleaseMetadata> {
        validate_repo(repo)?;
        let fetched = match s_type {
            "github_release" => match self.fetch_api(repo, prerelease).await {
                Ok(meta) => Ok(meta),
                Err(e) => {
                    warn!(
                        "   [API] GitHub Failed for {}: {}. Switching to Scraper...",
                        repo, e
                    );
                    self.scrape_github(repo, prerelease).await
                }
            },
            "codeberg_release" => self.fetch_codeberg_api(repo, prerelease).await,
            _ => Err(anyhow!("Unsupported source type: {}", s_type)),
        };
        fetched.map(|mut meta| {
            meta.repo = Some(repo.to_string());
            meta
        })
    }

    fn compare_metadata(&self, primary: ReleaseMetadata, alt: ReleaseMetadata) -> ReleaseMetadata {
        let p_date = primary.published_at.unwrap_or(DateTime::<Utc>::MIN_UTC);
        let a_date = alt.published_at.unwrap_or(DateTime::<Utc>::MIN_UTC);

        if compare_versions(&alt.tag_name, &primary.tag_name) == std::cmp::Ordering::Greater {
            info!(
                "   [ALT] Selected Alt Source: Fork Upgrade ({} > {})",
                alt.tag_name, primary.tag_name
            );
            alt
        } else if compare_versions(&primary.tag_name, &alt.tag_name) == std::cmp::Ordering::Greater
        {
            // Case D: Regression Fix Check
            // "alt_source.date > (source.date + 7 days)"
            if a_date > (p_date + Duration::days(7)) {
                info!("   [ALT] Selected Alt Source: Regression Fix (Alt is newer date)");
                return alt;
            }
            primary
        } else {
            // Case C: Hotfix Check (Versions match)
            // "Is alt_source.date > source.date by more than 24 hours?"
            if a_date > (p_date + Duration::hours(24)) {
                info!("   [ALT] Selected Alt Source: Hotfix (Versions match, Alt is newer > 24h)");
                return alt;
            }
            primary
        }
    }

    /// Stable (non-draft, non-prerelease) releases of a GitHub repository, newest first as
    /// GitHub returns them. Used for catalogs such as firmware packages.
    pub async fn list_releases(&self, repo: &str, per_page: u8) -> Result<Vec<ReleaseMetadata>> {
        let valid_repo = repo.split_once('/').is_some_and(|(owner, name)| {
            !owner.is_empty()
                && !name.is_empty()
                && !name.contains('/')
                && repo
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.'))
        });
        if !valid_repo {
            return Err(anyhow!("Invalid repository {repo:?}"));
        }
        let url = format!(
            "https://api.github.com/repos/{repo}/releases?per_page={}",
            per_page.clamp(1, 100)
        );
        let res = self.get_with_retry(&url).await?;
        if !res.status().is_success() {
            return Err(anyhow!("API Status: {}", res.status()));
        }
        let releases: Vec<serde_json::Value> = res.json().await?;
        releases
            .iter()
            .filter(|release| {
                !release["draft"].as_bool().unwrap_or(false)
                    && !release["prerelease"].as_bool().unwrap_or(false)
            })
            .map(Self::parse_api_json)
            .collect()
    }

    /// Tag and body text of the newest stable releases, for quoting release notes.
    pub async fn recent_release_notes(
        &self,
        repo: &str,
        count: u8,
    ) -> Result<Vec<(String, String, Option<String>)>> {
        if repo.split('/').count() != 2
            || !repo
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.'))
        {
            return Err(anyhow!("Invalid repository {repo:?}"));
        }
        let url = format!(
            "https://api.github.com/repos/{repo}/releases?per_page={}",
            count.clamp(1, 20)
        );
        let res = self.get_with_retry(&url).await?;
        if !res.status().is_success() {
            return Err(anyhow!("API Status: {}", res.status()));
        }
        let releases: Vec<serde_json::Value> = res.json().await?;
        Ok(releases
            .iter()
            .filter(|release| !release["draft"].as_bool().unwrap_or(false))
            .map(|release| {
                (
                    release["tag_name"].as_str().unwrap_or("").to_string(),
                    release["body"].as_str().unwrap_or("").to_string(),
                    release["published_at"]
                        .as_str()
                        .map(|date| date.chars().take(10).collect()),
                )
            })
            .collect())
    }

    async fn fetch_api(&self, repo: &str, prerelease: bool) -> Result<ReleaseMetadata> {
        let url = if prerelease {
            format!(
                "https://api.github.com/repos/{}/releases?per_page=100",
                repo
            )
        } else {
            format!("https://api.github.com/repos/{}/releases/latest", repo)
        };

        let res = self.get_with_retry(&url).await?;
        if !res.status().is_success() {
            return Err(anyhow!("API Status: {}", res.status()));
        }

        if prerelease {
            let releases: Vec<serde_json::Value> = res.json().await?;
            let latest = releases
                .iter()
                .filter(|release| !release["draft"].as_bool().unwrap_or(false))
                .max_by(|left, right| {
                    let left_tag = left["tag_name"].as_str().unwrap_or_default();
                    let right_tag = right["tag_name"].as_str().unwrap_or_default();
                    compare_versions(left_tag, right_tag).then_with(|| {
                        left["published_at"]
                            .as_str()
                            .cmp(&right["published_at"].as_str())
                    })
                })
                .ok_or(anyhow!("No releases found"))?;
            Self::parse_api_json(latest)
        } else {
            let release: serde_json::Value = res.json().await?;
            Self::parse_api_json(&release)
        }
    }

    /// The stable (non-draft, non-prerelease) releases of a GitHub release list given as JSON text, in the order
    /// the list has them. A text that is not a release list is an error.
    pub fn parse_release_list(text: &str) -> Result<Vec<ReleaseMetadata>> {
        let releases: Vec<serde_json::Value> = serde_json::from_str(text)
            .map_err(|error| anyhow!("The release list is not readable: {error}"))?;
        releases
            .iter()
            .filter(|release| {
                !release["draft"].as_bool().unwrap_or(false)
                    && !release["prerelease"].as_bool().unwrap_or(false)
            })
            .map(Self::parse_api_json)
            .collect()
    }

    fn parse_api_json(val: &serde_json::Value) -> Result<ReleaseMetadata> {
        let raw_tag = val["tag_name"]
            .as_str()
            .ok_or(anyhow!("Missing tag_name"))?;
        let tag_name = raw_tag
            .trim_matches('"')
            .strip_prefix('v')
            .unwrap_or(raw_tag)
            .to_string();
        let pub_at = val["published_at"]
            .as_str()
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|d| d.with_timezone(&Utc));

        let mut assets = Vec::new();
        let mut seen_names = std::collections::HashSet::new();

        if let Some(arr) = val["assets"].as_array() {
            for a in arr {
                let name = a["name"].as_str().unwrap_or("unknown").to_string();
                let lower_name = name.to_lowercase();
                if seen_names.insert(lower_name) {
                    assets.push(Asset {
                        name,
                        browser_download_url: a["browser_download_url"]
                            .as_str()
                            .unwrap_or("")
                            .to_string(),
                        sha256: a["digest"]
                            .as_str()
                            .and_then(|digest| digest.strip_prefix("sha256:"))
                            .map(str::to_owned),
                        size: a["size"].as_u64(),
                    });
                }
            }
        }

        Ok(ReleaseMetadata {
            repo: None,
            tag_name,
            assets,
            published_at: pub_at,
        })
    }

    pub async fn scrape_github(&self, repo: &str, prerelease: bool) -> Result<ReleaseMetadata> {
        let base_url = format!("https://github.com/{}", repo);
        let target_url = if prerelease {
            format!("{}/releases", base_url)
        } else {
            format!("{}/releases/latest", base_url)
        };

        let res = self.get_with_retry(&target_url).await?;
        if !res.status().is_success() {
            return Err(anyhow!(
                "GitHub scrape failed with status: {} for {}",
                res.status(),
                repo
            ));
        }

        let final_url = res.url().to_string();
        if !prerelease && final_url.ends_with("/releases") {
            return Err(anyhow!(
                "No releases found for {} (redirected to /releases)",
                repo
            ));
        }

        let res_text = res.text().await?;

        let (page_title, published_at, mut assets, mut seen_urls, fragments, pinned_tag) = {
            let document = Html::parse_document(&res_text);

            let tag_selector = Selector::parse("h1.d-inline").unwrap();
            let date_selector = Selector::parse("relative-time").unwrap();
            let link_selector = Selector::parse("a[href*='/releases/download/']").unwrap();
            let fragment_selector = Selector::parse("include-fragment").unwrap();

            // The heading shows the release TITLE, which is free text (for example "Add Support to
            // Firmware 23.0.0"); it is only a last resort for the tag.
            let mut tag_name = String::from("unknown");
            if let Some(el) = document.select(&tag_selector).next() {
                tag_name = el.text().collect::<String>().trim().to_string();
            }

            let published_at = document
                .select(&date_selector)
                .next()
                .and_then(|el| el.value().attr("datetime"))
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|d| d.with_timezone(&Utc));

            let mut assets = Vec::new();
            let mut seen_urls = std::collections::HashSet::new();
            let mut pinned_tag: Option<String> = None;

            for el in document.select(&link_selector) {
                if let Some(href) = el.value().attr("href") {
                    // Extract Tag from /user/repo/releases/download/TAG/file
                    let parts: Vec<&str> = href.split('/').collect();
                    let current_tag = if let Some(idx) = parts.iter().position(|&p| p == "download")
                    {
                        parts.get(idx + 1).map(|&t| t.to_string())
                    } else {
                        None
                    };

                    // Deep Parity: Version Pinning
                    if pinned_tag.is_none() {
                        pinned_tag = current_tag.clone();
                    } else if current_tag != pinned_tag {
                        continue; // Skip assets from other releases on same page
                    }

                    let full_url = if href.starts_with("http://") || href.starts_with("https://") {
                        href.to_string()
                    } else {
                        format!("https://github.com{}", href)
                    };
                    let name = href.split('/').next_back().unwrap_or("unknown").to_string();
                    if seen_urls.insert(full_url.clone()) {
                        assets.push(Asset {
                            name,
                            browser_download_url: full_url,
                            sha256: None,
                            size: None,
                        });
                    }
                }
            }

            let fragments: Vec<String> = document
                .select(&fragment_selector)
                .filter_map(|frag| frag.value().attr("src"))
                .filter(|src| src.contains("/releases/expanded_assets/"))
                .map(|src| {
                    if src.starts_with("http://") || src.starts_with("https://") {
                        src.to_string()
                    } else {
                        format!("https://github.com{}", src)
                    }
                })
                .collect();

            (
                tag_name,
                published_at,
                assets,
                seen_urls,
                fragments,
                pinned_tag,
            )
        };

        // The tag is in the URL GitHub redirected to, or in the asset download links; the page
        // heading is the release title and can be arbitrary text that compares as a wrong version.
        let tag_name = tag_from_release_url(&final_url)
            .or(pinned_tag.map(|t| urlencoding::decode(&t).map(|d| d.into_owned()).unwrap_or(t)))
            .unwrap_or(page_title);

        // 2. Fragment Logic (Expanded Assets)
        if assets.is_empty() {
            for frag_url in fragments {
                // Deep Parity: Retry Logic for Fragments
                let mut success = false;
                for attempt in 0..3 {
                    if let Ok(fr_res) = self.get_with_retry(&frag_url).await {
                        if !fr_res.status().is_success() {
                            warn!(
                                "   [Scrape] Fragment attempt {} failed: {}",
                                attempt + 1,
                                fr_res.status()
                            );
                            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                            continue;
                        }

                        if let Ok(fr_text) = fr_res.text().await {
                            let frag_assets = {
                                let fdoc = Html::parse_document(&fr_text);
                                let link_selector =
                                    Selector::parse("a[href*='/releases/download/']").unwrap();
                                let mut extracted = Vec::new();
                                let mut first_frag_tag = None;

                                for el in fdoc.select(&link_selector) {
                                    if let Some(href) = el.value().attr("href") {
                                        let parts: Vec<&str> = href.split('/').collect();
                                        let current_tag = if let Some(idx) =
                                            parts.iter().position(|&p| p == "download")
                                        {
                                            parts.get(idx + 1).map(|&t| t.to_string())
                                        } else {
                                            None
                                        };

                                        if first_frag_tag.is_none() {
                                            first_frag_tag = current_tag.clone();
                                        } else if current_tag != first_frag_tag {
                                            continue;
                                        }

                                        let full_url = if href.starts_with("http://")
                                            || href.starts_with("https://")
                                        {
                                            href.to_string()
                                        } else {
                                            format!("https://github.com{}", href)
                                        };
                                        let name = href
                                            .split('/')
                                            .next_back()
                                            .unwrap_or("unknown")
                                            .to_string();
                                        extracted.push((full_url, name));
                                    }
                                }
                                extracted
                            };

                            for (full_url, name) in frag_assets {
                                if seen_urls.insert(full_url.clone()) {
                                    assets.push(Asset {
                                        name,
                                        browser_download_url: full_url,
                                        sha256: None,
                                        size: None,
                                    });
                                }
                            }
                            success = true;
                            break;
                        }
                    }
                }
                if success {
                    break;
                } // Parity: Stop after first successful fragment
            }
        }

        if assets.is_empty() {
            warn!(
                "   [Scrape] No assets found for {}. Root fragment might be needed.",
                repo
            );
        }

        let final_tag = if tag_name != "unknown" {
            tag_name
                .trim_matches('"')
                .strip_prefix('v')
                .unwrap_or(&tag_name)
                .to_string()
        } else {
            return Err(anyhow!(
                "Could not parse tag name from GitHub releases page for {}",
                repo
            ));
        };

        Ok(ReleaseMetadata {
            repo: None,
            tag_name: final_tag,
            assets,
            published_at,
        })
    }

    async fn fetch_codeberg_api(&self, repo: &str, prerelease: bool) -> Result<ReleaseMetadata> {
        let url = format!("https://codeberg.org/api/v1/repos/{}/releases", repo);
        let res = self.get_with_retry(&url).await?;
        if !res.status().is_success() {
            return Err(anyhow!("Codeberg API Status: {}", res.status()));
        }

        let releases: Vec<serde_json::Value> = res.json().await?;
        let latest = releases
            .iter()
            .filter(|release| !release["draft"].as_bool().unwrap_or(false))
            .filter(|release| prerelease || !release["prerelease"].as_bool().unwrap_or(false))
            .max_by(|left, right| {
                let left_tag = left["tag_name"].as_str().unwrap_or_default();
                let right_tag = right["tag_name"].as_str().unwrap_or_default();
                compare_versions(left_tag, right_tag).then_with(|| {
                    left["published_at"]
                        .as_str()
                        .cmp(&right["published_at"].as_str())
                })
            })
            .ok_or(anyhow!("No releases found on Codeberg"))?;

        let raw_tag = latest["tag_name"]
            .as_str()
            .ok_or(anyhow!("Missing tag_name"))?;
        let tag_name = raw_tag
            .trim_matches('"')
            .strip_prefix('v')
            .unwrap_or(raw_tag)
            .to_string();
        let pub_at = latest["published_at"]
            .as_str()
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|d| d.with_timezone(&Utc));

        let mut assets = Vec::new();
        let mut seen_names = std::collections::HashSet::new();

        if let Some(arr) = latest["assets"].as_array() {
            for a in arr {
                let name = a["name"].as_str().unwrap_or("unknown").to_string();
                let lower_name = name.to_lowercase();
                if seen_names.insert(lower_name) {
                    assets.push(Asset {
                        name,
                        browser_download_url: a["browser_download_url"]
                            .as_str()
                            .unwrap_or("")
                            .to_string(),
                        sha256: a["digest"]
                            .as_str()
                            .and_then(|digest| digest.strip_prefix("sha256:"))
                            .map(str::to_owned),
                        size: a["size"].as_u64(),
                    });
                }
            }
        }

        Ok(ReleaseMetadata {
            repo: None,
            tag_name,
            assets,
            published_at: pub_at,
        })
    }

    /// Fetches a small text answer (a feed, a release list, one source file) from an approved host, asking the
    /// server whether it changed since `etag` / `last_modified` (a 304 answer is `TextFetch::NotModified`). At most
    /// `max_bytes` are read; a larger answer is an error. Nothing is written to disk.
    pub async fn get_text_conditional(
        &self,
        url: &str,
        etag: Option<&str>,
        last_modified: Option<&str>,
        max_bytes: u64,
    ) -> Result<TextFetch> {
        self.get_text_conditional_with(url, etag, last_modified, max_bytes, false)
            .await
    }

    /// Like [`Self::get_text_conditional`], and with `gzip` the server is asked to compress the answer (a public
    /// list of tens of megabytes is a fraction of that on the wire). The compressed answer is decompressed here and
    /// `max_bytes` limits the decompressed text, so a compressed answer cannot be used to fill the memory.
    pub async fn get_text_conditional_with(
        &self,
        url: &str,
        etag: Option<&str>,
        last_modified: Option<&str>,
        max_bytes: u64,
        gzip: bool,
    ) -> Result<TextFetch> {
        validate_download_url(url)?;
        // A GitHub token (GITHUB_TOKEN) is part of the main client's headers; it must never reach another host, so a
        // host that is not GitHub's gets a client of its own that carries nothing but the user agent.
        let other_host = url::Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_lowercase))
            .is_none_or(|host| !is_github_host(&host));
        let anonymous = if other_host {
            Some(self.anonymous_client()?)
        } else {
            None
        };
        let client = anonymous.as_ref().unwrap_or(&self.client);
        let mut last_error = None;
        for attempt in 0..self.retry_attempts {
            let mut request = client.get(url);
            if let Some(etag) = etag {
                request = request.header(reqwest::header::IF_NONE_MATCH, etag);
            }
            if let Some(last_modified) = last_modified {
                request = request.header(reqwest::header::IF_MODIFIED_SINCE, last_modified);
            }
            if gzip {
                request = request.header(reqwest::header::ACCEPT_ENCODING, "gzip");
            }
            match request.send().await {
                // A host that says "slow down" is never asked again in this call: the caller remembers when to come back.
                Ok(response) if limit_of(&response).is_some() => {
                    return Ok(limit_of(&response).expect("checked above"));
                }
                Ok(response)
                    if !response.status().is_server_error()
                        && response.status() != reqwest::StatusCode::TOO_MANY_REQUESTS =>
                {
                    return read_text_response(response, max_bytes).await;
                }
                Ok(response) => last_error = Some(anyhow!("HTTP status {}", response.status())),
                Err(error) => last_error = Some(anyhow!("HTTP request failed: {error}")),
            }
            if attempt + 1 < self.retry_attempts {
                let delay = self.backoff_factor_seconds * 2f64.powi(attempt as i32);
                tokio::time::sleep(std::time::Duration::from_secs_f64(delay)).await;
            }
        }
        Err(last_error.unwrap_or_else(|| anyhow!("HTTP request failed")))
    }

    /// A client with no default headers (no token) that follows redirects only to approved hosts.
    fn anonymous_client(&self) -> Result<Client> {
        Client::builder()
            .user_agent(&self._user_agent)
            .connect_timeout(std::time::Duration::from_secs(30))
            .read_timeout(std::time::Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::custom(|attempt| {
                if is_allowed_network_url(attempt.url()) {
                    attempt.follow()
                } else {
                    attempt.stop()
                }
            }))
            .build()
            .map_err(|error| anyhow!("Unable to construct HTTP client: {error}"))
    }

    pub async fn download_file(&self, url: &str, dest: &Path) -> Result<String> {
        validate_download_url(url)?;
        let res = self.get_with_retry(url).await?;
        if !res.status().is_success() {
            return Err(anyhow!("Download failed: {}", res.status()));
        }

        // Parity: Reject HTML content if expecting a binary/zip
        let content_type = res
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");

        if content_type.contains("text/html") {
            let ext = dest.extension().and_then(|e| e.to_str()).unwrap_or("");
            if matches!(ext, "zip" | "nro" | "bin" | "ovl") {
                return Err(anyhow!(
                    "Rejected HTML content for binary download: {}",
                    url
                ));
            }
        }

        const MAX_DOWNLOAD_BYTES: u64 = 2 * 1024 * 1024 * 1024;
        if let Some(length) = res.content_length()
            && length > MAX_DOWNLOAD_BYTES
        {
            return Err(anyhow!(
                "Download exceeds the 2 GiB safety limit: {} bytes",
                length
            ));
        }

        if let Some(parent) = dest.parent() {
            tfs::create_dir_all(parent).await?;
        }

        let file_name = dest
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| anyhow!("Download destination has no valid filename"))?;
        utils::safe_file_name(file_name)?;
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|error| anyhow!("Unable to create download transaction ID: {error}"))?
            .as_nanos();
        let partial = dest.with_file_name(format!(".{file_name}.part-{nonce}"));
        let _ = tfs::remove_file(&partial).await;
        let result = async {
            let mut file = tfs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&partial)
                .await?;
            let mut hasher = sha2::Sha256::new();
            let mut stream = res.bytes_stream();
            let mut downloaded = 0u64;

            while let Some(chunk) = stream.next().await {
                let chunk = chunk.map_err(|e| anyhow!("Stream error: {}", e))?;
                downloaded = downloaded
                    .checked_add(chunk.len() as u64)
                    .ok_or_else(|| anyhow!("Download size overflow"))?;
                if downloaded > MAX_DOWNLOAD_BYTES {
                    return Err(anyhow!("Download exceeds the 2 GiB safety limit"));
                }
                file.write_all(&chunk)
                    .await
                    .map_err(|e| anyhow!("File write error: {}", e))?;
                sha2::Digest::update(&mut hasher, &chunk);
            }

            file.flush().await?;
            file.sync_all().await?;
            drop(file);
            replace_download_file(&partial, dest, nonce).await?;
            Ok(hex::encode(sha2::Digest::finalize(hasher)))
        }
        .await;

        if result.is_err()
            && let Err(cleanup_error) = tfs::remove_file(&partial).await
            && cleanup_error.kind() != std::io::ErrorKind::NotFound
        {
            warn!(path = %partial.display(), error = %cleanup_error, "Failed to clean up partial download");
        }
        result
    }
}

/// The answer of [`Downloader::get_text_conditional`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextFetch {
    /// The server says the copy the caller has is still current.
    NotModified,
    Body {
        text: String,
        etag: Option<String>,
        last_modified: Option<String>,
    },
    /// The host is limiting requests (HTTP 429, or 403 with an exhausted allowance). Nothing was retried: the caller
    /// remembers when to ask again. `retry_after_secs` is the server's `Retry-After`, `reset_epoch` its
    /// `X-RateLimit-Reset` (seconds since 1970).
    Limited {
        retry_after_secs: Option<u64>,
        reset_epoch: Option<i64>,
    },
}

/// Reads the rate-limit headers of a refused answer. `Some` when the answer means "slow down": 429, or 403 that says the
/// allowance is used up (`X-RateLimit-Remaining: 0`) or carries a `Retry-After`.
fn limit_of(response: &reqwest::Response) -> Option<TextFetch> {
    limit_from(response.status(), response.headers())
}

fn limit_from(
    status: reqwest::StatusCode,
    headers: &reqwest::header::HeaderMap,
) -> Option<TextFetch> {
    let number = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<i64>().ok())
    };
    let retry_after = headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            let v = v.trim();
            v.parse::<u64>().ok().or_else(|| {
                chrono::DateTime::parse_from_rfc2822(v)
                    .ok()
                    .map(|date| (date.timestamp() - chrono::Utc::now().timestamp()).max(0) as u64)
            })
        });
    let remaining = number("x-ratelimit-remaining");
    let reset = number("x-ratelimit-reset");
    let limited = status == reqwest::StatusCode::TOO_MANY_REQUESTS
        || (status == reqwest::StatusCode::FORBIDDEN
            && (remaining == Some(0) || retry_after.is_some()));
    limited.then_some(TextFetch::Limited {
        retry_after_secs: retry_after,
        reset_epoch: reset,
    })
}

async fn read_text_response(response: reqwest::Response, max_bytes: u64) -> Result<TextFetch> {
    let status = response.status();
    if status == reqwest::StatusCode::NOT_MODIFIED {
        return Ok(TextFetch::NotModified);
    }
    if !status.is_success() {
        return Err(anyhow!("HTTP status {status}"));
    }
    if response
        .content_length()
        .is_some_and(|length| length > max_bytes)
    {
        return Err(anyhow!(
            "The answer is larger than the {max_bytes} byte limit"
        ));
    }
    let header = |name: reqwest::header::HeaderName| {
        response
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string)
    };
    let etag = header(reqwest::header::ETAG);
    let last_modified = header(reqwest::header::LAST_MODIFIED);
    // Only an answer that says it is gzip is decompressed (this client does not decode on its own), and only
    // when it was asked for: the cost of a wrong guess is a plain "not text" error, never a crash.
    let gzipped = header(reqwest::header::CONTENT_ENCODING)
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("gzip"));
    let mut body: Vec<u8> = Vec::new();
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|error| anyhow!("Stream error: {error}"))?;
        if body.len() as u64 + chunk.len() as u64 > max_bytes {
            return Err(anyhow!(
                "The answer is larger than the {max_bytes} byte limit"
            ));
        }
        body.extend_from_slice(&chunk);
    }
    if gzipped {
        body = gunzip_limited(&body, max_bytes)?;
    }
    let text = String::from_utf8(body).map_err(|_| anyhow!("The answer is not text"))?;
    Ok(TextFetch::Body {
        text,
        etag,
        last_modified,
    })
}

/// Decompresses a gzip answer, refusing to produce more than `max_bytes`.
pub(crate) fn gunzip_limited(compressed: &[u8], max_bytes: u64) -> Result<Vec<u8>> {
    use std::io::Read;
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(compressed)
        .take(max_bytes + 1)
        .read_to_end(&mut out)
        .map_err(|error| anyhow!("The answer could not be decompressed: {error}"))?;
    if out.len() as u64 > max_bytes {
        return Err(anyhow!(
            "The answer is larger than the {max_bytes} byte limit"
        ));
    }
    Ok(out)
}

async fn replace_download_file(partial: &Path, destination: &Path, nonce: u128) -> Result<()> {
    let file_name = destination
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| anyhow!("Download destination has no valid filename"))?;
    let previous = destination.with_file_name(format!(".{file_name}.previous-{nonce}"));
    let had_previous = tfs::try_exists(destination).await?;

    if had_previous {
        tfs::rename(destination, &previous)
            .await
            .map_err(|error| anyhow!("Unable to stage the previous download: {error}"))?;
    }

    if let Err(error) = tfs::rename(partial, destination).await {
        let restore = if had_previous {
            tfs::rename(&previous, destination).await.err()
        } else {
            None
        };
        return Err(match restore {
            Some(restore_error) => anyhow!(
                "Unable to finalize download: {error}; restoring the previous file also failed: {restore_error}"
            ),
            None => anyhow!("Unable to finalize download: {error}"),
        });
    }

    if had_previous {
        tfs::remove_file(&previous).await.map_err(|error| {
            anyhow!("Download completed, but the previous file could not be removed: {error}")
        })?;
    }
    Ok(())
}

fn validate_download_url(raw: &str) -> Result<()> {
    let url = url::Url::parse(raw).map_err(|e| anyhow!("Invalid download URL: {e}"))?;
    if url.scheme() != "https" {
        return Err(anyhow!("Only HTTPS download URLs are allowed"));
    }
    let host = url
        .host_str()
        .ok_or_else(|| anyhow!("Download URL has no hostname"))?;
    if !is_allowed_network_host(host) {
        return Err(anyhow!("Download host is not approved: {host}"));
    }
    if url.username() != "" || url.password().is_some() {
        return Err(anyhow!("Download URLs may not contain credentials"));
    }
    Ok(())
}

/// Hosts that may receive a GitHub token: GitHub's own.
fn is_github_host(host: &str) -> bool {
    ["github.com", "githubusercontent.com"]
        .iter()
        .any(|allowed| host == *allowed || host.ends_with(&format!(".{allowed}")))
}

fn is_allowed_network_url(url: &url::Url) -> bool {
    url.scheme() == "https"
        && url.host_str().is_some_and(is_allowed_network_host)
        && url.username().is_empty()
        && url.password().is_none()
}

fn is_allowed_network_host(host: &str) -> bool {
    let host = host.to_lowercase();
    let approved = [
        "api.github.com",
        "github.com",
        "www.github.com",
        "objects.githubusercontent.com",
        "githubusercontent.com",
        "raw.githubusercontent.com",
        "codeberg.org",
        "www.codeberg.org",
        "archive.org",
        "www.archive.org",
        // NinUpdates: the public report of Nintendo's system updates (its feed names the newest version).
        "yls8.mtheall.com",
        // The Homebrew App Store's public package list and its mirror (read-only catalogue, docs/DESIGN_SD_CARE.md 9.1).
        "switch.cdn.fortheusers.org",
        "switchbru.com",
        // The picture host of the Game names list (the eShop's public image host): only used when the person turned on "Also fetch pictures".
        "img-eshop.cdn.nintendo.net",
    ];
    approved
        .iter()
        .any(|allowed| host == *allowed || host.ends_with(&format!(".{allowed}")))
}

fn validate_repo(repo: &str) -> Result<()> {
    let parts: Vec<&str> = repo.trim_matches('/').split('/').collect();
    if parts.len() != 2
        || parts.iter().any(|part| {
            part.is_empty()
                || part.chars().any(|character| {
                    !(character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.'))
                })
        })
    {
        return Err(anyhow!(
            "Repository must use a safe owner/name format: {repo}"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        Downloader, TextFetch, is_github_host, limit_from, tag_from_release_url,
        validate_download_url,
    };
    use crate::core::utils::compare_versions;

    #[test]
    fn download_urls_require_https_and_a_host() {
        assert!(
            validate_download_url(
                "https://github.com/example/repo/releases/download/v1/package.zip"
            )
            .is_ok()
        );
        assert!(validate_download_url("https://example.com/package.zip").is_err());
        assert!(validate_download_url("http://github.com/example/repo/package.zip").is_err());
        assert!(validate_download_url("file:///C:/package.zip").is_err());
    }

    #[test]
    fn a_github_token_is_only_ever_sent_to_github_hosts() {
        for host in [
            "api.github.com",
            "github.com",
            "raw.githubusercontent.com",
            "objects.githubusercontent.com",
        ] {
            assert!(super::is_github_host(host), "{host}");
        }
        for host in [
            "yls8.mtheall.com",
            "archive.org",
            "codeberg.org",
            "evilgithub.com",
            "github.com.evil.test",
        ] {
            assert!(!super::is_github_host(host), "{host}");
        }
    }

    #[test]
    fn a_compressed_answer_is_decompressed_and_cannot_exceed_the_limit() {
        use flate2::{Compression, write::GzEncoder};
        use std::io::Write;
        let text = "{\"name\": \"Expansion Pass\"}".repeat(100);
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(text.as_bytes()).unwrap();
        let packed = encoder.finish().unwrap();
        assert!(
            packed.len() < text.len() / 4,
            "the sample really compresses"
        );
        let plain = super::gunzip_limited(&packed, text.len() as u64).unwrap();
        assert_eq!(plain, text.as_bytes());
        // One byte over the limit is refused, and so is text that is not gzip at all.
        assert!(super::gunzip_limited(&packed, text.len() as u64 - 1).is_err());
        assert!(super::gunzip_limited(b"not gzip", 1024).is_err());
    }

    #[test]
    fn the_online_title_list_host_is_approved_and_only_over_https() {
        assert!(
            validate_download_url(
                "https://raw.githubusercontent.com/blawar/titledb/master/US.en.json"
            )
            .is_ok()
        );
        assert!(
            validate_download_url(
                "http://raw.githubusercontent.com/blawar/titledb/master/US.en.json"
            )
            .is_err()
        );
    }

    #[test]
    fn the_picture_host_of_the_game_names_list_is_approved_only_over_https_and_never_gets_a_github_token()
     {
        let hash = "572379cee509d9dcd8ca11f8d41217d34889ea83c44aa320e22b7dd87093cedc";
        assert!(
            validate_download_url(&format!("https://img-eshop.cdn.nintendo.net/i/{hash}.jpg"))
                .is_ok()
        );
        assert!(
            validate_download_url(&format!("http://img-eshop.cdn.nintendo.net/i/{hash}.jpg"))
                .is_err()
        );
        assert!(
            validate_download_url(&format!(
                "https://evil-img-eshop.cdn.nintendo.net.example/i/{hash}.jpg"
            ))
            .is_err()
        );
        assert!(validate_download_url(&format!("https://cdn.nintendo.net/i/{hash}.jpg")).is_err());
        assert!(!super::is_github_host("img-eshop.cdn.nintendo.net"));
    }

    #[test]
    fn the_ninupdates_feed_host_is_approved_and_only_over_https() {
        assert!(validate_download_url("https://yls8.mtheall.com/ninupdates/feed.php").is_ok());
        assert!(validate_download_url("http://yls8.mtheall.com/ninupdates/feed.php").is_err());
        assert!(validate_download_url("https://mtheall.com/ninupdates/feed.php").is_err());
    }

    #[test]
    fn the_catalogue_hosts_are_approved_and_never_get_a_github_token() {
        for url in [
            "https://switch.cdn.fortheusers.org/repo.json",
            "https://switch.cdn.fortheusers.org/packages/Checkpoint/icon.png",
            "https://switchbru.com/appstore/repo.json",
        ] {
            assert!(validate_download_url(url).is_ok(), "{url}");
        }
        assert!(validate_download_url("http://switch.cdn.fortheusers.org/repo.json").is_err());
        assert!(!is_github_host("switch.cdn.fortheusers.org"));
        assert!(!is_github_host("switchbru.com"));
        assert!(is_github_host("github.com"));
    }

    fn limit_from_pair(
        pair: &(reqwest::StatusCode, reqwest::header::HeaderMap),
    ) -> Option<TextFetch> {
        limit_from(pair.0, &pair.1)
    }

    #[test]
    fn a_rate_limited_answer_is_recognised_from_its_headers() {
        let make = |status: u16, headers: &[(&str, &str)]| {
            let mut map = reqwest::header::HeaderMap::new();
            for (name, value) in headers {
                map.insert(
                    reqwest::header::HeaderName::from_bytes(name.as_bytes()).unwrap(),
                    reqwest::header::HeaderValue::from_str(value).unwrap(),
                );
            }
            (reqwest::StatusCode::from_u16(status).unwrap(), map)
        };
        // 429 is always "slow down"; the server's own words say when.
        assert_eq!(
            limit_from_pair(&make(429, &[("retry-after", "90")])),
            Some(TextFetch::Limited {
                retry_after_secs: Some(90),
                reset_epoch: None
            })
        );
        // GitHub: 403 with an exhausted allowance and a reset time.
        assert_eq!(
            limit_from_pair(&make(
                403,
                &[
                    ("x-ratelimit-remaining", "0"),
                    ("x-ratelimit-reset", "1790000000")
                ]
            )),
            Some(TextFetch::Limited {
                retry_after_secs: None,
                reset_epoch: Some(1_790_000_000)
            })
        );
        // A plain 403 (forbidden for another reason), a 404 and a 200 are not rate limits.
        assert_eq!(
            limit_from_pair(&make(403, &[("x-ratelimit-remaining", "12")])),
            None
        );
        assert_eq!(limit_from_pair(&make(404, &[])), None);
        assert_eq!(limit_from_pair(&make(200, &[])), None);
    }

    #[test]
    fn a_release_list_keeps_stable_releases_in_order_and_refuses_other_text() {
        let list = r#"[
          {"tag_name":"v6.5.5","published_at":"2026-11-11T17:43:29Z","draft":false,"prerelease":false,"assets":[{"name":"a.zip","browser_download_url":"https://github.com/x/y/a.zip","digest":"sha256:ab"}]},
          {"tag_name":"v7.0.0-rc1","draft":false,"prerelease":true,"assets":[]},
          {"tag_name":"6.5.4","draft":true,"prerelease":false,"assets":[]},
          {"tag_name":"6.5.3","draft":false,"prerelease":false,"assets":[]}
        ]"#;
        let parsed = Downloader::parse_release_list(list).unwrap();
        let tags: Vec<&str> = parsed.iter().map(|r| r.tag_name.as_str()).collect();
        assert_eq!(tags, vec!["6.5.5", "6.5.3"]);
        assert_eq!(parsed[0].assets[0].sha256.as_deref(), Some("ab"));
        assert!(Downloader::parse_release_list("not json").is_err());
        assert!(Downloader::parse_release_list("{}").is_err());
    }

    #[test]
    fn semantic_versions_sort_releases_and_prereleases() {
        assert_eq!(
            compare_versions("v1.10.0", "1.9.9"),
            std::cmp::Ordering::Greater
        );
        assert_eq!(
            compare_versions("1.0.0", "1.0.0-beta.2"),
            std::cmp::Ordering::Greater
        );
        assert_eq!(
            compare_versions("1.0.0-beta.10", "1.0.0-beta.2"),
            std::cmp::Ordering::Greater
        );
    }

    #[test]
    fn the_tag_comes_from_the_release_url_not_the_page_title() {
        assert_eq!(
            tag_from_release_url("https://github.com/o/r/releases/tag/v2.0.1").as_deref(),
            Some("v2.0.1")
        );
        assert_eq!(
            tag_from_release_url("https://github.com/o/r/releases/tag/v1.2%2B3?expanded=true")
                .as_deref(),
            Some("v1.2+3")
        );
        assert_eq!(
            tag_from_release_url("https://github.com/o/r/releases"),
            None
        );
        assert_eq!(
            tag_from_release_url("https://github.com/o/r/releases/tag/"),
            None
        );
    }
}
