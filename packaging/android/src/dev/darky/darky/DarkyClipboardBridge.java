package dev.darky.darky;

import android.content.ClipData;
import android.content.ClipDescription;
import android.content.ClipboardManager;
import android.content.Context;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;

/** Package-private helper that bridges DarkyActivity clipboard state. */
final class DarkyClipboardBridge {
    private DarkyClipboardBridge() {}

    static ClipboardManager clipboardManager(DarkyActivity activity) {
        return (ClipboardManager) activity.getSystemService(Context.CLIPBOARD_SERVICE);
    }

    static void registerClipboardListener(DarkyActivity activity) {
        if (activity.clipboardListener != null) {
            return;
        }
        try {
            ClipboardManager manager = clipboardManager(activity);
            if (manager == null) {
                return;
            }
            activity.clipboardListener = new ClipboardManager.OnPrimaryClipChangedListener() {
                @Override
                public void onPrimaryClipChanged() {
                    refreshClipboardCache(activity);
                }
            };
            manager.addPrimaryClipChangedListener(activity.clipboardListener);
        } catch (RuntimeException ignored) {
            activity.clipboardListener = null;
        }
    }

    /** Whether a ClipDescription's MIME types should be coerced to text. */
    static boolean shouldCoerceClipMimeTypes(String[] mimeTypes) {
        if (mimeTypes == null) {
            return false;
        }
        for (String mimeType : mimeTypes) {
            if (mimeType != null && mimeType.startsWith("text/")) {
                return true;
            }
        }
        return false;
    }

    /**
     * Read clipboard text on the UI thread and cache it for lock-free JNI
     * reads. Must be called on the main thread.
     */
    static void refreshClipboardCache(DarkyActivity activity) {
        if (!activity.activityResumed || !activity.windowFocused) {
            activity.cachedClipboardText = null;
            return;
        }
        try {
            ClipboardManager manager = clipboardManager(activity);
            if (manager == null) {
                return;
            }
            ClipData clip = manager.getPrimaryClip();
            if (clip == null) {
                activity.cachedClipboardText = null;
                return;
            }
            ClipDescription description = clip.getDescription();
            String[] mimeTypes = new String[0];
            if (description != null) {
                int mimeCount = description.getMimeTypeCount();
                mimeTypes = new String[mimeCount];
                for (int i = 0; i < mimeCount; i++) {
                    mimeTypes[i] = description.getMimeType(i);
                }
            }
            boolean allowCoercion = shouldCoerceClipMimeTypes(mimeTypes);
            String value = null;
            int count = clip.getItemCount();
            for (int i = 0; i < count; i++) {
                ClipData.Item item = clip.getItemAt(i);
                if (item == null) {
                    continue;
                }
                CharSequence text = item.getText();
                if (text == null && allowCoercion) {
                    try {
                        text = item.coerceToText(activity);
                    } catch (RuntimeException ignored) {
                        // Fall through to the next item.
                    }
                }
                if (text != null) {
                    value = text.toString();
                    break;
                }
            }
            activity.cachedClipboardText = value;
        } catch (RuntimeException ignored) {
            // Android 10+ can deny reads while the app is unfocused.
        }
    }

    /** Called from Rust through JNI. Queues a plain-text clipboard write. */
    static void clipboardStoreText(DarkyActivity activity, final String text) {
        if (text == null) {
            return;
        }
        // Update the cache immediately so an immediate clipboard-get from the
        // calling thread observes the pending write instead of a stale value.
        // Never retain clipboard text while backgrounded or unfocused.
        final boolean foreground = activity.activityResumed && activity.windowFocused;
        activity.cachedClipboardText = foreground ? text : null;
        activity.runOnUiThread(new Runnable() {
            @Override
            public void run() {
                try {
                    ClipboardManager manager = clipboardManager(activity);
                    if (manager == null) {
                        return;
                    }
                    manager.setPrimaryClip(ClipData.newPlainText("Darky", text));
                    activity.cachedClipboardText = (activity.activityResumed && activity.windowFocused) ? text : null;
                } catch (RuntimeException ignored) {
                    // Clipboard service unavailable or denied.
                }
            }
        });
    }

    /** Called from Rust through JNI. Returns the last UI-thread clipboard snapshot. */
    static String clipboardLoadText(DarkyActivity activity) {
        if (!activity.activityResumed || !activity.windowFocused) {
            activity.cachedClipboardText = null;
            return null;
        }
        return activity.cachedClipboardText;
    }

    /** Called from Rust through JNI for Kitty OSC 5522 image/png writes. */
    static void clipboardStoreImage(DarkyActivity activity, final byte[] png) {
        if (png == null || png.length == 0) {
            return;
        }
        // Clear the text cache immediately so an immediate clipboard-get does
        // not race the background write.
        activity.cachedClipboardText = null;
        try {
            activity.imageClipboardExecutor.execute(new Runnable() {
                @Override
                public void run() {
                    File cacheDir = activity.getCacheDir();
                    if (cacheDir == null) {
                        return;
                    }
                    File temp = null;
                    try {
                        temp = File.createTempFile("clip-", ".png", cacheDir);
                        try (FileOutputStream out = new FileOutputStream(temp)) {
                            out.write(png);
                        }
                        File target = new File(cacheDir, DarkyClipboardProvider.FILE_NAME);
                        Files.move(
                                temp.toPath(),
                                target.toPath(),
                                StandardCopyOption.REPLACE_EXISTING);
                        temp = null;
                    } catch (IOException | RuntimeException ignored) {
                        if (temp != null) {
                            temp.delete();
                        }
                        return;
                    }
                    activity.runOnUiThread(new Runnable() {
                        @Override
                        public void run() {
                            try {
                                android.net.Uri uri = new android.net.Uri.Builder()
                                        .scheme("content")
                                        .authority(DarkyClipboardProvider.AUTHORITY)
                                        .appendPath(DarkyClipboardProvider.FILE_NAME)
                                        .build();
                                ClipData clip = ClipData.newUri(
                                        activity.getContentResolver(), "Darky image", uri);
                                ClipboardManager manager = clipboardManager(activity);
                                if (manager != null) {
                                    manager.setPrimaryClip(clip);
                                    activity.cachedClipboardText = null;
                                }
                            } catch (RuntimeException ignored) {
                                // Clipboard service unavailable or denied.
                            }
                        }
                    });
                }
            });
        } catch (RuntimeException ignored) {
            // Executor is shutting down with the process.
        }
    }

    static void clearClipboardCache(DarkyActivity activity) {
        activity.cachedClipboardText = null;
    }

    static void unregisterListener(DarkyActivity activity) {
        if (activity.clipboardListener != null) {
            try {
                ClipboardManager manager = clipboardManager(activity);
                if (manager != null) {
                    manager.removePrimaryClipChangedListener(activity.clipboardListener);
                }
            } catch (RuntimeException ignored) {
                // Callback was already unregistered by the framework.
            }
            activity.clipboardListener = null;
        }
    }
}
