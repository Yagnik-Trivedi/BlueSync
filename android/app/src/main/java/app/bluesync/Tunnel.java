package app.bluesync;

import com.jcraft.jsch.ChannelExec;
import com.jcraft.jsch.JSch;
import com.jcraft.jsch.JSchException;
import com.jcraft.jsch.Session;

import org.json.JSONException;
import org.json.JSONObject;

import java.io.BufferedReader;
import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.util.function.Consumer;

/**
 * Gives a port of this phone a public https address, through localhost.run (free, no account).
 * The phone connects out over SSH, so it works on mobile data and any Wi-Fi.
 */
final class Tunnel {
    // Its key, compared with the fingerprint on https://localhost.run/docs/security/ on 2026-12-29:
    // SHA256:FV8IMJ4IYjYUTnd6on7PqbRjaZf4c1EhhEBgeUdE94I
    private static final String HOST_KEY = "localhost.run ssh-rsa "
            + "AAAAB3NzaC1yc2EAAAADAQABAAABAQC3lJnhW1oCXuAYV9IBdcJA+Vx7AHL5S/ZQvV2fhceOAPgO2kNQZla6xvUwoE4iw8lYu3zo"
            + "E1KtieCU9yInWOVI6W/wFaT/ETH1tn55T2FVsK/zaxPiHZVJGLPPdEEid0vS2p1JDfc9onZ0pNSHLl1QusIOeMUyZ2bUMMLLgw46"
            + "KOT9S3s/LmxgoJ3PocVUn5rVXz/Dng7Y8jYNe4IFrZOAUsi7hNBa+OYja6ceefpDvNDEJ1BdhbYfGolBdNA7f+FNl0kfaWru4Cbl"
            + "r843wBe2ckO/sNqgeAMXO/qH+SSgQxUXF2AgAw+TGp3yCIyYoOPvOgvcPsQziJLmDbUuQpnH";
    private static final int CONNECT_MS = 15_000, ALIVE_EVERY_MS = 20_000;

    private Session session;
    private boolean closed;

    /** Runs until the connection ends. Not on the main thread. */
    void run(int port, Consumer<String> onLink, Consumer<String> onNotice) throws IOException {
        try {
            JSch ssh = new JSch();
            ssh.setKnownHosts(new ByteArrayInputStream(HOST_KEY.getBytes(StandardCharsets.US_ASCII)));
            Session s = ssh.getSession("nokey", "localhost.run", 22);
            s.setConfig("StrictHostKeyChecking", "yes");
            // What both localhost.run and every Android can do (its newer choices need a library).
            s.setConfig("kex", "diffie-hellman-group14-sha256");
            s.setConfig("server_host_key", "rsa-sha2-512");
            for (String way : new String[] {"c2s", "s2c"}) {
                s.setConfig("cipher." + way, "aes256-ctr");
                s.setConfig("mac." + way, "hmac-sha2-256");
            }
            s.setServerAliveInterval(ALIVE_EVERY_MS);
            synchronized (this) {
                if (closed) return;
                session = s;
            }
            s.connect(CONNECT_MS);
            s.setPortForwardingR(80, "127.0.0.1", port);
            ChannelExec events = (ChannelExec) s.openChannel("exec");
            events.setCommand("--output json");
            BufferedReader in = new BufferedReader(new InputStreamReader(events.getInputStream(), StandardCharsets.UTF_8));
            events.connect(CONNECT_MS);
            for (String line; (line = in.readLine()) != null; ) {
                try {
                    JSONObject e = new JSONObject(line), data = e.getJSONObject("data");
                    String type = e.getString("type");
                    if (type.equals("run.localhost.tunnel.registered")) {
                        // The code is looked up only for such addresses: see room.rs, is_room_address
                        String link = "https://" + data.getString("address");
                        if (link.matches("https://[A-Za-z0-9-]+(\\.app)?\\.lhr\\.life")) onLink.accept(link);
                    } else if (type.equals("run.localhost.tunnel.notice")) {
                        onNotice.accept(data.optString("stage"));
                    }
                } catch (JSONException e) {
                    // a line for people, not an event
                }
            }
        } catch (JSchException e) {
            throw new IOException(e.getMessage(), e);
        } finally {
            close();
        }
    }

    /** Not on the main thread. */
    void close() {
        Session s;
        synchronized (this) {
            closed = true;
            s = session;
        }
        if (s != null) s.disconnect();
    }
}
