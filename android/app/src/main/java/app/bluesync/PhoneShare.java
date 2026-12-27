package app.bluesync;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.ServiceInfo;
import android.content.res.Configuration;
import android.graphics.Bitmap;
import android.graphics.PixelFormat;
import android.hardware.display.DisplayManager;
import android.hardware.display.VirtualDisplay;
import android.media.Image;
import android.media.ImageReader;
import android.media.projection.MediaProjection;
import android.media.projection.MediaProjectionManager;
import android.os.Build;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.IBinder;
import android.util.DisplayMetrics;
import android.view.WindowManager;

import java.io.ByteArrayOutputStream;
import java.io.DataInputStream;
import java.io.IOException;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;

/**
 * Shows this phone's screen on the paired PC and does what the PC sends (through
 * {@link Touch}). Runs only after the user agreed to Android's own question.
 * Protocol: crates/engine/src/access.rs.
 */
public final class PhoneShare extends Service {
    static final String STOP = "stop", HOST = "host", NAME = "name", RESULT = "result", DATA = "data";
    static volatile boolean running;
    static volatile String status = "";

    private static final int PORT = 49404, NOTE_ID = 1000, MAX_SIDE = 1280, JPEG_QUALITY = 60, AHEAD = 2;
    private static final int MAX_MESSAGE = 65_536;
    private static final long ALIVE_EVERY_MS = 3000;
    private static final String CHANNEL = "sharing", NO_TOKEN = new String(new char[64]).replace('\0', '0');

    private HandlerThread thread;
    private Handler handler;
    private MediaProjection projection;
    private volatile Socket socket;
    // Used on `handler` only:
    private VirtualDisplay display;
    private ImageReader reader;
    private Bitmap frame;
    private boolean fresh; // `frame` was not sent yet
    private int ahead, width, height;

    @Override
    public IBinder onBind(Intent i) {
        return null;
    }

    @Override
    public int onStartCommand(Intent i, int flags, int id) {
        if (i == null || STOP.equals(i.getAction()) || running) {
            if (!running || i != null && STOP.equals(i.getAction())) stopSelf();
            return START_NOT_STICKY;
        }
        running = true;
        status = "Connecting to the PC…";
        getSystemService(NotificationManager.class).createNotificationChannel(
                new NotificationChannel(CHANNEL, "Sharing this phone's screen", NotificationManager.IMPORTANCE_LOW));
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(NOTE_ID, notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION);
        } else {
            startForeground(NOTE_ID, notification());
        }
        Intent data = i.getParcelableExtra(DATA);
        projection = getSystemService(MediaProjectionManager.class).getMediaProjection(i.getIntExtra(RESULT, 0), data);
        thread = new HandlerThread("bluesync-screen");
        thread.start();
        handler = new Handler(thread.getLooper());
        projection.registerCallback(new MediaProjection.Callback() {
            @Override
            public void onStop() { // the user ended it in Android's own controls, or locked the phone
                stopSelf();
            }
        }, handler);
        String host = i.getStringExtra(HOST), name = i.getStringExtra(NAME);
        new Thread(() -> {
            String end = talk(host, name);
            if (running) status = end;
            stopSelf();
        }, "bluesync-pc").start();
        return START_NOT_STICKY;
    }

    @Override
    public void onDestroy() {
        if (running) {
            running = false;
            if (status.startsWith("The PC sees") || status.startsWith("Connecting")) status = "Stopped.";
        }
        close();
        if (projection != null) projection.stop();
        if (handler != null) {
            handler.post(() -> {
                if (display != null) display.release();
                if (reader != null) reader.close();
                display = null;
                reader = null;
            });
            thread.quitSafely();
        }
        super.onDestroy();
    }

    private void close() {
        Socket s = socket;
        try {
            if (s != null) s.close();
        } catch (IOException e) {
            // already gone
        }
    }

    private Notification notification() {
        PendingIntent open = PendingIntent.getActivity(this, 0, new Intent(this, MainActivity.class), PendingIntent.FLAG_IMMUTABLE);
        PendingIntent stop = PendingIntent.getService(this, 2, new Intent(this, PhoneShare.class).setAction(STOP), PendingIntent.FLAG_IMMUTABLE);
        return new Notification.Builder(this, CHANNEL)
                .setSmallIcon(R.drawable.ic_bars)
                .setContentTitle("Your PC can see and use this phone")
                .setContentIntent(open)
                .setOngoing(true)
                .addAction(new Notification.Action.Builder(null, "Stop", stop).build())
                .build();
    }

    /** Runs until the connection ends; returns why. */
    private String talk(String host, String name) {
        SharedPreferences prefs = getSharedPreferences("bluesync", MODE_PRIVATE);
        String tokenKey = "token " + host; // a token is only ever shown to the PC that gave it
        try (Socket s = new Socket()) {
            socket = s;
            if (!running) return "Stopped.";
            s.connect(new InetSocketAddress(host, PORT), 10_000);
            s.setTcpNoDelay(true);
            s.getOutputStream().write("BSPHONE1".getBytes(StandardCharsets.US_ASCII));
            byte[] who = (prefs.getString(tokenKey, NO_TOKEN) + name).getBytes(StandardCharsets.UTF_8);
            send(message(1, who, who.length));
            DataInputStream in = new DataInputStream(s.getInputStream());
            while (running) {
                int len = Integer.reverseBytes(in.readInt());
                if (len < 1 || len > MAX_MESSAGE) return "The PC sent something unexpected.";
                byte[] b = new byte[len];
                in.readFully(b);
                ByteBuffer m = ByteBuffer.wrap(b).order(ByteOrder.LITTLE_ENDIAN);
                Touch touch = Touch.instance;
                switch (m.get()) {
                    case 1:
                        prefs.edit().putString(tokenKey, new String(b, 1, len - 1, StandardCharsets.UTF_8)).apply();
                        break;
                    case 2:
                        return "The PC did not allow it. You can ask again in a minute.";
                    case 3:
                        if (m.remaining() < 4) break;
                        status = String.format(java.util.Locale.ROOT, "Allow this phone on the PC. It must show the number %06d", m.getInt());
                        break;
                    case 4:
                        status = touch != null ? "The PC sees and controls this phone." : "The PC sees this phone (view only).";
                        handler.post(this::capture);
                        handler.post(this::alive);
                        break;
                    case 5:
                        return "The PC ended the connection.";
                    case 10:
                        handler.post(() -> {
                            ahead--;
                            sendFrame();
                        });
                        break;
                    case 11:
                        if (touch == null || m.remaining() < 8) break;
                        int ms = m.getInt();
                        int[] xy = new int[m.remaining() / 4 * 2];
                        for (int k = 0; k < xy.length; k++) xy[k] = m.getShort() & 0xffff;
                        touch.touch(xy, ms);
                        break;
                    case 12:
                        if (touch != null && m.hasRemaining()) touch.button(m.get());
                        break;
                    case 13:
                        if (touch != null) touch.type(new String(b, 1, len - 1, StandardCharsets.UTF_8));
                        break;
                    case 14:
                        if (touch != null) touch.type(null);
                        break;
                    case 15:
                        if (touch != null) touch.enter();
                        break;
                    default:
                }
            }
            return "Stopped.";
        } catch (IOException e) {
            return "No connection to the PC. Is Tailscale connected on both, and access switched on in BlueSync there?";
        }
    }

    private static byte[] message(int type, byte[] body, int len) {
        return ByteBuffer.allocate(5 + len).order(ByteOrder.LITTLE_ENDIAN)
                .putInt(1 + len).put((byte) type).put(body, 0, len).array();
    }

    private void send(byte[] m) throws IOException {
        Socket s = socket;
        if (s == null) return;
        synchronized (this) {
            s.getOutputStream().write(m);
        }
    }

    // ---- on `handler` ----

    private void alive() {
        if (!running) return;
        try {
            send(message(9, new byte[0], 0));
            handler.postDelayed(this::alive, ALIVE_EVERY_MS);
        } catch (IOException e) {
            close();
        }
    }

    @SuppressWarnings("deprecation") // the replacement needs Android 11
    private DisplayMetrics screen() {
        DisplayMetrics m = new DisplayMetrics();
        getSystemService(DisplayManager.class).getDisplay(android.view.Display.DEFAULT_DISPLAY).getRealMetrics(m);
        return m;
    }

    /** Starts capturing, or adapts to the rotated screen. */
    private void capture() {
        if (!running) return;
        DisplayMetrics m = screen();
        float scale = Math.min(1f, MAX_SIDE / (float) Math.max(m.widthPixels, m.heightPixels));
        int w = Math.round(m.widthPixels * scale), h = Math.round(m.heightPixels * scale);
        if (display != null && w == width && h == height) return;
        width = w;
        height = h;
        ImageReader old = reader;
        reader = ImageReader.newInstance(w, h, PixelFormat.RGBA_8888, 3);
        reader.setOnImageAvailableListener(this::onImage, handler);
        if (display == null) {
            display = projection.createVirtualDisplay("BlueSync", w, h, m.densityDpi,
                    DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR, reader.getSurface(), null, handler);
        } else {
            display.resize(w, h, m.densityDpi);
            display.setSurface(reader.getSurface());
        }
        if (old != null) old.close();
    }

    @Override
    public void onConfigurationChanged(Configuration c) {
        super.onConfigurationChanged(c);
        if (handler != null) handler.post(() -> {
            if (display != null) capture();
        });
    }

    private void onImage(ImageReader r) {
        if (r != reader) return;
        try (Image i = r.acquireLatestImage()) {
            if (i == null) return;
            Image.Plane p = i.getPlanes()[0];
            int stride = p.getRowStride() / p.getPixelStride();
            if (frame == null || frame.getWidth() != stride || frame.getHeight() != i.getHeight()) {
                frame = Bitmap.createBitmap(stride, i.getHeight(), Bitmap.Config.ARGB_8888);
            }
            frame.copyPixelsFromBuffer(p.getBuffer());
            fresh = true;
        } catch (RuntimeException e) {
            return; // the last rows of a buffer can be shorter on a few phones: skip the picture
        }
        sendFrame();
    }

    /** The PC confirms every picture, so a slow network means fewer pictures, not old ones. */
    private void sendFrame() {
        if (!fresh || ahead >= AHEAD || !running) return;
        fresh = false;
        Bitmap b = frame.getWidth() == width ? frame : Bitmap.createBitmap(frame, 0, 0, Math.min(width, frame.getWidth()), frame.getHeight());
        ByteArrayOutputStream out = new ByteArrayOutputStream(150_000);
        b.compress(Bitmap.CompressFormat.JPEG, JPEG_QUALITY, out);
        if (b != frame) b.recycle();
        try {
            ahead++;
            send(message(6, out.toByteArray(), out.size()));
        } catch (IOException e) {
            close(); // talk() then ends the service
        }
    }
}
