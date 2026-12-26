import { base64ToU8, u8ToBase64 as bgU8ToBase64 } from "bgutils-js/utils";
import { NextRequestPolicy, StreamProtectionStatus, UMPPartId, VideoPlaybackAbrRequest } from "googlevideo/protos";
import { SabrStream } from "googlevideo/sabr-stream";
import type { SabrFormat } from "googlevideo/shared-types";
import { UmpReader } from "googlevideo/ump";
import { buildSabrFormat, decodePart, EnabledTrackTypes } from "googlevideo/utils";
import type { AudioQuality } from "@tunify/shared-types";
import { Constants, Innertube, Platform, YTNodes } from "youtubei.js/web";
import { getTunifyTransport } from "./bridge";
import { tunifyApi } from "./api";
import { mintMobilePoToken, warmMobilePoToken } from "./mobilePoToken";

// Keep proxy User-Agent aligned with BotGuardWorker and LocalProxyServer.
const WEB_USER_AGENT =
  "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

Platform.shim.eval = async (data) => {
  const fn = new Function(`"use strict"; ${data.output}`);
  return fn();
};

export interface SabrIngestMetadata {
  codec: string;
  bitrate_kbps: number;
  source_host: string;
  format: string;
}

interface WarmedContext {
  innertube: Innertube;
  proxyFetch: typeof fetch;
  proxyBaseUrl: string;
  createdAt: number;
}

let warmPromise: Promise<WarmedContext> | null = null;
let activeAbort: AbortController | null = null;
let prefetchAbort: AbortController | null = null;
let prefetchingVideoId: string | null = null;

function withTimeout<T>(
  promise: Promise<T>,
  ms: number,
  label: string,
  abortCtrl?: AbortController,
): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const timer = setTimeout(() => {
      abortCtrl?.abort(new DOMException(`${label} timed out`, "TimeoutError"));
      reject(new Error(`${label} timed out`));
    }, ms);
    promise.then(
      (val) => {
        clearTimeout(timer);
        resolve(val);
      },
      (err) => {
        clearTimeout(timer);
        reject(err);
      },
    );
  });
}

function createProxyFetch(
  proxyBaseUrl: string,
  defaultHeaders?: Record<string, string>,
): typeof fetch {
  return async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
    const rawUrl =
      typeof input === "string"
        ? input
        : input instanceof URL
          ? input.toString()
          : input.url;

    const method = (init?.method ?? (input instanceof Request ? input.method : "GET")).toUpperCase();
    const hdrObj: Record<string, string> = {};

    if (defaultHeaders) {
      for (const [k, v] of Object.entries(defaultHeaders)) {
        if (v) hdrObj[k] = v;
      }
    }

    const srcHeaders = new Headers(
      init?.headers ?? (input instanceof Request ? input.headers : undefined),
    );
    srcHeaders.forEach((value, key) => {
      hdrObj[key] = value;
    });
    if (!hdrObj["user-agent"] && !hdrObj["User-Agent"]) {
      hdrObj["user-agent"] = WEB_USER_AGENT;
    }

    let body: BodyInit | undefined = init?.body ?? undefined;
    if (body === undefined && input instanceof Request && method !== "GET" && method !== "HEAD") {
      body = await input.clone().arrayBuffer();
    }

    return fetch(`${proxyBaseUrl}/yt-proxy`, {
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

function isCommandUnavailableError(err: unknown): boolean {
  const msg = (err instanceof Error ? err.message : String(err)).toLowerCase();
  return (
    msg.includes("not supported") ||
    msg.includes("not found") ||
    msg.includes("unknown command") ||
    msg.includes("not configured")
  );
}

function createWebViewSabrFetch(fallbackFetch: typeof fetch): typeof fetch {
  let reqCount = 0;
  return async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
    const rawUrl =
      typeof input === "string"
        ? input
        : input instanceof URL
          ? input.toString()
          : input.url;

    const method = (init?.method ?? (input instanceof Request ? input.method : "GET")).toUpperCase();
    if (method !== "POST" || !rawUrl.includes("googlevideo.com/videoplayback")) {
      return fallbackFetch(input, init);
    }

    const hdrObj: Record<string, string> = {};
    const srcHeaders = new Headers(
      init?.headers ?? (input instanceof Request ? input.headers : undefined),
    );
    srcHeaders.forEach((value, key) => {
      hdrObj[key] = value;
    });

    let bodyU8: Uint8Array<ArrayBufferLike> = new Uint8Array(0);
    const rawBody = init?.body;
    if (rawBody instanceof Uint8Array) {
      bodyU8 = rawBody;
    } else if (ArrayBuffer.isView(rawBody)) {
      bodyU8 = new Uint8Array(rawBody.buffer, rawBody.byteOffset, rawBody.byteLength);
    } else if (rawBody instanceof ArrayBuffer) {
      bodyU8 = new Uint8Array(rawBody);
    } else if (typeof rawBody === "string") {
      bodyU8 = new TextEncoder().encode(rawBody);
    } else if (rawBody === undefined && input instanceof Request) {
      bodyU8 = new Uint8Array(await input.clone().arrayBuffer());
    }

    if (init?.signal?.aborted) {
      throw new DOMException("Aborted", "AbortError");
    }

    let rawResp: string;
    try {
      rawResp = await tunifyApi.sabrFetch(
        JSON.stringify({
          url: rawUrl,
          headers: hdrObj,
          bodyB64: bgU8ToBase64(bodyU8),
        }),
      );
    } catch (err) {
      if (isCommandUnavailableError(err)) {
        return fallbackFetch(input, init);
      }
      throw err;
    }

    if (init?.signal?.aborted) {
      throw new DOMException("Aborted", "AbortError");
    }

    const parsed = JSON.parse(rawResp) as {
      status: number;
      statusText?: string;
      contentType?: string;
      bodyB64: string;
    };
    const bytes = base64ToU8(parsed.bodyB64 || "");
    reqCount += 1;
    const isDev = Boolean((import.meta as { env?: { DEV?: boolean } }).env?.DEV);
    if (isDev && reqCount <= 6) {
      try {
        const parts: string[] = [];
        const ur = new UmpReader({
          onPart: (t, d) => {
            let extra = "";
            if (t === UMPPartId.STREAM_PROTECTION_STATUS) {
              const s = decodePart(d.chunks, StreamProtectionStatus);
              extra = ` sps=${s?.status}`;
            } else if (t === UMPPartId.NEXT_REQUEST_POLICY) {
              const p = decodePart(d.chunks, NextRequestPolicy);
              extra = ` backoff=${p?.backoffTimeMs} cookieLen=${p?.playbackCookie?.length ?? 0}`;
            }
            parts.push(`${UMPPartId[t] ?? t}(${d.getLength()}${extra})`);
          },
        });
        await ur.feed(bytes);
        console.info(`[TunifySABR] webview resp #${reqCount} status=${parsed.status} bytes=${bytes.byteLength} parts=[${parts.join(", ")}]`);
      } catch {
        // diagnostic only
      }
    }
    return new Response(bytes.slice(), {
      status: parsed.status,
      statusText: parsed.statusText ?? "",
      headers: {
        "content-type": parsed.contentType || "application/vnd.yt-ump",
      },
    });
  };
}

async function initWarmedContext(proxyBaseUrl: string): Promise<WarmedContext> {
  const proxyFetch = createProxyFetch(proxyBaseUrl);
  const innertube = await Innertube.create({
    fetch: proxyFetch,
    generate_session_locally: false,
  });

  return {
    innertube,
    proxyFetch,
    proxyBaseUrl,
    createdAt: Date.now(),
  };
}

export function warmSabrSession(proxyBaseUrl: string): Promise<WarmedContext> {
  const kind = getTunifyTransport().kind;
  if (kind === "web" || kind === "capacitor") {
    void warmMobilePoToken(proxyBaseUrl).catch(() => {});
  }
  if (!warmPromise) {
    warmPromise = initWarmedContext(proxyBaseUrl).catch((err) => {
      warmPromise = null;
      throw err;
    });
  }
  return warmPromise;
}

function pickFormatForQuality(formats: SabrFormat[], quality: AudioQuality): SabrFormat | undefined {
  const audioOnly = formats.filter((f) => f.hasAudio && !f.hasVideo);
  if (audioOnly.length === 0) return undefined;

  const mp4 = audioOnly.filter((f) => f.mimeType?.includes("audio/mp4"));
  const pool = mp4.length > 0 ? mp4 : audioOnly;
  const sorted = [...pool].sort((a, b) => a.bitrate - b.bitrate);

  if (quality === "low") return sorted[0];
  if (quality === "medium") {
    return sorted.reduce((best, cur) =>
      Math.abs(cur.bitrate - 128_000) < Math.abs(best.bitrate - 128_000) ? cur : best,
    );
  }
  return sorted[sorted.length - 1];
}

const PLAYER_CACHE_TTL_MS = 10 * 60 * 1000;
const playerResponseCache = new Map<string, { at: number; response: unknown }>();
let innertubeSpsRejected = false;
let watchExtractInFlight = false;

export async function downloadAndIngestSabrTrack(
  proxyBaseUrl: string,
  videoId: string,
  quality: AudioQuality,
): Promise<SabrIngestMetadata> {
  // Yield bandwidth immediately to the actively selected track.
  prefetchAbort?.abort();
  prefetchAbort = null;
  prefetchingVideoId = null;

  activeAbort?.abort();
  const controller = new AbortController();
  activeAbort = controller;

  return runSabrIngest(proxyBaseUrl, videoId, quality, controller, false);
}

export function cancelSabrPrefetch(): void {
  prefetchAbort?.abort();
  prefetchAbort = null;
  prefetchingVideoId = null;
}

export async function prefetchSabrTrack(
  proxyBaseUrl: string,
  videoId: string,
  quality: AudioQuality,
): Promise<void> {
  if (!videoId || prefetchingVideoId === videoId) return;
  try {
    const transport = getTunifyTransport();
    if (transport.isAudioCached) {
      if (await transport.isAudioCached(videoId)) return;
    } else {
      const check = await fetch(`${proxyBaseUrl}/cached/${videoId}`);
      if (check.status === 204) return;
    }
  } catch {
    return;
  }

  prefetchAbort?.abort();
  const controller = new AbortController();
  prefetchAbort = controller;
  prefetchingVideoId = videoId;

  try {
    await runSabrIngest(proxyBaseUrl, videoId, quality, controller, true);
  } catch {
    // Best-effort background cache warmup
  } finally {
    if (prefetchAbort === controller) {
      prefetchAbort = null;
      prefetchingVideoId = null;
    }
  }
}

interface ExtractedWatchSabr {
  url: string;
  abrBodyB64: string;
  uCfg: string;
  formats: unknown[];
  ua?: string;
  cookies?: string;
}

async function tryRunWatchExtractedSabr(
  proxyBaseUrl: string,
  videoId: string,
  quality: AudioQuality,
  controller: AbortController,
  isPrefetch = false,
): Promise<SabrIngestMetadata | null> {
  if (watchExtractInFlight && isPrefetch) {
    return null;
  }
  watchExtractInFlight = true;
  let rawJson: string;
  try {
    rawJson = await tunifyApi.extractWatchSabr(videoId);
  } catch (err) {
    if (isCommandUnavailableError(err)) {
      return null;
    }
    throw err;
  } finally {
    watchExtractInFlight = false;
  }

  if (controller.signal.aborted) {
    throw new DOMException("Superseded by newer track", "AbortError");
  }

  const extracted = JSON.parse(rawJson) as ExtractedWatchSabr;
  const decoded = VideoPlaybackAbrRequest.decode(base64ToU8(extracted.abrBodyB64));
  const poToken = decoded.streamerContext?.poToken;
  if (!poToken || poToken.length <= 40) {
    throw new Error("Watch extractor did not capture a valid PO token");
  }

  const cleanUrl = new URL(extracted.url);
  cleanUrl.searchParams.delete("rn");
  const serverAbrStreamingUrl = cleanUrl.toString();

  const extraHeaders: Record<string, string> = {
    origin: "https://m.youtube.com",
    referer: "https://m.youtube.com/",
  };
  if (extracted.ua) extraHeaders["user-agent"] = extracted.ua;
  if (extracted.cookies) extraHeaders["cookie"] = extracted.cookies;

  const clientInfo = decoded.streamerContext?.clientInfo ?? {
    clientName: 2,
    clientVersion: "2.20261209.09.00",
  };
  console.info(
    "[TunifySABR] using extracted watch stream",
    JSON.stringify({
      poLen: poToken.length,
      cookiesLen: extracted.cookies?.length ?? 0,
      playbackCookieLen: decoded.streamerContext?.playbackCookie?.length ?? 0,
      sabrContextsCount: decoded.streamerContext?.sabrContexts?.length ?? 0,
      clientInfo,
      formatsCount: extracted.formats?.length ?? 0,
    }),
  );

  const proxyFetch = createProxyFetch(proxyBaseUrl, extraHeaders);
  const sabr = new SabrStream({
    videoId,
    formats: (extracted.formats ?? []).map((f) => buildSabrFormat(f as never)),
    serverAbrStreamingUrl,
    videoPlaybackUstreamerConfig: extracted.uCfg,
    fetchFunction: createWebViewSabrFetch(proxyFetch),
    clientInfo,
    poToken: bgU8ToBase64(new Uint8Array(poToken)),
    callbacks: {
      onMintPoToken: async () => new Uint8Array(poToken),
    },
  });

  return executeSabrDownload(
    proxyBaseUrl,
    videoId,
    quality,
    serverAbrStreamingUrl,
    sabr,
    controller,
    isPrefetch,
  );
}

async function runSabrIngest(
  proxyBaseUrl: string,
  videoId: string,
  quality: AudioQuality,
  controller: AbortController,
  isPrefetch = false,
): Promise<SabrIngestMetadata> {
  const isCapacitor = getTunifyTransport().kind === "capacitor";
  let triedWatchPrimary = false;
  if (isCapacitor && (!isPrefetch || (innertubeSpsRejected && !activeAbort))) {
    triedWatchPrimary = true;
    try {
      const watchResult = await tryRunWatchExtractedSabr(
        proxyBaseUrl,
        videoId,
        quality,
        controller,
        isPrefetch,
      );
      if (watchResult) {
        return watchResult;
      }
    } catch (watchErr) {
      if (
        controller.signal.aborted ||
        (watchErr instanceof DOMException && watchErr.name === "AbortError")
      ) {
        throw watchErr;
      }
      console.warn(
        "[TunifySABR] watch-first SABR attempt failed, falling back:",
        watchErr instanceof Error ? watchErr.message : String(watchErr),
      );
    }
  }

  let ctx = await withTimeout(warmSabrSession(proxyBaseUrl), 12_000, "YouTube session init");
  // Refresh Innertube player session if older than 45 minutes.
  if (Date.now() - ctx.createdAt > 45 * 60 * 1000) {
    warmPromise = null;
    playerResponseCache.clear();
    innertubeSpsRejected = false;
    ctx = await withTimeout(warmSabrSession(proxyBaseUrl), 15_000, "YouTube session refresh");
  }

  const { innertube, proxyFetch } = ctx;

  const mintPoWithFallback = async (binding: string, preferMobileJs = false): Promise<Uint8Array> => {
    if (!preferMobileJs) {
      try {
        return base64ToU8(await tunifyApi.mintPoToken(binding));
      } catch (err) {
        if (controller.signal.aborted) throw err;
      }
    }
    return mintMobilePoToken(proxyBaseUrl, binding);
  };

  const callPlayer = async (reloadPlaybackContext?: unknown) => {
    if (!reloadPlaybackContext) {
      const cached = playerResponseCache.get(videoId);
      if (cached && Date.now() - cached.at < PLAYER_CACHE_TTL_MS) {
        return cached.response;
      }
    }
    let serviceIntegrityDimensions: { poToken: string } | undefined;
    try {
      const visitorData =
        (innertube.session.context.client as { visitorData?: string }).visitorData || videoId;
      const poBytes = await withTimeout(
        mintPoWithFallback(visitorData, getTunifyTransport().kind === "web"),
        6_000,
        "Session PO token",
      );
      serviceIntegrityDimensions = { poToken: bgU8ToBase64(poBytes, true) };
    } catch {
      // proceed without session PO token if minter unavailable
    }
    const watchEndpoint = new YTNodes.NavigationEndpoint({ watchEndpoint: { videoId } });
    const args: Record<string, unknown> = {
      playbackContext: {
        contentPlaybackContext: {
          vis: 0,
          splay: false,
          signatureTimestamp: innertube.session.player?.signature_timestamp,
        },
        ...(reloadPlaybackContext ? { reloadPlaybackContext } : {}),
      },
      ...(serviceIntegrityDimensions ? { serviceIntegrityDimensions } : {}),
      contentCheckOk: true,
      racyCheckOk: true,
      client: "WEB",
      parse: true,
    };
    const response = await watchEndpoint.call(innertube.actions, args as never);
    if (!reloadPlaybackContext) {
      playerResponseCache.set(videoId, { at: Date.now(), response });
      if (playerResponseCache.size > 60) {
        const oldestKey = playerResponseCache.keys().next().value;
        if (oldestKey) playerResponseCache.delete(oldestKey);
      }
    }
    return response;
  };

  let primaryError: unknown = null;
  try {
    const playerResponse = (await withTimeout(callPlayer(), 12_000, "Player info request")) as {
      playability_status?: { status?: string; reason?: string };
      streaming_data?: {
        server_abr_streaming_url?: string;
        adaptive_formats?: unknown[];
      };
      player_config?: {
        media_common_config?: {
          media_ustreamer_request_config?: {
            video_playback_ustreamer_config?: string;
          };
        };
      };
      heartbeat_params?: {
        heartbeat_token?: string;
        heartbeat_server_data?: string;
        interval_milliseconds?: string;
      };
    };

    if (playerResponse.playability_status?.status !== "OK") {
      throw new Error(
        playerResponse.playability_status?.reason ??
          `Track not playable (${playerResponse.playability_status?.status ?? "unknown"})`,
      );
    }

    const rawAbrUrl = playerResponse.streaming_data?.server_abr_streaming_url;
    const ustreamerConfig =
      playerResponse.player_config?.media_common_config?.media_ustreamer_request_config
        ?.video_playback_ustreamer_config;

    if (!rawAbrUrl || !ustreamerConfig || !innertube.session.player) {
      throw new Error("Missing SABR streaming configuration from YouTube");
    }

    const serverAbrStreamingUrl = await innertube.session.player.decipher(rawAbrUrl);
    const formats = (playerResponse.streaming_data?.adaptive_formats ?? []).map((f) =>
      buildSabrFormat(f as never),
    );

    const clientNameId = parseInt(
      Constants.CLIENT_NAME_IDS[
        innertube.session.context.client.clientName as keyof typeof Constants.CLIENT_NAME_IDS
      ],
      10,
    );

    const runInnertubeSabrPass = async (preferMobileJs: boolean): Promise<SabrIngestMetadata> => {
      let usedNativeMinter = false;
      const mintPo = async (): Promise<Uint8Array> => {
        if (!preferMobileJs) {
          try {
            const bytes = base64ToU8(await tunifyApi.mintPoToken(videoId));
            usedNativeMinter = true;
            return bytes;
          } catch (err) {
            if (controller.signal.aborted) throw err;
          }
        }
        return mintMobilePoToken(proxyBaseUrl, videoId);
      };

      let initialPoToken: string | undefined;
      try {
        initialPoToken = bgU8ToBase64(await withTimeout(mintPo(), 10_000, "Initial PO token"));
      } catch {
        // let SabrStream attempt onMintPoToken / fallback handling
      }

      const sabr = new SabrStream({
        videoId,
        formats,
        serverAbrStreamingUrl,
        videoPlaybackUstreamerConfig: ustreamerConfig,
        fetchFunction: proxyFetch,
        poToken: initialPoToken,
        heartbeatParams: {
          heartbeatToken: playerResponse.heartbeat_params?.heartbeat_token,
          heartbeatServerData: playerResponse.heartbeat_params?.heartbeat_server_data,
          intervalMilliseconds: playerResponse.heartbeat_params?.interval_milliseconds,
        },
        clientInfo: {
          clientName: clientNameId,
          clientVersion: innertube.session.context.client.clientVersion,
        },
        callbacks: {
          onMintPoToken: mintPo,
          onReloadPlayerResponse: async (reloadCtx) => {
            const refreshed = (await callPlayer(reloadCtx)) as typeof playerResponse;
            const nextUrl = refreshed.streaming_data?.server_abr_streaming_url;
            const nextCfg =
              refreshed.player_config?.media_common_config?.media_ustreamer_request_config
                ?.video_playback_ustreamer_config;
            if (!nextUrl || !nextCfg || !innertube.session.player) {
              throw new Error("Failed to refresh SABR streaming URL");
            }
            return {
              serverAbrStreamingUrl: await innertube.session.player.decipher(nextUrl),
              videoPlaybackUstreamerConfig: nextCfg,
            };
          },
        },
      });

      try {
        return await executeSabrDownload(
          proxyBaseUrl,
          videoId,
          quality,
          serverAbrStreamingUrl,
          sabr,
          controller,
          isPrefetch,
        );
      } catch (passErr) {
        const msg = passErr instanceof Error ? passErr.message : String(passErr);
        const spsRejected = msg.includes("Stream protection rejected PO token");
        if (spsRejected) {
          innertubeSpsRejected = true;
        }
        if (
          !preferMobileJs &&
          usedNativeMinter &&
          !spsRejected &&
          !controller.signal.aborted &&
          !(passErr instanceof DOMException && passErr.name === "AbortError")
        ) {
          console.warn(
            "[TunifySABR] native PO token SABR pass failed, retrying with bgutils-js minter:",
            msg,
          );
          return runInnertubeSabrPass(true);
        }
        throw passErr;
      }
    };

    return await runInnertubeSabrPass(getTunifyTransport().kind === "web");
  } catch (err) {
    if (controller.signal.aborted || (err instanceof DOMException && err.name === "AbortError")) {
      throw err;
    }
    primaryError = err;
  }

  if (!isPrefetch && !triedWatchPrimary) {
    try {
      const watchResult = await tryRunWatchExtractedSabr(
        proxyBaseUrl,
        videoId,
        quality,
        controller,
      );
      if (watchResult) {
        return watchResult;
      }
    } catch (watchErr) {
      if (
        controller.signal.aborted ||
        (watchErr instanceof DOMException && watchErr.name === "AbortError")
      ) {
        throw watchErr;
      }
      console.warn(
        "[TunifySABR] watch-extracted SABR fallback failed:",
        watchErr instanceof Error ? watchErr.message : String(watchErr),
      );
    }
  }

  const directFallback = await tryDirectClientRangeFallback(
    innertube,
    proxyFetch,
    proxyBaseUrl,
    videoId,
    quality,
    controller,
  );
  if (directFallback) {
    return directFallback;
  }

  throw primaryError instanceof Error
    ? primaryError
    : new Error(String(primaryError ?? "Unable to stream audio track"));
}

async function ingestAudioPayload(
  proxyBaseUrl: string,
  videoId: string,
  ext: string,
  bytes: Uint8Array,
  signal: AbortSignal,
): Promise<void> {
  const transport = getTunifyTransport();
  if (transport.ingestAudioBytes) {
    await transport.ingestAudioBytes(videoId, ext, bytes);
    return;
  }
  const ingestResp = await fetch(`${proxyBaseUrl}/ingest/${videoId}?ext=${ext}`, {
    method: "POST",
    body: bytes as unknown as BodyInit,
    signal,
  });
  if (!ingestResp.ok) {
    throw new Error(`Cache ingest failed: ${ingestResp.status}`);
  }
}

async function tryDirectClientRangeFallback(
  innertube: Innertube,
  proxyFetch: typeof fetch,
  proxyBaseUrl: string,
  videoId: string,
  quality: AudioQuality,
  controller: AbortController,
): Promise<SabrIngestMetadata | null> {
  const clients: Array<{ id: "ANDROID_VR" | "IOS" | "ANDROID"; ua: string }> = [
    { id: "ANDROID_VR", ua: Constants.CLIENTS.ANDROID_VR.USER_AGENT },
    { id: "IOS", ua: Constants.CLIENTS.IOS.USER_AGENT },
    { id: "ANDROID", ua: Constants.CLIENTS.ANDROID.USER_AGENT },
  ];
  for (const { id: client, ua } of clients) {
    if (controller.signal.aborted) {
      throw new DOMException("Superseded by newer track", "AbortError");
    }
    try {
      const watchEndpoint = new YTNodes.NavigationEndpoint({ watchEndpoint: { videoId } });
      const resp = (await withTimeout(
        watchEndpoint.call(innertube.actions, {
          contentCheckOk: true,
          racyCheckOk: true,
          client,
          parse: true,
        } as never),
        10_000,
        `${client} player fallback`,
      )) as {
        playability_status?: { status?: string };
        streaming_data?: {
          adaptive_formats?: Array<{
            mime_type?: string;
            bitrate?: number;
            average_bitrate?: number;
            content_length?: string | number;
            url?: string;
            decipher?: (player: unknown) => Promise<string>;
            has_audio?: boolean;
            has_video?: boolean;
          }>;
        };
      };
      if (resp.playability_status?.status !== "OK") continue;
      const adaptive = resp.streaming_data?.adaptive_formats ?? [];
      const audioFormats = adaptive.filter(
        (f) =>
          (f.has_audio ?? f.mime_type?.startsWith("audio/")) &&
          !(f.has_video ?? f.mime_type?.startsWith("video/")),
      );
      if (audioFormats.length === 0) continue;

      const mp4 = audioFormats.filter((f) => f.mime_type?.includes("audio/mp4"));
      const pool = mp4.length > 0 ? mp4 : audioFormats;
      const sorted = [...pool].sort((a, b) => (a.bitrate ?? 0) - (b.bitrate ?? 0));
      let primary = sorted[sorted.length - 1];
      if (quality === "low") primary = sorted[0];
      else if (quality === "medium") {
        primary = sorted.reduce((best, cur) =>
          Math.abs((cur.bitrate ?? 0) - 128_000) < Math.abs((best.bitrate ?? 0) - 128_000)
            ? cur
            : best,
        );
      }

      const candidates = primary === sorted[0] ? [primary] : [primary, sorted[0]];
      for (const chosen of candidates) {
        let directUrl = chosen.url ?? "";
        if (!directUrl && typeof chosen.decipher === "function" && innertube.session.player) {
          directUrl = await chosen.decipher(innertube.session.player);
        }
        if (!directUrl) continue;

        const totalLen = Number(chosen.content_length ?? 0);
        const chunkSize = 524_288;
        const chunks: Uint8Array[] = [];
        let fetchedBytes = 0;

        try {
          if (totalLen > chunkSize) {
            for (let start = 0; start < totalLen; start += chunkSize) {
              if (controller.signal.aborted) {
                throw new DOMException("Superseded by newer track", "AbortError");
              }
              const end = Math.min(totalLen - 1, start + chunkSize - 1);
              const partResp = await proxyFetch(directUrl, {
                headers: { range: `bytes=${start}-${end}`, "user-agent": ua },
                signal: controller.signal,
              });
              if (!partResp.ok) throw new Error(`Direct chunk HTTP ${partResp.status}`);
              const buf = new Uint8Array(await partResp.arrayBuffer());
              if (buf.byteLength === 0) break;
              chunks.push(buf);
              fetchedBytes += buf.byteLength;
            }
          } else {
            const fullResp = await proxyFetch(directUrl, {
              headers: {
                ...(totalLen > 0 ? { range: `bytes=0-${totalLen - 1}` } : { range: "bytes=0-1048575" }),
                "user-agent": ua,
              },
              signal: controller.signal,
            });
            if (!fullResp.ok) throw new Error(`Direct audio HTTP ${fullResp.status}`);
            const buf = new Uint8Array(await fullResp.arrayBuffer());
            chunks.push(buf);
            fetchedBytes = buf.byteLength;
          }
        } catch (dlErr) {
          if (dlErr instanceof DOMException && dlErr.name === "AbortError") throw dlErr;
          continue;
        }

        if (fetchedBytes === 0) continue;
        const merged = new Uint8Array(fetchedBytes);
        let off = 0;
        for (const c of chunks) {
          merged.set(c, off);
          off += c.byteLength;
        }

        const mime = chosen.mime_type ?? "audio/mp4";
        const isWebm = mime.includes("webm");
        const ext = isWebm ? "webm" : "m4a";
        const codec = isWebm ? "opus" : "aac";

        await ingestAudioPayload(proxyBaseUrl, videoId, ext, merged, controller.signal);

        let sourceHost = "googlevideo.com";
        try {
          sourceHost = new URL(directUrl).hostname;
        } catch {
          // ignore
        }

        return {
          codec,
          bitrate_kbps: Math.round((chosen.average_bitrate ?? chosen.bitrate ?? 128_000) / 1000),
          source_host: sourceHost,
          format: ext,
        };
      }
    } catch (err) {
      if (err instanceof DOMException && err.name === "AbortError") throw err;
    }
  }
  return null;
}

async function executeSabrDownload(
  proxyBaseUrl: string,
  videoId: string,
  quality: AudioQuality,
  serverAbrStreamingUrl: string,
  sabr: SabrStream,
  controller: AbortController,
  isPrefetch = false,
): Promise<SabrIngestMetadata> {
  const sabrState: { lastError: Error | null; rejectedSpsCount: number } = {
    lastError: null,
    rejectedSpsCount: 0,
  };
  let totalBytes = 0;
  sabr.on("error", (err) => {
    console.error("[TunifySABR] stream error:", err);
    sabrState.lastError = err instanceof Error ? err : new Error(String(err));
  });
  sabr.on("streamProtectionStatusUpdate", (sps) => {
    console.info("[TunifySABR] sps update:", JSON.stringify(sps));
    if (sps.status === 2 || sps.status === 3) {
      sabrState.rejectedSpsCount += 1;
      const threshold = totalBytes === 0 ? 2 : 3;
      if (sabrState.rejectedSpsCount >= threshold && !sabrState.lastError) {
        sabrState.lastError = new Error(`Stream protection rejected PO token (sps=${sps.status})`);
        void sabr.abort();
      }
    } else if (sps.status === 1) {
      sabrState.rejectedSpsCount = 0;
    }
  });

  if (controller.signal.aborted) {
    throw new DOMException("Superseded by newer track", "AbortError");
  }

  let started: Awaited<ReturnType<SabrStream["start"]>>;
  try {
    started = sabr.start({
      enabledTrackTypes: EnabledTrackTypes.AUDIO_ONLY,
      audioPreferences: { container: "mp4", preferredAudioCodec: "aac" },
      audioFormat: (available) => pickFormatForQuality(available, quality),
      stallDetectionMs: 12_000,
      maxRetries: 3,
      isPostLiveDvr: false,
    });
  } catch (startErr) {
    void sabr.abort();
    throw startErr;
  }
  const { audioStream, selectedFormats } = started;

  const mime = selectedFormats.audioFormat.mimeType ?? 'audio/mp4; codecs="mp4a.40.2"';
  const isWebm = mime.includes("webm");
  const ext = isWebm ? "webm" : "m4a";
  const codec = isWebm ? "opus" : "aac";
  const bitrateKbps = Math.round(
    (selectedFormats.audioFormat.averageBitrate ?? selectedFormats.audioFormat.bitrate) / 1000,
  );
  let sourceHost = "googlevideo.com";
  try {
    sourceHost = new URL(serverAbrStreamingUrl).hostname;
  } catch {
    // keep default
  }

  const transport = getTunifyTransport();
  const streamingActive =
    !isPrefetch &&
    Boolean(
      transport.beginStreamSession?.(videoId, mime, {
        codec,
        bitrateKbps,
        sourceHost,
      }),
    );

  const abortHandler = () => {
    void sabr.abort();
  };
  controller.signal.addEventListener("abort", abortHandler, { once: true });

  const chunks: Uint8Array[] = [];
  const reader = audioStream.getReader();
  try {
    while (true) {
      if (controller.signal.aborted) {
        throw new DOMException("Superseded by newer track", "AbortError");
      }
      const readTimeoutCtrl = new AbortController();
      const onOuterAbort = () => readTimeoutCtrl.abort();
      controller.signal.addEventListener("abort", onOuterAbort, { once: true });
      const onReadTimeout = () => {
        void sabr.abort();
      };
      readTimeoutCtrl.signal.addEventListener("abort", onReadTimeout, { once: true });
      let readRes: ReadableStreamReadResult<Uint8Array>;
      try {
        readRes = (await withTimeout(
          reader.read(),
          18_000,
          sabrState.lastError
            ? `Audio stream error (${sabrState.lastError.message})`
            : "Audio stream download",
          readTimeoutCtrl,
        )) as ReadableStreamReadResult<Uint8Array>;
      } finally {
        controller.signal.removeEventListener("abort", onOuterAbort);
        readTimeoutCtrl.signal.removeEventListener("abort", onReadTimeout);
      }
      const { done, value } = readRes;
      if (done) break;
      sabrState.rejectedSpsCount = 0;
      const copy = new Uint8Array(value.buffer, value.byteOffset, value.byteLength).slice();
      chunks.push(copy);
      totalBytes += copy.byteLength;
      if (streamingActive) {
        await transport.pushStreamChunk?.(videoId, copy);
      }
    }
  } catch (err) {
    console.warn("[TunifySABR] download stopped total=", totalBytes, "err=", err instanceof Error ? err.message : String(err));
    void sabr.abort();
    if (streamingActive) {
      transport.abortStreamSession?.(videoId);
    }
    if (
      sabrState.lastError &&
      !controller.signal.aborted &&
      !(err instanceof DOMException && err.name === "AbortError")
    ) {
      throw sabrState.lastError;
    }
    throw err;
  } finally {
    controller.signal.removeEventListener("abort", abortHandler);
    reader.releaseLock();
  }

  if (totalBytes === 0) {
    if (streamingActive) {
      transport.abortStreamSession?.(videoId);
    }
    throw sabrState.lastError ?? new Error("SABR download produced 0 audio bytes");
  }

  const merged = new Uint8Array(totalBytes);
  let offset = 0;
  for (const chunk of chunks) {
    merged.set(chunk, offset);
    offset += chunk.byteLength;
  }

  if (streamingActive && transport.finishStreamSession) {
    await transport.finishStreamSession(videoId, merged, ext);
  } else {
    await ingestAudioPayload(proxyBaseUrl, videoId, ext, merged, controller.signal);
  }

  return {
    codec,
    bitrate_kbps: bitrateKbps,
    source_host: sourceHost,
    format: ext,
  };
}
