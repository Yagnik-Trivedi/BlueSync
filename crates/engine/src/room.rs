//! Online room: anyone with the code or the QR code can listen, watch, chat and ask for
//! songs, from any network. This PC is the server. It listens on 127.0.0.1 only; Cloudflare's
//! `cloudflared` (a free "quick tunnel", no account) gives it a public https address, new for
//! every room. The 6-digit code is looked up on ntfy.sh, where that address is posted.
//!
//! One WebSocket per guest (page: room.html). Text messages are fields separated by tabs:
//!   guest → PC: `join code name`, `t time`, `say text`, `ask text`
//!   PC → guest: `no`, `ok delay_ms`, `t time pc_time_us`, `people name…`, `chat name text`,
//!   `list (name text)…`, `now text`, `out` (removed), `bye` (room closed)
//! Binary: guest → PC one byte per picture received; PC → guest pictures (cast.rs) and
//! sound: `10 | time_us i64 | rate u32 | frames u16 | (first i16 | step u8) × 2 | ADPCM`.

use std::collections::{HashSet, VecDeque};
use std::io::{self, BufRead, BufReader};
use std::net::{IpAddr, Ipv4Addr, TcpListener, TcpStream};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use tungstenite::{Message, WebSocket};

use crate::access::{header, page, read_head, to_url};
use crate::cast::{Cast, Next, OFF};
use crate::remote::clean_name;
use crate::sender::{Gate, NOTE_EVERY, clean_note, is_timeout, lock, now_us};
use crate::{platform, sender, sound};

const PAGE: &str = include_str!("room.html");
/// Everyone hears and sees this long after the PC: covers slow mobile networks.
const DELAY_MS: u32 = 3000;
/// The PC sends to each guest separately, so its upload speed is the real limit.
const MAX_GUESTS: usize = 30;
const MAX_CHAT: usize = 50;
const MAX_REQUESTS: usize = 50;
/// Messages waiting for one guest: 10 a second are sound.
const QUEUE: usize = 100;
const PICTURES_AHEAD: u32 = 3;
const CHUNK_FRAMES: usize = 4800;
const RING_FRAMES: usize = 48_000;
const JOIN_WITHIN: Duration = Duration::from_secs(10);
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_IN_BYTES: usize = 4096;
const RETRY_TUNNEL: Duration = Duration::from_secs(5);
/// ntfy.sh forgets messages after 12 hours.
const POST_AGAIN: Duration = Duration::from_secs(6 * 3600);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, PartialEq)]
pub struct Request {
    pub id: u64,
    pub who: String,
    pub text: String,
}

/// What the window shows.
#[derive(Clone, Default, PartialEq)]
pub struct View {
    /// The public address, once the tunnel is up.
    pub link: Option<String>,
    pub problem: String,
    /// cloudflared has to be installed first.
    pub no_tunnel: bool,
    pub guests: Vec<(u64, String)>,
    pub chat: VecDeque<(String, String)>,
    pub requests: Vec<Request>,
    pub now: String,
}

#[derive(Default)]
struct State {
    view: View,
    /// Dropping a guest's queue ends the connection.
    queues: Vec<(u64, IpAddr, mpsc::SyncSender<Message>)>,
    removed: HashSet<IpAddr>,
    last_id: u64,
    locked: bool,
    /// Chat and requests the app has not popped up yet.
    unread: Vec<(String, String)>,
    tunnel: Option<Child>,
}

struct Shared {
    code: u32,
    stop: AtomicBool,
    cast: Arc<Cast>,
    gate: Mutex<Gate>,
    state: Mutex<State>,
}

pub struct Room(Arc<Shared>);

fn text(fields: &[&str]) -> Message {
    Message::text(fields.join("\t"))
}

impl State {
    fn new_id(&mut self) -> u64 {
        self.last_id += 1;
        self.last_id
    }

    /// A guest that is far behind misses it.
    fn send(&self, msg: Message) {
        for (.., tx) in &self.queues {
            let _ = tx.try_send(msg.clone());
        }
    }

    fn people(&self) -> Message {
        let names = self.view.guests.iter().map(|g| g.1.as_str());
        text(&["people"].into_iter().chain(names).collect::<Vec<_>>())
    }

    fn list(&self) -> Message {
        let rows = (self.view.requests.iter()).flat_map(|r| [r.who.as_str(), r.text.as_str()]);
        text(&["list"].into_iter().chain(rows).collect::<Vec<_>>())
    }

    fn chat(&mut self, who: &str, line: &str) {
        self.view.chat.push_back((who.into(), line.into()));
        if self.view.chat.len() > MAX_CHAT {
            self.view.chat.pop_front();
        }
        self.send(text(&["chat", who, line]));
    }

    fn remove(&mut self, id: u64) {
        self.queues.retain(|q| q.0 != id);
        self.view.guests.retain(|g| g.0 != id);
        self.send(self.people());
    }
}

impl Room {
    pub fn open() -> io::Result<Room> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let code = sender::random_code();
        let shared = Arc::new(Shared {
            code,
            stop: AtomicBool::new(false),
            cast: Arc::default(),
            gate: Mutex::new(Gate::new(code)),
            state: Mutex::default(),
        });
        let s = shared.clone();
        std::thread::spawn(move || accept(&listener, &s));
        let s = shared.clone();
        std::thread::spawn(move || keep_tunnel(&s, port));
        let (frames, from) = rtrb::RingBuffer::new(RING_FRAMES);
        let (times, times_from) = rtrb::RingBuffer::new(1024);
        let s = shared.clone();
        std::thread::spawn(move || capture(&s, frames, times));
        let s = shared.clone();
        std::thread::spawn(move || encode(&s, from, times_from));
        Ok(Room(shared))
    }

    pub fn code(&self) -> u32 {
        self.0.code
    }

    /// The guests' screen: switch it on, off, or to another monitor.
    pub fn cast(&self) -> &Arc<Cast> {
        &self.0.cast
    }

    pub fn view(&self) -> View {
        lock(&self.0.state).view.clone()
    }

    pub fn take_unread(&self) -> Vec<(String, String)> {
        std::mem::take(&mut lock(&self.0.state).unread)
    }

    pub fn say(&self, line: &str) {
        if let Some(line) = clean_note(line) {
            lock(&self.0.state).chat("Host", &line);
        }
    }

    /// Takes a request off the list. `play`: announces it, and returns the page to open.
    pub fn take_request(&self, id: u64, play: bool) -> Option<String> {
        let mut s = lock(&self.0.state);
        let i = s.view.requests.iter().position(|r| r.id == id)?;
        let r = s.view.requests.remove(i);
        s.send(s.list());
        if !play {
            return None;
        }
        s.view.now = format!("{} (asked by {})", r.text, r.who);
        s.send(text(&["now", &s.view.now]));
        Some(request_url(&r.text))
    }

    /// Sends a guest out; their network address cannot come back to this room.
    pub fn remove_guest(&self, id: u64) {
        let mut s = lock(&self.0.state);
        if let Some(ip) = s.queues.iter().find(|q| q.0 == id).map(|q| q.1) {
            s.removed.insert(ip);
        }
        s.remove(id);
    }

    /// While locked, nobody new gets in.
    pub fn set_locked(&self, on: bool) {
        lock(&self.0.state).locked = on;
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        self.0.stop.store(true, Relaxed);
        self.0.cast.set_on(false);
        let mut s = lock(&self.0.state);
        s.queues.clear();
        if let Some(mut t) = s.tunnel.take() {
            let _ = t.kill();
        }
        if s.view.link.is_some() {
            let _ = curl(&["-d", "closed", &topic(self.0.code)]).spawn();
        }
    }
}

/// What to open for a request: its link, or a YouTube search. Guests write this text, so
/// nothing but a web address may come out.
fn request_url(request: &str) -> String {
    if !(request.starts_with("https://") || request.starts_with("http://")) {
        let words = to_url(request);
        return format!("https://www.youtube.com/results?search_query={words}");
    }
    (request.bytes())
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => (b as char).to_string(),
            _ if b"-._~:/?#[]@!$&()*+;=%".contains(&b) => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

// ---- finding the room by its code ----

fn topic(code: u32) -> String {
    format!("https://ntfy.sh/bluesync-{code:06}")
}

/// curl is part of Windows; this app has no https of its own.
fn curl(args: &[&str]) -> Command {
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let mut c = Command::new(PathBuf::from(windows).join(r"System32\curl.exe"));
    c.args(["-s", "-f", "-m", "15"]).args(args);
    c.creation_flags(CREATE_NO_WINDOW);
    c
}

/// Only addresses of the tunnels that rooms use (a phone's: Tunnel.java): anybody can post
/// on ntfy.sh.
fn is_room_address(s: &str) -> bool {
    let name = s.strip_prefix("https://").unwrap_or_default();
    [".trycloudflare.com", ".app.lhr.life", ".lhr.life"]
        .iter()
        .find_map(|end| name.strip_suffix(end))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

/// The page of the room with this code. Takes seconds: not for the UI thread.
pub fn find(code: u32) -> Result<String, String> {
    let url = topic(code) + "/raw?poll=1&since=latest";
    let out = curl(&[&url]).output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err("Could not look the code up. Is this PC online?".into());
    }
    let found = String::from_utf8_lossy(&out.stdout);
    let link = found.lines().last().unwrap_or_default().trim();
    if !is_room_address(link) {
        return Err("No open room has this code.".into());
    }
    Ok(format!("{link}/#{code:06}"))
}

// ---- the tunnel ----

fn tunnel_program() -> Option<PathBuf> {
    let exe = "cloudflared.exe";
    let beside = std::env::current_exe().ok()?.with_file_name(exe);
    let installed = ["ProgramFiles(x86)", "ProgramFiles"].map(|v| {
        PathBuf::from(std::env::var_os(v).unwrap_or_default())
            .join("cloudflared")
            .join(exe)
    });
    let path = std::env::var_os("PATH").unwrap_or_default();
    (std::iter::once(beside).chain(installed))
        .chain(std::env::split_paths(&path).map(|p| p.join(exe)))
        .find(|p| p.is_absolute() && p.is_file())
}

fn keep_tunnel(shared: &Shared, port: u16) {
    while !shared.stop.load(Relaxed) {
        let program = tunnel_program();
        lock(&shared.state).view.no_tunnel = program.is_none();
        let problem = match program {
            None => String::new(),
            Some(p) => match run_tunnel(shared, p, port) {
                Ok(()) => "The tunnel ended. Trying again; the room gets a new address.".into(),
                Err(e) => format!("The tunnel did not start: {e}"),
            },
        };
        {
            let mut s = lock(&shared.state);
            s.view.link = None;
            s.view.problem = problem;
        }
        std::thread::sleep(RETRY_TUNNEL);
    }
}

/// Runs cloudflared until it ends or the room closes.
fn run_tunnel(shared: &Shared, program: PathBuf, port: u16) -> io::Result<()> {
    let mut c = Command::new(program);
    c.args(["tunnel", "--no-autoupdate", "--url"])
        .arg(format!("http://127.0.0.1:{port}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);
    let mut child = c.spawn()?;
    // Without this, killing BlueSync would leave a public address on a port of this PC.
    if let Err(e) = platform::end_with_us(&child) {
        let _ = child.kill();
        return Err(e.into());
    }
    let log = child.stderr.take();
    {
        let mut s = lock(&shared.state);
        if shared.stop.load(Relaxed) {
            let _ = child.kill();
            return Ok(());
        }
        s.tunnel = Some(child);
    }
    // Read to the end: a full pipe would stop cloudflared.
    for line in BufReader::new(log.ok_or(io::ErrorKind::BrokenPipe)?).lines() {
        let Ok(line) = line else { continue };
        let link = line.split_whitespace().find(|w| is_room_address(w));
        if let Some(link) = link.filter(|l| *l != "https://api.trycloudflare.com") {
            let mut s = lock(&shared.state);
            s.view.link = Some(link.into());
            s.view.problem.clear();
        }
    }
    Ok(())
}

/// Posts the address for the code when it is new or about to be forgotten.
fn post(shared: &Arc<Shared>, posted: &mut Option<(String, Instant)>) {
    let Some(link) = lock(&shared.state).view.link.clone() else {
        return;
    };
    if (posted.as_ref()).is_some_and(|(l, at)| *l == link && at.elapsed() < POST_AGAIN) {
        return;
    }
    *posted = Some((link.clone(), Instant::now()));
    let shared = shared.clone();
    std::thread::spawn(move || {
        let sent = curl(&["-o", "NUL", "-d", &link, &topic(shared.code)]).status();
        if !sent.is_ok_and(|s| s.success()) {
            lock(&shared.state).view.problem =
                "The 6-digit code cannot be looked up now. Use the QR code or the link.".into();
        }
    });
}

// ---- guests ----

fn accept(listener: &TcpListener, shared: &Arc<Shared>) {
    let mut posted = None;
    while !shared.stop.load(Relaxed) {
        if let Ok((tcp, _)) = listener.accept() {
            let shared = shared.clone();
            std::thread::spawn(move || serve(tcp, &shared));
        } else {
            post(shared, &mut posted);
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// The request's header, left in place for the WebSocket library. It can arrive in pieces.
fn peek_head(tcp: &TcpStream) -> Option<String> {
    let (mut buf, since) = ([0; 8192], Instant::now());
    while since.elapsed() < JOIN_WITHIN {
        let n = tcp.peek(&mut buf).ok()?;
        let head = String::from_utf8_lossy(&buf[..n]);
        if n == 0 || n == buf.len() {
            return None;
        }
        if head.contains("\r\n\r\n") {
            return Some(head.into_owned());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    None
}

fn serve(mut tcp: TcpStream, shared: &Shared) {
    let _ = tcp.set_nonblocking(false);
    let _ = tcp.set_nodelay(true);
    let _ = tcp.set_read_timeout(Some(JOIN_WITHIN));
    let _ = tcp.set_write_timeout(Some(WRITE_TIMEOUT));
    let Some(head) = peek_head(&tcp) else {
        return;
    };
    if !header(&head, "upgrade").is_some_and(|u| u.eq_ignore_ascii_case("websocket")) {
        if read_head(&mut tcp).is_ok() {
            page(&mut tcp, PAGE);
        }
        return;
    }
    // Every connection comes from cloudflared on this PC; it passes the real address on.
    let ip = header(&head, "cf-connecting-ip").and_then(|v| v.parse().ok());
    let ip = ip.unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
    let limits = tungstenite::protocol::WebSocketConfig::default()
        .max_message_size(Some(MAX_IN_BYTES))
        .max_frame_size(Some(MAX_IN_BYTES));
    let Ok(mut sock) = tungstenite::accept_with_config(tcp, Some(limits)) else {
        return;
    };
    let Some((id, queue)) = join(&mut sock, ip, shared) else {
        let _ = sock.send(text(&["no"]));
        let _ = sock.close(None);
        let _ = sock.flush();
        return;
    };
    talk(&mut sock, id, &queue, shared);
    lock(&shared.state).remove(id);
    let _ = sock.close(None);
    let _ = sock.flush();
}

/// The first message must be the right code.
fn join(
    sock: &mut WebSocket<TcpStream>,
    ip: IpAddr,
    shared: &Shared,
) -> Option<(u64, mpsc::Receiver<Message>)> {
    let Ok(Message::Text(first)) = sock.read() else {
        return None;
    };
    let mut f = first.split('\t');
    let (kind, code, name) = (f.next()?, f.next()?.parse().ok()?, f.next()?);
    if kind != "join" || lock(&shared.gate).check(ip, code, Instant::now()) != Some(true) {
        return None;
    }
    let name = clean_name(name.as_bytes());
    let mut s = lock(&shared.state);
    if s.locked || s.removed.contains(&ip) || s.queues.len() >= MAX_GUESTS {
        return None;
    }
    let (tx, rx) = mpsc::sync_channel(QUEUE);
    let _ = tx.try_send(text(&["ok", &DELAY_MS.to_string()]));
    let _ = tx.try_send(s.list());
    let _ = tx.try_send(text(&["now", &s.view.now]));
    for (who, line) in &s.view.chat {
        let _ = tx.try_send(text(&["chat", who, line]));
    }
    let id = s.new_id();
    s.queues.push((id, ip, tx));
    s.view.guests.push((id, name));
    s.send(s.people());
    Some((id, rx))
}

/// Until the guest leaves, is removed, or the room closes.
fn talk(
    sock: &mut WebSocket<TcpStream>,
    id: u64,
    queue: &mpsc::Receiver<Message>,
    shared: &Shared,
) {
    let _ = (sock.get_ref()).set_read_timeout(Some(Duration::from_millis(5)));
    let _watching = shared.cast.watch();
    let (mut ahead, mut seen, mut shown) = (0u32, 0, false);
    let mut last_line = None;
    loop {
        match sock.read() {
            Ok(Message::Text(t)) => {
                let (kind, rest) = t.split_once('\t').unwrap_or((&t, ""));
                if kind == "t" && rest.len() < 20 {
                    if sock
                        .send(text(&["t", rest, &now_us().to_string()]))
                        .is_err()
                    {
                        return;
                    }
                } else if last_line.is_none_or(|t: Instant| t.elapsed() > NOTE_EVERY) {
                    last_line = Some(Instant::now());
                    on_line(shared, id, kind, rest);
                }
            }
            Ok(Message::Binary(_)) => ahead = ahead.saturating_sub(1), // a picture arrived
            Ok(Message::Close(_)) => return,
            Ok(_) => {}
            Err(e) if is_timeout(&e) => {}
            Err(_) => return,
        }
        // Sound and words first, pictures with what is left.
        loop {
            match queue.try_recv() {
                Ok(m) => {
                    if sock.send(m).is_err() {
                        return;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    let closed = shared.stop.load(Relaxed);
                    let _ = sock.send(text(&[if closed { "bye" } else { "out" }]));
                    return;
                }
            }
        }
        let msg = match shared.cast.next(seen, Duration::from_millis(10)) {
            Next::Off if shown => {
                shown = false;
                tungstenite::Bytes::from_static(OFF)
            }
            Next::Picture(number, p) if ahead < PICTURES_AHEAD => {
                (seen, shown) = (number, true);
                ahead += 1;
                p
            }
            _ => continue,
        };
        if sock.send(Message::Binary(msg)).is_err() {
            return;
        }
    }
}

fn on_line(shared: &Shared, id: u64, kind: &str, line: &str) {
    let Some(line) = clean_note(line) else { return };
    let mut s = lock(&shared.state);
    let Some(who) = (s.view.guests.iter().find(|g| g.0 == id)).map(|g| g.1.clone()) else {
        return;
    };
    match kind {
        "say" => {
            s.chat(&who, &line);
            s.unread.push((who, line));
        }
        "ask" if s.view.requests.len() < MAX_REQUESTS => {
            let id = s.new_id();
            s.unread.push((who.clone(), format!("asks for {line}")));
            s.view.requests.push(Request {
                id,
                who,
                text: line,
            });
            s.send(s.list());
        }
        _ => {}
    }
    if s.unread.len() > MAX_CHAT {
        s.unread.remove(0);
    }
}

// ---- sound ----

/// Frame number, its capture time (QPC, 100 ns) and the sample rate.
type Anchor = (u64, i64, u32);

/// What this PC plays → ring. Nothing here waits, locks or allocates.
fn capture(
    shared: &Shared,
    mut frames: rtrb::Producer<[f32; 2]>,
    mut times: rtrb::Producer<Anchor>,
) {
    platform::boost_audio_thread();
    let mut pos = 0u64;
    sound::listen(&shared.stop, |samples, n, qpc, format| {
        let _ = times.push((pos, qpc, format.rate_hz));
        for i in 0..n {
            let frame = samples.map_or([0.0; 2], |s| {
                let f = &s[i * format.channels..];
                [f[0], f[format.channels.min(2) - 1]]
            });
            pos += frames.push(frame).is_ok() as u64; // full: drop
        }
    });
}

/// Ring → compressed pieces of 0.1 s for every guest.
/// ponytail: a piece begun before a pause keeps its old time, so up to 0.1 s is lost after it
fn encode(
    shared: &Shared,
    mut frames: rtrb::Consumer<[f32; 2]>,
    mut times: rtrb::Consumer<Anchor>,
) {
    platform::keep_awake();
    let mut coders = [Adpcm::default(); 2];
    let (mut pos, mut anchor) = (0u64, (0, 0, 48_000));
    while !shared.stop.load(Relaxed) {
        if frames.slots() < CHUNK_FRAMES {
            std::thread::sleep(Duration::from_millis(10));
            continue;
        }
        while times.peek().is_ok_and(|a| a.0 <= pos) {
            anchor = times.pop().unwrap_or(anchor);
        }
        let (at, qpc, rate_hz) = anchor;
        let time_us = qpc / 10 + (pos - at) as i64 * 1_000_000 / rate_hz as i64;
        let mut m = Vec::with_capacity(21 + CHUNK_FRAMES);
        m.push(10);
        m.extend_from_slice(&time_us.to_le_bytes());
        m.extend_from_slice(&rate_hz.to_le_bytes());
        m.extend_from_slice(&(CHUNK_FRAMES as u16).to_le_bytes());
        for c in &coders {
            m.extend_from_slice(&(c.value as i16).to_le_bytes());
            m.push(c.step as u8);
        }
        for _ in 0..CHUNK_FRAMES {
            let [l, r] = frames.pop().unwrap_or_default();
            m.push(coders[0].encode(l) | coders[1].encode(r) << 4);
        }
        pos += CHUNK_FRAMES as u64;
        lock(&shared.state).send(Message::binary(m));
    }
}

/// IMA ADPCM, 4 bits a sample: 384 kbit/s in stereo, a quarter of plain sound. Browsers
/// decode it in a few lines; Opus would need a library here and is missing in older Safari.
#[derive(Clone, Copy, Default)]
struct Adpcm {
    value: i32,
    step: usize,
}

const STEPS: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];

impl Adpcm {
    fn encode(&mut self, sample: f32) -> u8 {
        let step = STEPS[self.step];
        let diff = (sample.clamp(-1.0, 1.0) * 32_767.0) as i32 - self.value;
        let mut left = diff.abs();
        let mut code = 0;
        for bit in 0..3 {
            if left >= step >> bit {
                left -= step >> bit;
                code |= 4 >> bit;
            }
        }
        code |= if diff < 0 { 8 } else { 0 };
        self.decode(code);
        code
    }

    /// Same as in room.html: both sides must arrive at the same value.
    fn decode(&mut self, code: u8) -> i32 {
        let step = STEPS[self.step];
        let mut change = step >> 3;
        for bit in 0..3 {
            if code & (4 >> bit) != 0 {
                change += step >> bit;
            }
        }
        let change = if code & 8 != 0 { -change } else { change };
        self.value = (self.value + change).clamp(-32_768, 32_767);
        let by = [-1, -1, -1, -1, 2, 4, 6, 8][(code & 7) as usize];
        self.step = (self.step as i32 + by).clamp(0, 88) as usize;
        self.value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compressed_sound_stays_close() {
        let (mut enc, mut dec) = (Adpcm::default(), Adpcm::default());
        let mut worst = 0;
        for i in 0..4800 {
            let v = (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5;
            let got = dec.decode(enc.encode(v));
            if i > 100 {
                worst = worst.max((got - (v * 32_767.0) as i32).abs());
            }
        }
        assert!(worst < 800, "{worst}");
    }

    #[test]
    fn requests_only_open_web_pages() {
        assert_eq!(
            request_url("a b&c"),
            "https://www.youtube.com/results?search_query=a%20b%26c"
        );
        assert_eq!(request_url("https://x.y/?v=1"), "https://x.y/?v=1");
        assert_eq!(request_url("https://x/\",calc"), "https://x/%22%2Ccalc");
        assert!(request_url(r"file:///C:\x.exe").starts_with("https://www.youtube.com/"));
    }

    #[test]
    fn only_tunnel_addresses() {
        assert!(is_room_address("https://a-b-c.trycloudflare.com"));
        assert!(is_room_address("https://d84506fd3c9993.app.lhr.life"));
        for bad in [
            "http://a.trycloudflare.com",
            "https://evil.com/.trycloudflare.com",
            "https://.trycloudflare.com",
            "https://a.trycloudflare.com.evil.com",
            "https://evil.com/.lhr.life",
            "closed",
        ] {
            assert!(!is_room_address(bad), "{bad}");
        }
    }
}
