package dev.darky.darky;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;

/**
 * Validates authenticated RUN_COMMAND broadcasts and forwards them to the
 * running Activity (or launches it when the process is cold).
 */
public class DarkyCommandReceiver extends BroadcastReceiver {
    @Override
    public void onReceive(Context context, Intent intent) {
        if (context == null || intent == null) {
            return;
        }
        if (!DarkyActivity.ACTION_RUN_COMMAND.equals(intent.getAction())) {
            return;
        }
        String command = intent.getStringExtra(DarkyActivity.EXTRA_COMMAND);
        if (command == null) {
            command = intent.getStringExtra("command");
        }
        String token = intent.getStringExtra(DarkyActivity.EXTRA_TOKEN);
        if (token == null) {
            token = intent.getStringExtra("token");
        }
        if (command == null || command.trim().isEmpty()) {
            return;
        }
        SharedPreferences prefs =
                context.getSharedPreferences(DarkyActivity.PREFS, Context.MODE_PRIVATE);
        if (!prefs.getBoolean(DarkyActivity.PREF_RC_ENABLED, false)) {
            return;
        }
        String expected = prefs.getString(DarkyActivity.PREF_RC_TOKEN, "");
        if (expected == null
                || expected.isEmpty()
                || !DarkyActivity.tokensEqual(expected, token)) {
            return;
        }
        if (DarkyActivity.deliverToActiveInstance(command)) {
            return;
        }
        Intent launch = new Intent(context, DarkyActivity.class);
        launch.setAction(DarkyActivity.ACTION_RUN_COMMAND);
        launch.putExtra(DarkyActivity.EXTRA_COMMAND, command);
        launch.putExtra(DarkyActivity.EXTRA_TOKEN, token);
        launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK
                | Intent.FLAG_ACTIVITY_SINGLE_TOP
                | Intent.FLAG_ACTIVITY_CLEAR_TOP);
        try {
            context.startActivity(launch);
        } catch (RuntimeException ignored) {
            // Background activity starts can be restricted on Android 10+.
        }
    }
}
