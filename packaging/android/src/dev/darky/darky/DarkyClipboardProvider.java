package dev.darky.darky;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;

import java.io.File;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.util.List;
import java.util.Locale;

/** Minimal read-only provider for the clipboard PNG and shared cache files. */
public class DarkyClipboardProvider extends ContentProvider {
    static final String AUTHORITY = "dev.darky.darky.fileprovider";
    static final String FILE_NAME = "clip.png";
    static final String SHARED_DIR = "shared";

    private static boolean safeName(String name) {
        if (name == null || name.isEmpty() || name.equals(".") || name.equals("..")) {
            return false;
        }
        return name.indexOf('/') < 0
                && name.indexOf('\\') < 0
                && name.indexOf('\0') < 0;
    }

    static String mimeForName(String name) {
        String lower = name == null ? "" : name.toLowerCase(Locale.ROOT);
        int dot = lower.lastIndexOf('.');
        String ext = dot >= 0 ? lower.substring(dot + 1) : "";
        switch (ext) {
            case "png": return "image/png";
            case "jpg":
            case "jpeg": return "image/jpeg";
            case "gif": return "image/gif";
            case "webp": return "image/webp";
            case "bmp": return "image/bmp";
            case "svg": return "image/svg+xml";
            case "pdf": return "application/pdf";
            case "txt":
            case "log":
            case "md":
            case "csv": return "text/plain";
            case "html":
            case "htm": return "text/html";
            case "css": return "text/css";
            case "js": return "text/javascript";
            case "json": return "application/json";
            case "xml": return "application/xml";
            case "zip": return "application/zip";
            case "gz": return "application/gzip";
            case "tar": return "application/x-tar";
            case "apk": return "application/vnd.android.package-archive";
            case "mp3": return "audio/mpeg";
            case "wav": return "audio/wav";
            case "ogg": return "audio/ogg";
            case "mp4": return "video/mp4";
            case "webm": return "video/webm";
            default: return "application/octet-stream";
        }
    }

    private File fileFor(Uri uri) {
        if (uri == null) {
            return null;
        }
        Context context = getContext();
        if (context == null) {
            return null;
        }
        List<String> segments = uri.getPathSegments();
        if (segments == null || segments.isEmpty()) {
            return null;
        }
        if (segments.size() == 1) {
            if (!FILE_NAME.equals(segments.get(0))) {
                return null;
            }
            return new File(context.getCacheDir(), FILE_NAME);
        }
        if (segments.size() == 2 && SHARED_DIR.equals(segments.get(0))) {
            String name = segments.get(1);
            if (!safeName(name)) {
                return null;
            }
            File shared = new File(context.getCacheDir(), SHARED_DIR);
            File file = new File(shared, name);
            try {
                String canonicalShared = shared.getCanonicalPath() + File.separator;
                String canonicalFile = file.getCanonicalPath();
                if (!canonicalFile.startsWith(canonicalShared)) {
                    return null;
                }
            } catch (IOException err) {
                return null;
            }
            return file;
        }
        return null;
    }

    @Override
    public boolean onCreate() {
        return true;
    }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        if (!"r".equals(mode)) {
            throw new FileNotFoundException("Darky file provider is read-only");
        }
        File file = fileFor(uri);
        if (file == null || !file.isFile()) {
            throw new FileNotFoundException("shared file is not available");
        }
        return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override
    public Cursor query(
            Uri uri,
            String[] projection,
            String selection,
            String[] selectionArgs,
            String sortOrder) {
        File file = fileFor(uri);
        if (file == null || !file.isFile()) {
            return null;
        }
        String[] columns = projection != null
                ? projection
                : new String[]{OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE};
        MatrixCursor cursor = new MatrixCursor(columns, 1);
        Object[] row = new Object[columns.length];
        for (int i = 0; i < columns.length; i++) {
            if (OpenableColumns.DISPLAY_NAME.equals(columns[i])) {
                row[i] = file.getName();
            } else if (OpenableColumns.SIZE.equals(columns[i])) {
                row[i] = file.length();
            }
        }
        cursor.addRow(row);
        return cursor;
    }

    @Override
    public String getType(Uri uri) {
        File file = fileFor(uri);
        if (file == null) {
            return "application/octet-stream";
        }
        if (FILE_NAME.equals(file.getName())) {
            return "image/png";
        }
        return mimeForName(file.getName());
    }

    @Override
    public Uri insert(Uri uri, ContentValues values) {
        throw new UnsupportedOperationException("read-only provider");
    }

    @Override
    public int delete(Uri uri, String selection, String[] selectionArgs) {
        return 0;
    }

    @Override
    public int update(Uri uri, ContentValues values, String selection, String[] selectionArgs) {
        return 0;
    }
}
