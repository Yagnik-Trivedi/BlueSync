//! Screen sharing: sharing this PC (with consent) and helping on another one.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::net::IpAddr;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use engine::access::{Access, Device, PhoneLink};
use engine::remote::{Answer, Host, HostState, Picture, Viewer, ViewerState, pc_name};
use engine::screen::Input;
use engine::{platform, store};
use slint::platform::Key;
use slint::{
    CloseRequestResponse, ComponentHandle, Image, LogicalSize, ModelRc, PhysicalPosition,
    PlatformError, Rgb8Pixel, SharedPixelBuffer, SharedString, Timer, TimerMode, VecModel, Weak,
};

use crate::{App, AskWindow, ShareBar, ShareUi, ViewerWindow, qr_image};

const TICK: Duration = Duration::from_millis(33);
const WHEEL_PER_PX: f32 = 2.0; // Slint: 60 px a notch, Windows: 120

const TAILSCALE_URL: &str = "https://tailscale.com/download";
/// One wheel notch swipes this part of the phone's height.
const SWIPE: f32 = 0.15;
const SWIPE_MS: u32 = 150;
const MAX_PATH: usize = 200;

type Shared = Rc<RefCell<Share>>;

pub struct Share {
    win: Weak<App>,
    host: Option<Hosting>,
    view: Option<Viewing>,
    access: Option<Anywhere>,
    timer: Timer,
}

/// Control from anywhere (engine::access), while it is switched on.
struct Anywhere {
    access: Access,
    /// Pairing question on screen: (id, window).
    ask: Option<(u64, AskWindow)>,
    /// On screen exactly while a phone controls this PC.
    bar: Option<ShareBar>,
    phone: Option<PhoneView>,
    shown: Option<(Option<String>, Option<String>, Vec<Device>)>,
}

/// An Android phone's screen.
struct PhoneView {
    link: Arc<PhoneLink>,
    window: ViewerWindow,
    seen: u64,
    at: (u16, u16),
    /// The finger that is down: since when, and where it went.
    finger: Option<(Instant, Vec<(u16, u16)>)>,
    swiped: Option<Instant>,
}

struct Hosting {
    host: Host,
    shown: HostState,
    ask: AskWindow,
    bar: ShareBar,
}

struct Viewing {
    viewer: Viewer,
    shown: ViewerState,
    window: ViewerWindow,
    seen: u64,
    /// Character keys held as part of a shortcut such as Ctrl+C.
    shortcuts: BTreeSet<char>,
}

impl Share {
    pub fn new(app: &App) -> Shared {
        let share = Rc::new(RefCell::new(Share {
            win: app.as_weak(),
            host: None,
            view: None,
            access: None,
            timer: Timer::default(),
        }));
        connect(&share, &app.global::<ShareUi>());
        share
    }

    /// On quit. Waits briefly, so that keys a helper holds down are let go.
    pub fn end(&mut self) {
        self.view = None;
        if let Some(a) = self.access.take() {
            a.access.stop();
            let t0 = Instant::now();
            while !a.access.active().is_empty() && t0.elapsed().as_millis() < 500 {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        if let Some(h) = self.host.take() {
            h.host.stop();
            let t0 = Instant::now();
            while !matches!(h.host.state(), HostState::Ended(_)) && t0.elapsed().as_millis() < 500 {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

fn connect(share: &Shared, win: &ShareUi) {
    let s = share.clone();
    win.on_share(move || {
        let r = start_host(&s);
        if let (Err(e), Some(w)) = (r, s.borrow().win.upgrade()) {
            let w = w.global::<ShareUi>();
            w.set_host_status(format!("Could not start: {e}").into());
        }
    });
    let s = share.clone();
    win.on_stop_share(move || stop_host(&s));
    let s = share.clone();
    win.on_connect(move |addr, code, control| {
        let r = start_view(&s, &addr, &code, control);
        if let (Err(e), Some(w)) = (r, s.borrow().win.upgrade()) {
            let w = w.global::<ShareUi>();
            w.set_viewer_status(e.into());
        }
    });
    let s = share.clone();
    win.on_disconnect(move || stop_view(&s));
    let s = share.clone();
    win.on_set_access(move |on| set_access(&s, on));
    let s = share.clone();
    win.on_unpair(move |i| {
        if let Some(a) = &s.borrow().access
            && let Some(d) = a.access.devices().get(i as usize)
        {
            let _ = a.access.remove(&d.token);
        }
    });
    let w = share.borrow().win.clone();
    win.on_choose_folder(move || {
        let w = w.clone();
        platform::choose_folder(move |folder| {
            let _ = w.upgrade_in_event_loop(move |app| {
                let folder = folder.to_string_lossy().into_owned();
                app.global::<ShareUi>().invoke_folder_chosen(folder.into());
            });
        });
    });
    let s = share.clone();
    win.on_folder_chosen(move |folder| set_folder(&s, Some(PathBuf::from(folder.as_str()))));
    let s = share.clone();
    win.on_stop_folder(move || set_folder(&s, None));
    win.on_get_tailscale(|| platform::open_url(TAILSCALE_URL));
}

/// At app start: switches control from anywhere on again if it was on.
pub fn resume(share: &Shared) {
    if store::load_access() {
        set_access(share, true);
    }
}

fn set_folder(share: &Shared, folder: Option<PathBuf>) {
    let s = share.borrow();
    let (Some(a), Some(w)) = (&s.access, s.win.upgrade()) else {
        return; // switched off while the dialog was open
    };
    let w = w.global::<ShareUi>();
    let note = if folder.as_ref().is_some_and(|f| f.parent().is_none()) {
        "Choose a folder, not a whole drive.".to_string()
    } else {
        match a.access.set_folder(folder) {
            Ok(()) => String::new(),
            Err(e) => format!("Could not change it: {e}"),
        }
    };
    w.set_folder_note(note.into());
    w.set_folder(folder_text(&a.access));
}

fn folder_text(access: &Access) -> SharedString {
    (access.folder()).map_or(SharedString::new(), |f| f.to_string_lossy().as_ref().into())
}

fn set_access(share: &Shared, on: bool) {
    let _ = store::save_access(on);
    let s = &mut *share.borrow_mut();
    if let Some(w) = s.win.upgrade() {
        let w = w.global::<ShareUi>();
        w.set_access(on);
    }
    if on && s.access.is_none() {
        let access = Access::start();
        if let Some(w) = s.win.upgrade() {
            w.global::<ShareUi>().set_folder(folder_text(&access));
        }
        s.access = Some(Anywhere {
            access,
            ask: None,
            bar: None,
            phone: None,
            shown: None,
        });
        start_timer(s, share);
    } else if !on && let Some(a) = s.access.take() {
        a.access.stop();
        if let Some((_, w)) = &a.ask {
            let _ = w.hide();
        }
        if let Some(b) = &a.bar {
            let _ = b.hide();
        }
        if let Some(p) = &a.phone {
            let _ = p.window.hide();
        }
        if let Some(w) = s.win.upgrade() {
            let w = w.global::<ShareUi>();
            w.set_access_url(SharedString::new());
            w.set_access_status(SharedString::new());
            w.set_paired(ModelRc::default());
        }
    }
}

fn tick_access(s: &mut Share, share: &Shared) {
    let Some(a) = &mut s.access else { return };

    let ask = a.access.ask();
    if ask.as_ref().map(|q| q.id) != a.ask.as_ref().map(|(id, _)| *id) {
        if let Some((_, w)) = a.ask.take() {
            let _ = w.hide();
        }
        if let Some(q) = ask {
            match pairing_window(share, q.id) {
                Ok(w) => {
                    w.set_who(format!("{} ({})", q.name, q.ip).into());
                    w.set_number(q.number.into());
                    w.set_wants_control(true);
                    if w.show().is_err() {
                        a.access.answer(q.id, false);
                    }
                    a.ask = Some((q.id, w));
                }
                Err(_) => a.access.answer(q.id, false),
            }
        }
    }

    // The engine lets nobody in before the bar is up, and cuts them off without it.
    let names = a.access.active();
    if names.is_empty() {
        a.access.set_bar_up(false);
        if let Some(b) = a.bar.take() {
            let _ = b.hide();
        }
    } else {
        if a.bar.is_none()
            && let Ok(b) = access_bar(share)
        {
            a.bar = Some(b);
        }
        if let Some(b) = &a.bar {
            b.set_text(format!("{} can see and control this PC.", names.join(", ")).into());
        }
        a.access.set_bar_up(a.bar.is_some());
    }

    if let Some(w) = s.win.upgrade() {
        let w = w.global::<ShareUi>();
        let now = (a.access.url(), a.access.error(), a.access.devices());
        if a.shown.as_ref() != Some(&now) {
            let (url, error, devices) = &now;
            w.set_access_status(match (url, error) {
                (_, Some(e)) => format!("Not working: {e}").into(),
                (None, _) => "Tailscale is not connected on this PC. Install it, or sign in; this continues by itself.".into(),
                _ => "On.".into(),
            });
            if let Some(url) = url {
                w.set_access_qr(qr_image(url));
            }
            w.set_access_url(url.clone().unwrap_or_default().into());
            let names: Vec<SharedString> = (devices.iter())
                .map(|d| format!("{} ({})", d.name, d.ip).into())
                .collect();
            w.set_paired(ModelRc::new(VecModel::from(names)));
            a.shown = Some(now);
        }
    }

    let link = a.access.phone();
    if link.as_ref().map(|l| l.id) != a.phone.as_ref().map(|p| p.link.id) {
        if let Some(p) = a.phone.take() {
            let _ = p.window.hide();
        }
        if let Some(link) = link {
            match phone_window(share, &link) {
                Ok(window) => {
                    a.phone = Some(PhoneView {
                        link,
                        window,
                        seen: 0,
                        at: (0, 0),
                        finger: None,
                        swiped: None,
                    });
                }
                Err(_) => link.close(),
            }
        }
    }
    if let Some(p) = &mut a.phone {
        let window = &p.window;
        p.link.picture(&mut p.seen, |pic| show_picture(window, pic));
    }
}

fn pairing_window(share: &Shared, id: u64) -> Result<AskWindow, PlatformError> {
    let w = AskWindow::new()?;
    let answer = |allow: bool| {
        let s = share.clone();
        move || {
            if let Some(a) = &s.borrow().access {
                a.access.answer(id, allow);
            }
        }
    };
    w.on_deny(answer(false));
    w.on_control(answer(true));
    on_close(w.window(), answer(false));
    Ok(w)
}

/// Its Stop switches the whole access off, so a lost phone cannot simply connect again.
fn access_bar(share: &Shared) -> Result<ShareBar, PlatformError> {
    let b = ShareBar::new()?;
    let s = share.clone();
    b.on_stop(move || set_access(&s, false));
    let s = share.clone();
    on_close(b.window(), move || set_access(&s, false));
    show_bar(&b, 2)?;
    Ok(b)
}

fn phone_window(share: &Shared, link: &PhoneLink) -> Result<ViewerWindow, PlatformError> {
    let w = ViewerWindow::new()?;
    w.set_name(link.name.clone().into());
    w.set_phone(true);
    w.window().set_size(LogicalSize::new(400.0, 860.0));
    /// Runs `f` on the phone view, if it is still there.
    fn with(share: &Shared, f: impl FnOnce(&mut PhoneView)) {
        if let Ok(mut s) = share.try_borrow_mut()
            && let Some(p) = s.access.as_mut().and_then(|a| a.phone.as_mut())
        {
            f(p);
        }
    }
    let s = share.clone();
    w.on_moved(move |x, y| {
        with(&s, |p| {
            p.at = (to_u16(x), to_u16(y));
            if let Some((_, path)) = &mut p.finger
                && path.len() < MAX_PATH
                && path.last() != Some(&p.at)
            {
                path.push(p.at);
            }
        });
    });
    let s = share.clone();
    w.on_button(move |b, down| {
        with(&s, |p| match (b, down) {
            (0, true) => p.finger = Some((Instant::now(), vec![p.at])),
            // ponytail: sent when the finger goes up; Android can also continue a stroke live
            (0, false) => {
                if let Some((since, path)) = p.finger.take() {
                    p.link.touch(&path, since.elapsed().as_millis() as u32);
                }
            }
            (1, true) => p.link.button(1),
            (2, true) => p.link.button(2),
            _ => {}
        });
    });
    let s = share.clone();
    w.on_wheel(move |_, y| {
        with(&s, |p| {
            // a new gesture cancels the one that is still running
            let busy = |t: Instant| t.elapsed().as_millis() < SWIPE_MS as u128 + 50;
            if y == 0.0 || p.swiped.is_some_and(busy) {
                return;
            }
            p.swiped = Some(Instant::now());
            let to = p.at.1 as f32 / 65_535.0 + SWIPE * y.signum();
            p.link.touch(&[p.at, (p.at.0, to_u16(to))], SWIPE_MS);
        });
    });
    let s = share.clone();
    w.on_key(move |text, down, shortcut| {
        with(&s, |p| {
            for c in text.chars().filter(|_| down) {
                match virtual_key(c) {
                    Some(0x08) => p.link.erase(),
                    Some(0x0d) => p.link.enter(),
                    Some(0x1b) => p.link.button(1),
                    Some(0x24) => p.link.button(2),
                    Some(_) => {}
                    None if shortcut || c.is_control() || is_private(c) => {}
                    None => p.link.text(c),
                }
            }
        });
    });
    let s = share.clone();
    w.on_phone_button(move |n| with(&s, |p| p.link.button(n as u8)));
    let s = share.clone();
    on_close(w.window(), move || with(&s, |p| p.link.close()));
    w.show()?;
    Ok(w)
}

fn to_u16(v: f32) -> u16 {
    (v.clamp(0.0, 1.0) * 65_535.0) as u16
}

/// Slint's codes for keys that type nothing.
fn is_private(c: char) -> bool {
    ('\u{e000}'..='\u{f8ff}').contains(&c)
}

fn start_host(share: &Shared) -> Result<(), Box<dyn std::error::Error>> {
    // Created first: without the question and the Stop bar nothing may be shared.
    let (ask, bar) = (AskWindow::new()?, ShareBar::new()?);
    let answer = |a: Answer| {
        let s = share.clone();
        move || {
            if let Some(h) = &s.borrow().host {
                h.host.answer(a);
            }
        }
    };
    ask.on_deny(answer(Answer::Deny));
    ask.on_see(answer(Answer::See));
    ask.on_control(answer(Answer::Control));
    on_close(ask.window(), answer(Answer::Deny));
    let s = share.clone();
    bar.on_stop(move || stop_host(&s));
    let s = share.clone();
    on_close(bar.window(), move || stop_host(&s)); // never share without the bar
    let host = Host::start()?;
    let s = &mut *share.borrow_mut();
    if let Some(w) = s.win.upgrade() {
        let w = w.global::<ShareUi>();
        w.set_sharing(true);
        w.set_code(host.code.clone().into());
        w.set_addresses(Host::addresses().join("  or  ").into());
        w.set_host_status("Waiting for the other PC…".into());
    }
    s.host = Some(Hosting {
        host,
        shown: HostState::Waiting,
        ask,
        bar,
    });
    start_timer(s, share);
    Ok(())
}

fn stop_host(share: &Shared) {
    if let Some(h) = &share.borrow().host {
        h.host.stop(); // the timer then sees Ended and tidies up
    }
}

fn stop_view(share: &Shared) {
    if let Some(v) = &share.borrow().view {
        v.viewer.stop();
    }
}

fn start_view(share: &Shared, addr: &str, code: &str, control: bool) -> Result<(), String> {
    let addr: IpAddr = (addr.trim().parse())
        .map_err(|_| "Enter the address exactly as the other PC shows it.".to_string())?;
    let code = code.trim();
    if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
        return Err("The code has 6 digits.".into());
    }
    let window = ViewerWindow::new().map_err(|e| e.to_string())?;
    window.set_name(format!("Screen of {addr}").into());
    connect_input(share, &window);
    let s = share.clone();
    window.on_leave(move || stop_view(&s));
    let w = window.as_weak();
    window.on_toggle_full_screen(move || {
        if let Some(w) = w.upgrade() {
            let w = w.window();
            w.set_fullscreen(!w.is_fullscreen());
        }
    });
    let s = &mut *share.borrow_mut();
    if let Some(w) = s.win.upgrade() {
        let w = w.global::<ShareUi>();
        w.set_viewing(true);
        w.set_viewer_status("Connecting…".into());
    }
    s.view = Some(Viewing {
        viewer: Viewer::connect(addr, code.into(), pc_name(), control),
        shown: ViewerState::Connecting,
        window,
        seen: 0,
        shortcuts: BTreeSet::new(),
    });
    start_timer(s, share);
    Ok(())
}

/// Sends what the helper does in the viewer window to the other PC.
fn connect_input(share: &Shared, window: &ViewerWindow) {
    let sender = || {
        let s = share.clone();
        move |i: Input| {
            if let Some(v) = &s.borrow().view {
                v.viewer.send(i);
            }
        }
    };
    let send = sender();
    window.on_moved(move |x, y| {
        send(Input::Move(to_u16(x), to_u16(y)));
    });
    let send = sender();
    window.on_button(move |b, down| send(Input::Button(b as u8, down)));
    let send = sender();
    window.on_wheel(move |x, y| {
        let notches = |v: f32| (v * WHEEL_PER_PX) as i16;
        send(Input::Wheel(-notches(x), notches(y))); // Windows: positive = right
    });
    let s = share.clone();
    window.on_key(move |text, down, shortcut| {
        if let Some(v) = &mut s.borrow_mut().view {
            for c in text.chars() {
                if let Some(i) = key_input(c, down, shortcut, &mut v.shortcuts) {
                    v.viewer.send(i);
                }
            }
        }
    });
    /// Runs `f` on the connection, if it is still there.
    fn with(share: &Shared, f: impl FnOnce(&Viewer)) {
        if let Some(v) = &share.borrow().view {
            f(&v.viewer);
        }
    }
    let s = share.clone();
    window.on_next_monitor(move || with(&s, Viewer::next_monitor));
    let s = share.clone();
    window.on_set_sound(move |on| with(&s, |v| v.set_sound(on)));
    let s = share.clone();
    window.on_get_clipboard(move || with(&s, Viewer::get_clipboard));
    let s = share.clone();
    window.on_send_clipboard(move || with(&s, Viewer::send_clipboard));
    let s = share.clone();
    window.on_released_all(move || {
        // Busy only while the timer closes this window; closing releases everything too.
        if let Ok(mut s) = s.try_borrow_mut()
            && let Some(v) = &mut s.view
        {
            v.shortcuts.clear();
            v.viewer.send(Input::ReleaseAll);
        }
    });
    let s = share.clone();
    on_close(window.window(), move || stop_view(&s));
}

/// A key event from Slint → what to press on the other PC.
fn key_input(c: char, down: bool, shortcut: bool, held: &mut BTreeSet<char>) -> Option<Input> {
    if let Some(vk) = virtual_key(c) {
        return Some(Input::Key(vk, down));
    }
    if c.is_control() || is_private(c) {
        return None; // a special key Windows has no use for here
    }
    let lower = c.to_lowercase().next().unwrap_or(c);
    match (down, shortcut) {
        (true, true) => {
            held.insert(lower);
            Some(Input::Shortcut(lower, true))
        }
        (true, false) => Some(Input::Char(c)),
        (false, _) => held.remove(&lower).then_some(Input::Shortcut(lower, false)),
    }
}

/// Windows virtual key code of a non-character key.
fn virtual_key(c: char) -> Option<u16> {
    const KEYS: [(Key, u16); 25] = [
        (Key::Backspace, 0x08),
        (Key::Tab, 0x09),
        (Key::Backtab, 0x09), // Shift is held already
        (Key::Return, 0x0d),
        (Key::Shift, 0x10),
        (Key::ShiftR, 0x10),
        (Key::Control, 0x11),
        (Key::ControlR, 0x11),
        (Key::Alt, 0x12),
        (Key::Pause, 0x13),
        (Key::CapsLock, 0x14),
        (Key::Escape, 0x1b),
        (Key::PageUp, 0x21),
        (Key::PageDown, 0x22),
        (Key::End, 0x23),
        (Key::Home, 0x24),
        (Key::LeftArrow, 0x25),
        (Key::UpArrow, 0x26),
        (Key::RightArrow, 0x27),
        (Key::DownArrow, 0x28),
        (Key::Insert, 0x2d),
        (Key::Delete, 0x2e),
        (Key::Meta, 0x5b),
        (Key::MetaR, 0x5c),
        (Key::Menu, 0x5d),
    ];
    let f1 = char::from(Key::F1) as u32;
    if (f1..f1 + 12).contains(&(c as u32)) {
        return Some(0x70 + (c as u32 - f1) as u16);
    }
    (KEYS.iter())
        .find(|(k, _)| char::from(*k) == c)
        .map(|&(_, vk)| vk)
}

/// Runs only while sharing, viewing or reachable from anywhere.
fn start_timer(s: &Share, share: &Shared) {
    let share = share.clone();
    s.timer.start(TimerMode::Repeated, TICK, move || {
        let s = &mut *share.borrow_mut();
        tick_host(s);
        tick_view(s);
        tick_access(s, &share);
        if s.host.is_none() && s.view.is_none() && s.access.is_none() {
            s.timer.stop();
        }
    });
}

fn tick_host(s: &mut Share) {
    let Some(h) = &mut s.host else { return };
    let state = h.host.state();
    if state == h.shown {
        return;
    }
    h.shown = state.clone();
    let set_status = |text: String| {
        if let Some(w) = s.win.upgrade() {
            let w = w.global::<ShareUi>();
            w.set_host_status(text.into());
        }
    };
    let _ = h.ask.hide();
    match state {
        HostState::Waiting => {}
        HostState::Asking {
            name,
            addr,
            control,
        } => {
            set_status(format!("{name} is asking to connect."));
            h.ask.set_who(format!("{name} ({addr})").into());
            h.ask.set_wants_control(control);
            if h.ask.show().is_err() {
                h.host.answer(Answer::Deny);
            }
        }
        HostState::Sharing { name, control } => {
            let what = if control { "see and control" } else { "see" };
            let text = format!("{name} can {what} this PC.");
            h.bar.set_text(text.clone().into());
            if show_bar(&h.bar, 0).is_err() {
                h.host.stop(); // never share without the bar
            }
            if let Some(w) = s.win.upgrade() {
                let w = w.global::<ShareUi>();
                w.set_code(SharedString::new()); // used up
            }
            set_status(text);
        }
        HostState::Ended(why) => {
            let _ = h.bar.hide();
            if let Some(w) = s.win.upgrade() {
                let w = w.global::<ShareUi>();
                w.set_sharing(false);
            }
            set_status(why);
            s.host = None;
        }
    }
}

/// Closing the window with its X does `f`.
pub fn on_close(window: &slint::Window, f: impl Fn() + 'static) {
    window.on_close_requested(move || {
        f();
        CloseRequestResponse::HideWindow
    });
}

/// `row` 0: a PC is connected, 1: the phones see the screen. Both can be on.
pub fn show_bar(bar: &ShareBar, row: i32) -> Result<(), PlatformError> {
    bar.show()?;
    // Right of the message pop-up.
    bar.window()
        .set_position(PhysicalPosition::new(700, 90 * row));
    Ok(())
}

fn show_picture(window: &ViewerWindow, p: &Picture) {
    let (w, h) = (p.width as u32, p.height as u32);
    let buf = SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(&p.rgb, w, h);
    window.set_picture(Image::from_rgb8(buf));
}

fn tick_view(s: &mut Share) {
    let Some(v) = &mut s.view else { return };
    let window = &v.window;
    v.viewer.picture(&mut v.seen, |p| show_picture(window, p));
    window.set_note(v.viewer.note().into());
    let state = v.viewer.state();
    if state == v.shown {
        return;
    }
    v.shown = state.clone();
    let text = match state {
        ViewerState::Connecting => "Connecting…".to_string(),
        ViewerState::Asking => "Waiting for the other person to allow it…".into(),
        ViewerState::Live { control } => {
            window.set_control(control);
            if window.show().is_err() {
                v.viewer.stop();
            }
            if control {
                "Connected. Click in the picture to use the other PC.".into()
            } else {
                "Connected, view only.".into()
            }
        }
        ViewerState::Ended(why) => {
            let _ = window.hide();
            if let Some(w) = s.win.upgrade() {
                let w = w.global::<ShareUi>();
                w.set_viewing(false);
            }
            s.view = None;
            why
        }
    };
    if let Some(w) = s.win.upgrade() {
        let w = w.global::<ShareUi>();
        w.set_viewer_status(text.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_become_input() {
        let mut held = BTreeSet::new();
        let mut key = |c, down, shortcut| key_input(c, down, shortcut, &mut held);
        assert_eq!(key('a', true, false), Some(Input::Char('a')));
        assert_eq!(key('a', false, false), None);
        assert_eq!(key('C', true, true), Some(Input::Shortcut('c', true)));
        // Ctrl was let go first: the C must still come up
        assert_eq!(key('c', false, false), Some(Input::Shortcut('c', false)));
        let enter = Key::Return.into();
        assert_eq!(key(enter, true, false), Some(Input::Key(0x0d, true)));
        assert_eq!(
            key(Key::F12.into(), true, false),
            Some(Input::Key(0x7b, true))
        );
    }
}
