package dev.tunify.app;

import android.Manifest;
import android.content.ActivityNotFoundException;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.content.pm.Signature;
import android.content.pm.SigningInfo;
import android.graphics.Color;
import android.net.Uri;
import android.os.Build;
import android.provider.Settings;
import android.view.Window;
import androidx.core.app.ActivityCompat;
import androidx.core.content.ContextCompat;
import androidx.core.content.FileProvider;
import androidx.media3.session.MediaController;
import androidx.media3.session.SessionToken;
import com.getcapacitor.JSObject;
import com.getcapacitor.Plugin;
import com.getcapacitor.PluginCall;
import com.getcapacitor.PluginMethod;
import com.getcapacitor.annotation.CapacitorPlugin;
import com.google.common.util.concurrent.ListenableFuture;
import java.io.BufferedInputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.HttpURLConnection;
import java.net.URI;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.nio.file.AtomicMoveNotSupportedException;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.HashSet;
import java.util.Locale;
import java.util.Set;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.regex.Pattern;

@CapacitorPlugin(name = "TunifyEngine")
public class TunifyEnginePlugin extends Plugin {
    private static final int REQ_NOTIFICATIONS = 4107;
    private static final int MAX_REDIRECTS = 5;
    private static final long MAX_APK_BYTES = 250L * 1024L * 1024L;
    private static final String PREFS_NAME = "tunify_updater";
    private static final String PREF_PENDING_APK = "pending_install_apk";
    private static final String UPDATE_APK_NAME = "tunify-update.apk";
    private static final String UPDATE_TMP_NAME = "tunify-update.tmp";
    private static final String GITHUB_REPO_PATH_PREFIX = "/gokulanand14/tunify/";
    private static final Pattern SHA256_HEX_PATTERN = Pattern.compile("^[0-9a-f]{64}$");

    private final ExecutorService executor = Executors.newSingleThreadExecutor();
    private final ExecutorService downloadExecutor = Executors.newSingleThreadExecutor();
    private final AtomicBoolean updateInProgress = new AtomicBoolean(false);
    private volatile File pendingInstallApk;
    private ListenableFuture<MediaController> controllerFuture;

    @Override
    public void load() {
        TunifyNative.setAppContext(getContext());
        ensureMediaController();
    }

    private void ensureMediaController() {
        if (controllerFuture != null) {
            return;
        }
        SessionToken token = new SessionToken(
            getContext(),
            new ComponentName(getContext(), TunifyMediaService.class)
        );
        controllerFuture = new MediaController.Builder(getContext(), token).buildAsync();
    }

    private void requestNotificationPermissionIfNeeded() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
            return;
        }
        if (
            ContextCompat.checkSelfPermission(getContext(), Manifest.permission.POST_NOTIFICATIONS)
                != PackageManager.PERMISSION_GRANTED
        ) {
            if (getActivity() != null) {
                ActivityCompat.requestPermissions(
                    getActivity(),
                    new String[] { Manifest.permission.POST_NOTIFICATIONS },
                    REQ_NOTIFICATIONS
                );
            }
        }
    }

    @PluginMethod
    public void startEngine(PluginCall call) {
        TunifyNative.setAppContext(getContext());
        ensureMediaController();
        requestNotificationPermissionIfNeeded();

        executor.execute(() -> {
            try {
                String json = TunifyNative.ensureEngineStarted(getContext());
                call.resolve(new JSObject(json));
            } catch (Throwable err) {
                String msg = err.getMessage();
                call.reject(msg != null ? msg : "Failed to initialize Tunify Rust engine");
            }
        });
    }

    @PluginMethod
    public void setSystemBars(PluginCall call) {
        String hex = call.getString("backgroundColor", "#121316");
        if (getActivity() == null) {
            call.resolve();
            return;
        }
        getActivity().runOnUiThread(() -> {
            try {
                int color = Color.parseColor(hex);
                if (Build.VERSION.SDK_INT < 35) {
                    Window window = getActivity().getWindow();
                    setLegacySystemBarColors(window, color);
                }
                call.resolve();
            } catch (Throwable err) {
                call.reject("Invalid color: " + hex);
            }
        });
    }

    @SuppressWarnings("deprecation")
    private static void setLegacySystemBarColors(Window window, int color) {
        window.setNavigationBarColor(color);
        window.setStatusBarColor(color);
    }

    @PluginMethod
    public void installApkUpdate(PluginCall call) {
        String rawUrl = call.getString("url", "");
        if (rawUrl == null || !isAllowedUpdateUrl(rawUrl)) {
            call.reject("Invalid or untrusted APK update URL");
            return;
        }

        String expectedSha256 = null;
        String rawSha = call.getString("sha256");
        if (rawSha != null && !rawSha.trim().isEmpty()) {
            String normalized = rawSha.trim().toLowerCase(Locale.ROOT);
            if (!SHA256_HEX_PATTERN.matcher(normalized).matches()) {
                call.reject("Invalid expected SHA-256 checksum");
                return;
            }
            expectedSha256 = normalized;
        }

        if (!updateInProgress.compareAndSet(false, true)) {
            call.reject("An update download is already in progress");
            return;
        }

        final String finalExpectedSha256 = expectedSha256;
        downloadExecutor.execute(() -> {
            File tmpFile = null;
            boolean handedOffToUi = false;
            try {
                File updatesDir = new File(getContext().getCacheDir(), "updates");
                if (!updatesDir.exists() && !updatesDir.mkdirs()) {
                    throw new IOException("Could not create updates cache directory");
                }

                File targetApk = new File(updatesDir, UPDATE_APK_NAME);
                File urlMarker = new File(updatesDir, UPDATE_APK_NAME + ".url");
                tmpFile = new File(updatesDir, UPDATE_TMP_NAME);
                String canonicalDir = updatesDir.getCanonicalPath() + File.separator;
                if (
                    !targetApk.getCanonicalPath().startsWith(canonicalDir)
                        || !tmpFile.getCanonicalPath().startsWith(canonicalDir)
                ) {
                    throw new SecurityException("Invalid update file path");
                }

                boolean cachedValid = false;
                if (
                    targetApk.isFile()
                        && urlMarker.isFile()
                        && rawUrl.equals(readSmallUtf8File(urlMarker))
                        && isValidApkZip(targetApk)
                ) {
                    try {
                        String cachedHash = computeSha256Hex(targetApk);
                        if (finalExpectedSha256 != null && !finalExpectedSha256.equals(cachedHash)) {
                            deleteQuietly(targetApk);
                            deleteQuietly(urlMarker);
                            throw new SecurityException("Cached APK SHA-256 mismatch");
                        }
                        verifyApkArchive(getContext(), targetApk);
                        cachedValid = true;
                    } catch (SecurityException secErr) {
                        deleteQuietly(targetApk);
                        deleteQuietly(urlMarker);
                        throw secErr;
                    } catch (Throwable ignored) {
                        deleteQuietly(targetApk);
                        deleteQuietly(urlMarker);
                    }
                }

                cleanupStaleUpdates(updatesDir, cachedValid ? UPDATE_APK_NAME : null);

                long downloaded;
                if (cachedValid) {
                    downloaded = targetApk.length();
                } else {
                    deleteQuietly(tmpFile);

                    DownloadResult dl = downloadApkWithRedirects(rawUrl, tmpFile);
                    downloaded = dl.bytes;
                    if (downloaded <= 0 || downloaded > MAX_APK_BYTES) {
                        throw new IOException("Downloaded APK size is invalid");
                    }
                    if (!isValidApkZip(tmpFile)) {
                        throw new IOException("Downloaded file is not a valid Android APK package");
                    }
                    if (finalExpectedSha256 != null && !finalExpectedSha256.equals(dl.sha256Hex)) {
                        throw new SecurityException("Downloaded APK SHA-256 checksum mismatch");
                    }
                    verifyApkArchive(getContext(), tmpFile);
                    moveAtomically(tmpFile, targetApk);
                    writeSmallUtf8File(urlMarker, rawUrl);
                }

                emitUpdateProgress("installing", downloaded, downloaded);

                if (
                    Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                        && !getContext().getPackageManager().canRequestPackageInstalls()
                ) {
                    persistPendingInstallApk(targetApk);
                    handedOffToUi = true;
                    launchActivitySafely(
                        buildUnknownSourcesIntent(),
                        () -> {
                            updateInProgress.set(false);
                            JSObject res = new JSObject();
                            res.put("status", "permission_required");
                            call.resolve(res);
                        },
                        err -> {
                            clearPendingInstallApk();
                            updateInProgress.set(false);
                            call.reject(formatInstallError(err, "Failed to open install permission settings"));
                        }
                    );
                    return;
                }

                clearPendingInstallApk();
                handedOffToUi = true;
                launchApkInstaller(
                    targetApk,
                    () -> {
                        updateInProgress.set(false);
                        JSObject res = new JSObject();
                        res.put("status", "installer_launched");
                        call.resolve(res);
                    },
                    err -> {
                        updateInProgress.set(false);
                        call.reject(formatInstallError(err, "Failed to launch APK installer"));
                    }
                );
            } catch (Throwable err) {
                String msg = err.getMessage();
                call.reject(msg != null && !msg.isEmpty() ? msg : "Failed to download APK update");
            } finally {
                if (tmpFile != null) {
                    deleteQuietly(tmpFile);
                }
                if (!handedOffToUi) {
                    updateInProgress.set(false);
                }
            }
        });
    }

    private static boolean isAllowedUpdateUrl(String rawUrl) {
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
            String lowerHost = host.toLowerCase(Locale.ROOT);
            if ("github.com".equals(lowerHost)) {
                String rawPath = uri.getRawPath();
                String normalizedPath = uri.normalize().getPath();
                if (rawPath == null || normalizedPath == null) {
                    return false;
                }
                return rawPath.toLowerCase(Locale.ROOT).startsWith(GITHUB_REPO_PATH_PREFIX)
                    && normalizedPath.toLowerCase(Locale.ROOT).startsWith(GITHUB_REPO_PATH_PREFIX);
            }
            return "release-assets.githubusercontent.com".equals(lowerHost)
                || "objects.githubusercontent.com".equals(lowerHost);
        } catch (Throwable ignored) {
            return false;
        }
    }

    private static void cleanupStaleUpdates(File updatesDir, String keepFileName) {
        File[] files = updatesDir.listFiles();
        if (files == null) return;
        String keepMarker = keepFileName != null ? keepFileName + ".url" : null;
        for (File file : files) {
            String name = file.getName();
            if (keepFileName != null && (name.equals(keepFileName) || name.equals(keepMarker))) {
                continue;
            }
            deleteQuietly(file);
        }
    }

    private static void deleteQuietly(File file) {
        if (file != null && file.exists()) {
            //noinspection ResultOfMethodCallIgnored
            file.delete();
        }
    }

    private static void moveAtomically(File src, File dst) throws IOException {
        try {
            Files.move(
                src.toPath(),
                dst.toPath(),
                StandardCopyOption.REPLACE_EXISTING,
                StandardCopyOption.ATOMIC_MOVE
            );
        } catch (AtomicMoveNotSupportedException ignored) {
            if (dst.exists() && !dst.delete()) {
                throw new IOException("Failed to replace existing APK update file");
            }
            if (!src.renameTo(dst)) {
                throw new IOException("Failed to finalize downloaded APK file");
            }
        }
    }

    private static String readSmallUtf8File(File file) {
        try (FileInputStream in = new FileInputStream(file)) {
            byte[] buf = new byte[2048];
            int n = in.read(buf);
            return n > 0 ? new String(buf, 0, n, StandardCharsets.UTF_8).trim() : "";
        } catch (IOException ignored) {
            return "";
        }
    }

    private static void writeSmallUtf8File(File file, String content) throws IOException {
        try (FileOutputStream out = new FileOutputStream(file, false)) {
            out.write(content.getBytes(StandardCharsets.UTF_8));
        }
    }

    private static final class DownloadResult {
        final long bytes;
        final String sha256Hex;

        DownloadResult(long bytes, String sha256Hex) {
            this.bytes = bytes;
            this.sha256Hex = sha256Hex;
        }
    }

    private static String toHex(byte[] digest) {
        StringBuilder sb = new StringBuilder(digest.length * 2);
        for (byte b : digest) {
            sb.append(Character.forDigit((b >> 4) & 0xF, 16));
            sb.append(Character.forDigit(b & 0xF, 16));
        }
        return sb.toString();
    }

    private static String computeSha256Hex(File file) throws IOException, NoSuchAlgorithmException {
        MessageDigest md = MessageDigest.getInstance("SHA-256");
        try (InputStream in = new BufferedInputStream(new FileInputStream(file), 32 * 1024)) {
            byte[] buf = new byte[32 * 1024];
            int n;
            while ((n = in.read(buf)) != -1) {
                md.update(buf, 0, n);
            }
        }
        return toHex(md.digest());
    }

    private static long getLongVersionCodeCompat(PackageInfo info) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            return info.getLongVersionCode();
        }
        return getLegacyVersionCode(info);
    }

    @SuppressWarnings("deprecation")
    private static long getLegacyVersionCode(PackageInfo info) {
        return info.versionCode;
    }

    @SuppressWarnings("deprecation")
    private static Set<String> getSigningCertSha256Set(PackageInfo info) throws NoSuchAlgorithmException {
        Set<String> hashes = new HashSet<>();
        if (info == null) {
            return hashes;
        }
        Signature[] signatures = null;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            SigningInfo signingInfo = info.signingInfo;
            if (signingInfo != null) {
                if (signingInfo.hasMultipleSigners()) {
                    signatures = signingInfo.getApkContentsSigners();
                } else {
                    Signature[] history = signingInfo.getSigningCertificateHistory();
                    if (history != null && history.length > 0) {
                        signatures = new Signature[] { history[history.length - 1] };
                    }
                }
            }
        } else {
            signatures = info.signatures;
        }
        if (signatures != null) {
            for (Signature sig : signatures) {
                if (sig == null) continue;
                MessageDigest md = MessageDigest.getInstance("SHA-256");
                hashes.add(toHex(md.digest(sig.toByteArray())));
            }
        }
        return hashes;
    }

    @SuppressWarnings("deprecation")
    private static void verifyApkArchive(Context ctx, File apkFile) throws IOException {
        PackageManager pm = ctx.getPackageManager();
        int flags = Build.VERSION.SDK_INT >= Build.VERSION_CODES.P
            ? PackageManager.GET_SIGNING_CERTIFICATES
            : PackageManager.GET_SIGNATURES;

        PackageInfo archiveInfo = pm.getPackageArchiveInfo(apkFile.getAbsolutePath(), flags);
        if (archiveInfo == null) {
            throw new SecurityException("Unable to parse downloaded APK archive");
        }
        if (!ctx.getPackageName().equals(archiveInfo.packageName)) {
            throw new SecurityException("Downloaded APK package name does not match installed app");
        }

        final PackageInfo installedInfo;
        try {
            installedInfo = pm.getPackageInfo(ctx.getPackageName(), flags);
        } catch (PackageManager.NameNotFoundException err) {
            throw new IOException("Unable to inspect installed app metadata", err);
        }

        long archiveVersion = getLongVersionCodeCompat(archiveInfo);
        long installedVersion = getLongVersionCodeCompat(installedInfo);
        if (archiveVersion <= installedVersion) {
            throw new SecurityException(
                "Downloaded APK version (" + archiveVersion + ") is not newer than installed (" + installedVersion + ")"
            );
        }

        try {
            Set<String> installedCerts = getSigningCertSha256Set(installedInfo);
            Set<String> archiveCerts = getSigningCertSha256Set(archiveInfo);
            if (installedCerts.isEmpty() || archiveCerts.isEmpty() || !installedCerts.equals(archiveCerts)) {
                throw new SecurityException("Downloaded APK signing certificate does not match installed app");
            }
        } catch (NoSuchAlgorithmException err) {
            throw new IOException("SHA-256 unavailable for APK signature verification", err);
        }
    }

    private DownloadResult downloadApkWithRedirects(String startUrl, File dest)
        throws IOException, NoSuchAlgorithmException {
        String currentUrl = startUrl;
        for (int hop = 0; hop <= MAX_REDIRECTS; hop++) {
            if (!isAllowedUpdateUrl(currentUrl)) {
                throw new IOException("Blocked redirect to untrusted host");
            }
            HttpURLConnection conn = (HttpURLConnection) new URL(currentUrl).openConnection();
            conn.setInstanceFollowRedirects(false);
            conn.setConnectTimeout(15_000);
            conn.setReadTimeout(30_000);
            conn.setRequestProperty("User-Agent", "Tunify-Android-Updater");
            conn.setRequestProperty("Accept", "application/vnd.android.package-archive,application/octet-stream,*/*");

            int code;
            try {
                code = conn.getResponseCode();
            } catch (IOException err) {
                conn.disconnect();
                throw err;
            }
            if (code >= 300 && code < 400) {
                String location = conn.getHeaderField("Location");
                conn.disconnect();
                if (location == null || location.isEmpty()) {
                    throw new IOException("Redirect without Location header");
                }
                currentUrl = new URL(new URL(currentUrl), location).toString();
                continue;
            }
            if (code < 200 || code >= 300) {
                conn.disconnect();
                throw new IOException("APK download failed with HTTP " + code);
            }

            long totalBytes = conn.getContentLengthLong();
            if (totalBytes > MAX_APK_BYTES) {
                conn.disconnect();
                throw new IOException("APK exceeds maximum allowed size of 250 MB");
            }

            long downloaded = 0;
            long lastEmitMs = 0;
            MessageDigest md = MessageDigest.getInstance("SHA-256");
            emitUpdateProgress("downloading", 0, totalBytes > 0 ? totalBytes : -1);

            try (
                InputStream in = new BufferedInputStream(conn.getInputStream(), 32 * 1024);
                FileOutputStream out = new FileOutputStream(dest)
            ) {
                byte[] buf = new byte[32 * 1024];
                int n;
                while ((n = in.read(buf)) != -1) {
                    downloaded += n;
                    if (downloaded > MAX_APK_BYTES) {
                        throw new IOException("APK download exceeded maximum allowed size of 250 MB");
                    }
                    md.update(buf, 0, n);
                    out.write(buf, 0, n);
                    long now = System.currentTimeMillis();
                    if (now - lastEmitMs >= 100) {
                        lastEmitMs = now;
                        emitUpdateProgress("downloading", downloaded, totalBytes > 0 ? totalBytes : -1);
                    }
                }
                out.flush();
            } finally {
                conn.disconnect();
            }

            if (downloaded <= 0) {
                throw new IOException("Downloaded APK file is empty");
            }
            emitUpdateProgress("downloading", downloaded, totalBytes > 0 ? totalBytes : downloaded);
            return new DownloadResult(downloaded, toHex(md.digest()));
        }
        throw new IOException("Too many redirects while downloading APK");
    }

    private static boolean isValidApkZip(File file) {
        if (file == null || !file.isFile() || file.length() < 4) {
            return false;
        }
        byte[] magic = new byte[4];
        try (FileInputStream fis = new FileInputStream(file)) {
            int read = fis.read(magic);
            return read == 4
                && magic[0] == 0x50
                && magic[1] == 0x4B
                && magic[2] == 0x03
                && magic[3] == 0x04;
        } catch (IOException ignored) {
            return false;
        }
    }

    private void emitUpdateProgress(String phase, long downloadedBytes, long totalBytes) {
        JSObject data = new JSObject();
        data.put("phase", phase);
        data.put("downloadedBytes", downloadedBytes);
        if (totalBytes > 0) {
            data.put("totalBytes", totalBytes);
        }
        notifyListeners("apkUpdateProgress", data);
    }

    private SharedPreferences getUpdaterPrefs() {
        return getContext().getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE);
    }

    private void persistPendingInstallApk(File apkFile) {
        pendingInstallApk = apkFile;
        getUpdaterPrefs().edit().putString(PREF_PENDING_APK, apkFile.getAbsolutePath()).apply();
    }

    private void clearPendingInstallApk() {
        pendingInstallApk = null;
        getUpdaterPrefs().edit().remove(PREF_PENDING_APK).apply();
    }

    private File resolvePendingInstallApk() {
        File mem = pendingInstallApk;
        if (mem != null) {
            return mem;
        }
        String savedPath = getUpdaterPrefs().getString(PREF_PENDING_APK, null);
        if (savedPath == null || savedPath.isEmpty()) {
            return null;
        }
        try {
            File updatesDir = new File(getContext().getCacheDir(), "updates");
            File candidate = new File(savedPath);
            String canonicalDir = updatesDir.getCanonicalPath() + File.separator;
            if (!candidate.getCanonicalPath().startsWith(canonicalDir)) {
                clearPendingInstallApk();
                return null;
            }
            return candidate;
        } catch (IOException ignored) {
            clearPendingInstallApk();
            return null;
        }
    }

    private Intent buildUnknownSourcesIntent() {
        Intent intent = new Intent(
            Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
            Uri.parse("package:" + getContext().getPackageName())
        );
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        return intent;
    }

    private interface ErrorCallback {
        void onError(Throwable error);
    }

    private void launchActivitySafely(Intent intent, Runnable onSuccess, ErrorCallback onError) {
        if (getActivity() != null) {
            getActivity().runOnUiThread(() -> {
                try {
                    getActivity().startActivity(intent);
                    if (onSuccess != null) {
                        onSuccess.run();
                    }
                } catch (ActivityNotFoundException | SecurityException err) {
                    if (onError != null) {
                        onError.onError(err);
                    }
                } catch (Throwable err) {
                    if (onError != null) {
                        onError.onError(err);
                    }
                }
            });
        } else {
            try {
                getContext().startActivity(intent);
                if (onSuccess != null) {
                    onSuccess.run();
                }
            } catch (Throwable err) {
                if (onError != null) {
                    onError.onError(err);
                }
            }
        }
    }

    private static String formatInstallError(Throwable err, String fallback) {
        if (err instanceof ActivityNotFoundException) {
            return "No system package installer available on this device";
        }
        if (err instanceof SecurityException) {
            return err.getMessage() != null ? err.getMessage() : "Install permission denied";
        }
        return err != null && err.getMessage() != null && !err.getMessage().isEmpty()
            ? err.getMessage()
            : fallback;
    }

    private void launchApkInstaller(File apkFile, Runnable onSuccess, ErrorCallback onError) {
        try {
            Uri apkUri = FileProvider.getUriForFile(
                getContext(),
                getContext().getPackageName() + ".fileprovider",
                apkFile
            );
            Intent intent = new Intent(Intent.ACTION_VIEW);
            intent.setDataAndType(apkUri, "application/vnd.android.package-archive");
            intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
            launchActivitySafely(intent, onSuccess, onError);
        } catch (Throwable err) {
            if (onError != null) {
                onError.onError(err);
            }
        }
    }

    @Override
    protected void handleOnResume() {
        super.handleOnResume();
        File pending = resolvePendingInstallApk();
        if (pending == null) {
            return;
        }
        if (!pending.isFile()) {
            clearPendingInstallApk();
            return;
        }
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O || getContext().getPackageManager().canRequestPackageInstalls()) {
            clearPendingInstallApk();
            downloadExecutor.execute(() -> {
                try {
                    if (!isValidApkZip(pending)) {
                        deleteQuietly(pending);
                        return;
                    }
                    verifyApkArchive(getContext(), pending);
                    launchApkInstaller(
                        pending,
                        () -> emitUpdateProgress("prompted", pending.length(), pending.length()),
                        err -> android.util.Log.w("TunifyUpdater", "Deferred APK installer launch failed", err)
                    );
                } catch (Throwable ignored) {
                    deleteQuietly(pending);
                }
            });
        }
    }

    @Override
    protected void handleOnDestroy() {
        if (controllerFuture != null) {
            MediaController.releaseFuture(controllerFuture);
            controllerFuture = null;
        }
        executor.shutdown();
        downloadExecutor.shutdown();
        super.handleOnDestroy();
    }
}
