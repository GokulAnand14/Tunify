(function () {
  if (window.__tunifyWatchHookInstalled) return;
  window.__tunifyWatchHookInstalled = true;

  const REQ_ID = "__TUNIFY_REQ_ID__";
  const VIDEO_ID = "__TUNIFY_VIDEO_ID__";
  const STARTED_AT = Date.now();
  const MAX_WAIT_MS = 9500;
  const MAX_CANDIDATES = 64;
  const DEBUG = false;
  const candidates = [];
  let firstPoSeenAt = 0;
  let done = false;
  let pollTimer = null;
  let hardTimer = null;

  function dbg(msg) {
    if (!DEBUG) return;
    try {
      if (window.__tunifyBgBridge && window.__tunifyBgBridge.onWatchDebug) {
        window.__tunifyBgBridge.onWatchDebug(REQ_ID + " " + msg);
      }
    } catch (_e) {}
  }

  function readUmpVarint(u8, pos) {
    if (pos >= u8.length) return [-1, pos];
    const b0 = u8[pos];
    const len = b0 < 128 ? 1 : b0 < 192 ? 2 : b0 < 224 ? 3 : b0 < 240 ? 4 : 5;
    if (pos + len > u8.length) return [-1, pos];
    let v = 0;
    if (len === 1) v = b0;
    else if (len === 2) v = (b0 & 0x3f) | (u8[pos + 1] << 6);
    else if (len === 3) v = (b0 & 0x1f) | (u8[pos + 1] << 5) | (u8[pos + 2] << 13);
    else if (len === 4) v = (b0 & 0x0f) | (u8[pos + 1] << 4) | (u8[pos + 2] << 12) | (u8[pos + 3] << 20);
    else v = (u8[pos + 1] | (u8[pos + 2] << 8) | (u8[pos + 3] << 16) | (u8[pos + 4] << 24)) >>> 0;
    return [v, pos + len];
  }

  function parseUmpSps(u8) {
    let lastSps = -1;
    let pos = 0;
    while (pos < u8.length) {
      const [pType, o1] = readUmpVarint(u8, pos);
      const [pSize, o2] = readUmpVarint(u8, o1);
      if (pType < 0 || pSize < 0 || o2 + pSize > u8.length) break;
      if (pType === 58 && pSize >= 2 && u8[o2] === 8) {
        lastSps = u8[o2 + 1];
      }
      pos = o2 + pSize;
    }
    return lastSps;
  }

  function toB64(u8) {
    let s = "";
    for (let i = 0; i < u8.length; i++) s += String.fromCharCode(u8[i]);
    return btoa(s);
  }

  function readVarint(u8, st) {
    let val = 0;
    let mul = 1;
    while (st.pos < u8.length) {
      const b = u8[st.pos++];
      val += (b & 0x7f) * mul;
      if ((b & 0x80) === 0) return val;
      mul *= 128;
      if (mul > 1e15) break;
    }
    return val;
  }

  function skipField(u8, st, wireType) {
    if (wireType === 0) {
      readVarint(u8, st);
      return true;
    }
    if (wireType === 1) {
      st.pos += 8;
      return true;
    }
    if (wireType === 2) {
      const len = readVarint(u8, st);
      st.pos += len;
      return true;
    }
    if (wireType === 5) {
      st.pos += 4;
      return true;
    }
    return false;
  }

  function extractPoTokenLen(u8) {
    try {
      const st = { pos: 0 };
      while (st.pos < u8.length) {
        const tag = readVarint(u8, st);
        const field = tag >>> 3;
        const wire = tag & 7;
        if (field === 19 && wire === 2) {
          const len = readVarint(u8, st);
          const end = Math.min(u8.length, st.pos + len);
          while (st.pos < end) {
            const subTag = readVarint(u8, st);
            const subField = subTag >>> 3;
            const subWire = subTag & 7;
            if (subField === 2 && subWire === 2) {
              return readVarint(u8, st);
            }
            if (!skipField(u8, st, subWire)) break;
          }
          st.pos = end;
        } else if (!skipField(u8, st, wire)) {
          break;
        }
      }
    } catch (_e) {
      // ignore malformed payloads
    }
    return 0;
  }

  function finish(ok, payloadJson, errMsg) {
    if (done) return;
    done = true;
    if (pollTimer) {
      clearInterval(pollTimer);
      pollTimer = null;
    }
    if (hardTimer) {
      clearTimeout(hardTimer);
      hardTimer = null;
    }
    try {
      const v = document.querySelector("video");
      if (v) {
        v.muted = true;
        v.volume = 0;
        v.pause();
      }
    } catch (_e) {}
    try {
      if (window.__tunifyBgBridge && window.__tunifyBgBridge.onWatchSabr) {
        window.__tunifyBgBridge.onWatchSabr(REQ_ID, ok, payloadJson || "", errMsg || "");
      }
    } catch (_e) {}
  }

  function getPlayerResponse() {
    return (
      window.ytInitialPlayerResponse ||
      (window.ytplayer && window.ytplayer.config && window.ytplayer.config.args && window.ytplayer.config.args.raw_player_response) ||
      null
    );
  }

  function tryResolve() {
    if (done) return;
    const pr = getPlayerResponse();
    if (!pr) return;

    const ps = pr.playabilityStatus;
    if (ps && ps.status && ps.status !== "OK" && ps.status !== "LIVE_STREAM_OFFLINE") {
      finish(false, "", ps.reason || "Track not playable (" + ps.status + ")");
      return;
    }

    const sd = pr.streamingData;
    const uCfg =
      pr.playerConfig &&
      pr.playerConfig.mediaCommonConfig &&
      pr.playerConfig.mediaCommonConfig.mediaUstreamerRequestConfig &&
      pr.playerConfig.mediaCommonConfig.mediaUstreamerRequestConfig.videoPlaybackUstreamerConfig;
    const formats = (sd && sd.adaptiveFormats) || [];
    if (!sd || !sd.serverAbrStreamingUrl || !uCfg || !formats.length) return;

    let mainEi = "";
    try {
      mainEi = new URL(sd.serverAbrStreamingUrl).searchParams.get("ei") || "";
    } catch (_e) {}

    let picked = null;
    for (let i = candidates.length - 1; i >= 0; i--) {
      const c = candidates[i];
      if (mainEi) {
        try {
          const ei = new URL(c.url).searchParams.get("ei") || "";
          if (ei && ei !== mainEi) continue;
        } catch (_e) {}
      }
      if (c.poLen > 40) {
        if (!firstPoSeenAt) firstPoSeenAt = Date.now();
        if (c.spsStatus === 1) {
          picked = c;
          break;
        }
        if (!picked) picked = c;
      }
    }

    if (picked && (picked.spsStatus === 1 || (firstPoSeenAt && Date.now() - firstPoSeenAt > 2500))) {
      dbg("resolve poLen=" + picked.poLen + " sps=" + picked.spsStatus);
      finish(
        true,
        JSON.stringify({
          url: picked.url,
          abrBodyB64: picked.bodyB64,
          uCfg: uCfg,
          formats: formats,
          ua: navigator.userAgent,
          videoId: VIDEO_ID,
          poLen: picked.poLen,
        }),
        "",
      );
      return;
    }
  }

  function recordRequest(url, body) {
    if (done || !url || url.indexOf("googlevideo.com/videoplayback") === -1 || !body) return null;
    try {
      const view =
        body instanceof Uint8Array
          ? body
          : ArrayBuffer.isView(body)
            ? new Uint8Array(body.buffer, body.byteOffset, body.byteLength)
            : body instanceof ArrayBuffer
              ? new Uint8Array(body)
              : null;
      if (!view || view.byteLength < 16) return null;
      const poLen = extractPoTokenLen(view);
      const entry = { url: String(url), bodyB64: toB64(view), poLen: poLen, spsStatus: -1 };
      if (candidates.length >= MAX_CANDIDATES) {
        candidates.shift();
      }
      candidates.push(entry);
      dbg("req#" + candidates.length + " poLen=" + poLen);
      tryResolve();
      return entry;
    } catch (_e) {
      return null;
    }
  }

  function inspectResponseBuffer(entry, respStatus, ab) {
    if (!entry || !ab || done) return;
    const u8 = new Uint8Array(ab);
    const sps = parseUmpSps(u8);
    if (sps >= 0) entry.spsStatus = sps;
    dbg("resp poLen=" + entry.poLen + " http=" + respStatus + " bytes=" + u8.byteLength + " sps=" + sps);
    tryResolve();
  }

  const origFetch = window.fetch;
  window.fetch = function (input, init) {
    const url = typeof input === "string" ? input : (input && input.url) || "";
    let entryPromise = null;
    if (!done && url.indexOf("googlevideo.com/videoplayback") !== -1) {
      if (init && init.body) {
        entryPromise = Promise.resolve(recordRequest(url, init.body));
      } else if (input && typeof input === "object" && input.clone) {
        entryPromise = input
          .clone()
          .arrayBuffer()
          .then(function (ab) {
            return recordRequest(url, ab);
          })
          .catch(function () {
            return null;
          });
      }
    }
    const resPromise = origFetch.apply(this, arguments);
    if (entryPromise) {
      resPromise
        .then(function (res) {
          if (!res || !res.clone) return;
          return res
            .clone()
            .arrayBuffer()
            .then(function (ab) {
              return entryPromise.then(function (entry) {
                inspectResponseBuffer(entry, res.status, ab);
              });
            });
        })
        .catch(function () {});
    }
    return resPromise;
  };

  const origOpen = XMLHttpRequest.prototype.open;
  const origSend = XMLHttpRequest.prototype.send;
  XMLHttpRequest.prototype.open = function (_method, url) {
    this.__tunifyUrl = String(url || "");
    return origOpen.apply(this, arguments);
  };
  XMLHttpRequest.prototype.send = function (body) {
    if (!done && this.__tunifyUrl && body) {
      const entry = recordRequest(this.__tunifyUrl, body);
      if (entry && this.addEventListener) {
        const xhr = this;
        this.addEventListener("load", function () {
          if (xhr.response instanceof ArrayBuffer) {
            inspectResponseBuffer(entry, xhr.status, xhr.response);
          }
        });
      }
    }
    return origSend.apply(this, arguments);
  };

  hardTimer = setTimeout(function () {
    if (done) return;
    dbg("internal timeout after " + (Date.now() - STARTED_AT) + "ms candidates=" + candidates.length);
    finish(false, "", "Watch SABR hook did not capture a PO token in time");
  }, MAX_WAIT_MS);

  pollTimer = setInterval(function () {
    if (done) return;
    if (Date.now() - STARTED_AT > MAX_WAIT_MS) {
      finish(false, "", "Watch SABR hook timed out");
      return;
    }
    try {
      tryResolve();
      if (done) return;
      const skipBtn = document.querySelector(".ytp-skip-ad-button, .ytp-ad-skip-button-modern, .ytp-ad-skip-button");
      if (skipBtn && skipBtn.click) skipBtn.click();
      const v = document.querySelector("video");
      if (v) {
        v.muted = true;
        v.volume = 0;
        if (!v.__tunifyMuteGuarded) {
          v.__tunifyMuteGuarded = true;
          v.addEventListener("volumechange", function () {
            if (!v.muted || v.volume > 0) {
              v.muted = true;
              v.volume = 0;
            }
          });
        }
        const mp = document.getElementById("movie_player");
        if (mp && mp.mute) {
          try { mp.mute(); } catch (_e) {}
        }
        if (v.paused) {
          const playBtn = document.querySelector(".ytp-large-play-button, button[aria-label='Play']");
          if (playBtn && playBtn.click) {
            try { playBtn.click(); } catch (_e) {}
          }
          if (mp && mp.playVideo) {
            try { mp.playVideo(); } catch (_e) {}
          }
          v.play().catch(function () {});
        }
        const isAd = Boolean(document.querySelector(".ad-showing"));
        if (!isAd && v.readyState >= 1 && v.currentTime < 45) {
          v.currentTime = Math.min(90, (v.duration || 120) * 0.5);
        }
      }
    } catch (_e) {}
  }, 250);
})();
