package dev.tunify.app;

import android.Manifest;
import android.app.PendingIntent;
import android.content.ContentResolver;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.Process;
import android.util.Log;
import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import androidx.media3.common.AudioAttributes;
import androidx.media3.common.C;
import androidx.media3.common.ForwardingPlayer;
import androidx.media3.common.MediaItem;
import androidx.media3.common.MediaMetadata;
import androidx.media3.common.PlaybackException;
import androidx.media3.common.Player;
import androidx.media3.datasource.DefaultDataSource;
import androidx.media3.datasource.DefaultHttpDataSource;
import androidx.media3.exoplayer.ExoPlayer;
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory;
import androidx.media3.session.CommandButton;
import androidx.media3.session.DefaultMediaNotificationProvider;
import androidx.media3.session.LibraryResult;
import androidx.media3.session.MediaConstants;
import androidx.media3.session.MediaLibraryService;
import androidx.media3.session.MediaSession;
import androidx.media3.session.SessionCommand;
import androidx.media3.session.SessionCommands;
import androidx.media3.session.SessionResult;
import com.google.common.collect.ImmutableList;
import com.google.common.util.concurrent.ListenableFuture;
import com.google.common.util.concurrent.SettableFuture;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.Callable;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import org.json.JSONArray;
import org.json.JSONObject;

public class TunifyMediaService extends MediaLibraryService {
    private static final String TAG = "TunifyMedia";

    private static final int MAX_SEARCH_CACHE_ENTRIES = 64;
    private static final Set<String> TRUSTED_CONTROLLER_PACKAGES = Collections.unmodifiableSet(
        new HashSet<>(
            Arrays.asList(
                "com.google.android.projection.gearhead",
                "com.android.systemui",
                "com.google.android.googlequicksearchbox",
                "com.android.bluetooth",
                "com.google.android.wearable.app"
            )
        )
    );

    private static final String ROOT_ID = "tunify_root";
    private static final String TAB_HOME = "tab:home";
    private static final String TAB_LIKED = "tab:liked";
    private static final String TAB_PLAYLISTS = "tab:playlists";
    private static final String TAB_QUEUE = "tab:queue";
    private static final String PREFIX_PLAYLIST = "playlist:";

    private static final String CMD_TOGGLE_LIKE = "dev.tunify.app.action.TOGGLE_LIKE";
    private static final String CMD_TOGGLE_SHUFFLE = "dev.tunify.app.action.TOGGLE_SHUFFLE";
    private static final String CMD_CYCLE_REPEAT = "dev.tunify.app.action.CYCLE_REPEAT";
    private static final String CMD_START_RADIO = "dev.tunify.app.action.START_RADIO";

    private ExoPlayer player;
    private MediaLibrarySession mediaSession;
    private final Handler handler = new Handler(Looper.getMainLooper());
    private final ExecutorService bgExecutor = Executors.newFixedThreadPool(4);
    private final Map<String, List<MediaItem>> searchCache = Collections.synchronizedMap(
        new LinkedHashMap<String, List<MediaItem>>(16, 0.75f, true) {
            @Override
            protected boolean removeEldestEntry(Map.Entry<String, List<MediaItem>> eldest) {
                return size() > MAX_SEARCH_CACHE_ENTRIES;
            }
        }
    );

    private volatile String currentUrl = null;
    private volatile String pendingLoadUrl = null;
    private String metaTrackId = "";
    private String metaTitle = "Tunify";
    private String metaArtist = "";
    private String metaAlbum = "Tunify";
    private String metaArtworkUrl = null;
    private volatile boolean metaIsLiked = false;
    private volatile boolean metaShuffle = false;
    private volatile String metaRepeat = "off";
    private volatile int metaQueueSize = 0;
    private boolean metadataDirty = false;
    private boolean tickerRunning = false;

    private final Runnable syncTicker = new Runnable() {
        @Override
        public void run() {
            if (player == null || !tickerRunning || !player.isPlaying()) {
                stopTicker();
                return;
            }
            pushSync();
            handler.postDelayed(this, 500);
        }
    };

    @Override
    public void onCreate() {
        super.onCreate();
        Log.i(TAG, "TunifyMediaService onCreate (MediaLibraryService)");

        TunifyNative.setAppContext(getApplicationContext());
        bgExecutor.execute(() -> {
            try {
                TunifyNative.ensureEngineStarted(getApplicationContext());
            } catch (Throwable err) {
                Log.e(TAG, "Headless engine startup failed", err);
            }
        });

        DefaultMediaNotificationProvider notificationProvider =
            new DefaultMediaNotificationProvider.Builder(this).build();
        notificationProvider.setSmallIcon(R.drawable.ic_car_notification);
        setMediaNotificationProvider(notificationProvider);

        DefaultHttpDataSource.Factory httpFactory = new DefaultHttpDataSource.Factory()
            .setAllowCrossProtocolRedirects(true)
            .setConnectTimeoutMs(10_000)
            .setReadTimeoutMs(15_000);
        DefaultDataSource.Factory dataSourceFactory = new DefaultDataSource.Factory(this, httpFactory);

        AudioAttributes attrs = new AudioAttributes.Builder()
            .setUsage(C.USAGE_MEDIA)
            .setContentType(C.AUDIO_CONTENT_TYPE_MUSIC)
            .build();

        player = new ExoPlayer.Builder(this)
            .setMediaSourceFactory(new DefaultMediaSourceFactory(dataSourceFactory))
            .setAudioAttributes(attrs, true)
            .setHandleAudioBecomingNoisy(true)
            .setWakeMode(C.WAKE_MODE_NETWORK)
            .build();

        player.addListener(new Player.Listener() {
            @Override
            public void onPlaybackStateChanged(int playbackState) {
                Log.i(TAG, "onPlaybackStateChanged state=" + playbackState + " playWhenReady=" + player.getPlayWhenReady());
                if (playbackState == Player.STATE_ENDED) {
                    stopTicker();
                    TunifyNative.nativeMediaAction("ended");
                } else if (playbackState == Player.STATE_READY) {
                    if (metadataDirty && currentUrl != null && player.getMediaItemCount() > 0) {
                        metadataDirty = false;
                        String existingMediaId = player.getMediaItemAt(0).mediaId;
                        player.replaceMediaItem(0, buildActiveMediaItem(currentUrl, existingMediaId));
                    }
                    pushSync();
                } else if (playbackState == Player.STATE_IDLE) {
                    stopTicker();
                }
            }

            @Override
            public void onIsPlayingChanged(boolean isPlaying) {
                Log.i(TAG, "onIsPlayingChanged isPlaying=" + isPlaying);
                pushSync();
                if (isPlaying) {
                    startTicker();
                } else {
                    stopTicker();
                }
            }

            @Override
            public void onPlayerError(@NonNull PlaybackException error) {
                stopTicker();
                currentUrl = null;
                pendingLoadUrl = null;
                metadataDirty = false;
                Log.e(TAG, "onPlayerError code=" + error.errorCode + " msg=" + error.getMessage(), error);
                String msg = error.getMessage();
                TunifyNative.nativePlaybackError(msg != null ? msg : "Audio playback failed");
            }
        });

        ForwardingPlayer sessionPlayer = new ForwardingPlayer(player) {
            @Override
            public Commands getAvailableCommands() {
                return super.getAvailableCommands()
                    .buildUpon()
                    .addAll(
                        Player.COMMAND_PLAY_PAUSE,
                        Player.COMMAND_SEEK_TO_NEXT,
                        Player.COMMAND_SEEK_TO_PREVIOUS,
                        Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM,
                        Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM,
                        Player.COMMAND_SET_MEDIA_ITEM,
                        Player.COMMAND_CHANGE_MEDIA_ITEMS
                    )
                    .build();
            }

            @Override
            public boolean isCommandAvailable(int command) {
                if (
                    command == Player.COMMAND_PLAY_PAUSE
                        || command == Player.COMMAND_SEEK_TO_NEXT
                        || command == Player.COMMAND_SEEK_TO_PREVIOUS
                        || command == Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM
                        || command == Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM
                        || command == Player.COMMAND_SET_MEDIA_ITEM
                        || command == Player.COMMAND_CHANGE_MEDIA_ITEMS
                ) {
                    return true;
                }
                return super.isCommandAvailable(command);
            }

            @Override
            public boolean hasNextMediaItem() {
                return currentUrl != null || metaQueueSize > 0 || super.hasNextMediaItem();
            }

            @Override
            public boolean hasPreviousMediaItem() {
                return currentUrl != null || metaQueueSize > 0 || super.hasPreviousMediaItem();
            }

            @Override
            public void play() {
                // Delegate exclusively to Rust so we avoid a double feedback loop and
                // never replay a STATE_ENDED item before Rust emits the next directive.
                TunifyNative.nativeMediaAction("play");
            }

            @Override
            public void pause() {
                TunifyNative.nativeMediaAction("pause");
            }

            @Override
            public void seekToNext() {
                TunifyNative.nativeMediaAction("next");
            }

            @Override
            public void seekToNextMediaItem() {
                TunifyNative.nativeMediaAction("next");
            }

            @Override
            public void seekToPrevious() {
                TunifyNative.nativeMediaAction("previous");
            }

            @Override
            public void seekToPreviousMediaItem() {
                TunifyNative.nativeMediaAction("previous");
            }

            @Override
            public void seekTo(long positionMs) {
                TunifyNative.nativeSeekTo(Math.max(0.0, positionMs / 1000.0));
            }

            @Override
            public void seekTo(int mediaItemIndex, long positionMs) {
                TunifyNative.nativeSeekTo(Math.max(0.0, positionMs / 1000.0));
            }

            @Override
            public void setMediaItems(@NonNull List<MediaItem> mediaItems, boolean resetPosition) {
                if (shouldIgnoreSessionSetMediaItems(mediaItems)) {
                    return;
                }
                super.setMediaItems(mediaItems, resetPosition);
            }

            @Override
            public void setMediaItems(
                @NonNull List<MediaItem> mediaItems,
                int startIndex,
                long startPositionMs
            ) {
                if (shouldIgnoreSessionSetMediaItems(mediaItems)) {
                    return;
                }
                super.setMediaItems(mediaItems, startIndex, startPositionMs);
            }

            @Override
            public void setMediaItem(@NonNull MediaItem mediaItem) {
                if (shouldIgnoreSessionSetMediaItems(Collections.singletonList(mediaItem))) {
                    return;
                }
                super.setMediaItem(mediaItem);
            }

            @Override
            public void setMediaItem(@NonNull MediaItem mediaItem, long startPositionMs) {
                if (shouldIgnoreSessionSetMediaItems(Collections.singletonList(mediaItem))) {
                    return;
                }
                super.setMediaItem(mediaItem, startPositionMs);
            }

            @Override
            public void setMediaItem(@NonNull MediaItem mediaItem, boolean resetPosition) {
                if (shouldIgnoreSessionSetMediaItems(Collections.singletonList(mediaItem))) {
                    return;
                }
                super.setMediaItem(mediaItem, resetPosition);
            }
        };

        Intent launchIntent = new Intent(this, MainActivity.class);
        launchIntent.setFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP | Intent.FLAG_ACTIVITY_CLEAR_TOP);
        PendingIntent sessionActivity = PendingIntent.getActivity(
            this,
            0,
            launchIntent,
            PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE
        );

        ImmutableList<CommandButton> customButtons = buildCustomButtons();
        mediaSession = new MediaLibrarySession.Builder(this, sessionPlayer, new LibraryCallback())
            .setSessionActivity(sessionActivity)
            .setCustomLayout(customButtons)
            .setMediaButtonPreferences(customButtons)
            .build();

        TunifyNative.attachService(this);
    }

    private boolean shouldIgnoreSessionSetMediaItems(List<MediaItem> items) {
        if (items == null || items.isEmpty()) {
            return true;
        }
        MediaItem first = items.get(0);
        if (first.localConfiguration == null) {
            return true;
        }
        String uriStr = first.localConfiguration.uri.toString();
        return uriStr.equals(currentUrl) || uriStr.equals(pendingLoadUrl);
    }

    private boolean isTrustedController(@NonNull MediaSession.ControllerInfo controller) {
        int uid = controller.getUid();
        if (uid == Process.myUid() || (uid >= 0 && uid < Process.FIRST_APPLICATION_UID)) {
            return true;
        }
        String pkg = controller.getPackageName();
        if (getPackageName().equals(pkg) || TRUSTED_CONTROLLER_PACKAGES.contains(pkg)) {
            return true;
        }
        if (
            mediaSession != null
                && (mediaSession.isMediaNotificationController(controller)
                    || mediaSession.isAutomotiveController(controller)
                    || mediaSession.isAutoCompanionController(controller))
        ) {
            return true;
        }
        return controller.isTrusted();
    }

    @Nullable
    @Override
    public MediaLibrarySession onGetSession(@NonNull MediaSession.ControllerInfo controllerInfo) {
        return mediaSession;
    }

    @Override
    public void onTaskRemoved(@Nullable Intent rootIntent) {
        Player p = mediaSession != null ? mediaSession.getPlayer() : null;
        if (p == null || !p.getPlayWhenReady()) {
            stopSelf();
        }
    }

    @Override
    public void onDestroy() {
        stopTicker();
        TunifyNative.detachService(this);
        if (mediaSession != null) {
            mediaSession.release();
            mediaSession = null;
        }
        if (player != null) {
            player.release();
            player = null;
        }
        bgExecutor.shutdownNow();
        super.onDestroy();
    }

    private ImmutableList<CommandButton> buildCustomButtons() {
        CommandButton likeBtn = new CommandButton.Builder()
            .setSessionCommand(new SessionCommand(CMD_TOGGLE_LIKE, Bundle.EMPTY))
            .setIconResId(metaIsLiked ? R.drawable.ic_aa_heart_filled : R.drawable.ic_aa_heart_outline)
            .setDisplayName(metaIsLiked ? "Liked" : "Like")
            .build();

        CommandButton shuffleBtn = new CommandButton.Builder()
            .setSessionCommand(new SessionCommand(CMD_TOGGLE_SHUFFLE, Bundle.EMPTY))
            .setIconResId(metaShuffle ? R.drawable.ic_aa_shuffle_on : R.drawable.ic_aa_shuffle_off)
            .setDisplayName(metaShuffle ? "Shuffle On" : "Shuffle")
            .build();

        int repeatIcon = R.drawable.ic_aa_repeat_off;
        String repeatLabel = "Repeat Off";
        if ("all".equals(metaRepeat)) {
            repeatIcon = R.drawable.ic_aa_repeat_all;
            repeatLabel = "Repeat All";
        } else if ("one".equals(metaRepeat)) {
            repeatIcon = R.drawable.ic_aa_repeat_one;
            repeatLabel = "Repeat One";
        }
        CommandButton repeatBtn = new CommandButton.Builder()
            .setSessionCommand(new SessionCommand(CMD_CYCLE_REPEAT, Bundle.EMPTY))
            .setIconResId(repeatIcon)
            .setDisplayName(repeatLabel)
            .build();

        CommandButton radioBtn = new CommandButton.Builder()
            .setSessionCommand(new SessionCommand(CMD_START_RADIO, Bundle.EMPTY))
            .setIconResId(R.drawable.ic_aa_radio)
            .setDisplayName("Track Radio")
            .build();

        return ImmutableList.of(likeBtn, shuffleBtn, repeatBtn, radioBtn);
    }

    private void refreshCustomButtonsOnMain() {
        handler.post(() -> {
            if (mediaSession != null) {
                ImmutableList<CommandButton> buttons = buildCustomButtons();
                mediaSession.setCustomLayout(buttons);
                mediaSession.setMediaButtonPreferences(buttons);
            }
        });
    }

    public void handleDirectiveJson(String json) {
        if (player == null) return;
        try {
            JSONObject obj = new JSONObject(json);
            String action = obj.optString("action", "");
            Log.i(TAG, "directive=" + action);
            switch (action) {
                case "load": {
                    String url = obj.optString("url", "");
                    if (url.isEmpty()) return;
                    if (obj.has("volume")) {
                        float vol = (float) obj.optDouble("volume", 0.85);
                        player.setVolume(Math.max(0f, Math.min(1f, vol)));
                    }
                    boolean alreadyLoadedActive =
                        url.equals(currentUrl)
                            && player.getMediaItemCount() > 0
                            && player.getPlaybackState() != Player.STATE_IDLE
                            && player.getPlaybackState() != Player.STATE_ENDED;
                    currentUrl = url;
                    pendingLoadUrl = url;
                    if (!alreadyLoadedActive) {
                        metadataDirty = false;
                        player.setMediaItem(buildActiveMediaItem(url, null));
                        player.prepare();
                    }
                    player.play();
                    break;
                }
                case "play":
                    player.play();
                    break;
                case "pause":
                    player.pause();
                    break;
                case "stop":
                    stopTicker();
                    currentUrl = null;
                    pendingLoadUrl = null;
                    metadataDirty = false;
                    player.stop();
                    player.clearMediaItems();
                    break;
                case "seek": {
                    double secs = obj.optDouble("positionSecs", 0.0);
                    long targetMs = (long) (Math.max(0.0, secs) * 1000.0);
                    player.seekTo(targetMs);
                    break;
                }
                case "volume": {
                    float vol = (float) obj.optDouble("volume", 0.85);
                    player.setVolume(Math.max(0f, Math.min(1f, vol)));
                    break;
                }
                default:
                    break;
            }
        } catch (Throwable err) {
            Log.e(TAG, "handleDirectiveJson failed", err);
        }
    }

    public void handleMetadataJson(String json) {
        try {
            JSONObject obj = new JSONObject(json);
            String nextTrackId = obj.optString("trackId", "");
            String nextTitle = obj.optString("title", "Tunify");
            String nextArtist = obj.optString("artist", "");
            String nextAlbum = obj.optString("album", "Tunify");
            String nextArt = obj.isNull("artworkUrl") ? null : obj.optString("artworkUrl", null);
            boolean nextLiked = obj.optBoolean("isLiked", false);
            boolean nextShuffle = obj.optBoolean("shuffle", false);
            String nextRepeat = obj.optString("repeat", "off");
            int nextQueueSize = obj.optInt("queueSize", 0);

            boolean itemChanged =
                !nextTrackId.equals(metaTrackId)
                    || !nextTitle.equals(metaTitle)
                    || !nextArtist.equals(metaArtist)
                    || !nextAlbum.equals(metaAlbum)
                    || (nextArt == null ? metaArtworkUrl != null : !nextArt.equals(metaArtworkUrl));

            boolean buttonsChanged =
                nextLiked != metaIsLiked
                    || nextShuffle != metaShuffle
                    || !nextRepeat.equals(metaRepeat);

            boolean queueChanged =
                nextQueueSize != metaQueueSize || !nextTrackId.equals(metaTrackId);

            metaTrackId = nextTrackId;
            metaTitle = nextTitle;
            metaArtist = nextArtist;
            metaAlbum = nextAlbum;
            metaArtworkUrl = nextArt;
            metaIsLiked = nextLiked;
            metaShuffle = nextShuffle;
            metaRepeat = nextRepeat;
            metaQueueSize = nextQueueSize;

            if (buttonsChanged) {
                refreshCustomButtonsOnMain();
            }

            if (queueChanged && mediaSession != null) {
                mediaSession.notifyChildrenChanged(TAB_QUEUE, Math.max(0, metaQueueSize), null);
            }

            if (itemChanged && player != null && currentUrl != null && player.getMediaItemCount() > 0) {
                if (player.getPlaybackState() == Player.STATE_READY) {
                    metadataDirty = false;
                    String existingMediaId = player.getMediaItemAt(0).mediaId;
                    player.replaceMediaItem(0, buildActiveMediaItem(currentUrl, existingMediaId));
                } else {
                    metadataDirty = true;
                }
            }
        } catch (Throwable err) {
            Log.e(TAG, "handleMetadataJson failed", err);
        }
    }

    private MediaItem buildActiveMediaItem(String url, @Nullable String preserveMediaId) {
        Uri vinylUri = TunifyArtworkProvider.buildVinylUri(metaTrackId, metaArtworkUrl, metaTitle);
        MediaMetadata.Builder meta = new MediaMetadata.Builder()
            .setTitle(metaTitle)
            .setArtist(metaArtist)
            .setAlbumTitle(metaAlbum)
            .setMediaType(MediaMetadata.MEDIA_TYPE_MUSIC)
            .setArtworkUri(vinylUri);

        String resolvedMediaId = (preserveMediaId != null && !preserveMediaId.isEmpty())
            ? preserveMediaId
            : (!metaTrackId.isEmpty() ? metaTrackId : url);
        return new MediaItem.Builder()
            .setMediaId(resolvedMediaId)
            .setUri(Uri.parse(url))
            .setMediaMetadata(meta.build())
            .build();
    }

    private void startTicker() {
        if (tickerRunning) return;
        tickerRunning = true;
        handler.postDelayed(syncTicker, 500);
    }

    private void stopTicker() {
        tickerRunning = false;
        handler.removeCallbacks(syncTicker);
    }

    private void pushSync() {
        if (player == null) return;
        long posMs = Math.max(0L, player.getCurrentPosition());
        long durMs = player.getDuration();
        double posSecs = posMs / 1000.0;
        double durSecs = durMs > 0 && durMs != C.TIME_UNSET ? (durMs / 1000.0) : -1.0;
        TunifyNative.nativeSyncPlayback(posSecs, durSecs, player.isPlaying(), player.getPlayWhenReady());
    }

    private Uri drawableUri(int resId) {
        return new Uri.Builder()
            .scheme(ContentResolver.SCHEME_ANDROID_RESOURCE)
            .authority(getPackageName())
            .appendPath(String.valueOf(resId))
            .build();
    }

    private <T> ListenableFuture<T> runAsyncWithEngine(Callable<T> task) {
        SettableFuture<T> future = SettableFuture.create();
        bgExecutor.execute(() -> {
            try {
                TunifyNative.ensureEngineStarted(getApplicationContext());
                future.set(task.call());
            } catch (Throwable err) {
                Log.e(TAG, "Async library task failed", err);
                future.setException(err);
            }
        });
        return future;
    }

    private static List<MediaItem> paginate(List<MediaItem> all, int page, int pageSize) {
        if (all.isEmpty()) {
            return Collections.emptyList();
        }
        int safeSize = pageSize <= 0 ? all.size() : pageSize;
        int from = Math.max(0, page * safeSize);
        if (from >= all.size()) {
            return Collections.emptyList();
        }
        int to = Math.min(all.size(), from + safeSize);
        return all.subList(from, to);
    }

    private static String joinArtists(JSONObject trackObj) {
        JSONArray artists = trackObj.optJSONArray("artists");
        if (artists == null || artists.length() == 0) {
            return "Tunify";
        }
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < artists.length(); i++) {
            JSONObject a = artists.optJSONObject(i);
            if (a == null) continue;
            String name = a.optString("name", "");
            if (name.isEmpty()) continue;
            if (sb.length() > 0) sb.append(", ");
            sb.append(name);
        }
        return sb.length() > 0 ? sb.toString() : "Tunify";
    }

    private static MediaItem trackJsonToMediaItem(
        String mediaIdPrefix,
        JSONObject t,
        @Nullable String groupTitle,
        boolean markPlaying
    ) {
        String id = t.optString("id", "");
        String title = t.optString("title", "Unknown Track");
        String artist = joinArtists(t);
        JSONObject albumObj = t.optJSONObject("album");
        String album = albumObj != null ? albumObj.optString("title", "Tunify") : "Tunify";
        String thumb = t.isNull("thumbnail_url") ? null : t.optString("thumbnail_url", null);
        long durSecs = t.optLong("duration_secs", 0L);

        Bundle extras = new Bundle();
        if (groupTitle != null && !groupTitle.isEmpty()) {
            extras.putString(MediaConstants.EXTRAS_KEY_CONTENT_STYLE_GROUP_TITLE, groupTitle);
        }

        String displayTitle = markPlaying ? ("\u25B6 " + title) : title;
        String displayArtist = markPlaying ? ("Now Playing \u2022 " + artist) : artist;

        MediaMetadata.Builder meta = new MediaMetadata.Builder()
            .setTitle(displayTitle)
            .setArtist(displayArtist)
            .setAlbumTitle(album)
            .setSubtitle(displayArtist)
            .setIsBrowsable(false)
            .setIsPlayable(true)
            .setMediaType(MediaMetadata.MEDIA_TYPE_MUSIC)
            .setArtworkUri(TunifyArtworkProvider.buildVinylUri(id, thumb, title))
            .setExtras(extras);
        if (durSecs > 0) {
            meta.setDurationMs(durSecs * 1000L);
        }

        return new MediaItem.Builder()
            .setMediaId(mediaIdPrefix + id)
            .setMediaMetadata(meta.build())
            .build();
    }

    private MediaItem buildBrowsableItem(
        String mediaId,
        String title,
        @Nullable String subtitle,
        Uri artworkUri,
        int mediaType,
        int childPlayableStyle,
        int childBrowsableStyle
    ) {
        Bundle extras = new Bundle();
        extras.putInt(MediaConstants.EXTRAS_KEY_CONTENT_STYLE_PLAYABLE, childPlayableStyle);
        extras.putInt(MediaConstants.EXTRAS_KEY_CONTENT_STYLE_BROWSABLE, childBrowsableStyle);

        MediaMetadata meta = new MediaMetadata.Builder()
            .setTitle(title)
            .setSubtitle(subtitle)
            .setIsBrowsable(true)
            .setIsPlayable(false)
            .setMediaType(mediaType)
            .setArtworkUri(artworkUri)
            .setExtras(extras)
            .build();

        return new MediaItem.Builder()
            .setMediaId(mediaId)
            .setMediaMetadata(meta)
            .build();
    }

    private MediaItem buildActionPlayableItem(String mediaId, String title, String subtitle, int iconRes) {
        MediaMetadata meta = new MediaMetadata.Builder()
            .setTitle(title)
            .setSubtitle(subtitle)
            .setIsBrowsable(false)
            .setIsPlayable(true)
            .setMediaType(MediaMetadata.MEDIA_TYPE_MUSIC)
            .setArtworkUri(drawableUri(iconRes))
            .build();
        return new MediaItem.Builder()
            .setMediaId(mediaId)
            .setMediaMetadata(meta)
            .build();
    }

    private List<MediaItem> buildHomeChildren() throws Exception {
        List<MediaItem> out = new ArrayList<>();
        String homeJson = TunifyNative.nativeGetHomeTracksJson();
        JSONArray homeArr = new JSONArray(homeJson);

        String snapJson = TunifyNative.nativeGetLibrarySnapshotJson();
        JSONObject snap = new JSONObject(snapJson);
        JSONArray historyArr = snap.optJSONArray("history");

        int recentCount = historyArr != null ? Math.min(historyArr.length(), 6) : 0;
        for (int i = 0; i < recentCount; i++) {
            JSONObject t = historyArr.optJSONObject(i);
            if (t != null) {
                out.add(trackJsonToMediaItem("track:home:", t, "Recently Played", false));
            }
        }
        for (int i = 0; i < homeArr.length(); i++) {
            JSONObject t = homeArr.optJSONObject(i);
            if (t != null) {
                out.add(trackJsonToMediaItem("track:home:", t, "Quick Picks", false));
            }
        }
        return out;
    }

    private List<MediaItem> buildLikedChildren() throws Exception {
        List<MediaItem> out = new ArrayList<>();
        JSONObject snap = new JSONObject(TunifyNative.nativeGetLibrarySnapshotJson());
        JSONArray liked = snap.optJSONArray("liked");
        if (liked != null && liked.length() > 0) {
            out.add(buildActionPlayableItem(
                "action:shuffle_liked",
                "Shuffle Liked",
                liked.length() + " tracks",
                R.drawable.ic_aa_shuffle_on
            ));
            for (int i = 0; i < liked.length(); i++) {
                JSONObject t = liked.optJSONObject(i);
                if (t != null) {
                    out.add(trackJsonToMediaItem("track:liked:", t, null, false));
                }
            }
        }
        return out;
    }

    private List<MediaItem> buildPlaylistsChildren() throws Exception {
        List<MediaItem> out = new ArrayList<>();
        JSONObject snap = new JSONObject(TunifyNative.nativeGetLibrarySnapshotJson());
        JSONArray playlists = snap.optJSONArray("playlists");
        if (playlists != null) {
            for (int i = 0; i < playlists.length(); i++) {
                JSONObject entry = playlists.optJSONObject(i);
                if (entry == null) continue;
                JSONObject pl = entry.optJSONObject("playlist");
                if (pl == null) continue;
                String pid = pl.optString("id", "");
                String name = pl.optString("name", "Playlist");
                int count = pl.optInt("track_count", 0);
                String coverUrl = entry.isNull("coverUrl") ? null : entry.optString("coverUrl", null);
                out.add(buildBrowsableItem(
                    PREFIX_PLAYLIST + pid,
                    name,
                    count + (count == 1 ? " track" : " tracks"),
                    TunifyArtworkProvider.buildSleeveUri(pid, coverUrl, name),
                    MediaMetadata.MEDIA_TYPE_PLAYLIST,
                    MediaConstants.EXTRAS_VALUE_CONTENT_STYLE_LIST_ITEM,
                    MediaConstants.EXTRAS_VALUE_CONTENT_STYLE_LIST_ITEM
                ));
            }
        }
        return out;
    }

    private List<MediaItem> buildPlaylistTracksChildren(String playlistId) throws Exception {
        List<MediaItem> out = new ArrayList<>();
        JSONObject detail = new JSONObject(TunifyNative.nativeGetPlaylistDetailJson(playlistId));
        JSONArray tracks = detail.optJSONArray("tracks");
        if (tracks != null && tracks.length() > 0) {
            out.add(buildActionPlayableItem(
                "action:shuffle_playlist:" + playlistId,
                "Shuffle Playlist",
                tracks.length() + " tracks",
                R.drawable.ic_aa_shuffle_on
            ));
            String prefix = "track:playlist:" + playlistId + ":";
            for (int i = 0; i < tracks.length(); i++) {
                JSONObject t = tracks.optJSONObject(i);
                if (t != null) {
                    out.add(trackJsonToMediaItem(prefix, t, null, false));
                }
            }
        }
        return out;
    }

    private List<MediaItem> buildQueueChildren() throws Exception {
        List<MediaItem> out = new ArrayList<>();
        JSONObject snap = new JSONObject(TunifyNative.nativeGetLibrarySnapshotJson());
        JSONArray queue = snap.optJSONArray("queue");
        int activeIndex = snap.isNull("queueIndex") ? -1 : snap.optInt("queueIndex", -1);
        if (queue != null) {
            for (int i = 0; i < queue.length(); i++) {
                JSONObject t = queue.optJSONObject(i);
                if (t != null) {
                    out.add(trackJsonToMediaItem(
                        "track:queue:" + i + ":",
                        t,
                        null,
                        i == activeIndex
                    ));
                }
            }
        }
        return out;
    }

    private final class LibraryCallback implements MediaLibrarySession.Callback {
        @NonNull
        @Override
        public MediaSession.ConnectionResult onConnect(
            @NonNull MediaSession session,
            @NonNull MediaSession.ControllerInfo controller
        ) {
            if (!isTrustedController(controller)) {
                Log.w(TAG, "Rejected untrusted MediaSession controller: " + controller.getPackageName() + " uid=" + controller.getUid());
                return MediaSession.ConnectionResult.reject();
            }
            SessionCommands sessionCommands =
                MediaSession.ConnectionResult.DEFAULT_SESSION_AND_LIBRARY_COMMANDS
                    .buildUpon()
                    .add(new SessionCommand(CMD_TOGGLE_LIKE, Bundle.EMPTY))
                    .add(new SessionCommand(CMD_TOGGLE_SHUFFLE, Bundle.EMPTY))
                    .add(new SessionCommand(CMD_CYCLE_REPEAT, Bundle.EMPTY))
                    .add(new SessionCommand(CMD_START_RADIO, Bundle.EMPTY))
                    .build();

            ImmutableList<CommandButton> buttons = buildCustomButtons();
            return new MediaSession.ConnectionResult.AcceptedResultBuilder(session)
                .setAvailableSessionCommands(sessionCommands)
                .setCustomLayout(buttons)
                .setMediaButtonPreferences(buttons)
                .build();
        }

        @NonNull
        @Override
        public ListenableFuture<SessionResult> onCustomCommand(
            @NonNull MediaSession session,
            @NonNull MediaSession.ControllerInfo controller,
            @NonNull SessionCommand customCommand,
            @NonNull Bundle args
        ) {
            String action = customCommand.customAction;
            return runAsyncWithEngine(() -> {
                switch (action) {
                    case CMD_TOGGLE_LIKE:
                        metaIsLiked = TunifyNative.nativeToggleLikeCurrent();
                        refreshCustomButtonsOnMain();
                        return new SessionResult(SessionResult.RESULT_SUCCESS);
                    case CMD_TOGGLE_SHUFFLE:
                        metaShuffle = TunifyNative.nativeToggleShuffle();
                        refreshCustomButtonsOnMain();
                        return new SessionResult(SessionResult.RESULT_SUCCESS);
                    case CMD_CYCLE_REPEAT:
                        metaRepeat = TunifyNative.nativeCycleRepeat();
                        refreshCustomButtonsOnMain();
                        return new SessionResult(SessionResult.RESULT_SUCCESS);
                    case CMD_START_RADIO:
                        TunifyNative.nativeStartCurrentTrackRadio();
                        return new SessionResult(SessionResult.RESULT_SUCCESS);
                    default:
                        return new SessionResult(SessionResult.RESULT_ERROR_NOT_SUPPORTED);
                }
            });
        }

        @NonNull
        @Override
        public ListenableFuture<LibraryResult<MediaItem>> onGetLibraryRoot(
            @NonNull MediaLibrarySession session,
            @NonNull MediaSession.ControllerInfo browser,
            @Nullable LibraryParams params
        ) {
            Bundle rootExtras = new Bundle();
            rootExtras.putInt(
                MediaConstants.EXTRAS_KEY_CONTENT_STYLE_BROWSABLE,
                MediaConstants.EXTRAS_VALUE_CONTENT_STYLE_GRID_ITEM
            );
            rootExtras.putInt(
                MediaConstants.EXTRAS_KEY_CONTENT_STYLE_PLAYABLE,
                MediaConstants.EXTRAS_VALUE_CONTENT_STYLE_LIST_ITEM
            );

            MediaItem rootItem = new MediaItem.Builder()
                .setMediaId(ROOT_ID)
                .setMediaMetadata(
                    new MediaMetadata.Builder()
                        .setTitle("Tunify")
                        .setIsBrowsable(true)
                        .setIsPlayable(false)
                        .setMediaType(MediaMetadata.MEDIA_TYPE_FOLDER_MIXED)
                        .setExtras(rootExtras)
                        .build()
                )
                .build();

            LibraryParams outParams = new LibraryParams.Builder()
                .setExtras(rootExtras)
                .build();
            return runAsyncWithEngine(() -> LibraryResult.ofItem(rootItem, outParams));
        }

        @NonNull
        @Override
        public ListenableFuture<LibraryResult<ImmutableList<MediaItem>>> onGetChildren(
            @NonNull MediaLibrarySession session,
            @NonNull MediaSession.ControllerInfo browser,
            @NonNull String parentId,
            int page,
            int pageSize,
            @Nullable LibraryParams params
        ) {
            return runAsyncWithEngine(() -> {
                List<MediaItem> children;
                switch (parentId) {
                    case ROOT_ID:
                        children = ImmutableList.of(
                            buildBrowsableItem(
                                TAB_HOME,
                                "Home",
                                "Recent & Quick Picks",
                                drawableUri(R.drawable.ic_aa_home),
                                MediaMetadata.MEDIA_TYPE_FOLDER_MIXED,
                                MediaConstants.EXTRAS_VALUE_CONTENT_STYLE_GRID_ITEM,
                                MediaConstants.EXTRAS_VALUE_CONTENT_STYLE_GRID_ITEM
                            ),
                            buildBrowsableItem(
                                TAB_LIKED,
                                "Liked",
                                "Favorites",
                                drawableUri(R.drawable.ic_aa_liked),
                                MediaMetadata.MEDIA_TYPE_FOLDER_MIXED,
                                MediaConstants.EXTRAS_VALUE_CONTENT_STYLE_LIST_ITEM,
                                MediaConstants.EXTRAS_VALUE_CONTENT_STYLE_LIST_ITEM
                            ),
                            buildBrowsableItem(
                                TAB_PLAYLISTS,
                                "Playlists",
                                "Your Vinyl Crates",
                                drawableUri(R.drawable.ic_aa_playlists),
                                MediaMetadata.MEDIA_TYPE_FOLDER_PLAYLISTS,
                                MediaConstants.EXTRAS_VALUE_CONTENT_STYLE_LIST_ITEM,
                                MediaConstants.EXTRAS_VALUE_CONTENT_STYLE_GRID_ITEM
                            ),
                            buildBrowsableItem(
                                TAB_QUEUE,
                                "Queue",
                                "Up Next",
                                drawableUri(R.drawable.ic_aa_queue),
                                MediaMetadata.MEDIA_TYPE_FOLDER_MIXED,
                                MediaConstants.EXTRAS_VALUE_CONTENT_STYLE_LIST_ITEM,
                                MediaConstants.EXTRAS_VALUE_CONTENT_STYLE_LIST_ITEM
                            )
                        );
                        break;
                    case TAB_HOME:
                        children = buildHomeChildren();
                        break;
                    case TAB_LIKED:
                        children = buildLikedChildren();
                        break;
                    case TAB_PLAYLISTS:
                        children = buildPlaylistsChildren();
                        break;
                    case TAB_QUEUE:
                        children = buildQueueChildren();
                        break;
                    default:
                        if (parentId.startsWith(PREFIX_PLAYLIST)) {
                            String pid = parentId.substring(PREFIX_PLAYLIST.length());
                            children = buildPlaylistTracksChildren(pid);
                        } else {
                            return LibraryResult.ofError(LibraryResult.RESULT_ERROR_BAD_VALUE);
                        }
                        break;
                }
                return LibraryResult.ofItemList(paginate(children, page, pageSize), params);
            });
        }

        @NonNull
        @Override
        public ListenableFuture<LibraryResult<MediaItem>> onGetItem(
            @NonNull MediaLibrarySession session,
            @NonNull MediaSession.ControllerInfo browser,
            @NonNull String mediaId
        ) {
            return runAsyncWithEngine(() -> {
                if (ROOT_ID.equals(mediaId)) {
                    return LibraryResult.ofItem(
                        buildBrowsableItem(
                            ROOT_ID,
                            "Tunify",
                            null,
                            drawableUri(R.drawable.ic_aa_home),
                            MediaMetadata.MEDIA_TYPE_FOLDER_MIXED,
                            MediaConstants.EXTRAS_VALUE_CONTENT_STYLE_LIST_ITEM,
                            MediaConstants.EXTRAS_VALUE_CONTENT_STYLE_GRID_ITEM
                        ),
                        null
                    );
                }
                int lastColon = mediaId.lastIndexOf(':');
                String prefix = lastColon >= 0 ? mediaId.substring(0, lastColon + 1) : "";
                String rawId = lastColon >= 0 ? mediaId.substring(lastColon + 1) : mediaId;
                JSONObject snap = new JSONObject(TunifyNative.nativeGetLibrarySnapshotJson());
                JSONArray[] pools = new JSONArray[] {
                    snap.optJSONArray("queue"),
                    snap.optJSONArray("liked"),
                    snap.optJSONArray("history")
                };
                for (JSONArray pool : pools) {
                    if (pool == null) continue;
                    for (int i = 0; i < pool.length(); i++) {
                        JSONObject t = pool.optJSONObject(i);
                        if (t != null && rawId.equals(t.optString("id"))) {
                            return LibraryResult.ofItem(
                                trackJsonToMediaItem(prefix, t, null, false),
                                null
                            );
                        }
                    }
                }
                return LibraryResult.ofError(LibraryResult.RESULT_ERROR_BAD_VALUE);
            });
        }

        @NonNull
        @Override
        public ListenableFuture<LibraryResult<Void>> onSearch(
            @NonNull MediaLibrarySession session,
            @NonNull MediaSession.ControllerInfo browser,
            @NonNull String query,
            @Nullable LibraryParams params
        ) {
            return runAsyncWithEngine(() -> {
                String json = TunifyNative.nativeSearchTracksJson(query);
                JSONArray arr = new JSONArray(json);
                List<MediaItem> results = new ArrayList<>(arr.length());
                for (int i = 0; i < arr.length(); i++) {
                    JSONObject t = arr.optJSONObject(i);
                    if (t != null) {
                        results.add(trackJsonToMediaItem("track:search:", t, null, false));
                    }
                }
                searchCache.put(query, results);
                session.notifySearchResultChanged(browser, query, results.size(), params);
                return LibraryResult.ofVoid(params);
            });
        }

        @NonNull
        @Override
        public ListenableFuture<LibraryResult<ImmutableList<MediaItem>>> onGetSearchResult(
            @NonNull MediaLibrarySession session,
            @NonNull MediaSession.ControllerInfo browser,
            @NonNull String query,
            int page,
            int pageSize,
            @Nullable LibraryParams params
        ) {
            return runAsyncWithEngine(() -> {
                List<MediaItem> cached = searchCache.get(query);
                if (cached == null) {
                    String json = TunifyNative.nativeSearchTracksJson(query);
                    JSONArray arr = new JSONArray(json);
                    cached = new ArrayList<>(arr.length());
                    for (int i = 0; i < arr.length(); i++) {
                        JSONObject t = arr.optJSONObject(i);
                        if (t != null) {
                            cached.add(trackJsonToMediaItem("track:search:", t, null, false));
                        }
                    }
                    searchCache.put(query, cached);
                }
                return LibraryResult.ofItemList(paginate(cached, page, pageSize), params);
            });
        }

        @NonNull
        @Override
        public ListenableFuture<MediaSession.MediaItemsWithStartPosition> onSetMediaItems(
            @NonNull MediaSession mediaSession,
            @NonNull MediaSession.ControllerInfo controller,
            @NonNull List<MediaItem> mediaItems,
            int startIndex,
            long startPositionMs
        ) {
            return runAsyncWithEngine(() -> playRequestedItems(mediaItems, startIndex, startPositionMs));
        }

        @NonNull
        @Override
        public ListenableFuture<List<MediaItem>> onAddMediaItems(
            @NonNull MediaSession mediaSession,
            @NonNull MediaSession.ControllerInfo controller,
            @NonNull List<MediaItem> mediaItems
        ) {
            return runAsyncWithEngine(() -> {
                MediaSession.MediaItemsWithStartPosition res =
                    playRequestedItems(mediaItems, 0, C.TIME_UNSET);
                return res.mediaItems;
            });
        }

        @NonNull
        @Override
        public ListenableFuture<MediaSession.MediaItemsWithStartPosition> onPlaybackResumption(
            @NonNull MediaSession mediaSession,
            @NonNull MediaSession.ControllerInfo controller
        ) {
            return runAsyncWithEngine(() -> {
                JSONObject snap = new JSONObject(TunifyNative.nativeGetLibrarySnapshotJson());
                JSONObject current = snap.optJSONObject("currentTrack");
                if (current != null) {
                    TunifyNative.nativeMediaAction("play");
                    MediaItem item = trackJsonToMediaItem("track:queue:0:", current, null, false);
                    return new MediaSession.MediaItemsWithStartPosition(
                        ImmutableList.of(item),
                        0,
                        C.TIME_UNSET
                    );
                }
                JSONArray history = snap.optJSONArray("history");
                if (history != null && history.length() > 0) {
                    JSONObject first = history.optJSONObject(0);
                    if (first != null) {
                        String id = first.optString("id", "");
                        return playRequestedItems(
                            ImmutableList.of(new MediaItem.Builder().setMediaId("track:home:" + id).build()),
                            0,
                            C.TIME_UNSET
                        );
                    }
                }
                throw new IllegalStateException("No track available to resume");
            });
        }

        private MediaSession.MediaItemsWithStartPosition playRequestedItems(
            List<MediaItem> mediaItems,
            int startIndex,
            long startPositionMs
        ) throws Exception {
            if (mediaItems.isEmpty()) {
                throw new IllegalArgumentException("Empty mediaItems");
            }
            int idx = Math.max(0, Math.min(startIndex, mediaItems.size() - 1));
            MediaItem requested = mediaItems.get(idx);
            String mediaId = requested.mediaId;
            String searchQuery = requested.requestMetadata.searchQuery != null
                ? requested.requestMetadata.searchQuery
                : "";

            String resultJson = TunifyNative.nativePlayMediaItem(mediaId, searchQuery);
            JSONObject res = new JSONObject(resultJson);
            JSONObject track = res.optJSONObject("track");
            String streamUrl = res.isNull("streamUrl") ? null : res.optString("streamUrl", null);
            if (streamUrl != null && !streamUrl.isEmpty()) {
                pendingLoadUrl = streamUrl;
            }

            MediaItem resolvedItem;
            if (track != null) {
                String tid = track.optString("id", mediaId);
                String title = track.optString("title", "Tunify");
                String artist = joinArtists(track);
                JSONObject albumObj = track.optJSONObject("album");
                String album = albumObj != null ? albumObj.optString("title", "Tunify") : "Tunify";
                String thumb = track.isNull("thumbnail_url") ? null : track.optString("thumbnail_url", null);

                MediaMetadata meta = new MediaMetadata.Builder()
                    .setTitle(title)
                    .setArtist(artist)
                    .setAlbumTitle(album)
                    .setMediaType(MediaMetadata.MEDIA_TYPE_MUSIC)
                    .setArtworkUri(TunifyArtworkProvider.buildVinylUri(tid, thumb, title))
                    .build();

                MediaItem.Builder b = new MediaItem.Builder()
                    .setMediaId(tid)
                    .setMediaMetadata(meta);
                if (streamUrl != null && !streamUrl.isEmpty()) {
                    b.setUri(Uri.parse(streamUrl));
                }
                resolvedItem = b.build();
            } else {
                resolvedItem = requested;
            }

            return new MediaSession.MediaItemsWithStartPosition(
                ImmutableList.of(resolvedItem),
                0,
                startPositionMs
            );
        }
    }
}
