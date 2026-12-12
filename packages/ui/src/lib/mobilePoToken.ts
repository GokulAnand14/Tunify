import { base64ToU8 } from "bgutils-js/utils";

const REQUEST_KEY = "O43z0dpjhgX20SCx4KAo";
const GOOG_API_KEY = "AIzaSyDyT5W0Jh49F30Pqqtyfdf7pDLFKLJoAnw";
const MINTER_TTL_MS = 45 * 60 * 1000;

interface MinterState {
  mintCallback: (identifier: Uint8Array) => Promise<Uint8Array>;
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

function parseLooseJSON(looseJson: string): Record<string, unknown> {
  const sanitized = looseJson.replace(/\\x([0-9A-Fa-f]{2})/g, (_m, hex) =>
    String.fromCharCode(parseInt(hex, 16)),
  );
  let jsonStr = sanitized.replace(/,\s*([\]}])/g, "$1");
  jsonStr = jsonStr.replace(/'((?:[^'\\]|\\[\s\S])*)'/g, (_m, inner) =>
    JSON.stringify(inner.replace(/\\'/g, "'")),
  );
  jsonStr = jsonStr.replace(/([{,]\s*)([a-zA-Z0-9_$]+)\s*:/g, '$1"$2":');
  const parsed = JSON.parse(jsonStr) as Record<string, unknown>;
  for (const k of Object.keys(parsed)) {
    const v = parsed[k];
    if (typeof v === "string" && (v.trim().startsWith("{") || v.trim().startsWith("["))) {
      try {
        parsed[k] = JSON.parse(v);
      } catch {
        // preserve raw string
      }
    }
  }
  return parsed;
}

async function proxyFetchText(
  proxyBaseUrl: string,
  targetUrl: string,
  method = "GET",
  headers: Record<string, string> = {
    accept: "*/*",
    "accept-language": "en-US,en;q=0.7",
  },
  body?: string,
): Promise<string> {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 12_000);
  try {
    const resp = await fetch(`${proxyBaseUrl}/yt-proxy`, {
      method: "POST",
      headers: {
        "x-target-url": targetUrl,
        "x-target-method": method,
        "x-target-headers": JSON.stringify(headers),
      },
      body,
      signal: controller.signal,
    });
    if (!resp.ok) {
      throw new Error(`Proxy HTTP ${resp.status} for ${targetUrl}`);
    }
    return await resp.text();
  } finally {
    clearTimeout(timer);
  }
}

async function initMobileMinter(proxyBaseUrl: string): Promise<MinterState> {
  const html = await proxyFetchText(proxyBaseUrl, "https://www.youtube.com/");
  const ytCfgMatch = html.match(/ytcfg\.set\(({.+?})\);/s)?.[1];
  if (ytCfgMatch) {
    try {
      (window as unknown as { yt?: { config_: unknown } }).yt = {
        config_: JSON.parse(ytCfgMatch),
      };
    } catch {
      // ignore non-critical ytcfg parse errors
    }
  }

  const attMatch = html.match(/window\.ytAtN\(\s*({[\s\S]*?})\s*\)/);
  if (!attMatch) {
    throw new Error("Missing BotGuard challenge on YouTube mobile fetch");
  }

  const parsed = parseLooseJSON(attMatch[1]) as {
    R?: {
      bgChallenge?: {
        program?: string;
        globalName?: string;
        interpreterUrl?: { privateDoNotAccessOrElseTrustedResourceUrlWrappedValue?: string };
        interpreterJavascript?: { privateDoNotAccessOrElseSafeScriptWrappedValue?: string };
      };
    };
  };

  const bgChallenge = parsed.R?.bgChallenge;
  if (!bgChallenge?.program || !bgChallenge?.globalName) {
    throw new Error("Invalid BotGuard challenge payload");
  }

  const urlWrapped =
    bgChallenge.interpreterUrl?.privateDoNotAccessOrElseTrustedResourceUrlWrappedValue;
  let vmScript =
    bgChallenge.interpreterJavascript?.privateDoNotAccessOrElseSafeScriptWrappedValue;

  if (!vmScript && urlWrapped) {
    vmScript = await proxyFetchText(proxyBaseUrl, `https:${urlWrapped}`);
  }
  if (!vmScript) {
    throw new Error("Missing BotGuard VM interpreter script");
  }

  new Function(vmScript)();

  const vm = (window as unknown as Record<string, { a?: (...args: unknown[]) => void }>)[
    bgChallenge.globalName
  ];
  if (!vm?.a) {
    throw new Error("BotGuard VM failed to expose initializer");
  }

  type SnapFn = (cb: (resp: string) => void, args: unknown[]) => void;
  const asyncSnapshotFn = await withTimeout(
    new Promise<SnapFn>((resolve, reject) => {
      try {
        vm.a!(
          bgChallenge.program,
          (asyncSnap: SnapFn) => resolve(asyncSnap),
          true,
          undefined,
          () => {},
          [[], []],
          undefined,
          false,
          [() => {}, () => {}, () => {}, () => {}, () => {}],
        );
      } catch (err) {
        reject(new Error(`BotGuard vm.a failed: ${String(err)}`));
      }
    }),
    10_000,
    "BotGuard VM init",
  );

  const webPoSignalOutput: ((integrity: Uint8Array) => Promise<(id: Uint8Array) => Promise<Uint8Array>>)[] = [];
  const bgResponse = await withTimeout(
    new Promise<string>((resolve) => {
      asyncSnapshotFn((resp: string) => resolve(resp), [
        undefined,
        undefined,
        webPoSignalOutput,
        undefined,
      ]);
    }),
    10_000,
    "BotGuard snapshot",
  );

  const itText = await proxyFetchText(
    proxyBaseUrl,
    "https://www.youtube.com/api/jnn/v1/GenerateIT",
    "POST",
    {
      "content-type": "application/json+protobuf",
      "x-goog-api-key": GOOG_API_KEY,
      "x-user-agent": "grpc-web-javascript/0.1",
    },
    JSON.stringify([REQUEST_KEY, bgResponse]),
  );
  const itJson = JSON.parse(itText) as string[];
  const getMinter = webPoSignalOutput[0];
  if (!getMinter || !itJson?.[0]) {
    throw new Error("Mobile WebPO integrity token rejected");
  }

  const mintCallback = await withTimeout(
    getMinter(base64ToU8(itJson[0])),
    8_000,
    "WebPO minter setup",
  );
  if (typeof mintCallback !== "function") {
    throw new Error("Mobile WebPO minter callback invalid");
  }

  return { mintCallback, createdAt: Date.now() };
}

export async function mintMobilePoToken(
  proxyBaseUrl: string,
  videoId: string,
): Promise<Uint8Array> {
  if (!cachedMinterPromise) {
    console.info("[TunifyPo] initializing mobile BotGuard minter");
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
    const token = await withTimeout(
      ctx.mintCallback(new TextEncoder().encode(videoId)),
      8_000,
      "WebPO token mint",
    );
    console.info("[TunifyPo] minted token bytes=", token?.length ?? 0);
    return token;
  } catch (err) {
    console.error("[TunifyPo] mintCallback failed:", err);
    cachedMinterPromise = null;
    throw err;
  }
}
