package dev.eden;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.Service;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;

/**
 * Eden's short foreground service: while it runs, the process stays out of
 * Android's "cached" state, so the game's own threads and connections keep
 * going for a few minutes after the player switches away. It holds nothing
 * itself; Eden's native code starts it (on the way to the background, with a
 * session live) and stops it (back in front, or the session ended).
 */
public final class SessionService extends Service {
    private static final String CHANNEL = "eden-session";
    private static final int NOTIFICATION = 1;
    private static final String TITLE = "Eden";
    /** The text when the resources have none. */
    private static final String TEXT = "Keeping your game session for a few minutes";

    @Override
    public int onStartCommand(Intent intent, int flags, int startId) {
        NotificationManager manager = getSystemService(NotificationManager.class);
        manager.createNotificationChannel(
                new NotificationChannel(CHANNEL, TITLE, NotificationManager.IMPORTANCE_LOW));
        Notification notification = new Notification.Builder(this, CHANNEL)
                .setSmallIcon(android.R.drawable.stat_notify_sync)
                .setContentTitle(TITLE)
                .setContentText(text())
                .setOngoing(true)
                .build();
        if (Build.VERSION.SDK_INT >= 34) {
            startForeground(NOTIFICATION, notification,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_SHORT_SERVICE);
        } else {
            startForeground(NOTIFICATION, notification);
        }
        return START_NOT_STICKY;
    }

    /** The notification's text in the phone's language. */
    private String text() {
        int id = getResources().getIdentifier("session_text", "string", getPackageName());
        return id == 0 ? TEXT : getString(id);
    }

    /** The short service's time is up: stop at once (late is an ANR). */
    @Override
    public void onTimeout(int startId) {
        stopSelf();
    }

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }
}
