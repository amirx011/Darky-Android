package dev.darky.darky;

import android.content.ContentResolver;
import android.content.Context;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.CancellationSignal;
import android.os.ParcelFileDescriptor;
import android.provider.DocumentsContract;
import android.provider.DocumentsProvider;
import android.provider.DocumentsContract.Document;
import android.provider.DocumentsContract.Root;

import java.io.File;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.util.ArrayList;
import java.util.Collections;
import java.util.Comparator;
import java.util.List;
import java.util.Locale;

/**
 * Read/write Storage Access Framework provider exposing the Linux guest's
 * {@code /root} directory (host {@code getFilesDir()/home}) to Android file
 * managers and editors.
 *
 * Every document id is derived from a path relative to that root and is
 * validated with canonical-path checks so traversal or symlinks can never
 * escape the guest home directory.
 */
public class DarkyDocumentsProvider extends DocumentsProvider {
    static final String AUTHORITY = "dev.darky.darky.documents";
    static final String ROOT_ID = "root";
    static final String ROOT_DOCUMENT_ID = "root";
    private static final String DOCUMENT_PREFIX = "root/";
    private static final int MAX_SEARCH_DEPTH = 8;
    private static final int MAX_SEARCH_RESULTS = 200;

    private static final String[] DEFAULT_ROOT_PROJECTION = new String[]{
            Root.COLUMN_ROOT_ID,
            Root.COLUMN_DOCUMENT_ID,
            Root.COLUMN_TITLE,
            Root.COLUMN_SUMMARY,
            Root.COLUMN_ICON,
            Root.COLUMN_FLAGS,
    };

    private static final String[] DEFAULT_DOCUMENT_PROJECTION = new String[]{
            Document.COLUMN_DOCUMENT_ID,
            Document.COLUMN_DISPLAY_NAME,
            Document.COLUMN_MIME_TYPE,
            Document.COLUMN_SIZE,
            Document.COLUMN_LAST_MODIFIED,
            Document.COLUMN_FLAGS,
    };

    private static boolean contains(String[] values, String wanted) {
        if (values == null) {
            return false;
        }
        for (int i = 0; i < values.length; i++) {
            if (wanted.equals(values[i])) {
                return true;
            }
        }
        return false;
    }

    private void notifyDocumentChanged(String documentId, String parentDocumentId) {
        Context context = getContext();
        if (context == null) {
            return;
        }
        ContentResolver resolver = context.getContentResolver();
        if (resolver == null) {
            return;
        }
        if (documentId != null && !documentId.isEmpty()) {
            resolver.notifyChange(
                    DocumentsContract.buildDocumentUri(AUTHORITY, documentId), null);
        }
        if (parentDocumentId != null && !parentDocumentId.isEmpty()) {
            resolver.notifyChange(
                    DocumentsContract.buildChildDocumentsUri(AUTHORITY, parentDocumentId),
                    null);
        }
    }

    private static File guestHome(Context context) throws FileNotFoundException {
        if (context == null) {
            throw new FileNotFoundException("provider context unavailable");
        }
        File root = new File(context.getFilesDir(), "home");
        if (!root.isDirectory() && !root.mkdirs()) {
            throw new FileNotFoundException("guest home is unavailable");
        }
        try {
            return root.getCanonicalFile();
        } catch (IOException err) {
            throw new FileNotFoundException("guest home is unavailable");
        }
    }

    private static boolean isInside(File root, File candidate) {
        try {
            String rootPath = root.getCanonicalPath();
            String candidatePath = candidate.getCanonicalPath();
            return candidatePath.equals(rootPath)
                    || candidatePath.startsWith(rootPath + File.separator);
        } catch (IOException err) {
            return false;
        }
    }

    private static boolean pathExists(File file) {
        if (file.exists()) {
            return true;
        }
        try {
            return Files.exists(file.toPath(), LinkOption.NOFOLLOW_LINKS);
        } catch (RuntimeException ignored) {
            return false;
        }
    }

    private static boolean isSafeName(String name) {
        if (name == null || name.isEmpty() || ".".equals(name) || "..".equals(name)) {
            return false;
        }
        for (int i = 0; i < name.length(); i++) {
            char c = name.charAt(i);
            if (c < 32 || c == '/' || c == '\\' || c == '\0') {
                return false;
            }
        }
        return true;
    }

    private static File resolveDocument(File root, String documentId)
            throws FileNotFoundException {
        if (documentId == null || documentId.isEmpty()) {
            throw new FileNotFoundException("empty document id");
        }
        if (ROOT_DOCUMENT_ID.equals(documentId)) {
            return root;
        }
        if (!documentId.startsWith(DOCUMENT_PREFIX)) {
            throw new FileNotFoundException("unknown document id");
        }
        String relative = documentId.substring(DOCUMENT_PREFIX.length());
        if (relative.isEmpty()) {
            throw new FileNotFoundException("empty document path");
        }
        String[] parts = relative.split("/", -1);
        StringBuilder clean = new StringBuilder();
        for (int i = 0; i < parts.length; i++) {
            String part = parts[i];
            if (!isSafeName(part)) {
                throw new FileNotFoundException("unsafe document path");
            }
            if (i > 0) {
                clean.append(File.separatorChar);
            }
            clean.append(part);
        }
        File candidate = new File(root, clean.toString());
        if (!isInside(root, candidate)) {
            throw new FileNotFoundException("document outside guest home");
        }
        return candidate;
    }

    private static String documentIdFor(File root, File file) throws FileNotFoundException {
        try {
            String rootPath = root.getCanonicalPath();
            String path = file.getCanonicalPath();
            if (path.equals(rootPath)) {
                return ROOT_DOCUMENT_ID;
            }
            String prefix = rootPath + File.separator;
            if (!path.startsWith(prefix)) {
                throw new FileNotFoundException("document outside guest home");
            }
            String relative = path.substring(prefix.length());
            return DOCUMENT_PREFIX + relative.replace(File.separatorChar, '/');
        } catch (IOException err) {
            throw new FileNotFoundException("document path unavailable");
        }
    }

    private static String mimeTypeFor(File file) {
        if (file.isDirectory()) {
            return Document.MIME_TYPE_DIR;
        }
        return DarkyClipboardProvider.mimeForName(file.getName());
    }

    private static int flagsFor(File file) {
        if (file.isDirectory()) {
            return Document.FLAG_DIR_SUPPORTS_CREATE
                    | Document.FLAG_SUPPORTS_REMOVE
                    | Document.FLAG_SUPPORTS_DELETE
                    | Document.FLAG_SUPPORTS_RENAME;
        }
        return Document.FLAG_SUPPORTS_WRITE
                | Document.FLAG_SUPPORTS_REMOVE
                | Document.FLAG_SUPPORTS_DELETE
                | Document.FLAG_SUPPORTS_RENAME;
    }

    private void addRootRow(MatrixCursor cursor, String[] columns, File root) {
        Object[] row = new Object[columns.length];
        for (int i = 0; i < columns.length; i++) {
            String column = columns[i];
            if (Root.COLUMN_ROOT_ID.equals(column)) {
                row[i] = ROOT_ID;
            } else if (Root.COLUMN_DOCUMENT_ID.equals(column)) {
                row[i] = ROOT_DOCUMENT_ID;
            } else if (Root.COLUMN_TITLE.equals(column)) {
                row[i] = "Darky /root";
            } else if (Root.COLUMN_SUMMARY.equals(column)) {
                row[i] = "Linux guest home directory";
            } else if (Root.COLUMN_ICON.equals(column)) {
                row[i] = android.R.drawable.ic_menu_manage;
            } else if (Root.COLUMN_FLAGS.equals(column)) {
                row[i] = Root.FLAG_LOCAL_ONLY
                        | Root.FLAG_SUPPORTS_CREATE
                        | Root.FLAG_SUPPORTS_SEARCH
                        | Root.FLAG_SUPPORTS_IS_CHILD;
            } else if (Root.COLUMN_MIME_TYPES.equals(column)) {
                row[i] = "*/*";
            } else if (Root.COLUMN_AVAILABLE_BYTES.equals(column)) {
                row[i] = root.getUsableSpace();
            } else if (Root.COLUMN_CAPACITY_BYTES.equals(column)) {
                row[i] = root.getTotalSpace();
            }
        }
        cursor.addRow(row);
    }

    private void addDocumentRow(
            MatrixCursor cursor, String[] columns, File root, File file)
            throws FileNotFoundException {
        String documentId = documentIdFor(root, file);
        Object[] row = new Object[columns.length];
        for (int i = 0; i < columns.length; i++) {
            String column = columns[i];
            if (Document.COLUMN_DOCUMENT_ID.equals(column)) {
                row[i] = documentId;
            } else if (Document.COLUMN_DISPLAY_NAME.equals(column)) {
                row[i] = ROOT_DOCUMENT_ID.equals(documentId) ? "root" : file.getName();
            } else if (Document.COLUMN_MIME_TYPE.equals(column)) {
                row[i] = mimeTypeFor(file);
            } else if (Document.COLUMN_SIZE.equals(column)) {
                row[i] = file.isDirectory() ? null : Long.valueOf(file.length());
            } else if (Document.COLUMN_LAST_MODIFIED.equals(column)) {
                long modified = file.lastModified();
                row[i] = modified > 0L ? Long.valueOf(modified) : null;
            } else if (Document.COLUMN_FLAGS.equals(column)) {
                row[i] = flagsFor(file);
            } else if (Document.COLUMN_ICON.equals(column)) {
                row[i] = file.isDirectory()
                        ? android.R.drawable.ic_menu_agenda
                        : android.R.drawable.ic_menu_edit;
            }
        }
        cursor.addRow(row);
    }

    private static String[] projectionOr(String[] projection, String[] defaults) {
        return projection != null ? projection : defaults;
    }

    @Override
    public Cursor queryRoots(String[] projection) throws FileNotFoundException {
        String[] columns = projectionOr(projection, DEFAULT_ROOT_PROJECTION);
        MatrixCursor cursor = new MatrixCursor(columns, 1);
        addRootRow(cursor, columns, guestHome(getContext()));
        return cursor;
    }

    @Override
    public Cursor queryDocument(String documentId, String[] projection)
            throws FileNotFoundException {
        File root = guestHome(getContext());
        File file = resolveDocument(root, documentId);
        if (!pathExists(file)) {
            throw new FileNotFoundException("document does not exist");
        }
        String[] columns = projectionOr(projection, DEFAULT_DOCUMENT_PROJECTION);
        MatrixCursor cursor = new MatrixCursor(columns, 1);
        addDocumentRow(cursor, columns, root, file);
        return cursor;
    }

    @Override
    public Cursor queryChildDocuments(
            String parentDocumentId, String[] projection, String sortOrder)
            throws FileNotFoundException {
        File root = guestHome(getContext());
        File parent = resolveDocument(root, parentDocumentId);
        if (!parent.isDirectory()) {
            throw new FileNotFoundException("parent is not a directory");
        }
        File[] children = parent.listFiles();
        List<File> files = new ArrayList<File>();
        if (children != null) {
            for (int i = 0; i < children.length; i++) {
                File child = children[i];
                if (isInside(root, child)) {
                    files.add(child);
                }
            }
        }
        Collections.sort(files, new Comparator<File>() {
            @Override
            public int compare(File left, File right) {
                boolean leftDir = left.isDirectory();
                boolean rightDir = right.isDirectory();
                if (leftDir != rightDir) {
                    return leftDir ? -1 : 1;
                }
                return left.getName().compareToIgnoreCase(right.getName());
            }
        });
        String[] columns = projectionOr(projection, DEFAULT_DOCUMENT_PROJECTION);
        MatrixCursor cursor = new MatrixCursor(columns, files.size());
        for (int i = 0; i < files.size(); i++) {
            addDocumentRow(cursor, columns, root, files.get(i));
        }
        return cursor;
    }

    private static void searchDirectory(
            File root, File dir, String query, List<File> results, int depth) {
        if (depth > MAX_SEARCH_DEPTH || results.size() >= MAX_SEARCH_RESULTS) {
            return;
        }
        File[] children = dir.listFiles();
        if (children == null) {
            return;
        }
        for (int i = 0; i < children.length; i++) {
            if (results.size() >= MAX_SEARCH_RESULTS) {
                return;
            }
            File child = children[i];
            if (!isInside(root, child)) {
                continue;
            }
            if (child.getName().toLowerCase(Locale.ROOT).indexOf(query) >= 0) {
                results.add(child);
            }
            boolean symlink = false;
            try {
                symlink = Files.isSymbolicLink(child.toPath());
            } catch (RuntimeException ignored) {
                // Treat as a regular entry if NIO is unavailable.
            }
            if (!symlink && child.isDirectory()) {
                searchDirectory(root, child, query, results, depth + 1);
            }
        }
    }

    @Override
    public Cursor querySearchDocuments(String rootId, String query, String[] projection)
            throws FileNotFoundException {
        File root = guestHome(getContext());
        if (!ROOT_ID.equals(rootId)) {
            throw new FileNotFoundException("unknown root");
        }
        String needle = query == null ? "" : query.toLowerCase(Locale.ROOT);
        List<File> results = new ArrayList<File>();
        searchDirectory(root, root, needle, results, 0);
        String[] columns = projectionOr(projection, DEFAULT_DOCUMENT_PROJECTION);
        MatrixCursor cursor = new MatrixCursor(columns, results.size());
        for (int i = 0; i < results.size(); i++) {
            addDocumentRow(cursor, columns, root, results.get(i));
        }
        return cursor;
    }

    private static void ensureParent(File root, File file) throws FileNotFoundException {
        File parent = file.getParentFile();
        if (parent == null) {
            throw new FileNotFoundException("document has no parent");
        }
        if (!isInside(root, parent)) {
            throw new FileNotFoundException("parent outside guest home");
        }
        if (!parent.isDirectory() && !parent.mkdirs()) {
            throw new FileNotFoundException("could not create parent directory");
        }
    }

    @Override
    public ParcelFileDescriptor openDocument(
            String documentId, String mode, CancellationSignal signal)
            throws FileNotFoundException {
        File root = guestHome(getContext());
        File file = resolveDocument(root, documentId);
        if (file.isDirectory()) {
            throw new FileNotFoundException("cannot open a directory");
        }
        int pfdMode;
        if ("r".equals(mode)) {
            pfdMode = ParcelFileDescriptor.MODE_READ_ONLY;
        } else if ("w".equals(mode) || "wt".equals(mode)) {
            pfdMode = ParcelFileDescriptor.MODE_WRITE_ONLY
                    | ParcelFileDescriptor.MODE_CREATE
                    | ParcelFileDescriptor.MODE_TRUNCATE;
        } else if ("wa".equals(mode)) {
            pfdMode = ParcelFileDescriptor.MODE_WRITE_ONLY
                    | ParcelFileDescriptor.MODE_CREATE
                    | ParcelFileDescriptor.MODE_APPEND;
        } else if ("rw".equals(mode)) {
            pfdMode = ParcelFileDescriptor.MODE_READ_WRITE
                    | ParcelFileDescriptor.MODE_CREATE;
        } else if ("rwt".equals(mode)) {
            pfdMode = ParcelFileDescriptor.MODE_READ_WRITE
                    | ParcelFileDescriptor.MODE_CREATE
                    | ParcelFileDescriptor.MODE_TRUNCATE;
        } else {
            throw new FileNotFoundException("unsupported open mode");
        }
        if ((pfdMode & ParcelFileDescriptor.MODE_CREATE) != 0) {
            ensureParent(root, file);
        }
        return ParcelFileDescriptor.open(file, pfdMode);
    }

    @Override
    public String createDocument(String parentDocumentId, String mimeType, String displayName)
            throws FileNotFoundException {
        if (!isSafeName(displayName)) {
            throw new FileNotFoundException("unsafe display name");
        }
        File root = guestHome(getContext());
        File parent = resolveDocument(root, parentDocumentId);
        if (!parent.isDirectory()) {
            throw new FileNotFoundException("parent is not a directory");
        }
        File target = new File(parent, displayName);
        if (!isInside(root, target)) {
            throw new FileNotFoundException("document outside guest home");
        }
        if (pathExists(target)) {
            throw new FileNotFoundException("document already exists");
        }
        try {
            if (Document.MIME_TYPE_DIR.equals(mimeType)) {
                if (!target.mkdir()) {
                    throw new FileNotFoundException("could not create directory");
                }
            } else if (!target.createNewFile()) {
                throw new FileNotFoundException("could not create file");
            }
        } catch (IOException err) {
            throw new FileNotFoundException("could not create document");
        }
        String newId = documentIdFor(root, target);
        notifyDocumentChanged(newId, parentDocumentId);
        return newId;
    }

    private static boolean deleteRecursive(File file) {
        boolean symlink = false;
        try {
            symlink = Files.isSymbolicLink(file.toPath());
        } catch (RuntimeException ignored) {
            // Fall through to the regular File API.
        }
        if (!symlink && file.isDirectory()) {
            File[] children = file.listFiles();
            if (children != null) {
                for (int i = 0; i < children.length; i++) {
                    if (!deleteRecursive(children[i])) {
                        return false;
                    }
                }
            }
        }
        return file.delete();
    }

    @Override
    public void deleteDocument(String documentId) throws FileNotFoundException {
        if (ROOT_DOCUMENT_ID.equals(documentId)) {
            throw new FileNotFoundException("cannot delete the root directory");
        }
        File root = guestHome(getContext());
        File file = resolveDocument(root, documentId);
        if (!pathExists(file)) {
            throw new FileNotFoundException("document does not exist");
        }
        String parentId = null;
        try {
            File parent = file.getParentFile();
            if (parent != null) {
                parentId = documentIdFor(root, parent);
            }
        } catch (FileNotFoundException ignored) {
            // The parent may be unavailable; still report the deleted document.
        }
        if (!deleteRecursive(file)) {
            throw new FileNotFoundException("could not delete document");
        }
        notifyDocumentChanged(documentId, parentId);
    }

    @Override
    public void removeDocument(String documentId, String parentDocumentId)
            throws FileNotFoundException {
        deleteDocument(documentId);
    }

    @Override
    public String renameDocument(String documentId, String displayName)
            throws FileNotFoundException {
        if (ROOT_DOCUMENT_ID.equals(documentId)) {
            throw new FileNotFoundException("cannot rename the root directory");
        }
        if (!isSafeName(displayName)) {
            throw new FileNotFoundException("unsafe display name");
        }
        File root = guestHome(getContext());
        File file = resolveDocument(root, documentId);
        if (!pathExists(file)) {
            throw new FileNotFoundException("document does not exist");
        }
        File parent = file.getParentFile();
        if (parent == null) {
            throw new FileNotFoundException("document has no parent");
        }
        File target = new File(parent, displayName);
        if (!isInside(root, target)) {
            throw new FileNotFoundException("document outside guest home");
        }
        String oldId = documentIdFor(root, file);
        String parentId = documentIdFor(root, parent);
        try {
            boolean same = pathExists(target)
                    && target.getCanonicalFile().equals(file.getCanonicalFile());
            if (pathExists(target) && !same) {
                throw new FileNotFoundException("destination already exists");
            }
            if (!same && !file.renameTo(target)) {
                throw new FileNotFoundException("could not rename document");
            }
        } catch (IOException err) {
            throw new FileNotFoundException("could not rename document");
        }
        String newId = documentIdFor(root, target);
        notifyDocumentChanged(oldId, null);
        notifyDocumentChanged(newId, parentId);
        return newId;
    }

    @Override
    public String getDocumentType(String documentId) throws FileNotFoundException {
        File root = guestHome(getContext());
        File file = resolveDocument(root, documentId);
        return mimeTypeFor(file);
    }

    @Override
    public boolean isChildDocument(String parentDocumentId, String documentId) {
        if (parentDocumentId == null || documentId == null) {
            return false;
        }
        try {
            File root = guestHome(getContext());
            File parent = resolveDocument(root, parentDocumentId);
            File child = resolveDocument(root, documentId);
            return isInside(parent, child);
        } catch (FileNotFoundException err) {
            return false;
        }
    }

    @Override
    public boolean onCreate() {
        // The Linux guest home is created lazily on first access.
        return true;
    }
}
