package dev.darky.darky;

import android.app.AlarmManager;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.NetworkRequest;
import android.os.Build;
import android.os.Looper;
import android.os.SystemClock;
import android.util.Log;
import android.view.View;
import android.view.Window;
import android.widget.Toast;

/** Package-private helper for notifications, permissions, intents and teardown. */
final class DarkySessionBridge {
    private DarkySessionBridge() {}

    /** Called from Rust through JNI for OSC 9 / 99 / 777 notifications. */
    static void postSessionNotification(DarkyActivity activity, String title, String body) {
        DarkyNotifications.postMessage(activity, title, body);
    }

    /** Called from Rust through JNI for full Kitty OSC 99 notifications. */
    static void postSessionNotificationRich(DarkyActivity activity,
            String title, String body, String notificationId, int urgency) {
        DarkyNotifications.postMessage(activity, title, body, notificationId, urgency);
    }

    /** Called from Rust through JNI for helper `toast` commands. */
    static void showToast(DarkyActivity activity, final String text) {
        if (text == null || text.isEmpty()) {
            return;
        }
        activity.runOnUiThread(new Runnable() {
            @Override
            public void run() {
                try {
                    Toast.makeText(activity.getApplicationContext(), text, Toast.LENGTH_SHORT).show();
                } catch (RuntimeException ignored) {
                    // Toast can fail while the activity is finishing.
                }
            }
        });
    }

    /** Called from Rust through JNI for helper `notification` commands. */
    static void postNotification(DarkyActivity activity, String id, String title, String body, int urgency) {
        DarkyNotifications.postMessage(activity, title, body, id, urgency);
    }

    /** Called from Rust through JNI for helper `notification-cancel`. */
    static void cancelNotification(DarkyActivity activity, String id) {
        DarkyNotifications.cancelMessage(activity, id);
    }

    /** Called from Rust through JNI to display the Intent bridge state. */
    static boolean isRcIntentEnabled(DarkyActivity activity) {
        SharedPreferences prefs = activity.getSharedPreferences(DarkyActivity.PREFS, Context.MODE_PRIVATE);
        return prefs.getBoolean(DarkyActivity.PREF_RC_ENABLED, false);
    }

    /** Called from Rust through JNI to display the current Intent bridge token. */
    static String getRcIntentToken(DarkyActivity activity) {
        SharedPreferences prefs = activity.getSharedPreferences(DarkyActivity.PREFS, Context.MODE_PRIVATE);
        String token = prefs.getString(DarkyActivity.PREF_RC_TOKEN, "");
        return token != null ? token : "";
    }

    /** Called from Rust through JNI to opt the RUN_COMMAND bridge in or out. */
    static void configureRcIntent(DarkyActivity activity, boolean enabled, String token) {
        SharedPreferences prefs = activity.getSharedPreferences(DarkyActivity.PREFS, Context.MODE_PRIVATE);
        SharedPreferences.Editor editor = prefs.edit();
        editor.putBoolean(DarkyActivity.PREF_RC_ENABLED, enabled);
        if (enabled && token != null && !token.isEmpty()) {
            editor.putString(DarkyActivity.PREF_RC_TOKEN, token);
        } else if (!enabled) {
            editor.remove(DarkyActivity.PREF_RC_TOKEN);
        }
        editor.apply();
    }

    static void handleRcIntent(DarkyActivity activity, Intent intent) {
        if (intent == null || !DarkyActivity.ACTION_RUN_COMMAND.equals(intent.getAction())) {
            return;
        }
        String command = intent.getStringExtra(DarkyActivity.EXTRA_COMMAND);
        if (command == null) {
            command = intent.getStringExtra("command");
        }
        String token = intent.getStringExtra(DarkyActivity.EXTRA_TOKEN);
        if (token == null) {
            token = intent.getStringExtra("token");
        }
        intent.removeExtra(DarkyActivity.EXTRA_COMMAND);
        intent.removeExtra(DarkyActivity.EXTRA_TOKEN);
        if (command == null || command.trim().isEmpty()) {
            return;
        }
        SharedPreferences prefs = activity.getSharedPreferences(DarkyActivity.PREFS, Context.MODE_PRIVATE);
        if (!prefs.getBoolean(DarkyActivity.PREF_RC_ENABLED, false)) {
            return;
        }
        String expected = prefs.getString(DarkyActivity.PREF_RC_TOKEN, "");
        if (expected == null || expected.isEmpty() || !DarkyActivity.tokensEqual(expected, token)) {
            return;
        }
        try {
            activity.deliverRcCommand(command);
        } catch (UnsatisfiedLinkError ignored) {
            // Native library is not loaded yet.
        }
    }

    /** Called from Rust through JNI (on the Java main thread). */
    static void requestNotificationPermissionIfNeeded(DarkyActivity activity) {
        if (Build.VERSION.SDK_INT < 33 || activity.notificationPermissionRequested) {
            return;
        }
        if (activity.checkSelfPermission(DarkyActivity.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED) {
            return;
        }
        activity.notificationPermissionRequested = true;
        activity.requestPermissions(new String[]{DarkyActivity.POST_NOTIFICATIONS}, DarkyActivity.REQUEST_NOTIFICATIONS);
    }

    /** Called from Rust through JNI when the user taps "Allow notifications". */
    static void requestNotificationPermission(DarkyActivity activity) {
        if (Build.VERSION.SDK_INT < 33) {
            return;
        }
        if (activity.checkSelfPermission(DarkyActivity.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED) {
            return;
        }
        if (!activity.notificationPermissionRequested) {
            activity.notificationPermissionRequested = true;
            activity.requestPermissions(new String[]{DarkyActivity.POST_NOTIFICATIONS}, DarkyActivity.REQUEST_NOTIFICATIONS);
            return;
        }
        // Android stops showing the runtime dialog after a denial; send the
        // user to the app's notification settings instead.
        Intent settings = new Intent(android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS);
        settings.putExtra(android.provider.Settings.EXTRA_APP_PACKAGE, activity.getPackageName());
        try {
            activity.startActivity(settings);
        } catch (RuntimeException ignored) {
            // No settings activity available on this device.
        }
    }

    static void registerNetworkCallback(DarkyActivity activity) {
        if (activity.networkCallback != null) {
            return;
        }
        try {
            activity.connectivityManager =
                    (ConnectivityManager) activity.getSystemService(Context.CONNECTIVITY_SERVICE);
            if (activity.connectivityManager == null) {
                return;
            }
            activity.networkCallback = new ConnectivityManager.NetworkCallback() {
                @Override
                public void onAvailable(Network network) {
                    activity.notifyNetworkChanged();
                }

                @Override
                public void onLost(Network network) {
                    activity.notifyNetworkChanged();
                }

                @Override
                public void onCapabilitiesChanged(
                        Network network, NetworkCapabilities capabilities) {
                    activity.notifyNetworkChanged();
                }

                @Override
                public void onLinkPropertiesChanged(
                        Network network, android.net.LinkProperties linkProperties) {
                    activity.notifyNetworkChanged();
                }
            };
            NetworkRequest request = new NetworkRequest.Builder()
                    .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
                    .build();
            activity.connectivityManager.registerNetworkCallback(request, activity.networkCallback);
        } catch (RuntimeException ignored) {
            activity.networkCallback = null;
        }
    }

    static void reportForegroundState(DarkyActivity activity, String reason) {
        boolean foreground = activity.activityResumed && activity.windowFocused;
        Window window = activity.getWindow();
        View decor = window != null ? window.peekDecorView() : null;
        boolean decorFocused = decor != null && decor.isFocused();
        boolean decorHasWindowFocus = decor != null && decor.hasWindowFocus();
        Log.i(
                "DarkyActivity",
                reason
                        + ": resumed="
                        + activity.activityResumed
                        + " windowFocused="
                        + activity.windowFocused
                        + " hasWindowFocus="
                        + activity.hasWindowFocus()
                        + " decorFocused="
                        + decorFocused
                        + " decorHasWindowFocus="
                        + decorHasWindowFocus
                        + " foreground="
                        + foreground);
        try {
            activity.dispatchForegroundChanged(foreground);
        } catch (UnsatisfiedLinkError err) {
            Log.w("DarkyActivity", "nativeOnForegroundChanged unavailable during " + reason, err);
        }
    }

    /** Wait for Rust teardown before terminating; bounded by a timeout. */
    static void scheduleProcessKillAfterTeardown(DarkyActivity activity) {
        if (!activity.killScheduled.compareAndSet(false, true)) {
            return;
        }
        final android.os.Handler handler =
                new android.os.Handler(Looper.getMainLooper());
        final long deadline = SystemClock.elapsedRealtime() + 5000L;
        handler.post(new Runnable() {
            @Override
            public void run() {
                if (activity.nativeTeardownComplete
                        || SystemClock.elapsedRealtime() >= deadline) {
                    android.os.Process.killProcess(
                            android.os.Process.myPid());
                } else {
                    handler.postDelayed(this, 25L);
                }
            }
        });
    }

    /** Maximum time to wait for native teardown before terminating. */
    static final long RELAUNCH_TEARDOWN_MAX_WAIT_MS = 600L;
    /** Alarm delay: strictly longer than the maximum teardown wait. */
    static final long RELAUNCH_ALARM_DELAY_MS = 1000L;

    static boolean relaunchKillReached(
            boolean teardownDone, long elapsedMs, long maxWaitMs) {
        return teardownDone || elapsedMs >= maxWaitMs;
    }

    /**
     * Called from Rust when an Activity was recreated in a process whose winit
     * EventLoop cannot be reused. Schedules a fresh-process launch through the
     * system AlarmManager and terminates this process.
     */
    static void relaunchFreshProcess(DarkyActivity activity) {
        activity.runOnUiThread(new Runnable() {
            @Override
            public void run() {
                Intent intent = new Intent(activity, DarkyActivity.class);
                intent.setAction(Intent.ACTION_MAIN);
                intent.addCategory(Intent.CATEGORY_LAUNCHER);
                intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK
                        | Intent.FLAG_ACTIVITY_CLEAR_TASK);
                // Dedicated request code outside the notification ranges (0-3,
                // 3000 + hash & 0x0fff) to avoid PendingIntent collisions with
                // DarkyNotifications.
                PendingIntent restart = PendingIntent.getActivity(
                        activity,
                        9001,
                        intent,
                        PendingIntent.FLAG_CANCEL_CURRENT
                                | PendingIntent.FLAG_IMMUTABLE);
                AlarmManager alarms =
                        (AlarmManager) activity.getSystemService(Context.ALARM_SERVICE);
                if (alarms != null) {
                    alarms.set(
                            AlarmManager.ELAPSED_REALTIME,
                            SystemClock.elapsedRealtime() + RELAUNCH_ALARM_DELAY_MS,
                            restart);
                }
                DarkyNotifications.postRelaunchNotification(activity);
                activity.stopService(new Intent(activity, DarkyService.class));
                activity.finishAndRemoveTask();
                final long killStart = SystemClock.elapsedRealtime();
                final android.os.Handler handler =
                        new android.os.Handler(Looper.getMainLooper());
                handler.post(new Runnable() {
                    @Override
                    public void run() {
                        long elapsed = SystemClock.elapsedRealtime() - killStart;
                        if (relaunchKillReached(
                                activity.nativeTeardownComplete,
                                elapsed,
                                RELAUNCH_TEARDOWN_MAX_WAIT_MS)) {
                            android.os.Process.killProcess(
                                    android.os.Process.myPid());
                        } else {
                            handler.postDelayed(this, 25L);
                        }
                    }
                });
            }
        });
    }
}
