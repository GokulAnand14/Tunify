use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

use crate::error::{CoreError, Result};
use crate::models::{
    AppSettings, AudioQuality, DEFAULT_AI_ENDPOINT, DEFAULT_AI_MODEL, LibraryExport, LyricsResult,
    LyricsSource, PersistedPlaybackSession, Playlist, PlaylistDetail, Track,
};

const SETTING_AI_ENABLED: &str = "ai_enabled";
const SETTING_NVIDIA_API_KEY: &str = "nvidia_api_key";
const SETTING_AI_MODEL: &str = "ai_model";
const SETTING_AI_ENDPOINT: &str = "ai_endpoint";
const SETTING_SPONSORBLOCK_ENABLED: &str = "sponsorblock_enabled";
const SETTING_AUDIO_QUALITY: &str = "preferred_audio_quality";
const SETTING_CACHE_MAX_MB: &str = "cache_max_mb";
const SETTING_PLAYBACK_SESSION: &str = "playback_session";

pub struct Database {
    conn: Mutex<Connection>,
}

impl Database {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        if let Some(parent) = path.as_ref().parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                CoreError::InvalidInput(format!("failed to create db directory: {e}"))
            })?;
        }
        let conn = Connection::open(path)?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.init_schema()?;
        Ok(db)
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<()> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS tracks (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                artists_json TEXT NOT NULL,
                album_json TEXT,
                duration_secs INTEGER NOT NULL,
                thumbnail_url TEXT,
                source TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS likes (
                track_id TEXT PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
                liked_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS play_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                track_id TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
                played_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS playlists (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                description TEXT,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS playlist_tracks (
                playlist_id TEXT NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
                position INTEGER NOT NULL,
                track_id TEXT NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
                added_at INTEGER NOT NULL,
                PRIMARY KEY (playlist_id, position)
            );

            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS lyrics_cache (
                track_id TEXT PRIMARY KEY,
                source TEXT NOT NULL,
                synced_json TEXT NOT NULL,
                plain_lyrics TEXT,
                fetched_at INTEGER NOT NULL
            );
            "#,
        )?;
        Ok(())
    }

    pub fn upsert_track(&self, track: &Track) -> Result<()> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        Self::upsert_track_tx(&conn, track)
    }

    fn upsert_track_tx(conn: &Connection, track: &Track) -> Result<()> {
        let artists_json = serde_json::to_string(&track.artists)?;
        let album_json = track
            .album
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;
        let source = serde_json::to_string(&track.source)?;
        let now = now_unix();
        conn.execute(
            r#"
            INSERT INTO tracks (id, title, artists_json, album_json, duration_secs, thumbnail_url, source, updated_at)
            VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
            ON CONFLICT(id) DO UPDATE SET
                title = excluded.title,
                artists_json = excluded.artists_json,
                album_json = excluded.album_json,
                duration_secs = excluded.duration_secs,
                thumbnail_url = excluded.thumbnail_url,
                source = excluded.source,
                updated_at = excluded.updated_at
            "#,
            params![
                track.id,
                track.title,
                artists_json,
                album_json,
                track.duration_secs as i64,
                track.thumbnail_url,
                source,
                now
            ],
        )?;
        Ok(())
    }

    pub fn like_track(&self, track: &Track) -> Result<()> {
        let mut conn = self.conn.lock().expect("database mutex poisoned");
        let tx = conn.transaction()?;
        Self::upsert_track_tx(&tx, track)?;
        tx.execute(
            "INSERT OR REPLACE INTO likes (track_id, liked_at) VALUES (?1, ?2)",
            params![track.id, now_unix()],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn unlike_track(&self, track_id: &str) -> Result<()> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute("DELETE FROM likes WHERE track_id = ?1", params![track_id])?;
        Ok(())
    }

    pub fn is_liked(&self, track_id: &str) -> Result<bool> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let exists: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM likes WHERE track_id = ?1",
                params![track_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(exists.is_some())
    }

    pub fn list_liked_tracks(&self) -> Result<Vec<Track>> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let mut stmt = conn.prepare(
            r#"
            SELECT t.id, t.title, t.artists_json, t.album_json, t.duration_secs, t.thumbnail_url, t.source
            FROM likes l
            JOIN tracks t ON t.id = l.track_id
            ORDER BY l.liked_at DESC
            "#,
        )?;
        let rows = stmt.query_map([], row_to_track)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row??);
        }
        Ok(out)
    }

    pub fn record_play(&self, track: &Track) -> Result<()> {
        let mut conn = self.conn.lock().expect("database mutex poisoned");
        let tx = conn.transaction()?;
        Self::upsert_track_tx(&tx, track)?;
        tx.execute(
            "INSERT INTO play_history (track_id, played_at) VALUES (?1, ?2)",
            params![track.id, now_unix()],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn list_history(&self, limit: usize) -> Result<Vec<Track>> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let mut stmt = conn.prepare(
            r#"
            SELECT t.id, t.title, t.artists_json, t.album_json, t.duration_secs, t.thumbnail_url, t.source
            FROM play_history h
            JOIN tracks t ON t.id = h.track_id
            GROUP BY t.id
            ORDER BY MAX(h.played_at) DESC, MAX(h.id) DESC
            LIMIT ?1
            "#,
        )?;
        let rows = stmt.query_map(params![limit as i64], row_to_track)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row??);
        }
        Ok(out)
    }

    pub fn create_playlist(&self, name: &str, description: Option<&str>) -> Result<Playlist> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(CoreError::InvalidInput(
                "playlist name cannot be empty".to_string(),
            ));
        }
        let id = Uuid::new_v4().to_string();
        let now = now_unix();
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute(
            "INSERT INTO playlists (id, name, description, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, trimmed, description, now, now],
        )?;
        Ok(Playlist {
            id,
            name: trimmed.to_string(),
            description: description.map(ToString::to_string),
            track_count: 0,
            created_at: now,
            updated_at: now,
        })
    }

    pub fn rename_playlist(&self, playlist_id: &str, name: &str) -> Result<()> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(CoreError::InvalidInput(
                "playlist name cannot be empty".to_string(),
            ));
        }
        let conn = self.conn.lock().expect("database mutex poisoned");
        let changed = conn.execute(
            "UPDATE playlists SET name = ?1, updated_at = ?2 WHERE id = ?3",
            params![trimmed, now_unix(), playlist_id],
        )?;
        if changed == 0 {
            return Err(CoreError::NotFound(format!("playlist {playlist_id}")));
        }
        Ok(())
    }

    pub fn delete_playlist(&self, playlist_id: &str) -> Result<()> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let changed = conn.execute("DELETE FROM playlists WHERE id = ?1", params![playlist_id])?;
        if changed == 0 {
            return Err(CoreError::NotFound(format!("playlist {playlist_id}")));
        }
        Ok(())
    }

    pub fn list_playlists(&self) -> Result<Vec<Playlist>> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let mut stmt = conn.prepare(
            r#"
            SELECT p.id, p.name, p.description, COUNT(pt.track_id), p.created_at, p.updated_at
            FROM playlists p
            LEFT JOIN playlist_tracks pt ON pt.playlist_id = p.id
            GROUP BY p.id
            ORDER BY p.updated_at DESC
            "#,
        )?;
        let rows = stmt.query_map([], |row| {
            let count: i64 = row.get(3)?;
            Ok(Playlist {
                id: row.get(0)?,
                name: row.get(1)?,
                description: row.get(2)?,
                track_count: count.max(0) as usize,
                created_at: row.get(4)?,
                updated_at: row.get(5)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_playlist_detail(&self, playlist_id: &str) -> Result<PlaylistDetail> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let playlist = conn
            .query_row(
                r#"
                SELECT p.id, p.name, p.description, COUNT(pt.track_id), p.created_at, p.updated_at
                FROM playlists p
                LEFT JOIN playlist_tracks pt ON pt.playlist_id = p.id
                WHERE p.id = ?1
                GROUP BY p.id
                "#,
                params![playlist_id],
                |row| {
                    let count: i64 = row.get(3)?;
                    Ok(Playlist {
                        id: row.get(0)?,
                        name: row.get(1)?,
                        description: row.get(2)?,
                        track_count: count.max(0) as usize,
                        created_at: row.get(4)?,
                        updated_at: row.get(5)?,
                    })
                },
            )
            .optional()?
            .ok_or_else(|| CoreError::NotFound(format!("playlist {playlist_id}")))?;

        let mut stmt = conn.prepare(
            r#"
            SELECT t.id, t.title, t.artists_json, t.album_json, t.duration_secs, t.thumbnail_url, t.source
            FROM playlist_tracks pt
            JOIN tracks t ON t.id = pt.track_id
            WHERE pt.playlist_id = ?1
            ORDER BY pt.position ASC
            "#,
        )?;
        let rows = stmt.query_map(params![playlist_id], row_to_track)?;
        let mut tracks = Vec::new();
        for row in rows {
            tracks.push(row??);
        }
        Ok(PlaylistDetail { playlist, tracks })
    }

    pub fn add_track_to_playlist(&self, playlist_id: &str, track: &Track) -> Result<()> {
        let mut conn = self.conn.lock().expect("database mutex poisoned");
        let tx = conn.transaction()?;
        let exists: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM playlists WHERE id = ?1",
                params![playlist_id],
                |row| row.get(0),
            )
            .optional()?;
        if exists.is_none() {
            return Err(CoreError::NotFound(format!("playlist {playlist_id}")));
        }

        Self::upsert_track_tx(&tx, track)?;
        let already_present: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM playlist_tracks WHERE playlist_id = ?1 AND track_id = ?2 LIMIT 1",
                params![playlist_id, track.id],
                |row| row.get(0),
            )
            .optional()?;
        if already_present.is_some() {
            tx.commit()?;
            return Ok(());
        }
        let next_pos: i64 = tx.query_row(
            "SELECT COALESCE(MAX(position) + 1, 0) FROM playlist_tracks WHERE playlist_id = ?1",
            params![playlist_id],
            |row| row.get(0),
        )?;
        let now = now_unix();
        tx.execute(
            "INSERT INTO playlist_tracks (playlist_id, position, track_id, added_at) VALUES (?1, ?2, ?3, ?4)",
            params![playlist_id, next_pos, track.id, now],
        )?;
        tx.execute(
            "UPDATE playlists SET updated_at = ?1 WHERE id = ?2",
            params![now, playlist_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn remove_track_from_playlist(&self, playlist_id: &str, position: usize) -> Result<()> {
        let mut conn = self.conn.lock().expect("database mutex poisoned");
        let tx = conn.transaction()?;
        let changed = tx.execute(
            "DELETE FROM playlist_tracks WHERE playlist_id = ?1 AND position = ?2",
            params![playlist_id, position as i64],
        )?;
        if changed == 0 {
            return Err(CoreError::NotFound(format!(
                "playlist {playlist_id} track at position {position}"
            )));
        }
        tx.execute(
            "UPDATE playlist_tracks SET position = position - 1 WHERE playlist_id = ?1 AND position > ?2",
            params![playlist_id, position as i64],
        )?;
        tx.execute(
            "UPDATE playlists SET updated_at = ?1 WHERE id = ?2",
            params![now_unix(), playlist_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn load_settings(&self) -> Result<AppSettings> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let mut settings = AppSettings::default();
        let mut stmt = conn.prepare("SELECT key, value FROM settings")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (key, value) = row?;
            match key.as_str() {
                SETTING_AI_ENABLED => settings.ai_enabled = value == "true",
                SETTING_NVIDIA_API_KEY => settings.nvidia_api_key_set = !value.trim().is_empty(),
                SETTING_AI_MODEL if !value.trim().is_empty() => settings.ai_model = value,
                SETTING_AI_ENDPOINT if !value.trim().is_empty() => settings.ai_endpoint = value,
                SETTING_SPONSORBLOCK_ENABLED => settings.sponsorblock_enabled = value == "true",
                SETTING_AUDIO_QUALITY => {
                    if let Ok(q) = serde_json::from_str::<AudioQuality>(&value) {
                        settings.preferred_audio_quality = q;
                    }
                }
                SETTING_CACHE_MAX_MB => {
                    if let Ok(mb) = value.parse::<u64>() {
                        settings.cache_max_mb = mb;
                    }
                }
                _ => {}
            }
        }
        if settings.ai_model.trim().is_empty() {
            settings.ai_model = DEFAULT_AI_MODEL.to_string();
        }
        if settings.ai_endpoint.trim().is_empty() {
            settings.ai_endpoint = DEFAULT_AI_ENDPOINT.to_string();
        }
        Ok(settings)
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<()> {
        let mut conn = self.conn.lock().expect("database mutex poisoned");
        let tx = conn.transaction()?;
        let quality = serde_json::to_string(&settings.preferred_audio_quality)?;
        let pairs = [
            (SETTING_AI_ENABLED, settings.ai_enabled.to_string()),
            (SETTING_AI_MODEL, settings.ai_model.trim().to_string()),
            (SETTING_AI_ENDPOINT, settings.ai_endpoint.trim().to_string()),
            (
                SETTING_SPONSORBLOCK_ENABLED,
                settings.sponsorblock_enabled.to_string(),
            ),
            (SETTING_AUDIO_QUALITY, quality),
            (SETTING_CACHE_MAX_MB, settings.cache_max_mb.to_string()),
        ];
        for (k, v) in pairs {
            tx.execute(
                "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
                params![k, v],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn set_nvidia_api_key(&self, api_key: Option<&str>) -> Result<()> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        match api_key.map(str::trim).filter(|s| !s.is_empty()) {
            Some(key) => {
                conn.execute(
                    "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
                    params![SETTING_NVIDIA_API_KEY, key],
                )?;
            }
            None => {
                conn.execute(
                    "DELETE FROM settings WHERE key = ?1",
                    params![SETTING_NVIDIA_API_KEY],
                )?;
            }
        }
        Ok(())
    }

    pub fn get_nvidia_api_key(&self) -> Result<Option<String>> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let value: Option<String> = conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![SETTING_NVIDIA_API_KEY],
                |row| row.get(0),
            )
            .optional()?;
        Ok(value.filter(|s| !s.trim().is_empty()))
    }

    pub fn save_playback_session(&self, session: Option<&PersistedPlaybackSession>) -> Result<()> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        match session {
            Some(sess) if !sess.queue.is_empty() => {
                let json = serde_json::to_string(sess)?;
                conn.execute(
                    "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
                    params![SETTING_PLAYBACK_SESSION, json],
                )?;
            }
            _ => {
                conn.execute(
                    "DELETE FROM settings WHERE key = ?1",
                    params![SETTING_PLAYBACK_SESSION],
                )?;
            }
        }
        Ok(())
    }

    pub fn load_playback_session(&self) -> Result<Option<PersistedPlaybackSession>> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let value: Option<String> = conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![SETTING_PLAYBACK_SESSION],
                |row| row.get(0),
            )
            .optional()?;
        let Some(raw) = value else {
            return Ok(None);
        };
        Ok(serde_json::from_str::<PersistedPlaybackSession>(&raw).ok())
    }

    pub fn get_cached_lyrics(&self, track_id: &str) -> Result<Option<LyricsResult>> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let row: Option<(String, String, Option<String>)> = conn
            .query_row(
                "SELECT source, synced_json, plain_lyrics FROM lyrics_cache WHERE track_id = ?1",
                params![track_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((source_str, synced_json, plain_lyrics)) = row else {
            return Ok(None);
        };
        let source: LyricsSource = serde_json::from_str(&source_str)?;
        let synced_lines = serde_json::from_str(&synced_json)?;
        Ok(Some(LyricsResult {
            track_id: track_id.to_string(),
            synced_lines,
            plain_lyrics,
            source,
        }))
    }

    pub fn save_cached_lyrics(&self, lyrics: &LyricsResult) -> Result<()> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        let source = serde_json::to_string(&lyrics.source)?;
        let synced_json = serde_json::to_string(&lyrics.synced_lines)?;
        conn.execute(
            r#"
            INSERT OR REPLACE INTO lyrics_cache (track_id, source, synced_json, plain_lyrics, fetched_at)
            VALUES (?1, ?2, ?3, ?4, ?5)
            "#,
            params![
                lyrics.track_id,
                source,
                synced_json,
                lyrics.plain_lyrics,
                now_unix()
            ],
        )?;
        Ok(())
    }

    pub fn export_library(&self) -> Result<LibraryExport> {
        let liked_tracks = self.list_liked_tracks()?;
        let playlists_meta = self.list_playlists()?;
        let mut playlists = Vec::with_capacity(playlists_meta.len());
        for p in playlists_meta {
            playlists.push(self.get_playlist_detail(&p.id)?);
        }
        Ok(LibraryExport {
            version: 1,
            exported_at: now_unix(),
            liked_tracks,
            playlists,
        })
    }

    pub fn import_library(&self, export: &LibraryExport) -> Result<usize> {
        let mut imported_count = 0usize;
        for track in &export.liked_tracks {
            self.like_track(track)?;
            imported_count += 1;
        }
        for detail in &export.playlists {
            let created = self.create_playlist(
                &detail.playlist.name,
                detail.playlist.description.as_deref(),
            )?;
            for track in &detail.tracks {
                self.add_track_to_playlist(&created.id, track)?;
                imported_count += 1;
            }
        }
        Ok(imported_count)
    }

    pub fn clear_history(&self) -> Result<()> {
        let conn = self.conn.lock().expect("database mutex poisoned");
        conn.execute("DELETE FROM play_history", [])?;
        Ok(())
    }

    pub fn clear_library(&self) -> Result<()> {
        let mut conn = self.conn.lock().expect("database mutex poisoned");
        let tx = conn.transaction()?;
        tx.execute_batch(
            r#"
            DELETE FROM playlist_tracks;
            DELETE FROM playlists;
            DELETE FROM likes;
            DELETE FROM play_history;
            DELETE FROM lyrics_cache;
            DELETE FROM tracks;
            "#,
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn reset_all_data(&self) -> Result<()> {
        let mut conn = self.conn.lock().expect("database mutex poisoned");
        let tx = conn.transaction()?;
        tx.execute_batch(
            r#"
            DELETE FROM playlist_tracks;
            DELETE FROM playlists;
            DELETE FROM likes;
            DELETE FROM play_history;
            DELETE FROM lyrics_cache;
            DELETE FROM tracks;
            DELETE FROM settings;
            "#,
        )?;
        tx.commit()?;
        Ok(())
    }
}

fn row_to_track(row: &rusqlite::Row<'_>) -> rusqlite::Result<Result<Track>> {
    let id: String = row.get(0)?;
    let title: String = row.get(1)?;
    let artists_json: String = row.get(2)?;
    let album_json: Option<String> = row.get(3)?;
    let duration_secs: i64 = row.get(4)?;
    let thumbnail_url: Option<String> = row.get(5)?;
    let source_str: String = row.get(6)?;

    let parsed = (|| -> Result<Track> {
        Ok(Track {
            id,
            title,
            artists: serde_json::from_str(&artists_json)?,
            album: album_json
                .as_deref()
                .map(serde_json::from_str)
                .transpose()?,
            duration_secs: duration_secs.max(0) as u64,
            thumbnail_url,
            source: serde_json::from_str(&source_str)?,
        })
    })();
    Ok(parsed)
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{ArtistRef, TrackSource};

    fn sample_track(id: &str) -> Track {
        Track {
            id: id.to_string(),
            title: format!("Song {id}"),
            artists: vec![ArtistRef {
                id: Some("art1".to_string()),
                name: "Artist One".to_string(),
            }],
            album: None,
            duration_secs: 210,
            thumbnail_url: None,
            source: TrackSource::YtMusic,
        }
    }

    #[test]
    fn default_settings_disable_ai() {
        let db = Database::open_in_memory().unwrap();
        let settings = db.load_settings().unwrap();
        assert!(!settings.ai_enabled);
        assert!(!settings.nvidia_api_key_set);
        assert_eq!(settings.ai_model, DEFAULT_AI_MODEL);
        assert!(settings.sponsorblock_enabled);
    }

    #[test]
    fn api_key_remains_masked_in_settings() {
        let db = Database::open_in_memory().unwrap();
        db.set_nvidia_api_key(Some("nvapi-secret-test")).unwrap();
        let settings = db.load_settings().unwrap();
        assert!(settings.nvidia_api_key_set);
        assert_eq!(
            db.get_nvidia_api_key().unwrap().as_deref(),
            Some("nvapi-secret-test")
        );
    }

    #[test]
    fn playlists_and_export_roundtrip() {
        let db = Database::open_in_memory().unwrap();
        let t1 = sample_track("vid1");
        let t2 = sample_track("vid2");
        db.like_track(&t1).unwrap();
        let pl = db.create_playlist("Night Drive", Some("Synth")).unwrap();
        db.add_track_to_playlist(&pl.id, &t1).unwrap();
        db.add_track_to_playlist(&pl.id, &t2).unwrap();
        db.remove_track_from_playlist(&pl.id, 0).unwrap();

        let detail = db.get_playlist_detail(&pl.id).unwrap();
        assert_eq!(detail.tracks.len(), 1);
        assert_eq!(detail.tracks[0].id, "vid2");

        let export = db.export_library().unwrap();
        let db2 = Database::open_in_memory().unwrap();
        db2.import_library(&export).unwrap();
        assert_eq!(db2.list_liked_tracks().unwrap().len(), 1);
        assert_eq!(db2.list_playlists().unwrap().len(), 1);
    }

    #[test]
    fn history_and_playlist_deduplicate_tracks() {
        let db = Database::open_in_memory().unwrap();
        let t1 = sample_track("dup1");
        let t2 = sample_track("dup2");
        db.record_play(&t1).unwrap();
        db.record_play(&t2).unwrap();
        db.record_play(&t1).unwrap();

        let history = db.list_history(20).unwrap();
        assert_eq!(history.len(), 2);
        assert_eq!(history[0].id, "dup1");
        assert_eq!(history[1].id, "dup2");

        let pl = db.create_playlist("Unique", None).unwrap();
        db.add_track_to_playlist(&pl.id, &t1).unwrap();
        db.add_track_to_playlist(&pl.id, &t1).unwrap();
        assert_eq!(db.get_playlist_detail(&pl.id).unwrap().tracks.len(), 1);
    }

    #[test]
    fn clear_library_and_reset_all_data_preserve_invariants() {
        let db = Database::open_in_memory().unwrap();
        let t1 = sample_track("clr1");
        db.like_track(&t1).unwrap();
        db.record_play(&t1).unwrap();
        let pl = db.create_playlist("Temp", None).unwrap();
        db.add_track_to_playlist(&pl.id, &t1).unwrap();

        let mut custom_settings = AppSettings::default();
        custom_settings.cache_max_mb = 2048;
        db.save_settings(&custom_settings).unwrap();
        db.set_nvidia_api_key(Some("nvapi-secret")).unwrap();

        db.clear_history().unwrap();
        assert!(db.list_history(10).unwrap().is_empty());
        assert_eq!(db.list_liked_tracks().unwrap().len(), 1);

        db.clear_library().unwrap();
        assert!(db.list_liked_tracks().unwrap().is_empty());
        assert!(db.list_playlists().unwrap().is_empty());
        // Settings and API key stay intact when only clearing library data.
        assert_eq!(db.load_settings().unwrap().cache_max_mb, 2048);
        assert_eq!(
            db.get_nvidia_api_key().unwrap().as_deref(),
            Some("nvapi-secret")
        );

        db.reset_all_data().unwrap();
        assert_eq!(
            db.load_settings().unwrap().cache_max_mb,
            AppSettings::default().cache_max_mb
        );
        assert!(db.get_nvidia_api_key().unwrap().is_none());
    }
}
