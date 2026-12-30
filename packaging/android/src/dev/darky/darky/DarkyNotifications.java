package dev.darky.darky;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.os.Build;

import java.security.SecureRandom;
import java.util.concurrent.atomic.AtomicInteger;

/** Notification channels and builders shared by the activity and service. */
final class DarkyNotifications {
    static final String CHANNEL_SESSION = "darky_session";
    static final String CHANNEL_MESSAGES = "darky_msg_default";
    static final String CHANNEL_MESSAGES_LOW = "darky_msg_low";
    static final String CHANNEL_MESSAGES_DEFAULT = "darky_msg_default";
    static final String CHANNEL_MESSAGES_HIGH = "darky_msg_high";
    static final int NOTIFICATION_SESSION = 1001;
    static final int NOTIFICATION_RELAUNCH = 1002;
    private static final int NOTIFICATION_MESSAGE_BASE = 2000;
    private static final int NOTIFICATION_MESSAGE_SPAN = 64;
    private static final int NOTIFICATION_CUSTOM_BASE = 10000;
    private static final AtomicInteger nextMessageId = new AtomicInteger(0);
    private static final String PREFS_INTERNAL = "darky_internal";
    private static final String PREF_INTERNAL_NONCE = "internal_nonce";
    /**
     * 128-bit secret authenticating internal notification intents. Persisted
     * across process restarts so a notification's Exit/Open PendingIntent
     * remains valid even after the previous process has exited.
     */
    static volatile String INTERNAL_NONCE = generateInternalNonce();

    private DarkyNotifications() {}

    /**
     * Load the persisted nonce or persist the freshly generated one. Must be
     * called before validating internal intents or building notifications.
     */
    static synchronized String ensureInternalNonce(Context context) {
        if (context == null) {
            return INTERNAL_NONCE;
        }
        Context appContext = context.getApplicationContext();
        Context target = appContext != null ? appContext : context;
        SharedPreferences prefs = target.getSharedPreferences(
                PREFS_INTERNAL, Context.MODE_PRIVATE);
        String stored = prefs.getString(PREF_INTERNAL_NONCE, null);
        if (stored != null && stored.length() == 32) {
            INTERNAL_NONCE = stored;
        } else {
            prefs.edit().putString(PREF_INTERNAL_NONCE, INTERNAL_NONCE).commit();
        }
        return INTERNAL_NONCE;
    }

    /** Remove the ongoing session notification immediately. */
    static void cancelSession(Context context) {
        if (context == null) {
            return;
        }
        NotificationManager manager = context.getSystemService(NotificationManager.class);
        if (manager != null) {
            manager.cancel(NOTIFICATION_SESSION);
        }
    }

    private static String generateInternalNonce() {
        byte[] bytes = new byte[16];
        new SecureRandom().nextBytes(bytes);
        final char[] hex = "0123456789abcdef".toCharArray();
        char[] out = new char[bytes.length * 2];
        for (int i = 0; i < bytes.length; i++) {
            int value = bytes[i] & 0xff;
            out[i * 2] = hex[value >>> 4];
            out[i * 2 + 1] = hex[value & 0x0f];
        }
        return new String(out);
    }

    static void ensureChannels(Context context) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) {
            return;
        }
        NotificationManager manager = context.getSystemService(NotificationManager.class);
        if (manager == null) {
            return;
        }
        NotificationChannel session = new NotificationChannel(
                CHANNEL_SESSION,
                "Darky session",
                NotificationManager.IMPORTANCE_LOW);
        session.setDescription("Keeps the Darky terminal session alive in the background");
        session.setShowBadge(false);
        session.enableVibration(false);
        session.setSound(null, null);
        manager.createNotificationChannel(session);

        NotificationChannel low = new NotificationChannel(
                CHANNEL_MESSAGES_LOW,
                "Terminal notifications (low)",
                NotificationManager.IMPORTANCE_LOW);
        low.setDescription("Low urgency notifications requested by programs running inside Darky");
        manager.createNotificationChannel(low);

        NotificationChannel normal = new NotificationChannel(
                CHANNEL_MESSAGES_DEFAULT,
                "Terminal notifications",
                NotificationManager.IMPORTANCE_DEFAULT);
        normal.setDescription("Notifications requested by programs running inside Darky");
        manager.createNotificationChannel(normal);

        NotificationChannel high = new NotificationChannel(
                CHANNEL_MESSAGES_HIGH,
                "Terminal notifications (urgent)",
                NotificationManager.IMPORTANCE_HIGH);
        high.setDescription("Urgent notifications requested by programs running inside Darky");
        manager.createNotificationChannel(high);
    }

    private static PendingIntent openActivity(Context context, int requestCode) {
        return openActivity(context, requestCode, null);
    }

    private static PendingIntent openActivity(Context context, int requestCode, String notificationId) {
        Intent open = new Intent(context, DarkyActivity.class);
        open.setFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP | Intent.FLAG_ACTIVITY_CLEAR_TOP);
        if (notificationId != null) {
            open.setAction(DarkyActivity.ACTION_NOTIFICATION_CLICK);
            open.putExtra(DarkyActivity.EXTRA_NOTIFICATION_ID, notificationId);
        }
        open.putExtra(DarkyActivity.EXTRA_INTERNAL_NONCE, ensureInternalNonce(context));
        return PendingIntent.getActivity(
                context,
                requestCode,
                open,
                PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
    }

    private static int smallIcon(Context context) {
        int id = context.getResources()
                .getIdentifier("ic_stat_darky", "drawable", context.getPackageName());
        if (id != 0) {
            return id;
        }
        return context.getApplicationInfo().icon;
    }

    static Notification buildSessionNotification(Context context, boolean wakeLock) {
        ensureChannels(context);
        PendingIntent contentIntent = openActivity(context, 0);

        Intent exit = new Intent(context, DarkyActivity.class);
        exit.setAction(DarkyActivity.ACTION_EXIT);
        exit.putExtra(DarkyActivity.EXTRA_INTERNAL_NONCE, ensureInternalNonce(context));
        exit.setFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP | Intent.FLAG_ACTIVITY_CLEAR_TOP);
        PendingIntent exitIntent = PendingIntent.getActivity(
                context,
                1,
                exit,
                PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);

        Intent wake = new Intent(context, DarkyService.class);
        wake.setAction(DarkyService.ACTION_TOGGLE_WAKELOCK);
        PendingIntent wakeIntent = PendingIntent.getService(
                context,
                2,
                wake,
                PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);

        Notification.Builder builder = Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                ? new Notification.Builder(context, CHANNEL_SESSION)
                : new Notification.Builder(context);
        builder.setSmallIcon(smallIcon(context))
                .setContentTitle("Darky")
                .setContentText(wakeLock
                        ? "Session active - wake lock held"
                        : "Session active")
                .setContentIntent(contentIntent)
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .setShowWhen(false)
                .setVisibility(Notification.VISIBILITY_PUBLIC)
                .setCategory(Notification.CATEGORY_SERVICE)
                .addAction(new Notification.Action.Builder(
                        0,
                        wakeLock ? "Release wake lock" : "Acquire wake lock",
                        wakeIntent).build())
                .addAction(new Notification.Action.Builder(
                        0,
                        "Exit",
                        exitIntent).build());
        return builder.build();
    }

    static void postMessage(Context context, String title, String body) {
        postMessage(context, title, body, null, 1);
    }

    /**
     * Ask the user to open Darky after boot. Android 10+ blocks background
     * activity launches from BOOT_COMPLETED receivers, so a user-tappable
     * notification is the reliable path on modern releases.
     */
    static void postBootNotification(Context context) {
        postMessage(context, "Darky", "Tap to open Darky", null, 1);
    }

    /**
     * Fallback for a scheduled process relaunch when AlarmManager background
     * activity launch restrictions block the alarm on Android 14-16.
     */
    /** Clear the relaunch fallback notification once Darky is launching. */
    static void cancelRelaunch(Context context) {
        if (context == null) {
            return;
        }
        try {
            NotificationManager manager = context.getSystemService(NotificationManager.class);
            if (manager != null) {
                manager.cancel(NOTIFICATION_RELAUNCH);
            }
        } catch (RuntimeException ignored) {
            // Notification service unavailable.
        }
    }

    static void postRelaunchNotification(Context context) {
        if (context == null) {
            return;
        }
        NotificationManager manager = context.getSystemService(NotificationManager.class);
        if (manager == null) {
            return;
        }
        try {
            ensureChannels(context);
            Intent open = new Intent(context, DarkyActivity.class);
            open.setAction(Intent.ACTION_MAIN);
            open.addCategory(Intent.CATEGORY_LAUNCHER);
            open.setFlags(Intent.FLAG_ACTIVITY_NEW_TASK
                    | Intent.FLAG_ACTIVITY_CLEAR_TASK);
            PendingIntent contentIntent = PendingIntent.getActivity(
                    context,
                    9002,
                    open,
                    PendingIntent.FLAG_CANCEL_CURRENT | PendingIntent.FLAG_IMMUTABLE);
            Notification.Builder builder = Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                    ? new Notification.Builder(context, CHANNEL_MESSAGES_DEFAULT)
                    : new Notification.Builder(context);
            builder.setSmallIcon(smallIcon(context))
                    .setContentTitle("Darky")
                    .setContentText("Tap to reopen Darky")
                    .setContentIntent(contentIntent)
                    .setAutoCancel(true)
                    .setShowWhen(false);
            manager.notify(NOTIFICATION_RELAUNCH, builder.build());
        } catch (RuntimeException ignored) {
            // POST_NOTIFICATIONS not granted or notification service unavailable.
        }
    }

    static void postMessage(
            Context context,
            String title,
            String body,
            String notificationId,
            int urgency) {
        NotificationManager manager = context.getSystemService(NotificationManager.class);
        if (manager == null) {
            return;
        }
        ensureChannels(context);
        String safeTitle = title == null || title.trim().isEmpty() ? "Darky" : title;
        String safeBody = body == null ? "" : body;
        String channel = urgency <= 0
                ? CHANNEL_MESSAGES_LOW
                : (urgency >= 2 ? CHANNEL_MESSAGES_HIGH : CHANNEL_MESSAGES_DEFAULT);
        Notification.Builder builder = Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                ? new Notification.Builder(context, channel)
                : new Notification.Builder(context);
        builder.setSmallIcon(smallIcon(context))
                .setContentTitle(safeTitle)
                .setContentText(safeBody)
                .setStyle(new Notification.BigTextStyle().bigText(safeBody))
                .setVisibility(Notification.VISIBILITY_PRIVATE)
                .setAutoCancel(true);
        // Guest titles/bodies may contain sensitive command output. Keep the
        // sensitive notification private and supply a redacted public version
        // for lock screens and other untrusted displays.
        Notification.Builder publicBuilder = Build.VERSION.SDK_INT >= Build.VERSION_CODES.O
                ? new Notification.Builder(context, channel)
                : new Notification.Builder(context);
        publicBuilder.setSmallIcon(smallIcon(context))
                .setContentTitle("Darky")
                .setContentText("New terminal notification")
                .setShowWhen(false)
                .setContentIntent(openActivity(context, 4));
        builder.setPublicVersion(publicBuilder.build());
        int requestCode = 3;
        int id;
        if (notificationId != null && !notificationId.isEmpty()) {
            requestCode = 3000 + (notificationId.hashCode() & 0x0fff);
            builder.setContentIntent(openActivity(context, requestCode, notificationId));
            id = customNotificationId(notificationId);
        } else {
            builder.setContentIntent(openActivity(context, requestCode));
            int seq = nextMessageId.getAndIncrement() & 0x7fffffff;
            id = NOTIFICATION_MESSAGE_BASE + (seq % NOTIFICATION_MESSAGE_SPAN);
        }
        try {
            manager.notify(id, builder.build());
        } catch (SecurityException ignored) {
            // POST_NOTIFICATIONS has not been granted (Android 13+).
        }
    }

    private static int customNotificationId(String notificationId) {
        return NOTIFICATION_CUSTOM_BASE + (notificationId.hashCode() & 0x3fff);
    }

    /** Cancel a notification previously posted with an explicit id. */
    static void cancelMessage(Context context, String notificationId) {
        if (notificationId == null || notificationId.isEmpty()) {
            return;
        }
        NotificationManager manager = context.getSystemService(NotificationManager.class);
        if (manager == null) {
            return;
        }
        try {
            manager.cancel(customNotificationId(notificationId));
        } catch (RuntimeException ignored) {
            // Notification service unavailable.
        }
    }
}
