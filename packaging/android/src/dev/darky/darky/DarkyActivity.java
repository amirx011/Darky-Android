package dev.darky.darky;

import android.app.ActivityManager;
import android.app.AlarmManager;
import android.app.ApplicationExitInfo;
import android.app.NativeActivity;
import android.app.PendingIntent;
import android.content.ClipData;
import android.content.Context;
import android.content.ClipboardManager;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.database.Cursor;
import android.graphics.Rect;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.NetworkRequest;
import android.net.Uri;
import android.os.BatteryManager;
import android.os.Build;
import android.os.Bundle;
import android.os.Looper;
import android.os.PowerManager;
import android.os.SystemClock;
import android.provider.OpenableColumns;
import android.provider.Settings;
import android.text.InputType;
import android.util.DisplayMetrics;
import android.util.Log;
import android.view.Gravity;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.PointerIcon;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewTreeObserver;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsAnimation;
import android.view.WindowInsetsController;
import android.view.WindowManager;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.CompletionInfo;
import android.view.inputmethod.CorrectionInfo;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.ExtractedText;
import android.view.inputmethod.ExtractedTextRequest;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;
import android.widget.FrameLayout;
import android.widget.Toast;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.lang.ref.WeakReference;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.nio.file.StandardCopyOption;
import java.security.MessageDigest;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicLong;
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
    private static final String POST_NOTIFICATIONS = "android.permission.POST_NOTIFICATIONS";
    private static final int MAX_FILE_NAME_BYTES = 255;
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
    private static final int REQUEST_NOTIFICATIONS = 5102;
    private static final int REQUEST_PICK_FILE = 5103;
    static final String PREFS = "darky";
    static final String PREF_RC_ENABLED = "rc_intent_enabled";
    static final String PREF_RC_TOKEN = "rc_intent_token";
    static final String PREF_BOOT_ENABLED = "boot_enabled";
    private static volatile WeakReference<DarkyActivity> activeInstance =
            new WeakReference<DarkyActivity>(null);
    private boolean notificationPermissionRequested;
    private volatile String pickDestinationDir;
    private volatile boolean nativeTeardownComplete;
    private final AtomicBoolean killScheduled = new AtomicBoolean(false);
    private final AtomicBoolean pickerActive = new AtomicBoolean(false);
    private final ExecutorService pickExecutor = Executors.newSingleThreadExecutor();
    private final AtomicLong lastAudibleBellMs = new AtomicLong(0L);
    private ConnectivityManager connectivityManager;
    private ConnectivityManager.NetworkCallback networkCallback;
    private ClipboardManager.OnPrimaryClipChangedListener clipboardListener;
    private volatile String cachedClipboardText;
    private volatile boolean activityResumed;
    private volatile boolean windowFocused;
    private volatile boolean systemBarsLight;
    private DarkyImeView imeView;
    /**
     * Every InputConnection handed to the IME, weakly held. Some IMEs keep
     * calling an older connection until restartInput() completes, so resetting
     * only the newest one leaves stale composing text that gets committed as a
     * duplicate (and with a latched Ctrl, as stray control bytes).
     */
    private final List<WeakReference<DarkyInputConnection>> inputConnections =
            new ArrayList<WeakReference<DarkyInputConnection>>();

    private native void nativeOnNotificationClicked(String id);
    private native void nativeOnFilePicked(String name);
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
        installImeInputView();
        installImeInsetsTracking();
        applySystemBarsLight();
        requestNotificationPermissionIfNeeded();
        registerNetworkCallback();
        registerClipboardListener();
        handleNotificationIntent(intent);
        handleRcIntent(intent);
        handleSendIntent(intent);
    }

    private static boolean hasValidInternalNonce(Intent intent) {
        return intent != null
                && tokensEqual(
                        DarkyNotifications.INTERNAL_NONCE,
                        intent.getStringExtra(EXTRA_INTERNAL_NONCE));
    }

    private void registerNetworkCallback() {
        if (networkCallback != null) {
            return;
        }
        try {
            connectivityManager =
                    (ConnectivityManager) getSystemService(CONNECTIVITY_SERVICE);
            if (connectivityManager == null) {
                return;
            }
            networkCallback = new ConnectivityManager.NetworkCallback() {
                @Override
                public void onAvailable(Network network) {
                    notifyNetworkChanged();
                }

                @Override
                public void onLost(Network network) {
                    notifyNetworkChanged();
                }

                @Override
                public void onCapabilitiesChanged(
                        Network network, NetworkCapabilities capabilities) {
                    notifyNetworkChanged();
                }

                @Override
                public void onLinkPropertiesChanged(
                        Network network, android.net.LinkProperties linkProperties) {
                    notifyNetworkChanged();
                }
            };
            NetworkRequest request = new NetworkRequest.Builder()
                    .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
                    .build();
            connectivityManager.registerNetworkCallback(request, networkCallback);
        } catch (RuntimeException ignored) {
            networkCallback = null;
        }
    }

    private void notifyNetworkChanged() {
        try {
            nativeOnNetworkChanged();
        } catch (UnsatisfiedLinkError ignored) {
            // Native library is not loaded yet.
        }
    }

    private void reportForegroundState(String reason) {
        boolean foreground = activityResumed && windowFocused;
        Window window = getWindow();
        View decor = window != null ? window.peekDecorView() : null;
        boolean decorFocused = decor != null && decor.isFocused();
        boolean decorHasWindowFocus = decor != null && decor.hasWindowFocus();
        Log.i(
                "DarkyActivity",
                reason
                        + ": resumed="
                        + activityResumed
                        + " windowFocused="
                        + windowFocused
                        + " hasWindowFocus="
                        + hasWindowFocus()
                        + " decorFocused="
                        + decorFocused
                        + " decorHasWindowFocus="
                        + decorHasWindowFocus
                        + " foreground="
                        + foreground);
        try {
            nativeOnForegroundChanged(foreground);
        } catch (UnsatisfiedLinkError err) {
            Log.w("DarkyActivity", "nativeOnForegroundChanged unavailable during " + reason, err);
        }
    }

    private void clearClipboardCache() {
        cachedClipboardText = null;
    }

    @Override
    protected void onResume() {
        super.onResume();
        activityResumed = true;
        reportForegroundState("onResume");
        View decor = imeDecorView();
        if (decor != null) {
            try {
                decor.requestApplyInsets();
            } catch (RuntimeException ignored) {
                // Insets are refreshed on the next layout pass anyway.
            }
        }
        ensureImeViewFocused();
        refreshClipboardCache();
        try {
            nativeOnStorageStateChanged();
        } catch (UnsatisfiedLinkError ignored) {
            // Native library is not loaded yet.
        }
    }

    @Override
    protected void onPause() {
        activityResumed = false;
        reportForegroundState("onPause");
        clearClipboardCache();
        super.onPause();
    }

    @Override
    protected void onStop() {
        activityResumed = false;
        reportForegroundState("onStop");
        clearClipboardCache();
        super.onStop();
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        windowFocused = hasFocus;
        reportForegroundState("onWindowFocusChanged(" + hasFocus + ")");
        if (hasFocus) {
            ensureImeViewFocused();
            refreshClipboardCache();
        } else {
            clearClipboardCache();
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
        int mask = 0;
        switch (keyCode) {
            case KeyEvent.KEYCODE_SHIFT_LEFT:
            case KeyEvent.KEYCODE_SHIFT_RIGHT:
                mask = shiftMask;
                break;
            case KeyEvent.KEYCODE_ALT_LEFT:
            case KeyEvent.KEYCODE_ALT_RIGHT:
                mask = altMask;
                break;
            case KeyEvent.KEYCODE_CTRL_LEFT:
            case KeyEvent.KEYCODE_CTRL_RIGHT:
                mask = ctrlMask;
                break;
            case KeyEvent.KEYCODE_META_LEFT:
            case KeyEvent.KEYCODE_META_RIGHT:
                mask = metaMask;
                break;
            default:
                break;
        }
        int normalized = metaState & knownMask;
        if (mask != 0) {
            if (action == KeyEvent.ACTION_UP) {
                normalized &= ~mask;
            } else if (action == KeyEvent.ACTION_DOWN) {
                normalized |= mask;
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
        clearClipboardCache();
        reportForegroundState("onDestroy");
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
        if (clipboardListener != null) {
            try {
                ClipboardManager manager = clipboardManager();
                if (manager != null) {
                    manager.removePrimaryClipChangedListener(clipboardListener);
                }
            } catch (RuntimeException ignored) {
                // Callback was already unregistered by the framework.
            }
            clipboardListener = null;
        }
        pickExecutor.shutdown();
        boolean changingConfigurations = isChangingConfigurations();
        super.onDestroy();
        if (!changingConfigurations) {
            // winit cannot recreate its EventLoop in the same process. Ask the
            // native loop to save/teardown, remove the session notification and
            // terminate only after teardown completes (or the timeout fires).
            DarkyNotifications.cancelSession(this);
            stopService(new Intent(this, DarkyService.class));
            scheduleProcessKillAfterTeardown();
        }
    }

    /** Wait for Rust teardown before terminating; bounded by a timeout. */
    private void scheduleProcessKillAfterTeardown() {
        if (!killScheduled.compareAndSet(false, true)) {
            return;
        }
        final android.os.Handler handler =
                new android.os.Handler(Looper.getMainLooper());
        final long deadline = SystemClock.elapsedRealtime() + 5000L;
        handler.post(new Runnable() {
            @Override
            public void run() {
                if (nativeTeardownComplete
                        || SystemClock.elapsedRealtime() >= deadline) {
                    android.os.Process.killProcess(
                            android.os.Process.myPid());
                } else {
                    handler.postDelayed(this, 25L);
                }
            }
        });
    }

    /**
     * Called from Rust when an Activity was recreated in a process whose winit
     * EventLoop cannot be reused. Schedules a fresh-process launch through the
     * system AlarmManager and terminates this process.
     */
    public void relaunchFreshProcess() {
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                Intent intent = new Intent(DarkyActivity.this, DarkyActivity.class);
                intent.setAction(Intent.ACTION_MAIN);
                intent.addCategory(Intent.CATEGORY_LAUNCHER);
                intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK
                        | Intent.FLAG_ACTIVITY_CLEAR_TASK);
                // Dedicated request code outside the notification ranges (0-3,
                // 3000 + hash & 0x0fff) to avoid PendingIntent collisions with
                // DarkyNotifications.
                PendingIntent restart = PendingIntent.getActivity(
                        DarkyActivity.this,
                        9001,
                        intent,
                        PendingIntent.FLAG_UPDATE_CURRENT
                                | PendingIntent.FLAG_IMMUTABLE);
                AlarmManager alarms =
                        (AlarmManager) getSystemService(ALARM_SERVICE);
                if (alarms != null) {
                    alarms.set(
                            AlarmManager.ELAPSED_REALTIME,
                            SystemClock.elapsedRealtime() + 500L,
                            restart);
                }
                stopService(new Intent(DarkyActivity.this, DarkyService.class));
                finishAndRemoveTask();
                new android.os.Handler(Looper.getMainLooper()).postDelayed(
                        new Runnable() {
                            @Override
                            public void run() {
                                android.os.Process.killProcess(
                                        android.os.Process.myPid());
                            }
                        },
                        300L);
            }
        });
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
        handleRcIntent(intent);
        handleSendIntent(intent);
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

    private void deliverRcCommand(String command) {
        try {
            nativeOnRcIntent(command);
        } catch (UnsatisfiedLinkError ignored) {
            // Native library is not loaded yet.
        }
    }

    private void handleRcIntent(Intent intent) {
        if (intent == null || !ACTION_RUN_COMMAND.equals(intent.getAction())) {
            return;
        }
        String command = intent.getStringExtra(EXTRA_COMMAND);
        if (command == null) {
            command = intent.getStringExtra("command");
        }
        String token = intent.getStringExtra(EXTRA_TOKEN);
        if (token == null) {
            token = intent.getStringExtra("token");
        }
        intent.removeExtra(EXTRA_COMMAND);
        intent.removeExtra(EXTRA_TOKEN);
        if (command == null || command.trim().isEmpty()) {
            return;
        }
        SharedPreferences prefs = getSharedPreferences(PREFS, MODE_PRIVATE);
        if (!prefs.getBoolean(PREF_RC_ENABLED, false)) {
            return;
        }
        String expected = prefs.getString(PREF_RC_TOKEN, "");
        if (expected == null || expected.isEmpty() || !tokensEqual(expected, token)) {
            return;
        }
        try {
            nativeOnRcIntent(command);
        } catch (UnsatisfiedLinkError ignored) {
            // Native library is not loaded yet.
        }
    }

    private static boolean fileEntryExists(File file) {
        return file.exists()
                || Files.exists(file.toPath(), LinkOption.NOFOLLOW_LINKS);
    }

    /** Clamp a filename to at most {@code maxBytes} UTF-8 bytes without splitting code points. */
    private static String clampFileNameBytes(String name, int maxBytes) {
        if (name == null || name.isEmpty() || maxBytes <= 0) {
            return "";
        }
        if (name.getBytes(StandardCharsets.UTF_8).length <= maxBytes) {
            return name;
        }
        StringBuilder out = new StringBuilder();
        int used = 0;
        for (int i = 0; i < name.length(); ) {
            int cp = name.codePointAt(i);
            int chars = Character.charCount(cp);
            String part = name.substring(i, i + chars);
            int bytes = part.getBytes(StandardCharsets.UTF_8).length;
            if (used + bytes > maxBytes) {
                break;
            }
            out.append(part);
            used += bytes;
            i += chars;
        }
        return out.toString();
    }

    /**
     * Atomically reserve a fresh destination file. createNewFile() uses
     * O_CREAT|O_EXCL, so concurrent imports cannot both select the same name.
     */
    private static File createUniqueFile(File dir, String baseName) throws IOException {
        String safe = clampFileNameBytes(baseName, MAX_FILE_NAME_BYTES);
        if (safe.isEmpty()) {
            safe = "file";
        }
        for (int counter = 0; counter < 100000; counter++) {
            String candidate;
            if (counter == 0) {
                candidate = safe;
            } else {
                String prefix = counter + "-";
                int budget = MAX_FILE_NAME_BYTES
                        - prefix.getBytes(StandardCharsets.UTF_8).length;
                String suffix = clampFileNameBytes(safe, budget);
                if (suffix.isEmpty()) {
                    suffix = "file";
                }
                candidate = prefix + suffix;
            }
            File target = new File(dir, candidate);
            if (fileEntryExists(target)) {
                continue;
            }
            try {
                if (target.createNewFile()) {
                    return target;
                }
            } catch (IOException err) {
                if (fileEntryExists(target)) {
                    continue;
                }
                throw err;
            }
        }
        throw new IOException("no free filename");
    }

    private static boolean moveIntoPlace(File temp, File target) {
        try {
            Files.move(
                    temp.toPath(),
                    target.toPath(),
                    StandardCopyOption.REPLACE_EXISTING);
            return true;
        } catch (IOException | RuntimeException err) {
            temp.delete();
            target.delete();
            return false;
        }
    }

    private static File guestDownloadsDir(Context context) {
        File home = new File(context.getFilesDir(), "home");
        File dir = new File(home, "Downloads");
        if (!dir.isDirectory() && !dir.mkdirs()) {
            return null;
        }
        return dir;
    }

    private void notifySharedFile(String guestPath) {
        try {
            nativeOnSharedFile(guestPath);
        } catch (UnsatisfiedLinkError ignored) {
            // Native library is not loaded yet.
        }
    }

    private void handleSendIntent(Intent intent) {
        if (intent == null || !Intent.ACTION_SEND.equals(intent.getAction())) {
            return;
        }
        Uri stream = null;
        ClipData clip = intent.getClipData();
        if (clip != null && clip.getItemCount() > 0) {
            ClipData.Item item = clip.getItemAt(0);
            if (item != null) {
                stream = item.getUri();
            }
        }
        if (stream == null) {
            Object extra = intent.getParcelableExtra(Intent.EXTRA_STREAM);
            if (extra instanceof Uri) {
                stream = (Uri) extra;
            }
        }
        final CharSequence text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT);
        final String type = intent.getType();
        // Consume the payload so a configuration change or relaunch does not
        // import the same share twice.
        intent.removeExtra(Intent.EXTRA_STREAM);
        intent.removeExtra(Intent.EXTRA_TEXT);
        intent.setClipData(null);
        if (stream != null) {
            final Uri uri = stream;
            final Context appContext = getApplicationContext();
            try {
                pickExecutor.execute(new Runnable() {
                    @Override
                    public void run() {
                        saveSharedUri(appContext, uri);
                    }
                });
            } catch (RuntimeException ignored) {
                // Executor is shutting down with the process.
            }
        } else if (text != null && (type == null || type.startsWith("text/"))) {
            final String content = text.toString();
            final Context appContext = getApplicationContext();
            try {
                pickExecutor.execute(new Runnable() {
                    @Override
                    public void run() {
                        saveSharedText(appContext, content);
                    }
                });
            } catch (RuntimeException ignored) {
                // Executor is shutting down with the process.
            }
        }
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

    private void showImportError(final int code) {
        final int message;
        if (code == IMPORT_TOO_LARGE) {
            message = R.string.import_too_large;
        } else if (code == IMPORT_NO_SPACE) {
            message = R.string.import_no_space;
        } else {
            message = R.string.import_failed;
        }
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                try {
                    Toast.makeText(
                            getApplicationContext(),
                            getString(message),
                            Toast.LENGTH_LONG).show();
                } catch (RuntimeException ignored) {
                    // Toast can fail while the activity is finishing.
                }
            }
        });
    }

    private void saveSharedUri(Context context, Uri uri) {
        File dir = guestDownloadsDir(context);
        if (dir == null) {
            showImportError(IMPORT_IO_ERROR);
            return;
        }
        Context appContext = context.getApplicationContext();
        String baseName = displayNameFor(appContext, uri);
        File temp = new File(dir, ".darky-share-" + System.nanoTime() + ".part");
        try (InputStream in = appContext.getContentResolver().openInputStream(uri);
                FileOutputStream out = new FileOutputStream(temp)) {
            if (in == null) {
                throw new IOException("input stream unavailable");
            }
            LongSupplier usableSpace = new LongSupplier() {
                @Override
                public long getAsLong() {
                    return dir.getUsableSpace();
                }
            };
            int status = copyWithLimit(in, out, MAX_IMPORT_BYTES, usableSpace);
            if (status != IMPORT_OK) {
                out.close();
                temp.delete();
                showImportError(status);
                return;
            }
            out.getFD().sync();
        } catch (IOException | RuntimeException err) {
            temp.delete();
            showImportError(IMPORT_IO_ERROR);
            return;
        }
        File target;
        try {
            target = createUniqueFile(dir, baseName);
        } catch (IOException | RuntimeException err) {
            temp.delete();
            showImportError(IMPORT_IO_ERROR);
            return;
        }
        if (!moveIntoPlace(temp, target)) {
            showImportError(IMPORT_IO_ERROR);
            return;
        }
        notifySharedFile("/root/Downloads/" + target.getName());
    }

    private void saveSharedText(Context context, String text) {
        File dir = guestDownloadsDir(context);
        if (dir == null) {
            showImportError(IMPORT_IO_ERROR);
            return;
        }
        final byte[] bytes = text.getBytes(StandardCharsets.UTF_8);
        if (bytes.length > MAX_SHARE_TEXT_BYTES) {
            showImportError(IMPORT_TOO_LARGE);
            return;
        }
        if (dir.getUsableSpace() >= 0L
                && dir.getUsableSpace() < IMPORT_FREE_SPACE_RESERVE + bytes.length) {
            showImportError(IMPORT_NO_SPACE);
            return;
        }
        File temp = new File(dir, ".darky-share-text-" + System.nanoTime() + ".part");
        try (FileOutputStream out = new FileOutputStream(temp)) {
            out.write(bytes);
            out.getFD().sync();
        } catch (IOException | RuntimeException err) {
            temp.delete();
            showImportError(IMPORT_IO_ERROR);
            return;
        }
        File target;
        try {
            target = createUniqueFile(
                    dir, "shared-" + System.currentTimeMillis() + ".txt");
        } catch (IOException | RuntimeException err) {
            temp.delete();
            showImportError(IMPORT_IO_ERROR);
            return;
        }
        if (!moveIntoPlace(temp, target)) {
            showImportError(IMPORT_IO_ERROR);
            return;
        }
        notifySharedFile("/root/Downloads/" + target.getName());
    }

    /** Called from Rust through JNI to read the start-on-boot preference. */
    public boolean isBootEnabled() {
        SharedPreferences prefs = getSharedPreferences(PREFS, MODE_PRIVATE);
        return prefs.getBoolean(PREF_BOOT_ENABLED, false);
    }

    /** Called from Rust through JNI to toggle start-on-boot. */
    public void setBootEnabled(boolean enabled) {
        SharedPreferences prefs = getSharedPreferences(PREFS, MODE_PRIVATE);
        prefs.edit().putBoolean(PREF_BOOT_ENABLED, enabled).apply();
    }

    /** Called from Rust through JNI to open battery optimization settings. */
    public void openBatteryOptimizationSettings() {
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                try {
                    startActivity(new Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS));
                } catch (RuntimeException err) {
                    try {
                        startActivity(new Intent(
                                Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                                Uri.parse("package:" + getPackageName())));
                    } catch (RuntimeException ignored) {
                        // No settings activity available on this device.
                    }
                }
            }
        });
    }

    private static String exitReasonName(int reason) {
        if (Build.VERSION.SDK_INT < 30) {
            return "unknown";
        }
        switch (reason) {
            case ApplicationExitInfo.REASON_EXIT_SELF: return "exit_self";
            case ApplicationExitInfo.REASON_SIGNALED: return "signaled";
            case ApplicationExitInfo.REASON_LOW_MEMORY: return "low_memory";
            case ApplicationExitInfo.REASON_CRASH: return "crash";
            case ApplicationExitInfo.REASON_CRASH_NATIVE: return "crash_native";
            case ApplicationExitInfo.REASON_ANR: return "anr";
            case ApplicationExitInfo.REASON_INITIALIZATION_FAILURE:
                return "initialization_failure";
            case ApplicationExitInfo.REASON_PERMISSION_CHANGE:
                return "permission_change";
            case ApplicationExitInfo.REASON_USER_REQUESTED:
                return "user_requested";
            case ApplicationExitInfo.REASON_USER_STOPPED:
                return "user_stopped";
            case ApplicationExitInfo.REASON_DEPENDENCY_DIED:
                return "dependency_died";
            case ApplicationExitInfo.REASON_EXCESSIVE_RESOURCE_USAGE:
                return "excessive_resource_usage";
            case ApplicationExitInfo.REASON_FREEZER:
                return "freezer";
            case ApplicationExitInfo.REASON_PACKAGE_STATE_CHANGE:
                return "package_state_change";
            case ApplicationExitInfo.REASON_PACKAGE_UPDATED:
                return "package_updated";
            case ApplicationExitInfo.REASON_OTHER:
                return "other";
            default:
                return "reason_" + reason;
        }
    }

    /** Called from Rust/helper to diagnose process and battery restrictions. */
    public String diagnosticsReport() {
        StringBuilder out = new StringBuilder();
        out.append("Android SDK: ").append(Build.VERSION.SDK_INT).append('\n');
        try {
            PowerManager power = (PowerManager) getSystemService(POWER_SERVICE);
            boolean unrestricted = power != null
                    && power.isIgnoringBatteryOptimizations(getPackageName());
            boolean saving = power != null && power.isPowerSaveMode();
            out.append("Battery optimization ignored: ")
                    .append(unrestricted ? "yes" : "no").append('\n');
            out.append("Power save mode: ")
                    .append(saving ? "on" : "off").append('\n');
        } catch (RuntimeException err) {
            out.append("Battery optimization: unavailable\n");
        }
        if (Build.VERSION.SDK_INT >= 31) {
            try {
                int phantom = Settings.Global.getInt(
                        getContentResolver(),
                        "settings_enable_monitor_phantom_procs",
                        -1);
                if (phantom == 0) {
                    out.append("Phantom process monitor: disabled\n");
                } else if (phantom > 0) {
                    out.append("Phantom process monitor: enabled")
                            .append(" (enable Disable child process restrictions in Developer options)\n");
                } else {
                    out.append("Phantom process monitor: unknown\n");
                }
            } catch (RuntimeException err) {
                out.append("Phantom process monitor: unavailable\n");
            }
        } else {
            out.append("Phantom process monitor: requires Android 12+\n");
        }
        if (Build.VERSION.SDK_INT >= 30) {
            try {
                ActivityManager manager =
                        (ActivityManager) getSystemService(ACTIVITY_SERVICE);
                List<ApplicationExitInfo> exits = manager != null
                        ? manager.getHistoricalProcessExitReasons(
                                getPackageName(), 0, 8)
                        : null;
                if (exits == null || exits.isEmpty()) {
                    out.append("Recent process exits: none\n");
                } else {
                    out.append("Recent process exits:\n");
                    for (int i = 0; i < exits.size(); i++) {
                        ApplicationExitInfo info = exits.get(i);
                        out.append("- ").append(exitReasonName(info.getReason()));
                        String description = info.getDescription();
                        if (description != null && !description.isEmpty()) {
                            out.append(" (").append(description).append(")");
                        }
                        out.append(" status=").append(info.getStatus())
                                .append(" time=").append(info.getTimestamp())
                                .append('\n');
                    }
                }
            } catch (RuntimeException err) {
                out.append("Recent process exits: unavailable\n");
            }
        } else {
            out.append("Recent process exits: requires Android 11+\n");
        }
        return out.toString();
    }

    /** Called from Rust through JNI. */
    public void startSessionService() {
        Intent intent = new Intent(this, DarkyService.class);
        intent.setAction(DarkyService.ACTION_START);
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                startForegroundService(intent);
            } else {
                startService(intent);
            }
        } catch (RuntimeException ignored) {
            // Android 12+ may reject a foreground-service start while the
            // activity is not visible; the app keeps running in front.
        }
    }

    /** Called from Rust through JNI. */
    public void stopSessionService() {
        stopService(new Intent(this, DarkyService.class));
    }

    /** Called from Rust through JNI. */
    public void setSessionWakeLock(boolean enable) {
        if (!enable && !DarkyService.isRunning()) {
            return;
        }
        if (DarkyService.updateWakeLock(enable)) {
            return;
        }
        if (!enable) {
            return;
        }
        Intent intent = new Intent(this, DarkyService.class);
        intent.setAction(DarkyService.ACTION_SET_WAKELOCK);
        intent.putExtra(DarkyService.EXTRA_ENABLE, enable);
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                startForegroundService(intent);
            } else {
                startService(intent);
            }
        } catch (RuntimeException ignored) {
            // Android 12+ may reject a background foreground-service start;
            // the live service path above handles the normal running case.
        }
    }

    /** Called from Rust through JNI for OSC 9 / 99 / 777 notifications. */
    public void postSessionNotification(String title, String body) {
        DarkyNotifications.postMessage(this, title, body);
    }

    /** Called from Rust through JNI for full Kitty OSC 99 notifications. */
    public void postSessionNotificationRich(
            String title, String body, String notificationId, int urgency) {
        DarkyNotifications.postMessage(this, title, body, notificationId, urgency);
    }

    /** Called from Rust through JNI for helper `toast` commands. */
    public void showToast(final String text) {
        if (text == null || text.isEmpty()) {
            return;
        }
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                try {
                    Toast.makeText(getApplicationContext(), text, Toast.LENGTH_SHORT).show();
                } catch (RuntimeException ignored) {
                    // Toast can fail while the activity is finishing.
                }
            }
        });
    }

    /** Called from Rust through JNI for helper `notification` commands. */
    public void postNotification(String id, String title, String body, int urgency) {
        DarkyNotifications.postMessage(this, title, body, id, urgency);
    }

    /** Called from Rust through JNI for helper `notification-cancel`. */
    public void cancelNotification(String id) {
        DarkyNotifications.cancelMessage(this, id);
    }

    /** Called from Rust through JNI for helper `battery-status`. */
    public String batteryStatus() {
        try {
            IntentFilter filter = new IntentFilter(Intent.ACTION_BATTERY_CHANGED);
            Intent intent;
            if (Build.VERSION.SDK_INT >= 33) {
                intent = registerReceiver(null, filter, Context.RECEIVER_NOT_EXPORTED);
            } else {
                intent = registerReceiver(null, filter);
            }
            if (intent == null) {
                return null;
            }
            int level = intent.getIntExtra(BatteryManager.EXTRA_LEVEL, -1);
            int scale = intent.getIntExtra(BatteryManager.EXTRA_SCALE, -1);
            int statusCode = intent.getIntExtra(BatteryManager.EXTRA_STATUS, -1);
            int pluggedCode = intent.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0);
            int healthCode = intent.getIntExtra(BatteryManager.EXTRA_HEALTH, -1);
            int temperature = intent.getIntExtra(
                    BatteryManager.EXTRA_TEMPERATURE, Integer.MIN_VALUE);
            int voltage = intent.getIntExtra(BatteryManager.EXTRA_VOLTAGE, Integer.MIN_VALUE);
            String status;
            switch (statusCode) {
                case BatteryManager.BATTERY_STATUS_CHARGING: status = "charging"; break;
                case BatteryManager.BATTERY_STATUS_DISCHARGING: status = "discharging"; break;
                case BatteryManager.BATTERY_STATUS_FULL: status = "full"; break;
                case BatteryManager.BATTERY_STATUS_NOT_CHARGING: status = "not_charging"; break;
                default: status = "unknown"; break;
            }
            String plugged;
            switch (pluggedCode) {
                case BatteryManager.BATTERY_PLUGGED_AC: plugged = "ac"; break;
                case BatteryManager.BATTERY_PLUGGED_USB: plugged = "usb"; break;
                case BatteryManager.BATTERY_PLUGGED_WIRELESS: plugged = "wireless"; break;
                default: plugged = "unknown"; break;
            }
            String health;
            switch (healthCode) {
                case BatteryManager.BATTERY_HEALTH_GOOD: health = "good"; break;
                case BatteryManager.BATTERY_HEALTH_OVERHEAT: health = "overheat"; break;
                case BatteryManager.BATTERY_HEALTH_DEAD: health = "dead"; break;
                case BatteryManager.BATTERY_HEALTH_OVER_VOLTAGE: health = "overvoltage"; break;
                case BatteryManager.BATTERY_HEALTH_COLD: health = "cold"; break;
                default: health = "unknown"; break;
            }
            int percentage = (level >= 0 && scale > 0)
                    ? Math.round(level * 100.0f / scale)
                    : -1;
            StringBuilder json = new StringBuilder();
            json.append("{\"percentage\":").append(percentage);
            json.append(",\"status\":\"").append(status).append("\"");
            json.append(",\"plugged\":\"").append(plugged).append("\"");
            json.append(",\"health\":\"").append(health).append("\"");
            if (temperature != Integer.MIN_VALUE) {
                json.append(",\"temperature\":")
                        .append(String.format(Locale.ROOT, "%.1f", temperature / 10.0));
            }
            if (voltage != Integer.MIN_VALUE) {
                json.append(",\"voltage\":")
                        .append(String.format(Locale.ROOT, "%.3f", voltage / 1000.0));
            }
            json.append("}");
            return json.toString();
        } catch (RuntimeException err) {
            return null;
        }
    }

    /** Called from Rust through JNI for helper `network-info`. */
    public String networkInfo() {
        try {
            ConnectivityManager manager =
                    (ConnectivityManager) getSystemService(CONNECTIVITY_SERVICE);
            if (manager == null) {
                return null;
            }
            Network network = manager.getActiveNetwork();
            NetworkCapabilities caps =
                    network != null ? manager.getNetworkCapabilities(network) : null;
            if (caps == null) {
                return "{\"connected\":false,\"validated\":false,"
                        + "\"metered\":false,\"transport\":\"none\",\"vpn\":false}";
            }
            boolean wifi = caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI);
            boolean cellular = caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR);
            boolean ethernet = caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET);
            boolean bluetooth = caps.hasTransport(NetworkCapabilities.TRANSPORT_BLUETOOTH);
            boolean vpn = caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN);
            String transport = wifi ? "wifi"
                    : cellular ? "cellular"
                    : ethernet ? "ethernet"
                    : bluetooth ? "bluetooth"
                    : vpn ? "vpn"
                    : "other";
            boolean validated = caps.hasCapability(
                    NetworkCapabilities.NET_CAPABILITY_VALIDATED);
            boolean metered = !caps.hasCapability(
                    NetworkCapabilities.NET_CAPABILITY_NOT_METERED);
            return "{\"connected\":true"
                    + ",\"validated\":" + validated
                    + ",\"metered\":" + metered
                    + ",\"transport\":\"" + transport + "\""
                    + ",\"vpn\":" + vpn + "}";
        } catch (RuntimeException err) {
            return null;
        }
    }

    /** Called from Rust through JNI for helper `media-scan`. */
    public boolean mediaScan(String path) {
        if (path == null || path.isEmpty()) {
            return false;
        }
        try {
            String target = path;
            if (target.equals("/sdcard") || target.startsWith("/sdcard/")) {
                String root = android.os.Environment
                        .getExternalStorageDirectory().getAbsolutePath();
                target = root + target.substring("/sdcard".length());
            }
            android.media.MediaScannerConnection.scanFile(
                    getApplicationContext(), new String[]{target}, null, null);
            return true;
        } catch (RuntimeException err) {
            return false;
        }
    }

    /** Called from Rust through JNI for helper `dialog`. */
    public void showDialog(final String title, final String message) {
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                try {
                    int style = systemBarsLight
                            ? R.style.DarkyDialogLight
                            : R.style.DarkyDialogDark;
                    new android.app.AlertDialog.Builder(DarkyActivity.this, style)
                            .setTitle(title == null || title.isEmpty() ? "Darky" : title)
                            .setMessage(message == null ? "" : message)
                            .setPositiveButton(getString(R.string.dialog_ok), null)
                            .show();
                } catch (RuntimeException ignored) {
                    // Activity is finishing or no UI thread window is available.
                }
            }
        });
    }

    /** Called from Rust through JNI for the remote-control vibrate command. */
    public void vibrate(long ms) {
        final long duration = Math.max(1L, Math.min(ms, 5000L));
        try {
            android.os.Vibrator vibrator;
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                android.os.VibratorManager manager =
                        (android.os.VibratorManager) getSystemService(VIBRATOR_MANAGER_SERVICE);
                vibrator = manager != null ? manager.getDefaultVibrator() : null;
            } else {
                vibrator = (android.os.Vibrator) getSystemService(VIBRATOR_SERVICE);
            }
            if (vibrator != null && vibrator.hasVibrator()) {
                vibrator.vibrate(android.os.VibrationEffect.createOneShot(
                        duration, android.os.VibrationEffect.DEFAULT_AMPLITUDE));
            }
        } catch (RuntimeException ignored) {
            // No vibrator or the system denied haptics.
        }
    }

    /** Called from Rust through JNI for terminal bell (1 = haptic, 2 = audible). */
    public void triggerBell(int mode) {
        if (mode == 1) {
            try {
                android.os.Vibrator vibrator;
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                    android.os.VibratorManager manager =
                            (android.os.VibratorManager) getSystemService(VIBRATOR_MANAGER_SERVICE);
                    vibrator = manager != null ? manager.getDefaultVibrator() : null;
                } else {
                    vibrator = (android.os.Vibrator) getSystemService(VIBRATOR_SERVICE);
                }
                if (vibrator != null && vibrator.hasVibrator()) {
                    vibrator.vibrate(android.os.VibrationEffect.createOneShot(
                            25, android.os.VibrationEffect.DEFAULT_AMPLITUDE));
                }
            } catch (RuntimeException ignored) {
                // No vibrator or the system denied haptics.
            }
        } else if (mode == 2) {
            long now = SystemClock.uptimeMillis();
            long prev = lastAudibleBellMs.get();
            if (now - prev < 150L || !lastAudibleBellMs.compareAndSet(prev, now)) {
                return;
            }
            android.media.ToneGenerator tone = null;
            try {
                tone = new android.media.ToneGenerator(
                        android.media.AudioManager.STREAM_NOTIFICATION, 60);
                tone.startTone(android.media.ToneGenerator.TONE_PROP_BEEP, 80);
                final android.media.ToneGenerator playing = tone;
                new android.os.Handler(android.os.Looper.getMainLooper())
                        .postDelayed(new Runnable() {
                            @Override
                            public void run() {
                                playing.release();
                            }
                        }, 140);
                tone = null;
            } catch (RuntimeException ignored) {
                // Audio focus or ToneGenerator unavailable.
            } finally {
                if (tone != null) {
                    try {
                        tone.release();
                    } catch (RuntimeException ignoredRelease) {
                        // Best-effort cleanup after a failed start.
                    }
                }
            }
        }
    }

    private static int pointerIconType(int icon) {
        switch (icon) {
            case 1: return PointerIcon.TYPE_HAND;
            case 2: return PointerIcon.TYPE_TEXT;
            case 3: return PointerIcon.TYPE_CROSSHAIR;
            case 4: return PointerIcon.TYPE_WAIT;
            case 5: return PointerIcon.TYPE_NO_DROP;
            case 6: return PointerIcon.TYPE_GRAB;
            case 7: return PointerIcon.TYPE_HORIZONTAL_DOUBLE_ARROW;
            case 8: return PointerIcon.TYPE_VERTICAL_DOUBLE_ARROW;
            case 9: return PointerIcon.TYPE_NULL;
            default: return PointerIcon.TYPE_DEFAULT;
        }
    }

    /** Called from Rust through JNI for OSC 22 pointer shapes. */
    public void setPointerIcon(final int icon) {
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                Window window = getWindow();
                if (window == null) {
                    return;
                }
                try {
                    PointerIcon pointer = PointerIcon.getSystemIcon(
                            DarkyActivity.this, pointerIconType(icon));
                    window.getDecorView().setPointerIcon(pointer);
                } catch (RuntimeException ignored) {
                    // Pointer icons are only meaningful for mouse/DeX pointers.
                }
            }
        });
    }

    /** Called from Rust through JNI when the resolved light/dark theme changes. */
    public void setSystemBarsLight(final boolean light) {
        systemBarsLight = light;
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                applySystemBarsLight();
            }
        });
    }

    private void applySystemBarsLight() {
        Window window = getWindow();
        if (window == null) {
            return;
        }
        boolean light = systemBarsLight;
        if (Build.VERSION.SDK_INT >= 30) {
            WindowInsetsController controller = window.getInsetsController();
            if (controller != null) {
                int mask = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                        | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
                controller.setSystemBarsAppearance(light ? mask : 0, mask);
            }
        } else {
            View decor = window.getDecorView();
            int flags = decor.getSystemUiVisibility();
            flags &= ~(View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR
                    | View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR);
            if (light) {
                flags |= View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR
                        | View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
            }
            decor.setSystemUiVisibility(flags);
        }
    }

    /**
     * Called from Rust through JNI for XTWINOPS 10t fullscreen. Uses
     * WindowInsetsController on API 30+ and legacy system UI flags otherwise.
     */
    public void setImmersiveFullscreen(final boolean enabled) {
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                Window window = getWindow();
                if (window == null) {
                    return;
                }
                View decor = window.getDecorView();
                if (Build.VERSION.SDK_INT >= 30) {
                    WindowInsetsController controller = window.getInsetsController();
                    if (controller != null) {
                        // Darky handles status/navigation/IME insets in Rust. Keep
                        // edge-to-edge even when leaving immersive mode so the
                        // window stays full-screen and WindowInsets stays accurate.
                        window.setDecorFitsSystemWindows(false);
                        if (enabled) {
                            controller.hide(WindowInsets.Type.statusBars()
                                    | WindowInsets.Type.navigationBars());
                            controller.setSystemBarsBehavior(
                                    WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE);
                        } else {
                            controller.show(WindowInsets.Type.statusBars()
                                    | WindowInsets.Type.navigationBars());
                        }
                    }
                    // Never fall through to the deprecated legacy flags on API 30+.
                    applySystemBarsLight();
                    return;
                }
                int flags = enabled
                        ? (View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
                                | View.SYSTEM_UI_FLAG_FULLSCREEN
                                | View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                                | View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                                | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                                | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION)
                        : 0;
                if (systemBarsLight) {
                    flags |= View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR
                            | View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
                }
                decor.setSystemUiVisibility(flags);
                applySystemBarsLight();
            }
        });
    }

    private View imeDecorView() {
        Window window = getWindow();
        return window != null ? window.getDecorView() : null;
    }

    /** Small focusable view that hosts the custom InputConnection. */
    private static final class DarkyImeView extends View {
        private final DarkyActivity activity;

        DarkyImeView(DarkyActivity activity) {
            super(activity);
            this.activity = activity;
        }

        @Override
        public boolean onCheckIsTextEditor() {
            return true;
        }

        @Override
        public InputConnection onCreateInputConnection(EditorInfo outAttrs) {
            if (outAttrs == null) {
                return null;
            }
            // Use a general text field with suggestions disabled. Do not use
            // TYPE_TEXT_VARIATION_VISIBLE_PASSWORD: several IMEs (Gboard,
            // Samsung) treat it as a password field and force an English-only
            // keyboard, breaking Persian/CJK input.
            outAttrs.inputType = InputType.TYPE_CLASS_TEXT
                    | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
            outAttrs.imeOptions = EditorInfo.IME_ACTION_DONE
                    | EditorInfo.IME_FLAG_NO_EXTRACT_UI
                    | EditorInfo.IME_FLAG_NO_FULLSCREEN;
            outAttrs.initialSelStart = 0;
            outAttrs.initialSelEnd = 0;
            outAttrs.initialCapsMode = 0;
            DarkyInputConnection connection =
                    new DarkyInputConnection(activity, this);
            activity.registerInputConnection(connection);
            return connection;
        }
    }

    private void installImeInputView() {
        if (imeView != null) {
            return;
        }
        ViewGroup content = findViewById(android.R.id.content);
        if (content == null) {
            View decor = imeDecorView();
            if (decor instanceof ViewGroup) {
                content = (ViewGroup) decor;
            }
        }
        if (content == null) {
            return;
        }
        DarkyImeView view = new DarkyImeView(this);
        view.setFocusable(true);
        view.setFocusableInTouchMode(true);
        view.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_NO);
        view.setClickable(false);
        view.setLongClickable(false);
        FrameLayout.LayoutParams params = new FrameLayout.LayoutParams(1, 1);
        params.gravity = Gravity.TOP | Gravity.START;
        content.addView(view, params);
        imeView = view;
        view.post(new Runnable() {
            @Override
            public void run() {
                ensureImeViewFocused();
            }
        });
    }

    private void ensureImeViewFocused() {
        if (imeView == null) {
            return;
        }
        if (!imeView.hasFocus()) {
            imeView.requestFocus();
        }
    }

    /**
     * Called from Rust through JNI to focus the IME view and show the IME.
     * Posting to the UI thread keeps native callers from ever blocking on the
     * Android main looper during lifecycle handshakes.
     */
    public void showIme() {
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                ensureImeViewFocused();
                View target = imeView != null ? imeView : imeDecorView();
                if (target == null) {
                    return;
                }
                InputMethodManager imm =
                        (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
                if (imm != null) {
                    imm.showSoftInput(target, InputMethodManager.SHOW_IMPLICIT);
                }
            }
        });
    }

    private void registerInputConnection(DarkyInputConnection connection) {
        synchronized (inputConnections) {
            for (int i = inputConnections.size() - 1; i >= 0; i--) {
                DarkyInputConnection existing = inputConnections.get(i).get();
                if (existing == null || existing == connection) {
                    inputConnections.remove(i);
                }
            }
            inputConnections.add(new WeakReference<DarkyInputConnection>(connection));
        }
    }

    private void clearAllImeComposing() {
        synchronized (inputConnections) {
            for (int i = inputConnections.size() - 1; i >= 0; i--) {
                DarkyInputConnection connection = inputConnections.get(i).get();
                if (connection == null) {
                    inputConnections.remove(i);
                } else {
                    connection.clearComposingSilently();
                }
            }
        }
    }

    /** Called from Rust through JNI to discard any active IME composing text. */
    public void resetImeInput() {
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                if (imeView == null) {
                    return;
                }
                clearAllImeComposing();
                InputMethodManager imm =
                        (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
                if (imm != null) {
                    imm.restartInput(imeView);
                }
            }
        });
    }

    /** Called from Rust through JNI to hide the soft keyboard. */
    public void hideIme() {
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                View target = imeView != null ? imeView : imeDecorView();
                if (target == null) {
                    return;
                }
                InputMethodManager imm =
                        (InputMethodManager) getSystemService(Context.INPUT_METHOD_SERVICE);
                if (imm != null) {
                    imm.hideSoftInputFromWindow(target.getWindowToken(), 0);
                }
            }
        });
    }

    private int imeScreenHeight() {
        WindowManager wm = getWindowManager();
        if (wm == null) {
            return 0;
        }
        if (Build.VERSION.SDK_INT >= 30) {
            try {
                return wm.getMaximumWindowMetrics().getBounds().height();
            } catch (RuntimeException ignored) {
                // Fall through to the legacy display metrics path.
            }
        }
        DisplayMetrics metrics = new DisplayMetrics();
        wm.getDefaultDisplay().getRealMetrics(metrics);
        return metrics.heightPixels;
    }

    /**
     * Track system-bar and IME insets in Rust and keep the window edge-to-edge.
     * On API 30+ WindowInsetsAnimation.Callback reports per-frame IME insets
     * during the keyboard animation; older releases use root window insets.
     */
    private void installImeInsetsTracking() {
        Window window = getWindow();
        if (window == null) {
            return;
        }
        final View decor = window.getDecorView();
        if (decor == null) {
            return;
        }
        if (Build.VERSION.SDK_INT >= 30) {
            window.setDecorFitsSystemWindows(false);
            decor.setOnApplyWindowInsetsListener(new View.OnApplyWindowInsetsListener() {
                @Override
                public WindowInsets onApplyWindowInsets(View v, WindowInsets insets) {
                    reportImeInsets(insets);
                    return insets;
                }
            });
            installImeAnimationCallback(decor);
            decor.requestApplyInsets();
            return;
        }
        decor.getViewTreeObserver().addOnGlobalLayoutListener(
                new ViewTreeObserver.OnGlobalLayoutListener() {
                    @Override
                    public void onGlobalLayout() {
                        WindowInsets insets = decor.getRootWindowInsets();
                        if (insets != null) {
                            reportImeInsets(insets);
                            return;
                        }
                        Rect visible = new Rect();
                        decor.getWindowVisibleDisplayFrame(visible);
                        int rootHeight = decor.getRootView().getHeight();
                        boolean imeVisible = rootHeight > 0
                                && (rootHeight - visible.bottom) > rootHeight / 6;
                        notifyImeState(0, 0, 0, 0, imeVisible, false, imeScreenHeight());
                    }
                });
    }

    private void installImeAnimationCallback(final View decor) {
        if (Build.VERSION.SDK_INT < 30) {
            return;
        }
        WindowInsetsAnimation.Callback callback = new WindowInsetsAnimation.Callback(
                WindowInsetsAnimation.Callback.DISPATCH_MODE_CONTINUE_ON_SUBTREE) {
            @Override
            public WindowInsets onProgress(
                    WindowInsets insets, List<WindowInsetsAnimation> runningAnimations) {
                reportImeInsets(insets);
                return insets;
            }

            @Override
            public void onEnd(WindowInsetsAnimation animation) {
                WindowInsets insets = decor.getRootWindowInsets();
                if (insets != null) {
                    reportImeInsets(insets);
                }
            }
        };
        decor.setWindowInsetsAnimationCallback(callback);
    }

    private void reportImeInsets(WindowInsets insets) {
        if (insets == null) {
            return;
        }
        if (Build.VERSION.SDK_INT >= 30) {
            android.graphics.Insets bars = insets.getInsets(
                    WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
            android.graphics.Insets ime = insets.getInsets(WindowInsets.Type.ime());
            boolean imeVisible = insets.isVisible(WindowInsets.Type.ime()) && ime.bottom > 0;
            int left = Math.max(bars.left, ime.left);
            int top = bars.top;
            int right = Math.max(bars.right, ime.right);
            int bottom = Math.max(bars.bottom, ime.bottom);
            notifyImeState(left, top, right, bottom, imeVisible, true, imeScreenHeight());
            return;
        }
        int systemBottom = insets.getSystemWindowInsetBottom();
        int stableBottom = insets.getStableInsetBottom();
        notifyImeState(0, 0, 0, 0, systemBottom > stableBottom + 1, false, imeScreenHeight());
    }

    private void notifyImeState(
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

    private void notifyImeCommit(String text) {
        try {
            nativeOnImeCommit(text);
        } catch (UnsatisfiedLinkError ignored) {
            // Native library not loaded.
        }
    }

    private void notifyImePreedit(String text) {
        try {
            nativeOnImePreedit(text);
        } catch (UnsatisfiedLinkError ignored) {
            // Native library not loaded.
        }
    }

    private void notifyImeDelete(int beforeLength, int afterLength) {
        try {
            nativeOnImeDelete(beforeLength, afterLength);
        } catch (UnsatisfiedLinkError ignored) {
            // Native library not loaded.
        }
    }

    private void notifyImeKey(int keyCode, int metaState) {
        try {
            nativeOnImeKey(keyCode, metaState);
        } catch (UnsatisfiedLinkError ignored) {
            // Native library not loaded.
        }
    }

    private void notifyImeAction(int actionId) {
        try {
            nativeOnImeAction(actionId);
        } catch (UnsatisfiedLinkError ignored) {
            // Native library not loaded.
        }
    }

    /** Bridges Android IME edits directly to the Rust terminal input queue. */
    private static final class DarkyInputConnection extends BaseInputConnection {
        private final DarkyActivity activity;
        private final View targetView;
        /** Current composing (preedit) text, not yet sent to the terminal. */
        private String composing = "";
        /** Uptime of the last locally committed IME text, or -1 if none yet. */
        private long lastCommitUptimeMs = -1L;
        /**
         * Minimum gap between an IME commit and a following confirm action
         * (Enter/Done). Some IMEs call finishComposingText() and then
         * performEditorAction() in the same tick; when the commit carries a
         * control byte (e.g. Ctrl-C via a latched keybar modifier), delivering
         * Enter that fast races bash readline's SIGINT cleanup and can execute
         * a truncated command such as `bc`.
         */
        private static final long IME_COMMIT_CONFIRM_GAP_MS = 80L;

        DarkyInputConnection(DarkyActivity activity, View targetView) {
            super(targetView, false);
            this.activity = activity;
            this.targetView = targetView;
        }

        void clearComposingSilently() {
            composing = "";
        }

        /** Remaining delay so a confirm action lands at least the gap after a commit. */
        static long confirmActionDelayMs(long nowUptimeMs, long lastCommitUptimeMs) {
            if (lastCommitUptimeMs < 0L) {
                return 0L;
            }
            long elapsed = nowUptimeMs - lastCommitUptimeMs;
            if (elapsed < 0L) {
                return IME_COMMIT_CONFIRM_GAP_MS;
            }
            if (elapsed >= IME_COMMIT_CONFIRM_GAP_MS) {
                return 0L;
            }
            return IME_COMMIT_CONFIRM_GAP_MS - elapsed;
        }

        private void notifyCommit(String text) {
            lastCommitUptimeMs = SystemClock.uptimeMillis();
            activity.notifyImeCommit(text);
        }

        private void restartImeAfterLocalFlush() {
            InputMethodManager imm =
                    (InputMethodManager) activity.getSystemService(Context.INPUT_METHOD_SERVICE);
            if (imm != null) {
                imm.restartInput(targetView);
            }
        }

        private static boolean isConfirmImeAction(int actionId) {
            return actionId == EditorInfo.IME_ACTION_DONE
                    || actionId == EditorInfo.IME_ACTION_SEND
                    || actionId == EditorInfo.IME_ACTION_GO;
        }

        private void flushComposing() {
            if (composing.isEmpty()) {
                return;
            }
            String text = composing;
            composing = "";
            // Commit clears the composing state atomically on the Rust side;
            // sending a separate empty preedit first would flash a blank frame.
            notifyCommit(text);
        }

        private void commitReplacingComposing(String text) {
            composing = "";
            if (text != null && !text.isEmpty()) {
                notifyCommit(text);
            } else {
                activity.notifyImePreedit("");
            }
        }

        private static int utf16CharsToTrailingCodePoints(CharSequence text, int utf16Count) {
            int len = text.length();
            if (utf16Count <= 0 || len == 0) {
                return 0;
            }
            int start = Math.max(0, len - utf16Count);
            // Avoid splitting a surrogate pair.
            if (start > 0 && Character.isLowSurrogate(text.charAt(start))
                    && Character.isHighSurrogate(text.charAt(start - 1))) {
                start--;
            }
            return Character.codePointCount(text, start, len);
        }

        private int trimComposingCodePoints(int count) {
            if (count <= 0 || composing.isEmpty()) {
                return count;
            }
            int end = composing.length();
            int removed = 0;
            while (removed < count && end > 0) {
                int cp = composing.codePointBefore(end);
                end -= Character.charCount(cp);
                removed++;
            }
            composing = composing.substring(0, end);
            activity.notifyImePreedit(composing);
            return count - removed;
        }

        @Override
        public boolean commitText(CharSequence text, int newCursorPosition) {
            commitReplacingComposing(text == null ? "" : text.toString());
            return true;
        }

        @Override
        public boolean setComposingText(CharSequence text, int newCursorPosition) {
            composing = text == null ? "" : text.toString();
            activity.notifyImePreedit(composing);
            return true;
        }

        @Override
        public boolean finishComposingText() {
            // Android keeps composing text in the editor when composition ends;
            // the terminal has no editor buffer, so commit it instead of dropping it.
            flushComposing();
            return true;
        }

        @Override
        public boolean setComposingRegion(int start, int end) {
            return true;
        }

        @Override
        public boolean deleteSurroundingText(int beforeLength, int afterLength) {
            if (beforeLength > 0 || afterLength > 0) {
                int before = beforeLength > 0
                        ? trimComposingCodePoints(
                                utf16CharsToTrailingCodePoints(composing, beforeLength))
                        : beforeLength;
                if (before > 0 || afterLength > 0) {
                    activity.notifyImeDelete(before, afterLength);
                }
            }
            return true;
        }

        @Override
        public boolean deleteSurroundingTextInCodePoints(int beforeLength, int afterLength) {
            if (beforeLength > 0 || afterLength > 0) {
                int before = beforeLength > 0
                        ? trimComposingCodePoints(beforeLength)
                        : beforeLength;
                if (before > 0 || afterLength > 0) {
                    activity.notifyImeDelete(before, afterLength);
                }
            }
            return true;
        }

        private static boolean isSpecialImeKey(int keyCode) {
            return keyCode == KeyEvent.KEYCODE_ENTER
                    || keyCode == KeyEvent.KEYCODE_NUMPAD_ENTER
                    || keyCode == KeyEvent.KEYCODE_DEL
                    || keyCode == KeyEvent.KEYCODE_FORWARD_DEL
                    || keyCode == KeyEvent.KEYCODE_ESCAPE
                    || keyCode == KeyEvent.KEYCODE_TAB
                    || keyCode == KeyEvent.KEYCODE_DPAD_LEFT
                    || keyCode == KeyEvent.KEYCODE_DPAD_RIGHT
                    || keyCode == KeyEvent.KEYCODE_DPAD_UP
                    || keyCode == KeyEvent.KEYCODE_DPAD_DOWN
                    || keyCode == KeyEvent.KEYCODE_MOVE_HOME
                    || keyCode == KeyEvent.KEYCODE_MOVE_END
                    || keyCode == KeyEvent.KEYCODE_PAGE_UP
                    || keyCode == KeyEvent.KEYCODE_PAGE_DOWN
                    || keyCode == KeyEvent.KEYCODE_INSERT
                    || (keyCode >= KeyEvent.KEYCODE_F1 && keyCode <= KeyEvent.KEYCODE_F12);
        }

        @Override
        public boolean sendKeyEvent(KeyEvent event) {
            if (event == null) {
                return true;
            }
            int action = event.getAction();
            if (action == KeyEvent.ACTION_MULTIPLE) {
                String chars = event.getCharacters();
                boolean hadComposing = !composing.isEmpty();
                flushComposing();
                if (chars != null && !chars.isEmpty()) {
                    notifyCommit(chars);
                }
                if (hadComposing) {
                    restartImeAfterLocalFlush();
                }
                return true;
            }
            if (action == KeyEvent.ACTION_DOWN) {
                int keyCode = event.getKeyCode();
                if (!isSpecialImeKey(keyCode)
                        && !event.isCtrlPressed()
                        && !event.isAltPressed()
                        && !event.isMetaPressed()) {
                    int codePoint = event.getUnicodeChar();
                    if (codePoint > 0
                            && (codePoint & KeyCharacterMap.COMBINING_ACCENT) == 0
                            && !Character.isISOControl(codePoint)) {
                        String chars = new String(Character.toChars(codePoint));
                        boolean hadComposing = !composing.isEmpty();
                        flushComposing();
                        notifyCommit(chars);
                        if (hadComposing) {
                            restartImeAfterLocalFlush();
                        }
                        return true;
                    }
                }
                if (keyCode == KeyEvent.KEYCODE_DEL && !composing.isEmpty()) {
                    trimComposingCodePoints(1);
                    return true;
                }
                boolean hadComposing = !composing.isEmpty();
                boolean confirmKey = keyCode == KeyEvent.KEYCODE_ENTER
                        || keyCode == KeyEvent.KEYCODE_NUMPAD_ENTER;
                flushComposing();
                long delayMs = confirmKey
                        ? confirmActionDelayMs(SystemClock.uptimeMillis(), lastCommitUptimeMs)
                        : 0L;
                if (delayMs > 0L) {
                    final int delayedKey = keyCode;
                    final int delayedMeta = event.getMetaState();
                    targetView.postDelayed(new Runnable() {
                        @Override
                        public void run() {
                            activity.notifyImeKey(delayedKey, delayedMeta);
                        }
                    }, delayMs);
                } else {
                    activity.notifyImeKey(keyCode, event.getMetaState());
                }
                // Some IMEs finishAndCommit composing text before delivering
                // Enter/Done, leaving `composing` empty here while their own
                // word buffer is stale. Restart on confirm keys/actions too.
                if (hadComposing || confirmKey) {
                    restartImeAfterLocalFlush();
                }
            }
            return true;
        }

        @Override
        public boolean performEditorAction(int actionId) {
            boolean hadComposing = !composing.isEmpty();
            flushComposing();
            boolean confirmAction = isConfirmImeAction(actionId);
            long delayMs = (hadComposing || confirmAction)
                    ? confirmActionDelayMs(SystemClock.uptimeMillis(), lastCommitUptimeMs)
                    : 0L;
            if (delayMs > 0L) {
                final int delayedAction = actionId;
                targetView.postDelayed(new Runnable() {
                    @Override
                    public void run() {
                        activity.notifyImeAction(delayedAction);
                    }
                }, delayMs);
            } else {
                activity.notifyImeAction(actionId);
            }
            if (hadComposing || confirmAction) {
                restartImeAfterLocalFlush();
            }
            return true;
        }

        @Override
        public boolean commitCompletion(CompletionInfo text) {
            if (text != null && text.getText() != null) {
                commitReplacingComposing(text.getText().toString());
            }
            return true;
        }

        @Override
        public boolean commitCorrection(CorrectionInfo correctionInfo) {
            if (correctionInfo != null && correctionInfo.getNewText() != null) {
                commitReplacingComposing(correctionInfo.getNewText().toString());
            }
            return true;
        }

        @Override
        public CharSequence getTextBeforeCursor(int length, int flags) {
            return "";
        }

        @Override
        public CharSequence getTextAfterCursor(int length, int flags) {
            return "";
        }

        @Override
        public CharSequence getSelectedText(int flags) {
            return null;
        }

        @Override
        public ExtractedText getExtractedText(ExtractedTextRequest request, int flags) {
            return null;
        }

        @Override
        public int getCursorCapsMode(int reqModes) {
            return 0;
        }

        @Override
        public boolean setSelection(int start, int end) {
            return true;
        }

        @Override
        public boolean clearMetaKeyStates(int states) {
            return true;
        }

        @Override
        public boolean reportFullscreenMode(boolean enabled) {
            return true;
        }

        @Override
        public boolean beginBatchEdit() {
            return true;
        }

        @Override
        public boolean endBatchEdit() {
            return true;
        }
    }

    /** Called from Rust through JNI to share plain text via ACTION_SEND. */
    public void shareText(final String text) {
        if (text == null) {
            return;
        }
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                Intent intent = new Intent(Intent.ACTION_SEND);
                intent.setType("text/plain");
                intent.putExtra(Intent.EXTRA_TEXT, text);
                try {
                    startActivity(Intent.createChooser(intent, getString(R.string.share)));
                } catch (RuntimeException ignored) {
                    // No activity can handle the share intent.
                }
            }
        });
    }

    private static Uri sharedUri(String name) {
        return new Uri.Builder()
                .scheme("content")
                .authority(DarkyClipboardProvider.AUTHORITY)
                .appendPath(DarkyClipboardProvider.SHARED_DIR)
                .appendPath(name)
                .build();
    }

    /** Called from Rust through JNI to share a file copied into cache/shared. */
    public void shareFile(final String name) {
        if (name == null
                || name.isEmpty()
                || name.equals(".")
                || name.equals("..")
                || name.indexOf('/') >= 0
                || name.indexOf('\\') >= 0) {
            return;
        }
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                Uri uri = sharedUri(name);
                Intent intent = new Intent(Intent.ACTION_SEND);
                intent.setType(DarkyClipboardProvider.mimeForName(name));
                intent.putExtra(Intent.EXTRA_STREAM, uri);
                intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
                intent.setClipData(ClipData.newUri(getContentResolver(), name, uri));
                try {
                    startActivity(Intent.createChooser(intent, getString(R.string.share)));
                } catch (RuntimeException ignored) {
                    // No activity can handle the share intent.
                }
            }
        });
    }

    private static String sanitizeFileName(String input) {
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
        String bounded = clampFileNameBytes(cleaned, MAX_FILE_NAME_BYTES);
        return bounded.isEmpty() ? "picked-file" : bounded;
    }

    private static String displayNameFor(Context context, Uri uri) {
        String name = null;
        try (Cursor cursor = context.getContentResolver().query(
                uri, new String[]{OpenableColumns.DISPLAY_NAME}, null, null, null)) {
            if (cursor != null && cursor.moveToFirst()) {
                int index = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME);
                if (index >= 0) {
                    name = cursor.getString(index);
                }
            }
        } catch (RuntimeException ignored) {
            // Provider may not expose a display name.
        }
        if (name == null || name.trim().isEmpty()) {
            name = uri.getLastPathSegment();
        }
        return sanitizeFileName(name);
    }

    /** Called from Rust through JNI to pick a file via ACTION_OPEN_DOCUMENT. */
    public void pickFile(final String destinationDir) {
        if (!pickerActive.compareAndSet(false, true)) {
            notifyPickResult(null);
            return;
        }
        pickDestinationDir = destinationDir;
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
                intent.addCategory(Intent.CATEGORY_OPENABLE);
                intent.setType("*/*");
                try {
                    startActivityForResult(intent, REQUEST_PICK_FILE);
                } catch (RuntimeException err) {
                    pickDestinationDir = null;
                    completePick(null);
                }
            }
        });
    }

    private void notifyPickResult(String name) {
        try {
            nativeOnFilePicked(name);
        } catch (UnsatisfiedLinkError ignored) {
            // Native library not loaded.
        }
    }

    private void completePick(String name) {
        pickerActive.set(false);
        notifyPickResult(name);
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode != REQUEST_PICK_FILE) {
            return;
        }
        final String destination = pickDestinationDir;
        pickDestinationDir = null;
        if (resultCode != RESULT_OK || data == null || data.getData() == null) {
            completePick(null);
            return;
        }
        final Uri uri = data.getData();
        try {
            Toast.makeText(
                    getApplicationContext(),
                    getString(R.string.importing_file),
                    Toast.LENGTH_SHORT).show();
        } catch (RuntimeException ignored) {
            // Toast can fail if the activity is already finishing.
        }
        try {
            pickExecutor.execute(new Runnable() {
                @Override
                public void run() {
                    String imported = copyPickedFile(uri, destination);
                    completePick(imported);
                }
            });
        } catch (RuntimeException err) {
            completePick(null);
        }
    }

    private String copyPickedFile(Uri uri, String destination) {
        File dir = destination != null && !destination.isEmpty()
                ? new File(destination)
                : new File(getFilesDir(), "tmp/picked");
        if (!dir.isDirectory() && !dir.mkdirs()) {
            showImportError(IMPORT_IO_ERROR);
            return null;
        }
        Context appContext = getApplicationContext();
        String baseName = displayNameFor(appContext, uri);
        File temp = new File(dir, ".darky-pick-" + System.nanoTime() + ".part");
        try (InputStream in = appContext.getContentResolver().openInputStream(uri);
                FileOutputStream out = new FileOutputStream(temp)) {
            if (in == null) {
                throw new IOException("input stream unavailable");
            }
            LongSupplier usableSpace = new LongSupplier() {
                @Override
                public long getAsLong() {
                    return dir.getUsableSpace();
                }
            };
            int status = copyWithLimit(in, out, MAX_IMPORT_BYTES, usableSpace);
            if (status != IMPORT_OK) {
                out.close();
                temp.delete();
                showImportError(status);
                return null;
            }
            out.getFD().sync();
        } catch (IOException | RuntimeException err) {
            temp.delete();
            showImportError(IMPORT_IO_ERROR);
            return null;
        }
        File target;
        try {
            target = createUniqueFile(dir, baseName);
        } catch (IOException | RuntimeException err) {
            temp.delete();
            showImportError(IMPORT_IO_ERROR);
            return null;
        }
        if (!moveIntoPlace(temp, target)) {
            showImportError(IMPORT_IO_ERROR);
            return null;
        }
        return target.getName();
    }

    /** Called from Rust through JNI to display the Intent bridge state. */
    public boolean isRcIntentEnabled() {
        SharedPreferences prefs = getSharedPreferences(PREFS, MODE_PRIVATE);
        return prefs.getBoolean(PREF_RC_ENABLED, false);
    }

    /** Called from Rust through JNI to display the current Intent bridge token. */
    public String getRcIntentToken() {
        SharedPreferences prefs = getSharedPreferences(PREFS, MODE_PRIVATE);
        String token = prefs.getString(PREF_RC_TOKEN, "");
        return token != null ? token : "";
    }

    /** Called from Rust through JNI to opt the RUN_COMMAND bridge in or out. */
    public void configureRcIntent(boolean enabled, String token) {
        SharedPreferences prefs = getSharedPreferences(PREFS, MODE_PRIVATE);
        SharedPreferences.Editor editor = prefs.edit();
        editor.putBoolean(PREF_RC_ENABLED, enabled);
        if (enabled && token != null && !token.isEmpty()) {
            editor.putString(PREF_RC_TOKEN, token);
        } else if (!enabled) {
            editor.remove(PREF_RC_TOKEN);
        }
        editor.apply();
    }

    private ClipboardManager clipboardManager() {
        return (ClipboardManager) getSystemService(CLIPBOARD_SERVICE);
    }

    private void registerClipboardListener() {
        if (clipboardListener != null) {
            return;
        }
        try {
            ClipboardManager manager = clipboardManager();
            if (manager == null) {
                return;
            }
            clipboardListener = new ClipboardManager.OnPrimaryClipChangedListener() {
                @Override
                public void onPrimaryClipChanged() {
                    refreshClipboardCache();
                }
            };
            manager.addPrimaryClipChangedListener(clipboardListener);
        } catch (RuntimeException ignored) {
            clipboardListener = null;
        }
    }

    /**
     * Read clipboard text on the UI thread and cache it for lock-free JNI
     * reads. Must be called on the main thread.
     */
    private void refreshClipboardCache() {
        if (!activityResumed || !windowFocused) {
            cachedClipboardText = null;
            return;
        }
        try {
            ClipboardManager manager = clipboardManager();
            if (manager == null) {
                return;
            }
            ClipData clip = manager.getPrimaryClip();
            if (clip == null) {
                cachedClipboardText = null;
                return;
            }
            String value = null;
            int count = clip.getItemCount();
            for (int i = 0; i < count; i++) {
                ClipData.Item item = clip.getItemAt(i);
                if (item == null) {
                    continue;
                }
                CharSequence text = item.getText();
                if (text == null) {
                    try {
                        text = item.coerceToText(DarkyActivity.this);
                    } catch (RuntimeException ignored) {
                        // Fall through to the next item.
                    }
                }
                if (text != null) {
                    value = text.toString();
                    break;
                }
            }
            cachedClipboardText = value;
        } catch (RuntimeException ignored) {
            // Android 10+ can deny reads while the app is unfocused.
        }
    }

    /** Called from Rust through JNI. Queues a plain-text clipboard write. */
    public void clipboardStoreText(final String text) {
        if (text == null) {
            return;
        }
        // Update the cache immediately so an immediate clipboard-get from the
        // calling thread observes the pending write instead of a stale value.
        // Never retain clipboard text while backgrounded or unfocused.
        final boolean foreground = activityResumed && windowFocused;
        cachedClipboardText = foreground ? text : null;
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                try {
                    ClipboardManager manager = clipboardManager();
                    if (manager == null) {
                        return;
                    }
                    manager.setPrimaryClip(ClipData.newPlainText("Darky", text));
                    cachedClipboardText = (activityResumed && windowFocused) ? text : null;
                } catch (RuntimeException ignored) {
                    // Clipboard service unavailable or denied.
                }
            }
        });
    }

    /** Called from Rust through JNI. Returns the last UI-thread clipboard snapshot. */
    public String clipboardLoadText() {
        if (!activityResumed || !windowFocused) {
            cachedClipboardText = null;
            return null;
        }
        return cachedClipboardText;
    }

    /** Called from Rust through JNI for Kitty OSC 5522 image/png writes. */
    public void clipboardStoreImage(final byte[] png) {
        if (png == null || png.length == 0) {
            return;
        }
        // Clear the text cache immediately so an immediate clipboard-get does
        // not race the posted UI-thread update.
        cachedClipboardText = null;
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                try {
                    java.io.File file = new java.io.File(
                            getCacheDir(), DarkyClipboardProvider.FILE_NAME);
                    try (java.io.FileOutputStream out = new java.io.FileOutputStream(file)) {
                        out.write(png);
                    }
                    android.net.Uri uri = new android.net.Uri.Builder()
                            .scheme("content")
                            .authority(DarkyClipboardProvider.AUTHORITY)
                            .appendPath(DarkyClipboardProvider.FILE_NAME)
                            .build();
                    ClipData clip = ClipData.newUri(
                            getContentResolver(), "Darky image", uri);
                    ClipboardManager manager = clipboardManager();
                    if (manager != null) {
                        manager.setPrimaryClip(clip);
                        cachedClipboardText = null;
                    }
                } catch (java.io.IOException | RuntimeException ignored) {
                    // Cache is unavailable or unwritable; keep the previous clipboard.
                }
            }
        });
    }

    /** Called from Rust through JNI (on the Java main thread). */
    public void requestNotificationPermissionIfNeeded() {
        if (Build.VERSION.SDK_INT < 33 || notificationPermissionRequested) {
            return;
        }
        if (checkSelfPermission(POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED) {
            return;
        }
        notificationPermissionRequested = true;
        requestPermissions(new String[]{POST_NOTIFICATIONS}, REQUEST_NOTIFICATIONS);
    }

    /** Called from Rust through JNI when the user taps "Allow notifications". */
    public void requestNotificationPermission() {
        if (Build.VERSION.SDK_INT < 33) {
            return;
        }
        if (checkSelfPermission(POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED) {
            return;
        }
        if (!notificationPermissionRequested) {
            notificationPermissionRequested = true;
            requestPermissions(new String[]{POST_NOTIFICATIONS}, REQUEST_NOTIFICATIONS);
            return;
        }
        // Android stops showing the runtime dialog after a denial; send the
        // user to the app's notification settings instead.
        Intent settings = new Intent(android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS);
        settings.putExtra(android.provider.Settings.EXTRA_APP_PACKAGE, getPackageName());
        try {
            startActivity(settings);
        } catch (RuntimeException ignored) {
            // No settings activity available on this device.
        }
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
        scheduleProcessKillAfterTeardown();
    }
}
