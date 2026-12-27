package app.bluesync;

import android.accessibilityservice.AccessibilityService;
import android.accessibilityservice.GestureDescription;
import android.graphics.Path;
import android.os.Build;
import android.os.Bundle;
import android.util.DisplayMetrics;
import android.view.WindowManager;
import android.view.accessibility.AccessibilityEvent;
import android.view.accessibility.AccessibilityNodeInfo;

/** Taps, swipes and types for the PC. Does nothing unless {@link PhoneShare} calls it. */
public final class Touch extends AccessibilityService {
    static volatile Touch instance;

    @Override
    protected void onServiceConnected() {
        instance = this;
    }

    @Override
    public void onDestroy() {
        instance = null;
        super.onDestroy();
    }

    @Override
    public void onAccessibilityEvent(AccessibilityEvent e) {} // not interested in what the user does

    @Override
    public void onInterrupt() {}

    /** @param xy x, y, x, y… from 0 to 65535 of the screen */
    @SuppressWarnings("deprecation") // the replacement needs Android 11
    void touch(int[] xy, int ms) {
        DisplayMetrics m = new DisplayMetrics();
        getSystemService(WindowManager.class).getDefaultDisplay().getRealMetrics(m);
        Path path = new Path();
        for (int i = 0; i + 1 < xy.length; i += 2) {
            float x = xy[i] / 65536f * m.widthPixels, y = xy[i + 1] / 65536f * m.heightPixels;
            if (i == 0) path.moveTo(x, y);
            else path.lineTo(x, y);
        }
        long time = Math.max(1, Math.min(ms, 10_000));
        dispatchGesture(new GestureDescription.Builder()
                .addStroke(new GestureDescription.StrokeDescription(path, 0, time)).build(), null, null);
    }

    void button(int n) {
        int[] actions = {GLOBAL_ACTION_BACK, GLOBAL_ACTION_HOME, GLOBAL_ACTION_RECENTS, GLOBAL_ACTION_NOTIFICATIONS};
        if (n >= 1 && n <= actions.length) performGlobalAction(actions[n - 1]);
    }

    /** Types {@code add} at the end of the focused field, or erases its last character if null. */
    void type(String add) {
        AccessibilityNodeInfo field = findFocus(AccessibilityNodeInfo.FOCUS_INPUT);
        // Passwords cannot be read back, so typing would replace what is there.
        if (field == null || !field.isEditable() || field.isPassword()) return;
        CharSequence now = field.getText();
        boolean empty = now == null || Build.VERSION.SDK_INT >= 26 && field.isShowingHintText();
        String text = empty ? "" : now.toString();
        if (add != null) text += add;
        else if (!text.isEmpty()) text = text.substring(0, text.offsetByCodePoints(text.length(), -1));
        Bundle b = new Bundle();
        b.putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, text);
        field.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, b);
    }

    void enter() {
        AccessibilityNodeInfo field = findFocus(AccessibilityNodeInfo.FOCUS_INPUT);
        if (field != null && Build.VERSION.SDK_INT >= 30) {
            field.performAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_IME_ENTER.getId());
        }
    }
}
