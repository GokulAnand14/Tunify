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

  function parseCreateChallenge(rawData) {
    let challengeData = [];
    if (Array.isArray(rawData) && rawData.length > 1 && typeof rawData[1] === "string") {
      const buf = base64ToU8(rawData[1]);
      const decoded = new TextDecoder().decode(buf.map((b) => (b + 97) & 0xff));
      challengeData = JSON.parse(decoded || "[]");
    } else if (Array.isArray(rawData) && rawData.length && typeof rawData[0] === "object") {
      challengeData = rawData[0];
    }
    const wrappedScript = challengeData[1];
    const wrappedUrl = challengeData[2];
    const program = challengeData[4];
    const globalName = challengeData[5];
    const scriptStr = Array.isArray(wrappedScript)
      ? wrappedScript.find((v) => v && typeof v === "string")
      : undefined;
    const urlStr = Array.isArray(wrappedUrl)
      ? wrappedUrl.find((v) => v && typeof v === "string")
      : undefined;
    if (!program || !globalName) return null;
    return {
      program,
      globalName,
      interpreterJavascript: scriptStr
        ? { privateDoNotAccessOrElseSafeScriptWrappedValue: scriptStr }
        : undefined,
      interpreterUrl: urlStr
        ? { privateDoNotAccessOrElseTrustedResourceUrlWrappedValue: urlStr }
        : undefined,
    };
  }

  async function proxyGetText(targetUrl) {
    let lastErr;
    for (let attempt = 0; attempt < 3; attempt++) {
      try {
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
        return await resp.text();
      } catch (err) {
        lastErr = err;
        await new Promise((r) => setTimeout(r, 250 * (attempt + 1)));
      }
    }
    throw lastErr;
  }

  async function proxyPostJson(targetUrl, headers, bodyStr) {
    let lastErr;
    for (let attempt = 0; attempt < 2; attempt++) {
      try {
        const resp = await fetch(PROXY_BASE + "/yt-proxy", {
          method: "POST",
          headers: {
            "x-target-url": targetUrl,
            "x-target-method": "POST",
            "x-target-headers": JSON.stringify(headers),
          },
          body: bodyStr,
        });
        if (!resp.ok) {
          throw new Error("HTTP " + resp.status + " for " + targetUrl);
        }
        return await resp.json();
      } catch (err) {
        lastErr = err;
        await new Promise((r) => setTimeout(r, 250 * (attempt + 1)));
      }
    }
    throw lastErr;
  }

  function loadScriptTag(src) {
    return new Promise((resolve, reject) => {
      const s = document.createElement("script");
      s.src = src;
      s.async = true;
      s.onload = () => resolve();
      s.onerror = () => reject(new Error("script load failed: " + src));
      (document.head || document.documentElement).appendChild(s);
    });
  }

  function reportReady(ok, err) {
    if (window.__tunifyBgBridge) {
      window.__tunifyBgBridge.onReady(Boolean(ok), err ? String(err) : "");
    }
  }

  function reportMinted(reqId, ok, token, err) {
    if (window.__tunifyBgBridge) {
      window.__tunifyBgBridge.onMinted(
        String(reqId),
        Boolean(ok),
        token ? String(token) : "",
        err ? String(err) : "",
      );
    }
  }

  async function fetchChallenge() {
    try {
      let html;
      try {
        const pageResp = await fetch("https://www.youtube.com/", {
          headers: { accept: "*/*", "accept-language": "en-US,en;q=0.7" },
        });
        if (!pageResp.ok) throw new Error("HTTP " + pageResp.status);
        html = await pageResp.text();
      } catch (_e) {
        html = await proxyGetText("https://www.youtube.com/");
      }

      const ytCfg = html.match(/ytcfg\.set\(({.+?})\);/s)?.[1];
      if (ytCfg) {
        window.yt = { config_: JSON.parse(ytCfg) };
      }

      const attMatch = html.match(/window\.ytAtN\(\s*({[\s\S]*?})\s*\)/);
      if (attMatch) {
        const parsed = parseLooseJSON(attMatch[1]);
        const bgChallenge = parsed && parsed.R && parsed.R.bgChallenge;
        if (bgChallenge && bgChallenge.program && bgChallenge.globalName) {
          return bgChallenge;
        }
      }
    } catch (_eHtml) {
      // fall through to WAA Create endpoint
    }

    const createUrl = "https://www.youtube.com/api/jnn/v1/Create";
    const createHeaders = {
      "content-type": "application/json+protobuf",
      "x-goog-api-key": GOOG_API_KEY,
      "x-user-agent": "grpc-web-javascript/0.1",
    };
    const createBody = JSON.stringify([REQUEST_KEY]);
    let raw;
    try {
      const createResp = await fetch(createUrl, {
        method: "POST",
        headers: createHeaders,
        body: createBody,
      });
      if (!createResp.ok) {
        throw new Error("BotGuard Create HTTP " + createResp.status);
      }
      raw = await createResp.json();
    } catch (_eDirect) {
      raw = await proxyPostJson(createUrl, createHeaders, createBody);
    }
    const ch = parseCreateChallenge(raw);
    if (!ch) {
      throw new Error("Invalid BotGuard Create challenge payload");
    }
    return ch;
  }

  async function initMinter() {
    const bgChallenge = await fetchChallenge();

    const urlWrapped =
      bgChallenge.interpreterUrl &&
      bgChallenge.interpreterUrl.privateDoNotAccessOrElseTrustedResourceUrlWrappedValue;
    let vmScript =
      bgChallenge.interpreterJavascript &&
      bgChallenge.interpreterJavascript.privateDoNotAccessOrElseSafeScriptWrappedValue;

    let loadedViaTag = false;
    if (!vmScript && urlWrapped) {
      try {
        await loadScriptTag("https:" + urlWrapped);
        loadedViaTag = true;
      } catch (_eTag) {
        vmScript = await proxyGetText("https:" + urlWrapped);
      }
    }
    if (!loadedViaTag) {
      if (!vmScript) {
        throw new Error("Missing BotGuard VM interpreter script");
      }
      new Function(vmScript)();
    }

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

    const itUrl = "https://www.youtube.com/api/jnn/v1/GenerateIT";
    const itHeaders = {
      "content-type": "application/json+protobuf",
      "x-goog-api-key": GOOG_API_KEY,
      "x-user-agent": "grpc-web-javascript/0.1",
    };
    const itBody = JSON.stringify([REQUEST_KEY, bgResponse]);
    let itJson;
    try {
      const itResp = await fetch(itUrl, {
        method: "POST",
        headers: itHeaders,
        body: itBody,
      });
      if (!itResp.ok) throw new Error("HTTP " + itResp.status);
      itJson = await itResp.json();
    } catch (_eDirect) {
      try {
        itJson = await proxyPostJson(itUrl, itHeaders, itBody);
      } catch (e) {
        throw new Error("fetch GenerateIT: " + (e && e.message ? e.message : e));
      }
    }

    const getMinter = webPoSignalOutput[0];
    if (!getMinter || !itJson || !itJson[0]) {
      throw new Error(
        "WebPO integrity token denied by WAA (hasFn=" +
          Boolean(getMinter) +
          ", hasIt=" +
          Boolean(itJson && itJson[0]) +
          ")",
      );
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
      reportMinted(reqId, true, token, "");
    } catch (err) {
      statePromise = null;
      reportMinted(reqId, false, "", String(err && err.message ? err.message : err));
    }
  };

  window.__tunifyReinit = async function () {
    try {
      await ensureMinter(true);
      reportReady(true, "");
    } catch (err) {
      reportReady(false, String(err && err.message ? err.message : err));
    }
  };

  ensureMinter(false)
    .then(() => reportReady(true, ""))
    .catch((err) => reportReady(false, String(err && err.message ? err.message : err)));
})();
