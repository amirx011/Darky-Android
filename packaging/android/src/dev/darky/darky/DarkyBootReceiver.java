package dev.darky.darky;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.os.Build;

/** Optional start-on-boot support controlled by a Settings preference. */
public class DarkyBootReceiver extends BroadcastReceiver {
    @Override
    public void onReceive(Context context, Intent intent) {
        if (context == null || intent == null) {
            return;
        }
        if (!Intent.ACTION_BOOT_COMPLETED.equals(intent.getAction())) {
            return;
        }
        SharedPreferences prefs =
                context.getSharedPreferences(DarkyActivity.PREFS, Context.MODE_PRIVATE);
        if (!prefs.getBoolean(DarkyActivity.PREF_BOOT_ENABLED, false)) {
            return;
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            // Android 10+ silently blocks background activity starts from a
            // boot receiver unless SYSTEM_ALERT_WINDOW is granted. Post a
            // user-tappable launch notification instead.
            DarkyNotifications.postBootNotification(context);
            return;
        }
        Intent launch = new Intent(context, DarkyActivity.class);
        launch.setAction(Intent.ACTION_MAIN);
        launch.addCategory(Intent.CATEGORY_LAUNCHER);
        launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK
                | Intent.FLAG_ACTIVITY_SINGLE_TOP
                | Intent.FLAG_ACTIVITY_CLEAR_TOP);
        try {
            context.startActivity(launch);
        } catch (RuntimeException ignored) {
            // Older releases can still block background activity starts.
            DarkyNotifications.postBootNotification(context);
        }
    }
}
