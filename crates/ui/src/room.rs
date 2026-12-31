//! Page of the online room (engine::room): open one, run it, or join one by its code.

use std::cell::RefCell;
use std::process::Command;
use std::rc::Rc;
use std::sync::mpsc;

use engine::room::{self, Room, View};
use engine::{clip, platform};
use slint::{ComponentHandle, SharedString, Weak};

use crate::{App, Asked, ChatLine, RoomUi, ShareBar, qr_image, share, updated};

const CLOUDFLARED_URL: &str = "https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/downloads/";

pub const PAGE: i32 = 1; // `page` in app.slint

type Shared = Rc<RefCell<Rooms>>;

pub struct Rooms {
    win: Weak<App>,
    room: Option<Room>,
    shown: Option<View>,
    /// The requests up to this id were there when the page was last looked at.
    seen: u64,
    looking: bool,
    /// On screen exactly while the guests see this one.
    bar: Option<ShareBar>,
    found: Option<mpsc::Receiver<Result<String, String>>>,
}

pub fn new(app: &App) -> Shared {
    let rooms = Rc::new(RefCell::new(Rooms {
        win: app.as_weak(),
        room: None,
        shown: None,
        seen: 0,
        looking: false,
        bar: None,
        found: None,
    }));
    connect(&rooms, &app.global::<RoomUi>());
    rooms
}

fn connect(rooms: &Shared, win: &RoomUi) {
    let on = |f: fn(&mut Rooms, &Shared)| {
        let r = rooms.clone();
        move || f(&mut r.borrow_mut(), &r)
    };
    win.on_open_room(on(|s, _| s.start()));
    win.on_close_room(on(|s, _| s.end()));
    win.on_toggle_screen(on(|s, r| s.toggle_screen(r)));
    win.on_next_monitor(on(|s, _| {
        if let Some(room) = &s.room {
            room.cast().monitor.next();
        }
    }));
    win.on_copy_link(on(|s, _| {
        if let Some(link) = s.link() {
            let r = clip::set_text(&link);
            s.note(if r.is_ok() {
                "Link copied."
            } else {
                "Could not copy it."
            });
        }
    }));
    win.on_get_tunnel(on(|s, _| {
        // winget shows its own window with what it installs.
        let args = ["install", "-e", "--id", "Cloudflare.cloudflared"];
        if platform::new_console(Command::new("winget").args(args)).is_err() {
            platform::open_url(CLOUDFLARED_URL);
        }
        s.note("Finish the installation; the room then continues by itself.");
    }));
    let r = rooms.clone();
    win.on_set_locked(move |on| {
        if let Some(room) = &r.borrow().room {
            room.set_locked(on);
        }
    });
    let r = rooms.clone();
    win.on_say(move |t| {
        if let Some(room) = &r.borrow().room {
            room.say(&t);
        }
    });
    let r = rooms.clone();
    win.on_take_request(move |i, play| {
        let s = r.borrow();
        let id = (s.shown.as_ref()).and_then(|v| Some(v.requests.get(i as usize)?.id));
        if let (Some(room), Some(id)) = (&s.room, id)
            && let Some(url) = room.take_request(id, play)
        {
            platform::open_url(&url);
        }
    });
    let r = rooms.clone();
    win.on_remove_guest(move |i| {
        let s = r.borrow();
        let id = (s.shown.as_ref()).and_then(|v| Some(v.guests.get(i as usize)?.0));
        if let (Some(room), Some(id)) = (&s.room, id) {
            room.remove_guest(id);
        }
    });
    let r = rooms.clone();
    win.on_join(move |code| {
        let s = &mut *r.borrow_mut();
        let code = code.trim();
        if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
            s.note("The room code has 6 digits.");
            return;
        }
        let Ok(code) = code.parse() else { return };
        let (tx, rx) = mpsc::channel();
        s.found = Some(rx);
        s.note("Looking for the room…");
        std::thread::spawn(move || tx.send(room::find(code)));
    });
}

impl Rooms {
    fn note(&self, text: &str) {
        if let Some(w) = self.win.upgrade() {
            let w = w.global::<RoomUi>();
            w.set_note(text.into());
        }
    }

    fn link(&self) -> Option<String> {
        let link = self.shown.as_ref()?.link.as_ref()?;
        Some(format!("{link}/#{:06}", self.room.as_ref()?.code()))
    }

    fn start(&mut self) {
        match Room::open() {
            Ok(room) => {
                if let Some(w) = self.win.upgrade() {
                    let w = w.global::<RoomUi>();
                    w.set_code(format!("{:06}", room.code()).into());
                    w.set_open(true);
                    w.set_locked(false);
                }
                self.room = Some(room);
                self.seen = 0;
                self.note("");
            }
            Err(e) => {
                if let Some(w) = self.win.upgrade() {
                    let e = format!("The room could not open: {e}");
                    w.global::<RoomUi>().set_problem(e.into());
                }
            }
        }
    }

    /// Closes the room; also on quit.
    pub fn end(&mut self) {
        self.room = None;
        self.shown = None;
        self.hide_screen();
        if let Some(w) = self.win.upgrade() {
            let w = w.global::<RoomUi>();
            w.set_open(false);
            w.set_link(SharedString::new());
            w.set_problem(SharedString::new());
        }
        self.note("");
    }

    fn hide_screen(&mut self) {
        if let Some(room) = &self.room {
            room.cast().set_on(false);
        }
        if let Some(bar) = self.bar.take() {
            let _ = bar.hide();
        }
        if let Some(w) = self.win.upgrade() {
            let w = w.global::<RoomUi>();
            w.set_casting(false);
        }
    }

    /// The guests see the screen only while a bar with a Stop button is on top.
    fn toggle_screen(&mut self, rooms: &Shared) {
        if self.bar.is_some() {
            self.hide_screen();
            return;
        }
        let Some(room) = &self.room else { return };
        let Ok(bar) = ShareBar::new() else { return };
        bar.set_text("The online room can see this screen.".into());
        let r = rooms.clone();
        bar.on_stop(move || r.borrow_mut().hide_screen());
        let r = rooms.clone();
        share::on_close(bar.window(), move || r.borrow_mut().hide_screen());
        if share::show_bar(&bar, 2).is_err() {
            return;
        }
        room.cast().set_on(true);
        self.bar = Some(bar);
        if let Some(w) = self.win.upgrade() {
            let w = w.global::<RoomUi>();
            w.set_casting(true);
        }
    }

    /// Every half second. Returns what guests wrote, for the pop-up.
    pub fn tick(&mut self) -> Vec<(String, String)> {
        if let Some(Ok(found)) = self.found.as_ref().map(|f| f.try_recv()) {
            self.found = None;
            match found {
                Ok(url) => {
                    platform::open_url(&url);
                    self.note("The room opens in your browser.");
                }
                Err(e) => self.note(&e),
            }
        }
        let Some(room) = &self.room else {
            return Vec::new();
        };
        let (view, unread) = (room.view(), room.take_unread());
        let looking = (self.win.upgrade()).is_some_and(|w| w.get_page() == PAGE && !w.get_away());
        // "New" goes away with the look, not under the eyes.
        let looked = self.looking && !looking;
        self.looking = looking;
        if looked {
            self.seen = view.requests.iter().map(|r| r.id).fold(self.seen, u64::max);
        }
        if looked || self.shown.as_ref() != Some(&view) {
            self.show(&view);
        }
        unread
    }

    fn show(&mut self, v: &View) {
        let old_link = self.link();
        self.shown = Some(v.clone());
        let link = self.link();
        let Some(w) = self.win.upgrade() else { return };
        let w = w.global::<RoomUi>();
        if link != old_link {
            w.set_qr(link.as_deref().map(qr_image).unwrap_or_default());
            w.set_link(link.unwrap_or_default().into());
        }
        w.set_no_tunnel(v.no_tunnel);
        w.set_problem(v.problem.as_str().into());
        w.set_now(v.now.as_str().into());
        let line = |who: &str, text: &str| ChatLine {
            who: who.into(),
            text: text.into(),
        };
        let requests = (v.requests.iter())
            .map(|r| Asked {
                who: r.who.as_str().into(),
                text: r.text.as_str().into(),
                fresh: r.id > self.seen,
            })
            .collect();
        w.set_requests(updated(w.get_requests(), requests));
        let guests: Vec<SharedString> = v.guests.iter().map(|g| g.1.as_str().into()).collect();
        w.set_guests(updated(w.get_guests(), guests));
        let chat: Vec<_> = v.chat.iter().map(|(who, t)| line(who, t)).collect();
        w.set_chat(updated(w.get_chat(), chat));
    }
}
