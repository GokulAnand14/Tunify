package dev.tunify.app;

import android.annotation.SuppressLint;
import android.content.Context;
import android.net.Uri;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;
import android.webkit.CookieManager;
import android.webkit.JavascriptInterface;
import android.webkit.WebResourceError;
import android.webkit.WebResourceRequest;
import android.webkit.WebResourceResponse;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import java.io.BufferedReader;
import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.net.HttpURLConnection;
import java.net.URI;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.concurrent.atomic.AtomicReference;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import java.util.zip.GZIPInputStream;
import org.json.JSONObject;

public final class BotGuardWorker {
    private static final String TAG = "TunifyBg";
    private static final int MAX_REDIRECTS = 5;
    private static final String DESKTOP_UA =
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
    private static final String SABR_HOST_URL = "https://m.youtube.com/tunify_sabr_host";
    private static final Pattern NONCE_PATTERN =
        Pattern.compile("<script[^>]+\\bnonce=[\"']([A-Za-z0-9+/=_-]+)[\"']", Pattern.CASE_INSENSITIVE);
    private static final Pattern SCRIPT_CLOSE_PATTERN =
        Pattern.compile("</script", Pattern.CASE_INSENSITIVE);

    private static final class PendingSabrFetch {
        final String reqId;
        final Runnable task;

        PendingSabrFetch(String reqId, Runnable task) {
            this.reqId = reqId;
            this.task = task;
        }
    }

    private final Context appContext;
    private final String watchUserAgent;
    private final Handler mainHandler = new Handler(Looper.getMainLooper());
    private WebView webView;
    private WebView watchWebView;
    private String proxyBaseUrl = "";
    private boolean scriptInjected = false;
    private boolean scriptInjecting = false;
    private boolean bgPageLoadFailed = false;
    private boolean watchHostReady = false;
    private final List<PendingSabrFetch> pendingSabrFetches = new ArrayList<>();
    private final AtomicReference<String> activeWatchReqId = new AtomicReference<>(null);
    private volatile String activeWatchVideoId;

    public BotGuardWorker(Context context) {
        this.appContext = context.getApplicationContext();
        this.watchUserAgent = buildWatchUserAgent(this.appContext);
    }

    private static String buildWatchUserAgent(Context context) {
        try {
            String base = WebSettings.getDefaultUserAgent(context);
            if (base != null && !base.isEmpty()) {
                return base.replace("; wv)", ")").replace("Version/4.0 ", "");
            }
        } catch (Throwable ignored) {
        }
        return "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36";
    }

    public void start(String proxyBaseUrl) {
        mainHandler.post(() -> {
            if (webView != null) {
                return;
            }
            this.proxyBaseUrl = proxyBaseUrl;
            initWebView();
        });
    }

    @SuppressLint("SetJavaScriptEnabled")
    private void initWebView() {
        Log.i(TAG, "Initializing headless YouTube BotGuard WebView");
        WebView wv = new WebView(appContext);
        WebSettings settings = wv.getSettings();
        settings.setJavaScriptEnabled(true);
        settings.setDomStorageEnabled(true);
        settings.setMixedContentMode(WebSettings.MIXED_CONTENT_ALWAYS_ALLOW);
        settings.setUserAgentString(DESKTOP_UA);
        wv.layout(0, 0, 1280, 720);
        wv.onResume();
        wv.resumeTimers();

        wv.addJavascriptInterface(new JsBridge(this), "__tunifyBgBridge");
        wv.setWebViewClient(new WebViewClient() {
            @Override
            public void onPageStarted(WebView view, String url, android.graphics.Bitmap favicon) {
                if (isYoutubeHttpsUrl(url)) {
                    bgPageLoadFailed = false;
                }
            }

            @Override
            public void onPageFinished(WebView view, String url) {
                if (scriptInjected || scriptInjecting || bgPageLoadFailed || !isYoutubeHttpsUrl(url)) {
                    return;
                }
                String rawScript = loadBgWorkerScript();
                if (rawScript.isEmpty()) {
                    Log.e(TAG, "bg_worker.js asset is empty; aborting injection");
                    TunifyNative.nativeBgReady(false, "Missing bg_worker.js asset");
                    return;
                }
                scriptInjecting = true;
                String script = rawScript.replace("__TUNIFY_PROXY_BASE__", escapeJsString(proxyBaseUrl));
                Log.i(TAG, "Injecting bg_worker.js on " + url);
                view.evaluateJavascript(script, result -> {
                    scriptInjecting = false;
                    if (!bgPageLoadFailed) {
                        scriptInjected = true;
                    }
                });
            }

            @Override
            public void onReceivedError(
                WebView view,
                WebResourceRequest request,
                WebResourceError error
            ) {
                if (request != null && request.isForMainFrame()) {
                    bgPageLoadFailed = true;
                    scriptInjecting = false;
                    scriptInjected = false;
                    Log.e(TAG, "BotGuard WebView page load failed: " + error.getDescription());
                    TunifyNative.nativeBgReady(false, String.valueOf(error.getDescription()));
                }
            }
        });

        this.webView = wv;
        wv.loadUrl("https://www.youtube.com/robots.txt");
    }

    public void handleCommandJson(String json) {
        mainHandler.post(() -> {
            try {
                JSONObject obj = new JSONObject(json);
                String action = obj.optString("action", "");
                if (webView == null) {
                    notifyCommandUnavailable(action, obj.optString("reqId", ""), "BotGuard WebView not initialized");
                    return;
                }
                if ("reinit".equals(action)) {
                    if (!scriptInjected) {
                        bgPageLoadFailed = false;
                        scriptInjecting = false;
                        webView.loadUrl("https://www.youtube.com/robots.txt");
                    } else {
                        webView.evaluateJavascript("window.__tunifyReinit && window.__tunifyReinit();", null);
                    }
                } else if ("mint".equals(action)) {
                    String reqId = JSONObject.quote(obj.optString("reqId", ""));
                    String videoId = JSONObject.quote(obj.optString("videoId", ""));
                    String js = "window.__tunifyMint && window.__tunifyMint(" + reqId + ", " + videoId + ");";
                    webView.evaluateJavascript(js, null);
                } else if ("extract_watch".equals(action)) {
                    String reqId = obj.optString("reqId", "");
                    String videoId = obj.optString("videoId", "");
                    startWatchExtract(reqId, videoId);
                } else if ("sabr_fetch".equals(action)) {
                    String reqId = obj.optString("reqId", "");
                    String payloadJson = obj.optString("payloadJson", "");
                    startSabrFetch(reqId, payloadJson);
                }
            } catch (Throwable err) {
                Log.e(TAG, "handleCommandJson failed", err);
            }
        });
    }

    private static void notifyCommandUnavailable(String action, String reqId, String reason) {
        if ("reinit".equals(action)) {
            TunifyNative.nativeBgReady(false, reason);
        } else if ("mint".equals(action)) {
            TunifyNative.nativeBgMinted(reqId, false, "", reason);
        } else if ("extract_watch".equals(action)) {
            TunifyNative.nativeWatchSabr(reqId, false, "", reason);
        } else if ("sabr_fetch".equals(action)) {
            TunifyNative.nativeSabrFetch(reqId, false, "", reason);
        }
    }

    @SuppressLint("SetJavaScriptEnabled")
    private void ensureWatchWebView() {
        if (watchWebView != null) {
            return;
        }
        Log.i(TAG, "Initializing hidden YouTube watch extractor WebView");
        WebView wv = new WebView(appContext);
        WebSettings settings = wv.getSettings();
        settings.setJavaScriptEnabled(true);
        settings.setDomStorageEnabled(true);
        settings.setMediaPlaybackRequiresUserGesture(false);
        settings.setMixedContentMode(WebSettings.MIXED_CONTENT_ALWAYS_ALLOW);
        settings.setUserAgentString(watchUserAgent);
        CookieManager.getInstance().setAcceptCookie(true);
        CookieManager.getInstance().setAcceptThirdPartyCookies(wv, false);
        wv.layout(0, 0, 1280, 720);
        wv.onResume();
        wv.resumeTimers();
        wv.addJavascriptInterface(new JsBridge(this), "__tunifyBgBridge");
        wv.setWebViewClient(new WebViewClient() {
            @Override
            public WebResourceResponse shouldInterceptRequest(WebView view, WebResourceRequest request) {
                String url = request != null && request.getUrl() != null ? request.getUrl().toString() : "";
                if (url.isEmpty()) {
                    return null;
                }
                if (request.isForMainFrame() && url.startsWith(SABR_HOST_URL)) {
                    return new WebResourceResponse(
                        "text/html",
                        "UTF-8",
                        new ByteArrayInputStream(
                            "<!doctype html><html><head><meta charset='utf-8'></head><body></body></html>"
                                .getBytes(StandardCharsets.UTF_8)
                        )
                    );
                }
                if (
                    request.isForMainFrame()
                        && (url.startsWith("https://m.youtube.com/watch")
                            || url.startsWith("https://www.youtube.com/watch"))
                ) {
                    String reqId = activeWatchReqId.get();
                    String vid = activeWatchVideoId;
                    if (reqId != null && vid != null) {
                        WebResourceResponse injected = fetchAndInjectWatchHtml(url, reqId, vid);
                        if (injected != null) {
                            return injected;
                        }
                        if (activeWatchReqId.compareAndSet(reqId, null)) {
                            Log.w(TAG, "Watch HTML injection failed for reqId=" + reqId + ", failing fast");
                            TunifyNative.nativeWatchSabr(
                                reqId,
                                false,
                                "",
                                "Watch page HTML unavailable for SABR injection"
                            );
                        }
                        return new WebResourceResponse(
                            "text/html",
                            "UTF-8",
                            new ByteArrayInputStream(
                                "<!doctype html><html><body></body></html>"
                                    .getBytes(StandardCharsets.UTF_8)
                            )
                        );
                    }
                }
                if (!request.isForMainFrame() && shouldBlockSubresource(url)) {
                    return new WebResourceResponse("text/plain", "utf-8", new ByteArrayInputStream(new byte[0]));
                }
                return null;
            }

            @Override
            public void onPageFinished(WebView view, String url) {
                if (url != null && url.startsWith(SABR_HOST_URL)) {
                    watchHostReady = true;
                    drainPendingSabrFetches();
                }
            }

            @Override
            public void onReceivedError(
                WebView view,
                WebResourceRequest request,
                WebResourceError error
            ) {
                if (request != null && request.isForMainFrame()) {
                    String errUrl = request.getUrl() != null ? request.getUrl().toString() : "";
                    if (errUrl.startsWith(SABR_HOST_URL)) {
                        watchHostReady = false;
                        failAndClearPendingSabrFetches("SABR host page load error: " + error.getDescription());
                        return;
                    }
                    String reqId = activeWatchReqId.getAndSet(null);
                    if (reqId != null) {
                        Log.e(TAG, "Watch WebView load error: " + error.getDescription());
                        TunifyNative.nativeWatchSabr(reqId, false, "", String.valueOf(error.getDescription()));
                    }
                }
            }
        });
        this.watchWebView = wv;
    }

    private void startWatchExtract(String reqId, String videoId) {
        if (reqId.isEmpty() || videoId.isEmpty()) {
            TunifyNative.nativeWatchSabr(reqId, false, "", "Missing reqId or videoId");
            return;
        }
        ensureWatchWebView();
        watchHostReady = false;
        failAndClearPendingSabrFetches("Reset for new watch extract");
        String prevReqId = activeWatchReqId.getAndSet(reqId);
        if (prevReqId != null && !prevReqId.equals(reqId)) {
            TunifyNative.nativeWatchSabr(prevReqId, false, "", "Superseded by newer watch extract request");
        }
        activeWatchVideoId = videoId;
        String watchUrl = "https://m.youtube.com/watch?v=" + Uri.encode(videoId);
        Log.i(TAG, "Starting watch SABR extract reqId=" + reqId + " videoId=" + videoId);
        watchWebView.stopLoading();
        watchWebView.loadUrl(watchUrl);
    }

    private void startSabrFetch(String reqId, String payloadJson) {
        if (reqId.isEmpty() || payloadJson.isEmpty()) {
            TunifyNative.nativeSabrFetch(reqId, false, "", "Missing SABR fetch payload");
            return;
        }
        ensureWatchWebView();
        Runnable task = () -> evalSabrFetch(reqId, payloadJson);
        if (watchHostReady) {
            task.run();
        } else {
            pendingSabrFetches.add(new PendingSabrFetch(reqId, task));
        }
    }

    private void drainPendingSabrFetches() {
        if (!watchHostReady || pendingSabrFetches.isEmpty()) {
            return;
        }
        List<PendingSabrFetch> tasks = new ArrayList<>(pendingSabrFetches);
        pendingSabrFetches.clear();
        for (PendingSabrFetch item : tasks) {
            item.task.run();
        }
    }

    private void failAndClearPendingSabrFetches(String reason) {
        if (pendingSabrFetches.isEmpty()) {
            return;
        }
        List<PendingSabrFetch> pending = new ArrayList<>(pendingSabrFetches);
        pendingSabrFetches.clear();
        for (PendingSabrFetch item : pending) {
            TunifyNative.nativeSabrFetch(item.reqId, false, "", reason);
        }
    }

    private void evalSabrFetch(String reqId, String payloadJson) {
        if (watchWebView == null) {
            TunifyNative.nativeSabrFetch(reqId, false, "", "Watch WebView unavailable");
            return;
        }
        String js =
            "(function(){"
                + "const reqId=" + JSONObject.quote(reqId) + ";"
                + "try{"
                + "const p=JSON.parse(" + JSONObject.quote(payloadJson) + ");"
                + "const b=atob(p.bodyB64||'');"
                + "const u8=new Uint8Array(b.length);"
                + "for(let i=0;i<b.length;i++)u8[i]=b.charCodeAt(i);"
                + "const hdrs=Object.assign({},p.headers||{});"
                + "for(const k of Object.keys(hdrs)){"
                + "const lk=k.toLowerCase();"
                + "if(lk==='user-agent'||lk==='origin'||lk==='referer'||lk==='cookie'||lk==='accept-encoding'||lk==='host'||lk==='content-length')delete hdrs[k];"
                + "}"
                + "fetch(p.url,{method:'POST',headers:hdrs,body:u8}).then(async function(res){"
                + "const ab=await res.arrayBuffer();"
                + "const bytes=new Uint8Array(ab);"
                + "let bin='';const C=0x2000;"
                + "for(let i=0;i<bytes.length;i+=C)bin+=String.fromCharCode.apply(null,bytes.subarray(i,i+C));"
                + "const out=JSON.stringify({status:res.status,statusText:res.statusText||'',contentType:res.headers.get('content-type')||'application/vnd.yt-ump',bodyB64:btoa(bin)});"
                + "window.__tunifyBgBridge.onSabrFetch(reqId,true,out,'');"
                + "}).catch(function(err){"
                + "window.__tunifyBgBridge.onSabrFetch(reqId,false,'',(err&&err.message)?err.message:String(err));"
                + "});"
                + "}catch(err){"
                + "window.__tunifyBgBridge.onSabrFetch(reqId,false,'',(err&&err.message)?err.message:String(err));"
                + "}"
                + "})();";
        watchWebView.evaluateJavascript(js, null);
    }

    private static boolean isYoutubeHttpsUrl(String rawUrl) {
        if (rawUrl == null || rawUrl.isEmpty()) {
            return false;
        }
        try {
            URI uri = new URI(rawUrl);
            if (!"https".equalsIgnoreCase(uri.getScheme())) {
                return false;
            }
            if (uri.getRawUserInfo() != null && !uri.getRawUserInfo().isEmpty()) {
                return false;
            }
            int port = uri.getPort();
            if (port != -1 && port != 443) {
                return false;
            }
            String host = uri.getHost();
            if (host == null || host.isEmpty()) {
                return false;
            }
            String lower = host.toLowerCase(Locale.ROOT);
            return "youtube.com".equals(lower) || lower.endsWith(".youtube.com");
        } catch (Throwable ignored) {
            return false;
        }
    }

    private WebResourceResponse fetchAndInjectWatchHtml(String urlStr, String reqId, String videoId) {
        HttpURLConnection conn = null;
        try {
            String currentUrl = urlStr;
            for (int hop = 0; hop <= MAX_REDIRECTS; hop++) {
                if (!isYoutubeHttpsUrl(currentUrl)) {
                    Log.w(TAG, "Blocked watch HTML redirect off youtube.com");
                    return null;
                }
                conn = (HttpURLConnection) new URL(currentUrl).openConnection();
                conn.setInstanceFollowRedirects(false);
                conn.setConnectTimeout(6000);
                conn.setReadTimeout(8000);
                conn.setRequestProperty("User-Agent", watchUserAgent);
                conn.setRequestProperty("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8");
                conn.setRequestProperty("Accept-Language", "en-US,en;q=0.9");
                String cookie = CookieManager.getInstance().getCookie(currentUrl);
                if (cookie != null && !cookie.isEmpty()) {
                    conn.setRequestProperty("Cookie", cookie);
                }
                int code = conn.getResponseCode();
                syncSetCookies(currentUrl, conn.getHeaderFields());
                if (code >= 300 && code < 400) {
                    String loc = conn.getHeaderField("Location");
                    conn.disconnect();
                    conn = null;
                    if (loc == null || loc.isEmpty()) {
                        return null;
                    }
                    currentUrl = new URL(new URL(currentUrl), loc).toString();
                    continue;
                }
                if (code < 200 || code >= 300) {
                    return null;
                }
                break;
            }
            if (conn == null) {
                return null;
            }
            boolean isGzip = "gzip".equalsIgnoreCase(conn.getContentEncoding());
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            try (
                InputStream netStream = conn.getInputStream();
                InputStream rawStream = isGzip ? new GZIPInputStream(netStream) : netStream
            ) {
                byte[] buf = new byte[8192];
                int n;
                while ((n = rawStream.read(buf)) != -1) {
                    out.write(buf, 0, n);
                }
            }
            String html = out.toString(StandardCharsets.UTF_8.name());
            String hookJs = loadAssetText("watch_hook.js")
                .replace("__TUNIFY_REQ_ID__", escapeJsString(reqId))
                .replace("__TUNIFY_VIDEO_ID__", escapeJsString(videoId));

            if (!hookJs.isEmpty()) {
                Matcher matcher = NONCE_PATTERN.matcher(html);
                String nonceAttr = matcher.find() ? " nonce=\"" + matcher.group(1) + "\"" : "";
                String tag = "<script" + nonceAttr + ">" + hookJs + "</script>";
                int scriptIdx = html.indexOf("<script");
                if (scriptIdx >= 0) {
                    html = html.substring(0, scriptIdx) + tag + html.substring(scriptIdx);
                } else {
                    int headIdx = html.indexOf("<head>");
                    if (headIdx >= 0) {
                        html = html.substring(0, headIdx + 6) + tag + html.substring(headIdx + 6);
                    } else {
                        html = tag + html;
                    }
                }
            }
            return new WebResourceResponse(
                "text/html",
                "UTF-8",
                new ByteArrayInputStream(html.getBytes(StandardCharsets.UTF_8))
            );
        } catch (Throwable err) {
            Log.w(TAG, "fetchAndInjectWatchHtml fallback: " + err.getMessage());
            return null;
        } finally {
            if (conn != null) {
                conn.disconnect();
            }
        }
    }

    private static void syncSetCookies(String url, Map<String, List<String>> headers) {
        if (headers == null) {
            return;
        }
        CookieManager cm = CookieManager.getInstance();
        for (Map.Entry<String, List<String>> entry : headers.entrySet()) {
            if (entry.getKey() != null && "set-cookie".equalsIgnoreCase(entry.getKey()) && entry.getValue() != null) {
                for (String sc : entry.getValue()) {
                    cm.setCookie(url, sc);
                }
            }
        }
        cm.flush();
    }

    private static boolean shouldBlockSubresource(String url) {
        String lower = url.toLowerCase();
        if (
            lower.contains("ytimg.com") ||
            lower.contains("ggpht.com") ||
            lower.contains("fonts.gstatic.com") ||
            lower.contains("fonts.googleapis.com") ||
            lower.contains("doubleclick.net") ||
            lower.contains("googlesyndication.com") ||
            lower.contains("googleadservices.com") ||
            lower.contains("google-analytics.com") ||
            lower.contains("/api/stats/") ||
            lower.contains("/youtubei/v1/log_event") ||
            lower.contains("/youtubei/v1/next") ||
            lower.contains("/youtubei/v1/browse") ||
            lower.contains("/youtubei/v1/guide")
        ) {
            return true;
        }
        int q = lower.indexOf('?');
        String path = q >= 0 ? lower.substring(0, q) : lower;
        return path.endsWith(".css")
            || path.endsWith(".png")
            || path.endsWith(".jpg")
            || path.endsWith(".jpeg")
            || path.endsWith(".webp")
            || path.endsWith(".gif")
            || path.endsWith(".svg")
            || path.endsWith(".woff")
            || path.endsWith(".woff2")
            || path.endsWith(".ico");
    }

    private static String escapeJsString(String val) {
        if (val == null) {
            return "";
        }
        String escaped = val
            .replace("\\", "\\\\")
            .replace("\"", "\\\"")
            .replace("'", "\\'")
            .replace("\n", "\\n")
            .replace("\r", "\\r")
            .replace("\u2028", "\\u2028")
            .replace("\u2029", "\\u2029");
        return SCRIPT_CLOSE_PATTERN.matcher(escaped).replaceAll("<\\\\/script");
    }

    private static String mergeCookieHeaders(String... cookieHeaders) {
        Map<String, String> cookies = new LinkedHashMap<>();
        for (String header : cookieHeaders) {
            if (header == null || header.isEmpty()) {
                continue;
            }
            String[] parts = header.split(";");
            for (String part : parts) {
                String trimmed = part.trim();
                int eq = trimmed.indexOf('=');
                if (eq <= 0) {
                    continue;
                }
                String name = trimmed.substring(0, eq).trim();
                String value = trimmed.substring(eq + 1).trim();
                if (!name.isEmpty()) {
                    cookies.putIfAbsent(name, value);
                }
            }
        }
        StringBuilder sb = new StringBuilder();
        for (Map.Entry<String, String> entry : cookies.entrySet()) {
            if (sb.length() > 0) {
                sb.append("; ");
            }
            sb.append(entry.getKey()).append('=').append(entry.getValue());
        }
        return sb.toString();
    }

    public void destroy() {
        mainHandler.post(() -> {
            if (webView != null) {
                webView.destroy();
                webView = null;
            }
            scriptInjected = false;
            scriptInjecting = false;
            watchHostReady = false;
            String pendingWatch = activeWatchReqId.getAndSet(null);
            if (pendingWatch != null) {
                TunifyNative.nativeWatchSabr(pendingWatch, false, "", "BotGuardWorker destroyed");
            }
            failAndClearPendingSabrFetches("BotGuardWorker destroyed");
            if (watchWebView != null) {
                watchWebView.destroy();
                watchWebView = null;
            }
        });
    }

    private String loadBgWorkerScript() {
        return loadAssetText("bg_worker.js");
    }

    private String loadAssetText(String name) {
        try (
            BufferedReader reader = new BufferedReader(
                new InputStreamReader(appContext.getAssets().open(name), StandardCharsets.UTF_8)
            )
        ) {
            StringBuilder sb = new StringBuilder();
            String line;
            while ((line = reader.readLine()) != null) {
                sb.append(line).append('\n');
            }
            return sb.toString();
        } catch (Throwable err) {
            Log.e(TAG, "Failed to read asset " + name, err);
            return "";
        }
    }

    private static final class JsBridge {
        private final BotGuardWorker worker;

        JsBridge(BotGuardWorker worker) {
            this.worker = worker;
        }

        @JavascriptInterface
        public void onReady(boolean ok, String error) {
            Log.i(TAG, "BotGuard onReady ok=" + ok + " err=" + error);
            TunifyNative.nativeBgReady(ok, error);
        }

        @JavascriptInterface
        public void onMinted(String reqId, boolean ok, String token, String error) {
            Log.i(TAG, "BotGuard onMinted reqId=" + reqId + " ok=" + ok + " err=" + error);
            TunifyNative.nativeBgMinted(reqId, ok, token, error);
        }

        @JavascriptInterface
        public void onWatchSabr(String reqId, boolean ok, String payloadJson, String error) {
            Log.i(TAG, "WatchSabr reqId=" + reqId + " ok=" + ok + " err=" + error);
            worker.mainHandler.post(() -> {
                if (reqId != null && worker.activeWatchReqId.compareAndSet(reqId, null) && worker.watchWebView != null) {
                    worker.watchHostReady = false;
                    worker.watchWebView.stopLoading();
                    worker.watchWebView.loadUrl(SABR_HOST_URL);
                }
            });
            if (!ok) {
                TunifyNative.nativeWatchSabr(reqId, false, "", error);
                return;
            }
            try {
                JSONObject obj = new JSONObject(payloadJson);
                String mYtCookies = CookieManager.getInstance().getCookie("https://m.youtube.com");
                String ytCookies = CookieManager.getInstance().getCookie("https://www.youtube.com");
                String gvCookies = CookieManager.getInstance().getCookie("https://googlevideo.com");
                String mergedCookies = mergeCookieHeaders(mYtCookies, ytCookies, gvCookies);
                obj.put("cookies", mergedCookies);
                Log.i(
                    TAG,
                    "WatchSabr enriched reqId="
                        + reqId
                        + " poLen="
                        + obj.optInt("poLen", -1)
                        + " cookiesLen="
                        + mergedCookies.length()
                );
                TunifyNative.nativeWatchSabr(reqId, true, obj.toString(), "");
            } catch (Throwable err) {
                TunifyNative.nativeWatchSabr(reqId, false, "", "Invalid watch SABR JSON: " + err.getMessage());
            }
        }

        @JavascriptInterface
        public void onWatchDebug(String message) {
            Log.i(TAG, "WatchDebug " + message);
        }

        @JavascriptInterface
        public void onSabrFetch(String reqId, boolean ok, String payloadJson, String error) {
            if (!ok) {
                Log.w(TAG, "SabrFetch reqId=" + reqId + " err=" + error);
            } else {
                Log.i(TAG, "SabrFetch reqId=" + reqId + " ok=true len=" + (payloadJson != null ? payloadJson.length() : 0));
            }
            TunifyNative.nativeSabrFetch(reqId, ok, payloadJson, error);
        }
    }
}
