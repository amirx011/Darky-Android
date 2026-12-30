package dev.darky.darky;

import android.content.Context;
import android.os.SystemClock;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.View;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.CompletionInfo;
import android.view.inputmethod.CorrectionInfo;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.ExtractedText;
import android.view.inputmethod.ExtractedTextRequest;
import android.view.inputmethod.InputMethodManager;

/**
 * Package-private InputConnection implementation bridged to Rust over JNI.
 * Bridges Android IME edits directly to the Rust terminal input queue.
 */
class DarkyInputConnectionBase extends BaseInputConnection {
    private final DarkyActivity activity;
    private final View targetView;
    /** Current composing (preedit) text, not yet sent to the terminal. */
    private String composing = "";
    /**
     * Some IMEs (Gboard URL/word handling) call setComposingRegion() over
     * text that was already committed to the terminal, then send a
     * setComposingText() that replaces that region. Remember the marked
     * range so the stale committed suffix can be removed once before the
     * replacement composing text is shown.
     */
    private boolean hasPendingRegion = false;
    private int pendingRegionStart = -1;
    private int pendingRegionEnd = -1;
    /** Uptime of the last locally committed IME text, or -1 if none yet. */
    private long lastCommitUptimeMs = -1L;
    /** Fallback context model for host tests that allocate without a bridge. */
    private DarkyImeTextModel localTextModel;
    /**
     * Minimum gap between an IME commit and a following confirm action
     * (Enter/Done). Some IMEs call finishComposingText() and then
     * performEditorAction() in the same tick; when the commit carries a
     * control byte (e.g. Ctrl-C via a latched keybar modifier), delivering
     * Enter that fast races bash readline's SIGINT cleanup and can execute
     * a truncated command such as `bc`.
     */
    private static final long IME_COMMIT_CONFIRM_GAP_MS = 80L;

    DarkyInputConnectionBase(DarkyActivity activity, View targetView) {
        super(targetView, false);
        this.activity = activity;
        this.targetView = targetView;
    }

    void clearComposingSilently() {
        composing = "";
        clearPendingRegion();
    }

    private void clearPendingRegion() {
        hasPendingRegion = false;
        pendingRegionStart = -1;
        pendingRegionEnd = -1;
    }

    private DarkyImeTextModel textModel() {
        DarkyImeTextModel shared = activity.imeTextModel();
        if (shared != null) {
            return shared;
        }
        if (localTextModel == null) {
            localTextModel = new DarkyImeTextModel();
        }
        return localTextModel;
    }

    private void clearOtherConnections() {
        activity.clearOtherImeComposing(this);
    }

    private void setComposingState(String text) {
        composing = text == null ? "" : text;
        clearOtherConnections();
        activity.notifyImePreedit(composing);
    }

    private static long uptimeMillis() {
        try {
            return SystemClock.uptimeMillis();
        } catch (RuntimeException | LinkageError ignored) {
            // Host-side unit tests run against Android stub classes.
            return 0L;
        }
    }

    /** Remaining delay so a confirm action lands at least the gap after a commit. */
    static long confirmActionDelayMs(long nowUptimeMs, long lastCommitUptimeMs) {
        if (lastCommitUptimeMs < 0L) {
            return 0L;
        }
        long elapsed = nowUptimeMs - lastCommitUptimeMs;
        if (elapsed < 0L) {
            return IME_COMMIT_CONFIRM_GAP_MS;
        }
        if (elapsed >= IME_COMMIT_CONFIRM_GAP_MS) {
            return 0L;
        }
        return IME_COMMIT_CONFIRM_GAP_MS - elapsed;
    }

    private void notifyCommit(String text) {
        lastCommitUptimeMs = uptimeMillis();
        textModel().appendCommitted(text);
        clearOtherConnections();
        activity.notifyImeCommit(text);
    }

    private void restartImeAfterLocalFlush() {
        InputMethodManager imm =
                (InputMethodManager) activity.getSystemService(Context.INPUT_METHOD_SERVICE);
        if (imm != null) {
            imm.restartInput(targetView);
        }
    }

    private static boolean isConfirmImeAction(int actionId) {
        return actionId == EditorInfo.IME_ACTION_DONE
                || actionId == EditorInfo.IME_ACTION_SEND
                || actionId == EditorInfo.IME_ACTION_GO;
    }

    private void flushComposing() {
        if (composing.isEmpty()) {
            return;
        }
        String text = composing;
        composing = "";
        // Commit clears the composing state atomically on the Rust side;
        // sending a separate empty preedit first would flash a blank frame.
        notifyCommit(text);
    }

    /** Delete a committed suffix of the text model (and its terminal echo). */
    private void deleteCommittedSuffix(int keepUtf16) {
        String tail = textModel().snapshot("");
        int modelLen = tail.length();
        int keep = Math.max(0, Math.min(keepUtf16, modelLen));
        int deleteUtf16 = modelLen - keep;
        if (deleteUtf16 <= 0) {
            return;
        }
        int deleteCodePoints = utf16CharsToTrailingCodePoints(tail, deleteUtf16);
        textModel().deleteBeforeUtf16(deleteUtf16);
        clearOtherConnections();
        activity.notifyImeDelete(deleteCodePoints, 0);
    }

    /** Resolve a pending setComposingRegion() range before replacing it. */
    private void preparePendingRegionReplacement() {
        if (!hasPendingRegion) {
            return;
        }
        String buffer = textModel().snapshot(composing);
        int modelLen = textModel().length("");
        int bufferLen = buffer.length();
        int start = Math.max(0, Math.min(pendingRegionStart, bufferLen));
        int end = Math.max(start, Math.min(pendingRegionEnd, bufferLen));
        clearPendingRegion();
        if (end != bufferLen) {
            // Region not ending at the cursor: leave the committed text alone.
            return;
        }
        if (start < modelLen) {
            deleteCommittedSuffix(start);
        } else if (start > modelLen) {
            int prefixLen = Math.min(start - modelLen, composing.length());
            if (prefixLen > 0) {
                String prefix = composing.substring(0, prefixLen);
                composing = "";
                notifyCommit(prefix);
            }
        }
    }

    private void commitReplacingComposing(String text) {
        String next = text == null ? "" : text;
        if (hasPendingRegion) {
            String buffer = textModel().snapshot(composing);
            int modelLen = textModel().length("");
            int bufferLen = buffer.length();
            int start = Math.max(0, Math.min(pendingRegionStart, bufferLen));
            int end = Math.max(start, Math.min(pendingRegionEnd, bufferLen));
            boolean endsAtCursor = end == bufferLen;
            clearPendingRegion();
            if (endsAtCursor) {
                if (start < modelLen) {
                    deleteCommittedSuffix(start);
                } else if (start > modelLen) {
                    int prefixLen = Math.min(start - modelLen, composing.length());
                    next = composing.substring(0, prefixLen) + next;
                }
            }
        }
        composing = "";
        if (!next.isEmpty()) {
            notifyCommit(next);
        } else {
            clearOtherConnections();
            activity.notifyImePreedit("");
        }
    }

    static int utf16CharsToTrailingCodePoints(CharSequence text, int utf16Count) {
        int len = text.length();
        if (utf16Count <= 0 || len == 0) {
            return 0;
        }
        int start = Math.max(0, len - utf16Count);
        // Avoid splitting a surrogate pair.
        if (start > 0 && Character.isLowSurrogate(text.charAt(start))
                && Character.isHighSurrogate(text.charAt(start - 1))) {
            start--;
        }
        return Character.codePointCount(text, start, len);
    }

    private int trimComposingCodePoints(int count) {
        if (count <= 0 || composing.isEmpty()) {
            return count;
        }
        int end = composing.length();
        int removed = 0;
        while (removed < count && end > 0) {
            int cp = composing.codePointBefore(end);
            end -= Character.charCount(cp);
            removed++;
        }
        setComposingState(composing.substring(0, end));
        return count - removed;
    }

    @Override
    public boolean commitText(CharSequence text, int newCursorPosition) {
        commitReplacingComposing(text == null ? "" : text.toString());
        return true;
    }

    @Override
    public boolean setComposingText(CharSequence text, int newCursorPosition) {
        String next = text == null ? "" : text.toString();
        if (hasPendingRegion) {
            preparePendingRegionReplacement();
        }
        setComposingState(next);
        return true;
    }

    @Override
    public boolean finishComposingText() {
        clearPendingRegion();
        // Android keeps composing text in the editor when composition ends;
        // the terminal has no editor buffer, so commit it instead of dropping it.
        flushComposing();
        return true;
    }

    @Override
    public boolean setComposingRegion(int start, int end) {
        hasPendingRegion = true;
        pendingRegionStart = Math.min(start, end);
        pendingRegionEnd = Math.max(start, end);
        return true;
    }

    static int[] deleteSurroundingPlan(int beforeLength, int afterLength, int composingLength) {
        int safeBefore = Math.max(0, beforeLength);
        int safeAfter = Math.max(0, afterLength);
        int consumedUtf16 = safeBefore > 0
                ? Math.min(safeBefore, composingLength)
                : 0;
        int remaining = safeBefore - consumedUtf16;
        return new int[] {consumedUtf16, remaining, safeAfter};
    }

    @Override
    public boolean deleteSurroundingText(int beforeLength, int afterLength) {
        clearPendingRegion();
        if (beforeLength > 0 || afterLength > 0) {
            int[] plan = deleteSurroundingPlan(beforeLength, afterLength, composing.length());
            int consumedUtf16 = plan[0];
            int remaining = plan[1];
            int trailing = plan[2];
            if (consumedUtf16 > 0) {
                trimComposingCodePoints(
                        utf16CharsToTrailingCodePoints(composing, consumedUtf16));
            }
            if (remaining > 0) {
                textModel().deleteBeforeUtf16(remaining);
            }
            if (remaining > 0 || trailing > 0) {
                clearOtherConnections();
                activity.notifyImeDelete(remaining, trailing);
            }
        }
        return true;
    }

    @Override
    public boolean deleteSurroundingTextInCodePoints(int beforeLength, int afterLength) {
        clearPendingRegion();
        if (beforeLength > 0 || afterLength > 0) {
            int before = beforeLength > 0
                    ? trimComposingCodePoints(beforeLength)
                    : beforeLength;
            if (before > 0) {
                textModel().deleteBeforeCodePoints(before);
            }
            if (before > 0 || afterLength > 0) {
                clearOtherConnections();
                activity.notifyImeDelete(before, afterLength);
            }
        }
        return true;
    }

    private static boolean isSpecialImeKey(int keyCode) {
        return keyCode == KeyEvent.KEYCODE_ENTER
                || keyCode == KeyEvent.KEYCODE_NUMPAD_ENTER
                || keyCode == KeyEvent.KEYCODE_DEL
                || keyCode == KeyEvent.KEYCODE_FORWARD_DEL
                || keyCode == KeyEvent.KEYCODE_ESCAPE
                || keyCode == KeyEvent.KEYCODE_TAB
                || keyCode == KeyEvent.KEYCODE_DPAD_LEFT
                || keyCode == KeyEvent.KEYCODE_DPAD_RIGHT
                || keyCode == KeyEvent.KEYCODE_DPAD_UP
                || keyCode == KeyEvent.KEYCODE_DPAD_DOWN
                || keyCode == KeyEvent.KEYCODE_MOVE_HOME
                || keyCode == KeyEvent.KEYCODE_MOVE_END
                || keyCode == KeyEvent.KEYCODE_PAGE_UP
                || keyCode == KeyEvent.KEYCODE_PAGE_DOWN
                || keyCode == KeyEvent.KEYCODE_INSERT
                || (keyCode >= KeyEvent.KEYCODE_F1 && keyCode <= KeyEvent.KEYCODE_F12);
    }

    @Override
    public boolean sendKeyEvent(KeyEvent event) {
        if (event == null) {
            return true;
        }
        clearPendingRegion();
        int action = event.getAction();
        if (action == KeyEvent.ACTION_MULTIPLE) {
            String chars = event.getCharacters();
            boolean hadComposing = !composing.isEmpty();
            flushComposing();
            if (chars != null && !chars.isEmpty()) {
                notifyCommit(chars);
            }
            if (hadComposing) {
                restartImeAfterLocalFlush();
            }
            return true;
        }
        if (action == KeyEvent.ACTION_DOWN) {
            int keyCode = event.getKeyCode();
            if (!isSpecialImeKey(keyCode)
                    && !event.isCtrlPressed()
                    && !event.isAltPressed()
                    && !event.isMetaPressed()) {
                int codePoint = event.getUnicodeChar();
                if (codePoint > 0
                        && (codePoint & KeyCharacterMap.COMBINING_ACCENT) == 0
                        && !Character.isISOControl(codePoint)) {
                    String chars = new String(Character.toChars(codePoint));
                    boolean hadComposing = !composing.isEmpty();
                    flushComposing();
                    notifyCommit(chars);
                    if (hadComposing) {
                        restartImeAfterLocalFlush();
                    }
                    return true;
                }
            }
            if (keyCode == KeyEvent.KEYCODE_DEL && !composing.isEmpty()) {
                trimComposingCodePoints(1);
                return true;
            }
            boolean hadComposing = !composing.isEmpty();
            boolean confirmKey = keyCode == KeyEvent.KEYCODE_ENTER
                    || keyCode == KeyEvent.KEYCODE_NUMPAD_ENTER;
            flushComposing();
            if (keyCode == KeyEvent.KEYCODE_DEL) {
                textModel().deleteBeforeCodePoints(1);
            } else if (keyCode != KeyEvent.KEYCODE_FORWARD_DEL) {
                // Enter, Escape, Tab, cursor/navigation keys and meta
                // shortcuts leave the shell line at an unknown position.
                textModel().clear();
            } else if (event.isCtrlPressed() || event.isAltPressed()
                    || event.isMetaPressed()) {
                textModel().clear();
            }
            long delayMs = confirmKey
                    ? confirmActionDelayMs(uptimeMillis(), lastCommitUptimeMs)
                    : 0L;
            if (delayMs > 0L) {
                final int delayedKey = keyCode;
                final int delayedMeta = event.getMetaState();
                targetView.postDelayed(new Runnable() {
                    @Override
                    public void run() {
                        activity.notifyImeKey(delayedKey, delayedMeta);
                    }
                }, delayMs);
            } else {
                activity.notifyImeKey(keyCode, event.getMetaState());
            }
            // Some IMEs finishAndCommit composing text before delivering
            // Enter/Done, leaving `composing` empty here while their own
            // word buffer is stale. Restart on confirm keys/actions too.
            if (hadComposing || confirmKey) {
                restartImeAfterLocalFlush();
            }
        }
        return true;
    }

    @Override
    public boolean performEditorAction(int actionId) {
        clearPendingRegion();
        boolean hadComposing = !composing.isEmpty();
        flushComposing();
        textModel().clear();
        boolean confirmAction = isConfirmImeAction(actionId);
        long delayMs = (hadComposing || confirmAction)
                ? confirmActionDelayMs(uptimeMillis(), lastCommitUptimeMs)
                : 0L;
        if (delayMs > 0L) {
            final int delayedAction = actionId;
            targetView.postDelayed(new Runnable() {
                @Override
                public void run() {
                    activity.notifyImeAction(delayedAction);
                }
            }, delayMs);
        } else {
            activity.notifyImeAction(actionId);
        }
        if (hadComposing || confirmAction) {
            restartImeAfterLocalFlush();
        }
        return true;
    }

    @Override
    public boolean commitCompletion(CompletionInfo text) {
        if (text != null && text.getText() != null) {
            commitReplacingComposing(text.getText().toString());
        }
        return true;
    }

    @Override
    public boolean commitCorrection(CorrectionInfo correctionInfo) {
        if (correctionInfo != null && correctionInfo.getNewText() != null) {
            commitReplacingComposing(correctionInfo.getNewText().toString());
        }
        return true;
    }

    @Override
    public CharSequence getTextBeforeCursor(int length, int flags) {
        return textModel().beforeCursor(length, composing);
    }

    @Override
    public CharSequence getTextAfterCursor(int length, int flags) {
        return "";
    }

    @Override
    public CharSequence getSelectedText(int flags) {
        return null;
    }

    @Override
    public ExtractedText getExtractedText(ExtractedTextRequest request, int flags) {
        String text = textModel().snapshot(composing);
        ExtractedText extracted = new ExtractedText();
        extracted.text = text;
        extracted.startOffset = 0;
        extracted.partialStartOffset = 0;
        extracted.partialEndOffset = text.length();
        extracted.selectionStart = text.length();
        extracted.selectionEnd = text.length();
        extracted.flags = 0;
        return extracted;
    }

    @Override
    public int getCursorCapsMode(int reqModes) {
        return 0;
    }

    @Override
    public boolean setSelection(int start, int end) {
        return true;
    }

    @Override
    public boolean clearMetaKeyStates(int states) {
        return true;
    }

    @Override
    public boolean reportFullscreenMode(boolean enabled) {
        return true;
    }

    @Override
    public boolean beginBatchEdit() {
        return true;
    }

    @Override
    public boolean endBatchEdit() {
        return true;
    }
}
