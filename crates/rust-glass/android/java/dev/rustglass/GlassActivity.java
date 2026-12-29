package dev.rustglass;

import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.PerformanceHintManager;
import android.os.Process;
import android.text.Editable;
import android.text.Selection;
import android.util.Log;
import android.content.pm.PackageManager;
import android.content.pm.ResolveInfo;
import android.view.ActionMode;
import android.view.Choreographer;
import android.view.Display;
import android.view.HapticFeedbackConstants;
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

    private static native void nativeVsync(long frameNanos, long presentNanos);

    // ----- frames on the display's refresh -----

    /** The library wants a frame on every refresh. */
    private volatile boolean vsyncWanted;
    /** A callback is waiting for the next refresh. Main thread only. */
    private boolean vsyncPosted;
    /** Time between refreshes, in nanoseconds, for Androids before 13. */
    private volatile long refreshNanos = 8_333_333L;
    private final Choreographer.FrameCallback frameCallback =
            frameNanos -> onVsync(frameNanos, frameNanos + refreshNanos);

    /**
     * Frames on the display's refresh, as Android's own UI draws: while the
     * library animates, every refresh hands it the time the frame it draws
     * now will show. {@code "1"} starts them, {@code "0"} stops them. Called
     * by the library when that changes.
     */
    public String glassWantVsync(String on) {
        boolean want = "1".equals(on);
        vsyncWanted = want;
        if (want) {
            runOnUiThread(this::postVsync);
        }
        return "1";
    }

    private void postVsync() {
        if (!vsyncWanted || vsyncPosted) {
            return;
        }
        vsyncPosted = true;
        if (Build.VERSION.SDK_INT >= 33) {
            Vsync.post(this);
        } else {
            Display display = Build.VERSION.SDK_INT >= 30 ? getDisplay() : getWindowManager().getDefaultDisplay();
            if (display != null && display.getRefreshRate() > 1.0f) {
                refreshNanos = Math.round(1_000_000_000.0 / display.getRefreshRate());
            }
            Choreographer.getInstance().postFrameCallback(frameCallback);
        }
    }

    private void onVsync(long frameNanos, long presentNanos) {
        vsyncPosted = false;
        nativeVsync(frameNanos, presentNanos);
        postVsync();
    }

    /** Android 13 and later: the time the frame will show, from the system. */
    private static final class Vsync {
        static void post(GlassActivity activity) {
            Choreographer.getInstance().postVsyncCallback(data -> {
                Choreographer.FrameTimeline t = data.getPreferredFrameTimeline();
                activity.onVsync(data.getFrameTimeNanos(), t.getExpectedPresentationTimeNanos());
            });
        }
    }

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
            // The rate the window asked for (the highest), not the one the
            // display happens to run at as the app starts, often 60 Hz.
            Display display = getDisplay();
            float refreshRate = display == null ? 60.0f : display.getRefreshRate();
            if (display != null) {
                for (Display.Mode m : display.getSupportedModes()) {
                    refreshRate = Math.max(refreshRate, m.getRefreshRate());
                }
            }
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
        sendInsets(bars, ime.bottom, true);
        watchKeyboardFrame(v);
        return out;
    }

    private Insets lastBars = Insets.NONE;
    private int lastImeInset;
    private int lastKeyboard = -1;
    private boolean watchingFrame;

    /**
     * Reports the insets. The keyboard's height is the larger of the IME
     * inset and the gap between the bottom of the window and the bottom of
     * its visible frame: some keyboards show a toolbar or suggestion row that
     * the IME inset leaves out, or that arrives after the inset was sent.
     */
    private void sendInsets(Insets bars, int imeBottom, boolean force) {
        lastBars = bars;
        lastImeInset = imeBottom;
        int keyboard = imeBottom;
        if (imeBottom > 0) {
            View root = getWindow().getDecorView();
            android.graphics.Rect frame = new android.graphics.Rect();
            root.getWindowVisibleDisplayFrame(frame);
            int gap = root.getHeight() - frame.bottom;
            // The system bars are not the keyboard: only a gap beyond them counts.
            if (gap > bars.bottom + 1) {
                keyboard = Math.max(keyboard, gap);
            }
        }
        if (!force && keyboard == lastKeyboard && bars.equals(lastBarsSent)) {
            return;
        }
        lastKeyboard = keyboard;
        lastBarsSent = bars;
        try {
            nativeInsets(bars.left, bars.top, bars.right, bars.bottom, keyboard);
        } catch (UnsatisfiedLinkError e) {
            // The library is not loaded yet; it asks again when it starts.
            lastKeyboard = -1;
        }
    }

    private Insets lastBarsSent = Insets.NONE;

    /** Reports the keyboard again when its visible frame changes without new insets. */
    private void watchKeyboardFrame(View v) {
        if (watchingFrame) {
            return;
        }
        watchingFrame = true;
        v.getViewTreeObserver().addOnGlobalLayoutListener(() -> sendInsets(lastBars, lastImeInset, false));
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

    // ----- haptics -----

    private long lastGenericHaptic;

    /**
     * Plays a haptic feel, by its code (the order of Rust's {@code Feel}):
     * Tap, Press, Tick, ToggleOn, ToggleOff, Confirm, Reject, Rise, Fall,
     * Spin, Thud, Bloom. Rich compositions where the vibrator supports them,
     * the view's haptic constants elsewhere. Called by the library, which
     * throttles them.
     */
    public void glassFeel(int feel) {
        haptics().post(() -> playFeel(feel));
    }

    /** {@code count} rising ticks, {@code gap} ms apart. Called by the library. */
    public void glassCascade(int count, int gap) {
        haptics().post(() -> playCascade(count, gap));
    }

    /**
     * Haptics play on a thread of their own: a call to the vibrator service
     * takes a millisecond or more, which the render thread, calling us, would
     * otherwise lose from its frame.
     */
    private Handler hapticsHandler;

    private synchronized Handler haptics() {
        if (hapticsHandler == null) {
            HandlerThread thread = new HandlerThread("glass haptics");
            thread.start();
            hapticsHandler = new Handler(thread.getLooper());
        }
        return hapticsHandler;
    }

    private void playFeel(int feel) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R && RichHaptics.play(this, feel)) {
            return;
        }
        int constant;
        boolean v34 = Build.VERSION.SDK_INT >= 34;
        boolean v30 = Build.VERSION.SDK_INT >= Build.VERSION_CODES.R;
        switch (feel) {
            case 0: constant = HapticFeedbackConstants.CONTEXT_CLICK; break;
            case 1: constant = HapticFeedbackConstants.VIRTUAL_KEY; break;
            case 2: constant = HapticFeedbackConstants.CLOCK_TICK; break;
            case 3: constant = v34 ? HapticFeedbackConstants.TOGGLE_ON : HapticFeedbackConstants.CONTEXT_CLICK; break;
            case 4: constant = v34 ? HapticFeedbackConstants.TOGGLE_OFF : HapticFeedbackConstants.CLOCK_TICK; break;
            case 5: constant = v30 ? HapticFeedbackConstants.CONFIRM : HapticFeedbackConstants.CONTEXT_CLICK; break;
            case 6: constant = v30 ? HapticFeedbackConstants.REJECT : HapticFeedbackConstants.LONG_PRESS; break;
            case 7: case 11:
                constant = v30 ? HapticFeedbackConstants.GESTURE_START : HapticFeedbackConstants.LONG_PRESS;
                break;
            case 8: constant = v30 ? HapticFeedbackConstants.GESTURE_END : HapticFeedbackConstants.CLOCK_TICK; break;
            default: constant = HapticFeedbackConstants.LONG_PRESS; break;
        }
        playConstant(constant, feel == 5 || feel == 6);
    }

    private void playCascade(int count, int gap) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R && RichHaptics.cascade(this, count, gap)) {
            return;
        }
        playConstant(HapticFeedbackConstants.CLOCK_TICK, false);
    }

    private android.widget.Magnifier magnifier;

    /** The system's text magnifier over (x, y) of the surface; a negative x puts it away. */
    public void glassMagnify(final int x, final int y) {
        runOnUiThread(() -> {
            if (android.os.Build.VERSION.SDK_INT < 28) {
                return;
            }
            if (x < 0) {
                if (magnifier != null) {
                    magnifier.dismiss();
                }
                return;
            }
            if (magnifier == null) {
                magnifier = new android.widget.Magnifier(mSurfaceView);
            }
            magnifier.show(x, y);
        });
    }

    /** The view's haptic constant, at most one per 90 ms unless {@code always}. */
    private void playConstant(int constant, boolean always) {
        long now = android.os.SystemClock.uptimeMillis();
        if (!always && now - lastGenericHaptic < 90) {
            return;
        }
        lastGenericHaptic = now;
        runOnUiThread(() -> mSurfaceView.performHapticFeedback(constant));
    }

    /** Compositions of vibration primitives, API 30 and later. */
    private static final class RichHaptics {
        private static android.os.Vibrator vibrator;
        private static Boolean rich;
        private static boolean spin;
        private static boolean thud;

        private static android.os.Vibrator vibrator(Context c) {
            if (vibrator == null) {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                    android.os.VibratorManager m = c.getSystemService(android.os.VibratorManager.class);
                    vibrator = m != null ? m.getDefaultVibrator() : null;
                } else {
                    vibrator = (android.os.Vibrator) c.getSystemService(Context.VIBRATOR_SERVICE);
                }
            }
            return vibrator;
        }

        private static boolean supported(android.os.Vibrator v, int... primitives) {
            for (boolean b : v.arePrimitivesSupported(primitives)) {
                if (!b) {
                    return false;
                }
            }
            return true;
        }

        /** The vibrator supports CLICK, TICK, QUICK_RISE and QUICK_FALL. */
        private static boolean rich(Context c) {
            if (rich == null) {
                android.os.Vibrator v = vibrator(c);
                boolean r = v != null && v.hasVibrator() && supported(v,
                        android.os.VibrationEffect.Composition.PRIMITIVE_CLICK,
                        android.os.VibrationEffect.Composition.PRIMITIVE_TICK,
                        android.os.VibrationEffect.Composition.PRIMITIVE_QUICK_RISE,
                        android.os.VibrationEffect.Composition.PRIMITIVE_QUICK_FALL);
                if (r) {
                    spin = supported(v, android.os.VibrationEffect.Composition.PRIMITIVE_SPIN);
                    thud = supported(v, android.os.VibrationEffect.Composition.PRIMITIVE_THUD);
                }
                rich = r;
                Log.i(TAG, "haptics: " + (r ? "rich compositions" : "haptic constants")
                        + (r ? ", spin " + spin + ", thud " + thud : ""));
            }
            return rich;
        }

        static boolean play(Context c, int feel) {
            if (!rich(c)) {
                return false;
            }
            final int click = android.os.VibrationEffect.Composition.PRIMITIVE_CLICK;
            final int tick = android.os.VibrationEffect.Composition.PRIMITIVE_TICK;
            final int rise = android.os.VibrationEffect.Composition.PRIMITIVE_QUICK_RISE;
            final int fall = android.os.VibrationEffect.Composition.PRIMITIVE_QUICK_FALL;
            android.os.VibrationEffect.Composition k = android.os.VibrationEffect.startComposition();
            switch (feel) {
                case 0: k.addPrimitive(click, 0.55f); break;
                case 1: k.addPrimitive(tick, 0.45f); break;
                case 2: k.addPrimitive(tick, 0.8f); break;
                case 3: k.addPrimitive(click, 0.8f).addPrimitive(tick, 0.5f, 40); break;
                case 4: k.addPrimitive(tick, 0.7f); break;
                case 5: k.addPrimitive(click, 0.6f).addPrimitive(click, 1.0f, 70); break;
                case 6: k.addPrimitive(fall, 0.7f).addPrimitive(click, 0.6f, 30).addPrimitive(click, 0.6f, 60); break;
                case 7: k.addPrimitive(rise, 0.55f).addPrimitive(click, 0.7f, 10); break;
                case 8: k.addPrimitive(fall, 0.5f); break;
                case 9:
                    if (spin) {
                        k.addPrimitive(android.os.VibrationEffect.Composition.PRIMITIVE_SPIN, 0.7f)
                                .addPrimitive(click, 0.6f, 40);
                    } else {
                        k.addPrimitive(rise, 0.5f).addPrimitive(fall, 0.5f).addPrimitive(click, 0.6f, 20);
                    }
                    break;
                case 10:
                    if (thud) {
                        k.addPrimitive(android.os.VibrationEffect.Composition.PRIMITIVE_THUD, 0.7f);
                    } else {
                        k.addPrimitive(click, 1.0f);
                    }
                    break;
                default: k.addPrimitive(rise, 0.8f).addPrimitive(click, 1.0f, 20); break;
            }
            vibrate(c, k.compose());
            return true;
        }

        static boolean cascade(Context c, int count, int gap) {
            if (!rich(c) || count <= 0) {
                return false;
            }
            android.os.VibrationEffect.Composition k = android.os.VibrationEffect.startComposition();
            for (int i = 1; i <= count; i++) {
                k.addPrimitive(android.os.VibrationEffect.Composition.PRIMITIVE_TICK,
                        0.35f + 0.4f * i / count, i == 1 ? 0 : gap);
            }
            vibrate(c, k.compose());
            return true;
        }

        /** As touch feedback, so the phone's touch vibration strength applies. */
        private static void vibrate(Context c, android.os.VibrationEffect effect) {
            android.os.Vibrator v = vibrator(c);
            if (Build.VERSION.SDK_INT >= 33) {
                v.vibrate(effect, android.os.VibrationAttributes.createForUsage(
                        android.os.VibrationAttributes.USAGE_TOUCH));
            } else {
                v.vibrate(effect);
            }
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
