use std::sync::Arc;
use std::time::Duration;

use reqwest::Client;
use serde_json::Value;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tunify_core::{Track, TrackSource};
use url::Url;

use crate::{Result, YouTubeClient, YtError};

const SPOTIFY_EMBED_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const SPOTIFY_EMBED_LIMIT: usize = 100;
const MATCH_CONCURRENCY: usize = 4;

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
    pub id: String,
    pub name: String,
    pub tracks: Vec<SpotifyTrackItem>,
    pub skipped_non_tracks: Vec<String>,
    pub source_total: usize,
    pub truncated_at_limit: bool,
}

#[derive(Debug, Clone)]
pub struct MatchedSpotifyPlaylist {
    pub name: String,
    pub tracks: Vec<Track>,
    pub source_total: usize,
    pub skipped_tracks: Vec<String>,
    pub truncated_at_limit: bool,
}

pub fn build_spotify_http_client() -> Client {
    Client::builder()
        .timeout(Duration::from_secs(12))
        .pool_max_idle_per_host(4)
        .user_agent(SPOTIFY_EMBED_USER_AGENT)
        .build()
        .expect("spotify reqwest client build failed")
}

fn is_valid_spotify_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

pub fn parse_spotify_playlist_id_sync(input: &str) -> Result<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(YtError::InvalidPlaylist(
            "Spotify playlist URL or ID cannot be empty".to_string(),
        ));
    }

    if let Some(rest) = trimmed.strip_prefix("spotify:playlist:") {
        let id = rest.split(':').next().unwrap_or("").trim();
        if is_valid_spotify_id(id) {
            return Ok(id.to_string());
        }
        return Err(YtError::InvalidPlaylist(
            "Invalid spotify:playlist URI".to_string(),
        ));
    }

    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        let parsed = Url::parse(trimmed)
            .map_err(|e| YtError::InvalidPlaylist(format!("invalid Spotify URL: {e}")))?;
        let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
        if host != "open.spotify.com" && host != "play.spotify.com" {
            return Err(YtError::InvalidPlaylist(format!(
                "Unsupported Spotify host '{host}'. Paste an open.spotify.com/playlist/... link."
            )));
        }

        let segments: Vec<&str> = parsed
            .path_segments()
            .map(|s| s.filter(|seg| !seg.is_empty()).collect())
            .unwrap_or_default();

        if let Some(pos) = segments.iter().position(|&s| s == "playlist") {
            if let Some(&id) = segments.get(pos + 1) {
                if is_valid_spotify_id(id) {
                    return Ok(id.to_string());
                }
            }
            return Err(YtError::InvalidPlaylist(
                "Missing or invalid Spotify playlist ID in URL".to_string(),
            ));
        }

        return Err(YtError::InvalidPlaylist(
            "Only Spotify playlist URLs are supported (tracks, albums, and artists are not playlists)"
                .to_string(),
        ));
    }

    if trimmed.len() >= 15 && is_valid_spotify_id(trimmed) {
        return Ok(trimmed.to_string());
    }

    Err(YtError::InvalidPlaylist(
        "Unrecognized Spotify playlist link. Expected https://open.spotify.com/playlist/..."
            .to_string(),
    ))
}

async fn resolve_playlist_id(http: &Client, input: &str) -> Result<String> {
    let trimmed = input.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        if let Ok(parsed) = Url::parse(trimmed) {
            let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
            if host == "spotify.link" || host == "spoti.fi" {
                let resp = http.get(trimmed).send().await.map_err(|e| {
                    YtError::InvalidPlaylist(format!("failed to resolve Spotify short link: {e}"))
                })?;
                let final_url = resp.url().to_string();
                return parse_spotify_playlist_id_sync(&final_url);
            }
        }
    }
    parse_spotify_playlist_id_sync(trimmed)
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

pub fn parse_embed_html(playlist_id: &str, html: &str) -> Result<ParsedSpotifyPlaylist> {
    let raw_json = extract_next_data_json(html).ok_or_else(|| {
        YtError::InvalidPlaylist(
            "Could not parse Spotify playlist page (missing metadata payload)".to_string(),
        )
    })?;

    let root: Value = serde_json::from_str(raw_json).map_err(|e| {
        YtError::InvalidPlaylist(format!("invalid Spotify playlist JSON payload: {e}"))
    })?;

    let page_props = root
        .pointer("/props/pageProps")
        .ok_or_else(|| YtError::InvalidPlaylist("missing Spotify pageProps".to_string()))?;

    if let Some(status) = page_props.get("status").and_then(Value::as_u64) {
        if status >= 400 {
            return Err(YtError::InvalidPlaylist(
                "Spotify playlist was not found or is private. Make sure the playlist is set to Public."
                    .to_string(),
            ));
        }
    }

    let entity = page_props
        .pointer("/state/data/entity")
        .ok_or_else(|| {
            YtError::InvalidPlaylist(
                "Spotify playlist metadata unavailable. Private playlists and Liked Songs cannot be imported."
                    .to_string(),
            )
        })?;

    if let Some(entity_type) = entity.get("type").and_then(Value::as_str) {
        if entity_type != "playlist" {
            return Err(YtError::InvalidPlaylist(format!(
                "Expected a Spotify playlist, got '{entity_type}'"
            )));
        }
    }

    let name = entity
        .get("name")
        .and_then(Value::as_str)
        .or_else(|| entity.get("title").and_then(Value::as_str))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Spotify Playlist")
        .to_string();

    let raw_list = entity
        .get("trackList")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            YtError::InvalidPlaylist("Spotify playlist does not contain a track list".to_string())
        })?;

    if raw_list.is_empty() {
        return Err(YtError::InvalidPlaylist(
            "This Spotify playlist is empty or unavailable".to_string(),
        ));
    }

    let source_total = raw_list.len();
    let truncated_at_limit = source_total >= SPOTIFY_EMBED_LIMIT;
    let mut tracks = Vec::with_capacity(source_total);
    let mut skipped_non_tracks = Vec::new();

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
            skipped_non_tracks.push(format!("{title} ({entity_type}, unsupported)"));
            continue;
        }

        let subtitle = item
            .get("subtitle")
            .and_then(Value::as_str)
            .unwrap_or("")
            .replace('\u{00a0}', " ");
        let artists: Vec<String> = subtitle
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect();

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
            "No playable tracks were found in this Spotify playlist".to_string(),
        ));
    }

    Ok(ParsedSpotifyPlaylist {
        id: playlist_id.to_string(),
        name,
        tracks,
        skipped_non_tracks,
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
            let lower = inside.to_ascii_lowercase();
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
    let lower = text.to_ascii_lowercase();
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

pub fn pick_best_yt_match(sp: &SpotifyTrackItem, candidates: Vec<Track>) -> Option<Track> {
    candidates
        .into_iter()
        .map(|cand| {
            let score = score_yt_candidate(sp, &cand);
            (score, cand)
        })
        .filter(|(score, _)| *score > 15)
        .max_by_key(|(score, _)| *score)
        .map(|(_, cand)| cand)
}

pub async fn import_spotify_playlist(
    yt: &YouTubeClient,
    input: &str,
) -> Result<MatchedSpotifyPlaylist> {
    let http = build_spotify_http_client();
    let playlist_id = resolve_playlist_id(&http, input).await?;
    let embed_url = format!("https://open.spotify.com/embed/playlist/{playlist_id}");

    let resp = http
        .get(&embed_url)
        .header("Accept-Language", "en-US,en;q=0.9")
        .send()
        .await
        .map_err(|e| {
            YtError::InvalidPlaylist(format!("failed to fetch Spotify playlist page: {e}"))
        })?;

    if !resp.status().is_success() {
        return Err(YtError::InvalidPlaylist(format!(
            "Spotify returned HTTP {} for playlist {playlist_id}. Ensure the playlist is public.",
            resp.status()
        )));
    }

    let html = resp.text().await.map_err(|e| {
        YtError::InvalidPlaylist(format!("failed to read Spotify playlist response: {e}"))
    })?;

    let parsed = parse_embed_html(&playlist_id, &html)?;
    let semaphore = Arc::new(Semaphore::new(MATCH_CONCURRENCY));
    let mut join_set = JoinSet::new();

    for (idx, sp_track) in parsed.tracks.into_iter().enumerate() {
        let yt_client = yt.clone();
        let sem = Arc::clone(&semaphore);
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

            let best = pick_best_yt_match(&sp_track, candidates);
            (idx, sp_track.display_label(), best)
        });
    }

    let mut ordered: Vec<(usize, String, Option<Track>)> = Vec::new();
    while let Some(res) = join_set.join_next().await {
        if let Ok(item) = res {
            ordered.push(item);
        }
    }
    ordered.sort_by_key(|(idx, _, _)| *idx);

    let mut matched_tracks = Vec::new();
    let mut skipped_tracks = parsed.skipped_non_tracks;
    for (_, label, maybe_track) in ordered {
        match maybe_track {
            Some(track) => matched_tracks.push(track),
            None => skipped_tracks.push(label),
        }
    }

    if matched_tracks.is_empty() {
        return Err(YtError::InvalidPlaylist(
            "Could not match any tracks from this Spotify playlist on YouTube Music".to_string(),
        ));
    }

    Ok(MatchedSpotifyPlaylist {
        name: parsed.name,
        tracks: matched_tracks,
        source_total: parsed.source_total,
        skipped_tracks,
        truncated_at_limit: parsed.truncated_at_limit,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tunify_core::ArtistRef;

    fn sample_track(id: &str, title: &str, artist: &str, duration_secs: u64, source: TrackSource) -> Track {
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
    fn parses_various_spotify_playlist_inputs() {
        assert_eq!(
            parse_spotify_playlist_id_sync(
                "https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M?si=12345"
            )
            .unwrap(),
            "37i9dQZF1DXcBWIGoYBM5M"
        );
        assert_eq!(
            parse_spotify_playlist_id_sync(
                "https://open.spotify.com/intl-en/playlist/37i9dQZF1DXcBWIGoYBM5M"
            )
            .unwrap(),
            "37i9dQZF1DXcBWIGoYBM5M"
        );
        assert_eq!(
            parse_spotify_playlist_id_sync(
                "https://open.spotify.com/embed/playlist/37i9dQZF1DXcBWIGoYBM5M"
            )
            .unwrap(),
            "37i9dQZF1DXcBWIGoYBM5M"
        );
        assert_eq!(
            parse_spotify_playlist_id_sync("spotify:playlist:37i9dQZF1DXcBWIGoYBM5M").unwrap(),
            "37i9dQZF1DXcBWIGoYBM5M"
        );
        assert!(parse_spotify_playlist_id_sync("https://open.spotify.com/track/123").is_err());
        assert!(parse_spotify_playlist_id_sync("https://youtube.com/playlist?list=PL123").is_err());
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
    }

    #[test]
    fn rejects_private_or_404_spotify_embed() {
        let html = r#"<script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"status":404,"title":"Page not found"}}}</script>"#;
        let err = parse_embed_html("missing", html).unwrap_err();
        assert!(err.to_string().contains("private") || err.to_string().contains("not found"));
    }

    #[test]
    fn picks_exact_yt_music_track_over_slowed_or_cover() {
        let sp = SpotifyTrackItem {
            title: "VOGUE (feat. Tame Impala)".to_string(),
            artists: vec!["Don Toliver".to_string(), "Tame Impala".to_string()],
            duration_secs: 188,
        };
        let candidates = vec![
            sample_track("1", "VOGUE (Slowed + Reverb)", "Random Edits", 215, TrackSource::Youtube),
            sample_track("2", "VOGUE (Acoustic Cover)", "Cover Artist", 190, TrackSource::Youtube),
            sample_track("3", "VOGUE", "Don Toliver", 188, TrackSource::YtMusic),
        ];

        let best = pick_best_yt_match(&sp, candidates).unwrap();
        assert_eq!(best.id, "3");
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
}
