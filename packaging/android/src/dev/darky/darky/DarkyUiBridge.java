package dev.darky.darky;

import android.content.Context;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.view.PointerIcon;
import android.view.View;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsController;

/** Package-private helper for dialogs, haptics, bell, pointer and system bars. */
final class DarkyUiBridge {
    private DarkyUiBridge() {}

    /** Called from Rust through JNI for helper `dialog`. */
    static void showDialog(DarkyActivity activity, final String title, final String message) {
        activity.runOnUiThread(new Runnable() {
            @Override
            public void run() {
                try {
                    int style = activity.systemBarsLight
                            ? R.style.DarkyDialogLight
                            : R.style.DarkyDialogDark;
                    new android.app.AlertDialog.Builder(activity, style)
                            .setTitle(title == null || title.isEmpty() ? "Darky" : title)
                            .setMessage(message == null ? "" : message)
                            .setPositiveButton(activity.getString(R.string.dialog_ok), null)
                            .show();
                } catch (RuntimeException ignored) {
                    // Activity is finishing or no UI thread window is available.
                }
            }
        });
    }

    /** Called from Rust through JNI for the remote-control vibrate command. */
    static void vibrate(DarkyActivity activity, long ms) {
        final long duration = Math.max(1L, Math.min(ms, 5000L));
        try {
            android.os.Vibrator vibrator;
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                android.os.VibratorManager manager =
                        (android.os.VibratorManager) activity.getSystemService(Context.VIBRATOR_MANAGER_SERVICE);
                vibrator = manager != null ? manager.getDefaultVibrator() : null;
            } else {
                vibrator = (android.os.Vibrator) activity.getSystemService(Context.VIBRATOR_SERVICE);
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
    static void triggerBell(DarkyActivity activity, int mode) {
        if (mode == 1) {
            try {
                android.os.Vibrator vibrator;
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                    android.os.VibratorManager manager =
                            (android.os.VibratorManager) activity.getSystemService(Context.VIBRATOR_MANAGER_SERVICE);
                    vibrator = manager != null ? manager.getDefaultVibrator() : null;
                } else {
                    vibrator = (android.os.Vibrator) activity.getSystemService(Context.VIBRATOR_SERVICE);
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
            long prev = activity.lastAudibleBellMs.get();
            if (now - prev < 150L || !activity.lastAudibleBellMs.compareAndSet(prev, now)) {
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

    static int pointerIconType(int icon) {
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
    static void setPointerIcon(DarkyActivity activity, final int icon) {
        activity.runOnUiThread(new Runnable() {
            @Override
            public void run() {
                Window window = activity.getWindow();
                if (window == null) {
                    return;
                }
                try {
                    PointerIcon pointer = PointerIcon.getSystemIcon(
                            activity, pointerIconType(icon));
                    window.getDecorView().setPointerIcon(pointer);
                } catch (RuntimeException ignored) {
                    // Pointer icons are only meaningful for mouse/DeX pointers.
                }
            }
        });
    }

    /** Called from Rust through JNI when the resolved light/dark theme changes. */
    static void setSystemBarsLight(DarkyActivity activity, final boolean light) {
        activity.systemBarsLight = light;
        activity.runOnUiThread(new Runnable() {
            @Override
            public void run() {
                applySystemBarsLight(activity);
            }
        });
    }

    static void applySystemBarsLight(DarkyActivity activity) {
        Window window = activity.getWindow();
        if (window == null) {
            return;
        }
        boolean light = activity.systemBarsLight;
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
    static void setImmersiveFullscreen(DarkyActivity activity, final boolean enabled) {
        activity.runOnUiThread(new Runnable() {
            @Override
            public void run() {
                Window window = activity.getWindow();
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
                    applySystemBarsLight(activity);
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
                if (activity.systemBarsLight) {
                    flags |= View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR
                            | View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;
                }
                decor.setSystemUiVisibility(flags);
                applySystemBarsLight(activity);
            }
        });
    }
}
