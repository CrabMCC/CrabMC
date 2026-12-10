use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::Client;
use serde::{Deserialize, Serialize};

use crate::error::{LauncherError, Result};

/// Official CrabMC NEWS.md raw GitHub URL.
pub const NEWS_RAW_URL: &str = "https://raw.githubusercontent.com/CrabMCC/CrabMC/main/NEWS.md";
const NEWS_CACHE_TTL_SECS: u64 = 30 * 60;
const NEWS_MAX_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewsDocument {
    pub headline: String,
    pub markdown: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedNewsFile {
    fetched_at_unix: u64,
    markdown: String,
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn cache_file_path(cache_dir: &Path) -> PathBuf {
    cache_dir.join("news-cache.json")
}

/// Extracts the first Markdown heading (`# ...`) as the News Toolbar headline.
pub fn extract_headline(markdown: &str) -> Option<String> {
    for line in markdown.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix('#') {
            let clean = rest.trim_start_matches('#').trim();
            if !clean.is_empty() {
                return Some(clean.to_string());
            }
        }
    }
    None
}

pub fn parse_news_document(markdown: &str) -> Option<NewsDocument> {
    let trimmed = markdown.trim();
    if trimmed.is_empty() {
        return None;
    }
    let headline = extract_headline(trimmed)?;
    Some(NewsDocument {
        headline,
        markdown: trimmed.to_string(),
    })
}

/// Loads cached news from disk, returning `(doc, is_fresh)`.
pub fn load_cached_news(cache_dir: &Path) -> Option<(NewsDocument, bool)> {
    let path = cache_file_path(cache_dir);
    let text = std::fs::read_to_string(&path).ok()?;
    let cached: CachedNewsFile = serde_json::from_str(&text).ok()?;
    let doc = parse_news_document(&cached.markdown)?;
    let age = now_unix_secs().saturating_sub(cached.fetched_at_unix);
    let is_fresh = age < NEWS_CACHE_TTL_SECS;
    Some((doc, is_fresh))
}

fn save_cached_news(cache_dir: &Path, markdown: &str) {
    let path = cache_file_path(cache_dir);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let payload = CachedNewsFile {
        fetched_at_unix: now_unix_secs(),
        markdown: markdown.to_string(),
    };
    if let Ok(json) = serde_json::to_string_pretty(&payload) {
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

/// Fetches the latest `NEWS.md` from GitHub Raw using the centralized HTTP client (respecting Proxy).
pub async fn fetch_remote_news(client: &Client, cache_dir: &Path) -> Result<NewsDocument> {
    let resp = client
        .get(NEWS_RAW_URL)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|e| LauncherError::Launch(format!("News fetch failed: {}", e.without_url())))?;

    if !resp.status().is_success() {
        return Err(LauncherError::Launch(format!(
            "News fetch failed: HTTP {}",
            resp.status().as_u16()
        )));
    }

    let bytes = resp
        .bytes()
        .await
        .map_err(|e| LauncherError::Launch(format!("News read failed: {}", e.without_url())))?;
    if bytes.len() > NEWS_MAX_BYTES {
        return Err(LauncherError::Launch(
            "News document exceeds maximum allowed size.".to_string(),
        ));
    }

    let text = String::from_utf8(bytes.to_vec())
        .map_err(|_| LauncherError::Launch("News document is not valid UTF-8.".to_string()))?;
    let doc = parse_news_document(&text).ok_or_else(|| {
        LauncherError::Launch("News document does not contain a valid Markdown heading.".into())
    })?;

    save_cached_news(cache_dir, &doc.markdown);
    Ok(doc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_first_markdown_heading_as_headline() {
        let md = "\n# CrabMC 0.1.10 Released\n\nSome paragraph.\n## Details\n";
        let doc = parse_news_document(md).unwrap();
        assert_eq!(doc.headline, "CrabMC 0.1.10 Released");
    }

    #[test]
    fn ignores_empty_or_headingless_news() {
        assert!(parse_news_document("   ").is_none());
        assert!(parse_news_document("Just a paragraph without heading").is_none());
    }

    #[test]
    fn saves_and_loads_cached_news_atomically() {
        let dir = tempfile::tempdir().unwrap();
        save_cached_news(dir.path(), "# Hello CrabMC\n\nBody text.");
        let (doc, is_fresh) = load_cached_news(dir.path()).unwrap();
        assert_eq!(doc.headline, "Hello CrabMC");
        assert!(is_fresh);
    }
}
