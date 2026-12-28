package dev.darky.darky;

import android.app.Notification;
import android.app.NotificationManager;
import android.app.Service;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.PowerManager;

/** Persistent foreground service that keeps the Debian/proot session alive. */
public class DarkyService extends Service {
    static final String ACTION_START = "dev.darky.darky.action.START";
    static final String ACTION_TOGGLE_WAKELOCK = "dev.darky.darky.action.TOGGLE_WAKELOCK";
    static final String ACTION_SET_WAKELOCK = "dev.darky.darky.action.SET_WAKELOCK";
    static final String ACTION_EXIT = "dev.darky.darky.action.EXIT";
    static final String EXTRA_ENABLE = "enable";

    private static volatile boolean running;
    private static volatile DarkyService activeInstance;
    private PowerManager.WakeLock wakeLock;
    private boolean wakeLockRequested;
    private boolean foreground;

    static boolean isRunning() {
        return running;
    }

    /**
     * Apply a wake-lock change directly to the live foreground service. This
     * avoids a background startForegroundService() call on Android 12+, where
     * apps targeting API 31+ can be rejected while backgrounded.
     */
    static boolean updateWakeLock(final boolean enable) {
        final DarkyService service = activeInstance;
        if (service == null) {
            return false;
        }
        Runnable update = new Runnable() {
            @Override
            public void run() {
                if (activeInstance != service) {
                    return;
                }
                service.setWakeLock(enable);
                service.enterForeground();
            }
        };
        if (Looper.myLooper() == Looper.getMainLooper()) {
            update.run();
        } else {
            new Handler(Looper.getMainLooper()).post(update);
        }
        return true;
    }

    @Override
    public void onCreate() {
        super.onCreate();
        running = true;
        activeInstance = this;
        DarkyNotifications.ensureChannels(this);
    }

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        String action = intent != null ? intent.getAction() : ACTION_START;
        if (ACTION_EXIT.equals(action)) {
            setWakeLock(false);
            foreground = false;
            DarkyNotifications.cancelSession(this);
            stopForeground(true);
            stopSelf();
            return START_NOT_STICKY;
        }
        if (ACTION_TOGGLE_WAKELOCK.equals(action)) {
            setWakeLock(!wakeLockRequested);
        } else if (ACTION_SET_WAKELOCK.equals(action) && intent != null) {
            setWakeLock(intent.getBooleanExtra(EXTRA_ENABLE, false));
        }
        if (!enterForeground()) {
            // Android 12+ can reject a background foreground-service start;
            // leave the process alive but do not claim a foreground state.
            return START_NOT_STICKY;
        }
        // The session cannot outlive the native process; do not resurrect a
        // notification-only service after the OS kills the process.
        return START_NOT_STICKY;
    }

    private boolean enterForeground() {
        Notification notification =
                DarkyNotifications.buildSessionNotification(this, wakeLockRequested);
        if (foreground) {
            // The service is already foreground. On Android 14-16 calling
            // startForeground() again while the app is backgrounded can throw
            // ForegroundServiceStartNotAllowedException and previously caused
            // stopSelf() when toggling the wake lock from the notification.
            // Updating the existing notification in place is always safe.
            try {
                NotificationManager manager =
                        getSystemService(NotificationManager.class);
                if (manager != null) {
                    manager.notify(
                            DarkyNotifications.NOTIFICATION_SESSION, notification);
                }
            } catch (RuntimeException ignored) {
                // Notification service unavailable; keep the service alive.
            }
            return true;
        }
        try {
            if (Build.VERSION.SDK_INT >= 34) {
                startForeground(
                        DarkyNotifications.NOTIFICATION_SESSION,
                        notification,
                        ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE);
            } else {
                startForeground(DarkyNotifications.NOTIFICATION_SESSION, notification);
            }
            foreground = true;
            return true;
        } catch (RuntimeException err) {
            // ForegroundServiceStartNotAllowedException / SecurityException:
            // do not keep a service alive that failed to enter the foreground.
            stopSelf();
            return false;
        }
    }

    private void setWakeLock(boolean enable) {
        wakeLockRequested = enable;
        if (enable) {
            if (wakeLock == null) {
                PowerManager manager = (PowerManager) getSystemService(POWER_SERVICE);
                if (manager != null) {
                    wakeLock = manager.newWakeLock(
                            PowerManager.PARTIAL_WAKE_LOCK, "darky:wake-lock");
                    wakeLock.setReferenceCounted(false);
                }
            }
            if (wakeLock != null && !wakeLock.isHeld()) {
                wakeLock.acquire();
            }
        } else if (wakeLock != null && wakeLock.isHeld()) {
            wakeLock.release();
        }
    }

    @Override
    public void onDestroy() {
        running = false;
        foreground = false;
        if (activeInstance == this) {
            activeInstance = null;
        }
        setWakeLock(false);
        stopForeground(true);
        DarkyNotifications.cancelSession(this);
        super.onDestroy();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
