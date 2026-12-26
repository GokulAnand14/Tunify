package dev.tunify.app;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.database.Cursor;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.util.Log;
import androidx.annotation.NonNull;
import androidx.annotation.Nullable;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileNotFoundException;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.net.HttpURLConnection;
import java.net.InetAddress;
import java.net.URI;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.Arrays;
import java.util.Comparator;
import java.util.Locale;
import java.util.concurrent.ConcurrentHashMap;

public final class TunifyArtworkProvider extends ContentProvider {
    private static final String TAG = "TunifyArtwork";
    public static final String AUTHORITY = "dev.tunify.app.artwork";
    private static final int MAX_DISK_CACHE_FILES = 240;
    private static final int MAX_REDIRECTS = 3;
    private static final int MAX_IMAGE_BYTES = 4 * 1024 * 1024;
    private static final String[] ALLOWED_HOST_SUFFIXES = new String[] {
        "ytimg.com",
        "ggpht.com",
        "googleusercontent.com",
        "youtube.com",
        "scdn.co",
        "spotifycdn.com",
    };
    private static final ConcurrentHashMap<String, RefCountedLock> KEY_LOCKS = new ConcurrentHashMap<>();

    private static final class RefCountedLock {
        int refCount = 0;
    }

    private static RefCountedLock acquireLock(String key) {
        return KEY_LOCKS.compute(key, (k, existing) -> {
            RefCountedLock lock = existing != null ? existing : new RefCountedLock();
            lock.refCount++;
            return lock;
        });
    }

    private static void releaseLock(String key, RefCountedLock lock) {
        KEY_LOCKS.computeIfPresent(key, (k, existing) -> {
            if (existing == lock && --existing.refCount <= 0) {
                return null;
            }
            return existing;
        });
    }

    public static Uri buildVinylUri(@Nullable String id, @Nullable String upstreamUrl, @Nullable String title) {
        return buildUri("vinyl", id, upstreamUrl, title);
    }

    public static Uri buildSleeveUri(@Nullable String id, @Nullable String upstreamUrl, @Nullable String title) {
        return buildUri("sleeve", id, upstreamUrl, title);
    }

    private static Uri buildUri(
        String style,
        @Nullable String id,
        @Nullable String upstreamUrl,
        @Nullable String title
    ) {
        Uri.Builder builder = new Uri.Builder()
            .scheme("content")
            .authority(AUTHORITY)
            .appendPath("art")
            .appendQueryParameter("style", style);
        if (id != null && !id.isEmpty()) {
            builder.appendQueryParameter("id", id);
        }
        if (upstreamUrl != null && !upstreamUrl.isEmpty()) {
            builder.appendQueryParameter("url", upstreamUrl);
        }
        if (title != null && !title.isEmpty()) {
            builder.appendQueryParameter("title", title);
        }
        return builder.build();
    }

    @Override
    public boolean onCreate() {
        return true;
    }

    @Nullable
    @Override
    public ParcelFileDescriptor openFile(@NonNull Uri uri, @NonNull String mode) throws FileNotFoundException {
        if (!"r".equals(mode) && !"rt".equals(mode)) {
            throw new SecurityException("Read-only provider");
        }
        Context ctx = getContext();
        if (ctx == null) {
            throw new FileNotFoundException("Missing provider context");
        }

        String style = uri.getQueryParameter("style");
        if (style == null || style.isEmpty()) {
            style = "vinyl";
        }
        String id = uri.getQueryParameter("id");
        String url = uri.getQueryParameter("url");
        String title = uri.getQueryParameter("title");

        String cacheKey = sha256Hex(style + "|" + (id != null ? id : "") + "|" + (url != null ? url : "") + "|" + (title != null ? title : ""));
        File dir = new File(ctx.getCacheDir(), "aa_artwork");
        if (!dir.exists() && !dir.mkdirs()) {
            throw new FileNotFoundException("Unable to create artwork cache directory");
        }

        File target = new File(dir, cacheKey + ".png");
        if (!target.exists() || target.length() == 0L) {
            RefCountedLock lock = acquireLock(cacheKey);
            try {
                synchronized (lock) {
                    if (!target.exists() || target.length() == 0L) {
                        Bitmap upstream = fetchUpstreamBitmap(url);
                        Bitmap rendered = "sleeve".equals(style)
                            ? VinylArtworkRenderer.renderVinylSleeve(upstream, title)
                            : VinylArtworkRenderer.renderVinylPlatter(upstream, title);
                        if (upstream != null && !upstream.isRecycled()) {
                            upstream.recycle();
                        }
                        writePngAtomically(dir, target, rendered);
                        rendered.recycle();
                        pruneIfNeeded(dir);
                    }
                }
            } finally {
                releaseLock(cacheKey, lock);
            }
        }

        if (!target.exists()) {
            throw new FileNotFoundException("Failed to render artwork");
        }
        return ParcelFileDescriptor.open(target, ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Nullable
    @Override
    public String getType(@NonNull Uri uri) {
        return "image/png";
    }

    @Nullable
    @Override
    public Cursor query(
        @NonNull Uri uri,
        @Nullable String[] projection,
        @Nullable String selection,
        @Nullable String[] selectionArgs,
        @Nullable String sortOrder
    ) {
        return null;
    }

    @Nullable
    @Override
    public Uri insert(@NonNull Uri uri, @Nullable ContentValues values) {
        return null;
    }

    @Override
    public int delete(@NonNull Uri uri, @Nullable String selection, @Nullable String[] selectionArgs) {
        return 0;
    }

    @Override
    public int update(
        @NonNull Uri uri,
        @Nullable ContentValues values,
        @Nullable String selection,
        @Nullable String[] selectionArgs
    ) {
        return 0;
    }

    private static boolean isAllowedArtworkUrl(@Nullable String rawUrl) {
        if (rawUrl == null || rawUrl.trim().isEmpty()) {
            return false;
        }
        try {
            URI uri = new URI(rawUrl.trim());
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
            if ("localhost".equals(lower) || lower.endsWith(".localhost")) {
                return false;
            }
            boolean hostAllowed = false;
            for (String suffix : ALLOWED_HOST_SUFFIXES) {
                if (lower.equals(suffix) || lower.endsWith("." + suffix)) {
                    hostAllowed = true;
                    break;
                }
            }
            if (!hostAllowed) {
                return false;
            }
            InetAddress[] addresses = InetAddress.getAllByName(lower);
            if (addresses.length == 0) {
                return false;
            }
            for (InetAddress addr : addresses) {
                if (
                    addr.isAnyLocalAddress()
                        || addr.isLoopbackAddress()
                        || addr.isLinkLocalAddress()
                        || addr.isSiteLocalAddress()
                        || addr.isMulticastAddress()
                ) {
                    return false;
                }
            }
            return true;
        } catch (Throwable ignored) {
            return false;
        }
    }

    @Nullable
    private static Bitmap fetchUpstreamBitmap(@Nullable String rawUrl) {
        if (!isAllowedArtworkUrl(rawUrl)) {
            return null;
        }
        String currentUrl = rawUrl.trim();
        for (int hop = 0; hop <= MAX_REDIRECTS; hop++) {
            HttpURLConnection conn = null;
            try {
                if (!isAllowedArtworkUrl(currentUrl)) {
                    Log.w(TAG, "Blocked disallowed artwork URL/redirect");
                    return null;
                }
                URL url = new URL(currentUrl);
                conn = (HttpURLConnection) url.openConnection();
                conn.setInstanceFollowRedirects(false);
                conn.setConnectTimeout(3500);
                conn.setReadTimeout(5000);
                conn.setRequestProperty(
                    "User-Agent",
                    "Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36"
                );
                int status = conn.getResponseCode();
                if (status >= 300 && status < 400) {
                    String location = conn.getHeaderField("Location");
                    if (location == null || location.isEmpty()) {
                        return null;
                    }
                    currentUrl = new URL(url, location).toString();
                    continue;
                }
                if (status < 200 || status >= 300) {
                    return null;
                }
                long contentLength = conn.getContentLengthLong();
                if (contentLength > MAX_IMAGE_BYTES) {
                    return null;
                }
                String contentType = conn.getContentType();
                if (contentType == null || !contentType.trim().toLowerCase(Locale.ROOT).startsWith("image/")) {
                    return null;
                }
                try (InputStream is = conn.getInputStream(); ByteArrayOutputStream bos = new ByteArrayOutputStream()) {
                    byte[] buf = new byte[8192];
                    int n;
                    int total = 0;
                    while ((n = is.read(buf)) != -1) {
                        total += n;
                        if (total > MAX_IMAGE_BYTES) {
                            return null;
                        }
                        bos.write(buf, 0, n);
                    }
                    byte[] bytes = bos.toByteArray();
                    if (bytes.length == 0) {
                        return null;
                    }
                    BitmapFactory.Options bounds = new BitmapFactory.Options();
                    bounds.inJustDecodeBounds = true;
                    BitmapFactory.decodeByteArray(bytes, 0, bytes.length, bounds);
                    if (bounds.outWidth <= 0 || bounds.outHeight <= 0) {
                        return null;
                    }
                    int maxDim = Math.max(bounds.outWidth, bounds.outHeight);
                    int sample = 1;
                    while (maxDim / sample > 640) {
                        sample *= 2;
                    }
                    BitmapFactory.Options decodeOpts = new BitmapFactory.Options();
                    decodeOpts.inSampleSize = sample;
                    return BitmapFactory.decodeByteArray(bytes, 0, bytes.length, decodeOpts);
                }
            } catch (Throwable err) {
                Log.w(TAG, "Artwork fetch fallback for " + currentUrl + ": " + err.getMessage());
                return null;
            } finally {
                if (conn != null) {
                    conn.disconnect();
                }
            }
        }
        return null;
    }

    private static void writePngAtomically(File dir, File target, Bitmap bitmap) {
        File tmp = new File(dir, target.getName() + ".tmp." + Thread.currentThread().getId());
        try (FileOutputStream fos = new FileOutputStream(tmp)) {
            bitmap.compress(Bitmap.CompressFormat.PNG, 95, fos);
            fos.flush();
        } catch (Throwable err) {
            Log.w(TAG, "Failed writing artwork cache", err);
            //noinspection ResultOfMethodCallIgnored
            tmp.delete();
            return;
        }
        if (!tmp.renameTo(target)) {
            //noinspection ResultOfMethodCallIgnored
            tmp.delete();
        }
    }

    private static void pruneIfNeeded(File dir) {
        File[] files = dir.listFiles((d, name) -> name.endsWith(".png"));
        if (files == null || files.length <= MAX_DISK_CACHE_FILES) {
            return;
        }
        Arrays.sort(files, Comparator.comparingLong(File::lastModified));
        int toDelete = files.length - MAX_DISK_CACHE_FILES;
        for (int i = 0; i < toDelete; i++) {
            //noinspection ResultOfMethodCallIgnored
            files[i].delete();
        }
    }

    private static String sha256Hex(String input) {
        try {
            MessageDigest md = MessageDigest.getInstance("SHA-256");
            byte[] digest = md.digest(input.getBytes(StandardCharsets.UTF_8));
            StringBuilder sb = new StringBuilder(digest.length * 2);
            for (byte b : digest) {
                sb.append(Character.forDigit((b >> 4) & 0xF, 16));
                sb.append(Character.forDigit(b & 0xF, 16));
            }
            return sb.toString();
        } catch (Throwable err) {
            return Integer.toHexString(input.hashCode());
        }
    }
}
