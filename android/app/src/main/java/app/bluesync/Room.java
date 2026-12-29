package app.bluesync;

import java.io.BufferedInputStream;
import java.io.DataInputStream;
import java.io.IOException;
import java.io.OutputStream;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.security.MessageDigest;
import java.security.SecureRandom;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Base64;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.Semaphore;

/**
 * An online room hosted by this phone: the web server for the guests' page and one WebSocket
 * per guest. Same messages, limits and page as crates/engine/src/room.rs, without pictures.
 * Listens on this phone only; {@link Tunnel} makes it reachable.
 */
final class Room {
    /** Longer than the PC's 3 s: a free, shared tunnel and a phone's upload are less steady. */
    static final int DELAY_MS = 6000;
    static final int RATE_HZ = 32_000, CHUNK_FRAMES = RATE_HZ / 10;

    /** Every guest gets its own copy, so the phone's upload speed is the real limit. */
    private static final int MAX_GUESTS = 10, MAX_CONNECTIONS = 30;
    private static final int MAX_CHAT = 50, MAX_REQUESTS = 50, QUEUE = 100;
    private static final int JOIN_WITHIN_MS = 10_000, NOTE_EVERY_MS = 300, WRONG_CODE_PAUSE_MS = 1000;
    private static final int MAX_HEAD_BYTES = 8192, MAX_IN_BYTES = 4096;
    private static final int TEXT = 1, BINARY = 2, CLOSE = 8, PING = 9, PONG = 10;

    interface Listener {
        /** A guest wrote or asked for something. */
        void onLine(String who, String line);
    }

    static final class Line {
        final long id;
        final String who, text;

        Line(long id, String who, String text) {
            this.id = id;
            this.who = who;
            this.text = text;
        }
    }

    static final class Guest {
        long id;
        String name;
        private String ip;
        private Socket socket;
        private OutputStream out;
        private final ArrayBlockingQueue<byte[]> queue = new ArrayBlockingQueue<>(QUEUE);

        /** Text and sound come from different threads: never mix two messages. */
        private synchronized void write(byte[] frame) throws IOException {
            out.write(frame);
            out.flush();
        }
    }

    final int code = new SecureRandom().nextInt(1_000_000);

    // Guarded by `this`:
    private final List<Guest> guests = new ArrayList<>();
    private final List<Line> chat = new ArrayList<>(), requests = new ArrayList<>();
    private final Set<String> removed = new HashSet<>();
    private final Map<String, Long> wrong = new HashMap<>();
    private String now = "";
    private boolean locked, closed;
    private long lastId;
    private int version; // so that the screen is only rebuilt after a change

    private final Semaphore connections = new Semaphore(MAX_CONNECTIONS);
    private final ServerSocket server;
    private final byte[] page;
    private final Listener listener;

    Room(byte[] page, Listener listener) throws IOException {
        this.page = page;
        this.listener = listener;
        server = new ServerSocket(0, 50, InetAddress.getByAddress(new byte[] {127, 0, 0, 1}));
        new Thread(this::accept, "bluesync-room").start();
    }

    int port() {
        return server.getLocalPort();
    }

    // ---- for the host's screen ----

    synchronized int version() {
        return version;
    }

    synchronized List<Guest> guests() {
        return new ArrayList<>(guests);
    }

    synchronized List<Line> chat() {
        return new ArrayList<>(chat);
    }

    synchronized List<Line> requests() {
        return new ArrayList<>(requests);
    }

    synchronized String now() {
        return now;
    }

    synchronized boolean locked() {
        return locked;
    }

    /** While locked, nobody new gets in. */
    synchronized void setLocked(boolean on) {
        locked = on;
    }

    void say(String text) {
        String line = clean(text, 200);
        if (!line.isEmpty()) addChat("Host", line);
    }

    /** Takes a request off the list. With `play` it is announced, and the page to open returned. */
    synchronized String takeRequest(long id, boolean play) {
        for (Line r : requests) {
            if (r.id != id) continue;
            requests.remove(r);
            sendAll(list());
            version++;
            if (!play) return null;
            now = r.text + " (asked by " + r.who + ")";
            sendAll(text("now", now));
            return requestUrl(r.text);
        }
        return null;
    }

    /** Sends a guest out; their network address cannot come back to this room. */
    synchronized void remove(long id) {
        for (Guest g : guests) {
            if (g.id != id) continue;
            if (!g.ip.isEmpty()) removed.add(g.ip);
            end(g, "out");
            leave(g);
            return;
        }
    }

    void close() {
        synchronized (this) {
            closed = true;
            for (Guest g : guests) end(g, "bye");
            guests.clear();
            version++;
        }
        try {
            server.close();
        } catch (IOException e) {
            // nothing left to close
        }
    }

    /** What to open for a request: its link, or a YouTube search. Guests write this text, so nothing but a web address may come out. */
    private static String requestUrl(String request) {
        boolean link = request.startsWith("https://") || request.startsWith("http://");
        StringBuilder out = new StringBuilder(link ? "" : "https://www.youtube.com/results?search_query=");
        String plain = link ? "-._~:/?#[]@!$&()*+;=%" : "-._";
        for (byte b : request.getBytes(StandardCharsets.UTF_8)) {
            boolean word = b >= '0' && b <= '9' || b >= 'a' && b <= 'z' || b >= 'A' && b <= 'Z';
            if (word || b > 0 && plain.indexOf(b) >= 0) out.append((char) b);
            else out.append(String.format(Locale.ROOT, "%%%02X", b & 0xff));
        }
        return out.toString();
    }

    // ---- sound ----

    /** One chunk of interleaved stereo to everyone, as IMA ADPCM. Called by one thread only. */
    void sound(short[] pcm, long timeUs) {
        ByteBuffer m = ByteBuffer.allocate(21 + CHUNK_FRAMES).order(ByteOrder.LITTLE_ENDIAN);
        m.put((byte) 10).putLong(timeUs).putInt(RATE_HZ).putShort((short) CHUNK_FRAMES);
        for (Adpcm c : coders) m.putShort((short) c.value).put((byte) c.step);
        for (int i = 0; i < CHUNK_FRAMES; i++) {
            m.put((byte) (coders[0].encode(pcm[2 * i]) | coders[1].encode(pcm[2 * i + 1]) << 4));
        }
        sendAll(frame(BINARY, m.array()));
    }

    private final Adpcm[] coders = {new Adpcm(), new Adpcm()};

    /** As in room.rs; room.html decodes it, and must arrive at the same value. */
    private static final class Adpcm {
        private static final int[] STEPS = {
            7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
            73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
            494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
            2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
            10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
        };
        private static final int[] BY = {-1, -1, -1, -1, 2, 4, 6, 8};
        int value, step;

        int encode(int sample) {
            int size = STEPS[step], diff = sample - value, left = Math.abs(diff), code = 0, change = size >> 3;
            for (int bit = 0; bit < 3; bit++) {
                if (left >= size >> bit) {
                    left -= size >> bit;
                    change += size >> bit;
                    code |= 4 >> bit;
                }
            }
            if (diff < 0) {
                code |= 8;
                change = -change;
            }
            value = Math.max(-32_768, Math.min(32_767, value + change));
            step = Math.max(0, Math.min(88, step + BY[code & 7]));
            return code;
        }
    }

    // ---- messages ----

    private static byte[] text(String... fields) {
        return frame(TEXT, String.join("\t", fields).getBytes(StandardCharsets.UTF_8));
    }

    /** One WebSocket message, server to browser. */
    private static byte[] frame(int type, byte[] body) {
        ByteBuffer b = ByteBuffer.allocate(body.length + 10); // big endian
        b.put((byte) (0x80 | type));
        if (body.length < 126) b.put((byte) body.length);
        else if (body.length < 65_536) b.put((byte) 126).putShort((short) body.length);
        else b.put((byte) 127).putLong(body.length);
        b.put(body);
        return Arrays.copyOf(b.array(), b.position());
    }

    /** A guest that is far behind misses it. */
    private synchronized void sendAll(byte[] frame) {
        for (Guest g : guests) g.queue.offer(frame);
    }

    private byte[] list() {
        List<String> f = new ArrayList<>();
        f.add("list");
        for (Line r : requests) {
            f.add(r.who);
            f.add(r.text);
        }
        return text(f.toArray(new String[0]));
    }

    private void sendPeople() {
        List<String> f = new ArrayList<>();
        f.add("people");
        for (Guest g : guests) f.add(g.name);
        sendAll(text(f.toArray(new String[0])));
    }

    private synchronized void addChat(String who, String line) {
        chat.add(new Line(++lastId, who, line));
        if (chat.size() > MAX_CHAT) chat.remove(0);
        sendAll(text("chat", who, line));
        version++;
    }

    /** The last words to a guest; the writer closes the connection after them. */
    private static void end(Guest g, String why) {
        g.queue.clear();
        g.queue.offer(text(why));
        g.queue.offer(frame(CLOSE, new byte[0]));
    }

    private synchronized void leave(Guest g) {
        if (!guests.remove(g)) return;
        sendPeople();
        version++;
    }

    /** A single line of limited length. */
    private static String clean(String s, int max) {
        String line = s.replaceAll("\\p{Cntrl}", " ").trim();
        return line.codePointCount(0, line.length()) <= max ? line : line.substring(0, line.offsetByCodePoints(0, max));
    }

    // ---- connections ----

    private void accept() {
        while (true) {
            Socket s;
            try {
                s = server.accept();
            } catch (IOException e) {
                return; // closed
            }
            if (!connections.tryAcquire()) {
                shut(s);
                continue;
            }
            new Thread(() -> {
                try {
                    serve(s);
                } catch (IOException | RuntimeException e) {
                    // this guest went away, or sent something that is not allowed
                } finally {
                    shut(s);
                    connections.release();
                }
            }, "bluesync-guest").start();
        }
    }

    private static void shut(Socket s) {
        try {
            s.close();
        } catch (IOException e) {
            // already closed
        }
    }

    private void serve(Socket s) throws IOException {
        long since = System.nanoTime();
        s.setTcpNoDelay(true);
        s.setSoTimeout(JOIN_WITHIN_MS);
        DataInputStream in = new DataInputStream(new BufferedInputStream(s.getInputStream()));
        Map<String, String> head = readHead(in, since);
        Guest g = new Guest();
        g.socket = s;
        g.out = s.getOutputStream();
        String key = head.get("sec-websocket-key");
        if (!"websocket".equalsIgnoreCase(head.get("upgrade")) || key == null) {
            g.out.write(("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\n"
                    + "X-Frame-Options: DENY\r\nContent-Length: " + page.length + "\r\nConnection: close\r\n\r\n")
                    .getBytes(StandardCharsets.US_ASCII));
            g.write(page);
            return;
        }
        g.write(("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: "
                + acceptKey(key) + "\r\n\r\n").getBytes(StandardCharsets.US_ASCII));
        // The tunnel adds the real address at the end; what stands before it came from the visitor.
        String from = head.getOrDefault("x-forwarded-for", "");
        g.ip = from.substring(from.lastIndexOf(',') + 1).trim();
        String first = readText(in, g);
        if (first == null || !join(g, first.split("\t", -1))) {
            g.write(text("no"));
            g.write(frame(CLOSE, new byte[0]));
            return;
        }
        s.setSoTimeout(0);
        Thread writer = new Thread(() -> write(g), "bluesync-to-guest");
        writer.start();
        try {
            listen(g, in);
        } finally {
            leave(g);
            shut(s);
            writer.interrupt();
        }
    }

    private static Map<String, String> readHead(DataInputStream in, long since) throws IOException {
        StringBuilder b = new StringBuilder();
        while (b.length() < 4 || b.indexOf("\r\n\r\n", b.length() - 4) < 0) {
            if (b.length() > MAX_HEAD_BYTES || System.nanoTime() - since > JOIN_WITHIN_MS * 1_000_000L) {
                throw new IOException("header too long or too slow");
            }
            b.append((char) in.readUnsignedByte());
        }
        Map<String, String> head = new HashMap<>();
        for (String l : b.toString().split("\r\n")) {
            int colon = l.indexOf(':');
            // Repeated headers are joined in order, as HTTP says.
            if (colon > 0) head.merge(l.substring(0, colon).trim().toLowerCase(Locale.ROOT), l.substring(colon + 1).trim(), (x, y) -> x + "," + y);
        }
        return head;
    }

    private static String acceptKey(String key) throws IOException {
        try {
            byte[] sha = MessageDigest.getInstance("SHA-1")
                    .digest((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").getBytes(StandardCharsets.US_ASCII));
            return Base64.getEncoder().encodeToString(sha);
        } catch (GeneralSecurityException e) {
            throw new IOException(e);
        }
    }

    /** The next text message; answers pings. Null: the guest closed, or sent another kind first. */
    private static String readText(DataInputStream in, Guest g) throws IOException {
        while (true) {
            int first = in.readUnsignedByte(), second = in.readUnsignedByte(), len = second & 0x7f;
            if (len == 126) len = in.readUnsignedShort();
            // Browsers mask everything and send lines this short in one piece.
            if ((first & 0x80) == 0 || (second & 0x80) == 0 || len > MAX_IN_BYTES) throw new IOException("unexpected message");
            byte[] mask = new byte[4], body = new byte[len];
            in.readFully(mask);
            in.readFully(body);
            for (int i = 0; i < len; i++) body[i] ^= mask[i & 3];
            int type = first & 0x0f;
            if (type == TEXT) return new String(body, StandardCharsets.UTF_8);
            if (type == PING) g.write(frame(PONG, body));
            else if (type != PONG && type != BINARY) return null;
        }
    }

    /** The first message must be the right code. */
    private synchronized boolean join(Guest g, String[] f) {
        if (closed || f.length < 3 || !f[0].equals("join")) return false;
        long t = System.nanoTime() / 1_000_000;
        wrong.values().removeIf(at -> t - at > WRONG_CODE_PAUSE_MS);
        if (wrong.containsKey(g.ip)) return false; // slows down guessing
        if (!f[1].equals(String.format(Locale.ROOT, "%06d", code))) {
            wrong.put(g.ip, t);
            return false;
        }
        if (locked || removed.contains(g.ip) || guests.size() >= MAX_GUESTS) return false;
        g.id = ++lastId;
        g.name = clean(f[2], 40);
        if (g.name.isEmpty()) g.name = "Someone";
        g.queue.offer(text("ok", String.valueOf(DELAY_MS)));
        g.queue.offer(list());
        g.queue.offer(text("now", now));
        for (Line c : chat) g.queue.offer(text("chat", c.who, c.text));
        guests.add(g);
        sendPeople();
        version++;
        return true;
    }

    private static void write(Guest g) {
        try {
            while (true) {
                byte[] frame = g.queue.take();
                g.write(frame);
                if (frame[0] == (byte) (0x80 | CLOSE)) break;
            }
        } catch (IOException | InterruptedException e) {
            // the guest is gone
        }
        shut(g.socket);
    }

    private void listen(Guest g, DataInputStream in) throws IOException {
        long lastLine = 0;
        for (String m; (m = readText(in, g)) != null; ) {
            int tab = m.indexOf('\t');
            String kind = tab < 0 ? m : m.substring(0, tab), rest = tab < 0 ? "" : m.substring(tab + 1);
            if (kind.equals("t")) {
                if (rest.matches("\\d{1,19}")) g.write(text("t", rest, String.valueOf(System.nanoTime() / 1000)));
                continue;
            }
            long t = System.nanoTime() / 1_000_000;
            String line = clean(rest, 200);
            if (t - lastLine < NOTE_EVERY_MS || line.isEmpty()) continue;
            lastLine = t;
            if (kind.equals("say")) {
                addChat(g.name, line);
                listener.onLine(g.name, line);
            } else if (kind.equals("ask") && ask(g.name, line)) {
                listener.onLine(g.name, "asks for " + line);
            }
        }
    }

    private synchronized boolean ask(String who, String line) {
        if (requests.size() >= MAX_REQUESTS) return false;
        requests.add(new Line(++lastId, who, line));
        sendAll(list());
        version++;
        return true;
    }
}
