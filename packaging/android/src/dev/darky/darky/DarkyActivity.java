package dev.darky.darky;

import android.app.NativeActivity;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.os.Build;
import android.os.Bundle;

/** Thin native-activity shell that hosts the Rust app and bridges to the service. */
public class DarkyActivity extends NativeActivity {
    static final String ACTION_EXIT = "dev.darky.darky.action.EXIT";
    static final String ACTION_NOTIFICATION_CLICK = "dev.darky.darky.action.NOTIFICATION_CLICK";
    static final String EXTRA_NOTIFICATION_ID = "dev.darky.darky.extra.NOTIFICATION_ID";
    private static final String POST_NOTIFICATIONS = "android.permission.POST_NOTIFICATIONS";
    private static final int REQUEST_NOTIFICATIONS = 5102;
    private boolean notificationPermissionRequested;

    private native void nativeOnNotificationClicked(String id);

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        Intent intent = getIntent();
        if (intent != null && ACTION_EXIT.equals(intent.getAction())) {
            exitSession();
            return;
        }
        super.onCreate(savedInstanceState);
        requestNotificationPermissionIfNeeded();
        handleNotificationIntent(intent);
    }

    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        setIntent(intent);
        if (intent != null && ACTION_EXIT.equals(intent.getAction())) {
            exitSession();
            return;
        }
        handleNotificationIntent(intent);
    }

    private void handleNotificationIntent(Intent intent) {
        if (intent == null) {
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
            // The service is already alive in the foreground whenever the
            // native wake-lock helper is reachable.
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

    /** Called from Rust through JNI for Kitty OSC 5522 image/png writes. */
    public void clipboardStoreImage(byte[] png) {
        if (png == null || png.length == 0) {
            return;
        }
        try {
            java.io.File file = new java.io.File(getCacheDir(), DarkyClipboardProvider.FILE_NAME);
            try (java.io.FileOutputStream out = new java.io.FileOutputStream(file)) {
                out.write(png);
            }
            android.net.Uri uri = new android.net.Uri.Builder()
                    .scheme("content")
                    .authority(DarkyClipboardProvider.AUTHORITY)
                    .appendPath(DarkyClipboardProvider.FILE_NAME)
                    .build();
            android.content.ClipData clip = android.content.ClipData.newUri(
                    getContentResolver(), "Darky image", uri);
            android.content.ClipboardManager manager =
                    (android.content.ClipboardManager) getSystemService(CLIPBOARD_SERVICE);
            if (manager != null) {
                manager.setPrimaryClip(clip);
            }
        } catch (java.io.IOException ignored) {
            // Cache is unavailable or unwritable; keep the previous clipboard.
        }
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

    private void exitSession() {
        stopService(new Intent(this, DarkyService.class));
        finishAndRemoveTask();
        android.os.Process.killProcess(android.os.Process.myPid());
    }
}
