package dev.tunify.app;

import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInfo;
import android.os.Handler;
import android.os.Looper;
import org.json.JSONObject;

public final class TunifyNative {
    static {
        System.loadLibrary("tunify_android");
    }

    private static final Handler MAIN_HANDLER = new Handler(Looper.getMainLooper());
    private static final Object ENGINE_LOCK = new Object();
    private static volatile TunifyMediaService activeService;
    private static volatile BotGuardWorker botGuardWorker;
    private static volatile Context appContext;
    private static volatile String cachedEngineJson;
    private static volatile String pendingDirectiveJson;
    private static volatile String pendingMetadataJson;

    private static final TunifyNativeCallback BRIDGE_CALLBACK = new TunifyNativeCallback() {
        @Override
        public void onAudioDirective(String directiveJson) {
            pendingDirectiveJson = directiveJson;
            MAIN_HANDLER.post(() -> {
                TunifyMediaService svc = activeService;
                if (svc != null) {
                    svc.handleDirectiveJson(directiveJson);
                } else if (appContext != null) {
                    try {
                        appContext.startService(new Intent(appContext, TunifyMediaService.class));
                    } catch (Throwable ignored) {
                    }
                }
            });
        }

        @Override
        public void onPlaybackMetadata(String metadataJson) {
            pendingMetadataJson = metadataJson;
            MAIN_HANDLER.post(() -> {
                TunifyMediaService svc = activeService;
                if (svc != null) {
                    svc.handleMetadataJson(metadataJson);
                }
            });
        }

        @Override
        public void onBotGuardCommand(String commandJson) {
            BotGuardWorker worker = botGuardWorker;
            if (worker != null) {
                worker.handleCommandJson(commandJson);
            }
        }
    };

    private TunifyNative() {}

    public static void setAppContext(Context context) {
        if (context != null && appContext == null) {
            appContext = context.getApplicationContext();
        }
    }

    public static void setBotGuardWorker(BotGuardWorker worker) {
        botGuardWorker = worker;
    }

    public static String ensureEngineStarted(Context context) {
        setAppContext(context);
        String existing = cachedEngineJson;
        if (existing != null) {
            return existing;
        }
        synchronized (ENGINE_LOCK) {
            if (cachedEngineJson != null) {
                return cachedEngineJson;
            }
            Context ctx = appContext != null ? appContext : context.getApplicationContext();
            String dataDir = ctx.getFilesDir().getAbsolutePath();
            String cacheDir = ctx.getCacheDir().getAbsolutePath();
            String versionName = "0.1.0";
            try {
                PackageInfo pi = ctx.getPackageManager().getPackageInfo(ctx.getPackageName(), 0);
                if (pi.versionName != null && !pi.versionName.isEmpty()) {
                    versionName = pi.versionName;
                }
            } catch (Throwable ignored) {
            }

            if (botGuardWorker == null) {
                botGuardWorker = new BotGuardWorker(ctx);
            }

            String json = nativeStartEngine(dataDir, cacheDir, versionName, BRIDGE_CALLBACK);
            cachedEngineJson = json;
            try {
                JSONObject obj = new JSONObject(json);
                String proxyUrl = obj.optString("proxyUrl", "");
                if (!proxyUrl.isEmpty() && botGuardWorker != null) {
                    botGuardWorker.start(proxyUrl);
                }
            } catch (Throwable ignored) {
            }
            return json;
        }
    }

    public static void attachService(TunifyMediaService service) {
        activeService = service;
        String meta = pendingMetadataJson;
        if (meta != null) {
            MAIN_HANDLER.post(() -> service.handleMetadataJson(meta));
        }
        String dir = pendingDirectiveJson;
        if (dir != null) {
            MAIN_HANDLER.post(() -> service.handleDirectiveJson(dir));
        }
    }

    public static void detachService(TunifyMediaService service) {
        if (activeService == service) {
            activeService = null;
        }
    }

    public static String startEngine(String dataDir, String cacheDir, String appVersion) {
        return nativeStartEngine(dataDir, cacheDir, appVersion, BRIDGE_CALLBACK);
    }

    public static native String nativeStartEngine(
        String dataDir,
        String cacheDir,
        String appVersion,
        TunifyNativeCallback callback
    );

    public static native void nativeMediaAction(String action);

    public static native void nativeSeekTo(double positionSecs);

    public static native void nativeSyncPlayback(
        double positionSecs,
        double durationSecs,
        boolean isPlaying,
        boolean playWhenReady
    );

    public static native void nativePlaybackError(String message);

    public static native void nativeBgReady(boolean ok, String error);

    public static native void nativeBgMinted(String reqId, boolean ok, String token, String error);

    public static native void nativeWatchSabr(
        String reqId,
        boolean ok,
        String payloadJson,
        String error
    );

    public static native void nativeSabrFetch(
        String reqId,
        boolean ok,
        String payloadJson,
        String error
    );

    public static native String nativeGetLibrarySnapshotJson();

    public static native String nativeGetHomeTracksJson();

    public static native String nativeGetPlaylistDetailJson(String playlistId);

    public static native String nativeSearchTracksJson(String query);

    public static native String nativePlayMediaItem(String mediaId, String searchQuery);

    public static native String nativeJumpQueueIndex(int index);

    public static native boolean nativeToggleLikeCurrent();

    public static native boolean nativeToggleShuffle();

    public static native String nativeCycleRepeat();

    public static native boolean nativeStartCurrentTrackRadio();
}
