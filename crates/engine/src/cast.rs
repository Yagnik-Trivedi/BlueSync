//! Shows the laptop's screen on the phones: captured only while it is switched on and
//! somebody watches. Each picture carries its capture time, so phones can show it when
//! they play the matching sound. Sent by sender.rs on the WebSocket `/screen`:
//!   phone → laptop: Ping (with the room code, first), then one byte per picture received
//!   laptop → phone: Pong, Denied, off `7`, and the parts of the picture that changed since
//!   the last one this phone got: `6 | time_us i64 | w u16 | h u16 | {x u16|y u16|len u32|jpeg}…`

use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tungstenite::Bytes;

use crate::screen::{Grabber, Monitor};
use crate::sender::{lock, now_us};

pub const OFF: &[u8] = &[7];
const PICTURE: u8 = 6;
const MAX_WIDTH: usize = 1280;
const JPEG_QUALITY: u8 = 65;
/// The picture is cut into squares of this size, and only those that changed are sent.
const TILE: usize = 192;
/// At most 25 pictures a second, and fewer the more phones watch: a film changes the whole
/// picture (about 100 kB) and must leave room for the sound on the Wi-Fi.
/// ponytail: JPEG; H.264 (Media Foundation) needs a player that works on http pages
const FRAME_EVERY_MS: u64 = 40;
const FRAME_EVERY_PER_VIEWER_MS: u64 = 17;

pub enum Next {
    Off,
    /// Nothing new yet.
    Same,
    /// Its number, and the message to send.
    Picture(u64, Bytes),
}

#[derive(Default)]
struct Inner {
    on: bool,
    /// Counts the times it was switched, so an old capture thread knows it is outdated.
    run: u32,
    number: u64,
    time_us: i64,
    size: (usize, usize),
    /// The current picture: each square's place, JPEG and the number it changed at.
    tiles: Vec<Tile>,
}

struct Tile {
    x: usize,
    y: usize,
    number: u64,
    jpeg: Vec<u8>,
}

#[derive(Default)]
pub struct Cast {
    inner: Mutex<Inner>,
    changed: Condvar,
    viewers: AtomicU32,
    pub monitor: Monitor,
}

/// Counts as a viewer until dropped.
pub struct Watching<'a>(&'a Cast);

impl Drop for Watching<'_> {
    fn drop(&mut self) {
        self.0.viewers.fetch_sub(1, Relaxed);
    }
}

impl Cast {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        lock(&self.inner)
    }

    pub fn set_on(self: &Arc<Self>, on: bool) {
        let mut i = self.lock();
        if i.on == on {
            return;
        }
        i.on = on;
        i.run += 1;
        i.tiles.clear();
        self.changed.notify_all();
        if on {
            let (cast, run) = (self.clone(), i.run);
            std::thread::spawn(move || cast.capture(run));
        }
    }

    pub fn viewers(&self) -> u32 {
        self.viewers.load(Relaxed)
    }

    pub fn watch(&self) -> Watching<'_> {
        self.viewers.fetch_add(1, Relaxed);
        Watching(self)
    }

    /// Waits up to `wait` for a picture newer than number `seen`.
    pub fn next(&self, seen: u64, wait: Duration) -> Next {
        let old = |i: &mut Inner| i.on && (i.tiles.is_empty() || i.number == seen);
        let r = self.changed.wait_timeout_while(self.lock(), wait, old);
        let i = r.unwrap_or_else(|p| p.into_inner()).0;
        if !i.on {
            return Next::Off;
        }
        if i.tiles.is_empty() || i.number == seen {
            return Next::Same;
        }
        let mut msg = vec![PICTURE];
        msg.extend_from_slice(&i.time_us.to_le_bytes());
        msg.extend_from_slice(&(i.size.0 as u16).to_le_bytes());
        msg.extend_from_slice(&(i.size.1 as u16).to_le_bytes());
        for t in i.tiles.iter().filter(|t| t.number > seen) {
            push_tile(&mut msg, t.x, t.y, &t.jpeg);
        }
        Next::Picture(i.number, msg.into())
    }

    fn capture(&self, run: u32) {
        let mut grabber: Option<Grabber> = None;
        let (mut last, mut small, mut sent) = (Vec::new(), Vec::new(), Vec::new());
        let mut sent_size = (0, 0);
        while self.lock().run == run {
            let started = Instant::now();
            let viewers = self.viewers();
            if viewers == 0 {
                last.clear();
                sent_size = (0, 0);
                self.lock().tiles.clear(); // whoever joins later must not see an old screen
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            let monitor = self.monitor.get();
            if grabber.as_ref().is_none_or(|g| g.outdated(monitor)) {
                grabber = Grabber::new(monitor).ok();
                last.clear();
            }
            let Some(g) = &mut grabber else {
                std::thread::sleep(Duration::from_secs(1));
                continue;
            };
            let (w, h, time_us) = (g.width, g.height, now_us());
            // A failed grab (lock screen, admin prompt) just skips the picture.
            if let Ok(now) = g.grab()
                && last != now
                && w * h > 0
            {
                last.clear();
                last.extend_from_slice(now);
                let size = shrink_to_fit(now, (w, h), &mut small);
                let old = (size == sent_size).then_some(sent.as_slice());
                let new = changed_tiles(old, &small, size, TILE, JPEG_QUALITY);
                {
                    let mut i = self.lock();
                    if i.run != run {
                        return; // switched off meanwhile
                    }
                    if !new.is_empty() {
                        i.number += 1;
                        i.time_us = time_us;
                        i.size = size;
                        if old.is_none() {
                            i.tiles.clear();
                        }
                        for (x, y, jpeg) in new {
                            i.tiles.retain(|t| (t.x, t.y) != (x, y));
                            let number = i.number;
                            i.tiles.push(Tile { x, y, number, jpeg });
                        }
                        self.changed.notify_all();
                    }
                }
                std::mem::swap(&mut small, &mut sent);
                sent_size = size;
            }
            let every = FRAME_EVERY_MS.max(FRAME_EVERY_PER_VIEWER_MS * viewers as u64);
            std::thread::sleep(Duration::from_millis(every).saturating_sub(started.elapsed()));
        }
    }
}

/// At most `MAX_WIDTH` wide; returns the new size.
fn shrink_to_fit(bgra: &[u8], (w, h): (usize, usize), out: &mut Vec<u8>) -> (usize, usize) {
    if w <= MAX_WIDTH {
        out.clear();
        out.extend_from_slice(bgra);
        return (w, h);
    }
    let to = (MAX_WIDTH, (h * MAX_WIDTH / w).max(1));
    shrink(bgra, (w, h), to, out);
    to
}

/// x u16 | y u16 | len u32 | jpeg
pub(crate) fn push_tile(msg: &mut Vec<u8>, x: usize, y: usize, jpeg: &[u8]) {
    msg.extend_from_slice(&(x as u16).to_le_bytes());
    msg.extend_from_slice(&(y as u16).to_le_bytes());
    msg.extend_from_slice(&(jpeg.len() as u32).to_le_bytes());
    msg.extend_from_slice(jpeg);
}

/// (x, y, jpeg) of the squares (`tile_px` wide, BGRA) of `now` that differ from `old`
/// (`None`: all of them).
pub(crate) fn changed_tiles(
    old: Option<&[u8]>,
    now: &[u8],
    (w, h): (usize, usize),
    tile_px: usize,
    quality: u8,
) -> Vec<(usize, usize, Vec<u8>)> {
    let (mut found, mut tile) = (Vec::new(), Vec::new());
    for y in (0..h).step_by(tile_px) {
        for x in (0..w).step_by(tile_px) {
            let (tw, th) = (tile_px.min(w - x), tile_px.min(h - y));
            let rows = || (y..y + th).map(|r| (r * w + x) * 4..(r * w + x + tw) * 4);
            if old.is_some_and(|o| rows().all(|r| o[r.clone()] == now[r])) {
                continue;
            }
            tile.clear();
            rows().for_each(|r| tile.extend_from_slice(&now[r]));
            let mut jpeg = Vec::new();
            let done = jpeg_encoder::Encoder::new(&mut jpeg, quality).encode(
                &tile,
                tw as u16,
                th as u16,
                jpeg_encoder::ColorType::Bgra,
            );
            if done.is_ok() {
                found.push((x, y, jpeg));
            }
        }
    }
    found
}

/// Each new pixel is the average of the 2×2 old ones at its place: smooth down to half
/// the size, and good enough below that.
fn shrink(from: &[u8], (w, h): (usize, usize), (to_w, to_h): (usize, usize), out: &mut Vec<u8>) {
    out.clear();
    for y in 0..to_h {
        let y0 = y * h / to_h;
        let (a, b) = (y0 * w * 4, (y0 + 1).min(h - 1) * w * 4);
        let (a, b) = (&from[a..a + w * 4], &from[b..b + w * 4]);
        for x in 0..to_w {
            let x0 = x * w / to_w;
            let (l, r) = (x0 * 4, (x0 + 1).min(w - 1) * 4);
            out.extend((0..4).map(|c| {
                let sum = [a[l + c], a[r + c], b[l + c], b[r + c]].map(u32::from);
                (sum.iter().sum::<u32>() / 4) as u8
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{TILE, shrink};

    type Size = (usize, usize);
    fn changed_tiles(old: Option<&[u8]>, now: &[u8], size: Size) -> Vec<(usize, usize, Vec<u8>)> {
        super::changed_tiles(old, now, size, TILE, 65)
    }

    #[test]
    fn only_changed_squares() {
        let (size, mut now) = ((400, 200), vec![9u8; 400 * 200 * 4]);
        let old = now.clone();
        assert_eq!(changed_tiles(None, &now, size).len(), 6);
        assert!(changed_tiles(Some(&old), &now, size).is_empty());
        *now.last_mut().unwrap() = 0; // bottom right corner
        let c = changed_tiles(Some(&old), &now, size);
        assert_eq!((c.len(), c[0].0, c[0].1), (1, 384, 192));
    }

    #[test]
    fn shrinking_averages() {
        let row = |v: [u8; 4]| v.into_iter().flat_map(|p| [p; 4]);
        let from: Vec<u8> = row([0, 100, 8, 8]).chain(row([100, 200, 8, 8])).collect();
        let mut out = Vec::new();
        shrink(&from, (4, 2), (2, 1), &mut out);
        assert_eq!(out, [100, 100, 100, 100, 8, 8, 8, 8]);
    }
}
