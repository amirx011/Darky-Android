package dev.darky.darky;

import android.content.ClipData;
import android.content.Context;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.provider.OpenableColumns;
import android.widget.Toast;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.nio.file.StandardCopyOption;
import java.util.function.LongSupplier;

/** Package-private helper for inbound share/import, picking and file sharing. */
final class DarkyShareBridge {
    private DarkyShareBridge() {}

    /** One active file-picker session tied to its Android request code. */
    static final class PickSession {
        final long requestId;
        final int activityRequestCode;
        final String destinationDir;

        PickSession(long requestId, int activityRequestCode, String destinationDir) {
            this.requestId = requestId;
            this.activityRequestCode = activityRequestCode;
            this.destinationDir = destinationDir;
        }
    }

    /** Per-request activity code in the safe 5103..=5358 slice. */
    static int pickActivityRequestCode(long requestId) {
        return DarkyActivity.REQUEST_PICK_FILE
                + (int) Math.floorMod(requestId - 1L, 256L);
    }

    static boolean fileEntryExists(File file) {
        return file.exists()
                || Files.exists(file.toPath(), LinkOption.NOFOLLOW_LINKS);
    }

    /** Clamp a filename to at most {@code maxBytes} UTF-8 bytes without splitting code points. */
    static String clampFileNameBytes(String name, int maxBytes) {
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
    static File createUniqueFile(File dir, String baseName) throws IOException {
        String safe = clampFileNameBytes(baseName, DarkyActivity.MAX_FILE_NAME_BYTES);
        if (safe.isEmpty()) {
            safe = "file";
        }
        for (int counter = 0; counter < 100000; counter++) {
            String candidate;
            if (counter == 0) {
                candidate = safe;
            } else {
                String prefix = counter + "-";
                int budget = DarkyActivity.MAX_FILE_NAME_BYTES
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

    static boolean moveIntoPlace(File temp, File target) {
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

    static File guestDownloadsDir(Context context) {
        File home = new File(context.getFilesDir(), "home");
        File dir = new File(home, "Downloads");
        if (!dir.isDirectory() && !dir.mkdirs()) {
            return null;
        }
        return dir;
    }

    static void handleSendIntent(DarkyActivity activity, Intent intent) {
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
            final Context appContext = activity.getApplicationContext();
            try {
                activity.pickExecutor.execute(new Runnable() {
                    @Override
                    public void run() {
                        saveSharedUri(activity, appContext, uri);
                    }
                });
            } catch (RuntimeException ignored) {
                // Executor is shutting down with the process.
            }
        } else if (text != null && (type == null || type.startsWith("text/"))) {
            final String content = text.toString();
            final Context appContext = activity.getApplicationContext();
            try {
                activity.pickExecutor.execute(new Runnable() {
                    @Override
                    public void run() {
                        saveSharedText(activity, appContext, content);
                    }
                });
            } catch (RuntimeException ignored) {
                // Executor is shutting down with the process.
            }
        }
    }

    static void showImportError(DarkyActivity activity, final int code) {
        final int message;
        if (code == DarkyActivity.IMPORT_TOO_LARGE) {
            message = R.string.import_too_large;
        } else if (code == DarkyActivity.IMPORT_NO_SPACE) {
            message = R.string.import_no_space;
        } else {
            message = R.string.import_failed;
        }
        activity.runOnUiThread(new Runnable() {
            @Override
            public void run() {
                try {
                    Toast.makeText(
                            activity.getApplicationContext(),
                            activity.getString(message),
                            Toast.LENGTH_LONG).show();
                } catch (RuntimeException ignored) {
                    // Toast can fail while the activity is finishing.
                }
            }
        });
    }

    static void saveSharedUri(DarkyActivity activity, Context context, Uri uri) {
        File dir = guestDownloadsDir(context);
        if (dir == null) {
            showImportError(activity, DarkyActivity.IMPORT_IO_ERROR);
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
            int status = DarkyActivity.copyWithLimit(in, out, DarkyActivity.MAX_IMPORT_BYTES, usableSpace);
            if (status != DarkyActivity.IMPORT_OK) {
                out.close();
                temp.delete();
                showImportError(activity, status);
                return;
            }
            out.getFD().sync();
        } catch (IOException | RuntimeException err) {
            temp.delete();
            showImportError(activity, DarkyActivity.IMPORT_IO_ERROR);
            return;
        }
        File target;
        try {
            target = createUniqueFile(dir, baseName);
        } catch (IOException | RuntimeException err) {
            temp.delete();
            showImportError(activity, DarkyActivity.IMPORT_IO_ERROR);
            return;
        }
        if (!moveIntoPlace(temp, target)) {
            showImportError(activity, DarkyActivity.IMPORT_IO_ERROR);
            return;
        }
        activity.notifySharedFile("/root/Downloads/" + target.getName());
    }

    static void saveSharedText(DarkyActivity activity, Context context, String text) {
        File dir = guestDownloadsDir(context);
        if (dir == null) {
            showImportError(activity, DarkyActivity.IMPORT_IO_ERROR);
            return;
        }
        final byte[] bytes = text.getBytes(StandardCharsets.UTF_8);
        if (bytes.length > DarkyActivity.MAX_SHARE_TEXT_BYTES) {
            showImportError(activity, DarkyActivity.IMPORT_TOO_LARGE);
            return;
        }
        if (dir.getUsableSpace() >= 0L
                && dir.getUsableSpace() < DarkyActivity.IMPORT_FREE_SPACE_RESERVE + bytes.length) {
            showImportError(activity, DarkyActivity.IMPORT_NO_SPACE);
            return;
        }
        File temp = new File(dir, ".darky-share-text-" + System.nanoTime() + ".part");
        try (FileOutputStream out = new FileOutputStream(temp)) {
            out.write(bytes);
            out.getFD().sync();
        } catch (IOException | RuntimeException err) {
            temp.delete();
            showImportError(activity, DarkyActivity.IMPORT_IO_ERROR);
            return;
        }
        File target;
        try {
            target = createUniqueFile(
                    dir, "shared-" + System.currentTimeMillis() + ".txt");
        } catch (IOException | RuntimeException err) {
            temp.delete();
            showImportError(activity, DarkyActivity.IMPORT_IO_ERROR);
            return;
        }
        if (!moveIntoPlace(temp, target)) {
            showImportError(activity, DarkyActivity.IMPORT_IO_ERROR);
            return;
        }
        activity.notifySharedFile("/root/Downloads/" + target.getName());
    }

    /** Called from Rust through JNI to share plain text via ACTION_SEND. */
    static void shareText(DarkyActivity activity, final String text) {
        if (text == null) {
            return;
        }
        activity.runOnUiThread(new Runnable() {
            @Override
            public void run() {
                Intent intent = new Intent(Intent.ACTION_SEND);
                intent.setType("text/plain");
                intent.putExtra(Intent.EXTRA_TEXT, text);
                try {
                    activity.startActivity(Intent.createChooser(intent, activity.getString(R.string.share)));
                } catch (RuntimeException ignored) {
                    // No activity can handle the share intent.
                }
            }
        });
    }

    static Uri sharedUri(String name) {
        return new Uri.Builder()
                .scheme("content")
                .authority(DarkyClipboardProvider.AUTHORITY)
                .appendPath(DarkyClipboardProvider.SHARED_DIR)
                .appendPath(name)
                .build();
    }

    /** Called from Rust through JNI to share a file copied into cache/shared. */
    static void shareFile(DarkyActivity activity, final String name) {
        if (name == null
                || name.isEmpty()
                || name.equals(".")
                || name.equals("..")
                || name.indexOf('/') >= 0
                || name.indexOf('\\') >= 0) {
            return;
        }
        activity.runOnUiThread(new Runnable() {
            @Override
            public void run() {
                Uri uri = sharedUri(name);
                Intent intent = new Intent(Intent.ACTION_SEND);
                intent.setType(DarkyClipboardProvider.mimeForName(name));
                intent.putExtra(Intent.EXTRA_STREAM, uri);
                intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
                intent.setClipData(ClipData.newUri(activity.getContentResolver(), name, uri));
                try {
                    activity.startActivity(Intent.createChooser(intent, activity.getString(R.string.share)));
                } catch (RuntimeException ignored) {
                    // No activity can handle the share intent.
                }
            }
        });
    }

    static String displayNameFor(Context context, Uri uri) {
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
        return DarkyActivity.sanitizeFileName(name);
    }

    /** Called from Rust through JNI to pick a file via ACTION_OPEN_DOCUMENT. */
    static void pickFile(
            DarkyActivity activity, final String destinationDir, final long requestId) {
        if (requestId == 0L) {
            activity.notifyPickResult(requestId, null);
            return;
        }
        final PickSession session = new PickSession(
                requestId, pickActivityRequestCode(requestId), destinationDir);
        if (!activity.activePick.compareAndSet(null, session)) {
            activity.notifyPickResult(requestId, null);
            return;
        }
        activity.runOnUiThread(new Runnable() {
            @Override
            public void run() {
                if (activity.activePick.get() != session) {
                    return;
                }
                Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
                intent.addCategory(Intent.CATEGORY_OPENABLE);
                intent.setType("*/*");
                try {
                    activity.startActivityForResult(intent, session.activityRequestCode);
                } catch (RuntimeException err) {
                    completePick(activity, session, null);
                }
            }
        });
    }

    static void cancelPick(DarkyActivity activity, long requestId) {
        PickSession session = activity.activePick.get();
        if (session != null && session.requestId == requestId) {
            activity.activePick.compareAndSet(session, null);
        }
    }

    static void completePick(DarkyActivity activity, long requestId, String name) {
        PickSession session = activity.activePick.get();
        if (session != null && session.requestId == requestId) {
            completePick(activity, session, name);
        }
    }

    private static void completePick(
            DarkyActivity activity, PickSession session, String name) {
        if (activity.activePick.compareAndSet(session, null)) {
            activity.notifyPickResult(session.requestId, name);
        }
    }

    static void onActivityResult(DarkyActivity activity, int requestCode, int resultCode, Intent data) {
        final PickSession session = activity.activePick.get();
        if (session == null || requestCode != session.activityRequestCode) {
            return;
        }
        final String destination = session.destinationDir;
        if (resultCode != DarkyActivity.RESULT_OK || data == null || data.getData() == null) {
            completePick(activity, session, null);
            return;
        }
        final Uri uri = data.getData();
        try {
            Toast.makeText(
                    activity.getApplicationContext(),
                    activity.getString(R.string.importing_file),
                    Toast.LENGTH_SHORT).show();
        } catch (RuntimeException ignored) {
            // Toast can fail if the activity is already finishing.
        }
        try {
            activity.pickExecutor.execute(new Runnable() {
                @Override
                public void run() {
                    String imported = copyPickedFile(activity, uri, destination);
                    completePick(activity, session, imported);
                }
            });
        } catch (RuntimeException err) {
            completePick(activity, session, null);
        }
    }

    static String copyPickedFile(DarkyActivity activity, Uri uri, String destination) {
        File dir = destination != null && !destination.isEmpty()
                ? new File(destination)
                : new File(activity.getFilesDir(), "tmp/picked");
        if (!dir.isDirectory() && !dir.mkdirs()) {
            showImportError(activity, DarkyActivity.IMPORT_IO_ERROR);
            return null;
        }
        Context appContext = activity.getApplicationContext();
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
            int status = DarkyActivity.copyWithLimit(in, out, DarkyActivity.MAX_IMPORT_BYTES, usableSpace);
            if (status != DarkyActivity.IMPORT_OK) {
                out.close();
                temp.delete();
                showImportError(activity, status);
                return null;
            }
            out.getFD().sync();
        } catch (IOException | RuntimeException err) {
            temp.delete();
            showImportError(activity, DarkyActivity.IMPORT_IO_ERROR);
            return null;
        }
        File target;
        try {
            target = createUniqueFile(dir, baseName);
        } catch (IOException | RuntimeException err) {
            temp.delete();
            showImportError(activity, DarkyActivity.IMPORT_IO_ERROR);
            return null;
        }
        if (!moveIntoPlace(temp, target)) {
            showImportError(activity, DarkyActivity.IMPORT_IO_ERROR);
            return null;
        }
        return target.getName();
    }
}
