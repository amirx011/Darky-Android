package dev.darky.darky;

import android.content.Intent;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.io.InputStream;
import java.lang.reflect.Field;
import java.lang.reflect.InvocationTargetException;
import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import java.util.stream.Stream;


/**
 * Pure-Java host tests for Android security and path-sanitization guards.
 *
 * Run with -ea and -Ddarky.hostTest=1 (see tests/java/run-java-tests.sh).
 * Android types come from android.jar at compile time and from a lightweight
 * Intent stub at runtime when exercising DarkyActivity's guards.
 */
public final class AndroidLayerTests {
    private static int passed;
    private static final List<String> failures = new ArrayList<String>();

    private AndroidLayerTests() {}

    public static void main(String[] args) throws Exception {
        run("sanitizeFileName", AndroidLayerTests::testSanitizeFileName);
        run("sanitizeFileName byte cap", AndroidLayerTests::testSanitizeFileNameByteCap);
        run("tokensEqual", AndroidLayerTests::testTokensEqual);
        run("internal nonce and notification intent", AndroidLayerTests::testNotificationNonceGuard);
        run("DocumentsProvider path safety", AndroidLayerTests::testDocumentsProviderPaths);
        run("DocumentsProvider symlink escape", AndroidLayerTests::testDocumentsProviderSymlinkEscape);
        run("IME UTF-16 surrogate deletion", AndroidLayerTests::testUtf16TrailingCodePoints);
        run("IME commit-confirm pacing", AndroidLayerTests::testImeCommitConfirmPacing);
        run("hardware metaState normalization", AndroidLayerTests::testHardwareMetaState);
        run("share import size cap", AndroidLayerTests::testShareImportSizeCap);
        run("share import free-space cap", AndroidLayerTests::testShareImportFreeSpaceCap);
        run("share import IO errors", AndroidLayerTests::testShareImportIoError);

        System.out.println();
        System.out.println("Java tests: " + passed + " passed, " + failures.size() + " failed");
        if (!failures.isEmpty()) {
            for (String failure : failures) {
                System.err.println("FAILED: " + failure);
            }
            System.exit(1);
        }
    }

    private interface TestBody {
        void run() throws Exception;
    }

    private static void run(String name, TestBody body) {
        try {
            body.run();
            passed++;
            System.out.println("ok " + name);
        } catch (Throwable error) {
            failures.add(name + ": " + error);
            System.out.println("FAIL " + name);
            error.printStackTrace(System.out);
        }
    }

    private static void check(boolean condition, String message) {
        if (!condition) {
            throw new AssertionError(message);
        }
    }

    private static String sanitize(String input) throws Exception {
        Method method = DarkyActivity.class.getDeclaredMethod("sanitizeFileName", String.class);
        method.setAccessible(true);
        return (String) method.invoke(null, input);
    }

    private static void testSanitizeFileName() throws Exception {
        check(sanitize(null).equals("picked-file"), "null should fall back");
        check(sanitize("").equals("picked-file"), "empty should fall back");
        check(sanitize("   ").equals("picked-file"), "blank should fall back");
        check(sanitize(".hidden").equals("hidden"), "leading dot stripped");
        check(sanitize("-dash").equals("dash"), "leading dash stripped");
        check(sanitize("...---name.txt").equals("name.txt"), "leading dots/dashes stripped");
        check(sanitize("..").equals("picked-file"), "only dots rejected");
        check(sanitize(".").equals("picked-file"), "single dot rejected");
        check(sanitize("../../etc/passwd").equals("passwd"), "unix path stripped");
        check(sanitize("C:\\Users\\me\\file.txt").equals("file.txt"), "windows path stripped");
        check(sanitize("a\tb\nc\rd").equals("a_b_c_d"), "control chars replaced");
        check(sanitize("bad:name*with?chars\"<>|").equals("bad_name_with_chars____"),
                "Windows-reserved chars replaced");
        check(sanitize("  report.txt  ").equals("report.txt"), "trimmed");
        check(sanitize("سلام.txt").equals("سلام.txt"), "Persian preserved");
        check(sanitize(".سلام").equals("سلام"), "leading dot before Persian stripped");
        check(sanitize("emoji-😀.txt").equals("emoji-😀.txt"), "emoji preserved");
    }

    private static void testSanitizeFileNameByteCap() throws Exception {
        String longAscii = sanitize(repeat("a", 300));
        check(longAscii.length() == 255, "ASCII clamped to 255 bytes, got " + longAscii.length());

        String withDot = sanitize("." + repeat("b", 300));
        check(withDot.length() == 255 && withDot.charAt(0) == 'b', "leading dot stripped before cap");

        String persian = sanitize(repeat("س", 200));
        check(persian.getBytes(StandardCharsets.UTF_8).length <= 255, "Persian byte cap");
        check(persian.getBytes(StandardCharsets.UTF_8).length == 254,
                "Persian fills on a 2-byte code-point boundary, got "
                        + persian.getBytes(StandardCharsets.UTF_8).length);
        check(!persian.contains("\uFFFD") && persian.codePoints().allMatch(cp -> cp == 'س'),
                "Persian code points intact");

        String emoji = sanitize(repeat("😀", 100));
        check(emoji.getBytes(StandardCharsets.UTF_8).length <= 255, "emoji byte cap");
        check(emoji.getBytes(StandardCharsets.UTF_8).length == 252,
                "emoji fills 63 whole code points, got "
                        + emoji.getBytes(StandardCharsets.UTF_8).length);
        check(emoji.codePointCount(0, emoji.length()) == 63, "no split surrogates");

        String boundary = sanitize(repeat("a", 254) + "😀");
        check(boundary.length() == 254, "surrogate pair not partially included");
        check(boundary.equals(repeat("a", 254)), "boundary keeps full ASCII prefix");

        String mixed = sanitize(repeat("a", 253) + "س");
        check(mixed.getBytes(StandardCharsets.UTF_8).length == 255,
                "two-byte code point exactly fills 255");
        String tight = sanitize(repeat("a", 254) + "س");
        check(tight.equals(repeat("a", 254)), "two-byte code point dropped when it would overflow");
    }

    private static int utf16TrailingCodePoints(String text, int utf16Count) throws Exception {
        Class<?> connection = Class.forName("dev.darky.darky.DarkyActivity$DarkyInputConnection");
        Method method = connection.getDeclaredMethod(
                "utf16CharsToTrailingCodePoints", CharSequence.class, int.class);
        method.setAccessible(true);
        try {
            return (Integer) method.invoke(null, text, utf16Count);
        } catch (InvocationTargetException error) {
            Throwable cause = error.getCause();
            if (cause instanceof Exception) {
                throw (Exception) cause;
            }
            throw error;
        }
    }

    private static void testUtf16TrailingCodePoints() throws Exception {
        String sample = "a\uD83D\uDE80b";
        check(utf16TrailingCodePoints(sample, 1) == 1, "1 UTF-16 char deletes trailing b");
        check(utf16TrailingCodePoints(sample, 3) == 2, "3 UTF-16 chars delete rocket + b");
        check(utf16TrailingCodePoints(sample, 2) == 2,
                "2 UTF-16 chars must not split the surrogate pair");
    }

    private static long confirmActionDelay(long now, long lastCommit) throws Exception {
        Class<?> connection = Class.forName("dev.darky.darky.DarkyActivity$DarkyInputConnection");
        Method method = connection.getDeclaredMethod(
                "confirmActionDelayMs", long.class, long.class);
        method.setAccessible(true);
        return (Long) method.invoke(null, now, lastCommit);
    }

    private static void testImeCommitConfirmPacing() throws Exception {
        check(confirmActionDelay(1000L, -1L) == 0L, "no commit must not delay");
        check(confirmActionDelay(1000L, 1000L) == 80L, "same-tick commit must wait full gap");
        check(confirmActionDelay(1020L, 1000L) == 60L, "20ms after commit waits remaining 60ms");
        check(confirmActionDelay(1079L, 1000L) == 1L, "1ms before gap still waits 1ms");
        check(confirmActionDelay(1080L, 1000L) == 0L, "exact gap must not delay");
        check(confirmActionDelay(2000L, 1000L) == 0L, "old commit must not delay");
        check(confirmActionDelay(999L, 1000L) == 80L,
                "non-monotonic clock must fail safe with full gap");
    }


    private static int normalizeHardwareMeta(int keyCode, int action, int metaState)
            throws Exception {
        Method method = DarkyActivity.class.getDeclaredMethod(
                "normalizeHardwareMetaState", int.class, int.class, int.class);
        method.setAccessible(true);
        return (Integer) method.invoke(null, keyCode, action, metaState);
    }

    private static void testHardwareMetaState() throws Exception {
        final int actionDown = 0;
        final int actionUp = 1;
        final int shiftMask = 0x1 | 0x40 | 0x80;
        final int ctrlMask = 0x1000 | 0x2000 | 0x4000;
        final int metaMask = 0x10000 | 0x20000 | 0x40000;

        check(normalizeHardwareMeta(59, actionDown, 0) == shiftMask,
                "Shift down must ensure shift bits even if metaState omitted them");
        check(normalizeHardwareMeta(60, actionUp, shiftMask | 0x1000) == 0x1000,
                "Shift up must clear every shift alias and keep Ctrl");
        check(normalizeHardwareMeta(113, actionDown, 0) == ctrlMask,
                "Ctrl down must set Ctrl aliases");
        check(normalizeHardwareMeta(114, actionUp, ctrlMask | 0x1) == 0x1,
                "Ctrl up must clear Ctrl and keep Shift");
        check(normalizeHardwareMeta(117, actionDown, 0) == metaMask,
                "Meta down must set Meta aliases");
        check(normalizeHardwareMeta(118, actionUp, metaMask) == 0,
                "Meta up must clear Meta aliases");
        check(normalizeHardwareMeta(29, actionDown, 0x1 | 0x2 | 0x10000 | 0x8 | 0x800000)
                        == (0x1 | 0x2 | 0x10000),
                "non-modifier keys keep known modifier bits and drop unknown bits");
        check(normalizeHardwareMeta(29, actionDown, -1) == 0x770f3,
                "negative/all-bits metaState is masked to known modifier aliases");
    }

    private static int copyWithLimit(
            InputStream in,
            java.io.OutputStream out,
            long maxBytes,
            java.util.function.LongSupplier usableSpace) throws Exception {
        Method method = DarkyActivity.class.getDeclaredMethod(
                "copyWithLimit",
                InputStream.class,
                java.io.OutputStream.class,
                long.class,
                java.util.function.LongSupplier.class);
        method.setAccessible(true);
        return (Integer) method.invoke(null, in, out, maxBytes, usableSpace);
    }

    private static void testShareImportSizeCap() throws Exception {
        byte[] exact = new byte[32];
        for (int i = 0; i < exact.length; i++) {
            exact[i] = (byte) i;
        }
        ByteArrayOutputStream okOut = new ByteArrayOutputStream();
        int ok = copyWithLimit(
                new ByteArrayInputStream(exact), okOut, exact.length,
                () -> Long.MAX_VALUE);
        check(ok == 0, "exactly-at-cap import must succeed, got " + ok);
        check(java.util.Arrays.equals(okOut.toByteArray(), exact), "data preserved");

        ByteArrayOutputStream tooLargeOut = new ByteArrayOutputStream();
        int tooLarge = copyWithLimit(
                new ByteArrayInputStream(new byte[33]), tooLargeOut, 32L,
                () -> Long.MAX_VALUE);
        check(tooLarge == 1, "oversized import must be rejected, got " + tooLarge);
        check(tooLargeOut.size() == 0, "oversized import must not write data");
    }

    private static void testShareImportFreeSpaceCap() throws Exception {
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        int noSpace = copyWithLimit(
                new ByteArrayInputStream(new byte[10]), out, 1024L, () -> 0L);
        check(noSpace == 2, "full disk must be rejected, got " + noSpace);
        check(out.size() == 0, "no-space import must not write data");

        ByteArrayOutputStream okOut = new ByteArrayOutputStream();
        int ok = copyWithLimit(
                new ByteArrayInputStream(new byte[10]), okOut, 1024L,
                () -> Long.MAX_VALUE);
        check(ok == 0, "plenty of space must succeed, got " + ok);
    }

    private static void testShareImportIoError() throws Exception {
        InputStream failing = new InputStream() {
            @Override
            public int read() throws IOException {
                throw new IOException("boom");
            }

            @Override
            public int read(byte[] buffer, int offset, int length) throws IOException {
                throw new IOException("boom");
            }
        };
        int status = copyWithLimit(
                failing, new ByteArrayOutputStream(), 1024L, () -> Long.MAX_VALUE);
        check(status == 3, "IO failure must return IMPORT_IO_ERROR, got " + status);
        int nullStatus = copyWithLimit(null, new ByteArrayOutputStream(), 1024L, null);
        check(nullStatus == 3, "missing stream must fail closed");
    }

    private static String repeat(String value, int count) {

        StringBuilder builder = new StringBuilder();
        for (int i = 0; i < count; i++) {
            builder.append(value);
        }
        return builder.toString();
    }

    private static void testTokensEqual() {
        check(!DarkyActivity.tokensEqual(null, null), "null/null must fail closed");
        check(!DarkyActivity.tokensEqual("abc", null), "provided null");
        check(!DarkyActivity.tokensEqual(null, "abc"), "expected null");
        check(DarkyActivity.tokensEqual("abc", "abc"), "equal tokens");
        check(!DarkyActivity.tokensEqual("abc", "abd"), "different tokens");
        check(!DarkyActivity.tokensEqual("abc", "abcd"), "different lengths");
        check(!DarkyActivity.tokensEqual("abc", "ABC"), "case sensitive");
        check(!DarkyActivity.tokensEqual("abc", " abc"), "whitespace sensitive");
        check(DarkyActivity.tokensEqual("رمز", "رمز"), "unicode tokens");
        check(!DarkyActivity.tokensEqual("رمز", "رزم"), "unicode mismatch");
    }

    private static DarkyActivity newActivityWithoutConstructor() throws Exception {
        // Resolve sun.misc.Unsafe reflectively so compilation with an Android
        // bootclasspath does not require JDK-internal classes on that path.
        Class<?> unsafeClass = Class.forName("sun.misc.Unsafe");
        Field field = unsafeClass.getDeclaredField("theUnsafe");
        field.setAccessible(true);
        Object unsafe = field.get(null);
        Method allocate = unsafeClass.getMethod("allocateInstance", Class.class);
        return (DarkyActivity) allocate.invoke(unsafe, DarkyActivity.class);
    }

    private static boolean hasValidInternalNonce(Intent intent) throws Exception {
        Method method = DarkyActivity.class.getDeclaredMethod(
                "hasValidInternalNonce", Intent.class);
        method.setAccessible(true);
        return (Boolean) method.invoke(null, intent);
    }

    private static void invokeHandleNotificationIntent(DarkyActivity activity, Intent intent)
            throws Exception {
        Method method = DarkyActivity.class.getDeclaredMethod(
                "handleNotificationIntent", Intent.class);
        method.setAccessible(true);
        try {
            method.invoke(activity, intent);
        } catch (InvocationTargetException error) {
            Throwable cause = error.getCause();
            if (cause instanceof Exception) {
                throw (Exception) cause;
            }
            throw error;
        }
    }

    private static void testNotificationNonceGuard() throws Exception {
        check(!hasValidInternalNonce(null), "null intent rejected");

        Intent noNonce = new Intent(Intent.ACTION_MAIN);
        noNonce.putExtra(DarkyActivity.EXTRA_NOTIFICATION_ID, "n1");
        check(!hasValidInternalNonce(noNonce), "ACTION_MAIN without nonce rejected");

        Intent wrongNonce = new Intent(DarkyActivity.ACTION_NOTIFICATION_CLICK);
        wrongNonce.putExtra(DarkyActivity.EXTRA_NOTIFICATION_ID, "n1");
        wrongNonce.putExtra(DarkyActivity.EXTRA_INTERNAL_NONCE, "deadbeef");
        check(!hasValidInternalNonce(wrongNonce), "wrong nonce rejected");

        Intent valid = new Intent(DarkyActivity.ACTION_NOTIFICATION_CLICK);
        valid.putExtra(DarkyActivity.EXTRA_NOTIFICATION_ID, "n1");
        valid.putExtra(
                DarkyActivity.EXTRA_INTERNAL_NONCE,
                DarkyNotifications.INTERNAL_NONCE);
        check(hasValidInternalNonce(valid), "exact nonce accepted");

        DarkyActivity activity = newActivityWithoutConstructor();

        // Spoofed ACTION_MAIN carrying the notification-id extra is ignored
        // before the extra is touched or native code is called.
        Intent spoofMain = new Intent(Intent.ACTION_MAIN);
        spoofMain.putExtra(DarkyActivity.EXTRA_NOTIFICATION_ID, "n1");
        invokeHandleNotificationIntent(activity, spoofMain);
        check("n1".equals(spoofMain.getStringExtra(DarkyActivity.EXTRA_NOTIFICATION_ID)),
                "spoofed ACTION_MAIN must be ignored");

        Intent spoofClick = new Intent(DarkyActivity.ACTION_NOTIFICATION_CLICK);
        spoofClick.putExtra(DarkyActivity.EXTRA_NOTIFICATION_ID, "n1");
        invokeHandleNotificationIntent(activity, spoofClick);
        check("n1".equals(spoofClick.getStringExtra(DarkyActivity.EXTRA_NOTIFICATION_ID)),
                "click without nonce must be ignored");

        Intent wrongClick = new Intent(DarkyActivity.ACTION_NOTIFICATION_CLICK);
        wrongClick.putExtra(DarkyActivity.EXTRA_NOTIFICATION_ID, "n1");
        wrongClick.putExtra(DarkyActivity.EXTRA_INTERNAL_NONCE, "0000000000000000");
        invokeHandleNotificationIntent(activity, wrongClick);
        check("n1".equals(wrongClick.getStringExtra(DarkyActivity.EXTRA_NOTIFICATION_ID)),
                "click with wrong nonce must be ignored");

        Intent missingId = new Intent(DarkyActivity.ACTION_NOTIFICATION_CLICK);
        missingId.putExtra(DarkyActivity.EXTRA_INTERNAL_NONCE,
                DarkyNotifications.INTERNAL_NONCE);
        invokeHandleNotificationIntent(activity, missingId);
        check(missingId.getStringExtra(DarkyActivity.EXTRA_NOTIFICATION_ID) == null,
                "missing notification id is a no-op");

        // A correctly authenticated click consumes the extra and reaches the
        // native dispatch; the missing host JNI symbol is caught internally.
        Intent validClick = new Intent(DarkyActivity.ACTION_NOTIFICATION_CLICK);
        validClick.putExtra(DarkyActivity.EXTRA_NOTIFICATION_ID, "n2");
        validClick.putExtra(
                DarkyActivity.EXTRA_INTERNAL_NONCE,
                DarkyNotifications.INTERNAL_NONCE);
        invokeHandleNotificationIntent(activity, validClick);
        check(validClick.getStringExtra(DarkyActivity.EXTRA_NOTIFICATION_ID) == null,
                "valid notification click consumes its id");
    }

    private static Method providerMethod(String name, Class<?>... parameters) throws Exception {
        Method method = DarkyDocumentsProvider.class.getDeclaredMethod(name, parameters);
        method.setAccessible(true);
        return method;
    }

    private static Object invokeProvider(String name, Class<?>[] parameters, Object... args)
            throws Exception {
        try {
            return providerMethod(name, parameters).invoke(null, args);
        } catch (InvocationTargetException error) {
            Throwable cause = error.getCause();
            if (cause instanceof Exception) {
                throw (Exception) cause;
            }
            throw error;
        }
    }

    private static File resolve(File root, String documentId) throws Exception {
        return (File) invokeProvider(
                "resolveDocument", new Class<?>[]{File.class, String.class}, root, documentId);
    }

    private static String documentId(File root, File file) throws Exception {
        return (String) invokeProvider(
                "documentIdFor", new Class<?>[]{File.class, File.class}, root, file);
    }

    private static void expectNotFound(String message, TestBody body) throws Exception {
        try {
            body.run();
        } catch (FileNotFoundException expected) {
            return;
        }
        throw new AssertionError("expected FileNotFoundException: " + message);
    }

    private static File newTempDir(String prefix) throws Exception {
        return Files.createTempDirectory(prefix).toFile();
    }

    private static void deleteTree(Path root) throws Exception {
        if (root == null || !Files.exists(root)) {
            return;
        }
        try (Stream<Path> paths = Files.walk(root)) {
            paths.sorted(Comparator.reverseOrder()).forEach(path -> {
                try {
                    Files.deleteIfExists(path);
                } catch (Exception ignored) {
                    // Best-effort cleanup in temporary test directories.
                }
            });
        }
    }

    @SuppressWarnings("unchecked")
    private static void testDocumentsProviderPaths() throws Exception {
        File temp = newTempDir("darky-docs-");
        Path tempPath = temp.toPath();
        try {
            final File root = new File(temp, "home");
            check(root.mkdirs(), "root created");
            File subdir = new File(root, "dir");
            check(subdir.mkdirs(), "subdir created");
            File file = new File(subdir, "report.txt");
            check(file.createNewFile(), "file created");

            File resolvedRoot = resolve(root, "root");
            check(resolvedRoot.getCanonicalFile().equals(root.getCanonicalFile()),
                    "root id resolves to root");
            File resolvedFile = resolve(root, "root/dir/report.txt");
            check(resolvedFile.getCanonicalFile().equals(file.getCanonicalFile()),
                    "nested file resolves");
            check(documentId(root, root).equals("root"), "root document id");
            check(documentId(root, file).equals("root/dir/report.txt"),
                    "nested document id");

            String[] rejectedIds = {
                null, "", "other", "root/", "/etc/passwd",
                "root/../secret", "root/dir/../../secret", "root/./file",
                "root//etc/passwd", "root/dir\\file", "root/.",
                "root/..", "root/\u0000bad", "root/bad\nname",
            };
            for (final String id : rejectedIds) {
                expectNotFound("id " + id, () -> resolve(root, id));
            }

            Method isSafeName = providerMethod("isSafeName", String.class);
            for (String allowed : new String[]{"report.txt", "سلام.txt", "a b.txt", "😀.png"}) {
                check((Boolean) isSafeName.invoke(null, allowed), "safe name: " + allowed);
            }
            for (String rejected : new String[]{
                null, "", ".", "..", "a/b", "a\\b", "a\u0000b", "line\nbreak", "tab\tname",
            }) {
                check(!(Boolean) isSafeName.invoke(null, rejected),
                        "unsafe name must be rejected: " + rejected);
            }

            final File outside = new File(temp, "outside.txt");
            check(outside.createNewFile(), "outside created");
            expectNotFound("documentIdFor outside", () -> documentId(root, outside));
        } finally {
            deleteTree(tempPath);
        }
    }

    private static void testDocumentsProviderSymlinkEscape() throws Exception {
        File temp = newTempDir("darky-docs-link-");
        Path tempPath = temp.toPath();
        try {
            final File root = new File(temp, "home");
            check(root.mkdirs(), "root created");
            File outsideDir = new File(temp, "shared_prefs");
            check(outsideDir.mkdirs(), "outside dir created");
            final File outsideFile = new File(outsideDir, "darky.xml");
            check(outsideFile.createNewFile(), "outside file created");

            Files.createSymbolicLink(
                    new File(root, "link-dir").toPath(), outsideDir.toPath());
            Files.createSymbolicLink(
                    new File(root, "link-file.xml").toPath(), outsideFile.toPath());

            expectNotFound("symlinked directory traversal",
                    () -> resolve(root, "root/link-dir/darky.xml"));
            expectNotFound("symlinked file traversal",
                    () -> resolve(root, "root/link-file.xml"));
            expectNotFound("documentIdFor symlink target",
                    () -> documentId(root, new File(root, "link-dir")));
            expectNotFound("documentIdFor outside file",
                    () -> documentId(root, outsideFile));

            Method isInside = providerMethod("isInside", File.class, File.class);
            check(!(Boolean) isInside.invoke(null, root, outsideFile),
                    "outside file is not inside root");
            check(!(Boolean) isInside.invoke(null, root, new File(root, "link-dir")),
                    "symlink escaping root is not inside root");
            check((Boolean) isInside.invoke(null, root, root),
                    "root is inside itself");
        } finally {
            deleteTree(tempPath);
        }
    }
}
