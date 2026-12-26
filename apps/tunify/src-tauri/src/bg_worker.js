(function () {
  const PROXY_BASE = "__TUNIFY_PROXY_BASE__";
  const REQUEST_KEY = "O43z0dpjhgX20SCx4KAo";
  const GOOG_API_KEY = "AIzaSyDyT5W0Jh49F30Pqqtyfdf7pDLFKLJoAnw";

  function base64ToU8(b64) {
    const mod = b64.replace(/-/g, "+").replace(/_/g, "/").replace(/\./g, "=");
    const bin = atob(mod);
    const out = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
    return out;
  }

  function u8ToBase64(u8, webSafe) {
    let bin = "";
    for (let i = 0; i < u8.length; i++) bin += String.fromCharCode(u8[i]);
    const b64 = btoa(bin);
    return webSafe ? b64.replace(/\+/g, "-").replace(/\//g, "_") : b64;
  }

  function parseLooseJSON(looseJson) {
    const sanitized = looseJson.replace(/\\x([0-9A-Fa-f]{2})/g, (_m, hex) =>
      String.fromCharCode(parseInt(hex, 16)),
    );
    let jsonStr = sanitized.replace(/,\s*([\]}])/g, "$1");
    jsonStr = jsonStr.replace(/'((?:[^'\\]|\\[\s\S])*)'/g, (_m, inner) =>
      JSON.stringify(inner.replace(/\\'/g, "'")),
    );
    jsonStr = jsonStr.replace(/([{,]\s*)([a-zA-Z0-9_$]+)\s*:/g, '$1"$2":');
    const parsed = JSON.parse(jsonStr);
    for (const k in parsed) {
      const v = parsed[k];
      if (typeof v === "string" && (v.trim().startsWith("{") || v.trim().startsWith("["))) {
        try {
          parsed[k] = JSON.parse(v);
        } catch {
          // keep raw string
        }
      }
    }
    return parsed;
  }

  function resolveTrustedInterpreterUrl(raw) {
    if (typeof raw !== "string" || !raw.startsWith("//")) {
      return null;
    }
    try {
      const parsed = new URL("https:" + raw);
      if (
        parsed.protocol !== "https:" ||
        parsed.username ||
        parsed.password ||
        parsed.port
      ) {
        return null;
      }
      const host = parsed.hostname.toLowerCase();
      const trusted =
        host === "www.google.com" ||
        host === "www.gstatic.com" ||
        host === "www.youtube.com" ||
        host.endsWith(".gstatic.com") ||
        host.endsWith(".youtube.com");
      return trusted ? parsed.href : null;
    } catch {
      return null;
    }
  }

  async function proxyGetText(targetUrl) {
    const resp = await fetch(PROXY_BASE + "/yt-proxy", {
      method: "POST",
      headers: {
        "x-target-url": targetUrl,
        "x-target-method": "GET",
        "x-target-headers": JSON.stringify({
          accept: "*/*",
          "accept-language": "en-US,en;q=0.7",
        }),
      },
    });
    if (!resp.ok) {
      throw new Error("HTTP " + resp.status + " for " + targetUrl);
    }
    return resp.text();
  }

  async function initMinter() {
    let html;
    try {
      const pageResp = await fetch("https://www.youtube.com/", {
        headers: { accept: "*/*", "accept-language": "en-US,en;q=0.7" },
      });
      if (!pageResp.ok) throw new Error("HTTP " + pageResp.status);
      html = await pageResp.text();
    } catch (e) {
      // Fallback via local proxy if direct fetch fails/redirects cross-origin (e.g. consent)
      try {
        html = await proxyGetText("https://www.youtube.com/");
      } catch (e2) {
        throw new Error("fetch youtube.com: " + (e2 && e2.message ? e2.message : e2));
      }
    }

    const ytCfg = html.match(/ytcfg\.set\(({.+?})\);/s)?.[1];
    if (ytCfg) {
      window.yt = { config_: JSON.parse(ytCfg) };
    }

    const attMatch = html.match(/window\.ytAtN\(\s*({[\s\S]*?})\s*\)/);
    if (!attMatch) {
      throw new Error("Missing window.ytAtN challenge on youtube.com");
    }
    const parsed = parseLooseJSON(attMatch[1]);
    const bgChallenge = parsed && parsed.R && parsed.R.bgChallenge;
    if (!bgChallenge || !bgChallenge.program || !bgChallenge.globalName) {
      throw new Error("Invalid BotGuard challenge payload");
    }

    const urlWrapped =
      bgChallenge.interpreterUrl &&
      bgChallenge.interpreterUrl.privateDoNotAccessOrElseTrustedResourceUrlWrappedValue;
    let vmScript =
      bgChallenge.interpreterJavascript &&
      bgChallenge.interpreterJavascript.privateDoNotAccessOrElseSafeScriptWrappedValue;
    if (!vmScript && urlWrapped) {
      const interpreterUrl = resolveTrustedInterpreterUrl(urlWrapped);
      if (!interpreterUrl) {
        throw new Error("Blocked untrusted BotGuard interpreter URL");
      }
      try {
        vmScript = await proxyGetText(interpreterUrl);
      } catch (e) {
        throw new Error("fetch gstatic vmScript: " + (e && e.message ? e.message : e));
      }
    }
    if (!vmScript) {
      throw new Error("Missing BotGuard VM interpreter script");
    }

    new Function(vmScript)();

    const vm = window[bgChallenge.globalName];
    if (!vm || !vm.a) {
      throw new Error("BotGuard VM failed to expose initializer");
    }

    let asyncSnapshotFn = null;
    await new Promise((resolve, reject) => {
      try {
        vm.a(
          bgChallenge.program,
          (asyncSnap) => {
            asyncSnapshotFn = asyncSnap;
            resolve();
          },
          true,
          undefined,
          () => {},
          [[], []],
          undefined,
          false,
          [() => {}, () => {}, () => {}, () => {}, () => {}],
        );
      } catch (err) {
        reject(new Error("vm.a: " + (err && err.message ? err.message : err)));
      }
    });

    const webPoSignalOutput = [];
    const bgResponse = await new Promise((resolve, reject) => {
      if (!asyncSnapshotFn) return reject(new Error("Missing asyncSnapshotFunction"));
      asyncSnapshotFn((resp) => resolve(resp), [undefined, undefined, webPoSignalOutput, undefined]);
    });

    let itJson;
    try {
      const itResp = await fetch("https://www.youtube.com/api/jnn/v1/GenerateIT", {
        method: "POST",
        headers: {
          "content-type": "application/json+protobuf",
          "x-goog-api-key": GOOG_API_KEY,
          "x-user-agent": "grpc-web-javascript/0.1",
        },
        body: JSON.stringify([REQUEST_KEY, bgResponse]),
      });
      if (!itResp.ok) throw new Error("HTTP " + itResp.status);
      itJson = await itResp.json();
    } catch (e) {
      throw new Error("fetch GenerateIT: " + (e && e.message ? e.message : e));
    }

    const getMinter = webPoSignalOutput[0];
    if (!getMinter || !itJson || !itJson[0]) {
      throw new Error("WebPO integrity token denied by WAA (hasFn=" + Boolean(getMinter) + ")");
    }

    const mintCallback = await getMinter(base64ToU8(itJson[0]));
    if (typeof mintCallback !== "function") {
      throw new Error("BotGuard minter callback invalid");
    }

    return { mintCallback, createdAt: Date.now() };
  }

  let statePromise = null;
  function ensureMinter(forceRefresh) {
    if (forceRefresh || !statePromise) {
      statePromise = initMinter().catch((err) => {
        statePromise = null;
        throw err;
      });
    }
    return statePromise;
  }

  window.__tunifyMint = async function (reqId, videoId) {
    try {
      let ctx = await ensureMinter(false);
      if (Date.now() - ctx.createdAt > 45 * 60 * 1000) {
        ctx = await ensureMinter(true);
      }
      const bytes = await ctx.mintCallback(new TextEncoder().encode(videoId));
      if (!(bytes instanceof Uint8Array)) {
        throw new Error("Minted PO token was not a Uint8Array");
      }
      const token = u8ToBase64(bytes, true);
      await fetch(PROXY_BASE + "/bg/minted/" + encodeURIComponent(reqId), {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ ok: true, token }),
      });
    } catch (err) {
      statePromise = null;
      await fetch(PROXY_BASE + "/bg/minted/" + encodeURIComponent(reqId), {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ ok: false, error: String(err && err.message ? err.message : err) }),
      });
    }
  };

  window.__tunifyReinit = async function () {
    try {
      await ensureMinter(true);
      await fetch(PROXY_BASE + "/bg/ready", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ ok: true }),
      });
    } catch (err) {
      await fetch(PROXY_BASE + "/bg/ready", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ ok: false, error: String(err && err.message ? err.message : err) }),
      });
    }
  };

  ensureMinter(false)
    .then(() =>
      fetch(PROXY_BASE + "/bg/ready", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ ok: true }),
      }),
    )
    .catch((err) =>
      fetch(PROXY_BASE + "/bg/ready", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ ok: false, error: String(err && err.message ? err.message : err) }),
      }),
    );
})();
