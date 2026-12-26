import type { IncomingMessage, ServerResponse } from "node:http";

const EXACT_ALLOWED_HOSTS = new Set([
  "youtube.com",
  "youtu.be",
  "lrclib.net",
  "sponsor.ajay.app",
  "open.spotify.com",
  "spotify.link",
  "spoti.fi",
  "integrate.api.nvidia.com",
  "www.google.com",
  "jnn-pa.googleapis.com",
]);

const SUBDOMAIN_ALLOWED_SUFFIXES = [
  "googlevideo.com",
  "ytimg.com",
  "ggpht.com",
  "youtube.com",
];

const NVIDIA_API_HOST = "integrate.api.nvidia.com";

const DEFAULT_USER_AGENT =
  "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

const ALLOWED_HEADER_NAMES = new Set([
  "content-type",
  "accept",
  "accept-language",
  "range",
  "user-agent",
  "origin",
  "referer",
]);

const ALLOWED_HEADER_PREFIXES = ["x-youtube-", "x-goog-", "sec-ch-"];

const FORWARD_RESPONSE_HEADERS = [
  "content-type",
  "content-range",
  "accept-ranges",
  "cache-control",
];

const REDIRECT_STATUS_CODES = new Set([301, 302, 303, 307, 308]);

const MAX_REDIRECT_HOPS = 4;
const REQUEST_TIMEOUT_MS = 20_000;
const MAX_REQUEST_BODY_BYTES = 512 * 1024; // 512 KB
const MAX_TARGET_HEADERS_BYTES = 16 * 1024; // 16 KB
const MAX_TARGET_HEADERS_COUNT = 32;
const MAX_HEADER_VALUE_LENGTH = 4096;
const MAX_MEDIA_RESPONSE_BYTES = 24 * 1024 * 1024; // 24 MB
const MAX_TEXT_RESPONSE_BYTES = 4 * 1024 * 1024; // 4 MB

const RATE_LIMIT_WINDOW_MS = 60_000;
const RATE_LIMIT_MAX_REQUESTS = 120;
const RATE_LIMIT_MAX_KEYS = 5000;

interface RateLimitBucket {
  timestamps: number[];
}

const rateLimitStore = new Map<string, RateLimitBucket>();

function isLocalHostname(hostname: string): boolean {
  const lower = hostname.toLowerCase();
  return lower === "localhost" || lower === "127.0.0.1" || lower === "[::1]";
}

function isIpLiteralOrInternalHost(host: string): boolean {
  if (
    !host ||
    host.endsWith(".") ||
    host === "localhost" ||
    host.endsWith(".localhost") ||
    host.endsWith(".local") ||
    host.endsWith(".internal") ||
    host.includes(":") ||
    /^[0-9.]+$/.test(host) ||
    /^0x[0-9a-f]+$/i.test(host)
  ) {
    return true;
  }
  return false;
}

export function isAllowedProxyUrl(rawUrl: string): boolean {
  let parsed: URL;
  try {
    parsed = new URL(rawUrl);
  } catch {
    return false;
  }
  if (parsed.protocol !== "https:") {
    return false;
  }
  if (parsed.username || parsed.password) {
    return false;
  }
  if (parsed.port && parsed.port !== "443") {
    return false;
  }
  const host = parsed.hostname.toLowerCase();
  if (isIpLiteralOrInternalHost(host)) {
    return false;
  }
  if (EXACT_ALLOWED_HOSTS.has(host)) {
    return true;
  }
  return SUBDOMAIN_ALLOWED_SUFFIXES.some((suffix) => host.endsWith(`.${suffix}`));
}

function getHeaderString(req: IncomingMessage, name: string): string | undefined {
  const val = req.headers[name.toLowerCase()];
  if (Array.isArray(val)) return val[0];
  return val;
}

function getConfiguredAllowedOrigins(): Set<string> {
  const raw = process.env.TUNIFY_ALLOWED_ORIGINS;
  const origins = new Set<string>();
  if (!raw) return origins;
  for (const part of raw.split(",")) {
    const trimmed = part.trim();
    if (!trimmed) continue;
    try {
      const parsed = new URL(trimmed);
      if (parsed.protocol === "https:" || parsed.protocol === "http:") {
        origins.add(parsed.origin.toLowerCase());
      }
    } catch {
      // ignore malformed env entry
    }
  }
  return origins;
}

function getRequestHosts(req: IncomingMessage): string[] {
  const hosts: string[] = [];
  const forwarded = getHeaderString(req, "x-forwarded-host");
  if (forwarded) {
    const first = forwarded.split(",")[0]?.trim().toLowerCase();
    if (first) hosts.push(first);
  }
  const host = getHeaderString(req, "host")?.trim().toLowerCase();
  if (host && !hosts.includes(host)) {
    hosts.push(host);
  }
  return hosts;
}

function resolveAllowedOrigin(req: IncomingMessage): { allowed: boolean; originHeader?: string } {
  const rawOrigin = getHeaderString(req, "origin");
  if (!rawOrigin) {
    return { allowed: true };
  }

  let parsed: URL;
  try {
    parsed = new URL(rawOrigin);
  } catch {
    return { allowed: false };
  }

  if (parsed.protocol !== "https:" && parsed.protocol !== "http:") {
    return { allowed: false };
  }

  const normalizedOrigin = parsed.origin.toLowerCase();
  const originHost = parsed.host.toLowerCase();
  const requestHosts = getRequestHosts(req);
  const isDev =
    process.env.NODE_ENV !== "production" && process.env.VERCEL_ENV !== "production";

  if (
    requestHosts.includes(originHost) &&
    (parsed.protocol === "https:" ||
      (isLocalHostname(parsed.hostname) && parsed.protocol === "http:") ||
      isDev)
  ) {
    return { allowed: true, originHeader: rawOrigin };
  }

  if (isDev && isLocalHostname(parsed.hostname)) {
    return { allowed: true, originHeader: rawOrigin };
  }

  if (getConfiguredAllowedOrigins().has(normalizedOrigin)) {
    return { allowed: true, originHeader: rawOrigin };
  }

  return { allowed: false };
}

function setSecurityHeaders(res: ServerResponse): void {
  res.setHeader("X-Content-Type-Options", "nosniff");
  res.setHeader("Content-Security-Policy", "default-src 'none'; sandbox");
}

function setCorsHeaders(res: ServerResponse, originHeader?: string): void {
  if (originHeader) {
    res.setHeader("Access-Control-Allow-Origin", originHeader);
    res.setHeader("Vary", "Origin");
  }
  res.setHeader("Access-Control-Allow-Methods", "GET, POST, HEAD, OPTIONS");
  res.setHeader(
    "Access-Control-Allow-Headers",
    "Content-Type, Range, X-Target-Url, X-Target-Method, X-Target-Headers",
  );
  res.setHeader(
    "Access-Control-Expose-Headers",
    "Content-Type, Content-Length, Content-Range, Accept-Ranges, X-Final-Url",
  );
}

function sendTextError(res: ServerResponse, statusCode: number, message: string): void {
  res.statusCode = statusCode;
  res.setHeader("Content-Type", "text/plain; charset=utf-8");
  res.end(message);
}

function getClientIp(req: IncomingMessage): string {
  const forwarded = getHeaderString(req, "x-forwarded-for");
  if (forwarded) {
    const first = forwarded.split(",")[0]?.trim();
    if (first) return first;
  }
  return req.socket?.remoteAddress ?? "unknown";
}

function checkRateLimit(ip: string, now: number): { allowed: boolean; retryAfterSec?: number } {
  const cutoff = now - RATE_LIMIT_WINDOW_MS;

  if (rateLimitStore.size >= RATE_LIMIT_MAX_KEYS && !rateLimitStore.has(ip)) {
    for (const [key, bucket] of rateLimitStore) {
      const latest = bucket.timestamps[bucket.timestamps.length - 1] ?? 0;
      if (latest <= cutoff) {
        rateLimitStore.delete(key);
      }
    }
    if (rateLimitStore.size >= RATE_LIMIT_MAX_KEYS) {
      const oldestKey = rateLimitStore.keys().next().value;
      if (oldestKey !== undefined) {
        rateLimitStore.delete(oldestKey);
      }
    }
  }

  let bucket = rateLimitStore.get(ip);
  if (!bucket) {
    bucket = { timestamps: [] };
    rateLimitStore.set(ip, bucket);
  }

  while (bucket.timestamps.length > 0 && bucket.timestamps[0] <= cutoff) {
    bucket.timestamps.shift();
  }

  if (bucket.timestamps.length >= RATE_LIMIT_MAX_REQUESTS) {
    const oldestInWindow = bucket.timestamps[0] ?? now;
    const retryAfterSec = Math.max(1, Math.ceil((oldestInWindow + RATE_LIMIT_WINDOW_MS - now) / 1000));
    return { allowed: false, retryAfterSec };
  }

  bucket.timestamps.push(now);
  return { allowed: true };
}

function isAllowedTargetHeader(lowerName: string, targetHost: string): boolean {
  if (lowerName === "authorization") {
    return targetHost === NVIDIA_API_HOST;
  }
  if (ALLOWED_HEADER_NAMES.has(lowerName)) {
    return true;
  }
  return ALLOWED_HEADER_PREFIXES.some((prefix) => lowerName.startsWith(prefix));
}

async function readRequestBodyWithLimit(
  req: IncomingMessage,
  maxBytes: number,
  signal: AbortSignal,
): Promise<Buffer> {
  const declaredLen = getHeaderString(req, "content-length");
  if (declaredLen !== undefined) {
    const parsedLen = Number.parseInt(declaredLen, 10);
    if (Number.isFinite(parsedLen) && parsedLen > maxBytes) {
      throw new PayloadTooLargeError();
    }
  }

  const chunks: Buffer[] = [];
  let totalBytes = 0;

  return await new Promise<Buffer>((resolve, reject) => {
    const cleanup = () => {
      signal.removeEventListener("abort", onAbort);
      req.removeListener("data", onData);
      req.removeListener("end", onEnd);
      req.removeListener("error", onError);
    };

    const onAbort = () => {
      cleanup();
      req.destroy();
      const abortErr = new Error("aborted");
      abortErr.name = "AbortError";
      reject(abortErr);
    };

    const onData = (chunk: Buffer | string) => {
      const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk);
      totalBytes += buf.byteLength;
      if (totalBytes > maxBytes) {
        cleanup();
        req.resume();
        reject(new PayloadTooLargeError());
        return;
      }
      chunks.push(buf);
    };

    const onEnd = () => {
      cleanup();
      resolve(Buffer.concat(chunks, totalBytes));
    };

    const onError = (err: Error) => {
      cleanup();
      reject(err);
    };

    if (signal.aborted) {
      onAbort();
      return;
    }

    signal.addEventListener("abort", onAbort, { once: true });
    req.on("data", onData);
    req.on("end", onEnd);
    req.on("error", onError);
  });
}

class PayloadTooLargeError extends Error {
  constructor() {
    super("payload too large");
    this.name = "PayloadTooLargeError";
  }
}

class UpstreamTooLargeError extends Error {
  constructor() {
    super("upstream response too large");
    this.name = "UpstreamTooLargeError";
  }
}

function getMaxUpstreamBytes(upstream: Response, outboundHeaders: Headers): number {
  const contentType = (upstream.headers.get("content-type") ?? "").toLowerCase();
  if (
    outboundHeaders.has("range") ||
    upstream.headers.has("content-range") ||
    contentType.startsWith("audio/") ||
    contentType.startsWith("video/") ||
    contentType === "application/octet-stream"
  ) {
    return MAX_MEDIA_RESPONSE_BYTES;
  }
  return MAX_TEXT_RESPONSE_BYTES;
}

async function readUpstreamBodyWithLimit(
  upstream: Response,
  maxBytes: number,
): Promise<Buffer> {
  const declaredLen = upstream.headers.get("content-length");
  if (declaredLen !== null) {
    const parsedLen = Number.parseInt(declaredLen, 10);
    if (Number.isFinite(parsedLen) && parsedLen > maxBytes) {
      await upstream.body?.cancel().catch(() => {});
      throw new UpstreamTooLargeError();
    }
  }

  if (!upstream.body) {
    return Buffer.alloc(0);
  }

  const reader = upstream.body.getReader();
  const chunks: Uint8Array[] = [];
  let totalBytes = 0;

  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      if (!value) continue;
      totalBytes += value.byteLength;
      if (totalBytes > maxBytes) {
        await reader.cancel().catch(() => {});
        throw new UpstreamTooLargeError();
      }
      chunks.push(value);
    }
  } finally {
    reader.releaseLock();
  }

  return Buffer.concat(chunks, totalBytes);
}

export async function handleYtProxyNode(
  req: IncomingMessage,
  res: ServerResponse,
): Promise<void> {
  setSecurityHeaders(res);

  const originCheck = resolveAllowedOrigin(req);
  if (!originCheck.allowed) {
    sendTextError(res, 403, "forbidden origin");
    return;
  }

  setCorsHeaders(res, originCheck.originHeader);

  if (req.method === "OPTIONS") {
    res.statusCode = 204;
    res.end();
    return;
  }

  const incomingMethod = (req.method ?? "GET").toUpperCase();
  if (!["GET", "POST", "HEAD"].includes(incomingMethod)) {
    sendTextError(res, 405, "method not allowed");
    return;
  }

  const limit = checkRateLimit(getClientIp(req), Date.now());
  if (!limit.allowed) {
    res.setHeader("Retry-After", String(limit.retryAfterSec ?? 60));
    sendTextError(res, 429, "rate limit exceeded");
    return;
  }

  let targetUrl = getHeaderString(req, "x-target-url");
  if (!targetUrl && req.url) {
    try {
      const reqUrl = new URL(req.url, "http://localhost");
      targetUrl = reqUrl.searchParams.get("url") ?? undefined;
    } catch {
      // ignore malformed URL
    }
  }

  if (!targetUrl) {
    sendTextError(res, 400, "missing x-target-url");
    return;
  }

  if (!isAllowedProxyUrl(targetUrl)) {
    sendTextError(res, 403, "disallowed target host");
    return;
  }

  const method = (getHeaderString(req, "x-target-method") ?? incomingMethod).toUpperCase();
  if (!["GET", "POST", "HEAD"].includes(method)) {
    sendTextError(res, 405, "disallowed target method");
    return;
  }

  if (method === "POST" && incomingMethod !== "POST") {
    sendTextError(res, 405, "POST target method requires incoming POST request");
    return;
  }

  const parsedInitialTarget = new URL(targetUrl);
  const initialHost = parsedInitialTarget.hostname.toLowerCase();

  const outboundHeaders = new Headers();
  const rawTargetHeaders = getHeaderString(req, "x-target-headers");
  if (rawTargetHeaders) {
    if (Buffer.byteLength(rawTargetHeaders, "utf8") > MAX_TARGET_HEADERS_BYTES) {
      sendTextError(res, 400, "x-target-headers too large");
      return;
    }

    let parsed: unknown;
    try {
      parsed = JSON.parse(rawTargetHeaders);
    } catch {
      sendTextError(res, 400, "invalid x-target-headers JSON");
      return;
    }

    if (parsed === null || typeof parsed !== "object" || Array.isArray(parsed)) {
      sendTextError(res, 400, "x-target-headers must be a JSON object");
      return;
    }

    const entries = Object.entries(parsed as Record<string, unknown>);
    if (entries.length > MAX_TARGET_HEADERS_COUNT) {
      sendTextError(res, 400, "too many x-target-headers entries");
      return;
    }

    for (const [k, v] of entries) {
      if (typeof v !== "string" || v.length > MAX_HEADER_VALUE_LENGTH || /[\r\n]/.test(v)) {
        continue;
      }
      const lower = k.toLowerCase();
      if (isAllowedTargetHeader(lower, initialHost)) {
        outboundHeaders.set(lower, v);
      }
    }
  }

  if (!outboundHeaders.has("user-agent")) {
    outboundHeaders.set("user-agent", DEFAULT_USER_AGENT);
  }
  if (!outboundHeaders.has("accept-language")) {
    outboundHeaders.set("accept-language", "en-US,en;q=0.9");
  }

  const controller = new AbortController();
  const timeout = setTimeout(() => controller.abort(), REQUEST_TIMEOUT_MS);

  try {
    let bodyBytes: Uint8Array | undefined;
    if (method !== "GET" && method !== "HEAD") {
      const rawBody = await readRequestBodyWithLimit(
        req,
        MAX_REQUEST_BODY_BYTES,
        controller.signal,
      );
      if (rawBody.byteLength > 0) {
        bodyBytes = new Uint8Array(rawBody.buffer, rawBody.byteOffset, rawBody.byteLength);
      }
    }

    let currentUrl = targetUrl;
    let currentMethod = method;
    let currentBody = bodyBytes;
    let upstream: Response | null = null;

    for (let hop = 0; hop <= MAX_REDIRECT_HOPS; hop++) {
      upstream = await fetch(currentUrl, {
        method: currentMethod,
        headers: outboundHeaders,
        body: currentBody as BodyInit | undefined,
        redirect: "manual",
        signal: controller.signal,
      });

      if (!REDIRECT_STATUS_CODES.has(upstream.status)) {
        break;
      }

      const location = upstream.headers.get("location");
      if (!location) {
        break;
      }

      await upstream.body?.cancel().catch(() => {});

      if (hop === MAX_REDIRECT_HOPS) {
        sendTextError(res, 502, "too many redirects");
        return;
      }

      let nextUrl: string;
      try {
        nextUrl = new URL(location, currentUrl).toString();
      } catch {
        sendTextError(res, 502, "invalid redirect location");
        return;
      }

      if (!isAllowedProxyUrl(nextUrl)) {
        sendTextError(res, 403, "redirect to disallowed host");
        return;
      }

      const nextHost = new URL(nextUrl).hostname.toLowerCase();
      if (nextHost !== NVIDIA_API_HOST) {
        outboundHeaders.delete("authorization");
      }

      if (
        upstream.status === 303 ||
        ((upstream.status === 301 || upstream.status === 302) && currentMethod === "POST")
      ) {
        currentMethod = "GET";
        currentBody = undefined;
        outboundHeaders.delete("content-type");
        outboundHeaders.delete("content-length");
      }

      currentUrl = nextUrl;
    }

    if (!upstream) {
      sendTextError(res, 502, "upstream request failed");
      return;
    }

    res.statusCode = upstream.status;
    res.setHeader("X-Final-Url", currentUrl);
    for (const hdr of FORWARD_RESPONSE_HEADERS) {
      const val = upstream.headers.get(hdr);
      if (val) res.setHeader(hdr, val);
    }

    if (currentMethod === "HEAD" || upstream.status === 204 || upstream.status === 304) {
      await upstream.body?.cancel().catch(() => {});
      res.end();
      return;
    }

    const maxBytes = getMaxUpstreamBytes(upstream, outboundHeaders);
    const buf = await readUpstreamBodyWithLimit(upstream, maxBytes);
    res.setHeader("Content-Length", String(buf.byteLength));
    res.end(buf);
  } catch (err) {
    if (err instanceof PayloadTooLargeError) {
      sendTextError(res, 413, "request body too large");
      return;
    }
    if (err instanceof UpstreamTooLargeError) {
      sendTextError(res, 502, "upstream response too large");
      return;
    }
    const isAbort = err instanceof Error && err.name === "AbortError";
    sendTextError(res, isAbort ? 504 : 502, isAbort ? "upstream request timed out" : "upstream request failed");
  } finally {
    clearTimeout(timeout);
  }
}
