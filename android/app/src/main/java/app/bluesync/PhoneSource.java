package app.bluesync;

import android.annotation.TargetApi;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.media.AudioAttributes;
import android.media.AudioFormat;
import android.media.AudioPlaybackCaptureConfiguration;
import android.media.AudioRecord;
import android.media.projection.MediaProjection;
import android.media.projection.MediaProjectionManager;
import android.net.wifi.WifiManager;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.PowerManager;
import android.os.Process;

import java.io.IOException;
import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.InterfaceAddress;
import java.net.NetworkInterface;
import java.net.SocketAddress;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.security.SecureRandom;
import java.util.Collections;
import java.util.HashMap;
import java.util.Locale;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;

/**
 * This phone is the sound source: captures what its apps play and sends it to every
 * receiver with the room code. Same as crates/receiver/src/send.rs.
 */
@TargetApi(29) // MainActivity shows the button only there
public final class PhoneSource extends Service {
    static volatile boolean running;
    static volatile PhoneSource instance;
    private static volatile String status = "";

    private static final int AUDIO_PORT = 49400, BEACON_PORT = 49401, NOTE_ID = 1001;
    private static final int RATE_HZ = 48_000, FPP = 240, DELAY_MS = 250, MAX_DELAY_MS = 1500;
    private static final int MAX_CLIENTS = 20, NOTE_COPIES = 3;
    private static final long ALIVE_US = 5_000_000, WRONG_CODE_PAUSE_US = 1_000_000, JUMP_US = 100_000;
    private static final String STOP = "stop", CHANNEL = "source";
    private static final byte[] BEACON = "BLUESYNC1".getBytes(StandardCharsets.US_ASCII);

    private static final class Client {
        String name;
        int needMs;
        long seenUs;
    }

    private final Map<SocketAddress, Client> clients = new ConcurrentHashMap<>();
    private final int code = new SecureRandom().nextInt(1_000_000);
    private MediaProjection projection;
    private DatagramSocket socket;
    private PowerManager.WakeLock wake;
    private WifiManager.WifiLock wifi;
    private int noteId;

    static String status() {
        PhoneSource s = instance;
        if (s == null) return status;
        int n = s.clients.size();
        return String.format(Locale.ROOT, "Room code %06d. %s", s.code,
                n == 0 ? "Enter it on the other devices." : n == 1 ? "1 device is playing." : n + " devices are playing.");
    }

    @Override
    public IBinder onBind(Intent i) {
        return null;
    }

    @Override
    @SuppressWarnings("deprecation") // the newer getParcelableExtra needs Android 13
    public int onStartCommand(Intent i, int flags, int id) {
        if (i == null || STOP.equals(i.getAction())) {
            stopSelf();
            return START_NOT_STICKY;
        }
        if (running) return START_NOT_STICKY;
        getSystemService(NotificationManager.class).createNotificationChannel(
                new NotificationChannel(CHANNEL, "Playing this phone's sound", NotificationManager.IMPORTANCE_LOW));
        startForeground(NOTE_ID, notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION);
        projection = getSystemService(MediaProjectionManager.class)
                .getMediaProjection(i.getIntExtra(PhoneShare.RESULT, 0), i.getParcelableExtra(PhoneShare.DATA));
        projection.registerCallback(new MediaProjection.Callback() {
            @Override
            public void onStop() {
                stopSelf();
            }
        }, new Handler(Looper.getMainLooper()));
        try {
            socket = new DatagramSocket(AUDIO_PORT);
            socket.setBroadcast(true);
        } catch (IOException e) {
            status = "Not started: the network port is in use.";
            stopSelf();
            return START_NOT_STICKY;
        }
        wake = getSystemService(PowerManager.class).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "bluesync:source");
        wake.acquire();
        wifi = getApplicationContext().getSystemService(WifiManager.class)
                .createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "bluesync:source");
        wifi.acquire();
        status = "";
        running = true;
        instance = this;
        new Thread(this::answer, "bluesync-answer").start();
        new Thread(this::beacon, "bluesync-beacon").start();
        new Thread(this::capture, "bluesync-capture").start();
        return START_NOT_STICKY;
    }

    @Override
    public void onDestroy() {
        if (instance == this) {
            running = false;
            instance = null;
        }
        if (socket != null) socket.close();
        if (projection != null) projection.stop();
        if (wake != null) wake.release();
        if (wifi != null) wifi.release();
        super.onDestroy();
    }

    private Notification notification() {
        PendingIntent open = PendingIntent.getActivity(this, 0, new Intent(this, MainActivity.class), PendingIntent.FLAG_IMMUTABLE);
        PendingIntent stop = PendingIntent.getService(this, 3, new Intent(this, PhoneSource.class).setAction(STOP), PendingIntent.FLAG_IMMUTABLE);
        return new Notification.Builder(this, CHANNEL)
                .setSmallIcon(R.drawable.ic_bars)
                .setContentTitle("This phone's sound plays on the other devices")
                .setContentIntent(open)
                .setOngoing(true)
                .addAction(new Notification.Action.Builder(null, "Stop", stop).build())
                .build();
    }

    private static long nowUs() {
        return System.nanoTime() / 1000;
    }

    private void capture() {
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO);
        AudioRecord in = null;
        try {
            in = new AudioRecord.Builder()
                    .setAudioPlaybackCaptureConfig(new AudioPlaybackCaptureConfiguration.Builder(projection)
                            .addMatchingUsage(AudioAttributes.USAGE_MEDIA)
                            .addMatchingUsage(AudioAttributes.USAGE_GAME)
                            .addMatchingUsage(AudioAttributes.USAGE_UNKNOWN)
                            .build())
                    .setAudioFormat(new AudioFormat.Builder()
                            .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                            .setSampleRate(RATE_HZ)
                            .setChannelMask(AudioFormat.CHANNEL_IN_STEREO)
                            .build())
                    .setBufferSizeInBytes(RATE_HZ / 5 * 4)
                    .build();
            in.startRecording();
            short[] pcm = new short[FPP * 2];
            ByteBuffer out = ByteBuffer.allocate(23 + FPP * 4).order(ByteOrder.LITTLE_ENDIAN);
            long pos = 0, startUs = 0;
            while (running) {
                for (int at = 0; at < pcm.length; ) {
                    int n = in.read(pcm, at, pcm.length - at);
                    if (n <= 0) throw new IOException("capture ended");
                    at += n;
                }
                // Steady stamps: the sample count is the clock, slowly steered to the arrival time.
                long now = nowUs(), playedUs = pos * 1_000_000 / RATE_HZ;
                if (pos == 0) startUs = now;
                long error = now - (startUs + playedUs);
                startUs += Math.abs(error) > JUMP_US ? error : error / 500;
                out.clear();
                out.put((byte) 1).putLong(pos).putLong(startUs + playedUs).putInt(RATE_HZ).putShort((short) FPP);
                for (short s : pcm) out.putShort(s);
                pos += FPP;
                clients.values().removeIf(c -> now - c.seenUs > ALIVE_US);
                send(out.array(), out.position());
            }
        } catch (IOException | RuntimeException e) {
            if (running) status = "This phone does not allow capturing its sound.";
        } finally {
            if (in != null) in.release();
            stopSelf();
        }
    }

    private void send(byte[] b, int len) {
        for (SocketAddress to : clients.keySet()) {
            try {
                socket.send(new DatagramPacket(b, len, to));
            } catch (IOException e) {
                // that one went away; the others still play
            }
        }
    }

    /** Pop-up message on every device. Not on the main thread. */
    synchronized void say(String name, String text) {
        byte[] n = name.getBytes(StandardCharsets.UTF_8), t = text.getBytes(StandardCharsets.UTF_8);
        int nameLen = Math.min(n.length, 255);
        byte[] b = ByteBuffer.allocate(6 + nameLen + t.length).order(ByteOrder.LITTLE_ENDIAN)
                .put((byte) 4).putInt(++noteId).put((byte) nameLen).put(n, 0, nameLen).put(t).array();
        for (int i = 0; i < NOTE_COPIES; i++) send(b, b.length);
        PlayerService.addChat(name + ": " + text);
    }

    private void answer() {
        byte[] buf = new byte[1500];
        Map<InetAddress, Long> wrong = new HashMap<>();
        long lastNoteUs = 0;
        while (running) {
            DatagramPacket in = new DatagramPacket(buf, buf.length);
            try {
                socket.receive(in);
                int len = in.getLength();
                long now = nowUs();
                ByteBuffer m = ByteBuffer.wrap(buf, 0, len).order(ByteOrder.LITTLE_ENDIAN);
                SocketAddress from = in.getSocketAddress();
                Client c = clients.get(from);
                if (len >= 17 && buf[0] == 2) {
                    wrong.values().removeIf(t -> now - t > WRONG_CODE_PAUSE_US);
                    if (wrong.containsKey(in.getAddress())) continue; // slows down guessing
                    if (m.getInt(13) != code) {
                        wrong.put(in.getAddress(), now);
                        socket.send(new DatagramPacket(new byte[] {5}, 1, from));
                        continue;
                    }
                    if (c == null) {
                        if (clients.size() >= MAX_CLIENTS) continue;
                        c = new Client();
                    }
                    c.name = text(buf, 17, len, 40);
                    c.needMs = Math.max(0, Math.min(m.getInt(9), MAX_DELAY_MS));
                    c.seenUs = now;
                    clients.put(from, c);
                    int delay = DELAY_MS;
                    for (Client k : clients.values()) delay = Math.max(delay, k.needMs);
                    byte[] pong = ByteBuffer.allocate(21).order(ByteOrder.LITTLE_ENDIAN)
                            .put((byte) 3).putLong(m.getLong(1)).putLong(nowUs()).putInt(delay).array();
                    socket.send(new DatagramPacket(pong, pong.length, from));
                } else if (len > 6 && buf[0] == 4 && c != null && now - lastNoteUs > 300_000) {
                    int at = 6 + (buf[5] & 0xff);
                    if (at >= len) continue;
                    lastNoteUs = now; // also skips the copies of this one
                    say(c.name, text(buf, at, len, 200));
                }
            } catch (IOException e) {
                // closed by onDestroy, or a receiver went away
            }
        }
    }

    private static String text(byte[] b, int from, int to, int max) {
        String s = new String(b, from, to - from, StandardCharsets.UTF_8).replaceAll("\\p{Cntrl}", "");
        return s.length() <= max ? s : s.substring(0, max);
    }

    /** Tells every network this phone is in (also its own hotspot) where it is. */
    private void beacon() {
        while (running) {
            try {
                for (NetworkInterface n : Collections.list(NetworkInterface.getNetworkInterfaces())) {
                    for (InterfaceAddress a : n.getInterfaceAddresses()) {
                        if (a.getBroadcast() == null) continue;
                        try {
                            socket.send(new DatagramPacket(BEACON, BEACON.length, new InetSocketAddress(a.getBroadcast(), BEACON_PORT)));
                        } catch (IOException e) {
                            // this network does not allow it
                        }
                    }
                }
                Thread.sleep(1000);
            } catch (IOException e) {
                // networks are changing: next round
            } catch (InterruptedException e) {
                return;
            }
        }
    }
}
