"""
Captures genuine high-DPI screenshots of the real @tunify/app Svelte 5 UI
across Studio Paper, Archival Noir, Signal Crimson, Stream Inspector, and Mobile viewports.
"""
import json
import os
import subprocess
import time
import urllib.request
from playwright.sync_api import sync_playwright

OUT_DIR = os.path.abspath("apps/promo/public/captures")
os.makedirs(OUT_DIR, exist_ok=True)


def svg_cover(bg1: str, bg2: str, accent: str, label: str, sub: str) -> str:
    svg = f'''<svg xmlns="http://www.w3.org/2000/svg" width="600" height="600" viewBox="0 0 600 600">
  <defs>
    <linearGradient id="g" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0%" stop-color="{bg1}"/>
      <stop offset="100%" stop-color="{bg2}"/>
    </linearGradient>
  </defs>
  <rect width="600" height="600" fill="url(#g)"/>
  <circle cx="300" cy="300" r="210" fill="none" stroke="{accent}" stroke-width="3" stroke-opacity="0.45"/>
  <circle cx="300" cy="300" r="145" fill="none" stroke="#f2efe9" stroke-width="1.5" stroke-opacity="0.22"/>
  <circle cx="300" cy="300" r="34" fill="{accent}"/>
  <circle cx="300" cy="300" r="10" fill="{bg2}"/>
  <text x="48" y="88" fill="#f2efe9" font-family="monospace" font-size="22" letter-spacing="4" opacity="0.75">{sub}</text>
  <text x="48" y="534" fill="#f2efe9" font-family="sans-serif" font-weight="700" font-size="44" letter-spacing="-1">{label}</text>
</svg>'''
    import base64
    return "data:image/svg+xml;base64," + base64.b64encode(svg.encode("utf-8")).decode("ascii")


TRACKS = [
    {
        "id": "fur-elise-woo59",
        "title": "Bagatelle No. 25 in A Minor (Für Elise)",
        "artists": [{"name": "Ludwig van Beethoven"}],
        "album": {"title": "Studio Felt Pressings · Vol. I"},
        "duration_secs": 178,
        "thumbnail_url": svg_cover("#1f222a", "#0d0e12", "#eb3223", "FÜR ELISE", "WOO 59 // 48KHZ"),
        "source": "yt_music",
    },
    {
        "id": "clair-de-lune",
        "title": "Clair de Lune (Suite Bergamasque)",
        "artists": [{"name": "Claude Debussy"}],
        "album": {"title": "Archival Piano Sessions"},
        "duration_secs": 304,
        "thumbnail_url": svg_cover("#2a251d", "#14120e", "#d9b978", "CLAIR DE LUNE", "L. 75 // OPUS 160"),
        "source": "yt_music",
    },
    {
        "id": "gymnopedie-1",
        "title": "Gymnopédie No. 1 — Lent et douloureux",
        "artists": [{"name": "Erik Satie"}],
        "album": {"title": "Paper & Wax"},
        "duration_secs": 192,
        "thumbnail_url": svg_cover("#401815", "#160a09", "#eb3223", "GYMNOPÉDIE I", "1888 // CACHED"),
        "source": "yt_music",
    },
    {
        "id": "nocturne-op9",
        "title": "Nocturne in E-Flat Major, Op. 9 No. 2",
        "artists": [{"name": "Frédéric Chopin"}],
        "album": {"title": "Noir Editions"},
        "duration_secs": 266,
        "thumbnail_url": svg_cover("#1b2128", "#0c0f13", "#22c55e", "NOCTURNE OP.9", "CHOPIN // LOSSLESS"),
        "source": "yt_music",
    },
    {
        "id": "prelude-bwv846",
        "title": "Prelude in C Major, BWV 846",
        "artists": [{"name": "Johann Sebastian Bach"}],
        "album": {"title": "Well-Tempered Clavier"},
        "duration_secs": 144,
        "thumbnail_url": svg_cover("#231f20", "#111011", "#eb3223", "PRELUDE IN C", "BWV 846 // LOCAL"),
        "source": "local",
    },
]

PLAYBACK_STATE = {
    "status": "playing",
    "current_track": TRACKS[0],
    "stream_info": {
        "video_id": "fur-elise-woo59",
        "codec": "opus",
        "bitrate_kbps": 160,
        "sample_rate_hz": 48000,
        "source_host": "127.0.0.1:49152",
        "proxy_url": "http://127.0.0.1:49152/stream/fur-elise-woo59",
        "cached": True,
        "cache_path": "C:\\Users\\gokul\\AppData\\Local\\Tunify\\cache\\fur-elise-woo59.opus",
        "sponsorblock_segments": [{"start_secs": 0.0, "end_secs": 4.2, "category": "intro"}],
    },
    "position_secs": 68.4,
    "duration_secs": 178.0,
    "volume": 0.85,
    "repeat": "all",
    "shuffle": False,
    "incognito": False,
    "queue": TRACKS,
    "queue_index": 0,
}

SETTINGS = {
    "ai_enabled": False,
    "nvidia_api_key_set": False,
    "ai_model": "minimaxai/minimax-m3.1-flash",
    "ai_endpoint": "https://integrate.api.nvidia.com/v1/chat/completions",
    "sponsorblock_enabled": True,
    "preferred_audio_quality": "high",
    "cache_max_mb": 2048,
}

SNAPSHOT = {
    "active_stream": PLAYBACK_STATE["stream_info"],
    "cache_bytes": 412_880_000,
    "cached_tracks": 48,
    "sponsor_segments_skipped": 17,
    "ai_enabled": False,
    "ai_logs": [],
    "network_policy": "Direct innertube + 127.0.0.1 local cache proxy · Zero telemetry",
}

LYRICS = {
    "track_id": "fur-elise-woo59",
    "source": "lrclib",
    "synced_lines": [
        {"time_secs": 12.0, "text": "[Motif I]  E5 · D#5 · E5 · D#5 · E5 · B4 · D5 · C5 · A4"},
        {"time_secs": 34.0, "text": "[Cadence]  C4 · E4 · A4 → B4  (E2 · E3 · G#3 arpeggio)"},
        {"time_secs": 52.0, "text": "[Bridge]   E4 · G#4 · B4 → C5  (Poco moto · A minor)"},
        {"time_secs": 66.0, "text": "[Theme B]  B4 · C5 · D5 · C5 — bright C major lift"},
        {"time_secs": 84.0, "text": "[Return]   F5 · E5 · D5 · B4 — suspended tension"},
        {"time_secs": 104.0, "text": "[Reprise]  E5 · D#5 · E5 · B4 · D5 · C5 · A4"},
        {"time_secs": 126.0, "text": "[Coda]     A2 · E3 · A3 · C4 · E4 · A4 — final ring"},
    ],
}

INIT_SCRIPT = f"""
(() => {{
  const playback = {json.dumps(PLAYBACK_STATE)};
  const tracks = {json.dumps(TRACKS)};
  const settings = {json.dumps(SETTINGS)};
  const snapshot = {json.dumps(SNAPSHOT)};
  const lyrics = {json.dumps(LYRICS)};
  const callbacks = new Map();
  let cbSeq = 1;

  window.__TAURI_INTERNALS__ = {{
    metadata: {{
      currentWindow: {{ label: "main" }},
      currentWebview: {{ windowLabel: "main", label: "main" }},
    }},
    transformCallback(callback, once) {{
      const id = cbSeq++;
      callbacks.set(id, {{ callback, once }});
      return id;
    }},
    unregisterCallback(id) {{
      callbacks.delete(id);
    }},
    async invoke(cmd, args = {{}}) {{
      switch (cmd) {{
        case "get_playback_state": return playback;
        case "get_settings": return settings;
        case "get_home_recommendations": return tracks;
        case "list_liked_tracks": return tracks.slice(0, 3);
        case "list_history": return tracks;
        case "list_playlists": return [
          {{ id: "pl-1", name: "Late Night Felt Piano", description: "Cached lossless", track_count: 14, created_at: 1700000000, updated_at: 1700000000 }},
          {{ id: "pl-2", name: "Noir Coding Focus", description: "Zero ads", track_count: 22, created_at: 1700000000, updated_at: 1700000000 }},
        ];
        case "get_transparency_snapshot": return snapshot;
        case "fetch_lyrics": return lyrics;
        case "check_for_updates": return {{ update_available: false, current_version: "0.1.4", latest_version: "0.1.4", release_name: "v0.1.4", release_notes: "", release_url: "", download_url: "", platform: "windows" }};
        case "plugin:event|listen": {{
          if (args.event === "tunify://playback-state" && args.handler) {{
            setTimeout(() => {{
              const entry = callbacks.get(args.handler);
              if (entry) entry.callback({{ payload: playback }});
            }}, 120);
          }}
          return 1;
        }}
        case "plugin:event|unlisten": return null;
        default: return null;
      }}
    }},
  }};
}})();
"""


import functools
import http.server
import threading


def start_dist_server():
    dist_dir = os.path.abspath("apps/tunify/dist")
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=dist_dir)

    class QuietHandler(http.server.SimpleHTTPRequestHandler):
        def __init__(self, *args, **kwargs):
            super().__init__(*args, directory=dist_dir, **kwargs)
        def log_message(self, format, *args):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), QuietHandler)
    port = server.server_address[1]
    t = threading.Thread(target=server.serve_forever, daemon=True)
    t.start()
    return server, f"http://127.0.0.1:{port}"


def main():
    server, base_url = start_dist_server()
    try:
        with sync_playwright() as p:
            browser = p.chromium.launch()

            # 1. Desktop 1440x900 @ 2x -> 2880x1800 crisp captures
            ctx = browser.new_context(viewport={"width": 1440, "height": 900}, device_scale_factor=2)
            ctx.add_init_script(INIT_SCRIPT)
            page = ctx.new_page()
            page.goto(base_url, wait_until="networkidle")
            page.wait_for_timeout(900)

            # Paper Deck
            page.screenshot(path=os.path.join(OUT_DIR, "deck_paper.png"))

            # Paper Inspector
            page.locator("button[data-tip='Inspector']").click()
            page.wait_for_timeout(700)
            page.screenshot(path=os.path.join(OUT_DIR, "inspector_paper.png"))

            # Switch to Archival Noir + Lyrics
            page.locator("button[aria-label='Settings']").click()
            page.wait_for_timeout(500)
            page.get_by_text("Archival Noir").click()
            page.wait_for_timeout(400)
            page.locator("nav.studio-nav button", has_text="Deck").click()
            page.wait_for_timeout(600)
            lyr_btn = page.locator("button", has_text="Lyrics").first
            if lyr_btn.count() > 0:
                lyr_btn.click()
                page.wait_for_timeout(700)
            page.screenshot(path=os.path.join(OUT_DIR, "deck_noir_lyrics.png"))

            # Close lyrics via "Overview", switch to Signal Crimson
            ov_btn = page.locator("button", has_text="Overview").first
            if ov_btn.count() > 0:
                ov_btn.click()
                page.wait_for_timeout(400)
            page.locator("button[aria-label='Settings']").click()
            page.wait_for_timeout(500)
            page.get_by_text("Signal Crimson").click()
            page.wait_for_timeout(400)
            page.locator("nav.studio-nav button", has_text="Deck").click()
            page.wait_for_timeout(700)
            page.screenshot(path=os.path.join(OUT_DIR, "deck_crimson.png"))
            ctx.close()

            # 2. Mobile 390x844 @ 3x -> 1170x2532 crisp captures
            m_ctx = browser.new_context(
                viewport={"width": 390, "height": 844},
                device_scale_factor=3,
                is_mobile=True,
                has_touch=True,
            )
            m_ctx.add_init_script(INIT_SCRIPT)
            mpage = m_ctx.new_page()
            mpage.goto(base_url, wait_until="networkidle")
            mpage.wait_for_timeout(900)
            mpage.screenshot(path=os.path.join(OUT_DIR, "mobile_paper.png"))

            mpage.locator("button", has_text="Settings").last.click()
            mpage.wait_for_timeout(500)
            mpage.get_by_text("Signal Crimson").click()
            mpage.wait_for_timeout(400)
            mpage.locator("button", has_text="Deck").last.click()
            mpage.wait_for_timeout(700)
            mpage.screenshot(path=os.path.join(OUT_DIR, "mobile_crimson.png"))
            m_ctx.close()
            browser.close()
            print("Captured all 6 UI screenshots in", OUT_DIR)
    finally:
        server.shutdown()


if __name__ == "__main__":
    main()
