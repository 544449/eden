package dev.eden;

import android.app.Activity;
import android.content.Context;
import android.os.SystemClock;
import android.text.InputType;
import android.util.Log;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;

/**
 * The view the on-screen keyboard types into. Every edit the keyboard makes
 * becomes key events for Eden's native code, so Eden's focused edit box applies
 * them at its own caret.
 *
 * NativeActivity's own view gives the keyboard no input connection (a
 * TYPE_NULL editor). A keyboard that deletes through the connection
 * (deleteSurroundingText) then deleted nothing, and its idea of the text and
 * the caret drifted from Eden's.
 *
 * This view reports a plain text field with no text: suggestions are off, and
 * there is no composition to keep. Typed text goes out as key events.
 * A delete before the caret goes out as DEL presses and one after it as
 * FORWARD_DEL presses. A composition the keyboard sends anyway is typed as it
 * changes: the changed tail is deleted and the new tail typed.
 */
public final class EdenInput extends View {
    private static final String TAG = "eden";
    private static EdenInput view;

    private EdenInput(Context context) {
        super(context);
        setFocusable(true);
        setFocusableInTouchMode(true);
    }

    /** Shows (true) or hides the keyboard for Eden; on the main thread. */
    public static void show(Activity activity, boolean on) {
        InputMethodManager imm = activity.getSystemService(InputMethodManager.class);
        if (view == null) {
            if (!on) {
                return;
            }
            view = new EdenInput(activity);
            activity.addContentView(view, new ViewGroup.LayoutParams(1, 1));
        }
        if (on) {
            view.requestFocus();
            imm.restartInput(view);
            imm.showSoftInput(view, 0);
        } else {
            imm.hideSoftInputFromWindow(view.getWindowToken(), 0);
            view.clearFocus();
        }
    }

    @Override
    public boolean onCheckIsTextEditor() {
        return true;
    }

    @Override
    public InputConnection onCreateInputConnection(EditorInfo info) {
        info.inputType = InputType.TYPE_CLASS_TEXT
                | InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
                | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
        info.imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI
                | EditorInfo.IME_FLAG_NO_FULLSCREEN
                | EditorInfo.IME_FLAG_NO_ENTER_ACTION;
        info.initialSelStart = 0;
        info.initialSelEnd = 0;
        return new Connection(this);
    }

    /** The keyboard's edits, as key events. */
    private static final class Connection extends BaseInputConnection {
        private final KeyCharacterMap keys = KeyCharacterMap.load(KeyCharacterMap.VIRTUAL_KEYBOARD);
        /** The composition typed so far (empty: none). */
        private String composing = "";

        Connection(View view) {
            super(view, false);
        }

        @Override
        public boolean commitText(CharSequence text, int newCursorPosition) {
            retype(text.toString());
            composing = "";
            return true;
        }

        @Override
        public boolean setComposingText(CharSequence text, int newCursorPosition) {
            retype(text.toString());
            composing = text.toString();
            return true;
        }

        @Override
        public boolean finishComposingText() {
            composing = "";
            return true;
        }

        @Override
        public boolean deleteSurroundingText(int before, int after) {
            press(KeyEvent.KEYCODE_DEL, before);
            press(KeyEvent.KEYCODE_FORWARD_DEL, after);
            return true;
        }

        @Override
        public boolean deleteSurroundingTextInCodePoints(int before, int after) {
            return deleteSurroundingText(before, after);
        }

        @Override
        public CharSequence getTextBeforeCursor(int length, int flags) {
            return "";
        }

        @Override
        public CharSequence getTextAfterCursor(int length, int flags) {
            return "";
        }

        @Override
        public CharSequence getSelectedText(int flags) {
            return null;
        }

        /** The composition replaced by `text`: its differing tail deleted, the new one typed. */
        private void retype(String text) {
            int same = 0;
            int limit = Math.min(composing.length(), text.length());
            while (same < limit && composing.charAt(same) == text.charAt(same)) {
                same++;
            }
            press(KeyEvent.KEYCODE_DEL, composing.codePointCount(same, composing.length()));
            type(text.substring(same));
        }

        /** `count` presses of `code`. */
        private void press(int code, int count) {
            for (int i = 0; i < count; i++) {
                long now = SystemClock.uptimeMillis();
                super.sendKeyEvent(new KeyEvent(now, now, KeyEvent.ACTION_DOWN, code, 0, 0,
                        KeyCharacterMap.VIRTUAL_KEYBOARD, 0,
                        KeyEvent.FLAG_SOFT_KEYBOARD | KeyEvent.FLAG_KEEP_TOUCH_MODE));
                super.sendKeyEvent(new KeyEvent(now, now, KeyEvent.ACTION_UP, code, 0, 0,
                        KeyCharacterMap.VIRTUAL_KEYBOARD, 0,
                        KeyEvent.FLAG_SOFT_KEYBOARD | KeyEvent.FLAG_KEEP_TOUCH_MODE));
            }
        }

        /** `text` as key presses, one character at a time. */
        private void type(String text) {
            for (int i = 0; i < text.length(); ) {
                int point = text.codePointAt(i);
                char[] one = Character.toChars(point);
                i += one.length;
                KeyEvent[] events = keys.getEvents(one);
                if (events == null) {
                    // No key types it; Eden's native side sees no text for it.
                    // (The character itself is never logged: it may be a password's.)
                    Log.w(TAG, "keyboard: a character no key types");
                    continue;
                }
                for (KeyEvent event : events) {
                    super.sendKeyEvent(event);
                }
            }
        }
    }
}
