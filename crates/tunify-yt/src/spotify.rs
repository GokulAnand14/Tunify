use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use reqwest::Client;
use serde_json::Value;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tunify_core::{
    MatchConfidence, SpotifyEntityKind, SpotifyImportProgress, SpotifySkippedItem, Track,
    TrackSource,
};
use url::Url;

use crate::{Result, YouTubeClient, YtError};

const SPOTIFY_EMBED_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const SPOTIFY_EMBED_LIMIT: usize = 100;
const SPOTIFY_CSV_MAX_TRACKS: usize = 5000;
const MAX_SPOTIFY_HTML_BYTES: usize = 2 * 1024 * 1024;
const MAX_SPOTIFY_REDIRECTS: usize = 5;
const MATCH_CONCURRENCY: usize = 4;
const MAX_ALTERNATIVES: usize = 4;

static SPOTIFY_HTTP: OnceLock<Client> = OnceLock::new();

pub type SpotifyProgressCallback = Arc<dyn Fn(SpotifyImportProgress) + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpotifyTarget {
    pub kind: SpotifyEntityKind,
    pub id: String,
}

impl SpotifyTarget {
    pub fn source_kind_str(&self) -> Option<&'static str> {
        match self.kind {
            SpotifyEntityKind::Playlist => Some("spotify_playlist"),
            SpotifyEntityKind::Album => Some("spotify_album"),
            SpotifyEntityKind::Artist => Some("spotify_artist"),
            SpotifyEntityKind::Track | SpotifyEntityKind::Csv => None,
        }
    }

    pub fn from_source_pair(source_kind: &str, source_id: &str) -> Option<Self> {
        let kind = match source_kind {
            "spotify_playlist" => SpotifyEntityKind::Playlist,
            "spotify_album" => SpotifyEntityKind::Album,
            "spotify_artist" => SpotifyEntityKind::Artist,
            _ => return None,
        };
        if !is_valid_spotify_id(source_id) {
            return None;
        }
        Some(Self {
            kind,
            id: source_id.to_string(),
        })
    }

    fn embed_segment(&self) -> &'static str {
        match self.kind {
            SpotifyEntityKind::Album => "album",
            SpotifyEntityKind::Track => "track",
            SpotifyEntityKind::Artist => "artist",
            SpotifyEntityKind::Playlist | SpotifyEntityKind::Csv => "playlist",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpotifyTrackItem {
    pub title: String,
    pub artists: Vec<String>,
    pub duration_secs: u64,
}

impl SpotifyTrackItem {
    pub fn display_label(&self) -> String {
        if self.artists.is_empty() {
            self.title.clone()
        } else {
            format!("{} — {}", self.title, self.artists.join(", "))
        }
    }
}

#[derive(Debug, Clone)]
pub struct ParsedSpotifyPlaylist {
    pub kind: SpotifyEntityKind,
    pub id: String,
    pub name: String,
    pub tracks: Vec<SpotifyTrackItem>,
    pub skipped_non_tracks: Vec<String>,
    pub skipped_items: Vec<SpotifySkippedItem>,
    pub source_total: usize,
    pub truncated_at_limit: bool,
}

#[derive(Debug, Clone)]
pub struct MatchedSpotifyItem {
    pub source: SpotifyTrackItem,
    pub track: Track,
    pub score: i32,
    pub confidence: MatchConfidence,
    pub alternatives: Vec<Track>,
}

#[derive(Debug, Clone)]
pub struct MatchedSpotifyPlaylist {
    pub kind: SpotifyEntityKind,
    pub source_id: Option<String>,
    pub name: String,
    pub tracks: Vec<Track>,
    pub matched_items: Vec<MatchedSpotifyItem>,
    pub source_total: usize,
    pub skipped_tracks: Vec<String>,
    pub skipped_items: Vec<SpotifySkippedItem>,
    pub truncated_at_limit: bool,
}

pub fn build_spotify_http_client() -> Client {
    SPOTIFY_HTTP
        .get_or_init(|| {
            Client::builder()
                .timeout(Duration::from_secs(12))
                .redirect(reqwest::redirect::Policy::none())
                .pool_max_idle_per_host(4)
                .user_agent(SPOTIFY_EMBED_USER_AGENT)
                .build()
                .expect("spotify reqwest client build failed")
        })
        .clone()
}

fn is_allowed_spotify_redirect_url(raw_url: &str, allow_shorteners: bool) -> bool {
    let Ok(parsed) = Url::parse(raw_url) else {
        return false;
    };
    if parsed.scheme() != "https" {
        return false;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    if !matches!(parsed.port(), None | Some(443)) {
        return false;
    }
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    if host == "open.spotify.com" || host == "play.spotify.com" {
        return true;
    }
    allow_shorteners && (host == "spotify.link" || host == "spoti.fi")
}

async fn read_capped_text(mut resp: reqwest::Response, max_bytes: usize) -> Result<String> {
    if let Some(len) = resp.content_length() {
        if len > max_bytes as u64 {
            return Err(YtError::InvalidPlaylist(format!(
                "Spotify response exceeded size limit ({len} bytes)"
            )));
        }
    }
    let mut buf = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| YtError::InvalidPlaylist(format!("failed to read Spotify response: {e}")))?
    {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(YtError::InvalidPlaylist(
                "Spotify response exceeded 2 MB size limit".to_string(),
            ));
        }
        buf.extend_from_slice(&chunk);
    }
    String::from_utf8(buf)
        .map_err(|e| YtError::InvalidPlaylist(format!("Spotify response was not valid UTF-8: {e}")))
}

fn is_valid_spotify_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn entity_kind_from_segment(seg: &str) -> Option<SpotifyEntityKind> {
    match seg {
        "playlist" => Some(SpotifyEntityKind::Playlist),
        "album" => Some(SpotifyEntityKind::Album),
        "track" => Some(SpotifyEntityKind::Track),
        "artist" => Some(SpotifyEntityKind::Artist),
        _ => None,
    }
}

pub fn parse_spotify_target_sync(input: &str) -> Result<SpotifyTarget> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(YtError::InvalidPlaylist(
            "Spotify URL, URI, or ID cannot be empty".to_string(),
        ));
    }

    if let Some(rest) = trimmed.strip_prefix("spotify:") {
        let mut parts = rest.split(':');
        let kind_str = parts.next().unwrap_or("");
        let id = parts.next().unwrap_or("").trim();
        if let Some(kind) = entity_kind_from_segment(kind_str) {
            if is_valid_spotify_id(id) {
                return Ok(SpotifyTarget {
                    kind,
                    id: id.to_string(),
                });
            }
            return Err(YtError::InvalidPlaylist(format!(
                "Invalid spotify:{kind_str} URI"
            )));
        }
        return Err(YtError::InvalidPlaylist(format!(
            "Unsupported Spotify URI type '{kind_str}'"
        )));
    }

    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        let parsed = Url::parse(trimmed)
            .map_err(|e| YtError::InvalidPlaylist(format!("invalid Spotify URL: {e}")))?;
        let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
        if host != "open.spotify.com" && host != "play.spotify.com" {
            return Err(YtError::InvalidPlaylist(format!(
                "Unsupported Spotify host '{host}'. Paste an open.spotify.com link."
            )));
        }

        let segments: Vec<&str> = parsed
            .path_segments()
            .map(|s| s.filter(|seg| !seg.is_empty()).collect())
            .unwrap_or_default();

        for (i, seg) in segments.iter().enumerate() {
            if let Some(kind) = entity_kind_from_segment(seg) {
                if let Some(&id) = segments.get(i + 1) {
                    if is_valid_spotify_id(id) {
                        return Ok(SpotifyTarget {
                            kind,
                            id: id.to_string(),
                        });
                    }
                }
                return Err(YtError::InvalidPlaylist(format!(
                    "Missing or invalid Spotify {seg} ID in URL"
                )));
            }
        }

        return Err(YtError::InvalidPlaylist(
            "Expected a Spotify playlist, album, track, or artist URL".to_string(),
        ));
    }

    if trimmed.len() >= 15 && is_valid_spotify_id(trimmed) {
        return Ok(SpotifyTarget {
            kind: SpotifyEntityKind::Playlist,
            id: trimmed.to_string(),
        });
    }

    Err(YtError::InvalidPlaylist(
        "Unrecognized Spotify link. Expected open.spotify.com/{playlist|album|track|artist}/..."
            .to_string(),
    ))
}

pub fn parse_spotify_playlist_id_sync(input: &str) -> Result<String> {
    let target = parse_spotify_target_sync(input)?;
    if target.kind != SpotifyEntityKind::Playlist {
        return Err(YtError::InvalidPlaylist(
            "Only Spotify playlist URLs are supported (tracks, albums, and artists are not playlists)"
                .to_string(),
        ));
    }
    Ok(target.id)
}

async fn resolve_spotify_target(http: &Client, input: &str) -> Result<SpotifyTarget> {
    let trimmed = input.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        if let Ok(parsed) = Url::parse(trimmed) {
            let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
            if host == "spotify.link" || host == "spoti.fi" {
                let mut current_url = trimmed.to_string();
                if !is_allowed_spotify_redirect_url(&current_url, true) {
                    return Err(YtError::InvalidPlaylist(
                        "Spotify short link must use HTTPS".to_string(),
                    ));
                }
                for _ in 0..=MAX_SPOTIFY_REDIRECTS {
                    let resp = http.get(&current_url).send().await.map_err(|e| {
                        YtError::InvalidPlaylist(format!(
                            "failed to resolve Spotify short link: {e}"
                        ))
                    })?;
                    if resp.status().is_redirection() {
                        let Some(loc) = resp
                            .headers()
                            .get(reqwest::header::LOCATION)
                            .and_then(|v| v.to_str().ok())
                        else {
                            break;
                        };
                        let next_url = Url::parse(&current_url)
                            .and_then(|base| base.join(loc))
                            .map_err(|e| {
                                YtError::InvalidPlaylist(format!(
                                    "invalid Spotify redirect URL: {e}"
                                ))
                            })?;
                        if !is_allowed_spotify_redirect_url(next_url.as_str(), true) {
                            return Err(YtError::InvalidPlaylist(
                                "Spotify short link redirected to an untrusted host".to_string(),
                            ));
                        }
                        current_url = next_url.to_string();
                        continue;
                    }
                    return parse_spotify_target_sync(&current_url);
                }
                return Err(YtError::InvalidPlaylist(
                    "Too many redirects resolving Spotify short link".to_string(),
                ));
            }
        }
    }
    parse_spotify_target_sync(trimmed)
}

fn extract_next_data_json(html: &str) -> Option<&str> {
    let id_pos = html
        .find("id=\"__NEXT_DATA__\"")
        .or_else(|| html.find("id='__NEXT_DATA__'"))?;
    let after_id = &html[id_pos..];
    let tag_end = after_id.find('>')?;
    let content_start = id_pos + tag_end + 1;
    let rest = &html[content_start..];
    let script_end = rest.find("</script>")?;
    Some(&rest[..script_end])
}

fn split_artists(raw: &str) -> Vec<String> {
    let normalized = raw.replace('\u{00a0}', " ");
    let sep = if normalized.contains(';') { ';' } else { ',' };
    normalized
        .split(sep)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect()
}

pub fn parse_embed_html(playlist_id: &str, html: &str) -> Result<ParsedSpotifyPlaylist> {
    parse_embed_html_for_kind(SpotifyEntityKind::Playlist, playlist_id, html)
}

pub fn parse_embed_html_for_kind(
    expected_kind: SpotifyEntityKind,
    entity_id: &str,
    html: &str,
) -> Result<ParsedSpotifyPlaylist> {
    let raw_json = extract_next_data_json(html).ok_or_else(|| {
        YtError::InvalidPlaylist(
            "Could not parse Spotify page (missing metadata payload)".to_string(),
        )
    })?;

    let root: Value = serde_json::from_str(raw_json)
        .map_err(|e| YtError::InvalidPlaylist(format!("invalid Spotify JSON payload: {e}")))?;

    let page_props = root
        .pointer("/props/pageProps")
        .ok_or_else(|| YtError::InvalidPlaylist("missing Spotify pageProps".to_string()))?;

    if let Some(status) = page_props.get("status").and_then(Value::as_u64) {
        if status >= 400 {
            return Err(YtError::InvalidPlaylist(
                "Spotify item was not found or is private. Make sure playlists are set to Public."
                    .to_string(),
            ));
        }
    }

    let entity = page_props.pointer("/state/data/entity").ok_or_else(|| {
        YtError::InvalidPlaylist(
            "Spotify metadata unavailable. Private playlists and Liked Songs cannot be imported."
                .to_string(),
        )
    })?;

    let kind = entity
        .get("type")
        .and_then(Value::as_str)
        .and_then(entity_kind_from_segment)
        .unwrap_or(expected_kind);

    if kind == SpotifyEntityKind::Track {
        let title = entity
            .get("name")
            .and_then(Value::as_str)
            .or_else(|| entity.get("title").and_then(Value::as_str))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                YtError::InvalidPlaylist("Spotify track is missing a title".to_string())
            })?
            .to_string();

        let mut artists: Vec<String> = Vec::new();
        if let Some(arr) = entity.get("artists").and_then(Value::as_array) {
            for a in arr {
                if let Some(n) = a.get("name").and_then(Value::as_str).map(str::trim) {
                    if !n.is_empty() {
                        artists.push(n.to_string());
                    }
                }
            }
        } else if let Some(obj) = entity.get("artists").and_then(Value::as_object) {
            if let Some(n) = obj.get("name").and_then(Value::as_str).map(str::trim) {
                if !n.is_empty() {
                    artists.push(n.to_string());
                }
            }
        }
        if artists.is_empty() {
            if let Some(sub) = entity.get("subtitle").and_then(Value::as_str) {
                artists = split_artists(sub);
            }
        }

        let duration_secs = entity
            .get("duration")
            .and_then(Value::as_u64)
            .map(|ms| (ms + 500) / 1000)
            .unwrap_or(0);

        return Ok(ParsedSpotifyPlaylist {
            kind,
            id: entity_id.to_string(),
            name: title.clone(),
            tracks: vec![SpotifyTrackItem {
                title,
                artists,
                duration_secs,
            }],
            skipped_non_tracks: Vec::new(),
            skipped_items: Vec::new(),
            source_total: 1,
            truncated_at_limit: false,
        });
    }

    let raw_name = entity
        .get("name")
        .and_then(Value::as_str)
        .or_else(|| entity.get("title").and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(match kind {
            SpotifyEntityKind::Album => "Spotify Album",
            SpotifyEntityKind::Artist => "Spotify Artist",
            _ => "Spotify Playlist",
        });

    let name =
        if kind == SpotifyEntityKind::Artist && !raw_name.to_lowercase().contains("top tracks") {
            format!("{raw_name} — Top Tracks")
        } else {
            raw_name.to_string()
        };

    let fallback_album_artists = if kind == SpotifyEntityKind::Album {
        entity
            .get("subtitle")
            .and_then(Value::as_str)
            .map(split_artists)
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    let raw_list = entity
        .get("trackList")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            YtError::InvalidPlaylist("Spotify item does not contain a track list".to_string())
        })?;

    if raw_list.is_empty() {
        return Err(YtError::InvalidPlaylist(
            "This Spotify item is empty or unavailable".to_string(),
        ));
    }

    let source_total = raw_list.len();
    let entity_total = entity
        .get("total")
        .and_then(Value::as_u64)
        .and_then(|t| usize::try_from(t).ok());
    let has_next = entity
        .get("hasNextPage")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || entity.get("next").is_some_and(|v| !v.is_null());
    let truncated_at_limit = kind == SpotifyEntityKind::Playlist
        && (source_total > SPOTIFY_EMBED_LIMIT
            || has_next
            || entity_total.is_some_and(|t| t > source_total));
    let mut tracks = Vec::with_capacity(source_total);
    let mut skipped_non_tracks = Vec::new();
    let mut skipped_items = Vec::new();

    for item in raw_list {
        let title = item
            .get("title")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("");
        if title.is_empty() {
            continue;
        }

        let entity_type = item
            .get("entityType")
            .and_then(Value::as_str)
            .unwrap_or("track");
        if entity_type != "track" {
            let reason = format!("{entity_type}, unsupported");
            skipped_non_tracks.push(format!("{title} ({reason})"));
            skipped_items.push(SpotifySkippedItem {
                title: title.to_string(),
                artists: Vec::new(),
                duration_secs: 0,
                reason,
            });
            continue;
        }

        let subtitle = item.get("subtitle").and_then(Value::as_str).unwrap_or("");
        let mut artists = split_artists(subtitle);
        if artists.is_empty() && !fallback_album_artists.is_empty() {
            artists = fallback_album_artists.clone();
        }

        let duration_secs = item
            .get("duration")
            .and_then(Value::as_u64)
            .map(|ms| (ms + 500) / 1000)
            .unwrap_or(0);

        tracks.push(SpotifyTrackItem {
            title: title.to_string(),
            artists,
            duration_secs,
        });
    }

    if tracks.is_empty() && skipped_non_tracks.is_empty() {
        return Err(YtError::InvalidPlaylist(
            "No playable tracks were found in this Spotify item".to_string(),
        ));
    }

    Ok(ParsedSpotifyPlaylist {
        kind,
        id: entity_id.to_string(),
        name,
        tracks,
        skipped_non_tracks,
        skipped_items,
        source_total,
        truncated_at_limit,
    })
}

fn parse_csv_rows(input: &str) -> Vec<Vec<String>> {
    let cleaned = input.strip_prefix('\u{feff}').unwrap_or(input);
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = cleaned.chars().peekable();

    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                field.push(c);
            }
        } else {
            match c {
                '"' if field.is_empty() => in_quotes = true,
                ',' => {
                    row.push(field.trim().to_string());
                    field.clear();
                }
                '\r' => {
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                    row.push(field.trim().to_string());
                    field.clear();
                    if row.iter().any(|cell| !cell.is_empty()) {
                        rows.push(std::mem::take(&mut row));
                    } else {
                        row.clear();
                    }
                }
                '\n' => {
                    row.push(field.trim().to_string());
                    field.clear();
                    if row.iter().any(|cell| !cell.is_empty()) {
                        rows.push(std::mem::take(&mut row));
                    } else {
                        row.clear();
                    }
                }
                _ => field.push(c),
            }
        }
    }

    row.push(field.trim().to_string());
    if row.iter().any(|cell| !cell.is_empty()) {
        rows.push(row);
    }
    rows
}

fn parse_duration_cell(raw: &str, header_is_ms: bool) -> u64 {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return 0;
    }
    if trimmed.contains(':') {
        let parts: Vec<&str> = trimmed.split(':').collect();
        let mut secs: u64 = 0;
        for part in parts {
            let Ok(v) = part.trim().parse::<u64>() else {
                return 0;
            };
            secs = secs.saturating_mul(60).saturating_add(v);
        }
        return secs;
    }
    let Ok(val) = trimmed.parse::<f64>() else {
        return 0;
    };
    if !val.is_finite() || val <= 0.0 {
        return 0;
    }
    if header_is_ms || val > 3600.0 * 4.0 {
        ((val + 500.0) / 1000.0) as u64
    } else {
        val.round() as u64
    }
}

pub fn parse_spotify_csv(
    csv_content: &str,
    playlist_name: Option<&str>,
) -> Result<ParsedSpotifyPlaylist> {
    let rows = parse_csv_rows(csv_content);
    if rows.len() < 2 {
        return Err(YtError::InvalidPlaylist(
            "CSV file must include a header row and at least one track row".to_string(),
        ));
    }

    let headers: Vec<String> = rows[0].iter().map(|h| h.to_lowercase()).collect();
    let find_col = |candidates: &[&str]| -> Option<usize> {
        headers
            .iter()
            .position(|h| candidates.iter().any(|c| h == c))
    };

    let title_col =
        find_col(&["track name", "title", "track", "name", "song"]).ok_or_else(|| {
            YtError::InvalidPlaylist(
                "CSV is missing a track title column (expected 'Track Name' or 'Title')"
                    .to_string(),
            )
        })?;
    let artist_col = find_col(&[
        "artist name(s)",
        "artist name",
        "artist(s)",
        "artists",
        "artist",
    ]);
    let duration_col = find_col(&[
        "duration (ms)",
        "track duration (ms)",
        "duration_ms",
        "duration",
        "length",
    ]);
    let duration_is_ms = duration_col
        .map(|i| headers[i].contains("ms"))
        .unwrap_or(false);

    let data_rows = &rows[1..];
    let truncated_at_limit = data_rows.len() > SPOTIFY_CSV_MAX_TRACKS;
    let slice = &data_rows[..data_rows.len().min(SPOTIFY_CSV_MAX_TRACKS)];

    let mut tracks = Vec::with_capacity(slice.len());
    for row in slice {
        let title = row.get(title_col).map(|s| s.trim()).unwrap_or("");
        if title.is_empty() {
            continue;
        }
        let artists = artist_col
            .and_then(|i| row.get(i))
            .map(|s| split_artists(s))
            .unwrap_or_default();
        let duration_secs = duration_col
            .and_then(|i| row.get(i))
            .map(|s| parse_duration_cell(s, duration_is_ms))
            .unwrap_or(0);
        tracks.push(SpotifyTrackItem {
            title: title.to_string(),
            artists,
            duration_secs,
        });
    }

    if tracks.is_empty() {
        return Err(YtError::InvalidPlaylist(
            "No valid tracks were found in the CSV file".to_string(),
        ));
    }

    let source_total = tracks.len();
    let name = playlist_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Spotify CSV Import")
        .to_string();

    Ok(ParsedSpotifyPlaylist {
        kind: SpotifyEntityKind::Csv,
        id: String::new(),
        name,
        tracks,
        skipped_non_tracks: Vec::new(),
        skipped_items: Vec::new(),
        source_total,
        truncated_at_limit,
    })
}

fn strip_feature_tags(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    let mut chars = title.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '(' || c == '[' {
            let close = if c == '(' { ')' } else { ']' };
            let mut inside = String::new();
            let mut closed = false;
            for ic in chars.by_ref() {
                if ic == close {
                    closed = true;
                    break;
                }
                inside.push(ic);
            }
            let lower = inside.to_lowercase();
            let is_feat = lower.starts_with("feat")
                || lower.starts_with("ft.")
                || lower.starts_with("ft ")
                || lower.starts_with("with ");
            if !is_feat {
                out.push(c);
                out.push_str(&inside);
                if closed {
                    out.push(close);
                }
            }
        } else {
            out.push(c);
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn normalize_tokens(text: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|tok| !tok.is_empty())
        .map(ToString::to_string)
        .collect()
}

fn normalize_compact(text: &str) -> String {
    normalize_tokens(text).join(" ")
}

fn contains_token(haystack: &[String], needle: &str) -> bool {
    haystack.iter().any(|t| t == needle)
}

const PENALTY_KEYWORDS: &[&str] = &[
    "cover",
    "karaoke",
    "instrumental",
    "slowed",
    "reverb",
    "nightcore",
    "8d",
    "remix",
    "live",
    "acoustic",
    "sped",
    "tutorial",
    "reaction",
    "parody",
];

pub fn confidence_for_score(score: i32) -> MatchConfidence {
    if score >= 80 {
        MatchConfidence::High
    } else if score >= 50 {
        MatchConfidence::Medium
    } else {
        MatchConfidence::Low
    }
}

pub fn score_yt_candidate(sp: &SpotifyTrackItem, cand: &Track) -> i32 {
    let sp_clean = strip_feature_tags(&sp.title);
    let sp_title_norm = normalize_compact(&sp_clean);
    let cand_title_norm = normalize_compact(&cand.title);

    let sp_title_tokens = normalize_tokens(&sp_clean);
    let cand_title_tokens = normalize_tokens(&cand.title);

    if sp_title_tokens.is_empty() || cand_title_tokens.is_empty() {
        return -100;
    }

    if sp.duration_secs > 0
        && cand.duration_secs > 0
        && sp.duration_secs.abs_diff(cand.duration_secs) > 180
    {
        return -100;
    }

    let mut score: i32 = 0;

    if cand_title_norm == sp_title_norm {
        score += 45;
    } else if cand_title_norm.contains(&sp_title_norm) || sp_title_norm.contains(&cand_title_norm) {
        score += 30;
    }

    let title_hits = sp_title_tokens
        .iter()
        .filter(|tok| contains_token(&cand_title_tokens, tok))
        .count();
    let title_ratio = (title_hits * 35) / sp_title_tokens.len().max(1);
    score += title_ratio as i32;

    if !sp.artists.is_empty() {
        let cand_artist_text = cand
            .artists
            .iter()
            .map(|a| a.name.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let cand_combined_norm = normalize_compact(&format!("{cand_artist_text} {}", cand.title));
        let cand_combined_tokens = normalize_tokens(&cand_combined_norm);

        let primary_norm = normalize_compact(&sp.artists[0]);
        let primary_tokens = normalize_tokens(&sp.artists[0]);
        let primary_matched = !primary_norm.is_empty()
            && (cand_combined_norm.contains(&primary_norm)
                || (!primary_tokens.is_empty()
                    && primary_tokens
                        .iter()
                        .all(|t| contains_token(&cand_combined_tokens, t))));

        if primary_matched {
            score += 35;
        } else {
            let any_artist_matched = sp.artists.iter().any(|a| {
                let norm = normalize_compact(a);
                !norm.is_empty() && cand_combined_norm.contains(&norm)
            });
            if any_artist_matched {
                score += 18;
            } else {
                score -= 40;
            }
        }
    }

    let raw_sp_tokens = normalize_tokens(&sp.title);
    for kw in PENALTY_KEYWORDS {
        if contains_token(&cand_title_tokens, kw) && !contains_token(&raw_sp_tokens, kw) {
            score -= 35;
        }
    }

    if sp.duration_secs > 0 && cand.duration_secs > 0 {
        let diff = sp.duration_secs.abs_diff(cand.duration_secs);
        score += match diff {
            0..=5 => 25,
            6..=15 => 15,
            16..=30 => 5,
            31..=60 => -10,
            _ => -35,
        };
    }

    if cand.source == TrackSource::YtMusic {
        score += 10;
    }

    score
}

pub fn rank_yt_candidates(
    sp: &SpotifyTrackItem,
    candidates: Vec<Track>,
) -> Option<MatchedSpotifyItem> {
    let mut scored: Vec<(i32, Track)> = candidates
        .into_iter()
        .map(|cand| (score_yt_candidate(sp, &cand), cand))
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0));

    let best_idx = scored.iter().position(|(s, _)| *s > 15)?;
    let (best_score, best_track) = scored.remove(best_idx);
    let mut seen_ids = std::collections::HashSet::new();
    seen_ids.insert(best_track.id.clone());

    let alternatives: Vec<Track> = scored
        .into_iter()
        .filter(|(s, t)| *s > -80 && seen_ids.insert(t.id.clone()))
        .take(MAX_ALTERNATIVES)
        .map(|(_, t)| t)
        .collect();

    Some(MatchedSpotifyItem {
        source: sp.clone(),
        track: best_track,
        score: best_score,
        confidence: confidence_for_score(best_score),
        alternatives,
    })
}

pub fn pick_best_yt_match(sp: &SpotifyTrackItem, candidates: Vec<Track>) -> Option<Track> {
    rank_yt_candidates(sp, candidates).map(|m| m.track)
}

fn emit_progress(
    cb: &Option<SpotifyProgressCallback>,
    phase: &str,
    completed: usize,
    total: usize,
    label: Option<String>,
    playlist_name: Option<String>,
) {
    if let Some(f) = cb {
        f(SpotifyImportProgress {
            phase: phase.to_string(),
            completed,
            total,
            label,
            playlist_name,
        });
    }
}

async fn match_parsed_spotify_items(
    yt: &YouTubeClient,
    parsed: ParsedSpotifyPlaylist,
    on_progress: Option<SpotifyProgressCallback>,
) -> Result<MatchedSpotifyPlaylist> {
    let total = parsed.tracks.len();
    let playlist_name = Some(parsed.name.clone());
    emit_progress(
        &on_progress,
        "matching",
        0,
        total,
        None,
        playlist_name.clone(),
    );

    let semaphore = Arc::new(Semaphore::new(MATCH_CONCURRENCY));
    let completed = Arc::new(AtomicUsize::new(0));
    let mut join_set = JoinSet::new();

    for (idx, sp_track) in parsed.tracks.into_iter().enumerate() {
        let yt_client = yt.clone();
        let sem = Arc::clone(&semaphore);
        let done_counter = Arc::clone(&completed);
        let progress_cb = on_progress.clone();
        let pl_name = playlist_name.clone();
        join_set.spawn(async move {
            let _permit = sem.acquire_owned().await.ok();
            let clean_title = strip_feature_tags(&sp_track.title);
            let primary_artist = sp_track.artists.first().map(String::as_str).unwrap_or("");
            let primary_query = if primary_artist.is_empty() {
                clean_title.clone()
            } else {
                format!("{clean_title} {primary_artist}")
            };

            let mut candidates = yt_client
                .search_tracks(&primary_query)
                .await
                .unwrap_or_default();

            if candidates.is_empty() && clean_title != sp_track.title {
                let fallback_query = if primary_artist.is_empty() {
                    sp_track.title.clone()
                } else {
                    format!("{} {primary_artist}", sp_track.title)
                };
                candidates = yt_client
                    .search_tracks(&fallback_query)
                    .await
                    .unwrap_or_default();
            }

            let ranked = rank_yt_candidates(&sp_track, candidates);
            let label = sp_track.display_label();
            let cur = done_counter.fetch_add(1, Ordering::Relaxed) + 1;
            emit_progress(
                &progress_cb,
                "matching",
                cur,
                total,
                Some(label.clone()),
                pl_name,
            );
            (idx, sp_track, label, ranked)
        });
    }

    let mut ordered: Vec<(usize, SpotifyTrackItem, String, Option<MatchedSpotifyItem>)> =
        Vec::new();
    let mut failed_tasks = 0usize;
    while let Some(res) = join_set.join_next().await {
        match res {
            Ok(item) => ordered.push(item),
            Err(join_err) => {
                failed_tasks += 1;
                tracing::warn!(error = %join_err, "Spotify track match task failed");
            }
        }
    }
    if failed_tasks > 0 {
        tracing::warn!(
            failed_tasks,
            playlist = %parsed.name,
            "some Spotify track match tasks were dropped"
        );
    }
    ordered.sort_by_key(|(idx, _, _, _)| *idx);

    let mut matched_tracks = Vec::new();
    let mut matched_items = Vec::new();
    let mut skipped_tracks = parsed.skipped_non_tracks;
    let mut skipped_items = parsed.skipped_items;
    for (_, sp, label, maybe_match) in ordered {
        match maybe_match {
            Some(item) => {
                matched_tracks.push(item.track.clone());
                matched_items.push(item);
            }
            None => {
                skipped_tracks.push(label);
                skipped_items.push(SpotifySkippedItem {
                    title: sp.title,
                    artists: sp.artists,
                    duration_secs: sp.duration_secs,
                    reason: "unmatched".to_string(),
                });
            }
        }
    }

    if matched_tracks.is_empty() {
        return Err(YtError::InvalidPlaylist(
            "Could not match any tracks from this Spotify source on YouTube Music".to_string(),
        ));
    }

    emit_progress(&on_progress, "saving", total, total, None, playlist_name);

    Ok(MatchedSpotifyPlaylist {
        kind: parsed.kind,
        source_id: if parsed.id.is_empty() {
            None
        } else {
            Some(parsed.id)
        },
        name: parsed.name,
        tracks: matched_tracks,
        matched_items,
        source_total: parsed.source_total,
        skipped_tracks,
        skipped_items,
        truncated_at_limit: parsed.truncated_at_limit,
    })
}

pub async fn import_spotify_target_with_progress(
    yt: &YouTubeClient,
    target: SpotifyTarget,
    on_progress: Option<SpotifyProgressCallback>,
) -> Result<MatchedSpotifyPlaylist> {
    emit_progress(&on_progress, "fetching", 0, 0, None, None);
    let http = build_spotify_http_client();
    let mut embed_url = format!(
        "https://open.spotify.com/embed/{}/{}",
        target.embed_segment(),
        target.id
    );
    let mut final_resp = None;
    for _ in 0..=MAX_SPOTIFY_REDIRECTS {
        let resp = http
            .get(&embed_url)
            .header("Accept-Language", "en-US,en;q=0.9")
            .send()
            .await
            .map_err(|e| YtError::InvalidPlaylist(format!("failed to fetch Spotify page: {e}")))?;
        if resp.status().is_redirection() {
            let Some(loc) = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
            else {
                final_resp = Some(resp);
                break;
            };
            let next_url = Url::parse(&embed_url)
                .and_then(|base| base.join(loc))
                .map_err(|e| {
                    YtError::InvalidPlaylist(format!("invalid Spotify embed redirect URL: {e}"))
                })?;
            if !is_allowed_spotify_redirect_url(next_url.as_str(), false) {
                return Err(YtError::InvalidPlaylist(
                    "Spotify page redirected to an untrusted host".to_string(),
                ));
            }
            embed_url = next_url.to_string();
            continue;
        }
        final_resp = Some(resp);
        break;
    }

    let resp = final_resp.ok_or_else(|| {
        YtError::InvalidPlaylist("Too many redirects fetching Spotify page".to_string())
    })?;

    if !resp.status().is_success() {
        return Err(YtError::InvalidPlaylist(format!(
            "Spotify returned HTTP {} for {} {}. Ensure playlists are public.",
            resp.status(),
            target.embed_segment(),
            target.id
        )));
    }

    let html = read_capped_text(resp, MAX_SPOTIFY_HTML_BYTES).await?;

    let parsed = parse_embed_html_for_kind(target.kind, &target.id, &html)?;
    match_parsed_spotify_items(yt, parsed, on_progress).await
}

pub async fn import_spotify_url_with_progress(
    yt: &YouTubeClient,
    input: &str,
    on_progress: Option<SpotifyProgressCallback>,
) -> Result<MatchedSpotifyPlaylist> {
    emit_progress(&on_progress, "fetching", 0, 0, None, None);
    let http = build_spotify_http_client();
    let target = resolve_spotify_target(&http, input).await?;
    import_spotify_target_with_progress(yt, target, on_progress).await
}

pub async fn import_spotify_csv_with_progress(
    yt: &YouTubeClient,
    csv_content: &str,
    playlist_name: Option<&str>,
    on_progress: Option<SpotifyProgressCallback>,
) -> Result<MatchedSpotifyPlaylist> {
    let parsed = parse_spotify_csv(csv_content, playlist_name)?;
    match_parsed_spotify_items(yt, parsed, on_progress).await
}

pub async fn import_spotify_playlist(
    yt: &YouTubeClient,
    input: &str,
) -> Result<MatchedSpotifyPlaylist> {
    import_spotify_url_with_progress(yt, input, None).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use tunify_core::ArtistRef;

    fn sample_track(
        id: &str,
        title: &str,
        artist: &str,
        duration_secs: u64,
        source: TrackSource,
    ) -> Track {
        Track {
            id: id.to_string(),
            title: title.to_string(),
            artists: vec![ArtistRef {
                id: None,
                name: artist.to_string(),
            }],
            album: None,
            duration_secs,
            thumbnail_url: None,
            source,
        }
    }

    #[test]
    fn parses_various_spotify_target_inputs() {
        assert_eq!(
            parse_spotify_target_sync(
                "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M?si=12345"
            )
            .unwrap(),
            SpotifyTarget {
                kind: SpotifyEntityKind::Playlist,
                id: "37i9dQZF1DXcBWIGoYBM5M".to_string()
            }
        );
        assert_eq!(
            parse_spotify_target_sync(
                "https://open.spotify.com/intl-en/album/4aawyAB9vmqN3uQ7FjRGTy"
            )
            .unwrap(),
            SpotifyTarget {
                kind: SpotifyEntityKind::Album,
                id: "4aawyAB9vmqN3uQ7FjRGTy".to_string()
            }
        );
        assert_eq!(
            parse_spotify_target_sync("https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT")
                .unwrap(),
            SpotifyTarget {
                kind: SpotifyEntityKind::Track,
                id: "4cOdK2wGLETKBW3PvgPWqT".to_string()
            }
        );
        assert_eq!(
            parse_spotify_target_sync("spotify:artist:06HL4z0CvFAxyc27GXpf02").unwrap(),
            SpotifyTarget {
                kind: SpotifyEntityKind::Artist,
                id: "06HL4z0CvFAxyc27GXpf02".to_string()
            }
        );
        assert!(parse_spotify_playlist_id_sync("https://open.spotify.com/track/123").is_err());
        assert!(parse_spotify_target_sync("https://youtube.com/playlist?list=PL123").is_err());
    }

    #[test]
    fn parses_spotify_embed_next_data_and_skips_episodes() {
        let html = r#"
        <html><head></head><body>
        <script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"state":{"data":{"entity":{"type":"playlist","name":"Late Night Drive","trackList":[{"title":"Midnight City","subtitle":"M83,\u00a0Anthony Gonzalez","duration":243000,"entityType":"track"},{"title":"Podcast Ep 1","subtitle":"Host","duration":1800000,"entityType":"episode"}]}}}}}}</script>
        </body></html>
        "#;

        let parsed = parse_embed_html("abc123", html).unwrap();
        assert_eq!(parsed.name, "Late Night Drive");
        assert_eq!(parsed.source_total, 2);
        assert!(!parsed.truncated_at_limit);
        assert_eq!(parsed.tracks.len(), 1);
        assert_eq!(parsed.tracks[0].title, "Midnight City");
        assert_eq!(parsed.tracks[0].artists, vec!["M83", "Anthony Gonzalez"]);
        assert_eq!(parsed.tracks[0].duration_secs, 243);
        assert_eq!(parsed.skipped_non_tracks.len(), 1);
        assert_eq!(parsed.skipped_items.len(), 1);
    }

    #[test]
    fn parses_album_track_and_artist_embeds() {
        let track_html = r#"<script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"state":{"data":{"entity":{"type":"track","name":"Never Gonna Give You Up","duration":213560,"artists":[{"name":"Rick Astley"}]}}}}}}</script>"#;
        let t = parse_embed_html_for_kind(SpotifyEntityKind::Track, "tr1", track_html).unwrap();
        assert_eq!(t.kind, SpotifyEntityKind::Track);
        assert_eq!(t.tracks.len(), 1);
        assert_eq!(t.tracks[0].artists, vec!["Rick Astley"]);
        assert_eq!(t.tracks[0].duration_secs, 214);

        let album_html = r#"<script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"state":{"data":{"entity":{"type":"album","name":"Global Warming","subtitle":"Pitbull","trackList":[{"title":"Intro","subtitle":"","duration":85400,"entityType":"track"}]}}}}}}</script>"#;
        let al = parse_embed_html_for_kind(SpotifyEntityKind::Album, "al1", album_html).unwrap();
        assert_eq!(al.kind, SpotifyEntityKind::Album);
        assert_eq!(al.tracks[0].artists, vec!["Pitbull"]);

        let artist_html = r#"<script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"state":{"data":{"entity":{"type":"artist","name":"Taylor Swift","subtitle":"Top tracks","trackList":[{"title":"Blank Space","subtitle":"Taylor Swift","duration":231000,"entityType":"track"}]}}}}}}</script>"#;
        let ar = parse_embed_html_for_kind(SpotifyEntityKind::Artist, "ar1", artist_html).unwrap();
        assert_eq!(ar.kind, SpotifyEntityKind::Artist);
        assert!(ar.name.contains("Top Tracks"));
        assert_eq!(ar.tracks.len(), 1);
    }

    #[test]
    fn parses_exportify_csv_with_quotes_bom_and_semicolon_artists() {
        let csv = "\u{feff}Track URI,Track Name,Artist Name(s),Album Name,Duration (ms)\r\n\
                   spotify:track:1,\"Hello, World\",\"Artist A; Artist B\",Album X,215400\r\n\
                   spotify:track:2,\"Quoted \"\"Song\"\"\",Solo Artist,Album Y,3:05\r\n";
        let parsed = parse_spotify_csv(csv, Some("My Export")).unwrap();
        assert_eq!(parsed.kind, SpotifyEntityKind::Csv);
        assert_eq!(parsed.name, "My Export");
        assert_eq!(parsed.tracks.len(), 2);
        assert_eq!(parsed.tracks[0].title, "Hello, World");
        assert_eq!(parsed.tracks[0].artists, vec!["Artist A", "Artist B"]);
        assert_eq!(parsed.tracks[0].duration_secs, 215);
        assert_eq!(parsed.tracks[1].title, "Quoted \"Song\"");
        assert_eq!(parsed.tracks[1].duration_secs, 185);
    }

    #[test]
    fn rejects_private_or_404_spotify_embed() {
        let html = r#"<script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"status":404,"title":"Page not found"}}}</script>"#;
        let err = parse_embed_html("missing", html).unwrap_err();
        assert!(err.to_string().contains("private") || err.to_string().contains("not found"));
    }

    #[test]
    fn ranks_exact_yt_music_track_and_keeps_alternatives() {
        let sp = SpotifyTrackItem {
            title: "VOGUE (feat. Tame Impala)".to_string(),
            artists: vec!["Don Toliver".to_string(), "Tame Impala".to_string()],
            duration_secs: 188,
        };
        let candidates = vec![
            sample_track(
                "1",
                "VOGUE (Slowed + Reverb)",
                "Random Edits",
                215,
                TrackSource::Youtube,
            ),
            sample_track(
                "2",
                "VOGUE (Acoustic Cover)",
                "Cover Artist",
                190,
                TrackSource::Youtube,
            ),
            sample_track("3", "VOGUE", "Don Toliver", 188, TrackSource::YtMusic),
            sample_track("4", "VOGUE", "Don Toliver", 192, TrackSource::Youtube),
        ];

        let ranked = rank_yt_candidates(&sp, candidates).unwrap();
        assert_eq!(ranked.track.id, "3");
        assert_eq!(ranked.confidence, MatchConfidence::High);
        assert!(!ranked.alternatives.is_empty());
        assert_eq!(ranked.alternatives[0].id, "4");
    }

    #[test]
    fn matches_unicode_titles() {
        let sp = SpotifyTrackItem {
            title: "夜に駆ける".to_string(),
            artists: vec!["YOASOBI".to_string()],
            duration_secs: 261,
        };
        let candidates = vec![sample_track(
            "jp1",
            "夜に駆ける",
            "YOASOBI",
            261,
            TrackSource::YtMusic,
        )];
        let ranked = rank_yt_candidates(&sp, candidates).unwrap();
        assert_eq!(ranked.track.id, "jp1");
        assert_eq!(ranked.confidence, MatchConfidence::High);
    }

    #[test]
    fn rejects_unrelated_candidates() {
        let sp = SpotifyTrackItem {
            title: "Very Specific Obscure Song".to_string(),
            artists: vec!["Unknown Indie Band".to_string()],
            duration_secs: 200,
        };
        let candidates = vec![sample_track(
            "1",
            "Totally Different Hit",
            "Pop Star",
            200,
            TrackSource::YtMusic,
        )];

        assert!(pick_best_yt_match(&sp, candidates).is_none());
    }

    #[test]
    fn validates_spotify_redirect_hosts() {
        assert!(is_allowed_spotify_redirect_url(
            "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M",
            false
        ));
        assert!(is_allowed_spotify_redirect_url(
            "https://spotify.link/abc123",
            true
        ));
        assert!(!is_allowed_spotify_redirect_url(
            "https://spotify.link/abc123",
            false
        ));
        assert!(!is_allowed_spotify_redirect_url(
            "http://open.spotify.com/playlist/abc",
            true
        ));
        assert!(!is_allowed_spotify_redirect_url(
            "https://evil.example.com/playlist/abc",
            true
        ));
        assert!(!is_allowed_spotify_redirect_url(
            "https://user:pass@open.spotify.com/playlist/abc",
            true
        ));
        assert!(!is_allowed_spotify_redirect_url(
            "https://open.spotify.com:8443/playlist/abc",
            true
        ));
    }

    #[test]
    fn exact_100_track_playlist_is_not_falsely_truncated() {
        let items: Vec<Value> = (0..100)
            .map(|i| {
                serde_json::json!({
                    "title": format!("Song {i}"),
                    "subtitle": "Artist",
                    "duration": 180000,
                    "entityType": "track"
                })
            })
            .collect();
        let next_data = serde_json::json!({
            "props": {
                "pageProps": {
                    "state": {
                        "data": {
                            "entity": {
                                "type": "playlist",
                                "name": "Exactly 100",
                                "trackList": items
                            }
                        }
                    }
                }
            }
        });
        let html =
            format!(r#"<script id="__NEXT_DATA__" type="application/json">{next_data}</script>"#);
        let parsed = parse_embed_html("exact100", &html).unwrap();
        assert_eq!(parsed.source_total, 100);
        assert!(!parsed.truncated_at_limit);

        let next_data_more = serde_json::json!({
            "props": {
                "pageProps": {
                    "state": {
                        "data": {
                            "entity": {
                                "type": "playlist",
                                "name": "Over 100",
                                "total": 150,
                                "trackList": items
                            }
                        }
                    }
                }
            }
        });
        let html_more = format!(
            r#"<script id="__NEXT_DATA__" type="application/json">{next_data_more}</script>"#
        );
        let parsed_more = parse_embed_html("over100", &html_more).unwrap();
        assert!(parsed_more.truncated_at_limit);
    }
}
