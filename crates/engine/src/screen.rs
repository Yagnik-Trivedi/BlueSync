//! Windows screen capture (GDI) and mouse/keyboard injection for screen sharing.
//! Platform module: `unsafe` is allowed here, as in platform.rs.

use std::collections::BTreeSet;
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, EnumDisplayMonitors, GdiFlush, GetDC, HBITMAP, HDC,
    HGDIOBJ, HMONITOR, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSE_EVENT_FLAGS,
    MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput,
    VIRTUAL_KEY, VkKeyScanW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSORINFO, DI_NORMAL, DrawIconEx, GetCursorInfo, GetSystemMetrics,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};
use windows::core::{BOOL, Error, Result};

/// The monitors in desktop pixels, the main one first.
fn monitors() -> Vec<RECT> {
    unsafe extern "system" fn add(_: HMONITOR, _: HDC, r: *mut RECT, list: LPARAM) -> BOOL {
        // SAFETY: Windows passes a valid rectangle, and `list` is the Vec below.
        unsafe { (*(list.0 as *mut Vec<RECT>)).push(*r) };
        true.into()
    }
    let mut list: Vec<RECT> = Vec::new();
    let to = LPARAM(&raw mut list as isize);
    // SAFETY: `list` outlives the call, which runs `add` on this thread.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), to) };
    list.sort_by_key(|r| (r.left != 0 || r.top != 0, r.left, r.top)); // the main one is at 0,0
    list
}

/// Monitor number `n`, or the main one if that was unplugged.
fn monitor(n: usize) -> RECT {
    let list = monitors();
    (list.get(n).or(list.first()).copied()).unwrap_or_default()
}

/// Which monitor is shown.
#[derive(Default)]
pub struct Monitor(AtomicUsize);

impl Monitor {
    pub fn get(&self) -> usize {
        self.0.load(Relaxed)
    }

    pub fn next(&self) {
        let n = (self.get() + 1) % monitors().len().max(1);
        self.0.store(n, Relaxed);
    }
}

/// Copies a monitor's picture into memory. Use on the thread that created it.
pub struct Grabber {
    screen: HDC,
    mem: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *const u8,
    number: usize,
    area: RECT,
    pub width: usize,
    pub height: usize,
}

impl Grabber {
    pub fn new(number: usize) -> Result<Grabber> {
        let area = monitor(number);
        let (w, h) = (area.right - area.left, area.bottom - area.top);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top row first
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        // SAFETY: GDI objects are created here, kept in the struct and freed in Drop.
        unsafe {
            let screen = GetDC(None);
            let mem = CreateCompatibleDC(Some(screen));
            let bitmap =
                match CreateDIBSection(Some(mem), &info, DIB_RGB_COLORS, &mut bits, None, 0) {
                    Ok(b) if !bits.is_null() => b,
                    _ => {
                        let _ = DeleteDC(mem);
                        ReleaseDC(None, screen);
                        return Err(Error::from_thread());
                    }
                };
            let old = SelectObject(mem, bitmap.into());
            Ok(Grabber {
                screen,
                mem,
                bitmap,
                old,
                bits: bits as *const u8,
                number,
                area,
                width: w as usize,
                height: h as usize,
            })
        }
    }

    /// Another monitor is wanted, or this one changed: make a new `Grabber`.
    pub fn outdated(&self, number: usize) -> bool {
        number != self.number || monitor(number) != self.area
    }

    /// The screen now, BGRA rows from the top. Fails while Windows shows a protected
    /// screen (lock screen, admin prompt).
    pub fn grab(&mut self) -> Result<&[u8]> {
        // SAFETY: valid DCs; `bits` points at width*height*4 bytes owned by `bitmap`, and
        // GdiFlush makes sure GDI is done writing before we read.
        unsafe {
            let (w, h) = (self.width as i32, self.height as i32);
            BitBlt(
                self.mem,
                0,
                0,
                w,
                h,
                Some(self.screen),
                self.area.left,
                self.area.top,
                SRCCOPY | CAPTUREBLT,
            )?;
            let mut c = CURSORINFO {
                cbSize: size_of::<CURSORINFO>() as u32,
                ..Default::default()
            };
            if GetCursorInfo(&mut c).is_ok() && c.flags == CURSOR_SHOWING {
                // ponytail: ignores the cursor's hot spot, so it is a few pixels off
                let (x, y) = (
                    c.ptScreenPos.x - self.area.left,
                    c.ptScreenPos.y - self.area.top,
                );
                let _ = DrawIconEx(self.mem, x, y, c.hCursor.into(), 0, 0, 0, None, DI_NORMAL);
            }
            let _ = GdiFlush();
            Ok(std::slice::from_raw_parts(
                self.bits,
                self.width * self.height * 4,
            ))
        }
    }
}

impl Drop for Grabber {
    fn drop(&mut self) {
        // SAFETY: frees what new() created, each once.
        unsafe {
            SelectObject(self.mem, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.mem);
            ReleaseDC(None, self.screen);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    /// Position on the shown monitor, 0..=65535 from left/top.
    Move(u16, u16),
    /// 0 left, 1 right, 2 middle; pressed?
    Button(u8, bool),
    /// Wheel, in 1/120 notches: horizontal, vertical.
    Wheel(i16, i16),
    /// Windows virtual key code (Enter, arrows, Ctrl…); pressed?
    Key(u16, bool),
    /// A typed character.
    Char(char),
    /// A character key pressed together with Ctrl/Alt/Win (shortcuts); pressed?
    Shortcut(char, bool),
    /// Let go of everything (the viewer's window lost focus).
    ReleaseAll,
}

/// Plays a remote person's input on this PC, and lets go of everything on drop.
#[derive(Default)]
pub struct Injector {
    keys: BTreeSet<u16>,
    buttons: BTreeSet<u8>,
    /// The monitor that positions refer to.
    pub monitor: usize,
}

impl Injector {
    pub fn play(&mut self, input: Input) {
        match input {
            Input::Move(x, y) => {
                let (x, y) = on_desktop(monitor(self.monitor), x, y);
                let flags = MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;
                mouse(flags, x, y, 0);
            }
            Input::Button(b, down) => {
                let flag = match (b, down) {
                    (0, true) => MOUSEEVENTF_LEFTDOWN,
                    (0, false) => MOUSEEVENTF_LEFTUP,
                    (1, true) => MOUSEEVENTF_RIGHTDOWN,
                    (1, false) => MOUSEEVENTF_RIGHTUP,
                    (2, true) => MOUSEEVENTF_MIDDLEDOWN,
                    (2, false) => MOUSEEVENTF_MIDDLEUP,
                    _ => return,
                };
                if down {
                    self.buttons.insert(b);
                } else {
                    self.buttons.remove(&b);
                }
                mouse(flag, 0, 0, 0);
            }
            Input::Wheel(dx, dy) => {
                if dy != 0 {
                    mouse(MOUSEEVENTF_WHEEL, 0, 0, dy as i32);
                }
                if dx != 0 {
                    mouse(MOUSEEVENTF_HWHEEL, 0, 0, dx as i32);
                }
            }
            Input::Key(vk, down) => self.key(vk, down),
            Input::Char(c) => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    key(0, *unit, KEYEVENTF_UNICODE);
                    key(0, *unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP);
                }
            }
            Input::Shortcut(c, down) => {
                let lower = c.to_lowercase().next().unwrap_or(c);
                // SAFETY: plain lookup in the current keyboard layout.
                let vk = unsafe { VkKeyScanW(lower as u32 as u16) };
                if vk != -1 {
                    self.key(vk as u16 & 0xff, down);
                }
            }
            Input::ReleaseAll => self.release_all(),
        }
    }

    fn key(&mut self, vk: u16, down: bool) {
        if down {
            self.keys.insert(vk);
        } else {
            self.keys.remove(&vk);
        }
        // Page/arrow/insert/delete keys and the Windows key share codes with the number pad.
        let mut flags = match vk {
            0x21..=0x28 | 0x2d | 0x2e | 0x5b | 0x5c => KEYEVENTF_EXTENDEDKEY,
            _ => KEYBD_EVENT_FLAGS(0),
        };
        if !down {
            flags |= KEYEVENTF_KEYUP;
        }
        key(vk, 0, flags);
    }

    fn release_all(&mut self) {
        for vk in std::mem::take(&mut self.keys) {
            self.key(vk, false);
        }
        for b in std::mem::take(&mut self.buttons) {
            self.play(Input::Button(b, false));
        }
    }
}

impl Drop for Injector {
    fn drop(&mut self) {
        self.release_all();
    }
}

/// Position on a monitor → on the whole desktop, both 0..=65535.
fn on_desktop(area: RECT, x: u16, y: u16) -> (i32, i32) {
    // SAFETY: plain metric queries.
    let metric = |m| unsafe { GetSystemMetrics(m) } as i64;
    let to = |v: u16, from: i32, until: i32, start: i64, size: i64| {
        let px = from as i64 + v as i64 * (until - from - 1).max(0) as i64 / 65_535;
        ((px - start) * 65_535 / (size - 1).max(1)) as i32
    };
    let (left, top) = (metric(SM_XVIRTUALSCREEN), metric(SM_YVIRTUALSCREEN));
    let (w, h) = (metric(SM_CXVIRTUALSCREEN), metric(SM_CYVIRTUALSCREEN));
    (
        to(x, area.left, area.right, left, w),
        to(y, area.top, area.bottom, top, h),
    )
}

fn mouse(flags: MOUSE_EVENT_FLAGS, dx: i32, dy: i32, data: i32) {
    send(INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: data as u32,
                dwFlags: flags,
                ..Default::default()
            },
        },
    });
}

fn key(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) {
    send(INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: flags,
                ..Default::default()
            },
        },
    });
}

fn send(input: INPUT) {
    // SAFETY: one fully initialised INPUT. Windows itself blocks input to admin windows.
    unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
}
