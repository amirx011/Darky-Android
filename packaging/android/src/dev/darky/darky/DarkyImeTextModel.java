package dev.darky.darky;

/**
 * Small rolling model of the text most recently committed to the terminal
 * through the soft keyboard. IMEs such as Gboard query getTextBeforeCursor()
 * to decide word boundaries and composing ranges; returning an empty editor
 * makes them replay stale composing words after Backspace. The terminal has
 * no editable text widget, so this mirrors the keyboard-visible suffix.
 */
final class DarkyImeTextModel {
    private static final int MAX_TAIL = 512;
    private final StringBuilder tail = new StringBuilder();

    synchronized void clear() {
        tail.setLength(0);
    }

    synchronized void appendCommitted(String text) {
        if (text == null || text.isEmpty()) {
            return;
        }
        for (int i = 0; i < text.length(); i++) {
            char ch = text.charAt(i);
            if (ch == '\r' || ch == '\n') {
                // A new command line invalidates the old line context.
                tail.setLength(0);
            } else if (ch < 0x20 && ch != '\t') {
                // Control shortcuts (Ctrl-C, etc.) change shell state.
                tail.setLength(0);
            } else {
                tail.append(ch);
            }
        }
        trimToLimit();
    }

    synchronized void deleteBeforeUtf16(int utf16Count) {
        int remaining = Math.max(0, utf16Count);
        while (remaining > 0 && tail.length() > 0) {
            int end = tail.length();
            int start = end - 1;
            if (start > 0
                    && Character.isLowSurrogate(tail.charAt(start))
                    && Character.isHighSurrogate(tail.charAt(start - 1))) {
                start--;
            }
            tail.setLength(start);
            remaining -= end - start;
        }
    }

    synchronized void deleteBeforeCodePoints(int codePointCount) {
        int remaining = Math.max(0, codePointCount);
        while (remaining > 0 && tail.length() > 0) {
            int end = tail.length();
            int start = end - Character.charCount(tail.codePointBefore(end));
            tail.setLength(start);
            remaining--;
        }
    }

    synchronized String snapshot(String composing) {
        String suffix = composing == null ? "" : composing;
        int suffixLen = suffix.length();
        if (suffixLen >= MAX_TAIL) {
            return trimLeadingSurrogate(suffix.substring(suffixLen - MAX_TAIL));
        }
        int tailTake = Math.min(tail.length(), MAX_TAIL - suffixLen);
        int start = tail.length() - tailTake;
        String prefix = tail.substring(start);
        return trimLeadingSurrogate(prefix + suffix);
    }

    /** Return at most {@code length} UTF-16 chars ending at the cursor. */
    synchronized String beforeCursor(int length, String composing) {
        if (length <= 0) {
            return "";
        }
        String all = snapshot(composing);
        int take = Math.min(length, all.length());
        int start = all.length() - take;
        String result = all.substring(start);
        // Do not expose half of a surrogate pair at the window boundary.
        if (result.length() > 0
                && Character.isLowSurrogate(result.charAt(0))
                && start > 0
                && Character.isHighSurrogate(all.charAt(start - 1))) {
            result = result.substring(1);
        }
        return result;
    }

    synchronized int length(String composing) {
        return snapshot(composing).length();
    }

    private void trimToLimit() {
        if (tail.length() <= MAX_TAIL) {
            return;
        }
        int start = tail.length() - MAX_TAIL;
        if (start < tail.length()
                && Character.isLowSurrogate(tail.charAt(start))
                && start > 0
                && Character.isHighSurrogate(tail.charAt(start - 1))) {
            start--;
        }
        tail.delete(0, start);
    }

    private static String trimLeadingSurrogate(String text) {
        if (text.length() > 0 && Character.isLowSurrogate(text.charAt(0))) {
            return text.substring(1);
        }
        return text;
    }
}
