use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use reqwest::Client;
use rustypipe::client::{ClientType, RustyPipe};
use rustypipe::model::{
    AlbumId, ArtistId, AudioCodec, AudioFormat, AudioStream, MusicItem, Thumbnail, TrackItem,
    UrlTarget, VideoItem,
};
use serde::Deserialize;
use thiserror::Error;
use tokio::sync::RwLock;
use tunify_core::{
    AlbumRef, ArtistRef, AudioQuality, SearchSuggestions, SponsorSegment, Track, TrackSource,
};
use url::Url;

pub mod spotify;
pub use spotify::{MatchedSpotifyPlaylist, SpotifyProgressCallback, SpotifyTarget};

const SPONSORBLOCK_API: &str = "https://sponsor.ajay.app/api/skipSegments";
const SEARCH_CACHE_TTL: Duration = Duration::from_secs(300);
const SEARCH_CACHE_MAX: usize = 128;
const STREAM_CACHE_TTL: Duration = Duration::from_secs(240);
const STREAM_CACHE_MAX: usize = 32;

#[derive(Debug, Error)]
pub enum YtError {
    #[error("YouTube extraction error: {0}")]
    RustyPipe(#[from] rustypipe::error::Error),

    #[error("no playable non-DRM audio stream found for {0}")]
    NoPlayableStream(String),

    #[error("invalid playlist URL or ID: {0}")]
    InvalidPlaylist(String),
}

pub type Result<T> = std::result::Result<T, YtError>;

#[derive(Debug, Clone)]
pub struct ResolvedAudioStream {
    pub video_id: String,
    pub stream_url: String,
    pub codec: String,
    pub format: String,
    pub bitrate_kbps: u32,
    pub source_host: String,
    pub user_agent: Option<String>,
    pub loudness_db: Option<f32>,
    pub sponsorblock_segments: Vec<SponsorSegment>,
}

#[derive(Debug, Deserialize)]
struct SponsorBlockEntry {
    segment: [f64; 2],
    category: String,
}

#[derive(Clone)]
pub struct YouTubeClient {
    rp: RustyPipe,
    http: Client,
    search_cache: Arc<RwLock<HashMap<String, (Instant, Vec<Track>)>>>,
    suggestion_cache: Arc<RwLock<HashMap<String, (Instant, SearchSuggestions)>>>,
    home_cache: Arc<RwLock<Option<(Instant, Vec<Track>)>>>,
    stream_cache: Arc<RwLock<HashMap<String, (Instant, ResolvedAudioStream)>>>,
}

fn evict_oldest_half<V>(map: &mut HashMap<String, (Instant, V)>, max_len: usize) {
    if map.len() < max_len {
        return;
    }
    let to_remove = (map.len() / 2).max(1);
    let mut keys_by_age: Vec<(Instant, String)> =
        map.iter().map(|(k, (at, _))| (*at, k.clone())).collect();
    keys_by_age.sort_by_key(|(at, _)| *at);
    for (_, key) in keys_by_age.into_iter().take(to_remove) {
        map.remove(&key);
    }
}

fn stream_cache_key(video_id: &str, quality: AudioQuality, sponsorblock_enabled: bool) -> String {
    format!("{video_id}:{quality:?}:{sponsorblock_enabled}")
}

fn filter_sponsorblock_segments(entries: Vec<SponsorBlockEntry>) -> Vec<SponsorSegment> {
    entries
        .into_iter()
        .filter_map(|e| {
            let start = e.segment[0];
            let end = e.segment[1];
            if start.is_finite() && end.is_finite() && end > start && start >= 0.0 {
                Some(SponsorSegment {
                    start_secs: start,
                    end_secs: end,
                    category: e.category,
                })
            } else {
                None
            }
        })
        .collect()
}

impl YouTubeClient {
    pub fn new(storage_dir: Option<&Path>) -> Result<Self> {
        let mut builder = RustyPipe::builder().no_reporter();
        if let Some(dir) = storage_dir {
            std::fs::create_dir_all(dir).ok();
            builder = builder.storage_dir(dir);
        } else {
            builder = builder.no_storage();
        }
        let rp = builder.build()?;
        let http = Client::builder()
            .timeout(Duration::from_millis(1600))
            .pool_max_idle_per_host(12)
            .tcp_nodelay(true)
            .user_agent("Tunify/1.5")
            .build()
            .expect("reqwest client build failed");
        Ok(Self {
            rp,
            http,
            search_cache: Arc::new(RwLock::new(HashMap::new())),
            suggestion_cache: Arc::new(RwLock::new(HashMap::new())),
            home_cache: Arc::new(RwLock::new(None)),
            stream_cache: Arc::new(RwLock::new(HashMap::new())),
        })
    }

    pub async fn search_tracks(&self, query: &str) -> Result<Vec<Track>> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let cache_key = trimmed.to_ascii_lowercase();
        {
            let guard = self.search_cache.read().await;
            if let Some((at, tracks)) = guard.get(&cache_key) {
                if at.elapsed() < SEARCH_CACHE_TTL {
                    return Ok(tracks.clone());
                }
            }
        }

        let res = self.rp.query().music_search_tracks(trimmed).await?;
        let mut tracks: Vec<Track> =
            dedupe_tracks(res.items.items.into_iter().map(track_from_ytm).collect());
        if tracks.is_empty() {
            let vid_res = self.rp.query().music_search_videos(trimmed).await?;
            tracks = dedupe_tracks(
                vid_res
                    .items
                    .items
                    .into_iter()
                    .map(track_from_ytm)
                    .collect(),
            );
        }

        {
            let mut guard = self.search_cache.write().await;
            evict_oldest_half(&mut guard, SEARCH_CACHE_MAX);
            guard.insert(cache_key, (Instant::now(), tracks.clone()));
        }
        Ok(tracks)
    }

    pub async fn search_suggestions(&self, query: &str) -> Result<SearchSuggestions> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(SearchSuggestions {
                terms: Vec::new(),
                tracks: Vec::new(),
            });
        }
        let cache_key = trimmed.to_ascii_lowercase();
        {
            let guard = self.suggestion_cache.read().await;
            if let Some((at, sug)) = guard.get(&cache_key) {
                if at.elapsed() < SEARCH_CACHE_TTL {
                    return Ok(sug.clone());
                }
            }
        }

        let res = self.rp.query().music_search_suggestion(trimmed).await?;
        let tracks = dedupe_tracks(
            res.items
                .into_iter()
                .filter_map(|item| match item {
                    MusicItem::Track(t) => Some(track_from_ytm(t)),
                    _ => None,
                })
                .collect(),
        );
        let sug = SearchSuggestions {
            terms: res.terms,
            tracks,
        };

        {
            let mut guard = self.suggestion_cache.write().await;
            evict_oldest_half(&mut guard, SEARCH_CACHE_MAX);
            guard.insert(cache_key, (Instant::now(), sug.clone()));
        }
        Ok(sug)
    }

    pub async fn home_charts(&self) -> Result<Vec<Track>> {
        {
            let guard = self.home_cache.read().await;
            if let Some((at, tracks)) = guard.as_ref() {
                if at.elapsed() < SEARCH_CACHE_TTL {
                    return Ok(tracks.clone());
                }
            }
        }
        let charts = self.rp.query().music_charts(None).await?;
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for item in charts
            .trending_tracks
            .into_iter()
            .chain(charts.top_tracks.into_iter())
        {
            if seen.insert(item.id.clone()) {
                out.push(track_from_ytm(item));
            }
        }
        *self.home_cache.write().await = Some((Instant::now(), out.clone()));
        Ok(out)
    }

    pub async fn track_radio(&self, video_id: &str) -> Result<Vec<Track>> {
        let paginator = self.rp.query().music_radio_track(video_id).await?;
        Ok(dedupe_tracks(
            paginator.items.into_iter().map(track_from_ytm).collect(),
        ))
    }

    pub async fn import_playlist(&self, input: &str) -> Result<(String, Vec<Track>)> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(YtError::InvalidPlaylist("empty input".to_string()));
        }

        let playlist_id = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            match self.rp.query().resolve_url(trimmed, false).await? {
                UrlTarget::Playlist { id } => id,
                UrlTarget::Album { id } => id,
                other => {
                    return Err(YtError::InvalidPlaylist(format!(
                        "URL resolved to {other}, expected a playlist"
                    )));
                }
            }
        } else {
            trimmed.to_string()
        };

        match self.rp.query().music_playlist(&playlist_id).await {
            Ok(pl) => {
                let tracks =
                    dedupe_tracks(pl.tracks.items.into_iter().map(track_from_ytm).collect());
                Ok((pl.name, tracks))
            }
            Err(_) => {
                let pl = self.rp.query().playlist(&playlist_id).await?;
                let tracks =
                    dedupe_tracks(pl.videos.items.into_iter().map(track_from_video).collect());
                Ok((pl.name, tracks))
            }
        }
    }

    pub async fn import_spotify_playlist(&self, input: &str) -> Result<MatchedSpotifyPlaylist> {
        spotify::import_spotify_playlist(self, input).await
    }

    pub async fn import_spotify_url_with_progress(
        &self,
        input: &str,
        on_progress: Option<SpotifyProgressCallback>,
    ) -> Result<MatchedSpotifyPlaylist> {
        spotify::import_spotify_url_with_progress(self, input, on_progress).await
    }

    pub async fn import_spotify_target_with_progress(
        &self,
        target: SpotifyTarget,
        on_progress: Option<SpotifyProgressCallback>,
    ) -> Result<MatchedSpotifyPlaylist> {
        spotify::import_spotify_target_with_progress(self, target, on_progress).await
    }

    pub async fn import_spotify_csv_with_progress(
        &self,
        csv_content: &str,
        playlist_name: Option<&str>,
        on_progress: Option<SpotifyProgressCallback>,
    ) -> Result<MatchedSpotifyPlaylist> {
        spotify::import_spotify_csv_with_progress(self, csv_content, playlist_name, on_progress)
            .await
    }

    pub async fn resolve_audio_stream(
        &self,
        video_id: &str,
        quality: AudioQuality,
        sponsorblock_enabled: bool,
    ) -> Result<ResolvedAudioStream> {
        let cache_key = stream_cache_key(video_id, quality, sponsorblock_enabled);
        {
            let guard = self.stream_cache.read().await;
            if let Some((at, cached)) = guard.get(&cache_key) {
                if at.elapsed() < STREAM_CACHE_TTL {
                    return Ok(cached.clone());
                }
            }
        }

        let sb_future = async {
            if sponsorblock_enabled {
                tokio::time::timeout(
                    Duration::from_millis(750),
                    self.fetch_sponsorblock_segments(video_id),
                )
                .await
                .unwrap_or_default()
            } else {
                Vec::new()
            }
        };

        let player_future = async {
            let clients = [
                ClientType::Ios,
                ClientType::Tv,
                ClientType::Desktop,
                ClientType::Android,
            ];
            let mut set = tokio::task::JoinSet::new();
            for client in clients {
                let rp = self.rp.clone();
                let http = self.http.clone();
                let vid = video_id.to_string();
                set.spawn(async move {
                    match rp.query().player_from_client(&vid, client).await {
                        Ok(p) => {
                            let ua = rp.query().user_agent(client).into_owned();
                            if let Some(stream) = select_best_stream(&p.audio_streams, quality) {
                                if Self::probe_stream_range_with_client(&http, &stream.url, &ua).await {
                                    return Ok((p, Some(ua)));
                                }
                                tracing::warn!(video_id = %vid, ?client, "resolved stream failed range probe");
                                Err(YtError::NoPlayableStream(vid))
                            } else {
                                tracing::debug!(video_id = %vid, ?client, "player returned no audio streams");
                                Err(YtError::NoPlayableStream(vid))
                            }
                        }
                        Err(err) => {
                            tracing::warn!(video_id = %vid, ?client, error = %err, "player_from_client failed");
                            Err(YtError::RustyPipe(err))
                        }
                    }
                });
            }

            let mut last_err: Option<YtError> = None;
            while let Some(res) = set.join_next().await {
                match res {
                    Ok(Ok(winner)) => {
                        set.abort_all();
                        return Ok(winner);
                    }
                    Ok(Err(err)) => last_err = Some(err),
                    Err(join_err) => {
                        tracing::debug!(error = %join_err, "client race task failed");
                    }
                }
            }

            if let Ok(p) = self.rp.query().player(video_id).await {
                if let Some(stream) = select_best_stream(&p.audio_streams, quality) {
                    if Self::probe_stream_range_with_client(&self.http, &stream.url, "Tunify/1.5")
                        .await
                    {
                        return Ok((p, None));
                    }
                }
            }
            Err(last_err.unwrap_or_else(|| YtError::NoPlayableStream(video_id.to_string())))
        };

        let (player_res, sponsorblock_segments) = tokio::join!(player_future, sb_future);
        let (player, user_agent) = player_res?;

        let stream = select_best_stream(&player.audio_streams, quality)
            .ok_or_else(|| YtError::NoPlayableStream(video_id.to_string()))?;

        let source_host = Url::parse(&stream.url)
            .ok()
            .and_then(|u| u.host_str().map(ToString::to_string))
            .unwrap_or_else(|| "googlevideo.com".to_string());

        let codec = match stream.codec {
            AudioCodec::Mp4a => "aac".to_string(),
            AudioCodec::Opus => "opus".to_string(),
            AudioCodec::Ac3 => "ac-3".to_string(),
            AudioCodec::Ec3 => "ec-3".to_string(),
            _ => stream.mime.clone(),
        };

        let format = match stream.format {
            AudioFormat::M4a => "m4a".to_string(),
            AudioFormat::Webm => "webm".to_string(),
            _ => "audio".to_string(),
        };

        let resolved = ResolvedAudioStream {
            video_id: video_id.to_string(),
            stream_url: stream.url.clone(),
            codec,
            format,
            bitrate_kbps: (stream.average_bitrate.max(stream.bitrate)) / 1000,
            source_host,
            user_agent,
            loudness_db: stream.loudness_db,
            sponsorblock_segments,
        };

        {
            let mut guard = self.stream_cache.write().await;
            if guard.len() >= STREAM_CACHE_MAX {
                if let Some(oldest_key) = guard
                    .iter()
                    .min_by_key(|(_, (at, _))| *at)
                    .map(|(k, _)| k.clone())
                {
                    guard.remove(&oldest_key);
                }
            }
            guard.insert(cache_key, (Instant::now(), resolved.clone()));
        }

        Ok(resolved)
    }

    async fn probe_stream_range_with_client(
        http: &Client,
        stream_url: &str,
        user_agent: &str,
    ) -> bool {
        let resp = match http
            .get(stream_url)
            .header(reqwest::header::USER_AGENT, user_agent)
            .header(reqwest::header::RANGE, "bytes=0-511")
            .timeout(Duration::from_millis(1500))
            .send()
            .await
        {
            Ok(r) => r,
            Err(_) => return false,
        };
        let ct = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        resp.status().is_success() && !ct.contains("text/") && !ct.contains("mpegurl")
    }

    pub async fn fetch_sponsorblock_segments(&self, video_id: &str) -> Vec<SponsorSegment> {
        let categories = r#"["sponsor","intro","outro","selfpromo","music_offtopic"]"#;
        let resp = match self
            .http
            .get(SPONSORBLOCK_API)
            .query(&[("videoID", video_id), ("categories", categories)])
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => r,
            _ => return Vec::new(),
        };

        let entries: Vec<SponsorBlockEntry> = match resp.json().await {
            Ok(v) => v,
            Err(_) => return Vec::new(),
        };

        filter_sponsorblock_segments(entries)
    }
}

pub fn select_best_stream(streams: &[AudioStream], quality: AudioQuality) -> Option<&AudioStream> {
    let playable: Vec<&AudioStream> = streams
        .iter()
        .filter(|s| s.drm_track_type.is_none() && !s.url.is_empty())
        .collect();
    if playable.is_empty() {
        return None;
    }

    let m4a: Vec<&AudioStream> = playable
        .iter()
        .copied()
        .filter(|s| s.format == AudioFormat::M4a || s.codec == AudioCodec::Mp4a)
        .collect();
    let pool = if m4a.is_empty() { &playable } else { &m4a };

    match quality {
        AudioQuality::High => pool.iter().copied().max_by_key(|s| s.bitrate),
        AudioQuality::Medium => pool
            .iter()
            .copied()
            .min_by_key(|s| s.bitrate.abs_diff(128_000)),
        AudioQuality::Low => pool.iter().copied().min_by_key(|s| s.bitrate),
    }
}

fn dedupe_tracks(tracks: Vec<Track>) -> Vec<Track> {
    let mut seen = HashSet::with_capacity(tracks.len());
    tracks
        .into_iter()
        .filter(|t| seen.insert(t.id.clone()))
        .collect()
}

fn best_thumbnail(thumbs: &[Thumbnail]) -> Option<String> {
    thumbs
        .iter()
        .max_by_key(|t| t.width * t.height)
        .map(|t| t.url.clone())
}

fn track_from_ytm(item: TrackItem) -> Track {
    let artists = item
        .artists
        .into_iter()
        .map(|ArtistId { id, name, .. }| ArtistRef { id, name })
        .collect();
    let album = item.album.map(|AlbumId { id, name, .. }| AlbumRef {
        id: Some(id),
        title: name,
    });
    Track {
        id: item.id,
        title: item.name,
        artists,
        album,
        duration_secs: u64::from(item.duration.unwrap_or(0)),
        thumbnail_url: best_thumbnail(&item.cover),
        source: TrackSource::YtMusic,
    }
}

fn track_from_video(item: VideoItem) -> Track {
    let artists = item
        .channel
        .map(|ch| {
            vec![ArtistRef {
                id: Some(ch.id),
                name: ch.name,
            }]
        })
        .unwrap_or_default();
    Track {
        id: item.id,
        title: item.name,
        artists,
        album: None,
        duration_secs: u64::from(item.duration.unwrap_or(0)),
        thumbnail_url: best_thumbnail(&item.thumbnail),
        source: TrackSource::Youtube,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream_with(bitrate: u32, format: AudioFormat, codec: AudioCodec) -> AudioStream {
        serde_json::from_value(serde_json::json!({
            "url": format!("https://rr1.googlevideo.com/videoplayback?b={bitrate}"),
            "itag": 140,
            "bitrate": bitrate,
            "average_bitrate": bitrate,
            "size": 1000,
            "index_range": null,
            "init_range": null,
            "duration_ms": 180000,
            "mime": "audio/mp4",
            "format": format,
            "codec": codec,
            "channels": 2,
            "loudness_db": -2.5,
            "track": null,
            "drm_track_type": null,
            "drm_systems": []
        }))
        .expect("AudioStream deserialization")
    }

    #[test]
    fn prefers_m4a_and_matches_quality_tier() {
        let streams = vec![
            stream_with(160_000, AudioFormat::Webm, AudioCodec::Opus),
            stream_with(64_000, AudioFormat::M4a, AudioCodec::Mp4a),
            stream_with(128_000, AudioFormat::M4a, AudioCodec::Mp4a),
            stream_with(256_000, AudioFormat::M4a, AudioCodec::Mp4a),
        ];

        assert_eq!(
            select_best_stream(&streams, AudioQuality::High)
                .unwrap()
                .bitrate,
            256_000
        );
        assert_eq!(
            select_best_stream(&streams, AudioQuality::Medium)
                .unwrap()
                .bitrate,
            128_000
        );
        assert_eq!(
            select_best_stream(&streams, AudioQuality::Low)
                .unwrap()
                .bitrate,
            64_000
        );
    }

    #[test]
    fn stream_cache_key_includes_sponsorblock_flag() {
        let on = stream_cache_key("abc", AudioQuality::High, true);
        let off = stream_cache_key("abc", AudioQuality::High, false);
        assert_ne!(on, off);
        assert_eq!(on, "abc:High:true");
        assert_eq!(off, "abc:High:false");
    }

    #[test]
    fn evict_oldest_half_keeps_newest_entries() {
        let base = Instant::now();
        let mut map = HashMap::new();
        for i in 0..4u64 {
            map.insert(format!("k{i}"), (base + Duration::from_secs(i), i));
        }
        evict_oldest_half(&mut map, 4);
        assert_eq!(map.len(), 2);
        assert!(!map.contains_key("k0"));
        assert!(!map.contains_key("k1"));
        assert!(map.contains_key("k2"));
        assert!(map.contains_key("k3"));
    }

    #[test]
    fn sponsorblock_filters_non_finite_and_invalid_segments() {
        let entries = vec![
            SponsorBlockEntry {
                segment: [f64::NAN, 10.0],
                category: "intro".into(),
            },
            SponsorBlockEntry {
                segment: [2.0, f64::INFINITY],
                category: "outro".into(),
            },
            SponsorBlockEntry {
                segment: [-1.0, 5.0],
                category: "sponsor".into(),
            },
            SponsorBlockEntry {
                segment: [10.0, 5.0],
                category: "selfpromo".into(),
            },
            SponsorBlockEntry {
                segment: [5.0, 12.5],
                category: "intro".into(),
            },
        ];
        let kept = filter_sponsorblock_segments(entries);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].start_secs, 5.0);
        assert_eq!(kept[0].end_secs, 12.5);
    }
}
