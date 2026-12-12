package dev.tunify.app;

import android.app.PendingIntent;
import android.content.Intent;
import android.net.Uri;
import android.os.Handler;
import android.os.Looper;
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
import androidx.media3.datasource.DefaultHttpDataSource;
import androidx.media3.exoplayer.ExoPlayer;
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory;
import androidx.media3.session.MediaSession;
import androidx.media3.session.MediaSessionService;
import org.json.JSONObject;

public class TunifyMediaService extends MediaSessionService {
    private static final String TAG = "TunifyMedia";

    private ExoPlayer player;
    private MediaSession mediaSession;
    private final Handler handler = new Handler(Looper.getMainLooper());
    private String currentUrl = null;
    private String metaTitle = "Tunify";
    private String metaArtist = "";
    private String metaAlbum = "Tunify";
    private String metaArtworkUrl = null;
    private boolean metadataDirty = false;
    private boolean tickerRunning = false;

    private final Runnable syncTicker = new Runnable() {
        @Override
        public void run() {
            if (player == null || !tickerRunning) {
                return;
            }
            pushSync();
            handler.postDelayed(this, 500);
        }
    };

    @Override
    public void onCreate() {
        super.onCreate();
        Log.i(TAG, "TunifyMediaService onCreate");

        DefaultHttpDataSource.Factory httpFactory = new DefaultHttpDataSource.Factory()
            .setAllowCrossProtocolRedirects(true)
            .setConnectTimeoutMs(10_000)
            .setReadTimeoutMs(15_000);

        AudioAttributes attrs = new AudioAttributes.Builder()
            .setUsage(C.USAGE_MEDIA)
            .setContentType(C.AUDIO_CONTENT_TYPE_MUSIC)
            .build();

        player = new ExoPlayer.Builder(this)
            .setMediaSourceFactory(new DefaultMediaSourceFactory(httpFactory))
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
                        player.replaceMediaItem(0, buildMediaItem(currentUrl));
                    }
                    pushSync();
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
                        Player.COMMAND_SEEK_TO_NEXT,
                        Player.COMMAND_SEEK_TO_PREVIOUS,
                        Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM,
                        Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM
                    )
                    .build();
            }

            @Override
            public boolean isCommandAvailable(int command) {
                if (
                    command == Player.COMMAND_SEEK_TO_NEXT
                        || command == Player.COMMAND_SEEK_TO_PREVIOUS
                        || command == Player.COMMAND_SEEK_TO_NEXT_MEDIA_ITEM
                        || command == Player.COMMAND_SEEK_TO_PREVIOUS_MEDIA_ITEM
                ) {
                    return true;
                }
                return super.isCommandAvailable(command);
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
                super.seekTo(positionMs);
                TunifyNative.nativeSeekTo(Math.max(0.0, positionMs / 1000.0));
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

        mediaSession = new MediaSession.Builder(this, sessionPlayer)
            .setSessionActivity(sessionActivity)
            .build();

        TunifyNative.attachService(this);
    }

    @Nullable
    @Override
    public MediaSession onGetSession(@NonNull MediaSession.ControllerInfo controllerInfo) {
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
        super.onDestroy();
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
                    currentUrl = url;
                    metadataDirty = false;
                    if (obj.has("volume")) {
                        float vol = (float) obj.optDouble("volume", 0.85);
                        player.setVolume(Math.max(0f, Math.min(1f, vol)));
                    }
                    player.setMediaItem(buildMediaItem(url));
                    player.prepare();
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
            String nextTitle = obj.optString("title", "Tunify");
            String nextArtist = obj.optString("artist", "");
            String nextAlbum = obj.optString("album", "Tunify");
            String nextArt = obj.isNull("artworkUrl") ? null : obj.optString("artworkUrl", null);

            boolean changed =
                !nextTitle.equals(metaTitle)
                    || !nextArtist.equals(metaArtist)
                    || !nextAlbum.equals(metaAlbum)
                    || (nextArt == null ? metaArtworkUrl != null : !nextArt.equals(metaArtworkUrl));

            metaTitle = nextTitle;
            metaArtist = nextArtist;
            metaAlbum = nextAlbum;
            metaArtworkUrl = nextArt;

            if (changed && player != null && currentUrl != null && player.getMediaItemCount() > 0) {
                if (player.getPlaybackState() == Player.STATE_READY) {
                    metadataDirty = false;
                    player.replaceMediaItem(0, buildMediaItem(currentUrl));
                } else {
                    metadataDirty = true;
                }
            }
        } catch (Throwable err) {
            Log.e(TAG, "handleMetadataJson failed", err);
        }
    }

    private MediaItem buildMediaItem(String url) {
        MediaMetadata.Builder meta = new MediaMetadata.Builder()
            .setTitle(metaTitle)
            .setArtist(metaArtist)
            .setAlbumTitle(metaAlbum);
        if (metaArtworkUrl != null && !metaArtworkUrl.isEmpty()) {
            meta.setArtworkUri(Uri.parse(metaArtworkUrl));
        }
        return new MediaItem.Builder()
            .setMediaId(url)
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
}
