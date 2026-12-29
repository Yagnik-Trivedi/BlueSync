package app.bluesync;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.net.wifi.WifiManager;
import android.os.Build;
import android.os.IBinder;
import android.os.PowerManager;

import java.util.ArrayDeque;

/** Keeps the player running with the screen off, and shows messages as pop-ups. */
public final class PlayerService extends Service implements Player.Listener {
    static final String STOP = "stop", HOST = "host", CODE = "code", NAME = "name";
    private static final String PLAYING = "playing", MESSAGES = "messages";
    private static final int PLAYING_ID = 1, MAX_CHAT = 8;

    // Same process as the activity, which only reads these.
    static volatile Player player;
    static volatile String lastStatus = "";
    static final ArrayDeque<String> chat = new ArrayDeque<>(); // guarded by itself

    private PowerManager.WakeLock wake;
    private WifiManager.WifiLock wifi;
    private WifiManager.MulticastLock multicast;
    private static int nextNote = PLAYING_ID + 1;

    @Override
    public IBinder onBind(Intent i) {
        return null;
    }

    @Override
    public void onCreate() {
        NotificationManager nm = getSystemService(NotificationManager.class);
        nm.createNotificationChannel(new NotificationChannel(PLAYING, "Playing", NotificationManager.IMPORTANCE_LOW));

        wake = getSystemService(PowerManager.class).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "bluesync:play");
        WifiManager wm = getApplicationContext().getSystemService(WifiManager.class);
        // Low-latency mode would only count with the screen on. Without a lock, Wi-Fi saves power with the screen off and packets come in bursts.
        wifi = wm.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "bluesync:play");
        multicast = wm.createMulticastLock("bluesync:find"); // to hear the laptop's beacon
        wake.setReferenceCounted(false);
        wifi.setReferenceCounted(false);
        multicast.setReferenceCounted(false);
    }

    @Override
    public int onStartCommand(Intent i, int flags, int id) {
        if (i == null || STOP.equals(i.getAction())) {
            stopSelf();
            return START_NOT_STICKY;
        }
        Notification n = ongoing(this, PLAYING, "BlueSync is playing the laptop's sound");
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(PLAYING_ID, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK);
        } else {
            startForeground(PLAYING_ID, n);
        }
        wake.acquire();
        wifi.acquire();
        multicast.acquire();
        if (player != null) player.stop();
        Player p = new Player(i.getStringExtra(HOST), i.getIntExtra(CODE, 0), i.getStringExtra(NAME), this);
        p.volume = MainActivity.volume(this);
        p.trimMs = MainActivity.trimMs(this);
        player = p;
        p.start();
        return START_NOT_STICKY;
    }

    @Override
    public void onDestroy() {
        Player p = player;
        player = null;
        if (p != null) p.stop();
        wake.release();
        wifi.release();
        multicast.release();
    }

    /** The notification of a running service: opens the app, and has a Stop button. */
    static Notification ongoing(Service s, String channel, String title) {
        PendingIntent open = PendingIntent.getActivity(s, 0, new Intent(s, MainActivity.class), PendingIntent.FLAG_IMMUTABLE);
        PendingIntent stop = PendingIntent.getService(s, 1, new Intent(s, s.getClass()).setAction(STOP), PendingIntent.FLAG_IMMUTABLE);
        return new Notification.Builder(s, channel)
                .setSmallIcon(R.drawable.ic_bars)
                .setContentTitle(title)
                .setContentIntent(open)
                .setOngoing(true)
                .addAction(new Notification.Action.Builder(null, "Stop", stop).build())
                .build();
    }

    static void addChat(String line) {
        synchronized (chat) {
            chat.addLast(line);
            if (chat.size() > MAX_CHAT) chat.removeFirst();
        }
    }

    @Override
    public void onNote(String name, String text) {
        addChat(name + ": " + text);
        pop(this, name, text);
    }

    static synchronized void pop(Service s, String name, String text) {
        NotificationManager nm = s.getSystemService(NotificationManager.class);
        nm.createNotificationChannel(new NotificationChannel(MESSAGES, "Messages", NotificationManager.IMPORTANCE_HIGH));
        PendingIntent open = PendingIntent.getActivity(s, 0, new Intent(s, MainActivity.class), PendingIntent.FLAG_IMMUTABLE);
        // Does nothing if the user did not allow notifications; the app still lists it.
        nextNote = nextNote % 900 + 2; // the ids from 1000 belong to the running services
        nm.notify(nextNote, new Notification.Builder(s, MESSAGES)
                .setSmallIcon(R.drawable.ic_bars)
                .setContentTitle(name)
                .setContentText(text)
                .setStyle(new Notification.BigTextStyle().bigText(text))
                .setContentIntent(open)
                .setAutoCancel(true)
                .build());
    }

    @Override
    public void onDenied() {
        Player p = player;
        lastStatus = p == null ? "" : p.status();
        stopSelf();
    }
}
