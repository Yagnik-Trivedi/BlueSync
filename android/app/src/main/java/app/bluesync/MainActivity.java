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
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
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
import android.provider.MediaStore;
import android.view.Gravity;
import android.view.MotionEvent;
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

/** All pages of the app; one is visible at a time, below the title bar. */
public final class MainActivity extends Activity {
    private static final int HOME = 0, JOIN = 1, PLAY = 2, MESSAGE = 3, HOST = 4, SOUND = 5, PC = 6, GUIDES = 7;
    private static final String[] TITLES = {"BlueSync", "Play along", "Playing along", "Message everyone",
            "Host an online room", "Play this phone's sound", "My PC from anywhere", "Short guides"};
    private static final int DELAY_MIN_MS = -200, DELAY_MAX_MS = 300, ASK_CAPTURE = 1, ASK_SOURCE = 2, ASK_ROOM = 3;
    static volatile boolean visible;

    private final Handler handler = new Handler(Looper.getMainLooper());
    private final LinearLayout[] pages = new LinearLayout[TITLES.length];
    private final View[] standing = new View[5];
    private int page;
    private ScrollView scroll;
    private View logo, back, screen;
    private TextView title, joinNote, status, percent, delay, chat, pcStatus, sourceStatus;
    private EditText code, host, name, message, pc;
    private Button join, share, source;
    private VolumeBar volume;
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
        LinearLayout all = column(), top = new LinearLayout(this), list = column();
        top.setGravity(Gravity.CENTER_VERTICAL);
        top.setMinimumHeight(dp(60));
        top.setPadding(dp(4), 0, dp(12), 0);
        logo = sign(top, R.drawable.ic_bars, R.color.gold, 0);
        back = sign(top, R.drawable.ic_back, R.color.white, 0);
        back.setContentDescription("Back");
        back.setOnClickListener(v -> onBackPressed());
        title = heading(top, "", 20, R.color.white);
        all.addView(top);
        scroll = new ScrollView(this);
        scroll.setFillViewport(true);
        scroll.setBackgroundColor(getColor(R.color.paper));
        scroll.addView(list);
        all.addView(scroll, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, 0, 1));
        all.setOnApplyWindowInsetsListener((v, i) -> { // newer Androids draw below the system bars
            if (Build.VERSION.SDK_INT >= 30) {
                android.graphics.Insets in = i.getInsets(WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout() | WindowInsets.Type.ime());
                v.setPadding(in.left, in.top, in.right, in.bottom);
            } else {
                v.setPadding(i.getSystemWindowInsetLeft(), i.getSystemWindowInsetTop(), i.getSystemWindowInsetRight(), i.getSystemWindowInsetBottom());
            }
            return i;
        });
        setContentView(all);
        for (int k = 0; k < pages.length; k++) {
            pages[k] = column();
            list.addView(pages[k]);
        }
        homePage();
        joinPage();
        playPage();

        LinearLayout notes = below(pages[MESSAGE]);
        chat = text(notes, "", 16, R.color.ink);
        message = field(notes, "Message everyone", "Dinner is ready", InputType.TYPE_CLASS_TEXT, 200);
        button(notes, "Send to all phones", true, v -> send());
        text(notes, "It pops up on every device that plays along.", 14, R.color.dim);

        if (Build.VERSION.SDK_INT >= 29) {
            picture(pages[HOST], R.drawable.guide_room);
            roomSection(below(pages[HOST]));
            soundPage();
        }
        pcPage();
        guidesPage();
        if (PlayerService.player != null) page = PLAY;
        onNewIntent(getIntent());
        show(b == null ? page : b.getInt("page"));
    }

    private void show(int to) {
        page = to;
        for (int k = 0; k < pages.length; k++) pages[k].setVisibility(k == to ? View.VISIBLE : View.GONE);
        logo.setVisibility(to == HOME ? View.VISIBLE : View.GONE);
        back.setVisibility(to == HOME ? View.GONE : View.VISIBLE);
        title.setText(TITLES[to]);
        scroll.scrollTo(0, 0);
        refresh();
    }

    @Override
    protected void onSaveInstanceState(Bundle b) {
        super.onSaveInstanceState(b);
        b.putInt("page", page);
    }

    @Override
    @SuppressWarnings("deprecation") // the manifest asks for it: the new way needs Android 13
    public void onBackPressed() {
        if (page == HOME) super.onBackPressed();
        else show(page == MESSAGE && PlayerService.player != null ? PLAY : HOME);
    }

    private void homePage() {
        picture(pages[HOME], R.drawable.guide_theater);
        LinearLayout to = below(pages[HOME]);
        join = big(to, "", v -> show(PlayerService.player == null ? JOIN : PLAY));
        text(to, "Same Wi-Fi or hotspot. Also plays with the screen off.", 14, R.color.dim).setGravity(Gravity.CENTER);
        item(to, R.drawable.ic_message, "Message everyone", "Write to all phones that play along.", v -> show(MESSAGE));
        if (Build.VERSION.SDK_INT >= 29) {
            item(to, R.drawable.ic_room, "Host an online room", "Friends anywhere hear this phone.", v -> show(HOST));
            item(to, R.drawable.ic_phone, "Play this phone's sound", "Your other devices play what this phone plays.", v -> show(SOUND));
        }
        item(to, R.drawable.ic_pc, "My PC from anywhere", "Control it, or let it control this phone.", v -> show(PC));
        item(to, R.drawable.ic_guide, "Short guides", "How each thing works, with pictures.", v -> show(GUIDES));
    }

    private void joinPage() {
        picture(pages[JOIN], R.drawable.guide_theater);
        LinearLayout to = below(pages[JOIN]);
        joinNote = text(to, "", 16, R.color.bad);
        joinNote.setTypeface(Typeface.DEFAULT_BOLD);
        joinNote.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        text(to, "Point the camera at the QR code on the laptop, open the link, and tap \"Open it\" there.", 16, R.color.ink);
        button(to, "Open the camera", false, v -> {
            try {
                startActivity(new Intent(MediaStore.INTENT_ACTION_STILL_IMAGE_CAMERA));
            } catch (android.content.ActivityNotFoundException e) {
                joinNote.setText("There is no camera app. Type the code below.");
            }
        });
        heading(to, "No camera? Type it", 20, R.color.ink);
        code = field(to, "Room code", "6 digits, shown on the laptop", InputType.TYPE_CLASS_NUMBER, 6);
        host = field(to, "Address on the laptop", "Leave empty to find it", InputType.TYPE_CLASS_PHONE, 15);
        name = field(to, "Name of this phone", "Shown to the others", InputType.TYPE_CLASS_TEXT, 40);
        name.setText(prefs(this).getString("name", Build.MODEL));
        big(to, "Start", v -> startOrStop());
        text(to, "Not encrypted. Use a Wi-Fi you trust.", 14, R.color.dim);
    }

    private void playPage() {
        LinearLayout stage = new LinearLayout(this), words = column();
        stage.setBackgroundColor(getColor(R.color.pine));
        stage.setPadding(dp(20), dp(14), dp(20), 0);
        stage.setMinimumHeight(dp(330));
        status = text(words, "", 17, R.color.white);
        status.setTypeface(Typeface.DEFAULT_BOLD);
        status.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        percent = text(words, "", 42, R.color.white);
        percent.setTypeface(Typeface.DEFAULT_BOLD);
        text(words, "Volume. Slide the bar.", 14, R.color.mint);
        stage.addView(words, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1));
        volume = new VolumeBar(this);
        stage.addView(volume, new LinearLayout.LayoutParams(dp(112), dp(316)));
        pages[PLAY].addView(stage);
        // Not a level meter: up 4 dp and back in 2.4 s. Follows Android's animation setting.
        pulse = ObjectAnimator.ofFloat(volume, View.TRANSLATION_Y, 0, -dp(4));
        pulse.setDuration(1200);
        pulse.setRepeatMode(ValueAnimator.REVERSE);
        pulse.setRepeatCount(ValueAnimator.INFINITE);

        LinearLayout to = below(pages[PLAY]), row = new LinearLayout(this), about = column();
        row.setGravity(Gravity.CENTER_VERTICAL);
        text(about, "Delay", 16, R.color.ink).setTypeface(Typeface.DEFAULT_BOLD);
        text(about, "Hear an echo? Press \u2212 or +.", 14, R.color.dim);
        row.addView(about, new LinearLayout.LayoutParams(0, ViewGroup.LayoutParams.WRAP_CONTENT, 1));
        button(row, "\u2212", false, v -> nudge(-10)).setContentDescription("Less delay");
        delay = text(row, "", 16, R.color.ink);
        delay.setMinWidth(dp(76));
        delay.setGravity(Gravity.CENTER);
        delay.setTypeface(Typeface.DEFAULT_BOLD);
        button(row, "+", false, v -> nudge(10)).setContentDescription("More delay");
        to.addView(row);
        screen = button(to, "Show the laptop's screen", false, v -> {
            Player p = PlayerService.player;
            String url = p == null ? null : p.screenUrl();
            if (url != null) startActivity(new Intent(this, ScreenActivity.class).putExtra(ScreenActivity.URL, url));
        });
        button(to, "Message everyone", false, v -> show(MESSAGE));
        big(to, "Stop", v -> startOrStop());
        text(to, "You can switch the screen off. The sound goes on.", 14, R.color.dim).setGravity(Gravity.CENTER);
        item(to, 0, "Does the sound stop then?", "Exclude BlueSync from battery saving.", v -> {
            try {
                startActivity(new Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS));
            } catch (android.content.ActivityNotFoundException e) {
                startActivity(new Intent(Settings.ACTION_SETTINGS));
            }
        });
    }

    private void nudge(int by) {
        int ms = Math.max(DELAY_MIN_MS, Math.min(DELAY_MAX_MS, trimMs(this) + by));
        prefs(this).edit().putInt("trim_ms", ms).apply();
        Player p = PlayerService.player;
        if (p != null) p.trimMs = ms;
        refresh();
    }

    private void soundPage() {
        LinearLayout row = new LinearLayout(this);
        row.setBackgroundColor(getColor(R.color.pine));
        row.setGravity(Gravity.CENTER_HORIZONTAL | Gravity.BOTTOM);
        row.setMinimumHeight(dp(150));
        int[] tall = {38, 68, 96, 68, 38};
        for (int k = 0; k < standing.length; k++) {
            standing[k] = new View(this);
            LinearLayout.LayoutParams at = new LinearLayout.LayoutParams(dp(36), dp(tall[k]));
            at.setMargins(dp(7), 0, dp(7), 0);
            row.addView(standing[k], at);
        }
        pages[SOUND].addView(row);
        LinearLayout to = below(pages[SOUND]);
        text(to, "Your other devices on this Wi-Fi play what this phone plays, all in one beat.", 16, R.color.ink);
        sourceStatus = text(to, "", 17, R.color.ink);
        sourceStatus.setTypeface(Typeface.DEFAULT_BOLD);
        notes(to, null, "They join with the BlueSync app or the PC receiver, not with the browser page.",
                "Everything the phone plays is sent. Some apps, like Spotify, do not allow it.",
                "Turn this phone's volume down to avoid an echo.");
        source = big(to, "", v -> capture(PhoneSource.running, PhoneSource.class, ASK_SOURCE));
    }

    private void pcPage() {
        picture(pages[PC], R.drawable.guide_share);
        LinearLayout to = below(pages[PC]);
        text(to, "See and control your own PC. The first time, the PC asks its owner.", 16, R.color.ink);
        pc = field(to, "Address of the PC", "Like 100.101.102.103", InputType.TYPE_CLASS_PHONE, 15);
        pc.setText(prefs(this).getString("pc", ""));
        big(to, "Connect", v -> {
            String at = pcAddress();
            if (at != null) startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse("http://" + at + ":49404/")));
        });
        notes(to, null, "You need the free Tailscale on both devices.",
                "On the PC, open Share screen and switch on \"Let my paired phones use this PC\". It shows the address.");
        heading(to, "The other way round", 20, R.color.ink);
        share = button(to, "", false, v -> sharePhone());
        pcStatus = text(to, "", 15, R.color.ink);
    }

    private void guidesPage() {
        LinearLayout to = below(pages[GUIDES]);
        guide(to, "Play along with a laptop", R.drawable.guide_theater,
                "Put the laptop and this phone on the same Wi-Fi or hotspot.",
                "On the laptop open Theater and press \"Start\".",
                "Scan the QR code and tap \"Open it\" on the page. Or type the room code here.",
                "Press \"Start\" here and play anything on the laptop.",
                "It also plays with the screen off. Video on the laptop runs 0.25 s or more ahead of the sound.");
        if (Build.VERSION.SDK_INT >= 29) {
            guide(to, "Host an online room", R.drawable.guide_room,
                    "Press \"Open a room\".",
                    "Press \"Share the link\", or let friends scan the QR code.",
                    "Guests hear it about 6 s later.",
                    "Press \"Play\" on a request under \"Up next\".",
                    "Up to 10 guests, sound only. Keep the phone unlocked.");
        }
        guide(to, "Stop an echo", 0,
                "Press \u2212 or + next to \"Delay\" until the phone and the laptop sound like one.",
                "For the best result use the phone's own speaker, not Bluetooth.");
        guide(to, "My PC from anywhere", R.drawable.guide_share,
                "Install the free Tailscale on the PC and this phone, with the same account.",
                "On the PC open Share screen and switch on \"Let my paired phones use this PC\".",
                "Type the address it shows here and press \"Connect\".",
                "The first time, allow this phone on the PC. Both must show the same number.",
                "The PC must be on, awake and unlocked.");
    }

    @Override
    protected void onNewIntent(Intent i) {
        super.onNewIntent(i);
        Uri u = i.getData(); // from the "Open it" link on the phone page
        if (u == null || !"bluesync".equals(u.getScheme()) || !u.isHierarchical()) return;
        String h = u.getQueryParameter("host"), c = u.getQueryParameter("code");
        host.setText(h == null ? "" : h);
        code.setText(c == null ? "" : c);
        PlayerService.lastStatus = ""; // what went wrong belongs to the old code
        show(JOIN);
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
        volume.setTranslationY(0);
    }

    private void refresh() {
        Player p = PlayerService.player;
        if (p == null && page == PLAY) { // it could not go on, for example because of a wrong code
            show(PlayerService.lastStatus.isEmpty() ? HOME : JOIN);
            return;
        }
        if (p != null && page == JOIN) {
            show(PLAY);
            return;
        }
        String how = p == null ? "" : p.status();
        boolean plays = how.startsWith("Playing");
        join.setText(p == null ? "Play along with a laptop" : "Playing along. See it");
        joinNote.setText(PlayerService.lastStatus);
        joinNote.setVisibility(PlayerService.lastStatus.isEmpty() ? View.GONE : View.VISIBLE);
        status.setText(plays ? "Playing in step" : how);
        percent.setText(volume.getProgress() + " %");
        volume.lit(plays);
        boolean moves = plays && page == PLAY && ValueAnimator.areAnimatorsEnabled();
        if (moves && !pulse.isStarted()) pulse.start();
        if (!moves) stopPulse();
        screen.setVisibility(p != null && p.screenUrl() != null ? View.VISIBLE : View.GONE);
        delay.setText(trimMs(this) + " ms");
        share.setText(PhoneShare.running ? "Stop sharing this phone" : "Let the PC control this phone");
        pcStatus.setText(PhoneShare.status);
        pcStatus.setVisibility(PhoneShare.status.isEmpty() ? View.GONE : View.VISIBLE);
        if (source != null) {
            refreshRoom();
            source.setText(PhoneSource.running ? "Stop" : "Start");
            sourceStatus.setText(PhoneSource.status());
            for (View b : standing) b.setBackground(standing(getColor(PhoneSource.running ? R.color.leaf : R.color.glass)));
        }
        synchronized (PlayerService.chat) {
            chat.setText(PlayerService.chat.isEmpty() ? "No messages yet." : String.join("\n", PlayerService.chat));
        }
        handler.removeCallbacksAndMessages(null);
        if (visible) handler.postDelayed(this::refresh, 500);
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
            message.setError("First play along with a laptop");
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
        text(closed, "Friends open a link and hear what this phone plays. Up to 10 guests, sound only, about "
                + Room.DELAY_MS / 1000 + " s later. They can chat and ask for songs.", 16, R.color.ink);
        notes(closed, "Before you open it", "Everything the phone plays is sent, not your screen or the microphone.",
                "Some apps, like Spotify, do not allow it. Then guests hear nothing from that app.",
                "Keep the phone unlocked while hosting.",
                "It goes through the free service localhost.run, about 120 MB an hour for each guest.");
        big(closed, "Open a room", v -> capture(false, RoomService.class, ASK_ROOM));

        roomQr = new ImageView(this);
        roomQr.setContentDescription("QR code of the room");
        LinearLayout.LayoutParams at = new LinearLayout.LayoutParams(dp(220), dp(220));
        at.setMargins(0, dp(8), 0, dp(4));
        open.addView(roomQr, at);
        text(open, "Room code", 15, R.color.dim);
        roomCode = heading(open, "", 38, R.color.ink);
        roomLink = text(open, "", 15, R.color.dim);
        roomLink.setTextIsSelectable(true);
        button(open, "Share the link", true, v -> {
            if (shownLink == null || shownLink.isEmpty()) return;
            Intent send = new Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, shownLink);
            startActivity(Intent.createChooser(send, "Share the link"));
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
        heading(open, "Up next", 20, R.color.ink);
        roomAsked = column();
        open.addView(roomAsked);
        heading(open, "Chat", 20, R.color.ink);
        roomChat = column();
        open.addView(roomChat);
        EditText say = field(open, "Message", "Write to the room", InputType.TYPE_CLASS_TEXT, 200);
        button(open, "Send", false, v -> {
            if (shownRoom != null) shownRoom.room.say(say.getText().toString());
            say.setText("");
            refresh();
        });
        heading(open, "In the room", 20, R.color.ink);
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
        roomNow.setText("Playing now: " + now);
        roomNow.setVisibility(now.isEmpty() ? View.GONE : View.VISIBLE);
        List<Room.Line> asked = s.room.requests();
        roomAsked.removeAllViews();
        if (asked.isEmpty()) text(roomAsked, "No requests yet. Guests can ask for a song.", 15, R.color.dim);
        for (Room.Line r : asked) {
            LinearLayout line = line(roomAsked, r.text, r.who + " asked");
            button(line, "Play", false, v -> {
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
        TextView t = text(to, s, sp, color);
        t.setTypeface(Typeface.DEFAULT_BOLD);
        t.setPadding(0, dp(12), 0, dp(2));
        if (Build.VERSION.SDK_INT >= 28) t.setAccessibilityHeading(true);
        return t;
    }

    private EditText field(LinearLayout to, String label, String hint, int type, int max) {
        TextView above = text(to, label, 15, R.color.ink);
        above.setTypeface(Typeface.DEFAULT_BOLD);
        above.setPadding(0, dp(8), 0, 0);
        EditText e = new EditText(this);
        e.setId(View.generateViewId());
        above.setLabelFor(e.getId());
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

    private Button big(LinearLayout to, String s, View.OnClickListener l) {
        Button b = button(to, s, true, l);
        b.setTextSize(19);
        b.setMinHeight(dp(60));
        return b;
    }

    private ImageView sign(LinearLayout to, int drawing, int color, int right) {
        ImageView i = new ImageView(this);
        i.setImageResource(drawing);
        i.setImageTintList(ColorStateList.valueOf(getColor(color)));
        i.setPadding(dp(12), dp(12), dp(12), dp(12));
        LinearLayout.LayoutParams at = new LinearLayout.LayoutParams(dp(48), dp(48));
        at.setMarginEnd(right);
        to.addView(i, at);
        return i;
    }

    /** The drawing stands on the line where the words begin. */
    private void picture(LinearLayout to, int drawing) {
        ImageView i = new ImageView(this);
        i.setImageResource(drawing);
        i.setBackgroundColor(getColor(R.color.pine));
        i.setPadding(dp(20), dp(8), dp(20), 0);
        i.setScaleType(ImageView.ScaleType.FIT_END);
        i.setAdjustViewBounds(false);
        to.addView(i, new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, dp(160)));
    }

    private LinearLayout below(LinearLayout page) {
        LinearLayout l = column();
        l.setPadding(dp(20), dp(14), dp(20), dp(20));
        page.addView(l);
        return l;
    }

    /** A line that opens something else. */
    private void item(LinearLayout to, int drawing, String s, String below, View.OnClickListener l) {
        LinearLayout line = line(to, s, below);
        if (drawing != 0) {
            sign(line, drawing, R.color.ink, dp(6));
            View i = line.getChildAt(1);
            line.removeView(i);
            line.addView(i, 0);
        }
        text(line, "›", 26, R.color.ink).setImportantForAccessibility(View.IMPORTANT_FOR_ACCESSIBILITY_NO);
        line.setOnClickListener(l);
    }

    /** What is good to know, in a soft box. */
    private void notes(LinearLayout to, String head, String... texts) {
        LinearLayout box = column();
        box.setBackground(block(getColor(R.color.soft)));
        box.setPadding(dp(16), dp(10), dp(16), dp(10));
        if (head != null) text(box, head, 16, R.color.ink).setTypeface(Typeface.DEFAULT_BOLD);
        for (String t : texts) text(box, t, 15, R.color.ink);
        LinearLayout.LayoutParams at = new LinearLayout.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT);
        at.setMargins(0, dp(8), 0, dp(8));
        to.addView(box, at);
    }

    /** A line that shows and hides its guide. `texts`: the steps, and last what is good to know. */
    private void guide(LinearLayout to, String s, int drawing, String... texts) {
        LinearLayout line = line(to, s, null), inside = column();
        TextView sign = text(line, "+", 26, R.color.ink);
        sign.setContentDescription("Closed");
        inside.setPadding(0, dp(8), 0, dp(16));
        inside.setVisibility(View.GONE);
        to.addView(inside);
        if (drawing != 0) picture(inside, drawing);
        for (int k = 0; k < texts.length - 1; k++) text(inside, k + 1 + ". " + texts[k], 16, R.color.ink);
        text(inside, texts[texts.length - 1], 14, R.color.dim);
        line.setOnClickListener(v -> {
            boolean open = inside.getVisibility() == View.GONE;
            inside.setVisibility(open ? View.VISIBLE : View.GONE);
            sign.setText(open ? "–" : "+");
            sign.setContentDescription(open ? "Open" : "Closed");
        });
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

    /** The volume: a bar that stands on the line. A SeekBar for TalkBack and keys, drawn and touched upright. */
    private final class VolumeBar extends SeekBar implements SeekBar.OnSeekBarChangeListener {
        private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Path shape = new Path();
        private boolean lit;

        VolumeBar(Context c) {
            super(c);
            setMax(100);
            setProgress(prefs(c).getInt("volume", 80));
            setContentDescription("Volume of this phone");
            setOnSeekBarChangeListener(this);
        }

        void lit(boolean on) {
            if (lit != on) invalidate();
            lit = on;
        }

        @Override
        protected synchronized void onMeasure(int w, int h) {
            setMeasuredDimension(MeasureSpec.getSize(w), MeasureSpec.getSize(h));
        }

        @Override
        protected void onSizeChanged(int w, int h, int ow, int oh) {
            super.onSizeChanged(w, h, ow, oh);
            float r = dp(30);
            shape.reset();
            shape.addRoundRect(0, 0, w, h, new float[] {r, r, r, r, 0, 0, 0, 0}, Path.Direction.CW);
        }

        @Override
        protected synchronized void onDraw(Canvas c) {
            paint.setColor(getColor(R.color.glass));
            c.drawPath(shape, paint);
            c.save();
            c.clipPath(shape);
            c.translate(0, getHeight() * (100 - getProgress()) / 100f);
            paint.setColor(getColor(lit ? R.color.leaf : R.color.mint));
            c.drawPath(shape, paint);
            c.restore();
            if (isFocused()) {
                paint.setColor(getColor(R.color.gold));
                paint.setStyle(Paint.Style.STROKE);
                paint.setStrokeWidth(dp(3));
                c.drawPath(shape, paint);
                paint.setStyle(Paint.Style.FILL);
            }
        }

        @Override
        @SuppressWarnings("ClickableViewAccessibility") // TalkBack and keys go through SeekBar
        public boolean onTouchEvent(MotionEvent e) {
            if (e.getAction() == MotionEvent.ACTION_DOWN) getParent().requestDisallowInterceptTouchEvent(true);
            setProgress(Math.max(0, Math.min(100, Math.round(100 - 100 * e.getY() / getHeight()))));
            return true;
        }

        @Override
        public void onProgressChanged(SeekBar b, int v, boolean user) {
            prefs(getContext()).edit().putInt("volume", v).apply();
            percent.setText(v + " %");
            Player p = PlayerService.player;
            if (p != null) p.volume = v / 100f;
            invalidate();
        }

        @Override
        public void onStartTrackingTouch(SeekBar b) {}

        @Override
        public void onStopTrackingTouch(SeekBar b) {}
    }
}
