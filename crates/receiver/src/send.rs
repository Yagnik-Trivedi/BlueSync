//! `--send`: this computer is the sound source. Reads raw 48 kHz stereo i16 from stdin
//! (scripts/bluesync-linux.sh pipes the computer's sound in) and sends it to every
//! receiver and Android app that has the room code. No page for browsers.

use std::collections::HashMap;
use std::io::{self, Read};
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use net::proto::{self, FRAMES_PER_PACKET, Msg};
use net::{AUDIO_PORT, BEACON_PORT};

const RATE_HZ: u32 = 48_000;
const DELAY_MS: u32 = 250;
const MAX_DELAY_MS: u32 = 1500;
const ALIVE: Duration = Duration::from_secs(5);
const WRONG_CODE_PAUSE: Duration = Duration::from_secs(1);
const MAX_CLIENTS: usize = 20;
/// The input stood still for longer than this: its clock starts again.
const JUMP_US: i64 = 100_000;

struct Client {
    name: String,
    need_ms: u32,
    seen: Instant,
}

type Clients = Arc<Mutex<HashMap<SocketAddr, Client>>>;

pub fn run(code: u32) -> io::Result<()> {
    let epoch = Instant::now();
    let now_us = move || epoch.elapsed().as_micros() as i64;
    let sock = Arc::new(UdpSocket::bind(("0.0.0.0", AUDIO_PORT))?);
    sock.set_broadcast(true)?;
    println!("room code {code:06}, waiting for devices");
    let clients = Clients::default();
    {
        let (sock, clients) = (sock.clone(), clients.clone());
        std::thread::spawn(move || answer(&sock, &clients, code, now_us));
    }
    {
        let sock = sock.clone();
        std::thread::spawn(move || {
            loop {
                let _ = sock.send_to(proto::BEACON, ("255.255.255.255", BEACON_PORT));
                std::thread::sleep(Duration::from_secs(1));
            }
        });
    }
    let mut input = io::stdin().lock();
    let mut bytes = [0u8; FRAMES_PER_PACKET * 4];
    let (mut pos, mut start_us, mut out) = (0u64, None, Vec::new());
    loop {
        match input.read_exact(&mut bytes) {
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            r => r?,
        }
        let time_us = capture_time(&mut start_us, pos, now_us());
        let stereo: Vec<f32> = proto::samples(&bytes).flatten().collect();
        proto::encode_audio(&mut out, pos, time_us, RATE_HZ, &stereo);
        pos += FRAMES_PER_PACKET as u64;
        let mut list = clients.lock().unwrap_or_else(PoisonError::into_inner);
        list.retain(|_, c| c.seen.elapsed() < ALIVE);
        for to in list.keys() {
            let _ = sock.send_to(&out, to);
        }
    }
}

/// Steady time stamps although the input comes in bursts: the sample count is the clock,
/// slowly steered towards the time of arrival.
fn capture_time(start_us: &mut Option<i64>, pos: u64, now_us: i64) -> i64 {
    let played_us = (pos * 1_000_000 / RATE_HZ as u64) as i64;
    let start = start_us.get_or_insert(now_us - played_us);
    let error = now_us - (*start + played_us);
    *start += if error.abs() > JUMP_US {
        error
    } else {
        error / 500
    };
    *start + played_us
}

fn answer(sock: &UdpSocket, clients: &Clients, code: u32, now_us: impl Fn() -> i64) {
    let (mut buf, mut out) = ([0u8; 1500], Vec::new());
    let mut wrong: HashMap<IpAddr, Instant> = HashMap::new();
    let (mut note_id, mut last_note) = (0u32, Instant::now());
    loop {
        // An error is only a receiver that went away.
        let Ok((n, from)) = sock.recv_from(&mut buf) else {
            continue;
        };
        let msg = proto::decode(&buf[..n]);
        let mut list = clients.lock().unwrap_or_else(PoisonError::into_inner);
        match msg {
            Some(Msg::Ping {
                t_us,
                need_ms,
                code: theirs,
                name,
            }) => {
                wrong.retain(|_, t| t.elapsed() < WRONG_CODE_PAUSE);
                if wrong.contains_key(&from.ip()) {
                    continue; // slows down guessing
                }
                if theirs != code {
                    wrong.insert(from.ip(), Instant::now());
                    let _ = sock.send_to(proto::DENIED, from);
                    continue;
                }
                if !list.contains_key(&from) {
                    if list.len() >= MAX_CLIENTS {
                        continue;
                    }
                    println!("{} joined", printable(name, 40));
                }
                let client = Client {
                    name: printable(name, 40),
                    need_ms: need_ms.min(MAX_DELAY_MS),
                    seen: Instant::now(),
                };
                list.insert(from, client);
                let slowest = list.values().map(|c| c.need_ms).max().unwrap_or(0);
                proto::encode_pong(&mut out, t_us, now_us(), slowest.max(DELAY_MS));
                let _ = sock.send_to(&out, from);
            }
            Some(Msg::Note { text, .. }) if last_note.elapsed() > Duration::from_millis(300) => {
                let Some(from) = list.get(&from) else {
                    continue;
                };
                last_note = Instant::now(); // also skips the copies of this one
                note_id += 1;
                let text = printable(text, 200);
                println!("{}: {text}", from.name);
                proto::encode_note(&mut out, note_id, &from.name, &text);
                for _ in 0..proto::NOTE_COPIES {
                    for to in list.keys() {
                        let _ = sock.send_to(&out, to);
                    }
                }
            }
            _ => {}
        }
    }
}

fn printable(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::capture_time;

    #[test]
    fn stamps_are_steady_and_follow_a_pause() {
        let mut start = None;
        assert_eq!(capture_time(&mut start, 0, 1_000), 1_000);
        // 4 ms late: hardly moves
        let t = capture_time(&mut start, 240, 10_000);
        assert!((6_000..6_100).contains(&t));
        // the input stood still for a second
        assert_eq!(capture_time(&mut start, 480, 1_010_000), 1_010_000);
    }
}
