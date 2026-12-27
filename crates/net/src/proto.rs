//! Wire format, little-endian. Same bytes over UDP (desktop receiver) and
//! WebSocket binary messages (browser receiver, see engine/src/receiver.html).
//!
//! Audio: 1 | pos u64 | time_us i64 | rate u32 | frames u16 | i16 stereo samples
//! Ping:  2 | t_us i64 | need_ms u32 | code u32 | name utf-8   (receiver → sender, also "I'm here")
//!        need_ms: the smallest capture→ear delay this receiver can play at (0 = any)
//!        code: the room code; without the right one the sender sends nothing but Denied
//! Pong:  3 | t_us i64 | sender_us i64 | delay_ms u32   (t_us echoed back)
//! Note:  4 | id u32 | name_len u8 | name utf-8 | text utf-8   (pop-up message, both ways)
//!        To the sender the name is ignored (it knows who pinged). Over UDP a note is
//!        sent NOTE_COPIES times; receivers skip an id they just showed.
//! Denied: 5   (wrong room code)
//!
//! `pos` counts frames since the sender started and is always a multiple of
//! FRAMES_PER_PACKET; `time_us` is the sender's capture time of frame `pos`.

/// 5 ms at 48 kHz: 960-byte payload, one UDP datagram without fragmentation.
pub const FRAMES_PER_PACKET: usize = 240;
pub const BEACON: &[u8] = b"BLUESYNC1";
pub const NOTE_COPIES: usize = 3;
const AUDIO_HEADER: usize = 23;

#[derive(Debug, PartialEq)]
pub enum Msg<'a> {
    Audio {
        pos: u64,
        time_us: i64,
        rate: u32,
        samples: &'a [u8],
    },
    Ping {
        t_us: i64,
        need_ms: u32,
        code: u32,
        name: &'a str,
    },
    Pong {
        t_us: i64,
        sender_us: i64,
        delay_ms: u32,
    },
    Note {
        id: u32,
        name: &'a str,
        text: &'a str,
    },
    Denied,
}

pub const DENIED: &[u8] = &[5];

/// `name` must be under 256 bytes.
pub fn encode_note(buf: &mut Vec<u8>, id: u32, name: &str, text: &str) {
    buf.clear();
    buf.push(4);
    buf.extend_from_slice(&id.to_le_bytes());
    buf.push(name.len() as u8);
    buf.extend_from_slice(name.as_bytes());
    buf.extend_from_slice(text.as_bytes());
}

pub fn encode_audio(buf: &mut Vec<u8>, pos: u64, time_us: i64, rate: u32, stereo: &[f32]) {
    buf.clear();
    buf.push(1);
    buf.extend_from_slice(&pos.to_le_bytes());
    buf.extend_from_slice(&time_us.to_le_bytes());
    buf.extend_from_slice(&rate.to_le_bytes());
    buf.extend_from_slice(&((stereo.len() / 2) as u16).to_le_bytes());
    for s in stereo {
        buf.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
}

pub fn encode_ping(buf: &mut Vec<u8>, t_us: i64, need_ms: u32, code: u32, name: &str) {
    buf.clear();
    buf.push(2);
    buf.extend_from_slice(&t_us.to_le_bytes());
    buf.extend_from_slice(&need_ms.to_le_bytes());
    buf.extend_from_slice(&code.to_le_bytes());
    buf.extend_from_slice(name.as_bytes());
}

pub fn encode_pong(buf: &mut Vec<u8>, t_us: i64, sender_us: i64, delay_ms: u32) {
    buf.clear();
    buf.push(3);
    buf.extend_from_slice(&t_us.to_le_bytes());
    buf.extend_from_slice(&sender_us.to_le_bytes());
    buf.extend_from_slice(&delay_ms.to_le_bytes());
}

fn u64_at(b: &[u8], i: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(i..i + 8)?.try_into().ok()?))
}

fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?))
}

pub fn decode(b: &[u8]) -> Option<Msg<'_>> {
    match *b.first()? {
        1 => {
            let frames = u16::from_le_bytes(b.get(21..23)?.try_into().ok()?) as usize;
            Some(Msg::Audio {
                pos: u64_at(b, 1)?,
                time_us: u64_at(b, 9)? as i64,
                rate: u32_at(b, 17)?,
                samples: b.get(AUDIO_HEADER..AUDIO_HEADER + frames * 4)?,
            })
        }
        2 => Some(Msg::Ping {
            t_us: u64_at(b, 1)? as i64,
            need_ms: u32_at(b, 9)?,
            code: u32_at(b, 13)?,
            name: std::str::from_utf8(&b[17..]).unwrap_or("?"),
        }),
        3 => Some(Msg::Pong {
            t_us: u64_at(b, 1)? as i64,
            sender_us: u64_at(b, 9)? as i64,
            delay_ms: u32_at(b, 17)?,
        }),
        4 => {
            let text_at = 6 + *b.get(5)? as usize;
            Some(Msg::Note {
                id: u32_at(b, 1)?,
                name: std::str::from_utf8(b.get(6..text_at)?).ok()?,
                text: std::str::from_utf8(b.get(text_at..)?).ok()?,
            })
        }
        5 => Some(Msg::Denied),
        _ => None,
    }
}

/// i16 stereo bytes from an Audio message → frames.
pub fn samples(bytes: &[u8]) -> impl Iterator<Item = [f32; 2]> + '_ {
    bytes.as_chunks::<4>().0.iter().map(|c| {
        let l = i16::from_le_bytes([c[0], c[1]]) as f32 / 32767.0;
        let r = i16::from_le_bytes([c[2], c[3]]) as f32 / 32767.0;
        [l, r]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let mut b = Vec::new();
        encode_audio(&mut b, 480, -5, 48000, &[0.5, -0.5, 1.0, 0.0]);
        let Some(Msg::Audio {
            pos,
            time_us,
            rate,
            samples: s,
        }) = decode(&b)
        else {
            panic!()
        };
        assert_eq!((pos, time_us, rate), (480, -5, 48000));
        let f: Vec<_> = samples(s).collect();
        assert!((f[0][0] - 0.5).abs() < 1e-4 && (f[1][0] - 1.0).abs() < 1e-4);

        encode_ping(&mut b, 7, 480, 42, "phone");
        assert_eq!(
            decode(&b),
            Some(Msg::Ping {
                t_us: 7,
                need_ms: 480,
                code: 42,
                name: "phone"
            })
        );
        encode_pong(&mut b, 7, 9, 250);
        assert_eq!(
            decode(&b),
            Some(Msg::Pong {
                t_us: 7,
                sender_us: 9,
                delay_ms: 250
            })
        );
        encode_note(&mut b, 3, "Asha", "chai? ☕");
        assert_eq!(
            decode(&b),
            Some(Msg::Note {
                id: 3,
                name: "Asha",
                text: "chai? ☕"
            })
        );
        assert_eq!(decode(&[4, 0, 0, 0, 0, 9, 65]), None); // name longer than the packet
        assert_eq!(decode(DENIED), Some(Msg::Denied));
        assert_eq!(decode(&[1, 2]), None);
    }
}
