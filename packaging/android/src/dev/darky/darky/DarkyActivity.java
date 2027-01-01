package dev.darky.darky;

import android.app.NativeActivity;
import android.content.ClipboardManager;
import android.content.Intent;
import android.content.res.Configuration;
import android.net.ConnectivityManager;
import android.os.Bundle;
import android.os.Looper;
import android.view.KeyEvent;
import android.view.View;

import java.io.IOException;
import java.io.InputStream;
import java.lang.ref.WeakReference;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.Locale;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicLong;
import java.util.concurrent.atomic.AtomicReference;
import java.util.function.LongSupplier;

/** Thin native-activity shell that hosts the Rust app and bridges to the service. */
public class DarkyActivity extends NativeActivity {
    static {
        // NativeActivity loads the library through the framework without
        // registering it with this class loader, so Java -> native callbacks
        // (notification clicks, pick-file results, RUN_COMMAND Intents) need
        // System.loadLibrary to resolve their JNI symbols. Host-side unit
        // tests pass -Ddarky.hostTest=1 to exercise pure Java guards without
        // the Android native library; production builds always load it.
        if (!"1".equals(System.getProperty("darky.hostTest"))) {
            System.loadLibrary("darky_app");
        }
    }

    static final String ACTION_EXIT = "dev.darky.darky.action.EXIT";
    static final String ACTION_NOTIFICATION_CLICK = "dev.darky.darky.action.NOTIFICATION_CLICK";
    static final String ACTION_RUN_COMMAND = "dev.darky.darky.action.RUN_COMMAND";
    static final String EXTRA_NOTIFICATION_ID = "dev.darky.darky.extra.NOTIFICATION_ID";
    static final String EXTRA_INTERNAL_NONCE = "dev.darky.darky.extra.INTERNAL_NONCE";
    static final String EXTRA_COMMAND = "dev.darky.darky.extra.COMMAND";
    static final String EXTRA_TOKEN = "dev.darky.darky.extra.TOKEN";
    static final String POST_NOTIFICATIONS = "android.permission.POST_NOTIFICATIONS";
    static final int MAX_FILE_NAME_BYTES = 255;
    /** Hard cap for a single stream shared into or picked for the guest. */
    static final long MAX_IMPORT_BYTES = 128L * 1024L * 1024L;
    /** Cap for ACTION_SEND text shared into the guest. */
    static final long MAX_SHARE_TEXT_BYTES = 4L * 1024L * 1024L;
    /** Keep a reserve so the guest and app still have room after an import. */
    static final long IMPORT_FREE_SPACE_RESERVE = 16L * 1024L * 1024L;
    static final int IMPORT_OK = 0;
    static final int IMPORT_TOO_LARGE = 1;
    static final int IMPORT_NO_SPACE = 2;
    static final int IMPORT_IO_ERROR = 3;
    static final int REQUEST_NOTIFICATIONS = 5102;
    static final int REQUEST_PICK_FILE = 5103;
    static final String PREFS = "darky";
    static final String PREF_RC_ENABLED = "rc_intent_enabled";
    static final String PREF_RC_TOKEN = "rc_intent_token";
    static final String PREF_BOOT_ENABLED = "boot_enabled";
    private static volatile WeakReference<DarkyActivity> activeInstance =
            new WeakReference<DarkyActivity>(null);
    boolean notificationPermissionRequested;
    volatile boolean nativeTeardownComplete;
    final AtomicBoolean killScheduled = new AtomicBoolean(false);
    final AtomicReference<DarkyShareBridge.PickSession> activePick =
            new AtomicReference<DarkyShareBridge.PickSession>();
    final ExecutorService pickExecutor = Executors.newSingleThreadExecutor();
    final ExecutorService imageClipboardExecutor = Executors.newSingleThreadExecutor();
    final AtomicLong lastAudibleBellMs = new AtomicLong(0L);
    ConnectivityManager connectivityManager;
    ConnectivityManager.NetworkCallback networkCallback;
    ClipboardManager.OnPrimaryClipChangedListener clipboardListener;
    volatile String cachedClipboardText;
    volatile boolean activityResumed;
    volatile boolean windowFocused;
    volatile boolean systemBarsLight;
    private final DarkyImeBridge imeBridge = new DarkyImeBridge(this);
    private final DarkyImeTextModel imeTextModel = new DarkyImeTextModel();

    private native void nativeOnNotificationClicked(String id);
    private native void nativeOnFilePicked(long requestId, String name);
    private native void nativeOnRcIntent(String command);
    private native void nativeOnStorageStateChanged();
    private native void nativeOnForegroundChanged(boolean foreground);
    private native void nativeOnNetworkChanged();
    private native void nativeOnUiModeChanged(int uiMode);
    private native void nativeOnLocaleChanged(String localeTag);
    private native void nativeOnExitRequested();
    private native void nativeOnActivityDestroyed();
    private native void nativeOnSharedFile(String guestPath);
    private native void nativeOnImeCommit(String text);
    private native void nativeOnImePreedit(String text);
    private native void nativeOnImeDelete(int beforeLength, int afterLength);
    private native void nativeOnImeKey(int keyCode, int metaState);
    private native void nativeOnHardwareMods(int metaState);
    private native void nativeOnImeAction(int actionId);
    private native void nativeOnImeState(
            int left,
            int top,
            int right,
            int bottom,
            boolean imeVisible,
            boolean useInsets,
            int screenHeight);
    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        DarkyNotifications.cancelRelaunch(this);
        DarkyNotifications.ensureInternalNonce(this);
        activeInstance = new WeakReference<DarkyActivity>(this);
        Intent intent = getIntent();
        if (intent != null && ACTION_EXIT.equals(intent.getAction())) {
            if (hasValidInternalNonce(intent)) {
                exitSession();
                return;
            }
            intent = null;
        }
        if (intent != null
                && ACTION_NOTIFICATION_CLICK.equals(intent.getAction())
                && !hasValidInternalNonce(intent)) {
            intent = null;
        }
        imeBridge.installImeInputView();
        imeBridge.installImeInsetsTracking();
        DarkyUiBridge.applySystemBarsLight(this);
        requestNotificationPermissionIfNeeded();
        DarkySessionBridge.registerNetworkCallback(this);
        DarkyClipboardBridge.registerClipboardListener(this);
        DarkyAudioBridge.start(getFilesDir());
        handleNotificationIntent(intent);
        DarkySessionBridge.handleRcIntent(this, intent);
        DarkyShareBridge.handleSendIntent(this, intent);
    }

    private static boolean hasValidInternalNonce(Intent intent) {
        return intent != null
                && tokensEqual(
                        DarkyNotifications.INTERNAL_NONCE,
                        intent.getStringExtra(EXTRA_INTERNAL_NONCE));
    }

    void notifyNetworkChanged() {
        try {
            nativeOnNetworkChanged();
        } catch (UnsatisfiedLinkError ignored) {
            // Native library is not loaded yet.
        }
    }

    @Override
    protected void onResume() {
        super.onResume();
        activityResumed = true;
        DarkySessionBridge.reportForegroundState(this, "onResume");
        View decor = imeBridge.imeDecorView();
        if (decor != null) {
            try {
                decor.requestApplyInsets();
            } catch (RuntimeException ignored) {
                // Insets are refreshed on the next layout pass anyway.
            }
        }
        imeBridge.ensureImeViewFocused();
        DarkyClipboardBridge.refreshClipboardCache(this);
        try {
            nativeOnStorageStateChanged();
        } catch (UnsatisfiedLinkError ignored) {
            // Native library is not loaded yet.
        }
    }

    @Override
    protected void onPause() {
        activityResumed = false;
        DarkySessionBridge.reportForegroundState(this, "onPause");
        DarkyClipboardBridge.clearClipboardCache(this);
        super.onPause();
    }

    @Override
    protected void onStop() {
        activityResumed = false;
        DarkySessionBridge.reportForegroundState(this, "onStop");
        DarkyClipboardBridge.clearClipboardCache(this);
        super.onStop();
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        windowFocused = hasFocus;
        DarkySessionBridge.reportForegroundState(this, "onWindowFocusChanged(" + hasFocus + ")");
        if (hasFocus) {
            imeBridge.ensureImeViewFocused();
            DarkyClipboardBridge.refreshClipboardCache(this);
        } else {
            DarkyClipboardBridge.clearClipboardCache(this);
            notifyHardwareMods(0);
        }
    }

    /** Normalize modifier bits for a hardware key event before winit sees it. */
    static int normalizeHardwareMetaState(int keyCode, int action, int metaState) {
        final int shiftMask = 0x1 | 0x40 | 0x80;
        final int altMask = 0x2 | 0x10 | 0x20;
        final int ctrlMask = 0x1000 | 0x2000 | 0x4000;
        final int metaMask = 0x10000 | 0x20000 | 0x40000;
        final int knownMask = shiftMask | altMask | ctrlMask | metaMask;
        int aggregate = 0;
        int left = 0;
        int right = 0;
        int side = 0;
        switch (keyCode) {
            case KeyEvent.KEYCODE_SHIFT_LEFT:
                aggregate = 0x1; left = 0x40; right = 0x80; side = left; break;
            case KeyEvent.KEYCODE_SHIFT_RIGHT:
                aggregate = 0x1; left = 0x40; right = 0x80; side = right; break;
            case KeyEvent.KEYCODE_ALT_LEFT:
                aggregate = 0x2; left = 0x10; right = 0x20; side = left; break;
            case KeyEvent.KEYCODE_ALT_RIGHT:
                aggregate = 0x2; left = 0x10; right = 0x20; side = right; break;
            case KeyEvent.KEYCODE_CTRL_LEFT:
                aggregate = 0x1000; left = 0x2000; right = 0x4000; side = left; break;
            case KeyEvent.KEYCODE_CTRL_RIGHT:
                aggregate = 0x1000; left = 0x2000; right = 0x4000; side = right; break;
            case KeyEvent.KEYCODE_META_LEFT:
                aggregate = 0x10000; left = 0x20000; right = 0x40000; side = left; break;
            case KeyEvent.KEYCODE_META_RIGHT:
                aggregate = 0x10000; left = 0x20000; right = 0x40000; side = right; break;
            default:
                break;
        }
        int normalized = metaState & knownMask;
        if (aggregate != 0) {
            if (action == KeyEvent.ACTION_DOWN) {
                normalized |= aggregate | side;
            } else if (action == KeyEvent.ACTION_UP) {
                int sides = left | right;
                if ((normalized & sides) != 0) {
                    normalized &= ~side;
                    if ((normalized & sides) == 0) {
                        normalized &= ~aggregate;
                    }
                } else {
                    normalized &= ~aggregate;
                }
            }
        }
        return normalized;
    }

    private void notifyHardwareMods(int metaState) {
        try {
            nativeOnHardwareMods(metaState);
        } catch (UnsatisfiedLinkError ignored) {
            // Native library not loaded yet.
        }
    }

    @Override
    public boolean dispatchKeyEvent(KeyEvent event) {
        if (event != null) {
            int normalized = normalizeHardwareMetaState(
                    event.getKeyCode(), event.getAction(), event.getMetaState());
            notifyHardwareMods(normalized);
        }
        return super.dispatchKeyEvent(event);
    }

    @Override
    public void onConfigurationChanged(Configuration newConfig) {
        super.onConfigurationChanged(newConfig);
        int uiMode = newConfig != null ? newConfig.uiMode : 0;
        try {
            nativeOnUiModeChanged(uiMode);
        } catch (UnsatisfiedLinkError ignored) {
            // Native library is not loaded yet.
        }
        if (newConfig != null) {
            try {
                Locale locale = newConfig.getLocales().get(0);
                if (locale != null) {
                    nativeOnLocaleChanged(locale.toLanguageTag());
                }
            } catch (UnsatisfiedLinkError ignored) {
                // Native library is not loaded yet.
            }
        }
    }

    @Override
    public void onRequestPermissionsResult(
            int requestCode, String[] permissions, int[] grantResults) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults);
        try {
            nativeOnStorageStateChanged();
        } catch (UnsatisfiedLinkError ignored) {
            // Native library is not loaded yet.
        }
    }

    @Override
    protected void onDestroy() {
        activityResumed = false;
        windowFocused = false;
        DarkyClipboardBridge.clearClipboardCache(this);
        DarkySessionBridge.reportForegroundState(this, "onDestroy");
        try {
            // Let the Rust event loop flush state and exit before the native
            // Activity teardown waits for android_main() to return.
            nativeOnActivityDestroyed();
        } catch (UnsatisfiedLinkError ignored) {
            // Native library is not loaded yet.
        }
        DarkyActivity active = activeInstance.get();
        if (active == this) {
            activeInstance = new WeakReference<DarkyActivity>(null);
        }
        if (networkCallback != null && connectivityManager != null) {
            try {
                connectivityManager.unregisterNetworkCallback(networkCallback);
            } catch (RuntimeException ignored) {
                // Callback was already unregistered by the framework.
            }
            networkCallback = null;
        }
        DarkyClipboardBridge.unregisterListener(this);
        pickExecutor.shutdown();
        imageClipboardExecutor.shutdown();
        boolean changingConfigurations = isChangingConfigurations();
        super.onDestroy();
        if (!changingConfigurations) {
            // winit cannot recreate its EventLoop in the same process. Ask the
            // native loop to save/teardown, remove the session notification and
            // terminate only after teardown completes (or the timeout fires).
            DarkyNotifications.cancelSession(this);
            stopService(new Intent(this, DarkyService.class));
            DarkySessionBridge.scheduleProcessKillAfterTeardown(this);
        }
    }

    /**
     * Called from Rust when an Activity was recreated in a process whose winit
     * EventLoop cannot be reused. Schedules a fresh-process launch through the
     * system AlarmManager and terminates this process.
     */
    public void relaunchFreshProcess() {
        DarkySessionBridge.relaunchFreshProcess(this);
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        DarkyNotifications.ensureInternalNonce(this);
        if (intent != null && ACTION_EXIT.equals(intent.getAction())) {
            if (hasValidInternalNonce(intent)) {
                exitSession();
            }
            return;
        }
        if (intent != null
                && ACTION_NOTIFICATION_CLICK.equals(intent.getAction())
                && !hasValidInternalNonce(intent)) {
            return;
        }
        handleNotificationIntent(intent);
        DarkySessionBridge.handleRcIntent(this, intent);
        DarkyShareBridge.handleSendIntent(this, intent);
    }

    private void handleNotificationIntent(Intent intent) {
        if (intent == null
                || !ACTION_NOTIFICATION_CLICK.equals(intent.getAction())
                || !hasValidInternalNonce(intent)) {
            return;
        }
        String id = intent.getStringExtra(EXTRA_NOTIFICATION_ID);
        if (id == null || id.isEmpty()) {
            return;
        }
        intent.removeExtra(EXTRA_NOTIFICATION_ID);
        try {
            nativeOnNotificationClicked(id);
        } catch (UnsatisfiedLinkError ignored) {
            // Native library is not loaded yet; nothing to focus.
        }
    }

    static boolean tokensEqual(String expected, String provided) {
        if (expected == null || provided == null) {
            return false;
        }
        return MessageDigest.isEqual(
                expected.getBytes(StandardCharsets.UTF_8),
                provided.getBytes(StandardCharsets.UTF_8));
    }

    static boolean deliverToActiveInstance(final String command) {
        DarkyActivity activity = activeInstance.get();
        if (activity == null) {
            return false;
        }
        activity.runOnUiThread(new Runnable() {
            @Override
            public void run() {
                activity.deliverRcCommand(command);
            }
        });
        return true;
    }

    void deliverRcCommand(String command) {
        try {
            nativeOnRcIntent(command);
        } catch (UnsatisfiedLinkError ignored) {
            // Native library is not loaded yet.
        }
    }

    static String sanitizeFileName(String input) {
        if (input == null) {
            return "picked-file";
        }
        int slash = Math.max(input.lastIndexOf('/'), input.lastIndexOf('\\'));
        if (slash >= 0) {
            input = input.substring(slash + 1);
        }
        StringBuilder out = new StringBuilder();
        for (int i = 0; i < input.length(); i++) {
            char c = input.charAt(i);
            if (c < 32 || c == ':' || c == '*' || c == '?' || c == '"'
                    || c == '<' || c == '>' || c == '|' || c == '/' || c == '\\') {
                out.append('_');
            } else {
                out.append(c);
            }
        }
        String cleaned = out.toString().trim();
        while (cleaned.startsWith(".") || cleaned.startsWith("-")) {
            cleaned = cleaned.substring(1);
        }
        String bounded = DarkyShareBridge.clampFileNameBytes(cleaned, MAX_FILE_NAME_BYTES);
        return bounded.isEmpty() ? "picked-file" : bounded;
    }

    /**
     * Copy a stream with a hard byte cap and a free-space reserve check.
     * Returns one of IMPORT_OK, IMPORT_TOO_LARGE, IMPORT_NO_SPACE or
     * IMPORT_IO_ERROR. Kept static so host tests can exercise it directly.
     */
    static int copyWithLimit(
            InputStream in,
            java.io.OutputStream out,
            long maxBytes,
            LongSupplier usableSpace) {
        if (in == null || out == null || maxBytes <= 0L) {
            return IMPORT_IO_ERROR;
        }
        byte[] buffer = new byte[65536];
        long total = 0L;
        try {
            while (true) {
                int read = in.read(buffer);
                if (read < 0) {
                    break;
                }
                if (read == 0) {
                    continue;
                }
                if (total > maxBytes - (long) read) {
                    return IMPORT_TOO_LARGE;
                }
                if (usableSpace != null) {
                    long available = usableSpace.getAsLong();
                    if (available >= 0L
                            && available < IMPORT_FREE_SPACE_RESERVE + (long) read) {
                        return IMPORT_NO_SPACE;
                    }
                }
                out.write(buffer, 0, read);
                total += (long) read;
            }
            out.flush();
            return IMPORT_OK;
        } catch (IOException | RuntimeException err) {
            return IMPORT_IO_ERROR;
        }
    }

    void notifySharedFile(String guestPath) {
        try {
            nativeOnSharedFile(guestPath);
        } catch (UnsatisfiedLinkError ignored) {
            // Native library is not loaded yet.
        }
    }

    void notifyPickResult(long requestId, String name) {
        try {
            nativeOnFilePicked(requestId, name);
        } catch (UnsatisfiedLinkError ignored) {
            // Native library not loaded.
        }
    }

    /** Called from Rust through JNI to read the start-on-boot preference. */
    public boolean isBootEnabled() {
        return DarkySystemBridge.isBootEnabled(this);
    }

    /** Called from Rust through JNI to toggle start-on-boot. */
    public void setBootEnabled(boolean enabled) {
        DarkySystemBridge.setBootEnabled(this, enabled);
    }

    /** Called from Rust through JNI to open battery optimization settings. */
    public void openBatteryOptimizationSettings() {
        DarkySystemBridge.openBatteryOptimizationSettings(this);
    }

    /** Called from Rust/helper to diagnose process and battery restrictions. */
    public String diagnosticsReport() {
        return DarkySystemBridge.diagnosticsReport(this);
    }

    /** Called from Rust through JNI. */
    public void startSessionService() {
        DarkySystemBridge.startSessionService(this);
    }

    /** Called from Rust through JNI. */
    public void stopSessionService() {
        DarkySystemBridge.stopSessionService(this);
    }

    /** Called from Rust through JNI. */
    public void setSessionWakeLock(boolean enable) {
        DarkySystemBridge.setSessionWakeLock(this, enable);
    }

    /** Called from Rust through JNI for OSC 9 / 99 / 777 notifications. */
    public void postSessionNotification(String title, String body) {
        DarkySessionBridge.postSessionNotification(this, title, body);
    }

    /** Called from Rust through JNI for full Kitty OSC 99 notifications. */
    public void postSessionNotificationRich(
            String title, String body, String notificationId, int urgency) {
        DarkySessionBridge.postSessionNotificationRich(
                this, title, body, notificationId, urgency);
    }

    /** Called from Rust through JNI for helper `toast` commands. */
    public void showToast(final String text) {
        DarkySessionBridge.showToast(this, text);
    }

    /** Called from Rust through JNI for helper `notification` commands. */
    public void postNotification(String id, String title, String body, int urgency) {
        DarkySessionBridge.postNotification(this, id, title, body, urgency);
    }

    /** Called from Rust through JNI for helper `notification-cancel`. */
    public void cancelNotification(String id) {
        DarkySessionBridge.cancelNotification(this, id);
    }

    /** Called from Rust through JNI for helper `battery-status`. */
    public String batteryStatus() {
        return DarkySystemBridge.batteryStatus(this);
    }

    /** Called from Rust through JNI for helper `network-info`. */
    public String networkInfo() {
        return DarkySystemBridge.networkInfo(this);
    }

    /** Called from Rust through JNI for helper `media-scan`. */
    public boolean mediaScan(String path) {
        return DarkySystemBridge.mediaScan(this, path);
    }

    /** Called from Rust through JNI for helper `dialog`. */
    public void showDialog(final String title, final String message) {
        DarkyUiBridge.showDialog(this, title, message);
    }

    /** Called from Rust through JNI for the remote-control vibrate command. */
    public void vibrate(long ms) {
        DarkyUiBridge.vibrate(this, ms);
    }

    /** Called from Rust through JNI for terminal bell (1 = haptic, 2 = audible). */
    public void triggerBell(int mode) {
        DarkyUiBridge.triggerBell(this, mode);
    }

    /** Called from Rust through JNI for OSC 22 pointer shapes. */
    public void setPointerIcon(final int icon) {
        DarkyUiBridge.setPointerIcon(this, icon);
    }

    /** Called from Rust through JNI when the resolved light/dark theme changes. */
    public void setSystemBarsLight(final boolean light) {
        DarkyUiBridge.setSystemBarsLight(this, light);
    }

    /**
     * Called from Rust through JNI for XTWINOPS 10t fullscreen. Uses
     * WindowInsetsController on API 30+ and legacy system UI flags otherwise.
     */
    public void setImmersiveFullscreen(final boolean enabled) {
        DarkyUiBridge.setImmersiveFullscreen(this, enabled);
    }

    /**
     * Called from Rust through JNI to focus the IME view and show the IME.
     * Posting to the UI thread keeps native callers from ever blocking on the
     * Android main looper during lifecycle handshakes.
     */
    public void showIme() {
        imeBridge.showIme();
    }

    /** Called from Rust through JNI to discard any active IME composing text. */
    public void resetImeInput() {
        imeBridge.resetImeInput();
    }

    DarkyImeTextModel imeTextModel() {
        return imeTextModel;
    }

    int imeContextLength() {
        DarkyImeTextModel model = imeTextModel;
        return model != null ? model.length(null) : 0;
    }

    void clearOtherImeComposing(DarkyInputConnectionBase keep) {
        DarkyImeBridge bridge = imeBridge;
        if (bridge != null) {
            bridge.clearOtherImeComposing(keep);
        }
    }

    /** Called from Rust through JNI to hide the soft keyboard. */
    public void hideIme() {
        imeBridge.hideIme();
    }

    /** Called from Rust through JNI to share plain text via ACTION_SEND. */
    public void shareText(final String text) {
        DarkyShareBridge.shareText(this, text);
    }

    /** Called from Rust through JNI to share a file copied into cache/shared. */
    public void shareFile(final String name) {
        DarkyShareBridge.shareFile(this, name);
    }

    /** Called from Rust through JNI to pick a file via ACTION_OPEN_DOCUMENT. */
    public void pickFile(final String destinationDir, final long requestId) {
        DarkyShareBridge.pickFile(this, destinationDir, requestId);
    }

    /** Called from Rust through JNI when a picker request timed out. */
    public void cancelPick(final long requestId) {
        DarkyShareBridge.cancelPick(this, requestId);
    }

    /** Called from Rust through JNI to display the Intent bridge state. */
    public boolean isRcIntentEnabled() {
        return DarkySessionBridge.isRcIntentEnabled(this);
    }

    /** Called from Rust through JNI to display the current Intent bridge token. */
    public String getRcIntentToken() {
        return DarkySessionBridge.getRcIntentToken(this);
    }

    /** Called from Rust through JNI to opt the RUN_COMMAND bridge in or out. */
    public void configureRcIntent(boolean enabled, String token) {
        DarkySessionBridge.configureRcIntent(this, enabled, token);
    }

    /** Called from Rust through JNI. Queues a plain-text clipboard write. */
    public void clipboardStoreText(final String text) {
        DarkyClipboardBridge.clipboardStoreText(this, text);
    }

    /** Called from Rust through JNI. Returns the last UI-thread clipboard snapshot. */
    public String clipboardLoadText() {
        return DarkyClipboardBridge.clipboardLoadText(this);
    }

    /** Called from Rust through JNI for Kitty OSC 5522 image/png writes. */
    public void clipboardStoreImage(final byte[] png) {
        DarkyClipboardBridge.clipboardStoreImage(this, png);
    }

    /** Called from Rust through JNI (on the Java main thread). */
    public void requestNotificationPermissionIfNeeded() {
        DarkySessionBridge.requestNotificationPermissionIfNeeded(this);
    }

    /** Called from Rust through JNI when the user taps "Allow notifications". */
    public void requestNotificationPermission() {
        DarkySessionBridge.requestNotificationPermission(this);
    }

    void notifyImeState(
            int left,
            int top,
            int right,
            int bottom,
            boolean imeVisible,
            boolean useInsets,
            int screenHeight) {
        try {
            nativeOnImeState(
                    left, top, right, bottom, imeVisible, useInsets, screenHeight);
        } catch (UnsatisfiedLinkError ignored) {
            // Native library not loaded.
        }
    }

    void notifyImeCommit(String text) {
        try {
            nativeOnImeCommit(text);
        } catch (UnsatisfiedLinkError ignored) {
            // Native library not loaded.
        }
    }

    void notifyImePreedit(String text) {
        try {
            nativeOnImePreedit(text);
        } catch (UnsatisfiedLinkError ignored) {
            // Native library not loaded.
        }
    }

    void notifyImeDelete(int beforeLength, int afterLength) {
        try {
            nativeOnImeDelete(beforeLength, afterLength);
        } catch (UnsatisfiedLinkError ignored) {
            // Native library not loaded.
        }
    }

    void notifyImeKey(int keyCode, int metaState) {
        try {
            nativeOnImeKey(keyCode, metaState);
        } catch (UnsatisfiedLinkError ignored) {
            // Native library not loaded.
        }
    }

    void notifyImeAction(int actionId) {
        try {
            nativeOnImeAction(actionId);
        } catch (UnsatisfiedLinkError ignored) {
            // Native library not loaded.
        }
    }

    static DarkyInputConnectionBase newInputConnection(
            DarkyActivity activity, View targetView) {
        return new DarkyInputConnection(activity, targetView);
    }

    /**
     * Retains the historical nested class name and static helpers used by
     * host-side tests; the implementation lives in DarkyInputConnectionBase.
     */
    private static final class DarkyInputConnection extends DarkyInputConnectionBase {
        DarkyInputConnection(DarkyActivity activity, View targetView) {
            super(activity, targetView);
        }

        static long confirmActionDelayMs(long nowUptimeMs, long lastCommitUptimeMs) {
            return DarkyInputConnectionBase.confirmActionDelayMs(
                    nowUptimeMs, lastCommitUptimeMs);
        }

        static int utf16CharsToTrailingCodePoints(CharSequence text, int utf16Count) {
            return DarkyInputConnectionBase.utf16CharsToTrailingCodePoints(
                    text, utf16Count);
        }
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        DarkyShareBridge.onActivityResult(this, requestCode, resultCode, data);
    }

    /**
     * Called from Rust after the event loop flushed state, closed PTYs and
     * finished native teardown. exitSession waits for this before killing the
     * process instead of using a fixed short timer.
     */
    public void onNativeTeardownComplete() {
        nativeTeardownComplete = true;
    }

    /** Called from Rust through JNI when the last tab is closed. */
    public void requestExitSession() {
        if (Looper.myLooper() != Looper.getMainLooper()) {
            runOnUiThread(new Runnable() {
                @Override
                public void run() {
                    requestExitSession();
                }
            });
            return;
        }
        exitSession();
    }

    private void exitSession() {
        DarkyNotifications.cancelSession(this);
        boolean notified = false;
        try {
            nativeOnExitRequested();
            notified = true;
        } catch (UnsatisfiedLinkError ignored) {
            // Native library not loaded; stop the service and kill directly.
        }
        stopService(new Intent(this, DarkyService.class));
        finishAndRemoveTask();
        if (!notified) {
            android.os.Process.killProcess(android.os.Process.myPid());
            return;
        }
        // Wait for Rust's teardown acknowledgment (state saved, PTYs closed)
        // before terminating; keep a conservative timeout as a last resort if
        // the event loop is no longer running.
        DarkySessionBridge.scheduleProcessKillAfterTeardown(this);
    }

    void dispatchForegroundChanged(boolean foreground) {
        nativeOnForegroundChanged(foreground);
    }

}
