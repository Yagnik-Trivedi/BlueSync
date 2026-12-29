//! Theater-mode network sender: UDP audio + ping/pong for desktop receivers, an HTTP
//! page + WebSocket for browser receivers, and a once-a-second discovery beacon.

use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use net::proto::{self, FRAMES_PER_PACKET as FPP, Msg};
use net::{AUDIO_PORT, BEACON_PORT, HTTP_PORT};

use crate::cast::{self, Cast, Next};
use crate::platform;

const RECEIVER_HTML: &str = include_str!("receiver.html");
const SHARED_CSS: &str = include_str!("shared.css");
const SHARED_JS: &str = include_str!("shared.js");
const ALIVE: Duration = Duration::from_secs(5);
/// Upper bound on the network delay a slow phone can push everyone to.
const MAX_NET_DELAY_MS: u32 = 1500;
/// Packets waiting for one browser (≈2 s); a phone that stalls longer loses audio
/// instead of filling the laptop's memory.
const WS_QUEUE: usize = 400;
const WS_WRITE_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_NAME_CHARS: usize = 40;
const MAX_NOTE_CHARS: usize = 200;
/// Anyone on a shared Wi-Fi can open the page, so pop-ups are limited to about 3 a second.
pub(crate) const NOTE_EVERY: Duration = Duration::from_millis(300);
const MAX_UNREAD_NOTES: usize = 20;
/// Largest message a browser may send (pings and notes are far smaller).
const WS_MAX_IN_BYTES: usize = 4096;
/// After a wrong room code, that address is ignored this long: trying all million codes
/// would take 11 days.
const WRONG_CODE_PAUSE: Duration = Duration::from_secs(1);
/// A browser connection must send the right code within this time.
const JOIN_WITHIN: Duration = Duration::from_secs(10);
/// Pictures on their way to one phone: two hide the network's round trip.
const PICTURES_AHEAD: u32 = 2;
const REFRESH_IPS_EVERY: Duration = Duration::from_secs(5);
const HOTSPOT_IP: Ipv4Addr = Ipv4Addr::new(192, 168, 137, 1); // Windows hotspot, always
const SAME_PC_HTML: &str = "<!doctype html><meta charset=\"utf-8\"><title>BlueSync</title>\
    <h1>BlueSync</h1><p>Open this address on a phone or another computer. Playing it on this \
    laptop would be captured again and make an echo.</p>";

#[derive(Clone)]
pub struct ReceiverInfo {
    pub name: String,
    pub addr: String,
}

struct Seen {
    name: String,
    last: Instant,
    /// Browser on a WebSocket: gets audio over that socket, not UDP.
    ws: bool,
}

/// Receivers seen, and the network delay everyone plays at: the configured one, or more
/// when a receiver's audio output is too slow for it.
struct Net {
    gate: Mutex<Gate>,
    seen: Mutex<HashMap<SocketAddr, Seen>>,
    delay_ms: Arc<AtomicU32>,
    /// The laptop's addresses now; they change when it moves to another Wi-Fi.
    ips: Mutex<Vec<Ipv4Addr>>,
    ws: WsClients,
    /// Same socket as the audio, for sending notes to desktop receivers.
    udp: UdpSocket,
    last_note: Mutex<Option<Instant>>,
    /// Notes from receivers the app has not shown yet: (name, text).
    unread: Mutex<Vec<(String, String)>>,
    cast: Arc<Cast>,
}

type SeenMap = Arc<Net>;
type WsClients = Arc<Mutex<Vec<mpsc::SyncSender<Vec<u8>>>>>;

pub(crate) fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// Records a ping and returns the delay to announce in the pong.
fn mark_seen(net: &Net, from: SocketAddr, name: &str, need_ms: u32, ws: bool) -> u32 {
    let s = Seen {
        name: name.chars().take(MAX_NAME_CHARS).collect(),
        last: Instant::now(),
        ws,
    };
    let mut seen = lock(&net.seen);
    seen.retain(|_, s| s.last.elapsed() < ALIVE);
    seen.insert(from, s);
    let delay = net_delay(net.delay_ms.load(Relaxed), need_ms);
    net.delay_ms.store(delay, Relaxed);
    delay
}

/// The current delay, raised to a receiver's need (capped). Never lowered during a
/// session: every change is a gap on all devices, and a slow phone may just be
/// reconnecting. Stop and Start resets it.
fn net_delay(now_ms: u32, need_ms: u32) -> u32 {
    now_ms.max(need_ms.min(MAX_NET_DELAY_MS))
}

/// Six digits, new each time the app starts; the same after Stop and Start, so phones
/// can rejoin by themselves.
pub fn room_code() -> u32 {
    static CODE: OnceLock<u32> = OnceLock::new();
    *CODE.get_or_init(random_code)
}

/// 0..=999999. RandomState is seeded from the operating system's randomness.
pub(crate) fn random_code() -> u32 {
    (RandomState::new().build_hasher().finish() % 1_000_000) as u32
}

/// Lets receivers in by room code, and slows down guessing.
pub(crate) struct Gate {
    code: u32,
    wrong: HashMap<IpAddr, Instant>,
}

impl Gate {
    pub(crate) fn new(code: u32) -> Gate {
        let wrong = HashMap::new();
        Gate { code, wrong }
    }

    /// `Some(true)`: right code. `Some(false)`: wrong. `None`: guessed wrong a moment
    /// ago, so this try doesn't count, right or wrong.
    pub(crate) fn check(&mut self, ip: IpAddr, code: u32, now: Instant) -> Option<bool> {
        self.wrong.retain(|_, t| now - *t < WRONG_CODE_PAUSE);
        if self.wrong.contains_key(&ip) {
            return None;
        }
        if code != self.code {
            self.wrong.insert(ip, now);
        }
        Some(code == self.code)
    }
}

/// The page with the parts that several pages use.
pub(crate) fn with_shared(html: &str) -> String {
    html.replace("/*shared.css*/", SHARED_CSS)
        .replace("/*shared.js*/", SHARED_JS)
}

/// Single line, limited length; `None` if nothing is left.
pub(crate) fn clean_note(text: &str) -> Option<String> {
    let line: String = (text.chars().take(MAX_NOTE_CHARS))
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let line = line.trim();
    (!line.is_empty()).then(|| line.to_string())
}

/// Pops a note up on every receiver; returns how many there are.
fn broadcast(net: &Net, name: &str, text: &str) -> usize {
    let mut out = Vec::new();
    proto::encode_note(&mut out, now_us() as u32, name, text);
    for tx in lock(&net.ws).iter() {
        let _ = tx.try_send(out.clone());
    }
    let seen = lock(&net.seen);
    let alive = || seen.iter().filter(|(_, s)| s.last.elapsed() < ALIVE);
    for (a, _) in alive().filter(|(_, s)| !s.ws) {
        for _ in 0..proto::NOTE_COPIES {
            let _ = net.udp.send_to(&out, a);
        }
    }
    alive().count()
}

/// A receiver sent a note: pass it on to everyone (the author included, as a receipt).
fn on_note(net: &Net, from: SocketAddr, text: &str) {
    let Some(name) = lock(&net.seen).get(&from).map(|s| s.name.clone()) else {
        return; // never pinged: not one of our receivers
    };
    let Some(text) = clean_note(text) else {
        return;
    };
    {
        // also drops the extra UDP copies, which arrive together
        let mut last = lock(&net.last_note);
        if last.is_some_and(|t| t.elapsed() < NOTE_EVERY) {
            return;
        }
        *last = Some(Instant::now());
    }
    broadcast(net, &name, &text);
    let mut unread = lock(&net.unread);
    if unread.len() < MAX_UNREAD_NOTES {
        unread.push((name, text));
    }
}

pub struct Sender {
    /// Current network delay (ms): what local outputs must match in Theater mode.
    pub delay_ms: Arc<AtomicU32>,
    seen: SeenMap,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl Sender {
    /// Receiver page addresses with the room code, most likely one first.
    pub fn urls(&self) -> Vec<String> {
        (lock(&self.seen.ips).iter())
            .map(|ip| format!("http://{ip}:{HTTP_PORT}/#{:06}", room_code()))
            .collect()
    }

    /// Pops `text` up on every receiver; returns how many there are.
    pub fn send_note(&self, name: &str, text: &str) -> usize {
        clean_note(text).map_or(0, |t| broadcast(&self.seen, name, &t))
    }

    /// (name, text) of notes that came in since the last call.
    pub fn take_notes(&self) -> Vec<(String, String)> {
        std::mem::take(&mut lock(&self.seen.unread))
    }

    /// The laptop's screen on the phones; off until switched on.
    pub fn cast(&self) -> &Arc<Cast> {
        &self.seen.cast
    }

    pub fn receivers(&self) -> Vec<ReceiverInfo> {
        lock(&self.seen.seen)
            .iter()
            .filter(|(_, s)| s.last.elapsed() < ALIVE)
            .map(|(a, s)| ReceiverInfo {
                name: s.name.clone(),
                addr: a.to_string(),
            })
            .collect()
    }

    pub fn stop(mut self) {
        self.stop.store(true, Relaxed);
        self.seen.cast.set_on(false);
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

pub(crate) fn now_us() -> i64 {
    platform::qpc_100ns() / 10
}

/// The laptop's addresses, most likely one for phones first: the Windows hotspot when it
/// is on, the default route, then every other network (a VPN can own the default route,
/// and a hotspot without internet may have none).
pub(crate) fn local_ips() -> Vec<Ipv4Addr> {
    let mut ips = Vec::new();
    if UdpSocket::bind((HOTSPOT_IP, 0)).is_ok() {
        ips.push(HOTSPOT_IP);
    }
    let route = UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| s.connect("8.8.8.8:80").map(|_| s)) // no packet is sent
        .and_then(|s| s.local_addr());
    let host = std::env::var("COMPUTERNAME").unwrap_or_default();
    let named = (host.as_str(), 0).to_socket_addrs();
    for a in route.into_iter().chain(named.into_iter().flatten()) {
        if let IpAddr::V4(ip) = a.ip()
            && !(ip.is_loopback() || ip.is_link_local() || ip.is_unspecified())
            && !ips.contains(&ip)
        {
            ips.push(ip);
        }
    }
    ips
}

fn port_error(e: std::io::Error) -> std::io::Error {
    let text = format!("network port in use or blocked (is another BlueSync open?): {e}");
    std::io::Error::new(e.kind(), text)
}

pub fn start(
    mut frames: rtrb::Consumer<f32>,
    mut anchors: rtrb::Consumer<(u64, i64)>,
    rate: u32,
    delay_ms: f64,
) -> std::io::Result<Sender> {
    let ips = local_ips();
    if ips.is_empty() {
        let text = "not on any network: join any Wi-Fi (or turn on a hotspot) first";
        return Err(std::io::Error::other(text));
    }
    let stop = Arc::new(AtomicBool::new(false));
    let delay_ms = Arc::new(AtomicU32::new(delay_ms as u32));
    let udp = UdpSocket::bind(("0.0.0.0", AUDIO_PORT)).map_err(port_error)?;
    udp.set_nonblocking(true)?; // the loop below sleeps 2 ms; Windows' own timeouts are coarser
    let ws: WsClients = Arc::default();
    let seen: SeenMap = Arc::new(Net {
        gate: Mutex::new(Gate::new(room_code())),
        seen: Mutex::default(),
        delay_ms: delay_ms.clone(),
        ips: Mutex::new(ips),
        ws: ws.clone(),
        udp: udp.try_clone()?,
        last_note: Mutex::default(),
        unread: Mutex::default(),
        cast: Arc::default(),
    });
    let beacon = UdpSocket::bind("0.0.0.0:0")?;
    beacon.set_broadcast(true)?;
    let listener = TcpListener::bind(("0.0.0.0", HTTP_PORT)).map_err(port_error)?;
    listener.set_nonblocking(true)?;

    let mut threads = Vec::new();
    {
        let (stop, seen, ws) = (stop.clone(), seen.clone(), ws.clone());
        threads.push(std::thread::spawn(move || {
            let mut buf = [0u8; 1500];
            let mut out = Vec::with_capacity(1500);
            let mut chunk = [0f32; FPP * 2];
            let (mut pos, mut anchor) = (0u64, None::<(u64, i64)>);
            let mut last_beacon = Instant::now() - Duration::from_secs(2);
            while !stop.load(Relaxed) {
                while let Ok((n, from)) = udp.recv_from(&mut buf) {
                    match proto::decode(&buf[..n]) {
                        Some(Msg::Ping {
                            t_us,
                            need_ms,
                            code,
                            name,
                        }) => {
                            let ok = lock(&seen.gate).check(from.ip(), code, Instant::now());
                            if ok == Some(true) {
                                let delay = mark_seen(&seen, from, name, need_ms, false);
                                proto::encode_pong(&mut out, t_us, now_us(), delay);
                                let _ = udp.send_to(&out, from);
                            } else if ok == Some(false) {
                                let _ = udp.send_to(proto::DENIED, from);
                            }
                        }
                        Some(Msg::Note { text, .. }) => on_note(&seen, from, text),
                        _ => {}
                    }
                }
                while let Ok(a) = anchors.pop() {
                    anchor = Some(a);
                }
                while frames.slots() >= FPP * 2 {
                    for s in chunk.iter_mut() {
                        *s = frames.pop().unwrap_or(0.0);
                    }
                    let Some((apos, atime)) = anchor else {
                        pos += FPP as u64;
                        continue;
                    };
                    let time = atime + (pos as i64 - apos as i64) * 1_000_000 / rate as i64;
                    proto::encode_audio(&mut out, pos, time, rate, &chunk);
                    pos += FPP as u64;
                    let targets: Vec<SocketAddr> = lock(&seen.seen)
                        .iter()
                        .filter(|(_, s)| !s.ws && s.last.elapsed() < ALIVE)
                        .map(|(a, _)| *a)
                        .collect();
                    for a in targets {
                        let _ = udp.send_to(&out, a);
                    }
                    lock(&ws).retain(|tx| {
                        let sent = tx.try_send(out.clone());
                        !matches!(sent, Err(mpsc::TrySendError::Disconnected(_)))
                    });
                }
                if last_beacon.elapsed() >= Duration::from_secs(1) {
                    last_beacon = Instant::now();
                    let _ = beacon.send_to(proto::BEACON, (Ipv4Addr::BROADCAST, BEACON_PORT));
                    // ponytail: assumes /24 networks; others still get the broadcast above
                    for ip in lock(&seen.ips).iter() {
                        let [a, b, c, _] = ip.octets();
                        let dst = (Ipv4Addr::new(a, b, c, 255), BEACON_PORT);
                        let _ = beacon.send_to(proto::BEACON, dst);
                    }
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }));
    }
    {
        let (stop, seen, ws) = (stop.clone(), seen.clone(), ws.clone());
        threads.push(std::thread::spawn(move || {
            let mut last_refresh = Instant::now();
            while !stop.load(Relaxed) {
                if last_refresh.elapsed() >= REFRESH_IPS_EVERY {
                    let ips = local_ips();
                    if !ips.is_empty() {
                        *lock(&seen.ips) = ips;
                    }
                    last_refresh = Instant::now();
                }
                match listener.accept() {
                    Ok((s, from)) => {
                        let (stop, seen, ws) = (stop.clone(), seen.clone(), ws.clone());
                        std::thread::spawn(move || serve(s, from, &stop, &seen, &ws));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(50)),
                }
            }
        }));
    }
    Ok(Sender {
        delay_ms,
        seen,
        stop,
        threads,
    })
}

/// One TCP connection: the receiver page, or a WebSocket carrying the UDP protocol.
fn serve(mut s: TcpStream, from: SocketAddr, stop: &AtomicBool, seen: &SeenMap, ws: &WsClients) {
    let _ = s.set_nonblocking(false);
    let _ = s.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = s.set_write_timeout(Some(WS_WRITE_TIMEOUT));
    let same_pc = s.local_addr().is_ok_and(|a| a.ip() == from.ip());
    let mut head = [0u8; 2048];
    let n = s.peek(&mut head).unwrap_or(0);
    if n == 0 {
        return; // browsers open spare connections they never use
    }
    let head = String::from_utf8_lossy(&head[..n]).to_ascii_lowercase();
    let apk = std::env::current_exe()
        .ok()
        .map(|p| p.with_file_name("BlueSync.apk"));
    let apk = apk.filter(|p| p.is_file());
    if !head.contains("upgrade: websocket") {
        let mut req = [0u8; 2048];
        let _ = s.read(&mut req);
        if head.starts_with("get /app.apk") {
            // The Android app, if it was shipped next to the program.
            let file = apk.and_then(|p| std::fs::read(p).ok()).unwrap_or_default();
            let status = if file.is_empty() {
                "404 Not Found"
            } else {
                "200 OK"
            };
            let reply = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/vnd.android.package-archive\r\nContent-Disposition: attachment; filename=\"BlueSync.apk\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                file.len()
            );
            let _ = s.write_all(reply.as_bytes());
            let _ = s.write_all(&file);
            return;
        }
        let page = if same_pc { SAME_PC_HTML } else { RECEIVER_HTML };
        let page = with_shared(page).replace(
            "const hasApk = false;",
            if apk.is_some() {
                "const hasApk = true;"
            } else {
                "const hasApk = false;"
            },
        );
        // no-store: a phone must not keep the page of an older BlueSync version
        let reply = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        let _ = s.write_all(reply.as_bytes());
        return;
    }
    if same_pc {
        return;
    }
    let _ = s.set_nodelay(true);
    let limits = tungstenite::protocol::WebSocketConfig::default()
        .max_message_size(Some(WS_MAX_IN_BYTES))
        .max_frame_size(Some(WS_MAX_IN_BYTES));
    let Ok(mut sock) = tungstenite::accept_with_config(s, Some(limits)) else {
        return;
    };
    let _ = (sock.get_ref()).set_read_timeout(Some(Duration::from_millis(5)));
    if head.starts_with("get /screen") {
        serve_screen(sock, from, stop, seen);
        return;
    }
    let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(WS_QUEUE);
    let mut waiting = Some(tx); // gets audio and messages only after the right room code
    let connected = Instant::now();
    let mut out = Vec::new();
    while !stop.load(Relaxed) {
        if waiting.is_some() && connected.elapsed() > JOIN_WITHIN {
            break;
        }
        match sock.read() {
            Ok(tungstenite::Message::Binary(b)) => match proto::decode(&b) {
                Some(Msg::Ping {
                    t_us,
                    need_ms,
                    code,
                    name,
                }) => {
                    // the lock must be released before the slow socket calls below
                    let ok = lock(&seen.gate).check(from.ip(), code, Instant::now());
                    match ok {
                        Some(true) => {}
                        Some(false) => {
                            let _ = sock.send(tungstenite::Message::binary(proto::DENIED));
                            let _ = sock.close(None);
                            let _ = sock.flush();
                            break;
                        }
                        None => continue,
                    }
                    if let Some(tx) = waiting.take() {
                        lock(ws).push(tx);
                    }
                    let delay = mark_seen(seen, from, name, need_ms, true);
                    proto::encode_pong(&mut out, t_us, now_us(), delay);
                    if sock
                        .send(tungstenite::Message::binary(out.clone()))
                        .is_err()
                    {
                        break;
                    }
                }
                Some(Msg::Note { text, .. }) => on_note(seen, from, text),
                _ => {}
            },
            Ok(tungstenite::Message::Close(_)) => break,
            Ok(_) => {}
            Err(e) if is_timeout(&e) => {}
            Err(_) => break,
        }
        while let Ok(pkt) = rx.try_recv() {
            if sock.send(tungstenite::Message::binary(pkt)).is_err() {
                return;
            }
        }
    }
}

pub(crate) fn is_timeout(e: &tungstenite::Error) -> bool {
    use std::io::ErrorKind::{TimedOut, WouldBlock};
    matches!(e, tungstenite::Error::Io(e) if matches!(e.kind(), WouldBlock | TimedOut))
}

/// Sends the laptop's screen to one phone (protocol: cast.rs). Its own connection, so that
/// a big picture never holds up the sound.
fn serve_screen(
    mut sock: tungstenite::WebSocket<TcpStream>,
    from: SocketAddr,
    stop: &AtomicBool,
    net: &Net,
) {
    let connected = Instant::now();
    let mut watching = None; // set by the right room code
    let (mut ahead, mut seen, mut shown) = (0u32, 0, false);
    let mut out = Vec::new();
    while !stop.load(Relaxed) {
        if watching.is_none() && connected.elapsed() > JOIN_WITHIN {
            return;
        }
        match sock.read() {
            Ok(tungstenite::Message::Binary(b)) => match proto::decode(&b) {
                Some(Msg::Ping { t_us, code, .. }) => {
                    let ok = lock(&net.gate).check(from.ip(), code, Instant::now());
                    match ok {
                        Some(true) => {
                            watching.get_or_insert_with(|| net.cast.watch());
                            proto::encode_pong(
                                &mut out,
                                t_us,
                                now_us(),
                                net.delay_ms.load(Relaxed),
                            );
                        }
                        Some(false) => out = proto::DENIED.to_vec(),
                        None => continue,
                    }
                    let sent = sock.send(tungstenite::Message::binary(out.clone()));
                    if sent.is_err() || ok == Some(false) {
                        let _ = sock.close(None);
                        let _ = sock.flush();
                        return;
                    }
                }
                _ => ahead = ahead.saturating_sub(1), // a picture arrived
            },
            Ok(tungstenite::Message::Close(_)) => return,
            Ok(_) => {}
            Err(e) if is_timeout(&e) => {}
            Err(_) => return,
        }
        if watching.is_none() {
            continue;
        }
        let msg = match net.cast.next(seen, Duration::from_millis(10)) {
            Next::Off if shown => {
                shown = false;
                tungstenite::Bytes::from_static(cast::OFF)
            }
            Next::Picture(number, p) if ahead < PICTURES_AHEAD => {
                (seen, shown) = (number, true);
                ahead += 1;
                p
            }
            _ => continue,
        };
        if sock.send(tungstenite::Message::Binary(msg)).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Gate, WRONG_CODE_PAUSE, clean_note, net_delay};
    use std::{net::IpAddr, time::Instant};

    #[test]
    fn gate_checks_the_code_and_slows_guessing() {
        let mut g = Gate::new(1234);
        let (a, b): (IpAddr, IpAddr) = ([10, 0, 0, 1].into(), [10, 0, 0, 2].into());
        let t = Instant::now();
        assert_eq!(g.check(a, 1, t), Some(false));
        assert_eq!(g.check(a, 1234, t), None); // too soon after a wrong one
        assert_eq!(g.check(b, 1234, t), Some(true)); // others are not affected
        assert_eq!(g.check(a, 1234, t + WRONG_CODE_PAUSE), Some(true));
    }

    #[test]
    fn notes_are_one_short_line() {
        assert_eq!(clean_note(" a\nb ").as_deref(), Some("a b"));
        assert_eq!(clean_note(" \n"), None);
        assert_eq!(clean_note(&"é".repeat(999)).unwrap().chars().count(), 200);
    }

    #[test]
    fn slowest_receiver_sets_the_delay() {
        assert_eq!(net_delay(250, 0), 250);
        assert_eq!(net_delay(250, 520), 520);
        assert_eq!(net_delay(520, 300), 520); // never lowered
        assert_eq!(net_delay(250, 9000), 1500);
    }
}
