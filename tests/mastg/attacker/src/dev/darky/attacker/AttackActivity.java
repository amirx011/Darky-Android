package dev.darky.attacker;

import android.app.Activity;
import android.content.ClipData;
import android.content.ComponentName;
import android.content.ContentResolver;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import android.util.Log;

public final class AttackActivity extends Activity {
    private static final String TAG = "DARKY_ATTACKER";
    private static final String DARKY = "dev.darky.darky";
    private static final String ACTIVITY = "dev.darky.darky.DarkyActivity";
    private static final String RECEIVER = "dev.darky.darky.DarkyCommandReceiver";
    private static final String ACTION_RUN_COMMAND = "dev.darky.darky.action.RUN_COMMAND";
    private static final String ACTION_EXIT = "dev.darky.darky.action.EXIT";
    private static final String ACTION_NOTIFICATION_CLICK =
            "dev.darky.darky.action.NOTIFICATION_CLICK";

    private static void log(String message) {
        Log.i(TAG, message);
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        String mode = getIntent() == null ? null : getIntent().getStringExtra("mode");
        log("START mode=" + mode);
        try {
            if ("doc_no_grant".equals(mode)) {
                docNoGrant();
            } else if ("spoof_intents".equals(mode)) {
                spoofIntents();
            } else if ("share_oversize".equals(mode)) {
                shareFromProvider("share_oversize", "oversize.bin",
                        129L * 1024L * 1024L);
            } else if ("share_traversal".equals(mode)) {
                shareFromProvider("share_small",
                        "../../../../sdcard/Download/darky-mastg-evil.txt", 6L);
            } else if ("share_small".equals(mode)) {
                shareFromProvider("share_small", "attacker-share.txt", 6L);
            } else if ("rc_send".equals(mode)) {
                rcSend(getIntent().getStringExtra("token"),
                        getIntent().getStringExtra("via"));
            } else if ("receiver_abuse".equals(mode)) {
                receiverAbuse();
            } else if ("fileprovider_no_grant".equals(mode)) {
                fileProviderNoGrant();
            } else {
                log("UNKNOWN_MODE " + mode);
            }
        } catch (Throwable error) {
            log("ERROR " + error.getClass().getName() + ": " + error.getMessage());
        }
        log("DONE mode=" + mode);
    }

    private void docNoGrant() {
        ContentResolver resolver = getContentResolver();
        String[] uris = new String[]{
                "content://dev.darky.darky.documents/root",
                "content://dev.darky.darky.documents/document/root",
                "content://dev.darky.darky.documents/document/root%2F..%2F..%2Fshared_prefs%2Fdarky.xml",
                "content://dev.darky.darky.documents/document/root%2Fetc%2Fpasswd",
        };
        for (String uri : uris) {
            try {
                android.database.Cursor cursor = resolver.query(Uri.parse(uri), null, null, null, null);
                log("DOC_QUERY_ALLOWED " + uri + " rows=" + (cursor == null ? -1 : cursor.getCount()));
                if (cursor != null) {
                    cursor.close();
                }
            } catch (SecurityException error) {
                log("DOC_QUERY_DENIED " + uri + " " + error.getClass().getSimpleName());
            } catch (Throwable error) {
                log("DOC_QUERY_ERROR " + uri + " " + error.getClass().getName());
            }
            try {
                android.os.ParcelFileDescriptor pfd = resolver.openFileDescriptor(
                        Uri.parse(uri), "r");
                log("DOC_OPEN_ALLOWED " + uri);
                if (pfd != null) {
                    pfd.close();
                }
            } catch (SecurityException error) {
                log("DOC_OPEN_DENIED " + uri + " " + error.getClass().getSimpleName());
            } catch (Throwable error) {
                log("DOC_OPEN_ERROR " + uri + " " + error.getClass().getName());
            }
        }
    }

    private void spoofIntents() {
        String command = "echo ATTACKER_RC_PWNED > /sdcard/Download/darky-mastg-rc.txt";
        Intent activityRc = new Intent()
                .setComponent(new ComponentName(DARKY, ACTIVITY))
                .setAction(ACTION_RUN_COMMAND)
                .putExtra("dev.darky.darky.extra.COMMAND", command)
                .putExtra("dev.darky.darky.extra.TOKEN", "wrong-token")
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        try {
            startActivity(activityRc);
            log("RC_ACTIVITY_SENT");
        } catch (Throwable error) {
            log("RC_ACTIVITY_ERROR " + error.getClass().getName());
        }

        Intent receiverRc = new Intent()
                .setComponent(new ComponentName(DARKY, RECEIVER))
                .setAction(ACTION_RUN_COMMAND)
                .putExtra("dev.darky.darky.extra.COMMAND", command)
                .putExtra("dev.darky.darky.extra.TOKEN", "wrong-token");
        sendBroadcast(receiverRc);
        log("RC_RECEIVER_SENT");

        Intent implicitRc = new Intent(ACTION_RUN_COMMAND)
                .putExtra("command", command)
                .putExtra("token", "wrong-token");
        sendBroadcast(implicitRc);
        log("RC_IMPLICIT_BROADCAST_SENT");

        Intent exit = new Intent()
                .setComponent(new ComponentName(DARKY, ACTIVITY))
                .setAction(ACTION_EXIT)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        try {
            startActivity(exit);
            log("SPOOF_EXIT_SENT");
        } catch (Throwable error) {
            log("SPOOF_EXIT_ERROR " + error.getClass().getName());
        }

        Intent click = new Intent()
                .setComponent(new ComponentName(DARKY, ACTIVITY))
                .setAction(ACTION_NOTIFICATION_CLICK)
                .putExtra("dev.darky.darky.extra.NOTIFICATION_ID", "spoof")
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        try {
            startActivity(click);
            log("SPOOF_NOTIFICATION_SENT");
        } catch (Throwable error) {
            log("SPOOF_NOTIFICATION_ERROR " + error.getClass().getName());
        }

        Intent wrongClick = new Intent()
                .setComponent(new ComponentName(DARKY, ACTIVITY))
                .setAction(ACTION_NOTIFICATION_CLICK)
                .putExtra("dev.darky.darky.extra.NOTIFICATION_ID", "spoof2")
                .putExtra("dev.darky.darky.extra.INTERNAL_NONCE", "0000000000000000")
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        try {
            startActivity(wrongClick);
            log("SPOOF_NOTIFICATION_WRONG_NONCE_SENT");
        } catch (Throwable error) {
            log("SPOOF_NOTIFICATION_WRONG_NONCE_ERROR " + error.getClass().getName());
        }
    }

    private void receiverAbuse() {
        try {
            Intent boot = new Intent(Intent.ACTION_BOOT_COMPLETED)
                    .setComponent(new ComponentName(DARKY, "dev.darky.darky.DarkyBootReceiver"));
            sendBroadcast(boot);
            log("BOOT_RECEIVER_SENT");
        } catch (Throwable error) {
            log("BOOT_RECEIVER_DENIED " + error.getClass().getSimpleName());
        }
        try {
            Intent widget = new Intent("android.appwidget.action.APPWIDGET_UPDATE")
                    .setComponent(new ComponentName(DARKY, "dev.darky.darky.DarkyWidgetProvider"))
                    .putExtra("appWidgetIds", new int[]{-1, 0, 999999});
            sendBroadcast(widget);
            log("WIDGET_UPDATE_SENT");
        } catch (Throwable error) {
            log("WIDGET_UPDATE_DENIED " + error.getClass().getSimpleName());
        }
    }

    private void fileProviderNoGrant() {
        String uri = "content://dev.darky.darky.fileprovider/";
        try {
            android.os.ParcelFileDescriptor pfd =
                    getContentResolver().openFileDescriptor(Uri.parse(uri), "r");
            log("FILEPROVIDER_OPEN_ALLOWED " + uri);
            if (pfd != null) {
                pfd.close();
            }
        } catch (SecurityException error) {
            log("FILEPROVIDER_OPEN_DENIED " + uri + " " + error.getClass().getSimpleName());
        } catch (Throwable error) {
            log("FILEPROVIDER_OPEN_ERROR " + uri + " " + error.getClass().getName());
        }
    }

    private void rcSend(String token, String via) {
        if (token == null || token.isEmpty()) {
            log("RC_SEND_MISSING_TOKEN");
            return;
        }
        String command = "{\"cmd\":\"send-text\",\"text\":"
                + "\"echo RC_OK > /sdcard/Download/darky-mastg-rc-ok.txt\\n\"}";
        if ("activity".equals(via)) {
            Intent direct = new Intent()
                    .setComponent(new ComponentName(DARKY, ACTIVITY))
                    .setAction(ACTION_RUN_COMMAND)
                    .putExtra("dev.darky.darky.extra.COMMAND", command)
                    .putExtra("dev.darky.darky.extra.TOKEN", token)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            try {
                startActivity(direct);
                log("RC_ACTIVITY_TOKEN_SENT");
            } catch (Throwable error) {
                log("RC_ACTIVITY_TOKEN_ERROR " + error.getClass().getName());
            }
            return;
        }
        Intent receiver = new Intent()
                .setComponent(new ComponentName(DARKY, RECEIVER))
                .setAction(ACTION_RUN_COMMAND)
                .putExtra("dev.darky.darky.extra.COMMAND", command)
                .putExtra("dev.darky.darky.extra.TOKEN", token);
        sendBroadcast(receiver);
        log("RC_RECEIVER_TOKEN_SENT via=" + via);
    }

    private void shareFromProvider(String path, String displayName, long size) {
        Uri uri = new Uri.Builder()
                .scheme("content")
                .authority("dev.darky.attacker.files")
                .appendPath(path)
                .appendQueryParameter("name", displayName)
                .appendQueryParameter("size", Long.toString(size))
                .build();
        grantUriPermission(DARKY, uri, Intent.FLAG_GRANT_READ_URI_PERMISSION);
        Intent send = new Intent(Intent.ACTION_SEND)
                .setComponent(new ComponentName(DARKY, ACTIVITY))
                .setType("application/octet-stream")
                .putExtra(Intent.EXTRA_STREAM, uri)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK
                        | Intent.FLAG_GRANT_READ_URI_PERMISSION);
        ClipData clip = ClipData.newUri(getContentResolver(), "share", uri);
        send.setClipData(clip);
        startActivity(send);
        log("SHARE_SENT name=" + displayName + " size=" + size + " uri=" + uri);
    }
}
