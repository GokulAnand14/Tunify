import type {
  LyricLine,
  LyricsResult,
  SearchSuggestions,
  SponsorSegment,
  Track,
} from "@tunify/shared-types";
import { Innertube, Platform, YTNodes } from "youtubei.js/web";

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

function dedupeTracks(tracks: Track[]): Track[] {
  const seen = new Set<string>();
  const out: Track[] = [];
  for (const t of tracks) {
    if (t.id && !seen.has(t.id)) {
      seen.add(t.id);
      out.push(t);
    }
  }
  return out;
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

    if (this.searchCache.size >= 100) this.searchCache.clear();
    this.searchCache.set(key, { at: Date.now(), value: tracks });
    return tracks;
  }

  async getSearchSuggestions(query: string): Promise<SearchSuggestions> {
    const trimmed = query.trim();
    if (!trimmed) return { terms: [], tracks: [] };
    const key = trimmed.toLowerCase();
    const cached = this.suggestCache.get(key);
    if (cached && Date.now() - cached.at < CACHE_TTL_MS) {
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
    if (this.suggestCache.size >= 100) this.suggestCache.clear();
    this.suggestCache.set(key, { at: Date.now(), value: result });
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

  async importSpotifyPlaylist(urlOrId: string): Promise<{
    name: string;
    tracks: Track[];
    sourceTotal: number;
    skippedTracks: string[];
    truncatedAtLimit: boolean;
  }> {
    const extractId = (raw: string): string => {
      const trimmed = raw.trim();
      if (!trimmed) throw new Error("Spotify playlist URL or ID cannot be empty");
      if (trimmed.startsWith("spotify:playlist:")) {
        const id = trimmed.slice("spotify:playlist:".length).split(":")[0]?.trim() ?? "";
        if (/^[A-Za-z0-9]{1,64}$/.test(id)) return id;
        throw new Error("Invalid spotify:playlist URI");
      }
      if (/^https?:\/\//i.test(trimmed)) {
        const parsed = new URL(trimmed);
        const segs = parsed.pathname.split("/").filter(Boolean);
        const idx = segs.indexOf("playlist");
        if (idx >= 0 && segs[idx + 1] && /^[A-Za-z0-9]{1,64}$/.test(segs[idx + 1])) {
          return segs[idx + 1];
        }
        throw new Error("Only Spotify playlist URLs (open.spotify.com/playlist/...) are supported");
      }
      if (/^[A-Za-z0-9]{15,64}$/.test(trimmed)) return trimmed;
      throw new Error("Unrecognized Spotify playlist link");
    };

    let targetInput = urlOrId.trim();
    if (/^https?:\/\/(spotify\.link|spoti\.fi)\//i.test(targetInput)) {
      const res = await this.proxyFetch(targetInput);
      if (res.url) targetInput = res.url;
    }

    const playlistId = extractId(targetInput);
    const resp = await this.proxyFetch(`https://open.spotify.com/embed/playlist/${playlistId}`, {
      headers: { "Accept-Language": "en-US,en;q=0.9" },
    });
    if (!resp.ok) {
      throw new Error(`Spotify returned HTTP ${resp.status}. Make sure the playlist is public.`);
    }

    const html = await resp.text();
    const match = html.match(/<script\s+id=["']__NEXT_DATA__["'][^>]*>([\s\S]*?)<\/script>/i);
    if (!match?.[1]) {
      throw new Error("Could not parse Spotify playlist page");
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
        "Spotify playlist was not found or is private. Only public Spotify playlists can be imported.",
      );
    }

    const entity = pageProps?.state?.data?.entity;
    const rawList = entity?.trackList ?? [];
    if (!entity || rawList.length === 0) {
      throw new Error("This Spotify playlist is empty or private/unavailable.");
    }

    const name = (entity.name || entity.title || "Spotify Playlist").trim();
    const sourceTotal = rawList.length;
    const truncatedAtLimit = sourceTotal >= 100;
    const skippedTracks: string[] = [];
    const items: Array<{ title: string; artists: string[]; durationSecs: number }> = [];

    for (const item of rawList) {
      const title = (item.title ?? "").trim();
      if (!title) continue;
      if (item.entityType && item.entityType !== "track") {
        skippedTracks.push(`${title} (${item.entityType}, unsupported)`);
        continue;
      }
      const artists = (item.subtitle ?? "")
        .replace(/\u00a0/g, " ")
        .split(",")
        .map((s) => s.trim())
        .filter(Boolean);
      const durationSecs = item.duration ? Math.round(item.duration / 1000) : 0;
      items.push({ title, artists, durationSecs });
    }

    const stripFeat = (t: string) =>
      t.replace(/\((?:feat|ft|with)\b[^)]*\)|\[(?:feat|ft|with)\b[^\]]*\]/gi, "").replace(/\s+/g, " ").trim();
    const normTokens = (s: string) => s.toLowerCase().split(/[^a-z0-9]+/i).filter(Boolean);
    const penaltyWords = ["cover", "karaoke", "instrumental", "slowed", "reverb", "nightcore", "8d", "remix", "live", "acoustic", "sped", "tutorial", "reaction", "parody"];

    const scoreCandidate = (
      sp: { title: string; artists: string[]; durationSecs: number },
      cand: Track,
    ): number => {
      const clean = stripFeat(sp.title);
      const spNorm = normTokens(clean).join(" ");
      const candNorm = normTokens(cand.title).join(" ");
      const spToks = normTokens(clean);
      const candToks = normTokens(cand.title);
      if (spToks.length === 0 || candToks.length === 0) return -100;
      if (sp.durationSecs > 0 && cand.duration_secs > 0 && Math.abs(sp.durationSecs - cand.duration_secs) > 180) {
        return -100;
      }
      let score = 0;
      if (candNorm === spNorm) score += 45;
      else if (candNorm.includes(spNorm) || spNorm.includes(candNorm)) score += 30;
      const hits = spToks.filter((t) => candToks.includes(t)).length;
      score += Math.floor((hits * 35) / Math.max(1, spToks.length));

      if (sp.artists.length > 0) {
        const combined = normTokens(
          `${cand.artists.map((a) => a.name).join(" ")} ${cand.title}`,
        ).join(" ");
        const primary = normTokens(sp.artists[0]).join(" ");
        if (primary && combined.includes(primary)) score += 35;
        else if (sp.artists.some((a) => {
          const n = normTokens(a).join(" ");
          return n && combined.includes(n);
        })) score += 18;
        else score -= 40;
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

    const matched: Array<Track | null> = new Array(items.length).fill(null);
    let cursor = 0;
    const worker = async () => {
      while (cursor < items.length) {
        const i = cursor++;
        const sp = items[i];
        const clean = stripFeat(sp.title);
        const primaryArtist = sp.artists[0] ?? "";
        const q = primaryArtist ? `${clean} ${primaryArtist}` : clean;
        const cands = await this.searchMusic(q).catch(() => []);
        let best: Track | null = null;
        let bestScore = 15;
        for (const c of cands) {
          const s = scoreCandidate(sp, c);
          if (s > bestScore) {
            bestScore = s;
            best = c;
          }
        }
        matched[i] = best;
      }
    };
    await Promise.all(Array.from({ length: Math.min(4, items.length) }, () => worker()));

    const tracks: Track[] = [];
    for (let i = 0; i < items.length; i++) {
      const m = matched[i];
      if (m) tracks.push(m);
      else {
        const sp = items[i];
        skippedTracks.push(sp.artists.length ? `${sp.title} — ${sp.artists.join(", ")}` : sp.title);
      }
    }
    if (tracks.length === 0) {
      throw new Error("Could not match any tracks from this Spotify playlist on YouTube Music");
    }
    return { name, tracks, sourceTotal, skippedTracks, truncatedAtLimit };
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
