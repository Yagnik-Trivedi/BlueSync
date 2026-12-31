package app.bluesync;

import android.Manifest;
import android.animation.ObjectAnimator;
import android.animation.ValueAnimator;
import android.app.Activity;
import android.app.AlertDialog;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.media.projection.MediaProjectionManager;
import android.content.pm.PackageManager;
import android.content.res.ColorStateList;
import android.graphics.Bitmap;
import android.graphics.Typeface;
import android.graphics.drawable.BitmapDrawable;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.provider.Settings;
import android.text.InputFilter;
import android.text.InputType;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.widget.Button;
import android.widget.EditText;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.SeekBar;
import android.widget.Switch;
import android.widget.TextView;

import com.google.zxing.BarcodeFormat;
import com.google.zxing.WriterException;
import com.google.zxing.common.BitMatrix;
import com.google.zxing.qrcode.QRCodeWriter;

import java.util.List;
import java.util.Locale;
import java.util.function.IntConsumer;

/** The only screen: play along with the laptop on top, everything else in sections below. */
public final class MainActivity extends Activity {
    private static final int DELAY_MIN_MS = -200, DELAY_MAX_MS = 300, ASK_CAPTURE = 1, ASK_SOURCE = 2, ASK_ROOM = 3;
    static volatile boolean visible;

    private final Handler handler = new Handler(Looper.getMainLooper());
    private View setup, screen;
    private TextView title, status, delayLabel, chat, pcStatus, sourceStatus;
    private EditText code, host, name, message, pc;
    private Button go, share, source;
    private final View[] bars = new View[5];
    private LinearLayout beat;
    private ObjectAnimator pulse;

    // The online room's section:
    private View roomClosed, roomOpen;
    private TextView roomProblem, roomCode, roomNow, roomLink;
    private ImageView roomQr;
    private Switch roomLock;
    private LinearLayout roomAsked, roomChat, roomGuests;
    private RoomService shownRoom;
    private String shownLink;
    private int shownVersion;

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
        LinearLayout list = column(), top = column(), sheet = column();
        list.addView(top);
        list.addView(sheet, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1));
        top.setPadding(dp(20), dp(16), dp(20), 0);
        sheet.setBackgroundColor(getColor(R.color.paper));
        sheet.setPadding(dp(20), dp(12), dp(20), dp(20));
        ScrollView scroll = new ScrollView(this);
        scroll.setFillViewport(true);
        scroll.addView(list);
        scroll.setOnApplyWindowInsetsListener((v, i) -> { // newer Androids draw below the system bars
            if (Build.VERSION.SDK_INT >= 30) {
                android.graphics.Insets in = i.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
                v.setPadding(in.left, in.top, in.right, in.bottom);
            } else {
                v.setPadding(i.getSystemWindowInsetLeft(), i.getSystemWindowInsetTop(), i.getSystemWindowInsetRight(), i.getSystemWindowInsetBottom());
            }
            return i;
        });
        setContentView(scroll);

        TextView brand = text(top, "BlueSync", 20, R.color.gold);
        brand.setTypeface(Typeface.DEFAULT_BOLD);
        android.graphics.drawable.Drawable logo = getDrawable(R.drawable.ic_bars).mutate();
        logo.setTint(getColor(R.color.gold));
        logo.setBounds(0, 0, dp(28), dp(28));
        brand.setCompoundDrawablesRelative(logo, null, null, null);
        brand.setCompoundDrawablePadding(dp(10));
        brand.setGravity(Gravity.CENTER_VERTICAL);
        brand.setTextColor(0xFFFFFFFF);

        title = heading(top, "", 27, 0xFFFFFFFF);
        status = text(top, "", 16, R.color.mint);
        LinearLayout fields = column();
        top.addView(fields);
        setup = fields;
        code = field(fields, "Room code shown on the laptop", InputType.TYPE_CLASS_NUMBER, 6);
        name = field(fields, "Name of this phone", InputType.TYPE_CLASS_TEXT, 40);
        host = field(fields, "Laptop address (leave empty to find it)", InputType.TYPE_CLASS_PHONE, 15);
        name.setText(prefs(this).getString("name", Build.MODEL));

        TextView volumeLabel = text(top, "Volume " + prefs(this).getInt("volume", 80) + "%", 16, R.color.mint);
        slider(top, "Volume", 100, prefs(this).getInt("volume", 80), v -> {
            prefs(this).edit().putInt("volume", v).apply();
            volumeLabel.setText("Volume " + v + "%");
            Player p = PlayerService.player;
            if (p != null) p.volume = v / 100f;
        });
        delayLabel = text(top, "", 16, R.color.mint);
        slider(top, "Delay", DELAY_MAX_MS - DELAY_MIN_MS, trimMs(this) - DELAY_MIN_MS, v -> {
            int ms = v + DELAY_MIN_MS;
            prefs(this).edit().putInt("trim_ms", ms).apply();
            Player p = PlayerService.player;
            if (p != null) p.trimMs = ms;
        });
        go = button(top, "Start", true, v -> startOrStop());
        go.setTextSize(20);
        go.setMinHeight(dp(64));

        // The logo's bars stand on the line where the sheet begins.
        beat = new LinearLayout(this);
        beat.setGravity(Gravity.CENTER_HORIZONTAL | Gravity.BOTTOM);
        beat.setMinimumHeight(dp(112));
        int[] tall = {38, 68, 96, 68, 38};
        for (int k = 0; k < bars.length; k++) {
            bars[k] = new View(this);
            LinearLayout.LayoutParams at = new LinearLayout.LayoutParams(dp(36), dp(tall[k]));
            at.setMargins(dp(7), 0, dp(7), 0);
            beat.addView(bars[k], at);
        }
        top.addView(beat);
        // Not a level meter: up 4 dp and back in 2.4 s. Follows Android's animation setting.
        pulse = ObjectAnimator.ofFloat(beat, View.TRANSLATION_Y, 0, -dp(4));
        pulse.setDuration(1200);
        pulse.setRepeatMode(ValueAnimator.REVERSE);
        pulse.setRepeatCount(ValueAnimator.INFINITE);

        screen = row(sheet, "The laptop's screen", "Watch it full screen", v -> {
            Player p = PlayerService.player;
            String url = p == null ? null : p.screenUrl();
            if (url != null) startActivity(new Intent(this, ScreenActivity.class).putExtra(ScreenActivity.URL, url));
        });

        LinearLayout notes = section(sheet, "Message everyone", "Pops up on every device");
        chat = text(notes, "", 16, R.color.ink);
        message = field(notes, "Write something", InputType.TYPE_CLASS_TEXT, 200);
        button(notes, "Send", false, v -> send());

        if (Build.VERSION.SDK_INT >= 29) {
            roomSection(section(sheet, "Host an online room", "Anyone, anywhere hears this phone"));

            LinearLayout play = section(sheet, "Play this phone's sound", "On the other devices on this Wi-Fi");
            text(play, "The others join with BlueSync (app or PC receiver, not the browser page). Turn this phone's volume down to avoid an echo. Some apps, like Spotify, do not allow it.", 15, R.color.dim);
            sourceStatus = text(play, "", 17, R.color.ink);
            source = button(play, "", true, v -> capture(PhoneSource.running, PhoneSource.class, ASK_SOURCE));
        }

        LinearLayout far = section(sheet, "My PC, from anywhere", "Control it, or let it control this phone");
        text(far, "Needs Tailscale on both. On the PC: BlueSync, Share screen, switch on access from anywhere; it shows the address.", 15, R.color.dim);
        pc = field(far, "PC address, like 100.101.102.103", InputType.TYPE_CLASS_PHONE, 15);
        pc.setText(prefs(this).getString("pc", ""));
        button(far, "Control the PC", true, v -> {
            String to = pcAddress();
            if (to != null) startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse("http://" + to + ":49404/")));
        });
        share = button(far, "", false, v -> sharePhone());
        pcStatus = text(far, "", 15, R.color.ink);

        LinearLayout help = section(sheet, "How it works", "Short guides");
        guide(help, "Play along with a laptop", R.drawable.guide_theater,
                "Put the laptop and this phone on the same Wi-Fi or hotspot.",
                "On the laptop open Theater and press \"Start\".",
                "Type the room code here. Or scan the QR code and tap \"Open it\" on the page.",
                "Press \"Start\" here and play anything on the laptop.",
                "It also plays with the screen off. Video on the laptop runs 0.25 seconds or more ahead of the sound. The sound is not encrypted, so use a Wi-Fi you trust.");
        if (Build.VERSION.SDK_INT >= 29) {
            guide(help, "Host an online room", R.drawable.guide_room,
                    "Open \"Host an online room\" and press \"Open a room\".",
                    "Press \"Send the link\", or let friends scan the QR code.",
                    "Play anything on this phone.",
                    "Press \"Play\" on a request under \"Up next\".",
                    "Everything the phone plays is sent. Up to 10 guests, sound only, about 6 seconds later. Some apps, like Spotify, do not allow it. Keep the phone unlocked while hosting.");
        }
        guide(help, "My PC, from anywhere", R.drawable.guide_share,
                "Install the free Tailscale on the PC and this phone, with the same account.",
                "On the PC open Share screen and switch on \"Let my paired phones use this PC\".",
                "Type the address it shows here and press \"Control the PC\".",
                "The first time, allow this phone on the PC. Both must show the same number.",
                "The PC must be on, awake and unlocked.");

        row(sheet, "Sound stops with the screen off?", "Exclude BlueSync from battery saving", v -> {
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
        visible = true;
        refresh();
    }

    @Override
    protected void onStop() {
        super.onStop();
        visible = false;
        handler.removeCallbacksAndMessages(null);
        stopPulse();
    }

    private void stopPulse() {
        pulse.cancel();
        beat.setTranslationY(0);
    }

    private void refresh() {
        Player p = PlayerService.player;
        title.setText(p == null ? "Play along with a laptop" : "In time with the laptop");
        for (View b : bars) b.setBackground(standing(getColor(p == null ? R.color.glass : R.color.leaf)));
        boolean moves = p != null && ValueAnimator.areAnimatorsEnabled();
        if (moves && !pulse.isStarted()) pulse.start();
        if (!moves) stopPulse();
        go.setText(p == null ? "Start" : "Stop");
        setup.setVisibility(p == null ? View.VISIBLE : View.GONE);
        screen.setVisibility(p != null && p.screenUrl() != null ? View.VISIBLE : View.GONE);
        String last = PlayerService.lastStatus;
        status.setText(p != null ? p.status() : last.isEmpty() ? "Enter the room code and press Start." : last);
        share.setText(PhoneShare.running ? "Stop sharing this phone" : "Let the PC control this phone");
        pcStatus.setText(PhoneShare.status);
        if (source != null) {
            refreshRoom();
            source.setText(PhoneSource.running ? "Stop" : "Start from this phone");
            sourceStatus.setText(PhoneSource.status());
        }
        delayLabel.setText("Delay " + trimMs(this) + " ms (move it if you hear an echo)");
        synchronized (PlayerService.chat) {
            chat.setText(String.join("\n", PlayerService.chat));
            chat.setVisibility(PlayerService.chat.isEmpty() ? View.GONE : View.VISIBLE);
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
            askCapture(ASK_CAPTURE);
            return;
        }
        new AlertDialog.Builder(this)
                .setTitle("Let the PC tap and type?")
                .setMessage("Switch on \"BlueSync: control from my PC\" in Android's accessibility settings, then come back. "
                        + "If Android says it is a restricted setting: App info of BlueSync, menu, Allow restricted settings.\n\n"
                        + "Without it the PC can only see the screen.")
                .setPositiveButton("Open settings", (d, w) -> startActivity(new Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS)))
                .setNegativeButton("Only show the screen", (d, w) -> askCapture(ASK_CAPTURE))
                .show();
    }

    /** Starts what sends this phone's sound, after Android's questions; or stops it. */
    private void capture(boolean running, Class<?> service, int request) {
        if (running) {
            stopService(new Intent(this, service));
        } else if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(new String[] {Manifest.permission.RECORD_AUDIO}, request);
        } else {
            askCapture(request);
        }
    }

    @Override
    public void onRequestPermissionsResult(int request, String[] names, int[] results) {
        if ((request == ASK_SOURCE || request == ASK_ROOM) && results.length > 0 && results[0] == PackageManager.PERMISSION_GRANTED) {
            askCapture(request);
        }
    }

    @SuppressWarnings("deprecation") // the replacement is in a library
    private void askCapture(int request) {
        startActivityForResult(getSystemService(MediaProjectionManager.class).createScreenCaptureIntent(), request);
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        if (result != RESULT_OK || data == null) return;
        if (request == ASK_SOURCE || request == ASK_ROOM) {
            boolean room = request == ASK_ROOM;
            stopService(new Intent(this, PlayerService.class)); // it cannot also listen
            stopService(new Intent(this, room ? PhoneSource.class : RoomService.class)); // one use of the sound at a time
            startForegroundService(new Intent(this, room ? RoomService.class : PhoneSource.class)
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

    // ---- the online room ----

    private void roomSection(LinearLayout to) {
        LinearLayout closed = column(), open = column();
        roomProblem = text(to, "", 16, R.color.ink);
        to.addView(closed);
        to.addView(open);
        roomClosed = closed;
        roomOpen = open;
        text(closed, "Friends join with a QR code or 6 digits, with only a browser. They hear what this phone plays about "
                + Room.DELAY_MS / 1000 + " seconds later, all together, and can chat and ask for songs. Up to 10 people.\n\n"
                + "Everything this phone plays is sent, not your screen or the microphone. Some apps, like Spotify, do not allow it. "
                + "Keep the phone unlocked: newer Androids close the room when it locks. "
                + "It goes through the free service localhost.run, and uses about 120 MB an hour for each guest.", 15, R.color.dim);
        button(closed, "Open a room", true, v -> capture(false, RoomService.class, ASK_ROOM));

        roomQr = new ImageView(this);
        roomQr.setContentDescription("QR code of the room");
        LinearLayout.LayoutParams at = new LinearLayout.LayoutParams(dp(220), dp(220));
        at.setMargins(0, dp(8), 0, dp(4));
        open.addView(roomQr, at);
        text(open, "Room code", 15, R.color.dim);
        roomCode = heading(open, "", 38, getColor(R.color.ink));
        roomLink = text(open, "", 15, R.color.dim);
        roomLink.setTextIsSelectable(true);
        button(open, "Send the link", true, v -> {
            if (shownLink == null || shownLink.isEmpty()) return;
            Intent send = new Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, shownLink);
            startActivity(Intent.createChooser(send, "Send the link"));
        });
        roomLock = new Switch(this);
        roomLock.setText("Let nobody new in");
        roomLock.setTextSize(16);
        roomLock.setMinHeight(dp(52));
        roomLock.setOnCheckedChangeListener((b, on) -> {
            if (shownRoom != null) shownRoom.room.setLocked(on);
        });
        open.addView(roomLock);

        roomNow = text(open, "", 17, R.color.ink);
        heading(open, "Up next", 20, getColor(R.color.ink));
        roomAsked = column();
        open.addView(roomAsked);
        heading(open, "Chat", 20, getColor(R.color.ink));
        roomChat = column();
        open.addView(roomChat);
        EditText say = field(open, "Message to the room", InputType.TYPE_CLASS_TEXT, 200);
        button(open, "Send", false, v -> {
            if (shownRoom != null) shownRoom.room.say(say.getText().toString());
            say.setText("");
            refresh();
        });
        heading(open, "In the room", 20, getColor(R.color.ink));
        roomGuests = column();
        open.addView(roomGuests);
        button(open, "Close the room", false, v -> capture(true, RoomService.class, ASK_ROOM));
    }

    private void refreshRoom() {
        RoomService s = RoomService.instance;
        if (s != shownRoom) {
            shownRoom = s;
            shownLink = null;
            shownVersion = -1;
            if (s != null) roomLock.setChecked(s.room.locked());
        }
        roomClosed.setVisibility(s == null ? View.VISIBLE : View.GONE);
        roomOpen.setVisibility(s == null ? View.GONE : View.VISIBLE);
        String problem = s == null ? RoomService.lastProblem : s.problem;
        roomProblem.setText(problem);
        roomProblem.setVisibility(problem.isEmpty() ? View.GONE : View.VISIBLE);
        if (s == null) return;

        String digits = String.format(Locale.ROOT, "%06d", s.room.code);
        String link = s.link.isEmpty() ? "" : s.link + "/#" + digits;
        if (!link.equals(shownLink)) {
            shownLink = link;
            roomCode.setText(digits);
            roomLink.setText(link.isEmpty() ? "Getting an address…" : link);
            roomQr.setVisibility(link.isEmpty() ? View.GONE : View.VISIBLE);
            if (!link.isEmpty()) roomQr.setImageDrawable(qr(link));
        }
        int version = s.room.version();
        if (version == shownVersion) return;
        shownVersion = version;

        String now = s.room.now();
        roomNow.setText(now.isEmpty() ? "" : "Playing: " + now);
        roomNow.setVisibility(now.isEmpty() ? View.GONE : View.VISIBLE);
        List<Room.Line> asked = s.room.requests();
        roomAsked.removeAllViews();
        if (asked.isEmpty()) text(roomAsked, "Nothing yet. Guests can ask for a song or send a link.", 15, R.color.dim);
        for (Room.Line r : asked) {
            LinearLayout line = line(roomAsked, r.text, r.who + " asked");
            button(line, "Play", true, v -> {
                String url = s.room.takeRequest(r.id, true);
                refresh();
                try {
                    if (url != null) startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(url)));
                } catch (android.content.ActivityNotFoundException e) {
                    roomProblem.setText("No app on this phone opens that link.");
                }
            });
            cross(line, "Take " + r.text + " off the list", v -> s.room.takeRequest(r.id, false));
        }
        roomChat.removeAllViews();
        for (Room.Line c : s.room.chat()) bubble(roomChat, c.who, c.text);
        List<Room.Guest> guests = s.room.guests();
        roomGuests.removeAllViews();
        if (guests.isEmpty()) text(roomGuests, "Nobody yet.", 15, R.color.dim);
        for (Room.Guest g : guests) cross(line(roomGuests, g.name, null), "Send " + g.name + " out", v -> s.room.remove(g.id));
    }

    private BitmapDrawable qr(String link) {
        try {
            BitMatrix m = new QRCodeWriter().encode(link, BarcodeFormat.QR_CODE, 0, 0); // 1 pixel per square, white edge included
            Bitmap b = Bitmap.createBitmap(m.getWidth(), m.getHeight(), Bitmap.Config.ARGB_8888);
            for (int y = 0; y < m.getHeight(); y++) {
                for (int x = 0; x < m.getWidth(); x++) b.setPixel(x, y, m.get(x, y) ? 0xFF000000 : 0xFFFFFFFF);
            }
            BitmapDrawable d = new BitmapDrawable(getResources(), b);
            d.setFilterBitmap(false); // sharp squares
            return d;
        } catch (WriterException e) {
            return null; // the link is shown as text too
        }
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

    private GradientDrawable block(int color) {
        GradientDrawable d = new GradientDrawable();
        d.setColor(color);
        d.setCornerRadius(dp(12));
        return d;
    }

    /** Round above, flat below. */
    private GradientDrawable standing(int color) {
        GradientDrawable d = block(color);
        float r = dp(12);
        d.setCornerRadii(new float[] {r, r, r, r, 0, 0, 0, 0});
        return d;
    }

    private TextView text(LinearLayout to, String s, int sp, int color) {
        TextView t = new TextView(this);
        t.setText(s);
        t.setTextSize(sp);
        t.setTextColor(getColor(color));
        t.setPadding(0, dp(5), 0, dp(5));
        to.addView(t);
        return t;
    }

    private TextView heading(LinearLayout to, String s, int sp, int color) {
        TextView t = text(to, s, sp, R.color.ink);
        t.setTextColor(color);
        t.setTypeface(Typeface.DEFAULT_BOLD);
        t.setPadding(0, dp(12), 0, dp(2));
        if (Build.VERSION.SDK_INT >= 28) t.setAccessibilityHeading(true);
        return t;
    }

    private EditText field(LinearLayout to, String hint, int type, int max) {
        EditText e = new EditText(this);
        e.setHint(hint);
        e.setInputType(type);
        e.setSingleLine(true);
        e.setMinHeight(dp(52));
        e.setFilters(new InputFilter[] {new InputFilter.LengthFilter(max)});
        e.setTextColor(getColor(R.color.ink));
        e.setHintTextColor(getColor(R.color.dim));
        GradientDrawable d = block(getColor(R.color.field));
        d.setStroke(dp(3) / 2, getColor(R.color.edge));
        e.setBackground(d);
        e.setPadding(dp(14), dp(8), dp(14), dp(8));
        LinearLayout.LayoutParams at = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        at.setMargins(0, dp(5), 0, dp(5));
        to.addView(e, at);
        return e;
    }

    /** `main`: the one thing to do here, in gold. */
    private Button button(LinearLayout to, String s, boolean main, View.OnClickListener l) {
        Button b = new Button(this);
        b.setText(s);
        b.setAllCaps(false);
        b.setTextSize(16);
        b.setTypeface(Typeface.DEFAULT_BOLD);
        b.setTextColor(getColor(main ? R.color.on_gold : R.color.ink));
        GradientDrawable d = block(getColor(main ? R.color.gold : R.color.paper));
        if (!main) d.setStroke(dp(3) / 2, getColor(R.color.edge));
        b.setBackground(new RippleDrawable(ColorStateList.valueOf(0x40808080), d, null));
        b.setStateListAnimator(null);
        b.setMinHeight(dp(52));
        b.setMinimumHeight(dp(52));
        b.setPadding(dp(20), 0, dp(20), 0);
        b.setOnClickListener(l);
        boolean beside = to.getOrientation() == LinearLayout.HORIZONTAL;
        LinearLayout.LayoutParams at = new LinearLayout.LayoutParams(
                beside ? ViewGroup.LayoutParams.WRAP_CONTENT : ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        at.setMargins(0, dp(5), 0, dp(5));
        to.addView(b, at);
        return b;
    }

    /** A text (with a smaller one below) that leaves room for buttons on the right. */
    private LinearLayout line(LinearLayout to, String s, String below) {
        LinearLayout l = new LinearLayout(this), words = column();
        l.setGravity(Gravity.CENTER_VERTICAL);
        l.setMinimumHeight(dp(60));
        text(words, s, 17, R.color.ink).setTypeface(Typeface.DEFAULT_BOLD);
        if (below != null) text(words, below, 15, R.color.dim).setPadding(0, 0, 0, dp(5));
        words.getChildAt(0).setPadding(0, dp(5), dp(8), 0);
        l.addView(words, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1));
        to.addView(l);
        View under = new View(this);
        under.setBackgroundColor(getColor(R.color.line));
        to.addView(under, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(1)));
        return l;
    }

    private void cross(LinearLayout to, String what, View.OnClickListener l) {
        TextView x = text(to, "×", 24, R.color.ink);
        x.setContentDescription(what);
        x.setGravity(Gravity.CENTER);
        x.setMinWidth(dp(48));
        x.setMinHeight(dp(48));
        x.setPadding(0, 0, 0, 0);
        x.setOnClickListener(v -> {
            l.onClick(v);
            refresh();
        });
    }

    /** A line that opens something else. */
    private View row(LinearLayout to, String s, String below, View.OnClickListener l) {
        LinearLayout box = column();
        to.addView(box);
        LinearLayout line = line(box, s, below);
        text(line, "›", 26, R.color.ink).setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        line.setOnClickListener(l);
        return box;
    }

    /** A line that shows and hides what belongs to it. */
    private LinearLayout section(LinearLayout to, String s, String below) {
        LinearLayout box = column(), inside = column();
        to.addView(box);
        LinearLayout line = line(box, s, below);
        TextView sign = text(line, "+", 26, R.color.ink);
        sign.setContentDescription("Closed");
        inside.setPadding(0, dp(8), 0, dp(16));
        inside.setVisibility(View.GONE);
        box.addView(inside);
        line.setOnClickListener(v -> {
            boolean open = inside.getVisibility() == View.GONE;
            inside.setVisibility(open ? View.VISIBLE : View.GONE);
            sign.setText(open ? "–" : "+");
            sign.setContentDescription(open ? "Open" : "Closed");
        });
        return inside;
    }

    /** `texts`: the steps, and last what is good to know. */
    private void guide(LinearLayout to, String title, int picture, String... texts) {
        heading(to, title, 20, getColor(R.color.ink));
        ImageView i = new ImageView(this);
        i.setImageResource(picture);
        i.setBackground(standing(getColor(R.color.pine))); // the drawing stands on its lower edge
        i.setPadding(dp(16), dp(16), dp(16), 0);
        LinearLayout.LayoutParams at = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(136));
        at.setMargins(0, dp(6), 0, dp(6));
        to.addView(i, at);
        for (int k = 0; k < texts.length - 1; k++) text(to, k + 1 + ". " + texts[k], 16, R.color.ink);
        text(to, "Good to know: " + texts[texts.length - 1], 15, R.color.dim).setPadding(0, dp(5), 0, dp(16));
    }

    private void bubble(LinearLayout to, String who, String s) {
        boolean own = who.equals("Host");
        TextView t = text(to, own ? s : who + ": " + s, 16, R.color.ink);
        t.setBackground(block(getColor(own ? R.color.soft : R.color.field)));
        t.setPadding(dp(14), dp(8), dp(14), dp(8));
        LinearLayout.LayoutParams at = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.WRAP_CONTENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        at.setMargins(own ? dp(48) : 0, dp(4), own ? 0 : dp(48), dp(4));
        at.gravity = own ? Gravity.END : Gravity.START;
        t.setLayoutParams(at);
    }

    private void slider(LinearLayout to, String label, int max, int value, IntConsumer changed) {
        SeekBar s = new SeekBar(this);
        s.setMax(max);
        s.setProgress(value);
        s.setContentDescription(label);
        ColorStateList gold = ColorStateList.valueOf(getColor(R.color.gold));
        s.setProgressTintList(gold);
        s.setThumbTintList(gold);
        s.setProgressBackgroundTintList(ColorStateList.valueOf(getColor(R.color.mint)));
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
        to.addView(s, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(48)));
    }
}
