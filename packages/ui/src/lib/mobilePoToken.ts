import { BotGuardClient, getChallenge } from "bgutils-js/botguard";
import { base64ToU8 } from "bgutils-js/utils";
import { WebPoMinter } from "bgutils-js/webpo";

const REQUEST_KEY = "O43z0dpjhgX20SCx4KAo";
const GOOG_API_KEY = "AIzaSyDyT5W0Jh49F30Pqqtyfdf7pDLFKLJoAnw";
const MINTER_TTL_MS = 45 * 60 * 1000;
const USER_AGENT =
  "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

interface MinterState {
  minter: WebPoMinter;
  createdAt: number;
}

let cachedMinterPromise: Promise<MinterState> | null = null;

function withTimeout<T>(promise: Promise<T>, ms: number, label: string): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(`${label} timed out`)), ms);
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

function createProxyFetch(proxyBaseUrl: string): typeof fetch {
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

async function initMobileMinter(proxyBaseUrl: string): Promise<MinterState> {
  const proxyFetch = createProxyFetch(proxyBaseUrl);

  const challenge = await withTimeout(
    getChallenge({
      requestKey: REQUEST_KEY,
      useYouTubeAPI: true,
      fetchFunction: proxyFetch,
    }),
    10_000,
    "BotGuard challenge fetch",
  );

  let vmScript =
    challenge.interpreterJavascript?.privateDoNotAccessOrElseSafeScriptWrappedValue;
  const urlWrapped =
    challenge.interpreterUrl?.privateDoNotAccessOrElseTrustedResourceUrlWrappedValue;

const ALLOWED_BG_HOSTS = [
  "google.com",
  "gstatic.com",
  "youtube.com",
  "ytimg.com",
  "googlevideo.com",
];

function isAllowedBotGuardUrl(rawUrl: string): string {
  const candidate = rawUrl.startsWith("//") ? `https:${rawUrl}` : rawUrl;
  let parsed: URL;
  try {
    parsed = new URL(candidate);
  } catch {
    throw new Error("Invalid BotGuard interpreter URL");
  }
  if (parsed.protocol !== "https:") {
    throw new Error(`Rejected non-HTTPS BotGuard URL: ${parsed.protocol}`);
  }
  if (parsed.username || parsed.password) {
    throw new Error("Rejected BotGuard URL containing userinfo");
  }
  if (parsed.port && parsed.port !== "443") {
    throw new Error(`Rejected BotGuard URL on non-standard port: ${parsed.port}`);
  }
  const host = parsed.hostname.toLowerCase();
  const allowed = ALLOWED_BG_HOSTS.some(
    (suffix) => host === suffix || host.endsWith(`.${suffix}`),
  );
  if (!allowed) {
    throw new Error(`Rejected disallowed BotGuard host: ${host}`);
  }
  return parsed.toString();
}

  if (!vmScript && urlWrapped) {
    const fullUrl = isAllowedBotGuardUrl(urlWrapped);
    const resp = await withTimeout(proxyFetch(fullUrl), 10_000, "BotGuard VM fetch");
    if (!resp.ok) throw new Error(`BotGuard VM HTTP ${resp.status}`);
    vmScript = await resp.text();
  }
  if (!vmScript) {
    throw new Error("Missing BotGuard VM interpreter script");
  }

  new Function(vmScript)();

  const bgClient = await withTimeout(
    BotGuardClient.create({
      globalObject: window,
      globalName: challenge.globalName,
      program: challenge.program,
    }),
    10_000,
    "BotGuard client init",
  );

  const webPoSignalOutput: Parameters<typeof WebPoMinter.create>[1] = [];
  const bgResponse = await withTimeout(
    bgClient.snapshot({ webPoSignalOutput }),
    10_000,
    "BotGuard snapshot",
  );

  const itResp = await withTimeout(
    proxyFetch("https://www.youtube.com/api/jnn/v1/GenerateIT", {
      method: "POST",
      headers: {
        "content-type": "application/json+protobuf",
        "x-goog-api-key": GOOG_API_KEY,
        "x-user-agent": "grpc-web-javascript/0.1",
      },
      body: JSON.stringify([REQUEST_KEY, bgResponse]),
    }),
    10_000,
    "WebPO GenerateIT",
  );
  if (!itResp.ok) {
    throw new Error(`GenerateIT HTTP ${itResp.status}`);
  }
  const itJson = (await itResp.json()) as string[];
  if (!itJson?.[0]) {
    throw new Error("WebPO integrity token rejected");
  }

  const minter = await withTimeout(
    WebPoMinter.create(
      {
        integrityToken: itJson[0],
        estimatedTtlSecs: 43200,
        mintRefreshThreshold: 600,
      },
      webPoSignalOutput,
    ),
    8_000,
    "WebPO minter setup",
  );

  // Verify the minted bytes decode cleanly before caching.
  const testBytes = await minter.mint("warm");
  if (!testBytes || testBytes.length === 0) {
    throw new Error("WebPO minter verification returned empty token");
  }
  // Keep base64ToU8 referenced cleanly for existing callers/bundlers.
  void base64ToU8;

  return { minter, createdAt: Date.now() };
}

export function warmMobilePoToken(proxyBaseUrl: string): Promise<void> {
  if (!cachedMinterPromise) {
    cachedMinterPromise = initMobileMinter(proxyBaseUrl).catch((err) => {
      console.warn("[TunifyPo] warmMobilePoToken failed:", err);
      cachedMinterPromise = null;
      throw err;
    });
  }
  return cachedMinterPromise.then(() => undefined);
}

export async function mintMobilePoToken(
  proxyBaseUrl: string,
  videoId: string,
): Promise<Uint8Array> {
  if (!cachedMinterPromise) {
    cachedMinterPromise = initMobileMinter(proxyBaseUrl).catch((err) => {
      console.error("[TunifyPo] initMobileMinter failed:", err);
      cachedMinterPromise = null;
      throw err;
    });
  }
  let ctx = await cachedMinterPromise;
  if (Date.now() - ctx.createdAt > MINTER_TTL_MS) {
    cachedMinterPromise = initMobileMinter(proxyBaseUrl).catch((err) => {
      console.error("[TunifyPo] refresh initMobileMinter failed:", err);
      cachedMinterPromise = null;
      throw err;
    });
    ctx = await cachedMinterPromise;
  }

  try {
    return await withTimeout(ctx.minter.mint(videoId), 6_000, "WebPO token mint");
  } catch (err) {
    console.error("[TunifyPo] mint failed:", err);
    cachedMinterPromise = null;
    throw err;
  }
}
