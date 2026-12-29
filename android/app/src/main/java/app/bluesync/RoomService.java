package app.bluesync;

import android.annotation.TargetApi;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.Service;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.media.AudioRecord;
import android.media.projection.MediaProjection;
import android.media.projection.MediaProjectionManager;
import android.net.wifi.WifiManager;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.PowerManager;
import android.os.Process;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.util.Locale;

/**
 * Hosts an online room: sends what this phone plays to everyone who joined. Holds together the
 * capture, the {@link Room}, its {@link Tunnel}, and the entry on ntfy.sh for the 6-digit code.
 */
@TargetApi(29) // MainActivity shows the button only there
public final class RoomService extends Service implements Room.Listener {
    static volatile RoomService instance;
    static volatile String lastProblem = "";

    private static final int NOTE_ID = 1002, JUMP_US = 300_000;
    private static final long RETRY_MS = 5000, POST_AGAIN_MS = 6 * 3_600_000L; // ntfy.sh forgets after 12 h
    private static final String CHANNEL = "room";

    Room room;
    volatile String link = "", problem = "";

    private volatile boolean stop;
    private volatile Tunnel tunnel;
    private MediaProjection projection;
    private PowerManager.WakeLock wake;
    private WifiManager.WifiLock wifi;

    @Override
    public IBinder onBind(Intent i) {
        return null;
    }

    @Override
    @SuppressWarnings("deprecation") // the newer getParcelableExtra needs Android 13
    public int onStartCommand(Intent i, int flags, int id) {
        if (i == null || PlayerService.STOP.equals(i.getAction())) {
            stopSelf();
            return START_NOT_STICKY;
        }
        if (instance != null) return START_NOT_STICKY;
        getSystemService(NotificationManager.class).createNotificationChannel(
                new NotificationChannel(CHANNEL, "Online room", NotificationManager.IMPORTANCE_LOW));
        startForeground(NOTE_ID, PlayerService.ongoing(this, CHANNEL, "Your room is open: guests hear this phone"),
                ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION);
        projection = getSystemService(MediaProjectionManager.class)
                .getMediaProjection(i.getIntExtra(PhoneShare.RESULT, 0), i.getParcelableExtra(PhoneShare.DATA));
        projection.registerCallback(new MediaProjection.Callback() {
            @Override
            public void onStop() {
                stopSelf();
            }
        }, new Handler(Looper.getMainLooper()));
        lastProblem = "";
        try {
            room = new Room(page(), this);
        } catch (IOException e) {
            lastProblem = "The room could not be opened.";
            stopSelf();
            return START_NOT_STICKY;
        }
        wake = getSystemService(PowerManager.class).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "bluesync:room");
        wake.acquire();
        wifi = getApplicationContext().getSystemService(WifiManager.class)
                .createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "bluesync:room");
        wifi.acquire();
        instance = this;
        new Thread(this::capture, "bluesync-room-sound").start();
        new Thread(this::keepTunnel, "bluesync-tunnel").start();
        new Thread(this::keepPosted, "bluesync-code").start();
        return START_NOT_STICKY;
    }

    @Override
    public void onDestroy() {
        stop = true;
        instance = null;
        if (room != null) {
            room.close();
            boolean posted = !link.isEmpty();
            new Thread(() -> {
                try {
                    Thread.sleep(500); // the goodbye still has to go through the tunnel
                } catch (InterruptedException e) {
                    // close it now
                }
                Tunnel t = tunnel;
                if (t != null) t.close();
                if (posted) post("closed");
            }, "bluesync-close").start();
        }
        if (projection != null) projection.stop();
        if (wake != null) wake.release();
        if (wifi != null) wifi.release();
        super.onDestroy();
    }

    @Override
    public void onLine(String who, String line) {
        if (!MainActivity.visible) PlayerService.pop(this, who, line);
    }

    private byte[] page() throws IOException {
        try (InputStream in = getAssets().open("room.html")) {
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] b = new byte[8192];
            for (int n; (n = in.read(b)) > 0; ) out.write(b, 0, n);
            return out.toByteArray();
        }
    }

    private void capture() {
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO);
        AudioRecord in = null;
        try {
            in = PhoneSource.listen(projection, Room.RATE_HZ);
            in.startRecording();
            short[] pcm = new short[Room.CHUNK_FRAMES * 2];
            long chunkUs = Room.CHUNK_FRAMES * 1_000_000L / Room.RATE_HZ, timeUs = 0;
            while (!stop) {
                for (int at = 0; at < pcm.length; ) {
                    int n = in.read(pcm, at, pcm.length - at);
                    if (n <= 0) throw new IOException("capture ended");
                    at += n;
                }
                // Steady stamps: the sample count is the clock, slowly steered to the arrival time.
                timeUs += chunkUs;
                long error = System.nanoTime() / 1000 - chunkUs - timeUs;
                timeUs += Math.abs(error) > JUMP_US ? error : error / 25;
                room.sound(pcm, timeUs);
            }
        } catch (IOException | RuntimeException e) {
            if (!stop) lastProblem = "This phone does not allow capturing its sound.";
        } finally {
            if (in != null) in.release();
            stopSelf();
        }
    }

    private void keepTunnel() {
        while (!stop) {
            Tunnel t = tunnel = new Tunnel();
            try {
                if (stop) return;
                t.run(room.port(), l -> {
                    link = l;
                    problem = "";
                }, stage -> {
                    if (stage.equals("capped")) problem = "The free tunnel is busy, so the sound may stop at times. Fewer guests help.";
                });
                problem = "The connection ended. Trying again; the room gets a new address.";
            } catch (IOException e) {
                problem = "No connection to the tunnel, trying again. Is this phone online?";
            }
            link = "";
            pause(RETRY_MS);
        }
    }

    /** Posts the address for the code when it is new or about to be forgotten. */
    private void keepPosted() {
        String posted = "";
        long at = 0;
        while (!stop) {
            String l = link;
            long t = System.nanoTime() / 1_000_000;
            if (!l.isEmpty() && (!l.equals(posted) || t - at > POST_AGAIN_MS)) {
                posted = l;
                at = t;
                if (!post(l)) problem = "The 6-digit code cannot be looked up now. Use the QR code or the link.";
            }
            pause(1000);
        }
    }

    private boolean post(String text) {
        try {
            HttpURLConnection c = (HttpURLConnection) new URL(String.format(Locale.ROOT, "https://ntfy.sh/bluesync-%06d", room.code)).openConnection();
            c.setConnectTimeout(15_000);
            c.setReadTimeout(15_000);
            c.setDoOutput(true);
            try (OutputStream out = c.getOutputStream()) {
                out.write(text.getBytes(StandardCharsets.UTF_8));
            }
            int status = c.getResponseCode();
            c.disconnect();
            return status == 200;
        } catch (IOException e) {
            return false;
        }
    }

    private static void pause(long ms) {
        try {
            Thread.sleep(ms);
        } catch (InterruptedException e) {
            // go on
        }
    }
}
