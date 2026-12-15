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
pub use spotify::MatchedSpotifyPlaylist;

const SPONSORBLOCK_API: &str = "https://sponsor.ajay.app/api/skipSegments";
const SEARCH_CACHE_TTL: Duration = Duration::from_secs(300);
const SEARCH_CACHE_MAX: usize = 128;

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
            .timeout(Duration::from_millis(1800))
            .pool_max_idle_per_host(8)
            .user_agent("Tunify/0.1")
            .build()
            .expect("reqwest client build failed");
        Ok(Self {
            rp,
            http,
            search_cache: Arc::new(RwLock::new(HashMap::new())),
            suggestion_cache: Arc::new(RwLock::new(HashMap::new())),
            home_cache: Arc::new(RwLock::new(None)),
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
            if guard.len() >= SEARCH_CACHE_MAX {
                guard.clear();
            }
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
            if guard.len() >= SEARCH_CACHE_MAX {
                guard.clear();
            }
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

    pub async fn resolve_audio_stream(
        &self,
        video_id: &str,
        quality: AudioQuality,
        sponsorblock_enabled: bool,
    ) -> Result<ResolvedAudioStream> {
        let sb_future = async {
            if sponsorblock_enabled {
                self.fetch_sponsorblock_segments(video_id).await
            } else {
                Vec::new()
            }
        };

        let player_future = async {
            let preferred_clients = [ClientType::Ios, ClientType::Android, ClientType::Desktop];
            match self
                .rp
                .query()
                .player_from_clients(video_id, &preferred_clients)
                .await
            {
                Ok(p) => Ok(p),
                Err(_) => self.rp.query().player(video_id).await,
            }
        };

        let (player_res, sponsorblock_segments) = tokio::join!(player_future, sb_future);
        let player = player_res?;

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
            AudioCodec::Unknown => stream.mime.clone(),
            _ => stream.mime.clone(),
        };

        let format = match stream.format {
            AudioFormat::M4a => "m4a".to_string(),
            AudioFormat::Webm => "webm".to_string(),
            _ => "audio".to_string(),
        };

        Ok(ResolvedAudioStream {
            video_id: video_id.to_string(),
            stream_url: stream.url.clone(),
            codec,
            format,
            bitrate_kbps: (stream.average_bitrate.max(stream.bitrate)) / 1000,
            source_host,
            loudness_db: stream.loudness_db,
            sponsorblock_segments,
        })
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

        entries
            .into_iter()
            .filter_map(|e| {
                let start = e.segment[0];
                let end = e.segment[1];
                if end > start && start >= 0.0 {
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
}
