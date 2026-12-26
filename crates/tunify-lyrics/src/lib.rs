use std::time::Duration;

use reqwest::{Client, StatusCode};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use thiserror::Error;
use tunify_core::{Database, LyricLine, LyricsResult, LyricsSource, Track};

const LRCLIB_BASE: &str = "https://lrclib.net/api";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_RETRY_AFTER: Duration = Duration::from_secs(4);
const MAX_DRIFT_SECS: f64 = 30.0;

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
    track_name: Option<String>,
    artist_name: Option<String>,
    duration: Option<f64>,
    #[serde(default)]
    instrumental: bool,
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
            .user_agent("Tunify/1.5 (https://github.com/GokulAnand14/Tunify)")
            .timeout(REQUEST_TIMEOUT)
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

        let raw_artist = track.artists.first().map(|a| a.name.as_str()).unwrap_or("");
        let title = clean_title(&track.title);
        let artist = clean_artist(raw_artist);

        let mut result = if !title.is_empty() {
            self.query_exact(track, &title, &artist).await?
        } else {
            empty_lyrics(&track.id)
        };

        if result.source == LyricsSource::None && !title.is_empty() {
            result = self.query_search(track, &title, &artist).await?;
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

    async fn get_json_with_retry<T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, &str)],
    ) -> Result<Option<T>> {
        let mut attempt = 0u32;
        let resp = loop {
            let resp = self
                .http
                .get(format!("{LRCLIB_BASE}{path}"))
                .query(params)
                .header("Accept", "application/json")
                .send()
                .await?;

            let max_retries = if resp.status() == StatusCode::TOO_MANY_REQUESTS {
                2
            } else if matches!(resp.status().as_u16(), 502..=504) {
                1
            } else {
                0
            };
            let wait = retry_after(resp.headers(), attempt);
            if attempt >= max_retries || wait.is_none() {
                break resp;
            }
            attempt += 1;
            tokio::time::sleep(wait.unwrap()).await;
        };

        if resp.status() == StatusCode::NOT_FOUND
            || resp.status() == StatusCode::BAD_REQUEST
            || !resp.status().is_success()
        {
            return Ok(None);
        }

        Ok(Some(resp.json::<T>().await?))
    }

    async fn query_exact(&self, track: &Track, title: &str, artist: &str) -> Result<LyricsResult> {
        let dur_str = track.duration_secs.to_string();
        let mut params = vec![("track_name", title), ("artist_name", artist)];
        if let Some(album) = &track.album {
            let trimmed = album.title.trim();
            if !trimmed.is_empty() {
                params.push(("album_name", trimmed));
            }
        }
        if track.duration_secs > 0 {
            params.push(("duration", dur_str.as_str()));
        }

        let Some(body) = self
            .get_json_with_retry::<LrclibResponse>("/get", &params)
            .await?
        else {
            return Ok(empty_lyrics(&track.id));
        };
        Ok(build_result(&track.id, body))
    }

    async fn query_search(&self, track: &Track, title: &str, artist: &str) -> Result<LyricsResult> {
        let q = if artist.is_empty() {
            title.to_string()
        } else {
            format!("{artist} {title}")
        };
        let params = [("q", q.as_str())];
        let Some(items) = self
            .get_json_with_retry::<Vec<LrclibResponse>>("/search", &params)
            .await?
        else {
            return Ok(empty_lyrics(&track.id));
        };

        let best = pick_best_candidate(items, title, artist, track.duration_secs);
        Ok(match best {
            Some(item) => build_result(&track.id, item),
            None => empty_lyrics(&track.id),
        })
    }
}

fn retry_after(headers: &reqwest::header::HeaderMap, attempt: u32) -> Option<Duration> {
    if let Some(raw) = headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
    {
        if let Ok(secs) = raw.trim().parse::<u64>() {
            let d = Duration::from_secs(secs);
            return if d <= MAX_RETRY_AFTER { Some(d) } else { None };
        }
    }
    let backoff_secs = (1u64 << attempt.min(2)).min(MAX_RETRY_AFTER.as_secs());
    Some(Duration::from_secs(backoff_secs))
}

const NOISE_WORDS: &[&str] = &[
    "remaster",
    "remastered",
    "official",
    "video",
    "audio",
    "lyrics",
    "lyric",
    "visualizer",
    "mv",
    "hd",
    "4k",
    "explicit",
    "deluxe",
    "feat",
    "featuring",
    "ft",
];

fn clean_title(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw.trim();
    while let Some(open_idx) = rest.find(['(', '[']) {
        let close_ch = if rest.as_bytes()[open_idx] == b'(' {
            ')'
        } else {
            ']'
        };
        out.push_str(&rest[..open_idx]);
        let after_open = &rest[open_idx + 1..];
        if let Some(close_rel) = after_open.find(close_ch) {
            let inside = &after_open[..close_rel];
            let is_noise = inside
                .split(|c: char| !c.is_alphanumeric())
                .filter(|tok| !tok.is_empty())
                .any(|tok| {
                    let lower = tok.to_ascii_lowercase();
                    NOISE_WORDS.iter().any(|w| lower == *w)
                });
            if !is_noise {
                out.push(' ');
                out.push(rest.as_bytes()[open_idx] as char);
                out.push_str(inside);
                out.push(close_ch);
            }
            rest = &after_open[close_rel + 1..];
        } else {
            out.push_str(&rest[open_idx..]);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clean_artist(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed
        .strip_suffix(" - Topic")
        .unwrap_or(trimmed)
        .trim()
        .to_string()
}

fn normalize_loose(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn loose_match(a: &str, b: &str) -> bool {
    let na = normalize_loose(a);
    let nb = normalize_loose(b);
    if na.is_empty() || nb.is_empty() {
        return false;
    }
    na.contains(&nb) || nb.contains(&na)
}

fn score_candidate(
    item: &LrclibResponse,
    target_title: &str,
    target_artist: &str,
    target_duration_secs: u64,
) -> Option<i64> {
    if item.instrumental {
        return None;
    }
    let has_synced = item
        .synced_lyrics
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    let has_plain = item
        .plain_lyrics
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty());
    if !has_synced && !has_plain {
        return None;
    }

    if let Some(cand_title) = item.track_name.as_deref() {
        if !loose_match(cand_title, target_title) {
            return None;
        }
    }

    let mut score = 0i64;
    if !target_artist.is_empty() {
        if let Some(cand_artist) = item.artist_name.as_deref() {
            if loose_match(cand_artist, target_artist) {
                score += 1000;
            }
        }
    }

    if target_duration_secs > 0 {
        if let Some(dur) = item.duration.filter(|d| *d > 0.0) {
            let drift = (dur - target_duration_secs as f64).abs();
            if drift > MAX_DRIFT_SECS {
                return None;
            }
            score += ((MAX_DRIFT_SECS - drift) * 10.0) as i64;
        }
    }

    if has_synced {
        score += 200;
    } else if has_plain {
        score += 50;
    }
    Some(score)
}

fn pick_best_candidate(
    items: Vec<LrclibResponse>,
    title: &str,
    artist: &str,
    duration_secs: u64,
) -> Option<LrclibResponse> {
    items
        .into_iter()
        .filter_map(|item| {
            score_candidate(&item, title, artist, duration_secs).map(|sc| (sc, item))
        })
        .max_by_key(|(sc, _)| *sc)
        .map(|(_, item)| item)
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
    let plain_lyrics = body.plain_lyrics.filter(|s| !s.trim().is_empty());
    let has_content = !synced_lines.is_empty() || plain_lyrics.is_some();
    LyricsResult {
        track_id: track_id.to_string(),
        synced_lines,
        plain_lyrics,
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
    if !mins.is_finite() || !secs.is_finite() || mins < 0.0 || secs < 0.0 || secs >= 60.0 {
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

    #[test]
    fn cleans_title_noise_and_prefers_matching_duration_synced_lyrics() {
        assert_eq!(
            clean_title("Midnight City (Official Video)"),
            "Midnight City"
        );
        assert_eq!(clean_artist("M83 - Topic"), "M83");

        let wrong_dur = LrclibResponse {
            track_name: Some("Midnight City".into()),
            artist_name: Some("M83".into()),
            duration: Some(360.0),
            instrumental: false,
            synced_lyrics: Some("[00:01.00]Live extended".into()),
            plain_lyrics: None,
        };
        let exact_dur = LrclibResponse {
            track_name: Some("Midnight City".into()),
            artist_name: Some("M83".into()),
            duration: Some(244.0),
            instrumental: false,
            synced_lyrics: Some("[00:01.00]Album version".into()),
            plain_lyrics: None,
        };
        let picked = pick_best_candidate(vec![wrong_dur, exact_dur], "Midnight City", "M83", 243)
            .expect("expected matching candidate");
        assert_eq!(
            picked.synced_lyrics.as_deref(),
            Some("[00:01.00]Album version")
        );
    }

    #[test]
    fn unicode_normalize_and_loose_match_preserve_scripts() {
        assert_eq!(
            normalize_loose("君の名は。 - 前前前世!"),
            "君の名は 前前前世"
        );
        assert!(loose_match("Café Del Mar", "café del mar"));
        assert!(loose_match("Прыжок в небо", "прыжок"));
        assert!(loose_match("तुम ही हो", "तुम ही हो"));
        assert!(loose_match("강남스타일 (Gangnam)", "강남스타일"));
    }

    #[test]
    fn blank_plain_lyrics_are_treated_as_none() {
        let resp = LrclibResponse {
            track_name: Some("Empty".into()),
            artist_name: Some("Artist".into()),
            duration: Some(120.0),
            instrumental: false,
            synced_lyrics: Some("   ".into()),
            plain_lyrics: Some("  \n\t ".into()),
        };
        let built = build_result("t1", resp);
        assert!(built.plain_lyrics.is_none());
        assert!(built.synced_lines.is_empty());
        assert_eq!(built.source, LyricsSource::None);
    }

    #[test]
    fn noise_words_match_whole_tokens_only() {
        assert_eq!(clean_title("Song (After)"), "Song (After)");
        assert_eq!(clean_title("Song (Gift)"), "Song (Gift)");
        assert_eq!(clean_title("Song (Lift)"), "Song (Lift)");
        assert_eq!(clean_title("Song (Shadows)"), "Song (Shadows)");
        assert_eq!(clean_title("Song (Official Video)"), "Song");
        assert_eq!(clean_title("Song (2020 Remaster)"), "Song");
        assert_eq!(clean_title("Song (ft. Guest)"), "Song");
    }

    #[test]
    fn parse_lrc_timestamp_rejects_non_finite_and_invalid_seconds() {
        assert_eq!(parse_lrc_timestamp("NaN:10.0"), None);
        assert_eq!(parse_lrc_timestamp("01:inf"), None);
        assert_eq!(parse_lrc_timestamp("01:60.0"), None);
        assert_eq!(parse_lrc_timestamp("-01:10.0"), None);
        assert_eq!(parse_lrc_timestamp("01:59.5"), Some(119.5));
    }

    #[test]
    fn retry_after_handles_missing_invalid_and_large_headers() {
        let mut h = reqwest::header::HeaderMap::new();
        assert_eq!(retry_after(&h, 0), Some(Duration::from_secs(1)));
        assert_eq!(retry_after(&h, 1), Some(Duration::from_secs(2)));
        assert_eq!(retry_after(&h, 5), Some(Duration::from_secs(4)));

        h.insert(
            reqwest::header::RETRY_AFTER,
            reqwest::header::HeaderValue::from_static("not-a-number"),
        );
        assert_eq!(retry_after(&h, 0), Some(Duration::from_secs(1)));

        h.insert(
            reqwest::header::RETRY_AFTER,
            reqwest::header::HeaderValue::from_static("3"),
        );
        assert_eq!(retry_after(&h, 0), Some(Duration::from_secs(3)));

        h.insert(
            reqwest::header::RETRY_AFTER,
            reqwest::header::HeaderValue::from_static("60"),
        );
        assert_eq!(retry_after(&h, 0), None);
    }
}
