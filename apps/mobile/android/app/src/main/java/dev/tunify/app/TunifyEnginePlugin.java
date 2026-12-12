package dev.tunify.app;

import android.Manifest;
import android.content.ComponentName;
import android.content.pm.PackageManager;
import android.graphics.Color;
import android.os.Build;
import android.view.Window;
import androidx.core.app.ActivityCompat;
import androidx.core.content.ContextCompat;
import androidx.media3.session.MediaController;
import androidx.media3.session.SessionToken;
import com.getcapacitor.JSObject;
import com.getcapacitor.Plugin;
import com.getcapacitor.PluginCall;
import com.getcapacitor.PluginMethod;
import com.getcapacitor.annotation.CapacitorPlugin;
import com.google.common.util.concurrent.ListenableFuture;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

@CapacitorPlugin(name = "TunifyEngine")
public class TunifyEnginePlugin extends Plugin {
    private static final int REQ_NOTIFICATIONS = 4107;
    private final ExecutorService executor = Executors.newSingleThreadExecutor();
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

    @Override
    protected void handleOnDestroy() {
        if (controllerFuture != null) {
            MediaController.releaseFuture(controllerFuture);
            controllerFuture = null;
        }
        executor.shutdown();
        super.handleOnDestroy();
    }
}
