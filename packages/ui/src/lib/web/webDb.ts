import type {
  AppSettings,
  LyricsResult,
  Playlist,
  PlaylistDetail,
  RepeatMode,
  Track,
} from "@tunify/shared-types";

export interface PersistedPlaybackSession {
  queue: Track[];
  queue_index?: number;
  position_secs: number;
  repeat: RepeatMode;
  shuffle: boolean;
  volume: number;
}

export interface CachedAudioEntry {
  videoId: string;
  ext: string;
  mime: string;
  bytes: ArrayBuffer;
  sizeBytes: number;
  updatedAt: number;
}

interface LikeRecord {
  id: string;
  track: Track;
  likedAt: number;
}

interface HistoryRecord {
  id: string;
  track: Track;
  playedAt: number;
}

interface PlaylistRecord {
  id: string;
  name: string;
  description?: string;
  createdAt: number;
  updatedAt: number;
  tracks: Track[];
}

interface LibraryExportPayload {
  version: number;
  exported_at: number;
  liked_tracks: Track[];
  playlists: PlaylistDetail[];
}

const DB_NAME = "tunify-web-db";
const DB_VERSION = 1;
const STORES = ["likes", "history", "playlists", "lyrics", "audioCache", "kv"] as const;

export const DEFAULT_WEB_SETTINGS: AppSettings = {
  ai_enabled: false,
  nvidia_api_key_set: false,
  ai_model: "minimaxai/minimax-m3.1-flash",
  ai_endpoint: "https://integrate.api.nvidia.com/v1/chat/completions",
  sponsorblock_enabled: true,
  preferred_audio_quality: "high",
  cache_max_mb: 1024,
};

function nowUnix(): number {
  return Math.floor(Date.now() / 1000);
}

function makeUuid(): string {
  if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  return `pl-${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
}

function toPlain<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

export class WebDatabase {
  private dbPromise: Promise<IDBDatabase | null> | null = null;
  private memLikes = new Map<string, LikeRecord>();
  private memHistory = new Map<string, HistoryRecord>();
  private memPlaylists = new Map<string, PlaylistRecord>();
  private memLyrics = new Map<string, LyricsResult>();
  private memAudio = new Map<string, CachedAudioEntry>();
  private memKv = new Map<string, unknown>();

  private openDb(): Promise<IDBDatabase | null> {
    if (this.dbPromise) return this.dbPromise;
    if (typeof indexedDB === "undefined") {
      this.dbPromise = Promise.resolve(null);
      return this.dbPromise;
    }
    this.dbPromise = new Promise<IDBDatabase | null>((resolve) => {
      try {
        const req = indexedDB.open(DB_NAME, DB_VERSION);
        req.onupgradeneeded = () => {
          const db = req.result;
          if (!db.objectStoreNames.contains("likes")) {
            db.createObjectStore("likes", { keyPath: "id" });
          }
          if (!db.objectStoreNames.contains("history")) {
            db.createObjectStore("history", { keyPath: "id" });
          }
          if (!db.objectStoreNames.contains("playlists")) {
            db.createObjectStore("playlists", { keyPath: "id" });
          }
          if (!db.objectStoreNames.contains("lyrics")) {
            db.createObjectStore("lyrics", { keyPath: "track_id" });
          }
          if (!db.objectStoreNames.contains("audioCache")) {
            db.createObjectStore("audioCache", { keyPath: "videoId" });
          }
          if (!db.objectStoreNames.contains("kv")) {
            db.createObjectStore("kv", { keyPath: "key" });
          }
        };
        req.onsuccess = () => resolve(req.result);
        req.onerror = () => resolve(null);
      } catch {
        resolve(null);
      }
    });
    return this.dbPromise;
  }

  private async getAll<T>(storeName: (typeof STORES)[number]): Promise<T[] | null> {
    const db = await this.openDb();
    if (!db) return null;
    return new Promise((resolve) => {
      try {
        const tx = db.transaction(storeName, "readonly");
        const req = tx.objectStore(storeName).getAll();
        req.onsuccess = () => resolve((req.result ?? []) as T[]);
        req.onerror = () => resolve(null);
      } catch {
        resolve(null);
      }
    });
  }

  private async getOne<T>(
    storeName: (typeof STORES)[number],
    key: string,
  ): Promise<T | undefined> {
    const db = await this.openDb();
    if (!db) return undefined;
    return new Promise((resolve) => {
      try {
        const tx = db.transaction(storeName, "readonly");
        const req = tx.objectStore(storeName).get(key);
        req.onsuccess = () => resolve(req.result as T | undefined);
        req.onerror = () => resolve(undefined);
      } catch {
        resolve(undefined);
      }
    });
  }

  private async putOne(storeName: (typeof STORES)[number], value: unknown): Promise<void> {
    const db = await this.openDb();
    if (!db) return;
    await new Promise<void>((resolve) => {
      try {
        const tx = db.transaction(storeName, "readwrite");
        tx.objectStore(storeName).put(value);
        tx.oncomplete = () => resolve();
        tx.onerror = () => {
          console.warn(`[TunifyWebDB] putOne failed on ${storeName}:`, tx.error);
          resolve();
        };
      } catch (err) {
        console.warn(`[TunifyWebDB] putOne threw on ${storeName}:`, err);
        resolve();
      }
    });
  }

  private async deleteOne(storeName: (typeof STORES)[number], key: string): Promise<void> {
    const db = await this.openDb();
    if (!db) return;
    await new Promise<void>((resolve) => {
      try {
        const tx = db.transaction(storeName, "readwrite");
        tx.objectStore(storeName).delete(key);
        tx.oncomplete = () => resolve();
        tx.onerror = () => resolve();
      } catch {
        resolve();
      }
    });
  }

  private async clearStore(storeName: (typeof STORES)[number]): Promise<void> {
    const db = await this.openDb();
    if (!db) return;
    await new Promise<void>((resolve) => {
      try {
        const tx = db.transaction(storeName, "readwrite");
        tx.objectStore(storeName).clear();
        tx.oncomplete = () => resolve();
        tx.onerror = () => resolve();
      } catch {
        resolve();
      }
    });
  }

  async toggleLike(track: Track): Promise<boolean> {
    const plainTrack = toPlain(track);
    const existing =
      (await this.getOne<LikeRecord>("likes", plainTrack.id)) ?? this.memLikes.get(plainTrack.id);
    if (existing) {
      this.memLikes.delete(plainTrack.id);
      await this.deleteOne("likes", plainTrack.id);
      return false;
    }
    const rec: LikeRecord = { id: plainTrack.id, track: plainTrack, likedAt: Date.now() };
    this.memLikes.set(plainTrack.id, rec);
    await this.putOne("likes", rec);
    return true;
  }

  async likeTrack(track: Track): Promise<void> {
    const plainTrack = toPlain(track);
    const rec: LikeRecord = { id: plainTrack.id, track: plainTrack, likedAt: Date.now() };
    this.memLikes.set(plainTrack.id, rec);
    await this.putOne("likes", rec);
  }

  async listLikedTracks(): Promise<Track[]> {
    const rows = await this.getAll<LikeRecord>("likes");
    const list = rows ?? Array.from(this.memLikes.values());
    return list.sort((a, b) => b.likedAt - a.likedAt).map((r) => r.track);
  }

  async recordPlay(track: Track): Promise<void> {
    const plainTrack = toPlain(track);
    const rec: HistoryRecord = { id: plainTrack.id, track: plainTrack, playedAt: Date.now() };
    this.memHistory.set(plainTrack.id, rec);
    await this.putOne("history", rec);
  }

  async listHistory(limit = 40): Promise<Track[]> {
    const rows = await this.getAll<HistoryRecord>("history");
    const list = rows ?? Array.from(this.memHistory.values());
    return list
      .sort((a, b) => b.playedAt - a.playedAt)
      .slice(0, limit)
      .map((r) => r.track);
  }

  async clearHistory(): Promise<void> {
    this.memHistory.clear();
    await this.clearStore("history");
  }

  async listPlaylists(): Promise<Playlist[]> {
    const rows = await this.getAll<PlaylistRecord>("playlists");
    const list = rows ?? Array.from(this.memPlaylists.values());
    return list
      .sort((a, b) => b.updatedAt - a.updatedAt)
      .map((r) => ({
        id: r.id,
        name: r.name,
        description: r.description,
        track_count: r.tracks.length,
        created_at: r.createdAt,
        updated_at: r.updatedAt,
      }));
  }

  async createPlaylist(name: string, description?: string): Promise<Playlist> {
    const trimmed = name.trim();
    if (!trimmed) throw new Error("Playlist name cannot be empty");
    const now = nowUnix();
    const rec: PlaylistRecord = {
      id: makeUuid(),
      name: trimmed,
      description: description?.trim() || undefined,
      createdAt: now,
      updatedAt: now,
      tracks: [],
    };
    this.memPlaylists.set(rec.id, rec);
    await this.putOne("playlists", rec);
    return {
      id: rec.id,
      name: rec.name,
      description: rec.description,
      track_count: 0,
      created_at: rec.createdAt,
      updated_at: rec.updatedAt,
    };
  }

  async deletePlaylist(playlistId: string): Promise<void> {
    this.memPlaylists.delete(playlistId);
    await this.deleteOne("playlists", playlistId);
  }

  async getPlaylistDetail(playlistId: string): Promise<PlaylistDetail> {
    const rec =
      (await this.getOne<PlaylistRecord>("playlists", playlistId)) ??
      this.memPlaylists.get(playlistId);
    if (!rec) throw new Error("Playlist not found");
    return {
      playlist: {
        id: rec.id,
        name: rec.name,
        description: rec.description,
        track_count: rec.tracks.length,
        created_at: rec.createdAt,
        updated_at: rec.updatedAt,
      },
      tracks: rec.tracks,
    };
  }

  async addTrackToPlaylist(playlistId: string, track: Track): Promise<void> {
    const plainTrack = toPlain(track);
    const rec =
      (await this.getOne<PlaylistRecord>("playlists", playlistId)) ??
      this.memPlaylists.get(playlistId);
    if (!rec) throw new Error("Playlist not found");
    if (!rec.tracks.some((t) => t.id === plainTrack.id)) {
      rec.tracks = [...rec.tracks, plainTrack];
      rec.updatedAt = nowUnix();
      this.memPlaylists.set(rec.id, rec);
      await this.putOne("playlists", toPlain(rec));
    }
  }

  async removeTrackFromPlaylist(playlistId: string, position: number): Promise<void> {
    const rec =
      (await this.getOne<PlaylistRecord>("playlists", playlistId)) ??
      this.memPlaylists.get(playlistId);
    if (!rec) throw new Error("Playlist not found");
    if (position >= 0 && position < rec.tracks.length) {
      const next = [...rec.tracks];
      next.splice(position, 1);
      rec.tracks = next;
      rec.updatedAt = nowUnix();
      this.memPlaylists.set(rec.id, rec);
      await this.putOne("playlists", rec);
    }
  }

  async exportLibraryJson(): Promise<string> {
    const likedTracks = await this.listLikedTracks();
    const playlistsMeta = await this.listPlaylists();
    const playlists: PlaylistDetail[] = [];
    for (const meta of playlistsMeta) {
      playlists.push(await this.getPlaylistDetail(meta.id));
    }
    const payload: LibraryExportPayload = {
      version: 1,
      exported_at: nowUnix(),
      liked_tracks: likedTracks,
      playlists,
    };
    return JSON.stringify(payload, null, 2);
  }

  async importLibraryJson(json: string): Promise<number> {
    const parsed = JSON.parse(json) as Partial<LibraryExportPayload>;
    let count = 0;
    for (const track of parsed.liked_tracks ?? []) {
      if (track && typeof track.id === "string") {
        await this.likeTrack(track);
        count++;
      }
    }
    for (const detail of parsed.playlists ?? []) {
      if (!detail?.playlist?.name) continue;
      const created = await this.createPlaylist(detail.playlist.name, detail.playlist.description);
      for (const track of detail.tracks ?? []) {
        if (track && typeof track.id === "string") {
          await this.addTrackToPlaylist(created.id, track);
          count++;
        }
      }
    }
    return count;
  }

  async getCachedLyrics(trackId: string): Promise<LyricsResult | undefined> {
    return (await this.getOne<LyricsResult>("lyrics", trackId)) ?? this.memLyrics.get(trackId);
  }

  async saveCachedLyrics(result: LyricsResult): Promise<void> {
    const plain = toPlain(result);
    this.memLyrics.set(plain.track_id, plain);
    await this.putOne("lyrics", plain);
  }

  async getCachedAudio(videoId: string): Promise<CachedAudioEntry | undefined> {
    return (
      (await this.getOne<CachedAudioEntry>("audioCache", videoId)) ??
      this.memAudio.get(videoId)
    );
  }

  async hasCachedAudio(videoId: string): Promise<boolean> {
    const entry = await this.getCachedAudio(videoId);
    return Boolean(entry && entry.sizeBytes > 0);
  }

  async storeCachedAudio(
    videoId: string,
    ext: string,
    bytes: Uint8Array,
    maxMb: number,
  ): Promise<void> {
    const mime = ext === "webm" ? "audio/webm" : "audio/mp4";
    const copy = new Uint8Array(bytes.byteLength);
    copy.set(bytes);
    const entry: CachedAudioEntry = {
      videoId,
      ext,
      mime,
      bytes: copy.buffer,
      sizeBytes: copy.byteLength,
      updatedAt: Date.now(),
    };
    this.memAudio.set(videoId, entry);
    await this.putOne("audioCache", entry);
    await this.enforceAudioCacheLimit(maxMb, videoId);
  }

  private async enforceAudioCacheLimit(maxMb: number, keepVideoId: string): Promise<void> {
    const limitBytes = Math.max(16, maxMb) * 1024 * 1024;
    const rows = await this.getAll<CachedAudioEntry>("audioCache");
    const entries = rows ?? Array.from(this.memAudio.values());
    let total = entries.reduce((sum, e) => sum + e.sizeBytes, 0);
    if (total <= limitBytes) return;

    const sorted = [...entries].sort((a, b) => a.updatedAt - b.updatedAt);
    for (const item of sorted) {
      if (total <= limitBytes) break;
      if (item.videoId === keepVideoId) continue;
      this.memAudio.delete(item.videoId);
      await this.deleteOne("audioCache", item.videoId);
      total -= item.sizeBytes;
    }
  }

  async getAudioCacheStats(): Promise<{ totalBytes: number; count: number }> {
    const rows = await this.getAll<CachedAudioEntry>("audioCache");
    const entries = rows ?? Array.from(this.memAudio.values());
    return {
      totalBytes: entries.reduce((sum, e) => sum + e.sizeBytes, 0),
      count: entries.length,
    };
  }

  async clearAudioCache(): Promise<void> {
    this.memAudio.clear();
    await this.clearStore("audioCache");
  }

  async loadSettings(): Promise<AppSettings> {
    const row =
      (await this.getOne<{ key: string; value: AppSettings }>("kv", "settings")) ??
      (this.memKv.get("settings") as { key: string; value: AppSettings } | undefined);
    const keyRow =
      (await this.getOne<{ key: string; value: string }>("kv", "nvidiaApiKey")) ??
      (this.memKv.get("nvidiaApiKey") as { key: string; value: string } | undefined);
    const merged: AppSettings = {
      ...DEFAULT_WEB_SETTINGS,
      ...(row?.value ?? {}),
      nvidia_api_key_set: Boolean(keyRow?.value),
    };
    return merged;
  }

  async saveSettings(settings: AppSettings, nvidiaApiKey?: string): Promise<AppSettings> {
    if (nvidiaApiKey !== undefined && nvidiaApiKey.trim()) {
      const rec = { key: "nvidiaApiKey", value: nvidiaApiKey.trim() };
      this.memKv.set("nvidiaApiKey", rec);
      await this.putOne("kv", rec);
    }
    const key = await this.getNvidiaApiKey();
    const saved: AppSettings = toPlain({
      ...DEFAULT_WEB_SETTINGS,
      ...settings,
      nvidia_api_key_set: Boolean(key),
    });
    const rec = { key: "settings", value: saved };
    this.memKv.set("settings", rec);
    await this.putOne("kv", rec);
    return saved;
  }

  async getNvidiaApiKey(): Promise<string | undefined> {
    const row =
      (await this.getOne<{ key: string; value: string }>("kv", "nvidiaApiKey")) ??
      (this.memKv.get("nvidiaApiKey") as { key: string; value: string } | undefined);
    return row?.value;
  }

  async clearNvidiaApiKey(): Promise<AppSettings> {
    this.memKv.delete("nvidiaApiKey");
    await this.deleteOne("kv", "nvidiaApiKey");
    const cur = await this.loadSettings();
    const updated = { ...cur, nvidia_api_key_set: false };
    await this.saveSettings(updated);
    return updated;
  }

  async loadPlaybackSession(): Promise<PersistedPlaybackSession | undefined> {
    const row =
      (await this.getOne<{ key: string; value: PersistedPlaybackSession }>(
        "kv",
        "playbackSession",
      )) ??
      (this.memKv.get("playbackSession") as
        | { key: string; value: PersistedPlaybackSession }
        | undefined);
    return row?.value;
  }

  async savePlaybackSession(session: PersistedPlaybackSession): Promise<void> {
    const rec = { key: "playbackSession", value: toPlain(session) };
    this.memKv.set("playbackSession", rec);
    await this.putOne("kv", rec);
  }

  async clearLibrary(): Promise<void> {
    this.memLikes.clear();
    this.memHistory.clear();
    this.memPlaylists.clear();
    this.memLyrics.clear();
    await Promise.all([
      this.clearStore("likes"),
      this.clearStore("history"),
      this.clearStore("playlists"),
      this.clearStore("lyrics"),
    ]);
  }

  async factoryReset(): Promise<AppSettings> {
    await this.clearLibrary();
    await this.clearAudioCache();
    this.memKv.clear();
    await this.clearStore("kv");
    return { ...DEFAULT_WEB_SETTINGS };
  }
}
