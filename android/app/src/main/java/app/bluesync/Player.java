package app.bluesync;

import android.media.AudioAttributes;
import android.media.AudioFormat;
import android.media.AudioTimestamp;
import android.media.AudioTrack;
import android.os.Process;

import java.io.IOException;
import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayDeque;
import java.util.Arrays;

/**
 * Receives the laptop's audio over UDP and plays it in time with the other devices.
 * Same protocol and same timing as the desktop receiver: see crates/net/src/proto.rs
 * (packets) and crates/net/src/playout.rs (which frame to play when).
 */
final class Player {
    interface Listener {
        void onNote(String name, String text);

        /** Wrong room code: the player has stopped. */
        void onDenied();
    }

    private static final int AUDIO_PORT = 49400, BEACON_PORT = 49401;
    private static final byte[] BEACON = "BLUESYNC1".getBytes(StandardCharsets.US_ASCII);
    private static final int FPP = 240, CAP_PACKETS = 1600, NOTE_COPIES = 3;
    private static final int CLOCK_KEEP = 32, CLOCK_MIN = 5, MAX_NEED_MS = 1500;
    private static final long PING_EVERY_US = 250_000, LOST_AFTER_US = 5_000_000;
    private static final long TIMESTAMP_EVERY_US = 200_000, SLOW_AFTER_US = 700_000;
    private static final double JUMP_S = 0.02, KP_PER_MS = 1e-4, MAX_SPEED_DEV = 0.001, FADE_IN_S = 1.5;

    volatile float volume = 0.8f;
    volatile int trimMs;
    private volatile String status = "Looking for the laptop…";
    private volatile boolean stop;

    private final String fixedHost, name;
    private final int code;
    private final Listener listener;
    private DatagramSocket socket;
    private volatile InetSocketAddress laptop;

    // Smallest capture→ear delay this phone can play at; the laptop raises everyone to it.
    private volatile int needMs;
    private volatile int delayMs = 250;
    private volatile long lastPongUs, lastAudioUs;

    // Clock: (round trip, offset) samples; the fastest round trip has the least error.
    private final ArrayDeque<long[]> clock = new ArrayDeque<>();
    private volatile boolean clockReady;
    private volatile long offsetUs;

    // Jitter buffer, guarded by itself.
    private final short[] samples = new short[CAP_PACKETS * FPP * 2];
    private final long[] stamps = new long[CAP_PACKETS]; // pos + 1 of the packet held, 0 = none
    private long anchorPos, anchorUs;
    private int rate;

    /** @param host laptop address, or empty to find it on the network */
    Player(String host, int code, String name, Listener listener) {
        this.fixedHost = host;
        this.code = code;
        this.name = name.substring(0, Math.min(name.length(), 40));
        this.listener = listener;
    }

    String status() {
        return status;
    }

    /** Address of the picture-only page for the laptop's screen, null until it is found. */
    String screenUrl() {
        InetSocketAddress to = laptop;
        if (to == null) return null;
        return "http://" + to.getAddress().getHostAddress() + ":49402/?screen=" + trimMs
                + String.format(java.util.Locale.ROOT, "#%06d", code);
    }

    void start() {
        new Thread(this::network, "bluesync-net").start();
        new Thread(this::audio, "bluesync-audio").start();
    }

    void stop() {
        stop = true;
    }

    private static long nowUs() {
        return System.nanoTime() / 1000;
    }

    // ---- network ----

    private void network() {
        try (DatagramSocket s = new DatagramSocket()) {
            synchronized (this) {
                socket = s;
            }
            s.setSoTimeout(20);
            byte[] buf = new byte[1500];
            DatagramPacket in = new DatagramPacket(buf, buf.length);
            long lastPing = 0;
            int lastNote = 0;
            boolean noteSeen = false;
            while (!stop) {
                if (laptop == null) {
                    InetAddress a = fixedHost.isEmpty() ? discover() : InetAddress.getByName(fixedHost);
                    if (a == null) continue;
                    laptop = new InetSocketAddress(a, AUDIO_PORT);
                    clock.clear();
                    clockReady = false;
                    lastPongUs = nowUs();
                    status = "Connecting to " + a.getHostAddress() + "…";
                }
                long now = nowUs();
                if (now - lastPongUs > LOST_AFTER_US) {
                    status = "No answer from the laptop, retrying… Same Wi-Fi? BlueSync started there?";
                    laptop = null; // it may have a new address
                    continue;
                }
                if (now - lastPing >= PING_EVERY_US) {
                    lastPing = now;
                    byte[] n = name.getBytes(StandardCharsets.UTF_8);
                    send(packet(17 + n.length).put((byte) 2).putLong(now).putInt(needMs).putInt(code).put(n));
                }
                in.setLength(buf.length);
                try {
                    s.receive(in);
                } catch (IOException e) {
                    continue; // nothing arrived for 20 ms, or the network is changing
                }
                if (!in.getAddress().equals(laptop.getAddress())) continue;
                ByteBuffer b = ByteBuffer.wrap(buf, 0, in.getLength()).order(ByteOrder.LITTLE_ENDIAN);
                if (!b.hasRemaining()) continue;
                switch (b.get()) {
                    case 1:
                        if (b.remaining() >= 22) onAudio(b);
                        break;
                    case 3:
                        if (b.remaining() >= 20) onPong(b.getLong(), b.getLong(), b.getInt());
                        break;
                    case 4:
                        if (b.remaining() < 5) break;
                        int id = b.getInt(), len = b.get() & 0xff;
                        if (b.remaining() < len || (noteSeen && id == lastNote)) break;
                        noteSeen = true;
                        lastNote = id;
                        String who = new String(buf, b.position(), len, StandardCharsets.UTF_8);
                        String text = new String(buf, b.position() + len, b.remaining() - len, StandardCharsets.UTF_8);
                        listener.onNote(who, text);
                        break;
                    case 5:
                        status = "Wrong or old room code. Use the one shown on the laptop.";
                        stop = true;
                        listener.onDenied();
                        break;
                    default:
                }
            }
        } catch (IOException e) {
            status = "Network problem: " + e.getMessage();
            stop = true;
        }
    }

    /** Waits up to a second for the laptop's beacon; null if none came. */
    private InetAddress discover() {
        try (DatagramSocket s = new DatagramSocket(null)) {
            s.setReuseAddress(true);
            s.bind(new InetSocketAddress(BEACON_PORT));
            s.setSoTimeout(1000);
            DatagramPacket p = new DatagramPacket(new byte[64], 64);
            s.receive(p);
            boolean ours = Arrays.equals(Arrays.copyOf(p.getData(), p.getLength()), BEACON);
            return ours ? p.getAddress() : null;
        } catch (IOException e) {
            sleep(100);
            return null;
        }
    }

    private static ByteBuffer packet(int size) {
        return ByteBuffer.allocate(size).order(ByteOrder.LITTLE_ENDIAN);
    }

    private synchronized void send(ByteBuffer b) {
        InetSocketAddress to = laptop;
        if (socket == null || to == null) return;
        try {
            socket.send(new DatagramPacket(b.array(), b.position(), to));
        } catch (IOException e) {
            // Wi-Fi is away for a moment; the next ping tries again
        }
    }

    /** Pops {@code text} up on every device. Call from any thread but the main one. */
    void sendNote(String text) {
        byte[] t = text.getBytes(StandardCharsets.UTF_8);
        for (int i = 0; i < NOTE_COPIES; i++) {
            send(packet(6 + t.length).put((byte) 4).putInt(0).put((byte) 0).put(t));
        }
    }

    private void onPong(long t0, long senderUs, int delay) {
        long t1 = nowUs();
        lastPongUs = t1;
        delayMs = delay;
        if (clock.size() == CLOCK_KEEP) clock.removeFirst();
        clock.addLast(new long[] {t1 - t0, senderUs - (t0 + t1) / 2});
        long[] best = clock.peekFirst();
        for (long[] c : clock) if (c[0] < best[0]) best = c;
        offsetUs = best[1];
        clockReady = clock.size() >= CLOCK_MIN;
    }

    private void onAudio(ByteBuffer b) {
        long pos = b.getLong(), timeUs = b.getLong();
        int r = b.getInt(), frames = b.getShort() & 0xffff;
        if (pos < 0 || pos % FPP != 0 || frames != FPP || b.remaining() < FPP * 4) return;
        if (r < 8000 || r > 192_000) return;
        synchronized (samples) {
            int slot = (int) (pos / FPP % CAP_PACKETS);
            b.asShortBuffer().get(samples, slot * FPP * 2, FPP * 2);
            stamps[slot] = pos + 1;
            anchorPos = pos;
            anchorUs = timeUs;
            rate = r;
        }
        lastAudioUs = nowUs();
    }

    // ---- audio ----

    private void audio() {
        Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO);
        while (!stop) {
            int r;
            synchronized (samples) {
                r = rate;
            }
            if (r == 0 || !clockReady) {
                sleep(20);
                continue;
            }
            AudioTrack track = null;
            try {
                track = open(r);
                play(track, r);
            } catch (RuntimeException e) {
                status = "Audio problem, retrying: " + e.getMessage();
                sleep(1000);
            } finally {
                if (track != null) track.release();
            }
        }
    }

    private static AudioTrack open(int rate) {
        AudioFormat f = new AudioFormat.Builder()
                .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                .setSampleRate(rate)
                .setChannelMask(AudioFormat.CHANNEL_OUT_STEREO)
                .build();
        int min = AudioTrack.getMinBufferSize(rate, AudioFormat.CHANNEL_OUT_STEREO, AudioFormat.ENCODING_PCM_16BIT);
        return new AudioTrack.Builder()
                .setAudioAttributes(new AudioAttributes.Builder()
                        .setUsage(AudioAttributes.USAGE_MEDIA)
                        .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                        .build())
                .setAudioFormat(f)
                .setBufferSizeInBytes(Math.max(min, FPP * 4) * 2)
                .build();
    }

    /** Plays until the output breaks (headset unplugged…), the rate changes or we stop. */
    private void play(AudioTrack track, int r) {
        int frames = r / 100; // 10 ms
        short[] out = new short[frames * 2];
        AudioTimestamp ts = new AudioTimestamp();
        boolean timed = false, started = false;
        long written = 0, lastTs = 0, lateSince = 0;
        double pulled = 0, minShort = 0, faded = 0;
        track.play();
        while (!stop) {
            long now = nowUs();
            if (now - lastTs > TIMESTAMP_EVERY_US || !timed) {
                timed = track.getTimestamp(ts) && ts.framePosition > 0;
                lastTs = now;
            }
            Arrays.fill(out, (short) 0);
            if (timed && clockReady) {
                // when the first frame of `out` is heard, in the laptop's clock
                long heardUs = ts.nanoTime / 1000 + (written - ts.framePosition) * 1_000_000 / r;
                long senderUs = heardUs + offsetUs - (Math.max(delayMs, needMs) + trimMs) * 1000L;
                synchronized (samples) {
                    if (rate != r) return;
                    double desired = anchorPos + (senderUs - anchorUs) * (double) r / 1e6;
                    double err = pulled - desired;
                    if (!started || Math.abs(err) > r * JUMP_S) {
                        pulled = Math.max(0, desired);
                        err = 0;
                        started = true;
                    }
                    double dev = err * 1000 / r * KP_PER_MS;
                    double step = 1 - Math.max(-MAX_SPEED_DEV, Math.min(MAX_SPEED_DEV, dev));
                    double needed = pulled + frames * step + 1;
                    for (int i = 0; i < frames; i++) {
                        long p = (long) pulled;
                        float t = (float) (pulled - p);
                        float gain = volume * (float) Math.min(1, faded / (FADE_IN_S * r));
                        // ponytail: linear interpolation; cubic like the desktop if treble suffers
                        for (int c = 0; c < 2; c++) {
                            float a = sample(p, c), b = sample(p + 1, c);
                            out[2 * i + c] = (short) ((a + (b - a) * t) * gain);
                        }
                        faded++;
                        pulled += step;
                    }

                    // The frames due now have not arrived although packets keep coming: this
                    // phone's output is too slow for the current delay, so ask for more.
                    double missing = needed - (anchorPos + FPP);
                    if (missing <= 0 || now - lastAudioUs > 200_000) {
                        lateSince = 0;
                    } else if (lateSince == 0) {
                        lateSince = now;
                        minShort = missing;
                    } else {
                        minShort = Math.min(minShort, missing);
                        if (now - lateSince > SLOW_AFTER_US) {
                            int more = (int) (minShort * 1000 / r) + 100;
                            needMs = Math.min(MAX_NEED_MS, Math.max(delayMs, needMs) + more);
                            lateSince = 0;
                        }
                    }
                }
                status = now - lastAudioUs < 1_000_000
                        ? "Playing (" + Math.max(delayMs, needMs) + " ms behind the laptop)"
                        : "Connected, waiting for sound…";
            }
            int n = track.write(out, 0, out.length); // blocks: this paces the loop
            if (n < 0) return;
            written += n / 2;
        }
    }

    /** Call with {@code samples} locked. Lost or not yet arrived: silence. */
    private short sample(long pos, int channel) {
        int slot = (int) (pos / FPP % CAP_PACKETS);
        if (stamps[slot] != pos - pos % FPP + 1) return 0;
        return samples[(slot * FPP + (int) (pos % FPP)) * 2 + channel];
    }

    private static void sleep(long ms) {
        try {
            Thread.sleep(ms);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
    }
}
