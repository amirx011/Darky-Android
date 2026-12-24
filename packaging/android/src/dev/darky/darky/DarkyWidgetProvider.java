package dev.darky.darky;

import android.app.PendingIntent;
import android.appwidget.AppWidgetManager;
import android.appwidget.AppWidgetProvider;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.widget.RemoteViews;

/** Minimal home-screen shortcut widget that opens the Darky terminal. */
public class DarkyWidgetProvider extends AppWidgetProvider {
    private static void updateWidget(
            Context context, AppWidgetManager manager, int widgetId) {
        int layoutId = context.getResources()
                .getIdentifier("widget_darky", "layout", context.getPackageName());
        if (layoutId == 0) {
            return;
        }
        RemoteViews views = new RemoteViews(context.getPackageName(), layoutId);
        int rootId = context.getResources()
                .getIdentifier("widget_root", "id", context.getPackageName());
        if (rootId != 0) {
            Intent open = new Intent(context, DarkyActivity.class);
            open.setAction(Intent.ACTION_MAIN);
            open.addCategory(Intent.CATEGORY_LAUNCHER);
            open.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK
                    | Intent.FLAG_ACTIVITY_SINGLE_TOP
                    | Intent.FLAG_ACTIVITY_CLEAR_TOP);
            PendingIntent pending = PendingIntent.getActivity(
                    context,
                    widgetId,
                    open,
                    PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE);
            views.setOnClickPendingIntent(rootId, pending);
        }
        manager.updateAppWidget(widgetId, views);
    }

    @Override
    public void onUpdate(
            Context context, AppWidgetManager appWidgetManager, int[] appWidgetIds) {
        if (context == null || appWidgetManager == null || appWidgetIds == null) {
            return;
        }
        for (int i = 0; i < appWidgetIds.length; i++) {
            updateWidget(context, appWidgetManager, appWidgetIds[i]);
        }
    }

    @Override
    public void onEnabled(Context context) {
        if (context == null) {
            return;
        }
        AppWidgetManager manager = AppWidgetManager.getInstance(context);
        if (manager == null) {
            return;
        }
        ComponentName provider = new ComponentName(context, DarkyWidgetProvider.class);
        int[] ids = manager.getAppWidgetIds(provider);
        if (ids != null) {
            onUpdate(context, manager, ids);
        }
    }
}
