package dev.darky.darky;

import android.content.Intent;

import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.io.InputStream;
import java.io.RandomAccessFile;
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
        run("IME deleteSurroundingText backspace", AndroidLayerTests::testImeDeleteSurrounding);
        run("IME text model context", AndroidLayerTests::testImeTextModel);
        run("IME context queries and stale connections", AndroidLayerTests::testImeContextAndStaleConnections);
        run("IME recompose region replaces committed suffix", AndroidLayerTests::testImeRecomposeRegion);
        run("pick-file request id guard", AndroidLayerTests::testPickRequestIdGuards);
        run("clipboard MIME coercion guard", AndroidLayerTests::testClipboardMimeCoercion);
        run("relaunch teardown timing", AndroidLayerTests::testRelaunchTiming);
        run("relaunch notification cleanup", AndroidLayerTests::testRelaunchNotificationCleanup);
        run("IME commit-confirm pacing", AndroidLayerTests::testImeCommitConfirmPacing);
        run("hardware metaState normalization", AndroidLayerTests::testHardwareMetaState);
        run("share import size cap", AndroidLayerTests::testShareImportSizeCap);
        run("share import free-space cap", AndroidLayerTests::testShareImportFreeSpaceCap);
        run("share import IO errors", AndroidLayerTests::testShareImportIoError);
        run("audio bridge FIFO path and partial writes", AndroidLayerTests::testAudioBridge);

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

    private static void testAudioBridge() throws Exception {
        File files = new File("/data/user/0/dev.darky.darky/files");
        check(DarkyAudioBridge.fifoPath(files).equals(
                        new File(files, "apps/audio.fifo")),
                "audio FIFO must live in the guest-bound apps directory");
        check(DarkyAudioBridge.latencyPath(files).equals(
                        new File(files, "apps/audio-latency")),
                "latency feedback must live in the guest-bound apps directory");
        check(DarkyAudioBridge.SAMPLE_RATE == 48000, "ALSA bridge rate must be 48 kHz");
        check(DarkyAudioBridge.CHANNELS == 2, "ALSA bridge must be stereo");
        check(DarkyAudioBridge.BYTES_PER_FRAME == 4, "S16_LE stereo frame is 4 bytes");
        check(DarkyAudioBridge.READ_BYTES == 4096,
                "FIFO reads must stay at 4096 bytes (~21 ms) for low turnaround latency");
        check(DarkyAudioBridge.MIN_BUFFER_BYTES == 19200,
                "AudioTrack buffer floor should be 100 ms, not multiple times minBuffer");
        check(DarkyAudioBridge.pacingDelayMs(19200) == 100,
                "100 ms of 48 kHz stereo S16_LE should pace for 100 ms");
        check(DarkyAudioBridge.pacingDelayMs(0) == 0, "zero bytes must not sleep");
        check(DarkyAudioBridge.pacingDelayMs(1) == 1, "nonzero bytes always pace >= 1 ms");

        check(DarkyAudioBridge.estimatePlayedFrames(4800L, 1_000_000_000L,
                        1_050_000_000L, 48000) == 7200L,
                "timestamp extrapolation must add 50 ms of frames");
        check(DarkyAudioBridge.estimatePlayedFrames(4800L, 1_000_000_000L,
                        1_000_000_000L, 48000) == 4800L,
                "non-advancing timestamp must not extrapolate");
        check(DarkyAudioBridge.latencyFrames(9600L, 4800L) == 4800L,
                "queued frame latency must subtract played frames");
        check(DarkyAudioBridge.latencyFrames(4800L, 9600L) == 0L,
                "latency must clamp at zero when track head runs ahead");
        check(DarkyAudioBridge.latencyFrames(Long.MAX_VALUE, 0L)
                        == DarkyAudioBridge.MAX_LATENCY_FRAMES,
                "latency feedback must be bounded against bogus timestamps");
        Path latencyTemp = Files.createTempFile("darky-audio-latency-", ".bin");
        try {
            RandomAccessFile latencyFile = new RandomAccessFile(latencyTemp.toFile(), "rw");
            DarkyAudioBridge.writeLatency(latencyFile, 0x0000000000010203L);
            latencyFile.seek(0L);
            check(latencyFile.readLong() == 0x0000000000010203L,
                    "latency feedback must be big-endian 64-bit frames");
            byte[] encoded = Files.readAllBytes(latencyTemp);
            check(encoded.length == 8 && encoded[0] == 0 && encoded[5] == 1
                            && encoded[6] == 2 && encoded[7] == 3,
                    "latency bytes must use big-endian network order");
            DarkyAudioBridge.writeLatency(latencyFile, -5L);
            latencyFile.seek(0L);
            check(latencyFile.readLong() == 0L, "negative latency must clamp to zero");
            DarkyAudioBridge.writeLatency(latencyFile,
                    DarkyAudioBridge.MAX_LATENCY_FRAMES + 100L);
            latencyFile.seek(0L);
            check(latencyFile.readLong() == DarkyAudioBridge.MAX_LATENCY_FRAMES,
                    "oversized latency must clamp to the pipeline bound");
            latencyFile.close();
        } finally {
            Files.deleteIfExists(latencyTemp);
        }

        final byte[] source = "abcdefghij".getBytes(StandardCharsets.US_ASCII);
        final ByteArrayOutputStream written = new ByteArrayOutputStream();
        DarkyAudioBridge.Sink partialSink = new DarkyAudioBridge.Sink() {
            private int calls;

            @Override
            public int write(byte[] data, int offset, int length) {
                calls++;
                int amount = Math.min(3, length);
                written.write(data, offset, amount);
                return amount;
            }
        };
        check(DarkyAudioBridge.writeFully(partialSink, source, source.length),
                "partial writes must be retried until all bytes are sent");
        check(java.util.Arrays.equals(written.toByteArray(), source),
                "every PCM byte must be written exactly once");

        DarkyAudioBridge.Sink brokenSink = new DarkyAudioBridge.Sink() {
            @Override
            public int write(byte[] data, int offset, int length) {
                return -3;
            }
        };
        check(!DarkyAudioBridge.writeFully(brokenSink, source, source.length),
                "negative AudioTrack write must abort the stream");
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

    static final class RecordingImeActivity extends DarkyActivity {
        int before = -1;
        int after = -1;

        @Override
        void notifyImeDelete(int beforeLength, int afterLength) {
            before = beforeLength;
            after = afterLength;
        }
    }

    private static Object allocateInstance(Class<?> type) throws Exception {
        Class<?> unsafeClass = Class.forName("sun.misc.Unsafe");
        Field field = unsafeClass.getDeclaredField("theUnsafe");
        field.setAccessible(true);
        Object unsafe = field.get(null);
        Method allocate = unsafeClass.getMethod("allocateInstance", Class.class);
        return allocate.invoke(unsafe, type);
    }

    private static DarkyInputConnectionBase imeConnection(
            DarkyActivity activity, String composing) throws Exception {
        DarkyInputConnectionBase connection =
                (DarkyInputConnectionBase) allocateInstance(DarkyInputConnectionBase.class);
        Field activityField = DarkyInputConnectionBase.class.getDeclaredField("activity");
        activityField.setAccessible(true);
        activityField.set(connection, activity);
        Field composingField = DarkyInputConnectionBase.class.getDeclaredField("composing");
        composingField.setAccessible(true);
        composingField.set(connection, composing);
        return connection;
    }

    private static String composingOf(DarkyInputConnectionBase connection) throws Exception {
        Field composingField = DarkyInputConnectionBase.class.getDeclaredField("composing");
        composingField.setAccessible(true);
        return (String) composingField.get(connection);
    }

    private static void testImeDeleteSurrounding() throws Exception {
        RecordingImeActivity emptyActivity =
                (RecordingImeActivity) allocateInstance(RecordingImeActivity.class);
        DarkyInputConnectionBase empty = imeConnection(emptyActivity, "");
        empty.deleteSurroundingText(1, 0);
        check(emptyActivity.before == 1 && emptyActivity.after == 0,
                "empty composing must forward delete(1, 0), got ("
                        + emptyActivity.before + ", " + emptyActivity.after + ")");

        RecordingImeActivity composingActivity =
                (RecordingImeActivity) allocateInstance(RecordingImeActivity.class);
        DarkyInputConnectionBase withComposing = imeConnection(composingActivity, "a");
        withComposing.deleteSurroundingText(3, 0);
        check(composingOf(withComposing).isEmpty(), "composing text must be trimmed");
        check(composingActivity.before == 2 && composingActivity.after == 0,
                "one composing char must leave delete(2, 0), got ("
                        + composingActivity.before + ", " + composingActivity.after + ")");

        int[] negativeBefore = DarkyInputConnectionBase.deleteSurroundingPlan(-2, 1, 0);
        check(negativeBefore[0] == 0 && negativeBefore[1] == 0 && negativeBefore[2] == 1,
                "negative beforeLength must clamp to (0, 0, 1)");
        int[] negativeAfter = DarkyInputConnectionBase.deleteSurroundingPlan(1, -3, 0);
        check(negativeAfter[0] == 0 && negativeAfter[1] == 1 && negativeAfter[2] == 0,
                "negative afterLength must clamp to (0, 1, 0)");
    }

    private static void testImeTextModel() {
        DarkyImeTextModel model = new DarkyImeTextModel();
        check("".equals(model.beforeCursor(20, "")), "empty model");
        model.appendCommitted("git clone https://github.com/");
        check("https://github.com/".equals(model.beforeCursor(19, "")),
                "model returns tail before cursor");
        check("git clone https://github.com/".equals(model.beforeCursor(64, "")),
                "model returns full context when requested");
        check(model.beforeCursor(0, "").isEmpty(), "zero length returns empty");
        model.clear();
        model.appendCommitted("hi");
        check("hiabc".equals(model.beforeCursor(5, "abc")),
                "composing suffix is included in context");

        // Word separators and newlines reset the line context; control
        // characters do not leak into IME context.
        model.appendCommitted("\nnext");
        check("next".equals(model.snapshot("")), "newline resets context");
        model.appendCommitted("\u0003");
        check(model.snapshot("").isEmpty(), "control char resets context");

        // Deletion removes full code points and never leaves half a surrogate.
        model.appendCommitted("a\uD83D\uDE80b");
        model.deleteBeforeUtf16(1);
        check("a\uD83D\uDE80".equals(model.snapshot("")), "utf16 delete removes b");
        model.deleteBeforeCodePoints(1);
        check("a".equals(model.snapshot("")), "code point delete removes rocket");
        model.deleteBeforeUtf16(2);
        check(model.snapshot("").isEmpty(), "delete clamps at empty");

        // The context window has a bounded size and trims on code point edges.
        StringBuilder longText = new StringBuilder();
        for (int i = 0; i < 600; i++) {
            longText.append(i % 10 == 0 ? "\uD83D\uDE80" : "x");
        }
        model.appendCommitted(longText.toString());
        String snapshot = model.snapshot("");
        check(snapshot.length() <= 512, "snapshot respects max tail length");
        check(snapshot.isEmpty() || !Character.isLowSurrogate(snapshot.charAt(0)),
                "snapshot starts on a code point boundary");
        String window = model.beforeCursor(3, "");
        check(window.length() == 3 && !Character.isLowSurrogate(window.charAt(0)),
                "beforeCursor window does not split a surrogate pair");
    }

    static final class ImeContextActivity extends DarkyActivity {
        DarkyImeTextModel model;
        DarkyImeBridge bridge;
        String preedit = "";
        int deleteCalls;
        int lastDeleteBefore;
        int lastDeleteAfter;
        String lastCommit;

        @Override
        DarkyImeTextModel imeTextModel() {
            return model;
        }

        @Override
        void clearOtherImeComposing(DarkyInputConnectionBase keep) {
            if (bridge != null) {
                bridge.clearOtherImeComposing(keep);
            }
        }

        @Override
        void notifyImePreedit(String text) {
            preedit = text;
        }

        @Override
        void notifyImeCommit(String text) {
            lastCommit = text;
            preedit = "";
        }

        @Override
        void notifyImeDelete(int beforeLength, int afterLength) {
            deleteCalls++;
            lastDeleteBefore = beforeLength;
            lastDeleteAfter = afterLength;
            preedit = "";
        }
    }

    private static void testImeContextAndStaleConnections() throws Exception {
        ImeContextActivity activity =
                (ImeContextActivity) allocateInstance(ImeContextActivity.class);
        activity.model = new DarkyImeTextModel();
        activity.bridge = new DarkyImeBridge(activity);

        DarkyInputConnectionBase first = imeConnection(activity, "");
        DarkyInputConnectionBase second = imeConnection(activity, "");
        activity.bridge.registerInputConnection(first);
        activity.bridge.registerInputConnection(second);

        activity.model.appendCommitted("git clone ");
        first.setComposingText("github", 1);
        check("github".equals(composingOf(first)), "first composing set");
        check("git clone github".equals(first.getTextBeforeCursor(64, 0)),
                "context combines committed tail and composing text");

        // A newer connection taking ownership clears stale composing text on
        // the older connection so it cannot replay the old word later.
        second.setComposingText("git", 1);
        check(composingOf(first).isEmpty(), "old connection composing cleared");
        check("git".equals(composingOf(second)), "new composing retained");
        check("git".equals(activity.preedit), "preedit notified for active connection");

        check("git clone git".equals(activity.model.snapshot(composingOf(second))),
                "context snapshot exposes rolling context");

        activity.model.appendCommitted(" clone ");
        second.setComposingText("https://example.com", 1);
        // deleteSurroundingText consumes composing first, then committed tail.
        second.deleteSurroundingText(3, 0);
        check("https://example.".equals(composingOf(second)),
                "composing trimmed from the end, got " + composingOf(second));
        check("git clone  clone https://example.".equals(
                        second.getTextBeforeCursor(80, 0)),
                "context keeps committed tail after composing trim");
        check(composingOf(first).isEmpty(), "stale connection stays cleared");

        // Deleting past composing removes committed context too.
        second.setComposingText("", 1);
        second.deleteSurroundingText(4, 0);
        check("git clone  cl".equals(activity.model.snapshot("")),
                "committed context follows normal text deletion");
    }


    private static void testImeRecomposeRegion() throws Exception {
        ImeContextActivity activity =
                (ImeContextActivity) allocateInstance(ImeContextActivity.class);
        activity.model = new DarkyImeTextModel();
        activity.bridge = new DarkyImeBridge(activity);
        DarkyInputConnectionBase connection = imeConnection(activity, "");
        activity.bridge.registerInputConnection(connection);

        // Gboard decomposes a URL token: it commits "github.", then marks the
        // whole token as composing and sends replacements starting with the
        // already-committed prefix. The replacement must remove the stale
        // committed suffix instead of echoing "github.github.c".
        activity.model.appendCommitted("echo github.");
        connection.setComposingRegion(5, 12);
        connection.setComposingText("github.c", 1);
        check("github.c".equals(composingOf(connection)),
                "replacement composing text kept, got " + composingOf(connection));
        check("echo ".equals(activity.model.snapshot("")),
                "stale committed URL suffix removed, got " + activity.model.snapshot(""));
        check(activity.deleteCalls == 1
                        && activity.lastDeleteBefore == 7
                        && activity.lastDeleteAfter == 0,
                "must backspace exactly the committed suffix");
        check("echo github.c".equals(connection.getTextBeforeCursor(64, 0)),
                "context after recompose must not contain duplicates");

        connection.setComposingText("github.co", 1);
        check(activity.deleteCalls == 1,
                "further composing updates must not delete committed text again");
        check("echo github.co".equals(connection.getTextBeforeCursor(64, 0)),
                "context tracks growing composing text");

        connection.finishComposingText();
        check("github.co".equals(activity.lastCommit),
                "finish must commit the final URL once");
        check("echo github.co".equals(activity.model.snapshot("")),
                "committed model must contain the URL exactly once");

        // commitText replacing a marked region must also delete the old
        // committed suffix before appending the replacement.
        activity.model.clear();
        activity.model.appendCommitted("echo github.");
        DarkyInputConnectionBase commitConnection = imeConnection(activity, "");
        commitConnection.setComposingRegion(5, 12);
        commitConnection.commitText("github.com", 1);
        check(activity.deleteCalls == 2 && activity.lastDeleteBefore == 7,
                "commitText must remove the marked committed suffix");
        check("github.com".equals(activity.lastCommit),
                "commitText replacement committed, got " + activity.lastCommit);
        check("echo github.com".equals(activity.model.snapshot("")),
                "model contains replacement once, got " + activity.model.snapshot(""));
    }

    static final class RecordingPickActivity extends DarkyActivity {
        boolean notified;
        long notifiedRequestId;
        String notifiedName;

        @Override
        void notifyPickResult(long requestId, String name) {
            notified = true;
            notifiedRequestId = requestId;
            notifiedName = name;
        }
    }

    private static void testPickRequestIdGuards() throws Exception {
        RecordingPickActivity activity =
                (RecordingPickActivity) allocateInstance(RecordingPickActivity.class);
        Field activeField =
                DarkyActivity.class.getDeclaredField("activePick");
        activeField.setAccessible(true);
        java.util.concurrent.atomic.AtomicReference<DarkyShareBridge.PickSession> active =
                new java.util.concurrent.atomic.AtomicReference<DarkyShareBridge.PickSession>();
        activeField.set(activity, active);

        check(DarkyShareBridge.pickActivityRequestCode(1L) == 5103,
                "request id 1 must use first safe code");
        check(DarkyShareBridge.pickActivityRequestCode(2L) == 5104,
                "distinct request ids must use distinct activity codes");
        long huge = DarkyShareBridge.pickActivityRequestCode(Long.MAX_VALUE);
        check(huge >= 5103L && huge <= 5358L,
                "wrapped request codes must stay in safe slice, got " + huge);

        DarkyShareBridge.PickSession session7 = new DarkyShareBridge.PickSession(
                7L, DarkyShareBridge.pickActivityRequestCode(7L), "/tmp/pick");
        active.set(session7);
        DarkyShareBridge.completePick(activity, 6L, "stale");
        check(!activity.notified, "stale completion must not notify");
        check(active.get() == session7,
                "stale completion must not clear newer picker session");
        DarkyShareBridge.cancelPick(activity, 6L);
        check(active.get() == session7,
                "stale cancel must not clear newer picker session");

        DarkyShareBridge.onActivityResult(
                activity, session7.activityRequestCode + 1,
                DarkyActivity.RESULT_OK, null);
        check(!activity.notified && active.get() == session7,
                "mismatched requestCode must not complete or clear active session");
        check("/tmp/pick".equals(session7.destinationDir),
                "session destination must remain immutable until completion");

        DarkyShareBridge.onActivityResult(
                activity, session7.activityRequestCode,
                DarkyActivity.RESULT_CANCELED, null);
        check(activity.notified && activity.notifiedRequestId == 7L
                        && activity.notifiedName == null,
                "matching cancel result must notify its request id with null name");
        check(active.get() == null,
                "matching result must atomically clear active session and destination");
        activity.notified = false;
        activity.notifiedRequestId = -1L;
        activity.notifiedName = null;

        DarkyShareBridge.PickSession session8 = new DarkyShareBridge.PickSession(
                8L, DarkyShareBridge.pickActivityRequestCode(8L), "/tmp/new");
        active.set(session8);
        DarkyShareBridge.onActivityResult(
                activity, session7.activityRequestCode,
                DarkyActivity.RESULT_OK, null);
        check(!activity.notified && active.get() == session8,
                "late result from timed-out picker must not clear newer session");
        DarkyShareBridge.completePick(activity, 7L, "late.txt");
        check(!activity.notified && active.get() == session8,
                "late completion must not clear newer session");

        DarkyShareBridge.completePick(activity, 8L, "picked.txt");
        check(activity.notified && activity.notifiedRequestId == 8L,
                "matching completion must notify its request id");
        check("picked.txt".equals(activity.notifiedName),
                "matching completion must deliver its file name");
        check(active.get() == null,
                "matching completion must atomically clear active session");

        DarkyShareBridge.PickSession session9 = new DarkyShareBridge.PickSession(
                9L, DarkyShareBridge.pickActivityRequestCode(9L), "/tmp/cancel");
        active.set(session9);
        DarkyShareBridge.cancelPick(activity, 9L);
        check(active.get() == null,
                "matching cancel must clear active session and destination");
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

    private static void testClipboardMimeCoercion() throws Exception {
        Method method = DarkyClipboardBridge.class.getDeclaredMethod(
                "shouldCoerceClipMimeTypes", String[].class);
        method.setAccessible(true);
        check(!(Boolean) method.invoke(null, (Object) new String[] {"image/png"}),
                "image/png must not be coerced to text");
        check(!(Boolean) method.invoke(null, (Object) new String[0]),
                "empty MIME list must not be coerced to text");
        check(!(Boolean) method.invoke(null, (Object) null),
                "null MIME list must not be coerced to text");
        check((Boolean) method.invoke(null, (Object) new String[] {"text/plain"}),
                "text/plain must be coerced to text");
        check((Boolean) method.invoke(null, (Object) new String[] {"text/html"}),
                "text/html must be coerced to text");
        check((Boolean) method.invoke(null, (Object) new String[] {"image/png", "text/uri-list"}),
                "mixed MIME list with text/ must be coerced");
    }

    private static void testRelaunchTiming() throws Exception {
        Class<?> bridge = Class.forName("dev.darky.darky.DarkySessionBridge");
        Method method = bridge.getDeclaredMethod(
                "relaunchKillReached", boolean.class, long.class, long.class);
        method.setAccessible(true);
        check(!(Boolean) method.invoke(null, false, 0L, 600L),
                "kill must wait until teardown completes or timeout");
        check(!(Boolean) method.invoke(null, false, 599L, 600L),
                "kill must still wait just before timeout");
        check((Boolean) method.invoke(null, false, 600L, 600L),
                "kill must proceed at timeout");
        check((Boolean) method.invoke(null, true, 0L, 600L),
                "kill must proceed once teardown complete");
        Field maxWait = bridge.getDeclaredField("RELAUNCH_TEARDOWN_MAX_WAIT_MS");
        maxWait.setAccessible(true);
        Field alarmDelay = bridge.getDeclaredField("RELAUNCH_ALARM_DELAY_MS");
        alarmDelay.setAccessible(true);
        long maxWaitMs = maxWait.getLong(null);
        long alarmDelayMs = alarmDelay.getLong(null);
        check(alarmDelayMs > maxWaitMs,
                "alarm offset must strictly exceed teardown wait");
    }

    private static void testRelaunchNotificationCleanup() throws Exception {
        check(DarkyNotifications.NOTIFICATION_RELAUNCH == 1002,
                "relaunch notification id must stay 1002");
        DarkyNotifications.cancelRelaunch(null);
    }

    private static void testHardwareMetaState() throws Exception {
        final int actionDown = 0;
        final int actionUp = 1;
        final int shiftAgg = 0x1;
        final int shiftLeft = 0x40;
        final int shiftRight = 0x80;
        final int shiftMask = shiftAgg | shiftLeft | shiftRight;
        final int ctrlAgg = 0x1000;
        final int ctrlLeft = 0x2000;
        final int ctrlRight = 0x4000;
        final int ctrlMask = ctrlAgg | ctrlLeft | ctrlRight;
        final int metaAgg = 0x10000;
        final int metaLeft = 0x20000;
        final int metaRight = 0x40000;
        final int metaMask = metaAgg | metaLeft | metaRight;

        check(normalizeHardwareMeta(59, actionDown, 0) == (shiftAgg | shiftLeft),
                "Shift Left down must set aggregate and its side bit");
        check(normalizeHardwareMeta(60, actionDown, 0) == (shiftAgg | shiftRight),
                "Shift Right down must set aggregate and its side bit");
        int bothShift = normalizeHardwareMeta(60, actionDown, shiftMask);
        check(bothShift == shiftMask, "holding both shifts keeps both side bits");
        int afterLeftUp = normalizeHardwareMeta(59, actionUp, bothShift);
        check(afterLeftUp == (shiftAgg | shiftRight),
                "releasing Left keeps Right side and aggregate, got " + afterLeftUp);
        int afterRightUp = normalizeHardwareMeta(60, actionUp, afterLeftUp);
        check(afterRightUp == 0,
                "releasing Right clears aggregate when no side remains");
        check(normalizeHardwareMeta(59, actionUp, shiftAgg) == 0,
                "releasing Left when only aggregate is set clears it");
        check(normalizeHardwareMeta(60, actionUp, shiftMask | ctrlAgg)
                        == (shiftAgg | shiftLeft | ctrlAgg),
                "shift right up keeps remaining left shift and Ctrl");
        check(normalizeHardwareMeta(113, actionDown, 0) == (ctrlAgg | ctrlLeft),
                "Ctrl Left down must set aggregate and left bit");
        check(normalizeHardwareMeta(114, actionUp, ctrlMask | shiftAgg)
                        == (ctrlAgg | ctrlLeft | shiftAgg),
                "Ctrl Right up must keep remaining left Ctrl and Shift");
        check(normalizeHardwareMeta(117, actionDown, 0) == (metaAgg | metaLeft),
                "Meta Left down must set aggregate and left bit");
        check(normalizeHardwareMeta(118, actionUp, metaMask) == (metaAgg | metaLeft),
                "Meta Right up must keep remaining left Meta");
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
