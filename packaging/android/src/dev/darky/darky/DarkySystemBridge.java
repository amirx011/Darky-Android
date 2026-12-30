package dev.darky.darky;

import android.app.ActivityManager;
import android.app.ApplicationExitInfo;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.SharedPreferences;
import android.net.ConnectivityManager;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.Uri;
import android.os.BatteryManager;
import android.os.Build;
import android.os.PowerManager;
import android.provider.Settings;
import java.util.List;
import java.util.Locale;

/** Package-private helper for Android system services and device status. */
final class DarkySystemBridge {
    private DarkySystemBridge() {}

    /** Called from Rust through JNI to read the start-on-boot preference. */
    static boolean isBootEnabled(DarkyActivity activity) {
        SharedPreferences prefs = activity.getSharedPreferences(DarkyActivity.PREFS, Context.MODE_PRIVATE);
        return prefs.getBoolean(DarkyActivity.PREF_BOOT_ENABLED, false);
    }

    /** Called from Rust through JNI to toggle start-on-boot. */
    static void setBootEnabled(DarkyActivity activity, boolean enabled) {
        SharedPreferences prefs = activity.getSharedPreferences(DarkyActivity.PREFS, Context.MODE_PRIVATE);
        prefs.edit().putBoolean(DarkyActivity.PREF_BOOT_ENABLED, enabled).apply();
    }

    /** Called from Rust through JNI to open battery optimization settings. */
    static void openBatteryOptimizationSettings(DarkyActivity activity) {
        activity.runOnUiThread(new Runnable() {
            @Override
            public void run() {
                try {
                    activity.startActivity(new Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS));
                } catch (RuntimeException err) {
                    try {
                        activity.startActivity(new Intent(
                                Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                                Uri.parse("package:" + activity.getPackageName())));
                    } catch (RuntimeException ignored) {
                        // No settings activity available on this device.
                    }
                }
            }
        });
    }

    static String exitReasonName(int reason) {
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
    static String diagnosticsReport(DarkyActivity activity) {
        StringBuilder out = new StringBuilder();
        out.append("Android SDK: ").append(Build.VERSION.SDK_INT).append('\n');
        try {
            PowerManager power = (PowerManager) activity.getSystemService(Context.POWER_SERVICE);
            boolean unrestricted = power != null
                    && power.isIgnoringBatteryOptimizations(activity.getPackageName());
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
                        activity.getContentResolver(),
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
                        (ActivityManager) activity.getSystemService(Context.ACTIVITY_SERVICE);
                List<ApplicationExitInfo> exits = manager != null
                        ? manager.getHistoricalProcessExitReasons(
                                activity.getPackageName(), 0, 8)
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
    static void startSessionService(DarkyActivity activity) {
        Intent intent = new Intent(activity, DarkyService.class);
        intent.setAction(DarkyService.ACTION_START);
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                activity.startForegroundService(intent);
            } else {
                activity.startService(intent);
            }
        } catch (RuntimeException ignored) {
            // Android 12+ may reject a foreground-service start while the
            // activity is not visible; the app keeps running in front.
        }
    }

    /** Called from Rust through JNI. */
    static void stopSessionService(DarkyActivity activity) {
        activity.stopService(new Intent(activity, DarkyService.class));
    }

    /** Called from Rust through JNI. */
    static void setSessionWakeLock(DarkyActivity activity, boolean enable) {
        if (!enable && !DarkyService.isRunning()) {
            return;
        }
        if (DarkyService.updateWakeLock(enable)) {
            return;
        }
        if (!enable) {
            return;
        }
        Intent intent = new Intent(activity, DarkyService.class);
        intent.setAction(DarkyService.ACTION_SET_WAKELOCK);
        intent.putExtra(DarkyService.EXTRA_ENABLE, enable);
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                activity.startForegroundService(intent);
            } else {
                activity.startService(intent);
            }
        } catch (RuntimeException ignored) {
            // Android 12+ may reject a background foreground-service start;
            // the live service path above handles the normal running case.
        }
    }

    /** Called from Rust through JNI for helper `battery-status`. */
    static String batteryStatus(DarkyActivity activity) {
        try {
            IntentFilter filter = new IntentFilter(Intent.ACTION_BATTERY_CHANGED);
            Intent intent;
            if (Build.VERSION.SDK_INT >= 33) {
                intent = activity.registerReceiver(null, filter, Context.RECEIVER_NOT_EXPORTED);
            } else {
                intent = activity.registerReceiver(null, filter);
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
    static String networkInfo(DarkyActivity activity) {
        try {
            ConnectivityManager manager =
                    (ConnectivityManager) activity.getSystemService(Context.CONNECTIVITY_SERVICE);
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
    static boolean mediaScan(DarkyActivity activity, String path) {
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
            if (!new java.io.File(target).isFile()) {
                return false;
            }
            android.media.MediaScannerConnection.scanFile(
                    activity.getApplicationContext(), new String[]{target}, null, null);
            return true;
        } catch (RuntimeException err) {
            return false;
        }
    }
}
