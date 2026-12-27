package app.bluesync;

import android.Manifest;
import android.app.Activity;
import android.app.AlertDialog;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.media.projection.MediaProjectionManager;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.provider.Settings;
import android.text.InputFilter;
import android.text.InputType;
import android.view.View;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.SeekBar;
import android.widget.TextView;

import java.util.function.IntConsumer;

/** The only screen: join with a room code, volume, delay, messages. */
public final class MainActivity extends Activity {
    private static final int DELAY_MIN_MS = -200, DELAY_MAX_MS = 300, ASK_CAPTURE = 1, ASK_SOURCE = 2;

    private final Handler handler = new Handler(Looper.getMainLooper());
    private LinearLayout list;
    private View setup, screen;
    private TextView status, delayLabel, chat, pcStatus, sourceStatus;
    private EditText code, host, name, message, pc;
    private Button go, share, source;

    private static SharedPreferences prefs(Context c) {
        return c.getSharedPreferences("bluesync", MODE_PRIVATE);
    }

    static float volume(Context c) {
        return prefs(c).getInt("volume", 80) / 100f;
    }

    static int trimMs(Context c) {
        return prefs(c).getInt("trim_ms", 0);
    }

    @Override
    protected void onCreate(Bundle b) {
        super.onCreate(b);
        list = column();
        int pad = dp(20);
        list.setPadding(pad, pad, pad, pad);
        ScrollView scroll = new ScrollView(this);
        scroll.setFitsSystemWindows(true);
        scroll.addView(list);
        setContentView(scroll);

        text(list, "BlueSync", 26);
        status = text(list, "", 17);

        LinearLayout fields = column();
        list.addView(fields);
        setup = fields;
        code = field(fields, "Room code shown on the laptop", InputType.TYPE_CLASS_NUMBER, 6);
        name = field(fields, "Name of this phone", InputType.TYPE_CLASS_TEXT, 40);
        host = field(fields, "Laptop address (leave empty to find it)", InputType.TYPE_CLASS_PHONE, 15);
        name.setText(prefs(this).getString("name", Build.MODEL));
        go = button(list, "Start", v -> startOrStop());

        screen = button(list, "See the laptop's screen", v -> {
            Player p = PlayerService.player;
            String url = p == null ? null : p.screenUrl();
            if (url != null) startActivity(new Intent(this, ScreenActivity.class).putExtra(ScreenActivity.URL, url));
        });

        text(list, "Volume", 14);
        slider(list, "Volume", 100, prefs(this).getInt("volume", 80), v -> {
            prefs(this).edit().putInt("volume", v).apply();
            Player p = PlayerService.player;
            if (p != null) p.volume = v / 100f;
        });
        delayLabel = text(list, "", 14);
        slider(list, "Delay", DELAY_MAX_MS - DELAY_MIN_MS, trimMs(this) - DELAY_MIN_MS, v -> {
            int ms = v + DELAY_MIN_MS;
            prefs(this).edit().putInt("trim_ms", ms).apply();
            Player p = PlayerService.player;
            if (p != null) p.trimMs = ms;
        });

        message = field(list, "Message to everyone", InputType.TYPE_CLASS_TEXT, 200);
        button(list, "Send", v -> send());
        chat = text(list, "", 16);

        if (Build.VERSION.SDK_INT >= 29) {
            text(list, "Play this phone's sound on the others", 20);
            text(list, "The others join with BlueSync (app or PC receiver, not the browser page). Turn this phone's volume down to avoid an echo. Some apps, like Spotify, do not allow it.", 14);
            source = button(list, "", v -> playFromPhone());
            sourceStatus = text(list, "", 17);
        }

        text(list, "My PC, from anywhere", 20);
        text(list, "Needs Tailscale on both. On the PC: BlueSync, Share screen, switch on access from anywhere; it shows the address.", 14);
        pc = field(list, "PC address, like 100.101.102.103", InputType.TYPE_CLASS_PHONE, 15);
        pc.setText(prefs(this).getString("pc", ""));
        button(list, "Control the PC", v -> {
            String to = pcAddress();
            if (to != null) startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse("http://" + to + ":49404/")));
        });
        share = button(list, "", v -> sharePhone());
        pcStatus = text(list, "", 14);

        text(list, "If the sound stops with the screen off, exclude BlueSync from battery saving:", 14);
        button(list, "Battery settings", v -> {
            try {
                startActivity(new Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS));
            } catch (android.content.ActivityNotFoundException e) {
                startActivity(new Intent(Settings.ACTION_SETTINGS));
            }
        });
        onNewIntent(getIntent());
    }

    @Override
    protected void onNewIntent(Intent i) {
        super.onNewIntent(i);
        Uri u = i.getData(); // from the "Open it" link on the phone page
        if (u == null || !"bluesync".equals(u.getScheme()) || !u.isHierarchical()) return;
        String h = u.getQueryParameter("host"), c = u.getQueryParameter("code");
        host.setText(h == null ? "" : h);
        code.setText(c == null ? "" : c);
    }

    @Override
    protected void onStart() {
        super.onStart();
        refresh();
    }

    @Override
    protected void onStop() {
        super.onStop();
        handler.removeCallbacksAndMessages(null);
    }

    private void refresh() {
        Player p = PlayerService.player;
        go.setText(p == null ? "Start" : "Stop");
        setup.setVisibility(p == null ? View.VISIBLE : View.GONE);
        screen.setVisibility(p != null && p.screenUrl() != null ? View.VISIBLE : View.GONE);
        String last = PlayerService.lastStatus;
        status.setText(p != null ? p.status() : last.isEmpty() ? "Enter the room code and press Start." : last);
        share.setText(PhoneShare.running ? "Stop sharing this phone" : "Let the PC control this phone");
        pcStatus.setText(PhoneShare.status);
        if (source != null) {
            source.setText(PhoneSource.running ? "Stop" : "Start from this phone");
            sourceStatus.setText(PhoneSource.status());
        }
        delayLabel.setText("Delay " + trimMs(this) + " ms (move it if you hear an echo)");
        synchronized (PlayerService.chat) {
            chat.setText(String.join("\n", PlayerService.chat));
        }
        handler.removeCallbacksAndMessages(null);
        handler.postDelayed(this::refresh, 500);
    }

    private void startOrStop() {
        Intent i = new Intent(this, PlayerService.class);
        if (PlayerService.player != null) {
            PlayerService.lastStatus = "";
            stopService(i);
            refresh();
            return;
        }
        String c = code.getText().toString().trim();
        if (c.length() != 6) {
            code.setError("6 digits, shown on the laptop");
            code.requestFocus();
            return;
        }
        String n = name.getText().toString().trim();
        prefs(this).edit().putString("name", n).apply();
        if (Build.VERSION.SDK_INT >= 33) {
            requestPermissions(new String[] {Manifest.permission.POST_NOTIFICATIONS}, 0); // for message pop-ups
        }
        PlayerService.lastStatus = "";
        i.putExtra(PlayerService.HOST, host.getText().toString().trim());
        i.putExtra(PlayerService.CODE, Integer.parseInt(c));
        i.putExtra(PlayerService.NAME, n.isEmpty() ? Build.MODEL : n);
        startForegroundService(i);
    }

    /** The address typed in, or null (and says so) if it is not a Tailscale one. */
    private String pcAddress() {
        String to = pc.getText().toString().trim();
        if (!to.matches("100(\\.\\d{1,3}){3}")) { // never send the screen outside the encrypted network
            pc.setError("The address BlueSync shows on the PC; it starts with 100.");
            pc.requestFocus();
            return null;
        }
        prefs(this).edit().putString("pc", to).apply();
        return to;
    }

    private void sharePhone() {
        if (PhoneShare.running) {
            stopService(new Intent(this, PhoneShare.class));
            return;
        }
        if (pcAddress() == null) return;
        if (Touch.instance != null) {
            askCapture();
            return;
        }
        new AlertDialog.Builder(this)
                .setTitle("Let the PC tap and type?")
                .setMessage("Switch on \"BlueSync: control from my PC\" in Android's accessibility settings, then come back. "
                        + "If Android says it is a restricted setting: App info of BlueSync, menu, Allow restricted settings.\n\n"
                        + "Without it the PC can only see the screen.")
                .setPositiveButton("Open settings", (d, w) -> startActivity(new Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS)))
                .setNegativeButton("Only show the screen", (d, w) -> askCapture())
                .show();
    }

    private void playFromPhone() {
        if (PhoneSource.running) {
            stopService(new Intent(this, PhoneSource.class));
        } else if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(new String[] {Manifest.permission.RECORD_AUDIO}, ASK_SOURCE);
        } else {
            askCapture(ASK_SOURCE);
        }
    }

    @Override
    public void onRequestPermissionsResult(int request, String[] names, int[] results) {
        if (request == ASK_SOURCE && results.length > 0 && results[0] == PackageManager.PERMISSION_GRANTED) {
            askCapture(ASK_SOURCE);
        }
    }

    private void askCapture() {
        askCapture(ASK_CAPTURE);
    }

    @SuppressWarnings("deprecation") // the replacement is in a library
    private void askCapture(int request) {
        startActivityForResult(getSystemService(MediaProjectionManager.class).createScreenCaptureIntent(), request);
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        if (result != RESULT_OK || data == null) return;
        if (request == ASK_SOURCE) {
            stopService(new Intent(this, PlayerService.class)); // it cannot also listen
            startForegroundService(new Intent(this, PhoneSource.class)
                    .putExtra(PhoneShare.RESULT, result)
                    .putExtra(PhoneShare.DATA, data));
            return;
        }
        if (request != ASK_CAPTURE) return;
        String n = name.getText().toString().trim();
        startForegroundService(new Intent(this, PhoneShare.class)
                .putExtra(PhoneShare.HOST, prefs(this).getString("pc", ""))
                .putExtra(PhoneShare.NAME, n.isEmpty() ? Build.MODEL : n)
                .putExtra(PhoneShare.RESULT, result)
                .putExtra(PhoneShare.DATA, data));
    }

    private void send() {
        String t = message.getText().toString().trim();
        Player p = PlayerService.player;
        if (t.isEmpty()) return;
        PhoneSource s = PhoneSource.instance;
        if (s != null) {
            message.setText("");
            new Thread(() -> s.say(Build.MODEL, t)).start();
            return;
        }
        if (p == null) {
            message.setError("Press Start first");
            return;
        }
        message.setText("");
        new Thread(() -> p.sendNote(t)).start(); // no network on the main thread
    }

    // ---- small view helpers ----

    private int dp(int v) {
        return Math.round(v * getResources().getDisplayMetrics().density);
    }

    private LinearLayout column() {
        LinearLayout l = new LinearLayout(this);
        l.setOrientation(LinearLayout.VERTICAL);
        return l;
    }

    private TextView text(LinearLayout to, String s, int sp) {
        TextView t = new TextView(this);
        t.setText(s);
        t.setTextSize(sp);
        t.setPadding(0, dp(12), 0, dp(4));
        to.addView(t);
        return t;
    }

    private EditText field(LinearLayout to, String hint, int type, int max) {
        EditText e = new EditText(this);
        e.setHint(hint);
        e.setInputType(type);
        e.setSingleLine(true);
        e.setMinHeight(dp(48));
        e.setFilters(new InputFilter[] {new InputFilter.LengthFilter(max)});
        to.addView(e);
        return e;
    }

    private Button button(LinearLayout to, String s, View.OnClickListener l) {
        Button b = new Button(this);
        b.setText(s);
        b.setAllCaps(false);
        b.setOnClickListener(l);
        to.addView(b);
        return b;
    }

    private void slider(LinearLayout to, String label, int max, int value, IntConsumer changed) {
        SeekBar s = new SeekBar(this);
        s.setMax(max);
        s.setProgress(value);
        s.setContentDescription(label);
        s.setMinimumHeight(dp(48));
        s.setOnSeekBarChangeListener(new SeekBar.OnSeekBarChangeListener() {
            @Override
            public void onProgressChanged(SeekBar b, int v, boolean user) {
                if (user) changed.accept(v);
            }

            @Override
            public void onStartTrackingTouch(SeekBar b) {}

            @Override
            public void onStopTrackingTouch(SeekBar b) {}
        });
        to.addView(s);
    }
}
