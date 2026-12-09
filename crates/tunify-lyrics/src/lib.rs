use reqwest::Client;
use serde::Deserialize;
use thiserror::Error;
use tunify_core::{Database, LyricLine, LyricsResult, LyricsSource, Track};

const LRCLIB_BASE: &str = "https://lrclib.net/api";

#[derive(Debug, Error)]
pub enum LyricsError {
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("core error: {0}")]
    Core(#[from] tunify_core::CoreError),
}

pub type Result<T> = std::result::Result<T, LyricsError>;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LrclibResponse {
    synced_lyrics: Option<String>,
    plain_lyrics: Option<String>,
}

#[derive(Clone)]
pub struct LyricsClient {
    http: Client,
}

impl Default for LyricsClient {
    fn default() -> Self {
        Self::new()
    }
}

impl LyricsClient {
    pub fn new() -> Self {
        let http = Client::builder()
            .user_agent("Tunify/0.1 (https://github.com/tunify-app/tunify)")
            .build()
            .expect("reqwest client build failed");
        Self { http }
    }

    pub async fn fetch_for_track(
        &self,
        db: Option<&Database>,
        track: &Track,
    ) -> Result<LyricsResult> {
        self.fetch_for_track_with_options(db, track, true).await
    }

    pub async fn fetch_for_track_with_options(
        &self,
        db: Option<&Database>,
        track: &Track,
        persist_cache: bool,
    ) -> Result<LyricsResult> {
        if let Some(db) = db {
            if let Some(cached) = db.get_cached_lyrics(&track.id)? {
                return Ok(cached);
            }
        }

        let artist = track.artists.first().map(|a| a.name.as_str()).unwrap_or("");

        let mut result = self.query_exact(track, artist).await?;
        if result.source == LyricsSource::None && !track.title.trim().is_empty() {
            result = self.query_search(track, artist).await?;
        }

        if persist_cache {
            if let Some(db) = db {
                if result.source != LyricsSource::None {
                    let _ = db.save_cached_lyrics(&result);
                }
            }
        }
        Ok(result)
    }

    async fn query_exact(&self, track: &Track, artist: &str) -> Result<LyricsResult> {
        let mut params = vec![
            ("track_name", track.title.clone()),
            ("artist_name", artist.to_string()),
        ];
        if let Some(album) = &track.album {
            params.push(("album_name", album.title.clone()));
        }
        if track.duration_secs > 0 {
            params.push(("duration", track.duration_secs.to_string()));
        }

        let resp = self
            .http
            .get(format!("{LRCLIB_BASE}/get"))
            .query(&params)
            .send()
            .await?;

        if resp.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(empty_lyrics(&track.id));
        }
        if !resp.status().is_success() {
            return Ok(empty_lyrics(&track.id));
        }

        let body: LrclibResponse = resp.json().await?;
        Ok(build_result(&track.id, body))
    }

    async fn query_search(&self, track: &Track, artist: &str) -> Result<LyricsResult> {
        let query = if artist.is_empty() {
            track.title.clone()
        } else {
            format!("{artist} {}", track.title)
        };
        let resp = self
            .http
            .get(format!("{LRCLIB_BASE}/search"))
            .query(&[("q", query)])
            .send()
            .await?;

        if !resp.status().is_success() {
            return Ok(empty_lyrics(&track.id));
        }
        let items: Vec<LrclibResponse> = resp.json().await?;
        let best = items
            .into_iter()
            .find(|i| i.synced_lyrics.is_some() || i.plain_lyrics.is_some());
        Ok(match best {
            Some(item) => build_result(&track.id, item),
            None => empty_lyrics(&track.id),
        })
    }
}

fn empty_lyrics(track_id: &str) -> LyricsResult {
    LyricsResult {
        track_id: track_id.to_string(),
        synced_lines: Vec::new(),
        plain_lyrics: None,
        source: LyricsSource::None,
    }
}

fn build_result(track_id: &str, body: LrclibResponse) -> LyricsResult {
    let synced_lines = body
        .synced_lyrics
        .as_deref()
        .map(parse_lrc)
        .unwrap_or_default();
    let has_content = !synced_lines.is_empty() || body.plain_lyrics.is_some();
    LyricsResult {
        track_id: track_id.to_string(),
        synced_lines,
        plain_lyrics: body.plain_lyrics,
        source: if has_content {
            LyricsSource::Lrclib
        } else {
            LyricsSource::None
        },
    }
}

pub fn parse_lrc(lrc: &str) -> Vec<LyricLine> {
    let mut lines = Vec::new();
    for raw in lrc.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut rest = trimmed;
        let mut timestamps = Vec::new();
        while rest.starts_with('[') {
            let Some(end) = rest.find(']') else {
                break;
            };
            let tag = &rest[1..end];
            if let Some(secs) = parse_lrc_timestamp(tag) {
                timestamps.push(secs);
                rest = &rest[end + 1..];
            } else {
                break;
            }
        }
        let text = rest.trim().to_string();
        if timestamps.is_empty() || text.is_empty() {
            continue;
        }
        for time_secs in timestamps {
            lines.push(LyricLine {
                time_secs,
                text: text.clone(),
            });
        }
    }
    lines.sort_by(|a, b| a.time_secs.total_cmp(&b.time_secs));
    lines
}

fn parse_lrc_timestamp(tag: &str) -> Option<f64> {
    let (min_str, sec_str) = tag.split_once(':')?;
    let mins: f64 = min_str.parse().ok()?;
    let secs: f64 = sec_str.parse().ok()?;
    if mins < 0.0 || secs < 0.0 {
        return None;
    }
    Some(mins * 60.0 + secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_and_multi_tag_lrc() {
        let input = "[ar:Artist]\n[00:12.50]First line\n[01:05.250][02:00.00]Chorus\n";
        let parsed = parse_lrc(input);
        assert_eq!(parsed.len(), 3);
        assert!((parsed[0].time_secs - 12.5).abs() < 1e-6);
        assert_eq!(parsed[0].text, "First line");
        assert!((parsed[1].time_secs - 65.25).abs() < 1e-6);
        assert_eq!(parsed[1].text, "Chorus");
        assert!((parsed[2].time_secs - 120.0).abs() < 1e-6);
    }
}
