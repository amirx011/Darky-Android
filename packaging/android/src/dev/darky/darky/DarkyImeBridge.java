package dev.darky.darky;

import android.content.Context;
import android.graphics.Rect;
import android.os.Build;
import android.text.InputType;
import android.util.DisplayMetrics;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewTreeObserver;
import android.view.WindowManager;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsAnimation;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;
import android.widget.FrameLayout;

import java.lang.ref.WeakReference;
import java.util.ArrayList;
import java.util.List;

/** Package-private helper for the hidden IME view, insets and input connections. */
final class DarkyImeBridge {
    private final DarkyActivity activity;
    private DarkyImeView imeView;
    /**
     * Every InputConnection handed to the IME, weakly held. Some IMEs keep
     * calling an older connection until restartInput() completes, so resetting
     * only the newest one leaves stale composing text that gets committed as a
     * duplicate (and with a latched Ctrl, as stray control bytes).
     */
    private final List<WeakReference<DarkyInputConnectionBase>> inputConnections =
            new ArrayList<WeakReference<DarkyInputConnectionBase>>();

    DarkyImeBridge(DarkyActivity activity) {
        this.activity = activity;
    }

    View imeDecorView() {
        Window window = activity.getWindow();
        return window != null ? window.getDecorView() : null;
    }

    void installImeInputView() {
        if (imeView != null) {
            return;
        }
        ViewGroup content = activity.findViewById(android.R.id.content);
        if (content == null) {
            View decor = imeDecorView();
            if (decor instanceof ViewGroup) {
                content = (ViewGroup) decor;
            }
        }
        if (content == null) {
            return;
        }
        DarkyImeView view = new DarkyImeView(activity, this);
        view.setFocusable(true);
        view.setFocusableInTouchMode(true);
        view.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_NO);
        view.setClickable(false);
        view.setLongClickable(false);
        FrameLayout.LayoutParams params = new FrameLayout.LayoutParams(1, 1);
        params.gravity = Gravity.TOP | Gravity.START;
        content.addView(view, params);
        imeView = view;
        view.post(new Runnable() {
            @Override
            public void run() {
                ensureImeViewFocused();
            }
        });
    }

    void ensureImeViewFocused() {
        if (imeView == null) {
            return;
        }
        if (!imeView.hasFocus()) {
            imeView.requestFocus();
        }
    }

    /**
     * Called from Rust through JNI to focus the IME view and show the IME.
     * Posting to the UI thread keeps native callers from ever blocking on the
     * Android main looper during lifecycle handshakes.
     */
    void showIme() {
        activity.runOnUiThread(new Runnable() {
            @Override
            public void run() {
                ensureImeViewFocused();
                View target = imeView != null ? imeView : imeDecorView();
                if (target == null) {
                    return;
                }
                InputMethodManager imm =
                        (InputMethodManager) activity.getSystemService(Context.INPUT_METHOD_SERVICE);
                if (imm != null) {
                    imm.showSoftInput(target, InputMethodManager.SHOW_IMPLICIT);
                }
            }
        });
    }

    void registerInputConnection(DarkyInputConnectionBase connection) {
        synchronized (inputConnections) {
            for (int i = inputConnections.size() - 1; i >= 0; i--) {
                DarkyInputConnectionBase existing = inputConnections.get(i).get();
                if (existing == null || existing == connection) {
                    inputConnections.remove(i);
                }
            }
            inputConnections.add(new WeakReference<DarkyInputConnectionBase>(connection));
        }
    }

    void clearAllImeComposing() {
        clearOtherImeComposing(null);
    }

    /** Discard composing text on every connection except {@code keep}. */
    void clearOtherImeComposing(DarkyInputConnectionBase keep) {
        synchronized (inputConnections) {
            for (int i = inputConnections.size() - 1; i >= 0; i--) {
                DarkyInputConnectionBase connection = inputConnections.get(i).get();
                if (connection == null) {
                    inputConnections.remove(i);
                } else if (connection != keep) {
                    connection.clearComposingSilently();
                }
            }
        }
    }

    /** Called from Rust through JNI to discard any active IME composing text. */
    void resetImeInput() {
        activity.runOnUiThread(new Runnable() {
            @Override
            public void run() {
                if (imeView == null) {
                    return;
                }
                clearAllImeComposing();
                InputMethodManager imm =
                        (InputMethodManager) activity.getSystemService(Context.INPUT_METHOD_SERVICE);
                if (imm != null) {
                    imm.restartInput(imeView);
                }
            }
        });
    }

    /** Called from Rust through JNI to hide the soft keyboard. */
    void hideIme() {
        activity.runOnUiThread(new Runnable() {
            @Override
            public void run() {
                View target = imeView != null ? imeView : imeDecorView();
                if (target == null) {
                    return;
                }
                InputMethodManager imm =
                        (InputMethodManager) activity.getSystemService(Context.INPUT_METHOD_SERVICE);
                if (imm != null) {
                    imm.hideSoftInputFromWindow(target.getWindowToken(), 0);
                }
            }
        });
    }

    int imeScreenHeight() {
        WindowManager wm = activity.getWindowManager();
        if (wm == null) {
            return 0;
        }
        if (Build.VERSION.SDK_INT >= 30) {
            try {
                return wm.getMaximumWindowMetrics().getBounds().height();
            } catch (RuntimeException ignored) {
                // Fall through to the legacy display metrics path.
            }
        }
        DisplayMetrics metrics = new DisplayMetrics();
        wm.getDefaultDisplay().getRealMetrics(metrics);
        return metrics.heightPixels;
    }

    /**
     * Track system-bar and IME insets in Rust and keep the window edge-to-edge.
     * On API 30+ WindowInsetsAnimation.Callback reports per-frame IME insets
     * during the keyboard animation; older releases use root window insets.
     */
    void installImeInsetsTracking() {
        Window window = activity.getWindow();
        if (window == null) {
            return;
        }
        final View decor = window.getDecorView();
        if (decor == null) {
            return;
        }
        if (Build.VERSION.SDK_INT >= 30) {
            window.setDecorFitsSystemWindows(false);
            decor.setOnApplyWindowInsetsListener(new View.OnApplyWindowInsetsListener() {
                @Override
                public WindowInsets onApplyWindowInsets(View v, WindowInsets insets) {
                    reportImeInsets(insets);
                    return insets;
                }
            });
            installImeAnimationCallback(decor);
            decor.requestApplyInsets();
            return;
        }
        decor.getViewTreeObserver().addOnGlobalLayoutListener(
                new ViewTreeObserver.OnGlobalLayoutListener() {
                    @Override
                    public void onGlobalLayout() {
                        WindowInsets insets = decor.getRootWindowInsets();
                        if (insets != null) {
                            reportImeInsets(insets);
                            return;
                        }
                        Rect visible = new Rect();
                        decor.getWindowVisibleDisplayFrame(visible);
                        int rootHeight = decor.getRootView().getHeight();
                        boolean imeVisible = rootHeight > 0
                                && (rootHeight - visible.bottom) > rootHeight / 6;
                        activity.notifyImeState(0, 0, 0, 0, imeVisible, false, imeScreenHeight());
                    }
                });
    }

    void installImeAnimationCallback(final View decor) {
        if (Build.VERSION.SDK_INT < 30) {
            return;
        }
        WindowInsetsAnimation.Callback callback = new WindowInsetsAnimation.Callback(
                WindowInsetsAnimation.Callback.DISPATCH_MODE_CONTINUE_ON_SUBTREE) {
            @Override
            public WindowInsets onProgress(
                    WindowInsets insets, List<WindowInsetsAnimation> runningAnimations) {
                reportImeInsets(insets);
                return insets;
            }

            @Override
            public void onEnd(WindowInsetsAnimation animation) {
                WindowInsets insets = decor.getRootWindowInsets();
                if (insets != null) {
                    reportImeInsets(insets);
                }
            }
        };
        decor.setWindowInsetsAnimationCallback(callback);
    }

    void reportImeInsets(WindowInsets insets) {
        if (insets == null) {
            return;
        }
        if (Build.VERSION.SDK_INT >= 30) {
            android.graphics.Insets bars = insets.getInsets(
                    WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
            android.graphics.Insets ime = insets.getInsets(WindowInsets.Type.ime());
            boolean imeVisible = insets.isVisible(WindowInsets.Type.ime()) && ime.bottom > 0;
            int left = Math.max(bars.left, ime.left);
            int top = bars.top;
            int right = Math.max(bars.right, ime.right);
            int bottom = Math.max(bars.bottom, ime.bottom);
            activity.notifyImeState(left, top, right, bottom, imeVisible, true, imeScreenHeight());
            return;
        }
        int systemBottom = insets.getSystemWindowInsetBottom();
        int stableBottom = insets.getStableInsetBottom();
        activity.notifyImeState(0, 0, 0, 0, systemBottom > stableBottom + 1, false, imeScreenHeight());
    }

    /** Small focusable view that hosts the custom InputConnection. */
    private static final class DarkyImeView extends View {
        private final DarkyActivity activity;
        private final DarkyImeBridge bridge;

        DarkyImeView(DarkyActivity activity, DarkyImeBridge bridge) {
            super(activity);
            this.activity = activity;
            this.bridge = bridge;
        }

        @Override
        public boolean onCheckIsTextEditor() {
            return true;
        }

        @Override
        public InputConnection onCreateInputConnection(EditorInfo outAttrs) {
            if (outAttrs == null) {
                return null;
            }
            // Use a general text field with suggestions disabled. Do not use
            // TYPE_TEXT_VARIATION_VISIBLE_PASSWORD: several IMEs (Gboard,
            // Samsung) treat it as a password field and force an English-only
            // keyboard, breaking Persian/CJK input.
            outAttrs.inputType = InputType.TYPE_CLASS_TEXT
                    | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
            outAttrs.imeOptions = EditorInfo.IME_ACTION_DONE
                    | EditorInfo.IME_FLAG_NO_EXTRACT_UI
                    | EditorInfo.IME_FLAG_NO_FULLSCREEN;
            outAttrs.initialSelStart = activity.imeContextLength();
            outAttrs.initialSelEnd = activity.imeContextLength();
            outAttrs.initialCapsMode = 0;
            DarkyInputConnectionBase connection =
                    DarkyActivity.newInputConnection(activity, this);
            bridge.registerInputConnection(connection);
            return connection;
        }
    }
}
