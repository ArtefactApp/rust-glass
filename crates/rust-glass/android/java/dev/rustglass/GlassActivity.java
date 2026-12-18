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
import android.text.Editable;
import android.text.Selection;
import android.util.Log;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;
import android.view.ActionMode;
import android.view.Display;
import android.view.Menu;
import android.view.MenuItem;
import android.view.View;
import android.view.Window;
import android.view.WindowManager;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.InputMethodManager;

import androidx.core.graphics.Insets;
import androidx.core.view.WindowCompat;
import androidx.core.view.WindowInsetsCompat;
import androidx.core.view.WindowInsetsControllerCompat;

import com.google.androidgamesdk.GameActivity;
import com.google.androidgamesdk.gametextinput.State;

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

        /** With the GPU's share, so the system raises the GPU clock too. API 35. */
        static void reportWithGpu(Object session, long cpuNanos, long gpuNanos) {
            android.os.WorkDuration w = new android.os.WorkDuration();
            long total = cpuNanos + gpuNanos;
            w.setWorkPeriodStartTimestampNanos(System.nanoTime() - total);
            w.setActualTotalDurationNanos(total);
            w.setActualCpuDurationNanos(cpuNanos);
            w.setActualGpuDurationNanos(gpuNanos);
            ((PerformanceHintManager.Session) session).reportActualWorkDuration(w);
        }

        static void close(Object session) {
            ((PerformanceHintManager.Session) session).close();
        }
    }

    private static native void nativeInsets(int left, int top, int right, int bottom, int keyboard);

    private static native void nativeEditorAction(int action);

    private static native void nativeTextCommand(int command);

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

    /**
     * Reports the CPU and GPU time used to draw one frame, the GPU's 0 when it
     * is not known. Called on the render thread.
     */
    public void glassReportFrameWork(long cpuNanos, long gpuNanos) {
        Object session = performanceHintSession;
        if (session == null || Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
            return;
        }
        try {
            if (gpuNanos > 0 && Build.VERSION.SDK_INT >= Build.VERSION_CODES.VANILLA_ICE_CREAM) {
                PerformanceHints.reportWithGpu(session, Math.max(1L, cpuNanos), gpuNanos);
            } else {
                PerformanceHints.report(session, Math.max(1L, cpuNanos));
            }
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

    private java.lang.reflect.Field inputConnectionField;

    /**
     * Moves the selection and composing region of the keyboard's text without
     * restarting the keyboard, as a native text field does when the user
     * moves the caret: the connection's text, the keyboard and the native
     * side all learn the new selection. Offsets are UTF-16. Called by the
     * library on its thread, like GameTextInput's own setState.
     */
    public void glassSetSelection(int start, int end, int composeStart, int composeEnd) {
        try {
            if (inputConnectionField == null) {
                inputConnectionField = InputEnabledSurfaceView.class.getDeclaredField("mInputConnection");
                inputConnectionField.setAccessible(true);
            }
            com.google.androidgamesdk.gametextinput.InputConnection ic =
                    (com.google.androidgamesdk.gametextinput.InputConnection) inputConnectionField.get(mSurfaceView);
            if (ic == null) {
                return;
            }
            Editable text = ic.getEditable();
            int n = text.length();
            start = Math.max(0, Math.min(start, n));
            end = Math.max(0, Math.min(end, n));
            Selection.setSelection(text, start, end);
            if (composeStart >= 0 && composeEnd > composeStart && composeEnd <= n) {
                BaseInputConnection.setComposingSpans(text);
                text.setSpan(new android.text.style.UnderlineSpan(), composeStart, composeEnd,
                        android.text.Spanned.SPAN_EXCLUSIVE_EXCLUSIVE | android.text.Spanned.SPAN_COMPOSING);
            } else {
                BaseInputConnection.removeComposingSpans(text);
                composeStart = -1;
                composeEnd = -1;
            }
            InputMethodManager imm = (InputMethodManager) getSystemService(INPUT_METHOD_SERVICE);
            if (imm != null) {
                imm.updateSelection(mSurfaceView, start, end, composeStart, composeEnd);
            }
            // The native copy of the state, so the library reads it back.
            stateChanged(new State(text.toString(), start, end, composeStart, composeEnd), false);
        } catch (Exception | LinkageError e) {
            Log.w(TAG, "cannot move the selection", e);
        }
    }

    private ActionMode textMode;
    private boolean hidingTextMode;
    private final android.graphics.Rect textRect = new android.graphics.Rect();
    private int textFlags;
    private String textSelected = "";

    /**
     * Shows Android's floating text toolbar above a selection, or moves it.
     * {@code spec} is "left,top,right,bottom,flags" in pixels, a new line and
     * the selected text. Flags: 1 cut, 2 copy, 4 paste, 8 select all, 16 the
     * system's text actions. Called by the library.
     */
    public String glassShowTextToolbar(String spec) {
        String[] parts = spec.split("\n", 2);
        String[] n = parts[0].split(",");
        if (n.length < 5) {
            return null;
        }
        final int l = Integer.parseInt(n[0]), t = Integer.parseInt(n[1]);
        final int r = Integer.parseInt(n[2]), b = Integer.parseInt(n[3]);
        final int flags = Integer.parseInt(n[4]);
        final String selected = parts.length > 1 ? parts[1] : "";
        runOnUiThread(() -> {
            textRect.set(l, t, r, b);
            textFlags = flags;
            textSelected = selected;
            if (textMode != null) {
                textMode.invalidate();
                textMode.invalidateContentRect();
                return;
            }
            textMode = mSurfaceView.startActionMode(new ActionMode.Callback2() {
                @Override
                public boolean onCreateActionMode(ActionMode mode, Menu menu) {
                    return true;
                }

                @Override
                public boolean onPrepareActionMode(ActionMode mode, Menu menu) {
                    menu.clear();
                    if ((textFlags & 1) != 0) menu.add(Menu.NONE, android.R.id.cut, 1, android.R.string.cut);
                    if ((textFlags & 2) != 0) menu.add(Menu.NONE, android.R.id.copy, 2, android.R.string.copy);
                    if ((textFlags & 4) != 0) menu.add(Menu.NONE, android.R.id.paste, 3, android.R.string.paste);
                    if ((textFlags & 8) != 0) {
                        menu.add(Menu.NONE, android.R.id.selectAll, 4, android.R.string.selectAll);
                    }
                    if ((textFlags & 16) != 0) {
                        addTextActions(menu);
                    }
                    return true;
                }

                @Override
                public boolean onActionItemClicked(ActionMode mode, MenuItem item) {
                    int id = item.getItemId();
                    int command = id == android.R.id.cut ? 1
                            : id == android.R.id.copy ? 2
                            : id == android.R.id.paste ? 3
                            : id == android.R.id.selectAll ? 4 : 0;
                    if (command != 0) {
                        textCommand(command);
                        // Select all keeps the toolbar, as in a native field.
                        if (command != 4) {
                            mode.finish();
                        }
                        return true;
                    }
                    Intent intent = item.getIntent();
                    if (intent != null) {
                        intent.putExtra(Intent.EXTRA_PROCESS_TEXT, textSelected);
                        intent.putExtra(Intent.EXTRA_PROCESS_TEXT_READONLY, true);
                        try {
                            startActivity(intent);
                        } catch (Exception e) {
                            Log.w(TAG, "cannot start " + intent, e);
                        }
                        mode.finish();
                        return true;
                    }
                    return false;
                }

                @Override
                public void onDestroyActionMode(ActionMode mode) {
                    textMode = null;
                    if (!hidingTextMode) {
                        // Dismissed by the system: a tap elsewhere or Back.
                        textCommand(9);
                    }
                    hidingTextMode = false;
                }

                @Override
                public void onGetContentRect(ActionMode mode, View view, android.graphics.Rect outRect) {
                    outRect.set(textRect);
                }
            }, ActionMode.TYPE_FLOATING);
        });
        return null;
    }

    /** Hides the text toolbar. Called by the library. */
    public String glassHideTextToolbar() {
        runOnUiThread(() -> {
            if (textMode != null) {
                hidingTextMode = true;
                textMode.finish();
            }
        });
        return null;
    }

    /** The apps that act on selected text, such as Translate, as in any text field. */
    private void addTextActions(Menu menu) {
        PackageManager pm = getPackageManager();
        Intent query = new Intent(Intent.ACTION_PROCESS_TEXT).setType("text/plain");
        int order = 100;
        for (ResolveInfo info : pm.queryIntentActivities(query, 0)) {
            Intent intent = new Intent(Intent.ACTION_PROCESS_TEXT)
                    .setType("text/plain")
                    .setClassName(info.activityInfo.packageName, info.activityInfo.name);
            menu.add(Menu.NONE, Menu.NONE, order++, info.loadLabel(pm))
                    .setIntent(intent)
                    .setShowAsAction(MenuItem.SHOW_AS_ACTION_NEVER);
        }
    }

    private static void textCommand(int command) {
        try {
            nativeTextCommand(command);
        } catch (UnsatisfiedLinkError e) {
            // The library is not loaded.
        }
    }

    /** "1" when the system's "remove animations" is on. Called by the library. */
    public String glassAnimationsOff() {
        float scale = android.provider.Settings.Global.getFloat(
                getContentResolver(), android.provider.Settings.Global.ANIMATOR_DURATION_SCALE, 1.0f);
        return scale == 0.0f ? "1" : "0";
    }

    /** Moves the app to the background. Called by the library on Back. */
    public String glassMoveToBack() {
        runOnUiThread(() -> moveTaskToBack(true));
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
