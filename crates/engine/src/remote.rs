//! Screen sharing and remote control between two PCs, only with the consent of the
//! person at the shared PC.
//!
//! 1. The sharing PC (`Host`) shows a one-time code. It listens only while waiting for one
//!    helper, and stops after `MAX_WRONG_CODES` wrong codes.
//! 2. The helper (`Viewer`) enters the code. SPAKE2 turns it into a strong shared key
//!    without revealing it, so neither listening in nor guessing offline works; Noise
//!    (NNpsk0) then encrypts everything.
//! 3. The person at the sharing PC is asked who may see, or also control, the screen.
//!    Nothing is captured before they agree; no answer means no.
//!
//! Messages (inside the encryption), first byte = type:
//!   helper → host: Hello 1|control u8|name   Ack 2   Input 3|…   Next monitor 7   Sound 8|on
//!                  Get clipboard 16
//!   host → helper: Granted 1|control u8   Denied 2   Frame 3|w u16|h u16|{x u16|y u16|len u32|jpeg}…

use std::io::{self, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant};

use snow::StatelessTransportState;
use spake2::{Ed25519Group, Identity, Password, Spake2};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;

use crate::clip::{self, Clip, Saving};
use crate::screen::{Grabber, Injector, Input, Monitor};
use crate::sound::{Player, Tap};

const PORT: u16 = 49403;
const NOISE: &str = "Noise_NNpsk0_25519_ChaChaPoly_BLAKE2s";
const MAX_WRONG_CODES: u32 = 3;
const HANDSHAKE_WITHIN: Duration = Duration::from_secs(10);
const ANSWER_WITHIN: Duration = Duration::from_secs(60);
/// The other side sends at least a keep-alive this often...
const ALIVE_EVERY: Duration = Duration::from_secs(2);
/// ...so silence for this long means it is gone.
const DEAD_AFTER: Duration = Duration::from_secs(8);
const FRAME_EVERY: Duration = Duration::from_millis(33);
const TILE: usize = 128;
const JPEG_QUALITY: u8 = 80;
const MAX_SIDE: usize = 16_384;
const MAX_MESSAGE: usize = 64 << 20;
/// Largest plaintext in one Noise packet (65535 minus the 16-byte tag), minus our flag.
const CHUNK: usize = 65_535 - 16 - 1;
const MAX_NAME_CHARS: usize = 40;

type AnyError = Box<dyn std::error::Error + Send + Sync>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

// ---- encrypted connection ----

struct Channel {
    tcp: TcpStream,
    noise: Arc<StatelessTransportState>,
}

struct Sender {
    ch: Channel,
    nonce: u64,
}

struct Receiver {
    ch: Channel,
    nonce: u64,
}

fn write_packet(tcp: &mut TcpStream, data: &[u8]) -> io::Result<()> {
    let mut out = Vec::with_capacity(2 + data.len());
    out.extend_from_slice(&(data.len() as u16).to_le_bytes());
    out.extend_from_slice(data);
    tcp.write_all(&out)
}

fn read_packet(tcp: &mut TcpStream) -> io::Result<Vec<u8>> {
    let mut len = [0; 2];
    tcp.read_exact(&mut len)?;
    let mut data = vec![0; u16::from_le_bytes(len) as usize];
    tcp.read_exact(&mut data)?;
    Ok(data)
}

/// Agrees on keys from the one-time code. Fails if the codes differ.
fn handshake(mut tcp: TcpStream, code: &str, host: bool) -> Result<(Sender, Receiver), AnyError> {
    tcp.set_nodelay(true)?;
    tcp.set_read_timeout(Some(HANDSHAKE_WITHIN))?;
    tcp.set_write_timeout(Some(DEAD_AFTER))?;
    let password = Password::new(code.as_bytes());
    let (helper_id, host_id) = (
        Identity::new(b"bluesync-helper"),
        Identity::new(b"bluesync-host"),
    );
    let (spake, ours) = if host {
        Spake2::<Ed25519Group>::start_b(&password, &helper_id, &host_id)
    } else {
        Spake2::<Ed25519Group>::start_a(&password, &helper_id, &host_id)
    };
    write_packet(&mut tcp, &ours)?;
    let theirs = read_packet(&mut tcp)?;
    let key = (spake.finish(&theirs)).map_err(|_| "the other side is not a BlueSync PC")?;
    let key: [u8; 32] = key.as_slice().try_into()?;

    let builder = snow::Builder::new(NOISE.parse()?).psk(0, &key)?;
    let mut buf = vec![0; 1024];
    let noise = if host {
        let mut hs = builder.build_responder()?;
        let first = read_packet(&mut tcp)?;
        hs.read_message(&first, &mut buf)
            .map_err(|_| "wrong code")?;
        let n = hs.write_message(&[], &mut buf)?;
        write_packet(&mut tcp, &buf[..n])?;
        hs
    } else {
        let mut hs = builder.build_initiator()?;
        let n = hs.write_message(&[], &mut buf)?;
        write_packet(&mut tcp, &buf[..n])?;
        // The host hangs up on a wrong code.
        let reply = read_packet(&mut tcp).map_err(|_| "wrong code, or the other PC stopped")?;
        hs.read_message(&reply, &mut buf)
            .map_err(|_| "wrong code")?;
        hs
    };
    let noise = Arc::new(noise.into_stateless_transport_mode()?);
    let ch = |tcp| Channel {
        tcp,
        noise: noise.clone(),
    };
    Ok((
        Sender {
            ch: ch(tcp.try_clone()?),
            nonce: 0,
        },
        Receiver {
            ch: ch(tcp),
            nonce: 0,
        },
    ))
}

impl Sender {
    fn send(&mut self, msg: &[u8]) -> Result<(), AnyError> {
        let mut chunks = msg.chunks(CHUNK).peekable();
        let mut buf = vec![0; 65_535];
        while let Some(c) = chunks.next() {
            let mut plain = Vec::with_capacity(1 + c.len());
            plain.push(chunks.peek().is_some() as u8); // more follows?
            plain.extend_from_slice(c);
            let n = (self.ch.noise).write_message(self.nonce, &plain, &mut buf)?;
            self.nonce += 1;
            write_packet(&mut self.ch.tcp, &buf[..n])?;
        }
        Ok(())
    }
}

impl Receiver {
    fn receive(&mut self) -> Result<Vec<u8>, AnyError> {
        let mut msg = Vec::new();
        let mut buf = vec![0; 65_535];
        loop {
            let packet = read_packet(&mut self.ch.tcp)?;
            // Also catches replayed, reordered or dropped packets: the nonce must match.
            let n = (self.ch.noise).read_message(self.nonce, &packet, &mut buf)?;
            self.nonce += 1;
            let (&more, data) = buf[..n].split_first().ok_or("empty packet")?;
            msg.extend_from_slice(data);
            if msg.len() > MAX_MESSAGE {
                return Err("message too large".into());
            }
            if more == 0 {
                return Ok(msg);
            }
        }
    }
}

pub(crate) fn clean_name(b: &[u8]) -> String {
    let name: String = (String::from_utf8_lossy(b).chars())
        .filter(|c| !c.is_control())
        .take(MAX_NAME_CHARS)
        .collect();
    if name.trim().is_empty() {
        "Someone".into()
    } else {
        name
    }
}

// ---- clipboard and files, both ways, only with control allowed ----
//   Text 17|utf-8   File 18|name, then Data 19|bytes…, then End 20

const FILE_CHUNK: usize = 512 * 1024;

/// Sends what is copied on this PC; returns what to tell the user.
fn send_clipboard(tx: &Mutex<Sender>) -> Result<String, AnyError> {
    let say = |kind: u8, data: &[u8]| lock(tx).send(&[&[kind], data].concat());
    let files = match clip::get()? {
        Clip::Text(t) => {
            say(17, t.as_bytes())?;
            return Ok("Text sent.".into());
        }
        Clip::Files(f) if !f.is_empty() => f,
        _ => return Ok("Nothing usable is copied (folders: zip them first).".into()),
    };
    for path in &files {
        let mut file = std::fs::File::open(path)?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        say(18, name.as_bytes())?;
        let mut buf = vec![0; FILE_CHUNK];
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            say(19, &buf[..n])?; // pictures and input get their turn between two pieces
        }
        say(20, &[])?;
    }
    Ok(format!("{} file(s) sent.", files.len()))
}

/// Receives what `send_clipboard` sends.
#[derive(Default)]
struct Incoming(Option<Saving>);

impl Incoming {
    /// Returns what to tell the user, if anything.
    fn take(&mut self, m: &[u8]) -> Option<String> {
        let (&kind, data) = m.split_first()?;
        let failed = |e: io::Error| Some(format!("File not saved: {e}"));
        match kind {
            17 => Some(match clip::set_text(&String::from_utf8_lossy(data)) {
                Ok(()) => "Text received: paste it with Ctrl+V.".into(),
                Err(e) => format!("Text not received: {e}"),
            }),
            18 => match Saving::new(&String::from_utf8_lossy(data)) {
                Ok(s) => {
                    self.0 = Some(s);
                    Some("Receiving a file…".into())
                }
                Err(e) => failed(e),
            },
            19 => {
                let r = self.0.as_mut()?.write(data);
                r.err().and_then(|e| {
                    self.0 = None;
                    failed(e)
                })
            }
            20 => match self.0.take()?.finish() {
                Ok(name) => Some(format!("{name} is in Downloads\\BlueSync.")),
                Err(e) => failed(e),
            },
            _ => None,
        }
    }
}

// ---- input messages ----

fn encode_input(i: Input) -> Vec<u8> {
    let (kind, a, b) = match i {
        Input::Move(x, y) => (0u8, x as u32, y as u32),
        Input::Button(n, down) => (1, n as u32, down as u32),
        Input::Wheel(x, y) => (2, x as u16 as u32, y as u16 as u32),
        Input::Key(vk, down) => (3, vk as u32, down as u32),
        Input::Char(c) => (4, c as u32, 0),
        Input::Shortcut(c, down) => (5, c as u32, down as u32),
        Input::ReleaseAll => (6, 0, 0),
    };
    let mut m = vec![3, kind];
    m.extend_from_slice(&a.to_le_bytes());
    m.extend_from_slice(&b.to_le_bytes());
    m
}

/// `m` without the leading message type.
pub(crate) fn decode_input(m: &[u8]) -> Option<Input> {
    let a = u32::from_le_bytes(m.get(1..5)?.try_into().ok()?);
    let b = u32::from_le_bytes(m.get(5..9)?.try_into().ok()?);
    Some(match m[0] {
        0 => Input::Move(a as u16, b as u16),
        1 => Input::Button(a as u8, b != 0),
        2 => Input::Wheel(a as u16 as i16, b as u16 as i16),
        3 => Input::Key(a as u16, b != 0),
        4 => Input::Char(char::from_u32(a)?),
        5 => Input::Shortcut(char::from_u32(a)?, b != 0),
        6 => Input::ReleaseAll,
        _ => return None,
    })
}

// ---- sharing PC ----

#[derive(Clone, Debug, PartialEq)]
pub enum HostState {
    /// Waiting for a helper to enter the code.
    Waiting,
    /// Someone has the code and asks to see (and control) this PC: call `answer`.
    Asking {
        name: String,
        addr: String,
        control: bool,
    },
    Sharing {
        name: String,
        control: bool,
    },
    Ended(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Answer {
    Deny,
    See,
    Control,
}

pub struct Host {
    pub code: String,
    state: Arc<Mutex<HostState>>,
    stop: Arc<AtomicBool>,
    conn: Arc<Mutex<Option<TcpStream>>>,
    answer: mpsc::Sender<Answer>,
}

impl Host {
    /// Starts waiting for one helper. Nothing is captured before `answer` allows it.
    pub fn start() -> io::Result<Host> {
        let listener = TcpListener::bind(("0.0.0.0", PORT))?;
        listener.set_nonblocking(true)?;
        let code = format!("{:06}", crate::sender::random_code());
        let state = Arc::new(Mutex::new(HostState::Waiting));
        let stop = Arc::new(AtomicBool::new(false));
        let conn = Arc::new(Mutex::new(None));
        let (answer, answers) = mpsc::channel();
        let host = Host {
            code: code.clone(),
            state: state.clone(),
            stop: stop.clone(),
            conn: conn.clone(),
            answer,
        };
        std::thread::spawn(move || {
            let r = host_thread(listener, &code, &state, &stop, &conn, &answers);
            let why = match r {
                _ if stop.load(Relaxed) => "Stopped.".to_string(),
                Ok(why) => why,
                Err(e) => format!("Ended: {e}"),
            };
            if let Some(c) = lock(&conn).take() {
                let _ = c.shutdown(Shutdown::Both);
            }
            stop.store(true, Relaxed);
            *lock(&state) = HostState::Ended(why);
        });
        Ok(host)
    }

    /// This PC's addresses for the helper to type, most likely one first.
    pub fn addresses() -> Vec<String> {
        (crate::sender::local_ips().iter())
            .map(|ip| ip.to_string())
            .collect()
    }

    pub fn state(&self) -> HostState {
        lock(&self.state).clone()
    }

    /// The decision of the person at this PC, after `HostState::Asking`.
    pub fn answer(&self, a: Answer) {
        let _ = self.answer.send(a);
    }

    /// Ends sharing at once.
    pub fn stop(&self) {
        self.stop.store(true, Relaxed);
        if let Some(c) = &*lock(&self.conn) {
            let _ = c.shutdown(Shutdown::Both);
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stop();
    }
}

fn host_thread(
    listener: TcpListener,
    code: &str,
    state: &Mutex<HostState>,
    stop: &Arc<AtomicBool>,
    conn: &Mutex<Option<TcpStream>>,
    answers: &mpsc::Receiver<Answer>,
) -> Result<String, AnyError> {
    let mut wrong = 0;
    let (mut tx, mut rx, from) = loop {
        if stop.load(Relaxed) {
            return Ok(String::new());
        }
        let Ok((tcp, from)) = listener.accept() else {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        tcp.set_nonblocking(false)?;
        *lock(conn) = Some(tcp.try_clone()?);
        match handshake(tcp, code, true) {
            Ok((tx, rx)) => break (tx, rx, from),
            Err(_) => wrong += 1,
        }
        if wrong >= MAX_WRONG_CODES {
            return Ok("Stopped after several wrong codes. Share again for a new code.".into());
        }
    };
    drop(listener); // one helper per code

    let hello = rx.receive()?;
    let (Some(1), Some(&wants)) = (hello.first(), hello.get(1)) else {
        return Err("unexpected message".into());
    };
    let (name, wants) = (clean_name(&hello[2..]), wants != 0);
    while answers.try_recv().is_ok() {} // an answer counts only after the question
    *lock(state) = HostState::Asking {
        name: name.clone(),
        addr: from.ip().to_string(),
        control: wants,
    };
    let asked = Instant::now();
    let answer = loop {
        match answers.recv_timeout(Duration::from_millis(200)) {
            Ok(a) => break a,
            Err(_) if stop.load(Relaxed) || asked.elapsed() > ANSWER_WITHIN => break Answer::Deny,
            Err(_) => {}
        }
    };
    if answer == Answer::Deny || stop.load(Relaxed) {
        let _ = tx.send(&[2]);
        return Ok(format!("{name} was not let in."));
    }
    let control = answer == Answer::Control && wants;
    tx.send(&[1, control as u8])?;
    *lock(state) = HostState::Sharing {
        name: name.clone(),
        control,
    };

    // Reads acknowledgements and input until the connection ends.
    let (ack_tx, acks) = mpsc::channel();
    rx.ch.tcp.set_read_timeout(Some(DEAD_AFTER))?;
    let stop2 = stop.clone();
    let tx = Arc::new(Mutex::new(tx));
    let tx2 = tx.clone();
    let monitor = Arc::new(Monitor::default());
    let monitor2 = monitor.clone();
    let reader = std::thread::spawn(move || {
        let mut injector = Injector::default(); // lets go of all keys when this ends
        let mut incoming = Incoming::default();
        let mut _tap = None;
        while let Ok(m) = rx.receive() {
            if stop2.load(Relaxed) {
                break;
            }
            match m.first() {
                Some(2) => {
                    let _ = ack_tx.send(());
                }
                Some(3) if control => {
                    if let Some(i) = decode_input(&m[1..]) {
                        injector.monitor = monitor2.get();
                        injector.play(i);
                    }
                }
                Some(7) => monitor2.next(),
                Some(8) => {
                    let tx = tx2.clone();
                    let push = move |s: Vec<u8>| lock(&tx).send(&s).is_ok();
                    _tap = (m.get(1) == Some(&1)).then(|| Tap::start(push));
                }
                Some(16) if control => {
                    let tx = tx2.clone();
                    std::thread::spawn(move || send_clipboard(&tx));
                }
                Some(17..=20) if control => {
                    incoming.take(&m);
                }
                _ => {}
            }
        }
    });
    let sent = send_screen(&tx, &acks, stop, &monitor);
    if let Some(c) = &*lock(conn) {
        let _ = c.shutdown(Shutdown::Both); // a file being sent may still hold `tx`
    }
    let _ = reader.join();
    sent.map(|()| format!("{name} disconnected."))
}

/// Sends the changed parts of the screen, the next ones only after the helper has shown
/// the last, so a slow network lowers the frame rate instead of building up delay.
fn send_screen(
    tx: &Mutex<Sender>,
    acks: &mpsc::Receiver<()>,
    stop: &AtomicBool,
    monitor: &Monitor,
) -> Result<(), AnyError> {
    let mut grabber = Grabber::new(monitor.get())?;
    let mut last: Vec<u8> = Vec::new();
    let mut last_sent = Instant::now();
    while !stop.load(Relaxed) {
        let started = Instant::now();
        if grabber.outdated(monitor.get()) {
            grabber = Grabber::new(monitor.get())?;
            last.clear();
        }
        let (w, h) = (grabber.width, grabber.height);
        // A failed grab (lock screen, admin prompt) just skips the picture.
        let msg = match grabber.grab() {
            Ok(now) => {
                let m = encode_changes(&last, now, w, h)?;
                if m.is_some() {
                    last.clear();
                    last.extend_from_slice(now);
                }
                m
            }
            Err(_) => None,
        };
        let msg = match msg {
            Some(m) => m,
            None if last_sent.elapsed() > ALIVE_EVERY => frame_header(w, h), // keep-alive
            None => {
                std::thread::sleep(FRAME_EVERY);
                continue;
            }
        };
        lock(tx).send(&msg)?;
        last_sent = Instant::now();
        match acks.recv_timeout(DEAD_AFTER) {
            Ok(()) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            Err(mpsc::RecvTimeoutError::Timeout) => return Err("no answer any more".into()),
        }
        std::thread::sleep(FRAME_EVERY.saturating_sub(started.elapsed()));
    }
    Ok(())
}

fn frame_header(w: usize, h: usize) -> Vec<u8> {
    let mut m = vec![3];
    m.extend_from_slice(&(w as u16).to_le_bytes());
    m.extend_from_slice(&(h as u16).to_le_bytes());
    m
}

/// Frame message with the tiles of `now` (BGRA) that differ from `last` (empty = all);
/// `None` if nothing changed.
fn encode_changes(
    last: &[u8],
    now: &[u8],
    w: usize,
    h: usize,
) -> Result<Option<Vec<u8>>, AnyError> {
    let mut msg = frame_header(w, h);
    let empty = msg.len();
    let (mut tile, mut jpeg) = (Vec::new(), Vec::new());
    for y in (0..h).step_by(TILE) {
        for x in (0..w).step_by(TILE) {
            let (tw, th) = (TILE.min(w - x), TILE.min(h - y));
            let rows = || (y..y + th).map(|r| (r * w + x) * 4..(r * w + x + tw) * 4);
            if last.len() == now.len() && rows().all(|r| last[r.clone()] == now[r]) {
                continue;
            }
            tile.clear();
            rows().for_each(|r| tile.extend_from_slice(&now[r]));
            jpeg.clear();
            jpeg_encoder::Encoder::new(&mut jpeg, JPEG_QUALITY).encode(
                &tile,
                tw as u16,
                th as u16,
                jpeg_encoder::ColorType::Bgra,
            )?;
            msg.extend_from_slice(&(x as u16).to_le_bytes());
            msg.extend_from_slice(&(y as u16).to_le_bytes());
            msg.extend_from_slice(&(jpeg.len() as u32).to_le_bytes());
            msg.extend_from_slice(&jpeg);
        }
    }
    Ok((msg.len() > empty).then_some(msg))
}

// ---- helper's PC ----

/// The other PC's screen: RGB rows from the top.
#[derive(Clone, Default)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<u8>,
}

impl Picture {
    /// A whole picture from a phone; `None` if it is broken or absurdly large.
    pub(crate) fn from_jpeg(jpeg: &[u8]) -> Option<Picture> {
        let mut dec = JpegDecoder::new(ZCursor::new(jpeg));
        dec.decode_headers().ok()?;
        let (width, height) = dec.dimensions()?;
        if width == 0 || height == 0 || width > 4096 || height > 4096 {
            return None;
        }
        let rgb = dec.decode().ok()?;
        (rgb.len() == width * height * 3).then_some(Picture { width, height, rgb })
    }

    /// Applies a Frame message (without its type byte). Everything in it is checked: it
    /// comes from another computer.
    fn apply(&mut self, m: &[u8]) -> Result<(), AnyError> {
        let u16_at = |i: usize| -> Option<usize> {
            Some(u16::from_le_bytes(m.get(i..i + 2)?.try_into().ok()?) as usize)
        };
        let short = "broken picture";
        let (w, h) = (u16_at(0).ok_or(short)?, u16_at(2).ok_or(short)?);
        if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
            return Err(short.into());
        }
        if (w, h) != (self.width, self.height) {
            *self = Picture {
                width: w,
                height: h,
                rgb: vec![0; w * h * 3],
            };
        }
        let mut at = 4;
        while at < m.len() {
            let (x, y) = (u16_at(at).ok_or(short)?, u16_at(at + 2).ok_or(short)?);
            let len = m.get(at + 4..at + 8).ok_or(short)?;
            let len = u32::from_le_bytes(len.try_into()?) as usize;
            let jpeg = m.get(at + 8..at + 8 + len).ok_or(short)?;
            at += 8 + len;
            let mut dec = JpegDecoder::new(ZCursor::new(jpeg));
            dec.decode_headers().map_err(|_| short)?;
            let (tw, th) = dec.dimensions().ok_or(short)?;
            if tw > TILE || th > TILE || x + tw > w || y + th > h {
                return Err(short.into());
            }
            let tile = dec.decode().map_err(|_| short)?;
            if tile.len() != tw * th * 3 {
                return Err(short.into());
            }
            for (r, row) in tile.chunks_exact(tw * 3).enumerate() {
                let to = ((y + r) * w + x) * 3;
                self.rgb[to..to + tw * 3].copy_from_slice(row);
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ViewerState {
    Connecting,
    /// Connected; the other person is being asked.
    Asking,
    Live {
        control: bool,
    },
    Ended(String),
}

pub struct Viewer {
    state: Arc<Mutex<ViewerState>>,
    picture: Arc<Mutex<Picture>>,
    version: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    conn: Arc<Mutex<Option<TcpStream>>>,
    out: mpsc::Sender<Vec<u8>>,
    /// The connection, for files; the rest goes through `out`.
    tx: Arc<Mutex<Option<Arc<Mutex<Sender>>>>>,
    note: Arc<Mutex<String>>,
    /// The user asked for the other PC's clipboard; nothing is accepted before that.
    asked: Arc<AtomicBool>,
}

impl Viewer {
    /// Asks the PC at `addr`, which shows `code`, to share its screen.
    pub fn connect(addr: IpAddr, code: String, name: String, control: bool) -> Viewer {
        let state = Arc::new(Mutex::new(ViewerState::Connecting));
        let picture = Arc::new(Mutex::new(Picture::default()));
        let version = Arc::new(AtomicU64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let conn = Arc::new(Mutex::new(None));
        let (out, outgoing) = mpsc::channel();
        let tx_slot = Arc::new(Mutex::new(None));
        let note = Arc::new(Mutex::new(String::new()));
        let asked = Arc::new(AtomicBool::new(false));
        let viewer = Viewer {
            state: state.clone(),
            picture: picture.clone(),
            version: version.clone(),
            stop: stop.clone(),
            conn: conn.clone(),
            out: out.clone(),
            tx: tx_slot.clone(),
            note: note.clone(),
            asked: asked.clone(),
        };
        std::thread::spawn(move || {
            let run = || -> Result<String, AnyError> {
                let to = SocketAddr::new(addr, PORT);
                let tcp = TcpStream::connect_timeout(&to, HANDSHAKE_WITHIN).map_err(|_| {
                    "no answer. Same Wi-Fi? Is the other PC sharing, and BlueSync allowed in its firewall?"
                })?;
                *lock(&conn) = Some(tcp.try_clone()?);
                if stop.load(Relaxed) {
                    return Ok(String::new()); // cancelled while connecting
                }
                let (mut tx, mut rx) = handshake(tcp, &code, false)?;
                let mut hello = vec![1, control as u8];
                hello.extend_from_slice(clean_name(name.as_bytes()).as_bytes());
                tx.send(&hello)?;
                *lock(&state) = ViewerState::Asking;
                (rx.ch.tcp).set_read_timeout(Some(ANSWER_WITHIN + HANDSHAKE_WITHIN))?;
                let control = match rx.receive()?.as_slice() {
                    [1, c] => *c != 0,
                    _ => return Ok("The other person did not allow it.".into()),
                };
                rx.ch.tcp.set_read_timeout(Some(DEAD_AFTER))?;
                let tx = Arc::new(Mutex::new(tx));
                *lock(&tx_slot) = Some(tx.clone());
                *lock(&state) = ViewerState::Live { control };
                let (mut incoming, mut player) = (Incoming::default(), None::<Player>);
                std::thread::spawn(move || {
                    while let Ok(m) = outgoing.recv() {
                        if lock(&tx).send(&m).is_err() {
                            break;
                        }
                    }
                });
                while !stop.load(Relaxed) {
                    let m = rx.receive().map_err(|_| "the other PC stopped sharing")?;
                    if m.first() == Some(&3) {
                        lock(&picture).apply(&m[1..])?;
                        version.fetch_add(1, Relaxed);
                        let _ = out.send(vec![2]);
                    }
                    match m.first() {
                        Some(8) => player.get_or_insert_with(Player::start).push(&m),
                        Some(17..=20) if asked.load(Relaxed) => {
                            if let Some(n) = incoming.take(&m) {
                                *lock(&note) = n;
                            }
                        }
                        _ => {}
                    }
                }
                Ok("Disconnected.".into())
            };
            let why = match run() {
                _ if stop.load(Relaxed) => "Disconnected.".to_string(),
                Ok(why) => why,
                Err(e) => format!("Not connected: {e}"),
            };
            if let Some(c) = lock(&conn).take() {
                let _ = c.shutdown(Shutdown::Both);
            }
            *lock(&state) = ViewerState::Ended(why);
        });
        viewer
    }

    pub fn state(&self) -> ViewerState {
        lock(&self.state).clone()
    }

    /// Calls `f` with the picture if it changed since `seen`, and updates `seen`.
    pub fn picture(&self, seen: &mut u64, f: impl FnOnce(&Picture)) {
        let v = self.version.load(Relaxed);
        if v != *seen {
            *seen = v;
            f(&lock(&self.picture));
        }
    }

    /// Ignored by the other PC unless control was allowed.
    pub fn send(&self, i: Input) {
        if self.state() == (ViewerState::Live { control: true }) {
            let _ = self.out.send(encode_input(i));
        }
    }

    pub fn next_monitor(&self) {
        let _ = self.out.send(vec![7]);
    }

    pub fn set_sound(&self, on: bool) {
        let _ = self.out.send(vec![8, on as u8]);
    }

    /// Asks for what is copied on the other PC; it arrives by itself.
    pub fn get_clipboard(&self) {
        self.asked.store(true, Relaxed);
        *lock(&self.note) = "Asking the other PC…".into();
        let _ = self.out.send(vec![16]);
    }

    /// Sends what is copied on this PC.
    pub fn send_clipboard(&self) {
        let (Some(tx), note) = (lock(&self.tx).clone(), self.note.clone()) else {
            return;
        };
        *lock(&note) = "Sending…".into();
        std::thread::spawn(move || {
            let r = send_clipboard(&tx).unwrap_or_else(|e| format!("Not sent: {e}"));
            *lock(&note) = r;
        });
    }

    /// The latest news about clipboard and files.
    pub fn note(&self) -> String {
        lock(&self.note).clone()
    }

    pub fn stop(&self) {
        self.stop.store(true, Relaxed);
        if let Some(c) = &*lock(&self.conn) {
            let _ = c.shutdown(Shutdown::Both);
        }
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// How this PC introduces itself.
pub fn pc_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "Windows PC".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> (TcpStream, TcpStream) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let a = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        (a, l.accept().unwrap().0)
    }

    #[test]
    fn same_code_connects_and_large_messages_survive() {
        let (a, b) = pair();
        let t = std::thread::spawn(move || handshake(a, "123456", false).unwrap());
        let (_, mut rx) = handshake(b, "123456", true).unwrap();
        let (mut tx, _) = t.join().unwrap();
        let big: Vec<u8> = (0..200_000).map(|i| i as u8).collect();
        let sent = big.clone();
        let t = std::thread::spawn(move || tx.send(&sent).unwrap());
        assert_eq!(rx.receive().unwrap(), big);
        t.join().unwrap();
    }

    #[test]
    fn wrong_code_is_refused() {
        let (a, b) = pair();
        let t = std::thread::spawn(move || handshake(a, "000000", false).is_err());
        assert!(handshake(b, "123456", true).is_err());
        assert!(t.join().unwrap());
    }

    #[test]
    fn inputs_and_pictures_round_trip() {
        for i in [
            Input::Move(1, 65_535),
            Input::Button(2, true),
            Input::Wheel(-120, 240),
            Input::Key(0x0d, false),
            Input::Char('é'),
            Input::Shortcut('c', true),
            Input::ReleaseAll,
        ] {
            assert_eq!(decode_input(&encode_input(i)[1..]), Some(i));
        }
        let (w, h) = (200, 130); // 2 × 2 tiles, uneven edges
        let grey = vec![128u8; w * h * 4];
        let m = encode_changes(&[], &grey, w, h).unwrap().unwrap();
        let mut p = Picture::default();
        p.apply(&m[1..]).unwrap();
        assert_eq!((p.width, p.height), (w, h));
        assert!(p.rgb.iter().all(|&v| v.abs_diff(128) < 4));
        assert!(encode_changes(&grey, &grey, w, h).unwrap().is_none());
        assert!(p.apply(&m[1..m.len() - 5]).is_err()); // cut off
    }
}
