package dev.tunify.app;

import android.Manifest;
import android.content.ComponentName;
import android.content.Intent;
import android.content.pm.PackageManager;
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
import java.net.URL;
import java.util.Locale;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.atomic.AtomicBoolean;

@CapacitorPlugin(name = "TunifyEngine")
public class TunifyEnginePlugin extends Plugin {
    private static final int REQ_NOTIFICATIONS = 4107;
    private static final int MAX_REDIRECTS = 6;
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
                Window window = getActivity().getWindow();
                window.setNavigationBarColor(color);
                window.setStatusBarColor(color);
                call.resolve();
            } catch (Throwable err) {
                call.reject("Invalid color: " + hex);
            }
        });
    }

    @PluginMethod
    public void installApkUpdate(PluginCall call) {
        String rawUrl = call.getString("url", "");
        if (rawUrl == null || !isAllowedUpdateUrl(rawUrl)) {
            call.reject("Invalid or untrusted APK update URL");
            return;
        }
        if (!updateInProgress.compareAndSet(false, true)) {
            call.reject("An update download is already in progress");
            return;
        }

        String requestedName = call.getString("fileName", "tunify-update.apk");
        String safeFileName = sanitizeApkFileName(requestedName);

        downloadExecutor.execute(() -> {
            try {
                File updatesDir = new File(getContext().getCacheDir(), "updates");
                if (!updatesDir.exists() && !updatesDir.mkdirs()) {
                    throw new IOException("Could not create updates cache directory");
                }
                cleanupStaleUpdates(updatesDir);

                File targetApk = new File(updatesDir, safeFileName);
                String canonicalDir = updatesDir.getCanonicalPath() + File.separator;
                if (!targetApk.getCanonicalPath().startsWith(canonicalDir)) {
                    throw new SecurityException("Invalid update file path");
                }
                File tmpFile = new File(updatesDir, safeFileName + ".tmp");
                if (tmpFile.exists()) {
                    //noinspection ResultOfMethodCallIgnored
                    tmpFile.delete();
                }

                long downloaded = downloadApkWithRedirects(rawUrl, tmpFile);
                if (!isValidApkZip(tmpFile)) {
                    //noinspection ResultOfMethodCallIgnored
                    tmpFile.delete();
                    throw new IOException("Downloaded file is not a valid Android APK package");
                }

                if (targetApk.exists()) {
                    //noinspection ResultOfMethodCallIgnored
                    targetApk.delete();
                }
                if (!tmpFile.renameTo(targetApk)) {
                    throw new IOException("Failed to finalize downloaded APK file");
                }

                emitUpdateProgress("installing", downloaded, downloaded);

                if (
                    Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                        && !getContext().getPackageManager().canRequestPackageInstalls()
                ) {
                    pendingInstallApk = targetApk;
                    openUnknownSourcesSettings();
                    JSObject res = new JSObject();
                    res.put("status", "permission_required");
                    call.resolve(res);
                    return;
                }

                pendingInstallApk = null;
                launchApkInstaller(targetApk);
                JSObject res = new JSObject();
                res.put("status", "installer_launched");
                call.resolve(res);
            } catch (Throwable err) {
                String msg = err.getMessage();
                call.reject(msg != null && !msg.isEmpty() ? msg : "Failed to download APK update");
            } finally {
                updateInProgress.set(false);
            }
        });
    }

    private static boolean isAllowedUpdateUrl(String rawUrl) {
        try {
            URL parsed = new URL(rawUrl.trim());
            if (!"https".equalsIgnoreCase(parsed.getProtocol())) {
                return false;
            }
            String host = parsed.getHost() != null ? parsed.getHost().toLowerCase(Locale.ROOT) : "";
            return "github.com".equals(host)
                || host.endsWith(".github.com")
                || host.endsWith(".githubusercontent.com");
        } catch (Throwable ignored) {
            return false;
        }
    }

    private static String sanitizeApkFileName(String raw) {
        String base = raw != null ? raw.trim() : "";
        int slash = Math.max(base.lastIndexOf('/'), base.lastIndexOf('\\'));
        if (slash >= 0) {
            base = base.substring(slash + 1);
        }
        String cleaned = base.replaceAll("[^A-Za-z0-9._-]", "_");
        if (cleaned.isEmpty() || cleaned.startsWith(".")) {
            cleaned = "tunify-update.apk";
        }
        if (!cleaned.toLowerCase(Locale.ROOT).endsWith(".apk")) {
            cleaned = cleaned + ".apk";
        }
        return cleaned;
    }

    private static void cleanupStaleUpdates(File updatesDir) {
        File[] files = updatesDir.listFiles();
        if (files == null) return;
        for (File file : files) {
            //noinspection ResultOfMethodCallIgnored
            file.delete();
        }
    }

    private long downloadApkWithRedirects(String startUrl, File dest) throws IOException {
        String currentUrl = startUrl;
        HttpURLConnection conn = null;
        for (int hop = 0; hop <= MAX_REDIRECTS; hop++) {
            if (!isAllowedUpdateUrl(currentUrl)) {
                throw new IOException("Blocked redirect to untrusted host");
            }
            conn = (HttpURLConnection) new URL(currentUrl).openConnection();
            conn.setInstanceFollowRedirects(false);
            conn.setConnectTimeout(15_000);
            conn.setReadTimeout(30_000);
            conn.setRequestProperty("User-Agent", "Tunify-Android-Updater");
            conn.setRequestProperty("Accept", "application/vnd.android.package-archive,application/octet-stream,*/*");

            int code = conn.getResponseCode();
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
            long downloaded = 0;
            long lastEmitMs = 0;
            emitUpdateProgress("downloading", 0, totalBytes > 0 ? totalBytes : -1);

            try (
                InputStream in = new BufferedInputStream(conn.getInputStream(), 32 * 1024);
                FileOutputStream out = new FileOutputStream(dest)
            ) {
                byte[] buf = new byte[32 * 1024];
                int n;
                while ((n = in.read(buf)) != -1) {
                    out.write(buf, 0, n);
                    downloaded += n;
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
            return downloaded;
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

    private void openUnknownSourcesSettings() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return;
        Intent intent = new Intent(
            Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
            Uri.parse("package:" + getContext().getPackageName())
        );
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        getContext().startActivity(intent);
    }

    private void launchApkInstaller(File apkFile) {
        Uri apkUri = FileProvider.getUriForFile(
            getContext(),
            getContext().getPackageName() + ".fileprovider",
            apkFile
        );
        Intent intent = new Intent(Intent.ACTION_VIEW);
        intent.setDataAndType(apkUri, "application/vnd.android.package-archive");
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        if (getActivity() != null) {
            getActivity().runOnUiThread(() -> getActivity().startActivity(intent));
        } else {
            getContext().startActivity(intent);
        }
    }

    @Override
    protected void handleOnResume() {
        super.handleOnResume();
        File pending = pendingInstallApk;
        if (pending != null && pending.isFile()) {
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O || getContext().getPackageManager().canRequestPackageInstalls()) {
                pendingInstallApk = null;
                try {
                    launchApkInstaller(pending);
                    emitUpdateProgress("prompted", pending.length(), pending.length());
                } catch (Throwable ignored) {
                }
            }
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
