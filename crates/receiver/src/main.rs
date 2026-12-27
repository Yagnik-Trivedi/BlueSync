//! BlueSync desktop receiver (Theater mode): plays the laptop's audio on this
//! computer's default output, in time with everything else.
//!
//! `receiver [--code ROOM_CODE] [--host IP] [--name NAME] [--delay MS] [--volume 0..1]`
//! Without --code it asks for the room code shown in the BlueSync app.
//! Without --host it waits for the sender's discovery beacon, also when the sender goes
//! away and comes back with another address.
//! `receiver --send --code ROOM_CODE` is the other way round: see send.rs.
//! Type a message and press Enter to pop it up on every device; an empty line quits.

mod popup;
mod send;

use std::net::{IpAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use net::clock::ClockSync;
use net::playout::{Jitter, Playout};
use net::proto::{self, Msg};
use net::{AUDIO_PORT, BEACON_PORT};

const PING_EVERY: Duration = Duration::from_millis(250);
const LOST_AFTER: Duration = Duration::from_secs(5);
const FADE_IN_S: f64 = 1.0;
const UNKNOWN: i64 = i64::MIN;

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn arg(args: &[String], name: &str) -> Option<String> {
    let i = args.iter().position(|a| a == name)?;
    args.get(i + 1).cloned()
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let name = arg(&args, "--name").unwrap_or_else(|| "desktop".into());
    let extra_us = arg(&args, "--delay").map_or(Ok(0.0), |s| s.parse::<f64>())? * 1000.0;
    let volume = arg(&args, "--volume").map_or(Ok(0.8), |s| s.parse::<f32>())?;
    let volume = volume.clamp(0.0, 1.0);
    let code = match arg(&args, "--code") {
        Some(c) => c,
        None => {
            println!("Room code shown in the BlueSync app:");
            let mut line = String::new();
            std::io::stdin().read_line(&mut line)?;
            line
        }
    };
    let code: u32 = (code.trim().parse()).map_err(|_| "the room code is 6 digits")?;
    if args.iter().any(|a| a == "--send") {
        return Ok(send::run(code)?);
    }
    let fixed_host = arg(&args, "--host");
    let auto = fixed_host.is_none();
    let host: IpAddr = match fixed_host {
        Some(h) => h.parse()?,
        None => discover()?,
    };
    println!("sender {host}");

    let epoch = Instant::now();
    let now_us = move || epoch.elapsed().as_micros() as i64;
    let jitter = Arc::new(Jitter::default());
    let offset_us = Arc::new(AtomicI64::new(UNKNOWN)); // sender clock − ours
    let delay_us = Arc::new(AtomicI64::new(0));

    let sock = UdpSocket::bind("0.0.0.0:0")?;
    sock.connect((host, AUDIO_PORT))?;
    sock.set_read_timeout(Some(Duration::from_millis(20)))?;
    let say = sock.try_clone()?;
    // One box at a time; if several wait unread, further ones are only printed.
    let (pop_tx, pop_rx) = std::sync::mpsc::sync_channel::<String>(3);
    std::thread::spawn(move || pop_rx.iter().for_each(|t| popup::show(&t)));
    {
        let (jitter, offset_us, delay_us) = (jitter.clone(), offset_us.clone(), delay_us.clone());
        std::thread::spawn(move || {
            let (mut buf, mut out) = ([0u8; 1500], Vec::new());
            let mut clock = ClockSync::default();
            let mut last_ping = epoch;
            let mut last_pong = Instant::now();
            let mut last_note = None;
            loop {
                if last_ping.elapsed() >= PING_EVERY {
                    last_ping = Instant::now();
                    proto::encode_ping(&mut out, now_us(), 0, code, &name); // ponytail: desktop never asks for more delay
                    let _ = sock.send(&out);
                }
                if auto && last_pong.elapsed() >= LOST_AFTER {
                    println!("lost the sender");
                    if let Ok(host) = discover() {
                        let _ = sock.connect((host, AUDIO_PORT));
                        println!("sender {host}");
                    }
                    clock = ClockSync::default();
                    last_pong = Instant::now();
                }
                let Ok(n) = sock.recv(&mut buf) else { continue };
                match proto::decode(&buf[..n]) {
                    Some(Msg::Pong {
                        t_us,
                        sender_us,
                        delay_ms,
                    }) => {
                        last_pong = Instant::now();
                        clock.update(t_us, sender_us, now_us());
                        if let Some(o) = clock.offset_us() {
                            offset_us.store(o, Relaxed);
                        }
                        delay_us.store(delay_ms as i64 * 1000 + extra_us as i64, Relaxed);
                    }
                    Some(Msg::Audio {
                        pos,
                        time_us,
                        rate,
                        samples,
                    }) => jitter.write(pos, time_us, rate, proto::samples(samples)),
                    Some(Msg::Denied) => {
                        let text = "Wrong or old room code. Start the receiver again with the code shown in the BlueSync app.";
                        println!("{text}");
                        popup::show(text); // a double-clicked window would just vanish
                        std::process::exit(1);
                    }
                    Some(Msg::Note { id, name, text }) if last_note != Some(id) => {
                        last_note = Some(id);
                        println!("{name}: {text}");
                        let _ = pop_tx.try_send(format!("{name}: {text}"));
                    }
                    _ => {}
                }
            }
        });
    }

    // Meanwhile keep playing, also when the output device changes.
    std::thread::spawn(move || {
        println!("type a message + Enter to send it to every device, or just Enter to quit");
        for line in std::io::stdin().lines().map_while(Result::ok) {
            let text: String = line.trim().chars().take(200).collect();
            if text.is_empty() {
                std::process::exit(0);
            }
            let mut out = Vec::new();
            proto::encode_note(&mut out, 0, "", &text);
            for _ in 0..proto::NOTE_COPIES {
                let _ = say.send(&out);
            }
        }
        // no terminal (bluesync-linux.sh): keep playing
    });
    loop {
        match play(&jitter, &offset_us, &delay_us, volume, now_us) {
            Ok(why) => eprintln!("audio stopped, restarting: {why}"),
            Err(e) => eprintln!("audio not available, retrying: {e}"),
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Plays on the default output until the stream breaks; returns why it did.
fn play(
    jitter: &Arc<Jitter>,
    offset_us: &Arc<AtomicI64>,
    delay_us: &Arc<AtomicI64>,
    volume: f32,
    now_us: impl Fn() -> i64 + Send + 'static,
) -> Result<String, Box<dyn std::error::Error>> {
    let (jitter, offset_us, delay_us) = (jitter.clone(), offset_us.clone(), delay_us.clone());
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("no audio output device")?;
    let config: cpal::StreamConfig = device.default_output_config()?.into();
    let (channels, out_rate) = (config.channels as usize, config.sample_rate as f64);
    let mut playout = Playout::default();
    let mut played_frames = 0.0;
    let (tx, broken) = std::sync::mpsc::channel();
    let stream = device.build_output_stream(
        config,
        move |out: &mut [f32], info: &cpal::OutputCallbackInfo| {
            let offset = offset_us.load(Relaxed);
            if offset == UNKNOWN {
                out.fill(0.0);
                return;
            }
            let t = info.timestamp();
            let ahead_us = t.playback.duration_since(t.callback).as_micros() as i64;
            let delay = delay_us.load(Relaxed);
            let fade = (played_frames / (FADE_IN_S * out_rate)).min(1.0) as f32;
            played_frames += (out.len() / channels) as f64;
            playout.fill(
                &jitter,
                out,
                channels,
                out_rate,
                now_us() + ahead_us,
                offset,
                delay,
                volume * fade,
            );
        },
        move |e| {
            let _ = tx.send(e.to_string());
        },
        None,
    )?;
    stream.play()?;
    println!("playing");
    Ok(broken.recv()?)
}

/// Waits for the sender's once-a-second beacon and returns its address.
fn discover() -> std::io::Result<IpAddr> {
    println!("looking for BlueSync on the network…");
    let sock = UdpSocket::bind(("0.0.0.0", BEACON_PORT))?;
    let mut buf = [0u8; 64];
    loop {
        let (n, from) = sock.recv_from(&mut buf)?;
        if &buf[..n] == proto::BEACON {
            return Ok(from.ip());
        }
    }
}
