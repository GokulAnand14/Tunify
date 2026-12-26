import type {
  LyricLine,
  LyricsResult,
  MatchConfidence,
  SearchSuggestions,
  SponsorSegment,
  SpotifyEntityKind,
  SpotifyImportProgress,
  SpotifySkippedItem,
  Track,
} from "@tunify/shared-types";
import { Innertube, Platform, YTNodes } from "youtubei.js/web";
import { dedupeTracks } from "../format";

const USER_AGENT =
  "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

if (!Platform.shim.eval) {
  Platform.shim.eval = async (data) => {
    const fn = new Function(`"use strict"; ${data.output}`);
    return fn();
  };
}

const CACHE_TTL_MS = 5 * 60 * 1000;
const HOME_PERSIST_TTL_MS = 15 * 60 * 1000;
const HOME_STORAGE_KEY = "tunify.web.homeCache.v1";
const SESSION_TTL_MS = 45 * 60 * 1000;

interface CacheEntry<T> {
  at: number;
  value: T;
}

function createProxyFetch(proxyBase = "/api"): typeof fetch {
  return async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
    const rawUrl =
      typeof input === "string"
        ? input
        : input instanceof URL
          ? input.toString()
          : input.url;

    const method = (init?.method ?? (input instanceof Request ? input.method : "GET")).toUpperCase();
    const hdrObj: Record<string, string> = {};
    const srcHeaders = new Headers(
      init?.headers ?? (input instanceof Request ? input.headers : undefined),
    );
    srcHeaders.forEach((value, key) => {
      hdrObj[key] = value;
    });
    if (!hdrObj["user-agent"] && !hdrObj["User-Agent"]) {
      hdrObj["user-agent"] = USER_AGENT;
    }

    let body: BodyInit | undefined = init?.body ?? undefined;
    if (body === undefined && input instanceof Request && method !== "GET" && method !== "HEAD") {
      body = await input.clone().arrayBuffer();
    }

    return fetch(`${proxyBase}/yt-proxy`, {
      method: "POST",
      headers: {
        "x-target-url": rawUrl,
        "x-target-method": method,
        "x-target-headers": JSON.stringify(hdrObj),
      },
      body,
      signal: init?.signal,
    });
  };
}

function pickBestThumb(
  thumbs?: Array<{ url?: string; width?: number; height?: number }>,
): string | undefined {
  if (!thumbs || thumbs.length === 0) return undefined;
  let best = thumbs[0];
  let bestArea = (best?.width ?? 0) * (best?.height ?? 0);
  for (const t of thumbs) {
    const area = (t.width ?? 0) * (t.height ?? 0);
    if (area >= bestArea && t.url) {
      best = t;
      bestArea = area;
    }
  }
  return best?.url;
}

function setBoundedCache<T>(map: Map<string, T>, key: string, value: T, max = 100): void {
  if (map.has(key)) {
    map.delete(key);
  }
  map.set(key, value);
  while (map.size > max) {
    const oldest = map.keys().next().value;
    if (oldest === undefined) break;
    map.delete(oldest);
  }
}

function parseDurationText(raw?: string): number {
  if (!raw) return 0;
  const parts = raw
    .trim()
    .split(":")
    .map((p) => Number.parseInt(p, 10));
  if (parts.some((n) => Number.isNaN(n))) return 0;
  if (parts.length === 2) return parts[0] * 60 + parts[1];
  if (parts.length === 3) return parts[0] * 3600 + parts[1] * 60 + parts[2];
  return 0;
}

function toTrackFromNode(node: unknown): Track | null {
  if (!node || typeof node !== "object") return null;

  if (node instanceof YTNodes.MusicResponsiveListItem) {
    const id = node.id ?? node.endpoint?.payload?.videoId;
    if (!id || (node.item_type && !["song", "video", "non_music_track"].includes(node.item_type))) {
      if (!node.endpoint?.payload?.videoId) return null;
    }
    const videoId = id ?? node.endpoint?.payload?.videoId;
    if (!videoId || typeof videoId !== "string") return null;
    const title = node.title ?? node.flex_columns[0]?.title?.toString() ?? "Unknown track";
    const artistsRaw = node.artists ?? node.authors ?? (node.author ? [node.author] : []);
    const artists = artistsRaw
      .filter((a) => a?.name)
      .map((a) => ({
        id: a.channel_id,
        name: a.name,
      }));
    return {
      id: videoId,
      title,
      artists: artists.length > 0 ? artists : [{ name: "YouTube Music" }],
      album: node.album?.name
        ? { id: node.album.id, title: node.album.name }
        : undefined,
      duration_secs: node.duration?.seconds ?? 0,
      thumbnail_url: pickBestThumb(node.thumbnails),
      source: node.item_type === "video" ? "youtube" : "yt_music",
    };
  }

  if (node instanceof YTNodes.MusicTwoRowItem) {
    const videoId = node.id ?? node.endpoint?.payload?.videoId;
    if (!videoId || !node.endpoint?.payload?.videoId) return null;
    const artistsRaw = node.artists ?? (node.author ? [node.author] : []);
    const artists = artistsRaw
      .filter((a) => a?.name)
      .map((a) => ({ id: a.channel_id, name: a.name }));
    return {
      id: videoId,
      title: node.title?.toString() || "Unknown track",
      artists: artists.length > 0 ? artists : [{ name: node.subtitle?.toString() || "YouTube Music" }],
      duration_secs: 0,
      thumbnail_url: pickBestThumb(node.thumbnail),
      source: "yt_music",
    };
  }

  if (node instanceof YTNodes.PlaylistPanelVideo) {
    if (!node.video_id) return null;
    const artists: Array<{ id?: string; name: string }> = (node.artists ?? [])
      .filter((a) => a?.name)
      .map((a) => ({ id: a.channel_id, name: a.name }));
    if (artists.length === 0 && node.author) {
      artists.push({ name: node.author });
    }
    return {
      id: node.video_id,
      title: node.title?.toString() || "Unknown track",
      artists: artists.length > 0 ? artists : [{ name: "YouTube Music" }],
      album: node.album?.name
        ? { id: node.album.id, title: node.album.name }
        : undefined,
      duration_secs: node.duration?.seconds ?? 0,
      thumbnail_url: pickBestThumb(node.thumbnail),
      source: "yt_music",
    };
  }

  if (node instanceof YTNodes.PlaylistPanelVideoWrapper) {
    return toTrackFromNode(node.primary);
  }

  if (node instanceof YTNodes.PlaylistVideo) {
    if (!node.id) return null;
    return {
      id: node.id,
      title: node.title?.toString() || "Unknown video",
      artists: node.author?.name
        ? [{ id: node.author.id, name: node.author.name }]
        : [{ name: "YouTube" }],
      duration_secs: node.duration?.seconds ?? parseDurationText(node.duration?.text),
      thumbnail_url: pickBestThumb(node.thumbnails),
      source: "youtube",
    };
  }

  return null;
}

function parseLrc(lrc: string): LyricLine[] {
  const lines: LyricLine[] = [];
  const regex = /\[(\d{1,2}):(\d{2})(?:\.(\d{1,3}))?\]/g;

  for (const rawLine of lrc.split(/\r?\n/)) {
    regex.lastIndex = 0;
    const matches = [...rawLine.matchAll(regex)];
    if (matches.length === 0) continue;
    const text = rawLine.replace(regex, "").trim();
    if (!text) continue;
    for (const m of matches) {
      const mins = Number.parseInt(m[1], 10);
      const secs = Number.parseInt(m[2], 10);
      const fracRaw = m[3] ?? "0";
      const frac = Number.parseInt(fracRaw.padEnd(3, "0").slice(0, 3), 10) / 1000;
      const timeSecs = mins * 60 + secs + frac;
      lines.push({ time_secs: timeSecs, text });
    }
  }

  lines.sort((a, b) => a.time_secs - b.time_secs);
  return lines;
}

function extractPlaylistId(input: string): string {
  const trimmed = input.trim();
  if (!trimmed) throw new Error("Playlist URL or ID cannot be empty");
  if (/^https?:\/\//i.test(trimmed)) {
    const parsed = new URL(trimmed);
    const listId = parsed.searchParams.get("list");
    if (listId) return listId;
    throw new Error("URL does not contain a playlist (?list=...) ID");
  }
  return trimmed;
}

const UNSOLICITED_VARIANTS = [
  "slowed",
  "reverb",
  "sped up",
  "speed up",
  "nightcore",
  "8d",
  "karaoke",
  "instrumental",
  "cover",
  "remix",
  "mashup",
  "ringtone",
  "bass boosted",
  "lofi",
];

function normalizeSearchText(s: string): string {
  return s
    .toLowerCase()
    .replace(/[^a-z0-9\s]/g, " ")
    .replace(/\s+/g, " ")
    .trim();
}

function rankSearchTracks(tracks: Track[], rawQuery: string): Track[] {
  const normQ = normalizeSearchText(rawQuery.replace(/\b(top songs|hit songs|hits)\b/gi, ""));
  if (!normQ) return tracks;
  const qTokens = normQ.split(" ").filter((t) => t.length >= 2);

  const scoreOf = (track: Track, originalIndex: number): number => {
    const titleNorm = normalizeSearchText(track.title);
    const artistNorm = normalizeSearchText(track.artists.map((a) => a.name).join(" "));
    const combined = `${titleNorm} ${artistNorm}`;
    let score = Math.max(0, 25 - originalIndex);

    if (titleNorm === normQ) score += 140;
    else if (titleNorm.startsWith(normQ)) score += 80;
    else if (titleNorm.includes(normQ)) score += 55;
    else if (artistNorm === normQ) score += 60;

    if (qTokens.length > 0) {
      let hits = 0;
      for (const tok of qTokens) {
        if (combined.includes(tok)) hits += 1;
      }
      score += hits * 22;
      if (hits === qTokens.length) score += 35;
    }

    for (const tag of UNSOLICITED_VARIANTS) {
      if (titleNorm.includes(tag) && !normQ.includes(tag)) {
        score -= 65;
      }
    }

    if (track.source === "yt_music") score += 10;
    if (track.duration_secs >= 45 && track.duration_secs <= 600) score += 8;
    return score;
  };

  return tracks
    .map((track, idx) => ({ track, idx, score: scoreOf(track, idx) }))
    .sort((a, b) => b.score - a.score || a.idx - b.idx)
    .map((x) => x.track);
}

function trackFromCardShelf(card: YTNodes.MusicCardShelf): Track | null {
  const videoId = card.on_tap?.payload?.videoId;
  if (!videoId || typeof videoId !== "string") return null;
  const title = card.title?.toString().trim() || "Unknown track";
  const subParts = (card.subtitle?.toString() || "")
    .split("•")
    .map((p) => p.trim())
    .filter(Boolean);
  const kind = subParts[0]?.toLowerCase() ?? "";
  const artistName =
    subParts.find((p) => !["song", "video", "single", "ep"].includes(p.toLowerCase()) && !/^\d+:\d+$/.test(p) && !/views/i.test(p)) ||
    "YouTube Music";
  const durPart = subParts.find((p) => /^\d+:\d{2}$/.test(p));
  return {
    id: videoId,
    title,
    artists: [{ name: artistName }],
    duration_secs: parseDurationText(durPart),
    thumbnail_url: pickBestThumb(card.thumbnail?.contents),
    source: kind === "video" ? "youtube" : "yt_music",
  };
}

export class WebYouTubeClient {
  private readonly proxyFetch = createProxyFetch("/api");
  private sessionPromise: Promise<{ yt: Innertube; createdAt: number }> | null = null;
  private searchCache = new Map<string, CacheEntry<Track[]>>();
  private suggestCache = new Map<string, CacheEntry<SearchSuggestions>>();
  private homeCache: CacheEntry<Track[]> | null = null;

  private async getClient(): Promise<Innertube> {
    if (this.sessionPromise) {
      const existing = await this.sessionPromise;
      if (Date.now() - existing.createdAt < SESSION_TTL_MS) {
        return existing.yt;
      }
      this.sessionPromise = null;
    }

    this.sessionPromise = Innertube.create({
      fetch: this.proxyFetch,
      generate_session_locally: true,
      retrieve_player: false,
    })
      .then((yt) => ({ yt, createdAt: Date.now() }))
      .catch((err) => {
        this.sessionPromise = null;
        throw err;
      });

    const res = await this.sessionPromise;
    return res.yt;
  }

  async searchMusic(query: string): Promise<Track[]> {
    const trimmed = query.trim();
    if (!trimmed) return [];
    const key = trimmed.toLowerCase();
    const cached = this.searchCache.get(key);
    if (cached && Date.now() - cached.at < CACHE_TTL_MS) {
      this.searchCache.delete(key);
      this.searchCache.set(key, cached);
      return cached.value;
    }

    const yt = await this.getClient();
    const isTopSongsLookup = /\btop songs\b/i.test(trimmed);
    const cleanArtistQuery = trimmed.replace(/\btop songs\b/gi, "").trim();

    const [songRes, allRes] = await Promise.all([
      yt.music.search(trimmed, { type: "song" }).catch(() => null),
      yt.music.search(isTopSongsLookup ? cleanArtistQuery : trimmed).catch(() => null),
    ]);

    const collected: Track[] = [];

    if (allRes) {
      const topCard = allRes.contents?.find((c) => c instanceof YTNodes.MusicCardShelf);
      if (topCard instanceof YTNodes.MusicCardShelf) {
        const pageType =
          topCard.on_tap?.payload?.browseEndpointContextSupportedConfigs
            ?.browseEndpointContextMusicConfig?.pageType;
        const browseId = topCard.on_tap?.payload?.browseId;
        if (
          browseId &&
          pageType === "MUSIC_PAGE_TYPE_ARTIST" &&
          (isTopSongsLookup ||
            normalizeSearchText(topCard.title?.toString() ?? "").includes(
              normalizeSearchText(cleanArtistQuery),
            ))
        ) {
          try {
            const artistPage = await yt.music.getArtist(browseId);
            for (const sec of artistPage.sections ?? []) {
              if ("contents" in sec && Array.isArray(sec.contents)) {
                for (const item of sec.contents) {
                  const t = toTrackFromNode(item);
                  if (t) collected.push(t);
                }
              }
            }
          } catch {
            // fallback to standard search results below
          }
        } else {
          const cardTrack = trackFromCardShelf(topCard);
          if (cardTrack) collected.push(cardTrack);
        }
      }

      for (const sec of allRes.contents ?? []) {
        if ("contents" in sec && Array.isArray(sec.contents)) {
          for (const item of sec.contents) {
            const t = toTrackFromNode(item);
            if (t) collected.push(t);
          }
        }
      }
    }

    if (songRes) {
      const songItems =
        songRes.songs?.contents ??
        songRes.contents?.flatMap((s) =>
          "contents" in s && Array.isArray(s.contents) ? s.contents : [],
        ) ??
        [];
      for (const item of songItems) {
        const t = toTrackFromNode(item);
        if (t) collected.push(t);
      }
    }

    let tracks = dedupeTracks(collected);

    if (tracks.length === 0) {
      const videoRes = await yt.music.search(trimmed, { type: "video" }).catch(() => null);
      tracks = dedupeTracks(
        (videoRes?.videos?.contents ?? [])
          .map(toTrackFromNode)
          .filter((t): t is Track => t !== null),
      );
    }

    if (!isTopSongsLookup) {
      tracks = rankSearchTracks(tracks, trimmed);
    }

    setBoundedCache(this.searchCache, key, { at: Date.now(), value: tracks }, 100);
    return tracks;
  }

  async getSearchSuggestions(query: string): Promise<SearchSuggestions> {
    const trimmed = query.trim();
    if (!trimmed) return { terms: [], tracks: [] };
    const key = trimmed.toLowerCase();
    const cached = this.suggestCache.get(key);
    if (cached && Date.now() - cached.at < CACHE_TTL_MS) {
      this.suggestCache.delete(key);
      this.suggestCache.set(key, cached);
      return cached.value;
    }

    const yt = await this.getClient();
    const sections = await yt.music.getSearchSuggestions(trimmed);
    const terms: string[] = [];
    const tracks: Track[] = [];

    for (const section of sections) {
      for (const item of section.contents ?? []) {
        if (item instanceof YTNodes.SearchSuggestion) {
          const text = item.suggestion?.toString().trim();
          if (text && !terms.includes(text)) terms.push(text);
        } else {
          const track = toTrackFromNode(item);
          if (track) tracks.push(track);
        }
      }
    }

    const result: SearchSuggestions = {
      terms: terms.slice(0, 8),
      tracks: dedupeTracks(tracks),
    };
    setBoundedCache(this.suggestCache, key, { at: Date.now(), value: result }, 100);
    return result;
  }

  async getHomeRecommendations(): Promise<Track[]> {
    if (this.homeCache && Date.now() - this.homeCache.at < CACHE_TTL_MS) {
      return this.homeCache.value;
    }

    try {
      const raw = localStorage.getItem(HOME_STORAGE_KEY);
      if (raw) {
        const parsed = JSON.parse(raw) as CacheEntry<Track[]>;
        if (Array.isArray(parsed.value) && parsed.value.length > 0 && Date.now() - parsed.at < HOME_PERSIST_TTL_MS) {
          this.homeCache = parsed;
          if (Date.now() - parsed.at > CACHE_TTL_MS) {
            void this.refreshHomeCharts().catch(() => {});
          }
          return parsed.value;
        }
      }
    } catch {
      // ignore storage errors
    }

    return this.refreshHomeCharts();
  }

  private async refreshHomeCharts(): Promise<Track[]> {
    const yt = await this.getClient();
    const collected: Track[] = [];

    try {
      const feed = await yt.music.getHomeFeed();
      for (const sec of feed.sections ?? []) {
        if ("contents" in sec && Array.isArray(sec.contents)) {
          for (const item of sec.contents) {
            const track = toTrackFromNode(item);
            if (track) collected.push(track);
          }
        }
      }
    } catch {
      // fall through to explore / fallback query
    }

    if (collected.length < 10) {
      try {
        const explore = await yt.music.getExplore();
        for (const sec of explore.sections ?? []) {
          if ("contents" in sec && Array.isArray(sec.contents)) {
            for (const item of sec.contents) {
              const track = toTrackFromNode(item);
              if (track) collected.push(track);
            }
          }
        }
      } catch {
        // fall through to search fallback
      }
    }

    if (collected.length < 8) {
      const fallback = await this.searchMusic("top global hits");
      collected.push(...fallback);
    }

    const unique = dedupeTracks(collected).slice(0, 40);
    const entry = { at: Date.now(), value: unique };
    this.homeCache = entry;
    try {
      localStorage.setItem(HOME_STORAGE_KEY, JSON.stringify(entry));
    } catch {
      // ignore storage errors
    }
    return unique;
  }

  async getTrackRadio(videoId: string): Promise<Track[]> {
    const yt = await this.getClient();
    try {
      const panel = await yt.music.getUpNext(videoId, true);
      const tracks = dedupeTracks(
        (panel.contents ?? [])
          .map(toTrackFromNode)
          .filter((t): t is Track => t !== null),
      );
      if (tracks.length > 0) return tracks;
    } catch {
      // fallback to watch_next_feed
    }

    const info = await yt.getInfo(videoId);
    const nextTracks = dedupeTracks(
      (info.watch_next_feed ?? [])
        .map(toTrackFromNode)
        .filter((t): t is Track => t !== null),
    );
    return nextTracks;
  }

  async importYoutubePlaylist(
    urlOrId: string,
  ): Promise<{ name: string; tracks: Track[] }> {
    const playlistId = extractPlaylistId(urlOrId);
    const yt = await this.getClient();

    try {
      const pl = await yt.music.getPlaylist(playlistId);
      const headerTitle =
        pl.header && "title" in pl.header ? pl.header.title?.toString() : undefined;
      const tracks = dedupeTracks(
        pl.items.map(toTrackFromNode).filter((t): t is Track => t !== null),
      );
      if (tracks.length > 0) {
        return { name: headerTitle || "Imported Playlist", tracks };
      }
    } catch {
      // fallback to standard YouTube playlist parser
    }

    const pl = await yt.getPlaylist(playlistId);
    const tracks = dedupeTracks(
      pl.items.map(toTrackFromNode).filter((t): t is Track => t !== null),
    );
    return {
      name: pl.info.title || "Imported Playlist",
      tracks,
    };
  }

  private async matchSpotifyItems(
    parsed: {
      kind: SpotifyEntityKind;
      sourceId?: string;
      name: string;
      items: Array<{ title: string; artists: string[]; durationSecs: number }>;
      skippedTracks: string[];
      skippedItems: SpotifySkippedItem[];
      sourceTotal: number;
      truncatedAtLimit: boolean;
    },
    onProgress?: (progress: SpotifyImportProgress) => void,
  ): Promise<{
    kind: SpotifyEntityKind;
    sourceId?: string;
    name: string;
    tracks: Track[];
    matchedItems: Array<{
      source: { title: string; artists: string[]; durationSecs: number };
      track: Track;
      score: number;
      confidence: MatchConfidence;
      alternatives: Track[];
    }>;
    sourceTotal: number;
    skippedTracks: string[];
    skippedItems: SpotifySkippedItem[];
    truncatedAtLimit: boolean;
  }> {
    const stripFeat = (t: string) =>
      t
        .replace(/\((?:feat|ft|with)\b[^)]*\)|\[(?:feat|ft|with)\b[^\]]*\]/gi, "")
        .replace(/\s+/g, " ")
        .trim();
    const normTokens = (s: string) =>
      s
        .toLowerCase()
        .split(/[^\p{L}\p{N}]+/u)
        .filter(Boolean);
    const penaltyWords = [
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
    const confidenceForScore = (score: number): MatchConfidence =>
      score >= 80 ? "high" : score >= 50 ? "medium" : "low";

    const scoreCandidate = (
      sp: { title: string; artists: string[]; durationSecs: number },
      cand: Track,
    ): number => {
      const clean = stripFeat(sp.title);
      const spToks = normTokens(clean);
      const candToks = normTokens(cand.title);
      const spNorm = spToks.join(" ");
      const candNorm = candToks.join(" ");
      if (spToks.length === 0 || candToks.length === 0) return -100;
      if (
        sp.durationSecs > 0 &&
        cand.duration_secs > 0 &&
        Math.abs(sp.durationSecs - cand.duration_secs) > 180
      ) {
        return -100;
      }
      let score = 0;
      if (candNorm === spNorm) score += 45;
      else if (candNorm.includes(spNorm) || spNorm.includes(candNorm)) score += 30;
      const hits = spToks.filter((t) => candToks.includes(t)).length;
      score += Math.floor((hits * 35) / Math.max(1, spToks.length));

      if (sp.artists.length > 0) {
        const combinedToks = normTokens(
          `${cand.artists.map((a) => a.name).join(" ")} ${cand.title}`,
        );
        const combined = combinedToks.join(" ");
        const primaryToks = normTokens(sp.artists[0]);
        const primary = primaryToks.join(" ");
        const primaryMatched =
          Boolean(primary) &&
          (combined.includes(primary) ||
            (primaryToks.length > 0 && primaryToks.every((t) => combinedToks.includes(t))));
        if (primaryMatched) score += 35;
        else if (
          sp.artists.some((a) => {
            const n = normTokens(a).join(" ");
            return n && combined.includes(n);
          })
        ) {
          score += 18;
        } else {
          score -= 40;
        }
      }

      const rawToks = normTokens(sp.title);
      for (const kw of penaltyWords) {
        if (candToks.includes(kw) && !rawToks.includes(kw)) score -= 35;
      }
      if (sp.durationSecs > 0 && cand.duration_secs > 0) {
        const diff = Math.abs(sp.durationSecs - cand.duration_secs);
        if (diff <= 5) score += 25;
        else if (diff <= 15) score += 15;
        else if (diff <= 30) score += 5;
        else if (diff <= 60) score -= 10;
        else score -= 35;
      }
      if (cand.source === "yt_music") score += 10;
      return score;
    };

    const items = parsed.items;
    const total = items.length;
    onProgress?.({
      phase: "matching",
      completed: 0,
      total,
      playlist_name: parsed.name,
    });

    const results: Array<{
      source: { title: string; artists: string[]; durationSecs: number };
      track: Track;
      score: number;
      confidence: MatchConfidence;
      alternatives: Track[];
    } | null> = new Array(total).fill(null);

    let cursor = 0;
    let completed = 0;
    const worker = async () => {
      while (cursor < total) {
        const i = cursor++;
        const sp = items[i];
        const clean = stripFeat(sp.title);
        const primaryArtist = sp.artists[0] ?? "";
        const q = primaryArtist ? `${clean} ${primaryArtist}` : clean;
        let cands = await this.searchMusic(q).catch(() => []);
        if (cands.length === 0 && clean !== sp.title) {
          const fallbackQ = primaryArtist ? `${sp.title} ${primaryArtist}` : sp.title;
          cands = await this.searchMusic(fallbackQ).catch(() => []);
        }
        const scored = cands
          .map((c) => ({ score: scoreCandidate(sp, c), track: c }))
          .sort((a, b) => b.score - a.score);
        const bestIdx = scored.findIndex((entry) => entry.score > 15);
        if (bestIdx >= 0) {
          const best = scored[bestIdx];
          const seenIds = new Set<string>([best.track.id]);
          const alternatives: Track[] = [];
          for (let j = 0; j < scored.length; j++) {
            if (j === bestIdx) continue;
            const entry = scored[j];
            if (entry.score > -80 && !seenIds.has(entry.track.id)) {
              seenIds.add(entry.track.id);
              alternatives.push(entry.track);
              if (alternatives.length >= 4) break;
            }
          }
          results[i] = {
            source: sp,
            track: best.track,
            score: best.score,
            confidence: confidenceForScore(best.score),
            alternatives,
          };
        }
        completed += 1;
        const label = sp.artists.length ? `${sp.title} — ${sp.artists.join(", ")}` : sp.title;
        onProgress?.({
          phase: "matching",
          completed,
          total,
          label,
          playlist_name: parsed.name,
        });
      }
    };
    await Promise.all(Array.from({ length: Math.min(4, total) }, () => worker()));

    const tracks: Track[] = [];
    const matchedItems: Array<{
      source: { title: string; artists: string[]; durationSecs: number };
      track: Track;
      score: number;
      confidence: MatchConfidence;
      alternatives: Track[];
    }> = [];
    const skippedTracks = [...parsed.skippedTracks];
    const skippedItems = [...parsed.skippedItems];

    for (let i = 0; i < total; i++) {
      const m = results[i];
      if (m) {
        tracks.push(m.track);
        matchedItems.push(m);
      } else {
        const sp = items[i];
        skippedTracks.push(
          sp.artists.length ? `${sp.title} — ${sp.artists.join(", ")}` : sp.title,
        );
        skippedItems.push({
          title: sp.title,
          artists: sp.artists,
          duration_secs: sp.durationSecs,
          reason: "unmatched",
        });
      }
    }
    if (tracks.length === 0) {
      throw new Error("Could not match any tracks from this Spotify source on YouTube Music");
    }
    onProgress?.({
      phase: "saving",
      completed: total,
      total,
      playlist_name: parsed.name,
    });
    return {
      kind: parsed.kind,
      sourceId: parsed.sourceId,
      name: parsed.name,
      tracks,
      matchedItems,
      sourceTotal: parsed.sourceTotal,
      skippedTracks,
      skippedItems,
      truncatedAtLimit: parsed.truncatedAtLimit,
    };
  }

  private splitSpotifyArtists(raw: string): string[] {
    const normalized = raw.replace(/\u00a0/g, " ");
    const sep = normalized.includes(";") ? ";" : ",";
    return normalized
      .split(sep)
      .map((s) => s.trim())
      .filter(Boolean);
  }

  async importSpotifyPlaylist(
    urlOrId: string,
    onProgress?: (progress: SpotifyImportProgress) => void,
  ) {
    onProgress?.({ phase: "fetching", completed: 0, total: 0 });
    const kindFromSeg = (seg?: string): SpotifyEntityKind | null => {
      if (seg === "playlist" || seg === "album" || seg === "track" || seg === "artist") {
        return seg;
      }
      return null;
    };
    const extractTarget = (raw: string): { kind: SpotifyEntityKind; id: string } => {
      const trimmed = raw.trim();
      if (!trimmed) throw new Error("Spotify URL, URI, or ID cannot be empty");
      if (trimmed.startsWith("spotify:")) {
        const parts = trimmed.slice("spotify:".length).split(":");
        const kind = kindFromSeg(parts[0]);
        const id = parts[1]?.trim() ?? "";
        if (kind && /^[A-Za-z0-9]{1,64}$/.test(id)) return { kind, id };
        throw new Error("Invalid or unsupported Spotify URI");
      }
      if (/^https?:\/\//i.test(trimmed)) {
        const parsed = new URL(trimmed);
        const segs = parsed.pathname.split("/").filter(Boolean);
        for (let i = 0; i < segs.length; i++) {
          const kind = kindFromSeg(segs[i]);
          if (kind) {
            const id = segs[i + 1];
            if (id && /^[A-Za-z0-9]{1,64}$/.test(id)) return { kind, id };
            throw new Error(`Missing or invalid Spotify ${kind} ID in URL`);
          }
        }
        throw new Error("Expected a Spotify playlist, album, track, or artist URL");
      }
      if (/^[A-Za-z0-9]{15,64}$/.test(trimmed)) return { kind: "playlist", id: trimmed };
      throw new Error("Unrecognized Spotify link");
    };

    let targetInput = urlOrId.trim();
    if (/^https?:\/\/(spotify\.link|spoti\.fi)\//i.test(targetInput)) {
      const res = await this.proxyFetch(targetInput);
      const finalHeader = res.headers.get("x-final-url")?.trim();
      if (finalHeader) {
        targetInput = finalHeader;
      } else if (res.url && !res.url.includes("/api/yt-proxy")) {
        targetInput = res.url;
      }
    }

    const target = extractTarget(targetInput);
    return this.importSpotifyTarget(target.kind, target.id, onProgress);
  }

  async importSpotifyTarget(
    kind: SpotifyEntityKind,
    entityId: string,
    onProgress?: (progress: SpotifyImportProgress) => void,
  ) {
    onProgress?.({ phase: "fetching", completed: 0, total: 0 });
    const segment = kind === "csv" ? "playlist" : kind;
    const resp = await this.proxyFetch(`https://open.spotify.com/embed/${segment}/${entityId}`, {
      headers: { "Accept-Language": "en-US,en;q=0.9" },
    });
    if (!resp.ok) {
      throw new Error(`Spotify returned HTTP ${resp.status}. Make sure playlists are public.`);
    }

    const html = await resp.text();
    const match = html.match(/<script\s+id=["']__NEXT_DATA__["'][^>]*>([\s\S]*?)<\/script>/i);
    if (!match?.[1]) {
      throw new Error("Could not parse Spotify page");
    }

    const data = JSON.parse(match[1]) as {
      props?: {
        pageProps?: {
          status?: number;
          state?: {
            data?: {
              entity?: {
                type?: string;
                name?: string;
                title?: string;
                subtitle?: string;
                duration?: number;
                artists?: Array<{ name?: string }> | { name?: string };
                trackList?: Array<{
                  title?: string;
                  subtitle?: string;
                  duration?: number;
                  entityType?: string;
                }>;
              };
            };
          };
        };
      };
    };

    const pageProps = data.props?.pageProps;
    if (pageProps?.status && pageProps.status >= 400) {
      throw new Error(
        "Spotify item was not found or is private. Make sure playlists are set to Public.",
      );
    }

    const entity = pageProps?.state?.data?.entity;
    if (!entity) {
      throw new Error("Spotify metadata unavailable. Private playlists cannot be imported.");
    }

    const resolvedKind: SpotifyEntityKind =
      entity.type === "album" ||
      entity.type === "track" ||
      entity.type === "artist" ||
      entity.type === "playlist"
        ? entity.type
        : kind;

    if (resolvedKind === "track") {
      const title = (entity.name || entity.title || "").trim();
      if (!title) throw new Error("Spotify track is missing a title");
      let artists: string[] = [];
      if (Array.isArray(entity.artists)) {
        artists = entity.artists.map((a) => (a.name ?? "").trim()).filter(Boolean);
      } else if (entity.artists && typeof entity.artists === "object" && entity.artists.name) {
        artists = [entity.artists.name.trim()];
      } else if (entity.subtitle) {
        artists = this.splitSpotifyArtists(entity.subtitle);
      }
      const durationSecs = entity.duration ? Math.round(entity.duration / 1000) : 0;
      return this.matchSpotifyItems(
        {
          kind: "track",
          sourceId: entityId,
          name: title,
          items: [{ title, artists, durationSecs }],
          skippedTracks: [],
          skippedItems: [],
          sourceTotal: 1,
          truncatedAtLimit: false,
        },
        onProgress,
      );
    }

    const rawList = entity.trackList ?? [];
    if (rawList.length === 0) {
      throw new Error("This Spotify item is empty or private/unavailable.");
    }

    const rawName = (
      entity.name ||
      entity.title ||
      (resolvedKind === "album"
        ? "Spotify Album"
        : resolvedKind === "artist"
          ? "Spotify Artist"
          : "Spotify Playlist")
    ).trim();
    const name =
      resolvedKind === "artist" && !rawName.toLowerCase().includes("top tracks")
        ? `${rawName} — Top Tracks`
        : rawName;
    const fallbackAlbumArtists =
      resolvedKind === "album" && entity.subtitle
        ? this.splitSpotifyArtists(entity.subtitle)
        : [];
    const sourceTotal = rawList.length;
    const truncatedAtLimit = resolvedKind === "playlist" && sourceTotal >= 100;
    const skippedTracks: string[] = [];
    const skippedItems: SpotifySkippedItem[] = [];
    const items: Array<{ title: string; artists: string[]; durationSecs: number }> = [];

    for (const item of rawList) {
      const title = (item.title ?? "").trim();
      if (!title) continue;
      if (item.entityType && item.entityType !== "track") {
        const reason = `${item.entityType}, unsupported`;
        skippedTracks.push(`${title} (${reason})`);
        skippedItems.push({ title, reason });
        continue;
      }
      let artists = this.splitSpotifyArtists(item.subtitle ?? "");
      if (artists.length === 0 && fallbackAlbumArtists.length > 0) {
        artists = [...fallbackAlbumArtists];
      }
      const durationSecs = item.duration ? Math.round(item.duration / 1000) : 0;
      items.push({ title, artists, durationSecs });
    }

    return this.matchSpotifyItems(
      {
        kind: resolvedKind,
        sourceId: entityId,
        name,
        items,
        skippedTracks,
        skippedItems,
        sourceTotal,
        truncatedAtLimit,
      },
      onProgress,
    );
  }

  async importSpotifyCsv(
    csvContent: string,
    playlistName?: string,
    onProgress?: (progress: SpotifyImportProgress) => void,
  ) {
    const cleaned = csvContent.replace(/^\uFEFF/, "");
    const rows: string[][] = [];
    let row: string[] = [];
    let field = "";
    let inQuotes = false;
    for (let i = 0; i < cleaned.length; i++) {
      const c = cleaned[i];
      if (inQuotes) {
        if (c === '"') {
          if (cleaned[i + 1] === '"') {
            field += '"';
            i++;
          } else {
            inQuotes = false;
          }
        } else {
          field += c;
        }
      } else if (c === '"' && field.length === 0) {
        inQuotes = true;
      } else if (c === ",") {
        row.push(field.trim());
        field = "";
      } else if (c === "\r" || c === "\n") {
        if (c === "\r" && cleaned[i + 1] === "\n") i++;
        row.push(field.trim());
        field = "";
        if (row.some((cell) => cell.length > 0)) rows.push(row);
        row = [];
      } else {
        field += c;
      }
    }
    row.push(field.trim());
    if (row.some((cell) => cell.length > 0)) rows.push(row);

    if (rows.length < 2) {
      throw new Error("CSV file must include a header row and at least one track row");
    }
    const headers = rows[0].map((h) => h.toLowerCase());
    const findCol = (names: string[]) => headers.findIndex((h) => names.includes(h));
    const titleCol = findCol(["track name", "title", "track", "name", "song"]);
    if (titleCol < 0) {
      throw new Error("CSV is missing a track title column (expected 'Track Name' or 'Title')");
    }
    const artistCol = findCol(["artist name(s)", "artist name", "artist(s)", "artists", "artist"]);
    const durationCol = findCol([
      "duration (ms)",
      "track duration (ms)",
      "duration_ms",
      "duration",
      "length",
    ]);
    const isMs = durationCol >= 0 && headers[durationCol].includes("ms");

    const parseDur = (raw: string): number => {
      const t = raw.trim();
      if (!t) return 0;
      if (t.includes(":")) {
        const parts = t.split(":").map((p) => Number.parseInt(p.trim(), 10));
        if (parts.some((n) => !Number.isFinite(n) || n < 0)) return 0;
        return parts.reduce((acc, n) => acc * 60 + n, 0);
      }
      const n = Number.parseFloat(t);
      if (!Number.isFinite(n) || n <= 0) return 0;
      return isMs || n > 14400 ? Math.round(n / 1000) : Math.round(n);
    };

    const dataRows = rows.slice(1);
    const truncatedAtLimit = dataRows.length > 5000;
    const items: Array<{ title: string; artists: string[]; durationSecs: number }> = [];
    for (const r of dataRows.slice(0, 5000)) {
      const title = (r[titleCol] ?? "").trim();
      if (!title) continue;
      const artists = artistCol >= 0 ? this.splitSpotifyArtists(r[artistCol] ?? "") : [];
      const durationSecs = durationCol >= 0 ? parseDur(r[durationCol] ?? "") : 0;
      items.push({ title, artists, durationSecs });
    }
    if (items.length === 0) {
      throw new Error("No valid tracks were found in the CSV file");
    }

    return this.matchSpotifyItems(
      {
        kind: "csv",
        name: playlistName?.trim() || "Spotify CSV Import",
        items,
        skippedTracks: [],
        skippedItems: [],
        sourceTotal: items.length,
        truncatedAtLimit,
      },
      onProgress,
    );
  }

  async fetchSponsorBlockSegments(videoId: string): Promise<SponsorSegment[]> {
    const categories = encodeURIComponent(
      JSON.stringify(["sponsor", "intro", "outro", "selfpromo", "music_offtopic"]),
    );
    const targetUrl = `https://sponsor.ajay.app/api/skipSegments?videoID=${encodeURIComponent(videoId)}&categories=${categories}`;

    try {
      const resp = await this.proxyFetch(targetUrl);
      if (!resp.ok) return [];
      const entries = (await resp.json()) as Array<{
        segment?: [number, number];
        category?: string;
      }>;
      return entries
        .filter(
          (e) =>
            Array.isArray(e.segment) &&
            e.segment.length === 2 &&
            e.segment[1] > e.segment[0] &&
            e.segment[0] >= 0,
        )
        .map((e) => ({
          start_secs: e.segment![0],
          end_secs: e.segment![1],
          category: e.category ?? "sponsor",
        }));
    } catch {
      return [];
    }
  }

  async fetchLyricsForTrack(track: Track): Promise<LyricsResult> {
    const artist = track.artists[0]?.name ?? "";
    const exactParams = new URLSearchParams({
      track_name: track.title,
      artist_name: artist,
    });
    if (track.album?.title) exactParams.set("album_name", track.album.title);
    if (track.duration_secs > 0) exactParams.set("duration", String(track.duration_secs));

    try {
      const exactResp = await this.proxyFetch(
        `https://lrclib.net/api/get?${exactParams.toString()}`,
      );
      if (exactResp.ok) {
        const data = (await exactResp.json()) as {
          syncedLyrics?: string;
          plainLyrics?: string;
        };
        const synced = data.syncedLyrics ? parseLrc(data.syncedLyrics) : [];
        if (synced.length > 0 || data.plainLyrics) {
          return {
            track_id: track.id,
            synced_lines: synced,
            plain_lyrics: data.plainLyrics || undefined,
            source: "lrclib",
          };
        }
      }
    } catch {
      // fall through to search
    }

    try {
      const q = artist ? `${artist} ${track.title}` : track.title;
      const searchResp = await this.proxyFetch(
        `https://lrclib.net/api/search?q=${encodeURIComponent(q)}`,
      );
      if (searchResp.ok) {
        const items = (await searchResp.json()) as Array<{
          syncedLyrics?: string;
          plainLyrics?: string;
        }>;
        const best = items.find((i) => i.syncedLyrics || i.plainLyrics);
        if (best) {
          const synced = best.syncedLyrics ? parseLrc(best.syncedLyrics) : [];
          return {
            track_id: track.id,
            synced_lines: synced,
            plain_lyrics: best.plainLyrics || undefined,
            source: "lrclib",
          };
        }
      }
    } catch {
      // fall through to none
    }

    return {
      track_id: track.id,
      synced_lines: [],
      source: "none",
    };
  }
}
