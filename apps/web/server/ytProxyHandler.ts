import type { IncomingMessage, ServerResponse } from "node:http";

const ALLOWED_HOST_SUFFIXES = [
  "youtube.com",
  "youtu.be",
  "googlevideo.com",
  "ytimg.com",
  "ggpht.com",
  "googleapis.com",
  "gstatic.com",
  "google.com",
  "lrclib.net",
  "sponsor.ajay.app",
  "integrate.api.nvidia.com",
  "open.spotify.com",
  "spotify.link",
];

const DEFAULT_USER_AGENT =
  "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

const STRIP_REQUEST_HEADERS = new Set([
  "host",
  "connection",
  "content-length",
  "accept-encoding",
  "transfer-encoding",
  "x-target-url",
  "x-target-method",
  "x-target-headers",
]);

const FORWARD_RESPONSE_HEADERS = [
  "content-type",
  "content-range",
  "accept-ranges",
  "cache-control",
];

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
  if (!host || host === "localhost" || /^[0-9.]+$/.test(host) || host.includes(":")) {
    return false;
  }
  return ALLOWED_HOST_SUFFIXES.some(
    (suffix) => host === suffix || host.endsWith(`.${suffix}`),
  );
}

function setCorsHeaders(res: ServerResponse): void {
  res.setHeader("Access-Control-Allow-Origin", "*");
  res.setHeader("Access-Control-Allow-Methods", "GET, POST, OPTIONS");
  res.setHeader(
    "Access-Control-Allow-Headers",
    "Content-Type, Range, X-Target-Url, X-Target-Method, X-Target-Headers",
  );
  res.setHeader(
    "Access-Control-Expose-Headers",
    "Content-Type, Content-Length, Content-Range, Accept-Ranges",
  );
}

async function readRequestBody(req: IncomingMessage): Promise<Buffer> {
  const chunks: Buffer[] = [];
  for await (const chunk of req) {
    chunks.push(Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk));
  }
  return Buffer.concat(chunks);
}

function getHeaderString(req: IncomingMessage, name: string): string | undefined {
  const val = req.headers[name.toLowerCase()];
  if (Array.isArray(val)) return val[0];
  return val;
}

export async function handleYtProxyNode(
  req: IncomingMessage,
  res: ServerResponse,
): Promise<void> {
  setCorsHeaders(res);

  if (req.method === "OPTIONS") {
    res.statusCode = 204;
    res.end();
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
    res.statusCode = 400;
    res.setHeader("Content-Type", "text/plain; charset=utf-8");
    res.end("missing x-target-url");
    return;
  }

  if (!isAllowedProxyUrl(targetUrl)) {
    res.statusCode = 403;
    res.setHeader("Content-Type", "text/plain; charset=utf-8");
    res.end("disallowed target host");
    return;
  }

  const method = (getHeaderString(req, "x-target-method") ?? req.method ?? "GET").toUpperCase();
  if (!["GET", "POST", "HEAD"].includes(method)) {
    res.statusCode = 405;
    res.setHeader("Content-Type", "text/plain; charset=utf-8");
    res.end("disallowed target method");
    return;
  }

  const outboundHeaders = new Headers();
  const rawTargetHeaders = getHeaderString(req, "x-target-headers");
  if (rawTargetHeaders) {
    try {
      const parsed = JSON.parse(rawTargetHeaders) as Record<string, string>;
      for (const [k, v] of Object.entries(parsed)) {
        const lower = k.toLowerCase();
        if (!STRIP_REQUEST_HEADERS.has(lower) && typeof v === "string") {
          outboundHeaders.set(k, v);
        }
      }
    } catch {
      res.statusCode = 400;
      res.setHeader("Content-Type", "text/plain; charset=utf-8");
      res.end("invalid x-target-headers JSON");
      return;
    }
  }

  if (!outboundHeaders.has("user-agent")) {
    outboundHeaders.set("user-agent", DEFAULT_USER_AGENT);
  }
  if (!outboundHeaders.has("accept-language")) {
    outboundHeaders.set("accept-language", "en-US,en;q=0.9");
  }

  let bodyBytes: Uint8Array | undefined;
  if (method !== "GET" && method !== "HEAD") {
    const rawBody = await readRequestBody(req);
    if (rawBody.byteLength > 0) {
      bodyBytes = new Uint8Array(rawBody.buffer, rawBody.byteOffset, rawBody.byteLength);
    }
  }

  const controller = new AbortController();
  const timeout = setTimeout(() => controller.abort(), 20_000);

  try {
    const upstream = await fetch(targetUrl, {
      method,
      headers: outboundHeaders,
      body: bodyBytes as BodyInit | undefined,
      redirect: "follow",
      signal: controller.signal,
    });

    res.statusCode = upstream.status;
    for (const hdr of FORWARD_RESPONSE_HEADERS) {
      const val = upstream.headers.get(hdr);
      if (val) res.setHeader(hdr, val);
    }

    const buf = Buffer.from(await upstream.arrayBuffer());
    res.setHeader("Content-Length", String(buf.byteLength));
    res.end(buf);
  } catch (err) {
    const isAbort = err instanceof Error && err.name === "AbortError";
    res.statusCode = isAbort ? 504 : 502;
    res.setHeader("Content-Type", "text/plain; charset=utf-8");
    res.end(`upstream request failed: ${err instanceof Error ? err.message : String(err)}`);
  } finally {
    clearTimeout(timeout);
  }
}
