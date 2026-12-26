use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};
use uuid::Uuid;

use crate::error::{CoreError, Result};
use crate::models::{
    AppSettings, AudioQuality, DEFAULT_AI_ENDPOINT, DEFAULT_AI_MODEL, EqSettings, LibraryExport,
    LyricsResult, LyricsSource, PersistedPlaybackSession, Playlist, PlaylistDetail, Track,
    UpdateChannel, clamp_cache_max_mb, validate_ai_endpoint,
};

const MAX_IMPORT_TRACKS: usize = 10_000;
const MAX_IMPORT_PLAYLISTS: usize = 500;
const MAX_HISTORY_ROWS: i64 = 2_000;

const SETTING_AI_ENABLED: &str = "ai_enabled";
const SETTING_NVIDIA_API_KEY: &str = "nvidia_api_key";
const SETTING_AI_MODEL: &str = "ai_model";
const SETTING_AI_ENDPOINT: &str = "ai_endpoint";
const SETTING_SPONSORBLOCK_ENABLED: &str = "sponsorblock_enabled";
const SETTING_AUDIO_QUALITY: &str = "preferred_audio_quality";
const SETTING_CACHE_MAX_MB: &str = "cache_max_mb";
const SETTING_UPDATE_CHANNEL: &str = "update_channel";
const SETTING_EQ: &str = "eq_settings";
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

    fn lock_conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn init_schema(&self) -> Result<()> {
        let conn = self.lock_conn();
        conn.execute_batch(
            r#"
            PRAGMA busy_timeout = 5000;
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
                updated_at INTEGER NOT NULL,
                source_kind TEXT,
                source_id TEXT,
                last_synced_at INTEGER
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
        Self::migrate_playlists_columns(&conn)?;
        Ok(())
    }

    fn migrate_playlists_columns(conn: &Connection) -> Result<()> {
        let mut stmt = conn.prepare("PRAGMA table_info(playlists)")?;
        let existing: std::collections::HashSet<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))?
            .collect::<std::result::Result<_, _>>()?;
        drop(stmt);

        if !existing.contains("source_kind") {
            conn.execute("ALTER TABLE playlists ADD COLUMN source_kind TEXT", [])?;
        }
        if !existing.contains("source_id") {
            conn.execute("ALTER TABLE playlists ADD COLUMN source_id TEXT", [])?;
        }
        if !existing.contains("last_synced_at") {
            conn.execute(
                "ALTER TABLE playlists ADD COLUMN last_synced_at INTEGER",
                [],
            )?;
        }
        Ok(())
    }

    pub fn upsert_track(&self, track: &Track) -> Result<()> {
        let conn = self.lock_conn();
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
                track.duration_secs.min(i64::MAX as u64) as i64,
                track.thumbnail_url,
                source,
                now
            ],
        )?;
        Ok(())
    }

    pub fn like_track(&self, track: &Track) -> Result<()> {
        let mut conn = self.lock_conn();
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
        let conn = self.lock_conn();
        conn.execute("DELETE FROM likes WHERE track_id = ?1", params![track_id])?;
        Ok(())
    }

    pub fn is_liked(&self, track_id: &str) -> Result<bool> {
        let conn = self.lock_conn();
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
        let conn = self.lock_conn();
        let mut stmt = conn.prepare(
            r#"
            SELECT t.id, t.title, t.artists_json, t.album_json, t.duration_secs, t.thumbnail_url, t.source
            FROM likes l
            JOIN tracks t ON t.id = l.track_id
            ORDER BY l.liked_at DESC
            "#,
        )?;
        let rows = stmt.query_map([], row_to_track)?;
        collect_valid_tracks(rows, "liked_tracks")
    }

    pub fn record_play(&self, track: &Track) -> Result<()> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction()?;
        Self::upsert_track_tx(&tx, track)?;
        tx.execute(
            "INSERT INTO play_history (track_id, played_at) VALUES (?1, ?2)",
            params![track.id, now_unix()],
        )?;
        tx.execute(
            "DELETE FROM play_history WHERE id NOT IN (SELECT id FROM play_history ORDER BY id DESC LIMIT ?1)",
            params![MAX_HISTORY_ROWS],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn list_history(&self, limit: usize) -> Result<Vec<Track>> {
        let conn = self.lock_conn();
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
        let sql_limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = stmt.query_map(params![sql_limit], row_to_track)?;
        collect_valid_tracks(rows, "play_history")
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
        let conn = self.lock_conn();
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
            source_kind: None,
            source_id: None,
            last_synced_at: None,
        })
    }

    pub fn set_playlist_source(
        &self,
        playlist_id: &str,
        source_kind: &str,
        source_id: &str,
        last_synced_at: Option<i64>,
    ) -> Result<()> {
        let conn = self.lock_conn();
        let changed = conn.execute(
            "UPDATE playlists SET source_kind = ?1, source_id = ?2, last_synced_at = ?3, updated_at = ?4 WHERE id = ?5",
            params![source_kind, source_id, last_synced_at, now_unix(), playlist_id],
        )?;
        if changed == 0 {
            return Err(CoreError::NotFound(format!("playlist {playlist_id}")));
        }
        Ok(())
    }

    pub fn rename_playlist(&self, playlist_id: &str, name: &str) -> Result<()> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(CoreError::InvalidInput(
                "playlist name cannot be empty".to_string(),
            ));
        }
        let conn = self.lock_conn();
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
        let conn = self.lock_conn();
        let changed = conn.execute("DELETE FROM playlists WHERE id = ?1", params![playlist_id])?;
        if changed == 0 {
            return Err(CoreError::NotFound(format!("playlist {playlist_id}")));
        }
        Ok(())
    }

    pub fn list_playlists(&self) -> Result<Vec<Playlist>> {
        let conn = self.lock_conn();
        let mut stmt = conn.prepare(
            r#"
            SELECT p.id, p.name, p.description, COUNT(pt.track_id), p.created_at, p.updated_at, p.source_kind, p.source_id, p.last_synced_at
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
                track_count: usize::try_from(count.max(0)).unwrap_or(0),
                created_at: row.get(4)?,
                updated_at: row.get(5)?,
                source_kind: row.get(6)?,
                source_id: row.get(7)?,
                last_synced_at: row.get(8)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_playlist_detail(&self, playlist_id: &str) -> Result<PlaylistDetail> {
        let conn = self.lock_conn();
        let playlist = conn
            .query_row(
                r#"
                SELECT p.id, p.name, p.description, COUNT(pt.track_id), p.created_at, p.updated_at, p.source_kind, p.source_id, p.last_synced_at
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
                        track_count: usize::try_from(count.max(0)).unwrap_or(0),
                        created_at: row.get(4)?,
                        updated_at: row.get(5)?,
                        source_kind: row.get(6)?,
                        source_id: row.get(7)?,
                        last_synced_at: row.get(8)?,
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
        let tracks = collect_valid_tracks(rows, "playlist_tracks")?;
        Ok(PlaylistDetail { playlist, tracks })
    }

    pub fn add_track_to_playlist(&self, playlist_id: &str, track: &Track) -> Result<()> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction()?;
        Self::add_track_to_playlist_tx(&tx, playlist_id, track)?;
        tx.commit()?;
        Ok(())
    }

    fn add_track_to_playlist_tx(
        tx: &rusqlite::Transaction<'_>,
        playlist_id: &str,
        track: &Track,
    ) -> Result<()> {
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

        Self::upsert_track_tx(tx, track)?;
        let already_present: Option<i64> = tx
            .query_row(
                "SELECT 1 FROM playlist_tracks WHERE playlist_id = ?1 AND track_id = ?2 LIMIT 1",
                params![playlist_id, track.id],
                |row| row.get(0),
            )
            .optional()?;
        if already_present.is_some() {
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
        Ok(())
    }

    pub fn remove_track_from_playlist(&self, playlist_id: &str, position: usize) -> Result<()> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction()?;
        let sql_pos = i64::try_from(position).map_err(|_| {
            CoreError::InvalidInput(format!("playlist position out of range: {position}"))
        })?;
        let changed = tx.execute(
            "DELETE FROM playlist_tracks WHERE playlist_id = ?1 AND position = ?2",
            params![playlist_id, sql_pos],
        )?;
        if changed == 0 {
            return Err(CoreError::NotFound(format!(
                "playlist {playlist_id} track at position {position}"
            )));
        }
        tx.execute(
            "UPDATE playlist_tracks SET position = position - 1 WHERE playlist_id = ?1 AND position > ?2",
            params![playlist_id, sql_pos],
        )?;
        tx.execute(
            "UPDATE playlists SET updated_at = ?1 WHERE id = ?2",
            params![now_unix(), playlist_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn replace_playlist_tracks(
        &self,
        playlist_id: &str,
        tracks: &[Track],
        last_synced_at: Option<i64>,
    ) -> Result<()> {
        let mut conn = self.lock_conn();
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

        tx.execute(
            "DELETE FROM playlist_tracks WHERE playlist_id = ?1",
            params![playlist_id],
        )?;

        let now = now_unix();
        let mut seen = std::collections::HashSet::with_capacity(tracks.len());
        let mut pos: i64 = 0;
        for track in tracks {
            if !seen.insert(track.id.as_str()) {
                continue;
            }
            Self::upsert_track_tx(&tx, track)?;
            tx.execute(
                "INSERT INTO playlist_tracks (playlist_id, position, track_id, added_at) VALUES (?1, ?2, ?3, ?4)",
                params![playlist_id, pos, track.id, now],
            )?;
            pos += 1;
        }

        if let Some(synced_at) = last_synced_at {
            tx.execute(
                "UPDATE playlists SET updated_at = ?1, last_synced_at = ?2 WHERE id = ?3",
                params![now, synced_at, playlist_id],
            )?;
        } else {
            tx.execute(
                "UPDATE playlists SET updated_at = ?1 WHERE id = ?2",
                params![now, playlist_id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn replace_playlist_track_at(
        &self,
        playlist_id: &str,
        position: usize,
        new_track: &Track,
    ) -> Result<()> {
        let mut conn = self.lock_conn();
        let tx = conn.transaction()?;
        let sql_pos = i64::try_from(position).map_err(|_| {
            CoreError::InvalidInput(format!("playlist position out of range: {position}"))
        })?;
        let existing_track_id: Option<String> = tx
            .query_row(
                "SELECT track_id FROM playlist_tracks WHERE playlist_id = ?1 AND position = ?2",
                params![playlist_id, sql_pos],
                |row| row.get(0),
            )
            .optional()?;
        if existing_track_id.is_none() {
            return Err(CoreError::NotFound(format!(
                "playlist {playlist_id} track at position {position}"
            )));
        }

        let dup: Option<i64> = tx
            .query_row(
                "SELECT position FROM playlist_tracks WHERE playlist_id = ?1 AND track_id = ?2 AND position != ?3 LIMIT 1",
                params![playlist_id, new_track.id, sql_pos],
                |row| row.get(0),
            )
            .optional()?;
        if dup.is_some() {
            return Err(CoreError::InvalidInput(
                "That track is already in this playlist".to_string(),
            ));
        }

        Self::upsert_track_tx(&tx, new_track)?;
        let now = now_unix();
        tx.execute(
            "UPDATE playlist_tracks SET track_id = ?1, added_at = ?2 WHERE playlist_id = ?3 AND position = ?4",
            params![new_track.id, now, playlist_id, sql_pos],
        )?;
        tx.execute(
            "UPDATE playlists SET updated_at = ?1 WHERE id = ?2",
            params![now, playlist_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn load_settings(&self) -> Result<AppSettings> {
        let conn = self.lock_conn();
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
                        settings.cache_max_mb = clamp_cache_max_mb(mb);
                    }
                }
                SETTING_UPDATE_CHANNEL => {
                    if let Ok(ch) = serde_json::from_str::<UpdateChannel>(&value) {
                        settings.update_channel = ch;
                    }
                }
                SETTING_EQ => {
                    if let Ok(eq) = serde_json::from_str::<EqSettings>(&value) {
                        settings.eq = eq.clamped();
                    }
                }
                _ => {}
            }
        }
        if settings.ai_model.trim().is_empty() {
            settings.ai_model = DEFAULT_AI_MODEL.to_string();
        }
        if validate_ai_endpoint(&settings.ai_endpoint).is_err() {
            tracing::warn!(
                endpoint = %settings.ai_endpoint,
                "invalid stored ai_endpoint; resetting to default"
            );
            settings.ai_endpoint = DEFAULT_AI_ENDPOINT.to_string();
        }
        settings.cache_max_mb = clamp_cache_max_mb(settings.cache_max_mb);
        Ok(settings)
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<()> {
        let validated_endpoint = validate_ai_endpoint(&settings.ai_endpoint)?;
        let clamped_cache_mb = clamp_cache_max_mb(settings.cache_max_mb);
        let mut conn = self.lock_conn();
        let tx = conn.transaction()?;
        let quality = serde_json::to_string(&settings.preferred_audio_quality)?;
        let channel = serde_json::to_string(&settings.update_channel)?;
        let eq_json = serde_json::to_string(&settings.eq.clone().clamped())?;
        let pairs = [
            (SETTING_AI_ENABLED, settings.ai_enabled.to_string()),
            (SETTING_AI_MODEL, settings.ai_model.trim().to_string()),
            (SETTING_AI_ENDPOINT, validated_endpoint),
            (
                SETTING_SPONSORBLOCK_ENABLED,
                settings.sponsorblock_enabled.to_string(),
            ),
            (SETTING_AUDIO_QUALITY, quality),
            (SETTING_CACHE_MAX_MB, clamped_cache_mb.to_string()),
            (SETTING_UPDATE_CHANNEL, channel),
            (SETTING_EQ, eq_json),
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
        let conn = self.lock_conn();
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
        let conn = self.lock_conn();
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
        let conn = self.lock_conn();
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
        let conn = self.lock_conn();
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
        let conn = self.lock_conn();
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
        let source: LyricsSource = match serde_json::from_str(&source_str) {
            Ok(s) => s,
            Err(err) => {
                tracing::warn!(track_id = %track_id, error = %err, "corrupt lyrics_cache source; treating as miss");
                return Ok(None);
            }
        };
        let synced_lines = match serde_json::from_str(&synced_json) {
            Ok(lines) => lines,
            Err(err) => {
                tracing::warn!(track_id = %track_id, error = %err, "corrupt lyrics_cache synced_json; treating as miss");
                return Ok(None);
            }
        };
        Ok(Some(LyricsResult {
            track_id: track_id.to_string(),
            synced_lines,
            plain_lyrics,
            source,
        }))
    }

    pub fn save_cached_lyrics(&self, lyrics: &LyricsResult) -> Result<()> {
        let conn = self.lock_conn();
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
        if export.version != 1 {
            return Err(CoreError::InvalidInput(format!(
                "unsupported library export version {}",
                export.version
            )));
        }
        if export.liked_tracks.len() > MAX_IMPORT_TRACKS {
            return Err(CoreError::InvalidInput(format!(
                "too many liked tracks ({}; max {MAX_IMPORT_TRACKS})",
                export.liked_tracks.len()
            )));
        }
        if export.playlists.len() > MAX_IMPORT_PLAYLISTS {
            return Err(CoreError::InvalidInput(format!(
                "too many playlists ({}; max {MAX_IMPORT_PLAYLISTS})",
                export.playlists.len()
            )));
        }
        let total_playlist_tracks: usize = export.playlists.iter().map(|p| p.tracks.len()).sum();
        if total_playlist_tracks > MAX_IMPORT_TRACKS {
            return Err(CoreError::InvalidInput(format!(
                "too many playlist tracks ({total_playlist_tracks}; max {MAX_IMPORT_TRACKS})"
            )));
        }

        let mut conn = self.lock_conn();
        let tx = conn.transaction()?;
        let mut imported_count = 0usize;
        let now = now_unix();

        for track in &export.liked_tracks {
            Self::upsert_track_tx(&tx, track)?;
            tx.execute(
                "INSERT OR REPLACE INTO likes (track_id, liked_at) VALUES (?1, ?2)",
                params![track.id, now],
            )?;
            imported_count += 1;
        }

        for detail in &export.playlists {
            let trimmed_name = detail.playlist.name.trim();
            if trimmed_name.is_empty() {
                return Err(CoreError::InvalidInput(
                    "playlist name cannot be empty".to_string(),
                ));
            }
            // Deduplicate by existing id or case-insensitive trimmed name on re-import.
            let existing_id: Option<String> = tx
                .query_row(
                    "SELECT id FROM playlists WHERE id = ?1 OR name = ?2 COLLATE NOCASE LIMIT 1",
                    params![detail.playlist.id, trimmed_name],
                    |row| row.get(0),
                )
                .optional()?;

            let playlist_id = match existing_id {
                Some(id) => id,
                None => {
                    let id = if detail.playlist.id.trim().is_empty() {
                        Uuid::new_v4().to_string()
                    } else {
                        detail.playlist.id.trim().to_string()
                    };
                    tx.execute(
                        "INSERT INTO playlists (id, name, description, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                        params![
                            id,
                            trimmed_name,
                            detail.playlist.description.as_deref(),
                            now,
                            now
                        ],
                    )?;
                    id
                }
            };

            if let (Some(kind), Some(sid)) = (
                detail.playlist.source_kind.as_deref(),
                detail.playlist.source_id.as_deref(),
            ) {
                tx.execute(
                    "UPDATE playlists SET source_kind = ?1, source_id = ?2, last_synced_at = ?3, updated_at = ?4 WHERE id = ?5",
                    params![kind, sid, detail.playlist.last_synced_at, now, playlist_id],
                )?;
            }

            for track in &detail.tracks {
                Self::add_track_to_playlist_tx(&tx, &playlist_id, track)?;
                imported_count += 1;
            }
        }

        tx.commit()?;
        Ok(imported_count)
    }

    pub fn clear_history(&self) -> Result<()> {
        let conn = self.lock_conn();
        conn.execute("DELETE FROM play_history", [])?;
        Ok(())
    }

    pub fn clear_library(&self) -> Result<()> {
        let mut conn = self.lock_conn();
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
        let mut conn = self.lock_conn();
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

fn collect_valid_tracks<I>(rows: I, context: &str) -> Result<Vec<Track>>
where
    I: Iterator<Item = rusqlite::Result<Result<Track>>>,
{
    let mut out = Vec::new();
    for row in rows {
        match row? {
            Ok(track) => out.push(track),
            Err(err) => {
                tracing::warn!(table = context, error = %err, "skipping corrupt track row");
            }
        }
    }
    Ok(out)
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
            duration_secs: u64::try_from(duration_secs.max(0)).unwrap_or(0),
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

    #[test]
    fn import_library_validates_version_and_deduplicates_playlists() {
        let db = Database::open_in_memory().unwrap();
        let t1 = sample_track("imp1");
        let pl = db.create_playlist("Favorites", None).unwrap();
        db.add_track_to_playlist(&pl.id, &t1).unwrap();
        let mut export = db.export_library().unwrap();

        export.version = 99;
        assert!(db.import_library(&export).is_err());

        export.version = 1;
        // Re-importing the same export must not duplicate the playlist or its track.
        db.import_library(&export).unwrap();
        let pls = db.list_playlists().unwrap();
        assert_eq!(pls.len(), 1);
        assert_eq!(db.get_playlist_detail(&pls[0].id).unwrap().tracks.len(), 1);
    }

    #[test]
    fn tolerates_corrupt_track_and_lyrics_rows() {
        let db = Database::open_in_memory().unwrap();
        let good = sample_track("good1");
        db.like_track(&good).unwrap();
        {
            let conn = db.lock_conn();
            conn.execute(
                "INSERT INTO tracks (id, title, artists_json, album_json, duration_secs, thumbnail_url, source, updated_at) VALUES (?1, ?2, ?3, NULL, 100, NULL, ?4, 0)",
                params!["bad1", "Broken", "{not-json", "\"yt_music\""],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO likes (track_id, liked_at) VALUES (?1, 0)",
                params!["bad1"],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO lyrics_cache (track_id, source, synced_json, plain_lyrics, fetched_at) VALUES (?1, ?2, ?3, NULL, 0)",
                params!["corrupt_lyr", "\"lrclib\"", "not-json"],
            )
            .unwrap();
        }
        let liked = db.list_liked_tracks().unwrap();
        assert_eq!(liked.len(), 1);
        assert_eq!(liked[0].id, "good1");
        assert!(db.get_cached_lyrics("corrupt_lyr").unwrap().is_none());
    }

    #[test]
    fn settings_clamp_cache_and_reject_insecure_ai_endpoint() {
        let db = Database::open_in_memory().unwrap();
        let mut s = AppSettings::default();
        s.cache_max_mb = 1;
        db.save_settings(&s).unwrap();
        assert_eq!(db.load_settings().unwrap().cache_max_mb, 64);

        s.cache_max_mb = 999_999;
        db.save_settings(&s).unwrap();
        assert_eq!(db.load_settings().unwrap().cache_max_mb, 16_384);

        s.ai_endpoint = "http://evil.example.com/v1/chat".to_string();
        assert!(db.save_settings(&s).is_err());
    }

    #[test]
    fn playlist_source_sync_replace_and_migration_work() {
        let db = Database::open_in_memory().unwrap();
        let t1 = sample_track("s1");
        let t2 = sample_track("s2");
        let t3 = sample_track("s3");
        let pl = db.create_playlist("Linked", Some("Spotify")).unwrap();
        db.set_playlist_source(
            &pl.id,
            "spotify_playlist",
            "37i9dQZF1DXcBWIGoYBM5M",
            Some(1700),
        )
        .unwrap();
        db.replace_playlist_tracks(&pl.id, &[t1.clone(), t2.clone(), t1.clone()], Some(1800))
            .unwrap();

        let detail = db.get_playlist_detail(&pl.id).unwrap();
        assert_eq!(detail.tracks.len(), 2);
        assert_eq!(
            detail.playlist.source_kind.as_deref(),
            Some("spotify_playlist")
        );
        assert_eq!(
            detail.playlist.source_id.as_deref(),
            Some("37i9dQZF1DXcBWIGoYBM5M")
        );
        assert_eq!(detail.playlist.last_synced_at, Some(1800));

        db.replace_playlist_track_at(&pl.id, 0, &t3).unwrap();
        assert!(db.replace_playlist_track_at(&pl.id, 1, &t3).is_err());
        let updated = db.get_playlist_detail(&pl.id).unwrap();
        assert_eq!(updated.tracks[0].id, "s3");
        assert_eq!(updated.tracks[1].id, "s2");

        let export = db.export_library().unwrap();
        let db2 = Database::open_in_memory().unwrap();
        db2.import_library(&export).unwrap();
        let imported_pls = db2.list_playlists().unwrap();
        assert_eq!(
            imported_pls[0].source_kind.as_deref(),
            Some("spotify_playlist")
        );
        assert_eq!(
            imported_pls[0].source_id.as_deref(),
            Some("37i9dQZF1DXcBWIGoYBM5M")
        );
        assert_eq!(imported_pls[0].last_synced_at, Some(1800));
    }

    #[test]
    fn migrates_legacy_playlists_table_without_source_columns() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE playlists (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                description TEXT,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );
            INSERT INTO playlists (id, name, description, created_at, updated_at)
            VALUES ('legacy-1', 'Old Crate', NULL, 100, 100);
            "#,
        )
        .unwrap();
        Database::migrate_playlists_columns(&conn).unwrap();
        // Idempotent second run
        Database::migrate_playlists_columns(&conn).unwrap();
        let (kind, sid, synced): (Option<String>, Option<String>, Option<i64>) = conn
            .query_row(
                "SELECT source_kind, source_id, last_synced_at FROM playlists WHERE id = 'legacy-1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert!(kind.is_none() && sid.is_none() && synced.is_none());
    }
}
