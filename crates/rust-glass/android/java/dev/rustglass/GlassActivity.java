package dev.rustglass;

import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.PerformanceHintManager;
import android.os.Process;
import android.util.Log;
import android.view.Display;
import android.view.View;
import android.view.Window;
import android.view.WindowManager;

import androidx.core.graphics.Insets;
import androidx.core.view.WindowCompat;
import androidx.core.view.WindowInsetsCompat;
import androidx.core.view.WindowInsetsControllerCompat;

import com.google.androidgamesdk.GameActivity;

import java.io.File;

/**
 * The activity of a rust-glass app. Extend it and name your native library
 * in the manifest with the meta-data {@code android.app.lib_name}; the
 * library calls {@code rust_glass::run} from {@code android_main}.
 *
 * <p>It draws edge to edge at the highest refresh rate of the display, tells
 * the library the insets of the system bars, the display cutout and the soft
 * keyboard, and does the clipboard and links for it.
 *
 * <p>Intent extras whose names start with {@code RUST_GLASS_} or {@code WGPU_}
 * become environment variables of the library, for example
 * {@code adb shell am start -n app/.Activity --es RUST_GLASS_TRACE trace.txt}.
 * A relative file name is placed in the app's external files folder.
 */
public class GlassActivity extends GameActivity {
    private static final String TAG = "rust-glass";
    // Keep API 31 types out of this activity's fields so API 26–30 can load it.
    private volatile Object performanceHintSession;

    /** API 31-only calls, loaded only after the SDK version check. */
    private static final class PerformanceHints {
        static Object start(GlassActivity activity, long targetNanos) {
            PerformanceHintManager manager = activity.getSystemService(PerformanceHintManager.class);
            return manager == null ? null : manager.createHintSession(new int[] {Process.myTid()}, targetNanos);
        }

        static void report(Object session, long durationNanos) {
            ((PerformanceHintManager.Session) session).reportActualWorkDuration(durationNanos);
        }

        static void close(Object session) {
            ((PerformanceHintManager.Session) session).close();
        }
    }

    private static native void nativeInsets(int left, int top, int right, int bottom, int keyboard);

    private static native void nativeEditorAction(int action);

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        passEnvironment();
        Window window = getWindow();
        WindowCompat.setDecorFitsSystemWindows(window, false);
        preferHighestRefreshRate(window);
        // Loads the native library and starts android_main.
        super.onCreate(savedInstanceState);
    }

    /** Intent extras to environment variables, before the library starts. */
    private void passEnvironment() {
        Bundle extras = getIntent() != null ? getIntent().getExtras() : null;
        if (extras == null) {
            return;
        }
        for (String key : extras.keySet()) {
            if (!key.startsWith("RUST_GLASS_") && !key.startsWith("WGPU_")) {
                continue;
            }
            String value = extras.getString(key);
            if (value == null) {
                continue;
            }
            if (key.equals("RUST_GLASS_TRACE") && !value.startsWith("/")) {
                File dir = getExternalFilesDir(null);
                value = new File(dir != null ? dir : getFilesDir(), value).getPath();
            }
            try {
                android.system.Os.setenv(key, value, true);
            } catch (Exception e) {
                Log.w(TAG, "setenv " + key, e);
            }
        }
    }

    /** The display mode of the same size with the highest refresh rate. */
    private void preferHighestRefreshRate(Window window) {
        Display display = Build.VERSION.SDK_INT >= 30 ? getDisplay() : getWindowManager().getDefaultDisplay();
        if (display == null) {
            return;
        }
        Display.Mode current = display.getMode();
        Display.Mode best = current;
        for (Display.Mode m : display.getSupportedModes()) {
            if (m.getPhysicalWidth() == current.getPhysicalWidth()
                    && m.getPhysicalHeight() == current.getPhysicalHeight()
                    && m.getRefreshRate() > best.getRefreshRate()) {
                best = m;
            }
        }
        WindowManager.LayoutParams p = window.getAttributes();
        p.preferredDisplayModeId = best.getModeId();
        window.setAttributes(p);
    }

    /** Starts a CPU performance session for the native render thread. */
    public String glassStartPerformanceHint() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
            return "0";
        }
        try {
            Display display = getDisplay();
            float refreshRate = display == null ? 60.0f : display.getRefreshRate();
            long targetNanos = Math.round(1_000_000_000.0 / Math.max(60.0, refreshRate));
            performanceHintSession = PerformanceHints.start(this, targetNanos);
            if (performanceHintSession == null) {
                return "0";
            }
            return "1";
        } catch (Exception | LinkageError e) {
            Log.w(TAG, "cannot start performance hint session", e);
            return "0";
        }
    }

    /** Reports CPU time used to draw one frame. Called on the render thread. */
    public void glassReportFrameWork(long durationNanos) {
        Object session = performanceHintSession;
        if (session == null || Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
            return;
        }
        try {
            PerformanceHints.report(session, Math.max(1L, durationNanos));
        } catch (Exception | LinkageError e) {
            Log.w(TAG, "cannot report frame work", e);
            performanceHintSession = null;
        }
    }

    @Override
    protected void onDestroy() {
        Object session = performanceHintSession;
        performanceHintSession = null;
        if (session != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            try {
                PerformanceHints.close(session);
            } catch (Exception | LinkageError e) {
                Log.w(TAG, "cannot close performance hint session", e);
            }
        }
        super.onDestroy();
    }

    @Override
    public WindowInsetsCompat onApplyWindowInsets(View v, WindowInsetsCompat insets) {
        WindowInsetsCompat out = super.onApplyWindowInsets(v, insets);
        Insets bars = insets.getInsets(
                WindowInsetsCompat.Type.systemBars() | WindowInsetsCompat.Type.displayCutout());
        Insets ime = insets.getInsets(WindowInsetsCompat.Type.ime());
        try {
            nativeInsets(bars.left, bars.top, bars.right, bars.bottom, ime.bottom);
        } catch (UnsatisfiedLinkError e) {
            // The library is not loaded yet; it asks again when it starts.
        }
        return out;
    }

    @Override
    public void onEditorAction(int action) {
        super.onEditorAction(action);
        try {
            nativeEditorAction(action);
        } catch (UnsatisfiedLinkError e) {
            // Not loaded yet.
        }
    }

    /** Puts text on the clipboard. Called by the library. */
    public String glassCopy(String text) {
        ClipboardManager cm = (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
        if (cm != null) {
            cm.setPrimaryClip(ClipData.newPlainText("text", text));
        }
        return null;
    }

    /** Text on the clipboard, or null. Called by the library. */
    public String glassPaste() {
        ClipboardManager cm = (ClipboardManager) getSystemService(Context.CLIPBOARD_SERVICE);
        if (cm == null || !cm.hasPrimaryClip() || cm.getPrimaryClip().getItemCount() == 0) {
            return null;
        }
        CharSequence t = cm.getPrimaryClip().getItemAt(0).coerceToText(this);
        return t != null ? t.toString() : null;
    }

    /** Opens a web link in the browser. Called by the library. */
    public String glassOpenUrl(String url) {
        runOnUiThread(() -> {
            try {
                startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(url)));
            } catch (Exception e) {
                Log.w(TAG, "cannot open " + url, e);
            }
        });
        return null;
    }

    /** Light or dark status bar icons for a dark ("1") or light theme. */
    public String glassDarkTheme(String dark) {
        runOnUiThread(() -> {
            WindowInsetsControllerCompat c =
                    WindowCompat.getInsetsController(getWindow(), getWindow().getDecorView());
            boolean light = !"1".equals(dark);
            c.setAppearanceLightStatusBars(light);
            c.setAppearanceLightNavigationBars(light);
        });
        return null;
    }

    /** Asks the window for its insets again, once the library is running. */
    public String glassRequestInsets() {
        runOnUiThread(() -> {
            View decor = getWindow().getDecorView();
            decor.requestApplyInsets();
        });
        return null;
    }
}
