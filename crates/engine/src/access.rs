//! Control from anywhere, over the user's own Tailscale network (which finds the way
//! between networks and encrypts everything end to end).
//!
//! Listens only on this PC's Tailscale address, and only while switched on. A new phone
//! shows a number and must be paired once by the person at this PC; from then on its
//! 256-bit token lets it in without a question. While a phone controls this PC a bar with
//! Stop is on top: no bar, no picture and no input.
//!
//! - Browser page (remote.html) + WebSocket `/remote`: the phone controls this PC.
//! - Browser page (files.html) at `/files`: a paired device opens the one folder chosen in
//!   the app (folder.rs), and can add files but not change or delete any. No bar for this.
//! - Raw TCP starting with `PHONE_MAGIC`, then `len u32 | message`: the Android app shows
//!   the phone's screen here and takes taps from this PC.
//!
//! Messages, first byte = type:
//!   phone → PC: Hello 1|token (64 characters, zeros: none)|name   Ack 2   Input 3|…
//!               Picture 6|jpeg   Next monitor 7   Sound 8|on   Alive 9
//!               Get clipboard 16   Paste 17|utf-8
//!   PC → phone: Paired 1|token   Denied 2   Compare 3|number u32   Ready 4   Ended 5
//!               Picture 6|… (cast.rs)   Sound 8|… (sound.rs)   Ack 10
//!               Clipboard text 16|utf-8   File 17|id (64 characters)|name   Note 18|utf-8
//!               Touch 11|ms u32|(x u16|y u16)…   Button 12|n   Text 13|utf-8   Erase 14   Enter 15

use std::collections::HashMap;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use tungstenite::{Bytes, Message, WebSocket};

use crate::cast::{Cast, Next};
use crate::clip::{self, Clip, Saving};
use crate::remote::{Picture, clean_name, decode_input};
use crate::screen::{Injector, Input};
use crate::sender::{is_timeout, lock, random_code, with_shared};
use crate::sound::Tap;
use crate::{folder, platform, store};

pub const PORT: u16 = 49404;
const PAGE: &str = include_str!("remote.html");
const FILES_PAGE: &str = include_str!("files.html");
const PHONE_MAGIC: &[u8; 8] = b"BSPHONE1";
const TOKEN_CHARS: usize = 64;
const MAX_CONNECTIONS: usize = 16;
const MAX_IN_BYTES: usize = 4096;
/// Pasted text is the largest message of a paired phone.
const MAX_WS_IN_BYTES: usize = 256 * 1024;
const MAX_HEAD_BYTES: usize = 8192;
const MAX_FILE_BYTES: u64 = 4 << 30;
/// How long a file copied on the PC can be fetched by the phone that asked.
const OFFER_FOR: Duration = Duration::from_secs(600);
const SOUND_QUEUE: usize = 25;
const MAX_PICTURE_BYTES: usize = 8 << 20;
const CHECK_ADDRESS_EVERY: Duration = Duration::from_secs(5);
const HELLO_WITHIN: Duration = Duration::from_secs(10);
const ANSWER_WITHIN: Duration = Duration::from_secs(60);
/// After "Don't allow", that device cannot ask again for this long.
const DENIED_PAUSE: Duration = Duration::from_secs(60);
/// Phones send Alive every 3 s.
const DEAD_AFTER: Duration = Duration::from_secs(15);
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
const BAR_WITHIN: Duration = Duration::from_secs(5);
const PICTURES_AHEAD: u32 = 2;

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub token: String,
    pub ip: String,
    pub name: String,
}

/// A new device wants to be paired. Show `number`, so the person can compare it.
#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    pub id: u64,
    pub name: String,
    pub ip: String,
    pub number: String,
}

#[derive(Default)]
struct State {
    ip: Option<Ipv4Addr>,
    error: Option<String>,
    ask: Option<Ask>,
    answer: Option<bool>,
    /// Phones that control this PC now: (connection, name).
    active: Vec<(u64, String)>,
    phone: Option<Arc<PhoneLink>>,
}

/// A file that one device may fetch for a while. Taking it out ends a running download.
struct Offer {
    path: PathBuf,
    to: IpAddr,
    since: Instant,
    /// From the shared folder, not from the clipboard.
    from_folder: bool,
}

struct Shared {
    stop: AtomicBool,
    bar_up: AtomicBool,
    connections: AtomicUsize,
    ids: AtomicU64,
    state: Mutex<State>,
    devices: Mutex<Vec<Device>>,
    denied: Mutex<HashMap<IpAddr, Instant>>,
    cast: Arc<Cast>,
    offers: Mutex<HashMap<String, Offer>>,
    folder: Mutex<Option<PathBuf>>,
}

pub struct Access(Arc<Shared>);

impl Access {
    pub fn start() -> Access {
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            bar_up: AtomicBool::new(false),
            connections: AtomicUsize::new(0),
            ids: AtomicU64::new(1),
            state: Mutex::default(),
            devices: Mutex::new(store::load_paired()),
            denied: Mutex::default(),
            cast: Arc::default(),
            offers: Mutex::default(),
            folder: Mutex::new(store::load_folder()),
        });
        shared.cast.set_on(true); // captures only while a phone is connected
        let s = shared.clone();
        std::thread::spawn(move || listen(&s));
        Access(shared)
    }

    /// Page address for phones, once Tailscale is connected.
    pub fn url(&self) -> Option<String> {
        lock(&self.0.state)
            .ip
            .map(|ip| format!("http://{ip}:{PORT}/"))
    }

    pub fn error(&self) -> Option<String> {
        lock(&self.0.state).error.clone()
    }

    pub fn ask(&self) -> Option<Ask> {
        lock(&self.0.state).ask.clone()
    }

    pub fn answer(&self, id: u64, allow: bool) {
        let mut s = lock(&self.0.state);
        if s.ask.as_ref().is_some_and(|a| a.id == id) {
            s.answer = Some(allow);
        }
    }

    /// Names of the phones that control this PC now.
    pub fn active(&self) -> Vec<String> {
        let s = lock(&self.0.state);
        s.active.iter().map(|(_, name)| name.clone()).collect()
    }

    /// Whether the bar with Stop is on screen. Without it nobody sees or controls anything.
    pub fn set_bar_up(&self, up: bool) {
        self.0.bar_up.store(up, Relaxed);
    }

    /// The phone that shows its screen here.
    pub fn phone(&self) -> Option<Arc<PhoneLink>> {
        lock(&self.0.state).phone.clone()
    }

    pub fn devices(&self) -> Vec<Device> {
        lock(&self.0.devices).clone()
    }

    /// Takes a device's access away; it is disconnected at once.
    pub fn remove(&self, token: &str) -> io::Result<()> {
        let mut d = lock(&self.0.devices);
        if let Some(gone) = d.iter().find(|d| d.token == token) {
            lock(&self.0.offers).retain(|_, o| o.to.to_string() != gone.ip);
        }
        d.retain(|d| d.token != token);
        store::save_paired(&d)
    }

    pub fn folder(&self) -> Option<PathBuf> {
        lock(&self.0.folder).clone()
    }

    /// Shares this folder instead of the last one, or none. Running downloads end.
    pub fn set_folder(&self, folder: Option<PathBuf>) -> io::Result<()> {
        store::save_folder(folder.as_deref())?;
        self.0.share_folder(folder);
        Ok(())
    }

    pub fn stop(&self) {
        self.0.stop.store(true, Relaxed);
        self.0.cast.set_on(false);
        if let Some(p) = &lock(&self.0.state).phone {
            p.close();
        }
    }
}

impl Shared {
    fn share_folder(&self, folder: Option<PathBuf>) {
        *lock(&self.folder) = folder;
        lock(&self.offers).retain(|_, o| !o.from_folder);
    }

    fn offer(&self, path: PathBuf, to: IpAddr, from_folder: bool) -> Option<String> {
        let id = new_token()?;
        let mut offers = lock(&self.offers);
        offers.retain(|_, o| o.since.elapsed() < OFFER_FOR);
        let since = Instant::now();
        offers.insert(
            id.clone(),
            Offer {
                path,
                to,
                since,
                from_folder,
            },
        );
        Some(id)
    }

    /// Renews the offer while it is used; false once it was taken back.
    fn still_offered(&self, id: &str) -> bool {
        let mut offers = lock(&self.offers);
        let offer = offers.get_mut(id).filter(|_| !self.stop.load(Relaxed));
        offer.map(|o| o.since = Instant::now()).is_some()
    }

    fn is_paired(&self, token: &str, ip: IpAddr) -> bool {
        (lock(&self.devices).iter()).any(|d| same(&d.token, token) && d.ip == ip.to_string())
    }
}

impl Drop for Access {
    fn drop(&mut self) {
        self.stop();
    }
}

/// 100.64.0.0/10, the addresses Tailscale gives out.
fn is_tailscale(ip: IpAddr) -> bool {
    matches!(ip, IpAddr::V4(v) if v.octets()[0] == 100 && v.octets()[1] & 0xc0 == 64)
}

fn listen(shared: &Arc<Shared>) {
    while !shared.stop.load(Relaxed) {
        let ip = platform::tailscale_ip();
        let bound = ip.map(|ip| TcpListener::bind((ip, PORT)));
        let (listener, error) = match bound {
            Some(Ok(l)) if l.set_nonblocking(true).is_ok() => (Some(l), None),
            Some(Err(e)) => (None, Some(format!("port {PORT} is not free: {e}"))),
            _ => (None, None),
        };
        {
            let mut s = lock(&shared.state);
            s.ip = ip.filter(|_| listener.is_some());
            s.error = error;
        }
        let mut checked = Instant::now();
        while !shared.stop.load(Relaxed) {
            if let Some(Ok((tcp, from))) = listener.as_ref().map(TcpListener::accept) {
                let s = shared.clone();
                std::thread::spawn(move || {
                    if s.connections.fetch_add(1, Relaxed) < MAX_CONNECTIONS {
                        serve(tcp, from, &s);
                    }
                    s.connections.fetch_sub(1, Relaxed);
                });
                continue;
            }
            if checked.elapsed() > CHECK_ADDRESS_EVERY {
                checked = Instant::now();
                if listener.is_none() || platform::tailscale_ip() != ip {
                    break; // Tailscale was started, stopped or got another address
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn serve(mut tcp: TcpStream, from: SocketAddr, shared: &Shared) {
    let Ok(own) = tcp.local_addr() else { return };
    if !is_tailscale(from.ip()) || from.ip() == own.ip() {
        return;
    }
    let ok = tcp.set_nonblocking(false).is_ok()
        && tcp.set_nodelay(true).is_ok()
        && tcp.set_read_timeout(Some(HELLO_WITHIN)).is_ok()
        && tcp.set_write_timeout(Some(WRITE_TIMEOUT)).is_ok();
    let mut head = [0u8; 4096];
    let n = tcp.peek(&mut head).unwrap_or(0);
    if !ok || n == 0 {
        return;
    }
    if head.starts_with(PHONE_MAGIC) {
        let _ = tcp.read_exact(&mut [0; PHONE_MAGIC.len()]);
        serve_phone(tcp, from.ip(), shared);
        return;
    }
    let head = String::from_utf8_lossy(&head[..n]).to_ascii_lowercase();
    if head.contains("upgrade: websocket") {
        // Only our own page may connect, not some website open in the phone's browser.
        if head.contains(&format!("origin: http://{own}\r\n")) {
            serve_remote(tcp, from.ip(), shared);
        }
        return;
    }
    serve_http(&mut tcp, from.ip(), shared);
}

pub(crate) fn page(tcp: &mut TcpStream, html: &str) {
    let html = with_shared(html);
    let reply = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nX-Frame-Options: DENY\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
        html.len()
    );
    let _ = tcp.write_all(reply.as_bytes());
}

/// Reads up to the empty line and not a byte further: a file may follow.
pub(crate) fn read_head(tcp: &mut TcpStream) -> io::Result<String> {
    let (mut head, mut b) = (Vec::new(), [0]);
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() > MAX_HEAD_BYTES {
            return Err(io::Error::other("header too long"));
        }
        tcp.read_exact(&mut b)?;
        head.push(b[0]);
    }
    Ok(String::from_utf8_lossy(&head).into_owned())
}

pub(crate) fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().find_map(|l| {
        let (n, v) = l.split_once(':')?;
        n.eq_ignore_ascii_case(name).then(|| v.trim())
    })
}

/// `%41` → `A`.
fn from_url(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        let hex = (b.get(i + 1..i + 3))
            .filter(|_| b[i] == b'%')
            .and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(crate) fn to_url(s: &str) -> String {
    (s.bytes())
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'-' | b'_' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn reply(tcp: &mut TcpStream, status: &str, text: &str) {
    let r = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nX-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
        text.len()
    );
    let _ = tcp.write_all(r.as_bytes());
}

fn serve_http(tcp: &mut TcpStream, ip: IpAddr, shared: &Shared) {
    let Ok(head) = read_head(tcp) else { return };
    let path = head.split(' ').nth(1).unwrap_or_default().to_string();
    if let Some(id) = path.strip_prefix("/file/") {
        let (id, show) = match id.strip_suffix("?open") {
            Some(id) => (id, true),
            None => (id, false),
        };
        let file = (lock(&shared.offers).get(id))
            .filter(|o| o.to == ip && o.since.elapsed() < OFFER_FOR)
            .map(|o| o.path.clone());
        match file {
            Some(file) if head.starts_with("GET ") => {
                let range = header(&head, "range");
                send_file(tcp, &file, range, show, || shared.still_offered(id));
            }
            _ => reply(tcp, "404 Not Found", "This link is too old. Get it again."),
        }
    } else if let Some(name) = path.strip_prefix("/file?name=") {
        // Only from a paired phone that controls this PC right now, with the bar on screen.
        let token = header(&head, "x-token").unwrap_or_default();
        let paired = shared.is_paired(token, ip);
        let on = shared.bar_up.load(Relaxed) && !lock(&shared.state).active.is_empty();
        let len = header(&head, "content-length").and_then(|v| v.parse::<u64>().ok());
        match len {
            Some(len) if paired && on && head.starts_with("POST ") && len <= MAX_FILE_BYTES => {
                match Saving::new(&from_url(name)).and_then(|f| save_file(tcp, f, len, || true)) {
                    Ok(name) => reply(tcp, "200 OK", &format!("{name} is in Downloads\\BlueSync.")),
                    Err(e) => reply(tcp, "500 Error", &format!("Not saved: {e}")),
                }
            }
            _ => reply(tcp, "403 Forbidden", "Not allowed."),
        }
    } else if path == "/files" {
        page(tcp, FILES_PAGE);
    } else if path.starts_with("/folder") {
        serve_folder(tcp, &head, &path, ip, shared);
    } else {
        page(tcp, PAGE);
    }
}

/// `GET /folder?path=…` lists, `GET /folder/get?path=…` gives the id of a file for `/file/`,
/// `POST /folder?path=…&name=…` adds a file. The page sends the token in a header, which no
/// other website can do.
fn serve_folder(tcp: &mut TcpStream, head: &str, url: &str, ip: IpAddr, shared: &Shared) {
    let token = header(head, "x-token").unwrap_or_default();
    if !shared.is_paired(token, ip) {
        reply(
            tcp,
            "403 Forbidden",
            "This device is not paired with the PC yet.",
        );
        return;
    }
    let Some(root) = lock(&shared.folder).clone() else {
        reply(
            tcp,
            "404 Not Found",
            "No folder is shared. Choose one in BlueSync on the PC, under Share screen.",
        );
        return;
    };
    platform::keep_awake(); // until this thread ends
    let (what, query) = url.split_once('?').unwrap_or((url, ""));
    let value = |key: &str| {
        (query.split('&'))
            .find_map(|p| p.strip_prefix(key)?.strip_prefix('='))
            .map(from_url)
    };
    let Ok(path) = folder::resolve(&root, &value("path").unwrap_or_default()) else {
        reply(tcp, "404 Not Found", "It is not there any more.");
        return;
    };
    let len = header(head, "content-length").and_then(|v| v.parse::<u64>().ok());
    match (head.split(' ').next(), what, value("name")) {
        (Some("GET"), "/folder", _) => match folder::list(&path) {
            Ok(text) => reply(tcp, "200 OK", &text),
            Err(e) => reply(tcp, "500 Error", &format!("Windows cannot open it: {e}")),
        },
        (Some("GET"), "/folder/get", _) if path.is_file() => match shared.offer(path, ip, true) {
            Some(id) => reply(tcp, "200 OK", &id),
            None => reply(tcp, "500 Error", "Please try again."),
        },
        (Some("POST"), "/folder", Some(name)) if path.is_dir() => {
            let Some(len) = len.filter(|l| *l <= MAX_FILE_BYTES) else {
                reply(tcp, "413 Too Large", "Files can have at most 4 GB.");
                return;
            };
            let allowed = || {
                !shared.stop.load(Relaxed)
                    && shared.is_paired(token, ip)
                    && lock(&shared.folder).as_ref() == Some(&root)
            };
            match Saving::within(&path, &name).and_then(|f| save_file(tcp, f, len, allowed)) {
                Ok(name) => reply(tcp, "200 OK", &format!("{name} is on the PC.")),
                Err(e) => reply(tcp, "500 Error", &format!("Not saved: {e}")),
            }
        }
        _ => reply(tcp, "400 Bad Request", "That does not work."),
    }
}

/// `allowed` is asked again and again; a file that is cut off is removed.
fn save_file(
    tcp: &mut TcpStream,
    mut file: Saving,
    len: u64,
    allowed: impl Fn() -> bool,
) -> io::Result<String> {
    let (mut left, mut buf) = (len, vec![0; 256 * 1024]);
    while left > 0 {
        let want = buf.len().min(left.try_into().unwrap_or(usize::MAX));
        let n = tcp.read(&mut buf[..want])?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        if !allowed() {
            return Err(io::Error::other("the PC does not allow it any more"));
        }
        file.write(&buf[..n])?;
        left -= n as u64;
    }
    file.finish()
}

/// `show`: the browser may display it, if it is a harmless type. Players ask for a part of
/// the file (`range`) to jump to a place.
fn send_file(
    tcp: &mut TcpStream,
    path: &Path,
    range: Option<&str>,
    show: bool,
    allowed: impl Fn() -> bool,
) {
    let opened = std::fs::File::open(path).and_then(|f| Ok((f.metadata()?.len(), f)));
    let Ok((len, mut file)) = opened else {
        reply(tcp, "404 Not Found", "The file is gone.");
        return;
    };
    let Ok(part) = folder::range(range, len) else {
        reply(tcp, "416 Range Not Satisfiable", "");
        return;
    };
    let (first, mut left) = part.unwrap_or((0, len));
    if file.seek(SeekFrom::Start(first)).is_err() {
        return;
    }
    let status = match part {
        Some((a, n)) => format!(
            "206 Partial Content\r\nContent-Range: bytes {a}-{}/{len}",
            a + n - 1
        ),
        None => "200 OK".into(),
    };
    let (kind, how) = match folder::media_type(path).filter(|_| show) {
        Some(kind) => (kind, "inline"),
        None => ("application/octet-stream", "attachment"),
    };
    let name = to_url(&path.file_name().unwrap_or_default().to_string_lossy());
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nX-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\nAccept-Ranges: bytes\r\nContent-Disposition: {how}; filename*=UTF-8''{name}\r\nContent-Length: {left}\r\nConnection: close\r\n\r\n"
    );
    if tcp.write_all(head.as_bytes()).is_err() {
        return;
    }
    platform::keep_awake(); // until this thread ends
    let mut buf = vec![0; 256 * 1024];
    while left > 0 && allowed() {
        let want = buf.len().min(left.try_into().unwrap_or(usize::MAX));
        match file.read(&mut buf[..want]) {
            Ok(n) if n > 0 && tcp.write_all(&buf[..n]).is_ok() => left -= n as u64,
            _ => return,
        }
    }
}

fn new_token() -> Option<String> {
    let mut b = [0u8; TOKEN_CHARS / 2];
    getrandom::fill(&mut b).ok()?;
    Some(b.iter().map(|b| format!("{b:02x}")).collect())
}

/// Same time for every wrong token.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

/// Lets a paired device in; pairs a new one if the person at this PC agrees.
/// `say` sends a message to the device and is false once it is gone.
fn admit(
    shared: &Shared,
    ip: IpAddr,
    hello: &[u8],
    say: &mut dyn FnMut(&[u8]) -> bool,
) -> Option<Device> {
    if hello.first() != Some(&1) || hello.len() < 1 + TOKEN_CHARS {
        return None;
    }
    let token = String::from_utf8_lossy(&hello[1..1 + TOKEN_CHARS]).into_owned();
    let (name, ip_text) = (clean_name(&hello[1 + TOKEN_CHARS..]), ip.to_string());
    let known = (lock(&shared.devices).iter())
        .find(|d| same(&d.token, &token) && d.ip == ip_text)
        .cloned();
    if let Some(d) = known {
        return say(&[4]).then_some(d);
    }

    let number = random_code();
    let id = shared.ids.fetch_add(1, Relaxed);
    {
        let mut denied = lock(&shared.denied);
        denied.retain(|_, t| t.elapsed() < DENIED_PAUSE);
        let mut s = lock(&shared.state);
        if denied.contains_key(&ip) || s.ask.is_some() {
            say(&[2]);
            return None;
        }
        s.answer = None;
        s.ask = Some(Ask {
            id,
            name: name.clone(),
            ip: ip_text.clone(),
            number: format!("{number:06}"),
        });
    }
    let mut msg = vec![3];
    msg.extend_from_slice(&number.to_le_bytes());
    let mut allowed = say(&msg);
    let asked = Instant::now();
    while allowed {
        if let Some(a) = lock(&shared.state).answer {
            allowed = a;
            break;
        }
        if shared.stop.load(Relaxed) || asked.elapsed() > ANSWER_WITHIN {
            allowed = false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    lock(&shared.state).ask = None;
    if !allowed {
        lock(&shared.denied).insert(ip, Instant::now());
        say(&[2]);
        return None;
    }
    let device = Device {
        token: new_token()?,
        ip: ip_text,
        name,
    };
    {
        let mut d = lock(&shared.devices);
        d.push(device.clone());
        let _ = store::save_paired(&d); // not saved: it must be paired again next time
    }
    let msg: Vec<u8> = [&[1], device.token.as_bytes()].concat();
    (say(&msg) && say(&[4])).then_some(device)
}

fn still_paired(shared: &Shared, d: &Device) -> bool {
    lock(&shared.devices).iter().any(|x| x.token == d.token)
}

// ---- a phone's browser controls this PC ----

fn serve_remote(tcp: TcpStream, ip: IpAddr, shared: &Shared) {
    let limits = tungstenite::protocol::WebSocketConfig::default()
        .max_message_size(Some(MAX_WS_IN_BYTES))
        .max_frame_size(Some(MAX_WS_IN_BYTES));
    let Ok(mut sock) = tungstenite::accept_with_config(tcp, Some(limits)) else {
        return;
    };
    let Ok(Message::Binary(hello)) = sock.read() else {
        return;
    };
    let mut say = |m: &[u8]| sock.send(Message::binary(m.to_vec())).is_ok();
    let Some(device) = admit(shared, ip, &hello, &mut say) else {
        return;
    };
    let id = shared.ids.fetch_add(1, Relaxed);
    (lock(&shared.state).active).push((id, device.name.clone()));
    let asked = Instant::now();
    while !shared.bar_up.load(Relaxed) && asked.elapsed() < BAR_WITHIN {
        std::thread::sleep(Duration::from_millis(20));
    }
    control(&mut sock, shared, &device);
    lock(&shared.state).active.retain(|(i, _)| *i != id);
    let _ = sock.send(Message::binary(vec![5]));
    let _ = sock.close(None);
    let _ = sock.flush();
}

/// Until the phone is gone, or the bar, the pairing or the whole access is.
fn control(sock: &mut WebSocket<TcpStream>, shared: &Shared, device: &Device) {
    let _ = (sock.get_ref()).set_read_timeout(Some(Duration::from_millis(5)));
    platform::keep_awake();
    let _watching = shared.cast.watch();
    let mut injector = Injector::default(); // lets go of all keys at the end
    let (mut ahead, mut seen) = (0u32, 0);
    let mut heard = Instant::now();
    let (sound_tx, sound) = mpsc::sync_channel::<Vec<u8>>(SOUND_QUEUE);
    let mut tap = None;
    while !shared.stop.load(Relaxed)
        && shared.bar_up.load(Relaxed)
        && heard.elapsed() < DEAD_AFTER
        && still_paired(shared, device)
    {
        match sock.read() {
            Ok(Message::Binary(m)) => {
                heard = Instant::now();
                match m.first() {
                    Some(2) => ahead = ahead.saturating_sub(1),
                    Some(3) => {
                        if let Some(i) = decode_input(&m[1..]) {
                            injector.monitor = shared.cast.monitor.get();
                            injector.play(i);
                        }
                    }
                    Some(7) => shared.cast.monitor.next(),
                    Some(8) => {
                        let tx = sound_tx.clone();
                        // full: the network stalls, so this bit is lost
                        let push = move |s| {
                            !matches!(tx.try_send(s), Err(mpsc::TrySendError::Disconnected(_)))
                        };
                        tap = (m.get(1) == Some(&1)).then(|| Tap::start(push));
                    }
                    Some(16) => {
                        for reply in clipboard(shared, device) {
                            if sock.send(Message::binary(reply)).is_err() {
                                return;
                            }
                        }
                    }
                    Some(17) => {
                        let text = String::from_utf8_lossy(&m[1..]);
                        if clip::set_text(&text).is_ok() {
                            const CTRL: u16 = 0x11;
                            injector.play(Input::Key(CTRL, true));
                            injector.play(Input::Shortcut('v', true));
                            injector.play(Input::Shortcut('v', false));
                            injector.play(Input::Key(CTRL, false));
                        }
                    }
                    _ => {}
                }
                continue; // all waiting input first, then pictures
            }
            Ok(Message::Close(_)) => return,
            Ok(_) => {}
            Err(e) if is_timeout(&e) => {}
            Err(_) => return,
        }
        while let Ok(s) = sound.try_recv() {
            if tap.is_some() && sock.send(Message::binary(s)).is_err() {
                return;
            }
        }
        if ahead < PICTURES_AHEAD
            && let Next::Picture(n, p) = shared.cast.next(seen, Duration::from_millis(10))
        {
            (seen, ahead) = (n, ahead + 1);
            if sock.send(Message::Binary(Bytes::clone(&p))).is_err() {
                return;
            }
        }
    }
}

/// What is copied on this PC, as messages for the phone.
fn clipboard(shared: &Shared, device: &Device) -> Vec<Vec<u8>> {
    let say = |kind: u8, text: &str| [&[kind], text.as_bytes()].concat();
    let (files, ip) = match clip::get() {
        Ok(Clip::Text(t)) => return vec![say(16, &t)],
        Ok(Clip::Files(f)) if !f.is_empty() => (f, device.ip.parse()),
        Ok(_) => {
            return vec![say(
                18,
                "Nothing usable is copied on the PC (folders: zip them first).",
            )];
        }
        Err(e) => return vec![say(18, &format!("The PC's clipboard is busy: {e}"))],
    };
    let Ok(ip) = ip else { return Vec::new() };
    (files.into_iter())
        .filter_map(|f| {
            let name = f.file_name()?.to_string_lossy().into_owned();
            Some(say(17, &(shared.offer(f, ip, false)? + &name)))
        })
        .collect()
}

// ---- this PC controls an Android phone ----

pub struct PhoneLink {
    pub id: u64,
    pub name: String,
    tcp: TcpStream,
    writing: Mutex<()>,
    picture: Mutex<Picture>,
    version: AtomicU64,
}

impl PhoneLink {
    fn send(&self, msg: &[u8]) -> io::Result<()> {
        let mut out = (msg.len() as u32).to_le_bytes().to_vec();
        out.extend_from_slice(msg);
        let _one = lock(&self.writing);
        (&self.tcp).write_all(&out)
    }

    /// Calls `f` with the picture if it changed since `seen`, and updates `seen`.
    pub fn picture(&self, seen: &mut u64, f: impl FnOnce(&Picture)) {
        let v = self.version.load(Relaxed);
        if v != *seen {
            *seen = v;
            f(&lock(&self.picture));
        }
    }

    /// A finger along `path` (0..=65535 from left/top) for `ms`; one point is a tap.
    pub fn touch(&self, path: &[(u16, u16)], ms: u32) {
        let mut m = vec![11];
        m.extend_from_slice(&ms.to_le_bytes());
        for (x, y) in path {
            m.extend_from_slice(&x.to_le_bytes());
            m.extend_from_slice(&y.to_le_bytes());
        }
        let _ = self.send(&m);
    }

    /// 1 Back, 2 Home, 3 recent apps, 4 notifications.
    pub fn button(&self, n: u8) {
        let _ = self.send(&[12, n]);
    }

    pub fn text(&self, c: char) {
        let mut m = vec![13];
        m.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        let _ = self.send(&m);
    }

    pub fn erase(&self) {
        let _ = self.send(&[14]);
    }

    pub fn enter(&self) {
        let _ = self.send(&[15]);
    }

    pub fn close(&self) {
        let _ = self.tcp.shutdown(Shutdown::Both);
    }
}

fn read_message(tcp: &mut TcpStream) -> io::Result<Vec<u8>> {
    let mut len = [0; 4];
    tcp.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_PICTURE_BYTES {
        return Err(io::Error::other("message too large"));
    }
    let mut m = vec![0; len];
    tcp.read_exact(&mut m)?;
    Ok(m)
}

fn serve_phone(mut tcp: TcpStream, ip: IpAddr, shared: &Shared) {
    let (Ok(hello), Ok(out)) = (read_message(&mut tcp), tcp.try_clone()) else {
        return;
    };
    if hello.len() > MAX_IN_BYTES {
        return;
    }
    let mut link = PhoneLink {
        id: shared.ids.fetch_add(1, Relaxed),
        name: String::new(),
        tcp: out,
        writing: Mutex::default(),
        picture: Mutex::default(),
        version: AtomicU64::new(0),
    };
    if lock(&shared.state).phone.is_some() {
        let _ = link.send(&[2]); // one phone at a time
        return;
    }
    let Some(device) = admit(shared, ip, &hello, &mut |m| link.send(m).is_ok()) else {
        return;
    };
    link.name = device.name.clone();
    let link = Arc::new(link);
    lock(&shared.state).phone = Some(link.clone());
    let _ = tcp.set_read_timeout(Some(DEAD_AFTER));
    while !shared.stop.load(Relaxed) && still_paired(shared, &device) {
        let Ok(m) = read_message(&mut tcp) else { break };
        if m.first() == Some(&6) {
            let Some(p) = Picture::from_jpeg(&m[1..]) else {
                break;
            };
            *lock(&link.picture) = p;
            link.version.fetch_add(1, Relaxed);
            if link.send(&[10]).is_err() {
                break;
            }
        }
    }
    let _ = link.send(&[5]);
    let _ = tcp.shutdown(Shutdown::Both);
    let mut s = lock(&shared.state);
    if s.phone.as_ref().is_some_and(|p| p.id == link.id) {
        s.phone = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_tailscale_addresses() {
        let ip = |s: &str| is_tailscale(s.parse().unwrap());
        assert!(ip("100.64.0.1") && ip("100.127.255.254"));
        assert!(!ip("100.128.0.1") && !ip("100.63.0.1") && !ip("192.168.1.5"));
    }

    #[test]
    fn names_in_urls() {
        assert_eq!(from_url("a%20b%C3%A9.txt"), "a bé.txt");
        assert_eq!(from_url("100%"), "100%");
        assert_eq!(from_url(&to_url("ü 1/2.pdf")), "ü 1/2.pdf");
    }

    #[test]
    fn tokens() {
        let (a, b) = (new_token().unwrap(), new_token().unwrap());
        assert_eq!(a.len(), TOKEN_CHARS);
        assert!(same(&a, &a) && !same(&a, &b) && !same(&a, &a[1..]));
    }

    /// Sends one request to `serve_http` over a real connection and returns the answer.
    fn request(shared: &Shared, text: &str) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut c = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        c.write_all(text.as_bytes()).unwrap();
        let (mut s, from) = l.accept().unwrap();
        serve_http(&mut s, from.ip(), shared);
        drop(s);
        let mut out = Vec::new();
        let _ = c.read_to_end(&mut out);
        String::from_utf8_lossy(&out).into_owned()
    }

    #[test]
    fn folder_for_paired_devices_only() {
        let dir = std::env::temp_dir().join(format!("bluesync-access-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a.mp3"), "0123456789").unwrap();
        std::fs::write(dir.join("a.html"), "<script>").unwrap();
        let token = new_token().unwrap();
        let shared = Shared {
            stop: AtomicBool::new(false),
            bar_up: AtomicBool::new(false),
            connections: AtomicUsize::new(0),
            ids: AtomicU64::new(1),
            state: Mutex::default(),
            devices: Mutex::new(vec![Device {
                token: token.clone(),
                ip: "127.0.0.1".into(),
                name: "Phone".into(),
            }]),
            denied: Mutex::default(),
            cast: Arc::default(),
            offers: Mutex::default(),
            folder: Mutex::new(Some(dir.clone())),
        };
        let get = |url: &str, more: &str| {
            request(
                &shared,
                &format!("GET {url} HTTP/1.1\r\nX-Token: {token}\r\n{more}\r\n"),
            )
        };
        let body = |r: &str| r.split_once("\r\n\r\n").unwrap().1.to_string();

        let stranger = request(&shared, "GET /folder?path= HTTP/1.1\r\n\r\n");
        assert!(stranger.starts_with("HTTP/1.1 403") && !stranger.contains("a.mp3"));
        let all = get("/folder?path=", "");
        assert!(all.contains("\ta.mp3\n") && all.contains("d\t"));
        assert!(get("/folder?path=..%2F", "").starts_with("HTTP/1.1 404"));

        let id = body(&get("/folder/get?path=a.mp3", ""));
        let r = get(&format!("/file/{id}?open"), "Range: bytes=2-4\r\n");
        assert!(r.starts_with("HTTP/1.1 206") && r.contains("bytes 2-4/10"));
        assert!(r.contains("audio/mpeg") && body(&r) == "234");
        let html = body(&get("/folder/get?path=a.html", ""));
        assert!(get(&format!("/file/{html}?open"), "").contains("attachment"));

        let post = |url: &str, token: &str| {
            let r =
                format!("POST {url} HTTP/1.1\r\nX-Token: {token}\r\nContent-Length: 3\r\n\r\nnew");
            request(&shared, &r)
        };
        let r = post("/folder?path=&name=a.mp3", &token);
        assert!(r.contains("a (2).mp3 is on the PC"), "{r}");
        assert_eq!(std::fs::read(dir.join("a.mp3")).unwrap(), b"0123456789");
        assert_eq!(std::fs::read(dir.join("a (2).mp3")).unwrap(), b"new");
        post("/folder?path=sub&name=..%2Fb.txt", &token);
        assert!(dir.join("sub").join("b.txt").exists() && !dir.join("b.txt").exists());
        post("/folder?path=&name=c.txt", "wrong");
        assert!(!dir.join("c.txt").exists());

        shared.share_folder(None);
        assert!(get(&format!("/file/{id}"), "").starts_with("HTTP/1.1 404"));
        assert!(get("/folder?path=", "").starts_with("HTTP/1.1 404"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
