//! BlueSync desktop app (Slint UI over the engine).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use engine::{Config, OutState, OutputCfg, Session, platform, store};
use slint::{Image, Model, ModelRc, Rgb8Pixel, SharedPixelBuffer, SharedString, Timer, VecModel};

const NET_DELAY_MS: f64 = 250.0; // phones are heard this long after capture
const TOAST_LINES: usize = 4;
const CHAT_LINES: usize = 50;
const TOAST_TICKS: u32 = 20; // of the 500 ms timer: 10 s
const HOME_PAGE: i32 = 3; // `page` in app.slint
const PROJECT_URL: &str = "https://github.com/Yagnik-Trivedi/BlueSync";
const BLUETOOTH_SETTINGS: &str = "ms-settings:bluetooth";
const VB_CABLE_URL: &str = "https://vb-audio.com/Cable/";

mod room;
mod share;

slint::include_modules!();

/// Mic measurement result: (device row, latency ms) per device, or an error.
type AlignResult = Result<Vec<(usize, f64)>, String>;

struct State {
    outputs: Vec<platform::Output>,
    source_id: String,
    /// Mode the device rows belong to: delays and ticks are remembered per mode.
    theater: bool,
    /// Tab shown last (`page` in app.slint).
    page: i32,
    /// Settings changed since the last save.
    dirty: bool,
    session: Option<Arc<Session>>,
    /// Device row → index in the running session's outputs.
    map: Vec<Option<usize>>,
    store: store::Store,
    aligned: Option<mpsc::Receiver<AlignResult>>,
    toast: Option<Toast>,
    /// Shown while the phones see the laptop's screen.
    cast_bar: Option<ShareBar>,
    /// Timer ticks until the toast hides.
    toast_ticks: u32,
}

fn main() {
    if let Err(e) = run() {
        platform::message_box(&format!("BlueSync could not start: {e}"));
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    platform::com_init_ui()?;
    let _lock = engine::single_instance().ok_or("it is already running")?;
    engine::restore_after_crash();
    let app = App::new()?;
    let devs = Rc::new(VecModel::<Dev>::default());
    app.set_devices(ModelRc::from(devs.clone()));
    let (theater, source_id, page) =
        store::load_last().unwrap_or((false, String::new(), HOME_PAGE));
    let page = if (0..=HOME_PAGE).contains(&page) {
        page
    } else {
        HOME_PAGE
    };
    app.set_theater(theater);
    app.set_page(page);
    app.set_calm(store::load_calm());
    app.on_set_calm(|on| {
        let _ = store::save_calm(on);
    });
    app.set_version(env!("CARGO_PKG_VERSION").into());
    app.set_room_code(format!("{:06}", engine::room_code()).into());
    let st = Rc::new(RefCell::new(State {
        outputs: Vec::new(),
        source_id,
        theater,
        page,
        dirty: false,
        session: None,
        map: Vec::new(),
        store: store::load(),
        aligned: None,
        toast: None,
        cast_bar: None,
        toast_ticks: 0,
    }));
    refresh(&app, &devs, &mut st.borrow_mut());
    count_chosen(&app, &devs);
    app.set_hint(hint(theater, &st.borrow().outputs).into());
    share::on_close(app.window(), || {
        let _ = slint::quit_event_loop(); // an open toast must not keep the app running
    });
    app.on_next_address({
        let (w, st) = (app.as_weak(), st.clone());
        move || {
            if let (Some(app), Some(sess)) = (w.upgrade(), &st.borrow().session) {
                let urls = sess.urls();
                let i = urls.iter().position(|u| *u == app.get_url().as_str());
                if let Some(url) = urls.get(i.map_or(0, |i| (i + 1) % urls.len())) {
                    show_url(&app, url);
                }
            }
        }
    });
    app.on_send_note({
        let (w, st) = (app.as_weak(), st.clone());
        move |text| {
            if let (Some(app), Some(sess)) = (w.upgrade(), &st.borrow().session)
                && !text.trim().is_empty()
            {
                match sess.send_note("Laptop", &text) {
                    0 => app.set_message("Not sent: no phone or PC is connected.".into()),
                    _ => add_chat(&app, &[("You".into(), text.trim().into())]),
                }
            }
        }
    });
    app.on_toggle_cast({
        let (w, st) = (app.as_weak(), st.clone());
        move || {
            let Some(app) = w.upgrade() else { return };
            let s = &mut *st.borrow_mut();
            if s.cast_bar.is_some() {
                stop_cast(&app, s);
            } else if let Err(e) = start_cast(&app, s) {
                app.set_message(format!("Could not show the screen: {e}").into());
            }
        }
    });
    app.on_cast_next_monitor({
        let st = st.clone();
        move || {
            if let Some(sess) = &st.borrow().session {
                sess.cast_next_monitor();
            }
        }
    });
    app.set_autostart(platform::starts_with_windows());
    app.on_set_autostart({
        let w = app.as_weak();
        move |on| {
            if let (Err(e), Some(app)) = (platform::set_starts_with_windows(on), w.upgrade()) {
                app.set_message(format!("Could not change it: {e}").into());
                app.set_autostart(!on);
            }
        }
    });
    let share = share::Share::new(&app);
    share::resume(&share);
    let rooms = room::new(&app);
    app.on_open_link(|path| platform::open_url(&format!("{PROJECT_URL}{path}")));
    app.on_open_bluetooth(|| platform::open_url(BLUETOOTH_SETTINGS));
    app.on_get_cable(|| platform::open_url(VB_CABLE_URL));
    {
        let w = app.as_weak();
        let (st, devs) = (st.clone(), devs.clone());
        app.on_mode_changed(move || {
            if let Some(app) = w.upgrade() {
                change_mode(&app, &devs, &mut st.borrow_mut());
            }
        });
    }

    {
        let w = app.as_weak();
        app.on_start_stop({
            let (st, devs) = (st.clone(), devs.clone());
            move || {
                if let Some(app) = w.upgrade() {
                    start_stop(&app, &devs, &mut st.borrow_mut());
                }
            }
        });
    }
    app.on_toggle({
        let (w, st, devs) = (app.as_weak(), st.clone(), devs.clone());
        move |i, on| {
            update(&devs, i, |d| d.on = on);
            remember(&devs, &mut st.borrow_mut());
            if let Some(app) = w.upgrade() {
                count_chosen(&app, &devs);
            }
        }
    });
    app.on_set_delay({
        let (st, devs) = (st.clone(), devs.clone());
        move |i, v| {
            update(&devs, i, |d| d.delay = v);
            let s = &mut *st.borrow_mut();
            if let (Some(sess), Some(Some(j))) = (&s.session, s.map.get(i as usize)) {
                sess.set_delay_ms(*j, v as f64);
            }
            remember(&devs, s);
        }
    });
    app.on_set_volume({
        let (st, devs) = (st.clone(), devs.clone());
        move |i, v| {
            update(&devs, i, |d| d.volume = v);
            let s = &mut *st.borrow_mut();
            if let (Some(sess), Some(Some(j))) = (&s.session, s.map.get(i as usize)) {
                sess.set_volume(*j, v);
            }
            remember(&devs, s);
        }
    });
    {
        let w = app.as_weak();
        let st = st.clone();
        app.on_set_clicks(move |on| {
            if let (Some(app), Some(sess)) = (w.upgrade(), &st.borrow().session) {
                sess.set_clicks(on);
                app.set_clicks(on);
            }
        });
    }
    {
        let w = app.as_weak();
        let st = st.clone();
        app.on_auto_align(move || {
            let (Some(app), s) = (w.upgrade(), &mut *st.borrow_mut()) else {
                return;
            };
            let Some(sess) = s.session.clone() else {
                return;
            };
            let playing: Vec<bool> = (sess.status().iter())
                .map(|o| o.state == OutState::Playing)
                .collect();
            let rows: Vec<(usize, usize)> = (s.map.iter().enumerate())
                .filter_map(|(i, j)| Some((i, (*j)?)))
                .filter(|&(_, j)| playing.get(j) == Some(&true))
                .collect();
            if rows.len() < 2 {
                app.set_message("Auto-align needs at least two devices that are playing.".into());
                return;
            }
            app.set_message(
                "Hold all devices close to the laptop mic; each one clicks for a few seconds."
                    .into(),
            );
            let (tx, rx) = mpsc::channel();
            s.aligned = Some(rx);
            app.set_busy(true);
            std::thread::spawn(move || {
                let r = rows
                    .iter()
                    .map(|&(i, j)| sess.measure_latency_ms(j).map(|ms| (i, ms)))
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|e| e.to_string());
                let _ = tx.send(r);
            });
        });
    }
    {
        let w = app.as_weak();
        let (st, devs, rooms2) = (st.clone(), devs.clone(), rooms.clone());
        let mut ticks = 0u32;
        // Without a tray icon (some systems have no tray) everything else still works.
        let tray = Tray::new().ok();
        if let Some(tray) = &tray {
            connect_tray(tray, &app);
        }
        let tray_weak = tray.as_ref().map(|t| t.as_weak());
        let timer = Timer::default();
        timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(500),
            move || {
                if let Some(app) = w.upgrade() {
                    ticks += 1;
                    let from_room = rooms2.borrow_mut().tick();
                    tick(&app, &devs, &mut st.borrow_mut(), ticks, from_room);
                    if let Some(tray) = tray_weak.as_ref().and_then(|t| t.upgrade()) {
                        tray.set_running(app.get_running());
                        tray.set_busy(app.get_busy());
                    }
                }
            },
        );
        // Started by Windows: only the tray icon, which opens the window.
        let background = std::env::args().any(|a| a == "--background");
        if !background || tray.is_none() {
            app.show()?;
        }
        slint::run_event_loop_until_quit()?;
        share.borrow_mut().end();
        rooms.borrow_mut().end();
        drop((timer, tray));
    }
    let s = &mut *st.borrow_mut();
    note_source(&app, s);
    save(&app, s);
    if let Some(sess) = s.session.take() {
        sess.request_stop();
        drop(sess); // restores the default device and mute...
        engine::restore_after_crash(); // ...unless a mic measurement still holds the session
    }
    Ok(())
}

fn connect_tray(tray: &Tray, app: &App) {
    let w = app.as_weak();
    tray.on_open(move || {
        if let Some(app) = w.upgrade() {
            app.window().set_minimized(false);
            let _ = app.show();
        }
    });
    let w = app.as_weak();
    tray.on_start_stop(move || {
        if let Some(app) = w.upgrade() {
            app.invoke_start_stop();
        }
    });
    tray.on_exit(|| {
        let _ = slint::quit_event_loop();
    });
}

/// The phones see the screen only while a bar with a Stop button is on top.
fn start_cast(app: &App, s: &mut State) -> Result<(), slint::PlatformError> {
    let Some(sess) = &s.session else {
        return Ok(());
    };
    let bar = ShareBar::new()?;
    bar.set_text(cast_text(0).into());
    let stop = || {
        let w = app.as_weak();
        move || {
            if let Some(app) = w.upgrade() {
                app.invoke_toggle_cast();
            }
        }
    };
    bar.on_stop(stop());
    share::on_close(bar.window(), stop());
    share::show_bar(&bar, 1)?;
    sess.set_cast(true);
    s.cast_bar = Some(bar);
    app.set_casting(true);
    Ok(())
}

fn stop_cast(app: &App, s: &mut State) {
    if let Some(sess) = &s.session {
        sess.set_cast(false);
    }
    if let Some(bar) = s.cast_bar.take() {
        let _ = bar.hide();
    }
    app.set_casting(false);
}

fn cast_text(phones: u32) -> String {
    match phones {
        0 => "Your screen is shown to phones that join.".into(),
        1 => "1 phone can see this screen.".into(),
        n => format!("{n} phones can see this screen."),
    }
}

/// Counts the ticked devices for the headline; the capture source does not play.
fn count_chosen(app: &App, devs: &VecModel<Dev>) {
    let source = app.get_source_index() as usize;
    let chosen: Vec<Dev> = (devs.iter().enumerate())
        .filter(|(i, d)| d.on && *i != source)
        .map(|(_, d)| d)
        .collect();
    app.set_chosen(chosen.len() as i32);
    let names: Vec<&str> = chosen.iter().map(|d| d.name.as_str()).collect();
    app.set_chosen_names(names.join(", ").into());
    let lost = chosen.iter().find(|d| d.state == 1);
    app.set_lost(lost.map(|d| d.name.clone()).unwrap_or_default());
}

/// Adds messages to the list in the window, keeping the last few.
fn add_chat(app: &App, notes: &[(String, String)]) {
    let mut lines: Vec<ChatLine> = app.get_chat().iter().collect();
    lines.extend(notes.iter().map(|(who, text)| ChatLine {
        who: who.into(),
        text: text.into(),
    }));
    let from = lines.len().saturating_sub(CHAT_LINES);
    let lines = lines.split_off(from);
    app.set_chat(updated(app.get_chat(), lines));
}

/// The same list with new content. Rows that stay are not made again, so that only new
/// ones move in.
fn updated<T: Clone + PartialEq + 'static>(old: ModelRc<T>, new: Vec<T>) -> ModelRc<T> {
    let Some(rows) = old.as_any().downcast_ref::<VecModel<T>>() else {
        return ModelRc::new(VecModel::from(new));
    };
    while rows.row_count() > new.len() {
        rows.remove(rows.row_count() - 1);
    }
    for (i, v) in new.into_iter().enumerate() {
        match rows.row_data(i) {
            None => rows.push(v),
            Some(o) if o != v => rows.set_row_data(i, v),
            Some(_) => {}
        }
    }
    old
}

fn update(devs: &VecModel<Dev>, i: i32, f: impl FnOnce(&mut Dev)) {
    let i = i as usize;
    if let Some(mut d) = devs.row_data(i) {
        f(&mut d);
        devs.set_row_data(i, d);
    }
}

fn remember(devs: &VecModel<Dev>, s: &mut State) {
    for (o, d) in s.outputs.iter().zip(devs.iter()) {
        let v = store::DeviceSettings {
            delay_ms: d.delay as f64,
            volume: d.volume,
            on: d.on,
        };
        s.store.insert(key(s.theater, &o.id), v);
    }
    s.dirty = true; // written by tick(): a slider drag would write many times a second
}

/// A delay means something else in each mode (after the phones / after the other
/// devices), so they are remembered separately.
fn key(theater: bool, id: &str) -> String {
    if theater {
        format!("theater:{id}")
    } else {
        id.to_string()
    }
}

fn save(app: &App, s: &mut State) {
    if s.page != app.get_page() {
        s.page = app.get_page();
        s.dirty = true;
    }
    if std::mem::take(&mut s.dirty) {
        let _ = store::save(&s.store);
        let _ = store::save_last(s.theater, &s.source_id, s.page);
    }
}

/// Picks up the source chosen in the combo box.
fn note_source(app: &App, s: &mut State) {
    if let Some(o) = s.outputs.get(app.get_source_index() as usize)
        && o.id != s.source_id
    {
        s.source_id = o.id.clone();
        s.dirty = true;
    }
}

/// Index of the best capture source for a mode when none was chosen: VB-Cable for
/// Theater; else the default output, unless that is a Bluetooth device (it would be muted).
fn suggest_source(outputs: &[platform::Output], theater: bool) -> usize {
    let default = platform::default_output_id().unwrap_or_default();
    let find = |f: &dyn Fn(&platform::Output) -> bool| outputs.iter().position(f);
    theater
        .then(|| find(&|o| o.is_cable()))
        .flatten()
        .or_else(|| find(&|o| o.id == default && !o.bluetooth))
        .or_else(|| find(&|o| !o.bluetooth && !o.is_cable()))
        .unwrap_or(0)
}

fn change_mode(app: &App, devs: &VecModel<Dev>, s: &mut State) {
    remember(devs, s);
    s.theater = app.get_theater();
    let src = suggest_source(&s.outputs, s.theater);
    s.source_id = s.outputs.get(src).map_or(String::new(), |o| o.id.clone());
    app.set_source_index(src as i32);
    devs.set_vec(rows(s));
    app.set_hint(hint(s.theater, &s.outputs).into());
}

fn rows(s: &State) -> Vec<Dev> {
    (s.outputs.iter())
        .map(|o| {
            let set = s.store.get(&key(s.theater, &o.id)).copied();
            let set = set.unwrap_or_default();
            Dev {
                name: o.name.clone().into(),
                on: set.on,
                bluetooth: o.bluetooth,
                state: 0,
                delay: set.delay_ms as f32,
                volume: set.volume,
                status: SharedString::new(),
            }
        })
        .collect()
}

fn hint(theater: bool, outputs: &[platform::Output]) -> String {
    if let (true, Some(cable)) = (theater, outputs.iter().find(|o| o.is_cable())) {
        format!(
            "To play here too, capture from \"{}\" and use the speakers. They follow the phones by themselves; use the delay only to fine-tune by ear (Bluetooth speakers need a negative one).",
            cable.name
        )
    } else if theater {
        "Only the phones play; the laptop stays silent. To play here too, install VB-CABLE.".into()
    } else {
        "Choose up to 5 devices and press Start. The laptop itself stays silent. Line them up once with test clicks or the mic; BlueSync remembers it.".into()
    }
}

/// Re-list outputs while stopped, so devices connected later show up.
fn refresh(app: &App, devs: &VecModel<Dev>, s: &mut State) {
    let Ok(outputs) = platform::list_outputs() else {
        return;
    };
    let same = outputs.len() == s.outputs.len()
        && outputs.iter().zip(&s.outputs).all(|(a, b)| a.id == b.id);
    if same {
        return;
    }
    note_source(app, s);
    let names: Vec<SharedString> = outputs.iter().map(|o| o.name.clone().into()).collect();
    app.set_sources(ModelRc::new(VecModel::from(names)));
    let src = outputs
        .iter()
        .position(|o| o.id == s.source_id)
        .unwrap_or_else(|| suggest_source(&outputs, s.theater));
    app.set_source_index(src as i32);
    app.set_has_cable(outputs.iter().any(platform::Output::is_cable));
    s.outputs = outputs;
    devs.set_vec(rows(s));
    app.set_hint(hint(s.theater, &s.outputs).into());
}

fn start_stop(app: &App, devs: &VecModel<Dev>, s: &mut State) {
    if app.get_busy() {
        return; // measuring with the mic; the tray menu can lag behind
    }
    stop_cast(app, s);
    if s.session.take().is_some() {
        app.set_running(false);
        app.set_clicks(false);
        app.set_url(SharedString::new());
        app.set_phones(ModelRc::default());
        app.set_error(SharedString::new());
        for i in 0..devs.row_count() {
            update(devs, i as i32, |d| {
                d.status = SharedString::new();
                d.state = 0;
            });
        }
        return;
    }
    let Some(src) = s.outputs.get(app.get_source_index() as usize).cloned() else {
        return;
    };
    note_source(app, s);
    s.dirty = true;
    let theater = s.theater;
    let is_cable = src.is_cable();
    let mut notes = Vec::new();
    let mut outs = Vec::new();
    s.map = vec![None; s.outputs.len()];
    for (i, (o, d)) in s.outputs.iter().zip(devs.iter()).enumerate() {
        if !d.on {
            continue;
        }
        if o.id == src.id {
            notes.push(format!(
                "{} is the capture source, so it was skipped.",
                o.name
            ));
            continue;
        }
        s.map[i] = Some(outs.len());
        outs.push(OutputCfg {
            id: o.id.clone(),
            name: o.name.clone(),
            delay_ms: d.delay as f64,
            volume: d.volume,
        });
    }
    if outs.is_empty() && !theater {
        app.set_message("Use at least one device: press Use it below its bar.".into());
        return;
    }
    if outs.len() > engine::session::MAX_OUTPUTS {
        app.set_message(format!("At most {} devices.", engine::session::MAX_OUTPUTS).into());
        return;
    }
    if theater && !is_cable {
        notes.push(format!(
            "For speakers in sync with phones, install VB-Cable ({VB_CABLE_URL}) and capture from \"CABLE Input\"."
        ));
    }
    let bluetooth = (s.outputs.iter().zip(&s.map))
        .filter(|(o, j)| o.bluetooth && j.is_some())
        .count();
    if bluetooth > 0 && platform::wifi_on_2_4ghz() {
        notes.push("Wi-Fi is on 2.4 GHz, which shares the radio with Bluetooth: if audio cracks, switch Wi-Fi (or the hotspot) to 5 GHz or use a USB Bluetooth dongle.".into());
    }
    if bluetooth > 3 {
        notes.push(
            "More than 3 Bluetooth devices on one radio may stutter; a USB dongle helps.".into(),
        );
    }
    let cfg = Config {
        source_id: src.id,
        mute_source: !is_cable,
        outputs: outs,
        network_delay_ms: theater.then_some(NET_DELAY_MS),
    };
    match Session::start(cfg) {
        Ok(sess) => {
            if let Some(url) = sess.urls().first() {
                show_url(app, url);
            }
            s.session = Some(Arc::new(sess));
            app.set_running(true);
        }
        Err(e) => notes.push(format!("Could not start: {e}")),
    }
    app.set_message(notes.join("\n").into());
}

/// `from_room`: what guests of the online room wrote.
fn tick(
    app: &App,
    devs: &VecModel<Dev>,
    s: &mut State,
    ticks: u32,
    from_room: Vec<(String, String)>,
) {
    save(app, s);
    count_chosen(app, devs);
    app.set_away(app.window().is_minimized() || !app.window().is_visible());
    let result = s.aligned.as_ref().and_then(|rx| match rx.try_recv() {
        Ok(r) => Some(r),
        Err(mpsc::TryRecvError::Empty) => None,
        Err(mpsc::TryRecvError::Disconnected) => Some(Err("it stopped unexpectedly".into())),
    });
    if let Some(r) = result {
        s.aligned = None;
        app.set_busy(false);
        // measuring put the volumes back as they were; the sliders may have moved since
        for (d, j) in devs.iter().zip(&s.map) {
            if let (Some(sess), Some(j)) = (&s.session, j) {
                sess.set_volume(*j, d.volume);
            }
        }
        match r {
            Ok(lat) => {
                apply_alignment(devs, s, &lat);
                app.set_message(
                    "Aligned. Check with test clicks and nudge by ear if needed.".into(),
                );
            }
            Err(e) => app.set_message(format!("Mic measurement failed: {e}").into()),
        }
    }
    let mut notes = (s.session.as_ref())
        .map(|sess| sess.take_notes())
        .unwrap_or_default();
    if !notes.is_empty() {
        add_chat(app, &notes);
    }
    let page = if from_room.is_empty() { 0 } else { room::PAGE };
    notes.extend(from_room);
    show_notes(app, s, notes, page);
    let Some(sess) = &s.session else {
        if ticks.is_multiple_of(4) {
            refresh(app, devs, s);
        }
        return;
    };
    if let Some(bar) = &s.cast_bar {
        bar.set_text(cast_text(sess.cast_viewers()).into());
    }
    let status = sess.status();
    let mut tip = String::new();
    for (i, j) in s.map.iter().enumerate() {
        let Some(o) = j.and_then(|j| status.get(j)) else {
            continue;
        };
        let state = match o.state {
            OutState::Waiting => 1,
            OutState::Buffering => 2,
            OutState::Playing => 3,
        };
        let mut text = match o.state {
            OutState::Waiting => "Not connected".to_string(),
            OutState::Buffering => "Starting".to_string(),
            OutState::Playing => "Playing".to_string(),
        };
        if o.underruns > 0 {
            text += &format!(", {} dropouts", o.underruns);
        }
        if o.hands_free {
            text += ", low quality";
        }
        if o.hands_free
            && let Some(d) = devs.row_data(i)
        {
            tip = format!(
                "{} is in hands-free mode, which sounds bad. Turn off its mic or \"Hands-Free\" in Windows.",
                d.name
            );
        }
        update(devs, i as i32, |d| {
            d.status = text.into();
            d.state = state;
        });
    }
    app.set_tip(tip.into());
    let names: Vec<String> = sess.receivers().into_iter().map(|r| r.name).collect();
    let mut rx = if names.is_empty() {
        "The page does not open? Use the same Wi-Fi, and allow BlueSync in Windows Firewall (private and public networks). Guest, hotel and office Wi-Fi often block it: use a hotspot there.".to_string()
    } else {
        String::new()
    };
    let names: Vec<SharedString> = names.iter().map(SharedString::from).collect();
    if !app.get_phones().iter().eq(names.iter().cloned()) {
        app.set_phones(updated(app.get_phones(), names));
    }
    if let Some(d) = sess.network_delay_ms()
        && f64::from(d) > NET_DELAY_MS
    {
        rx += &format!("A slow phone needs more time: video now runs {d} ms ahead of the sound.");
    }
    app.set_receivers(rx.into());
    // Keep the QR code valid when the laptop moves to another Wi-Fi.
    let urls = sess.urls();
    app.set_more_addresses(urls.len() > 1);
    if let Some(first) = urls.first()
        && !urls.iter().any(|u| *u == app.get_url().as_str())
    {
        show_url(app, first);
    }
    app.set_error(sess.error().unwrap_or_default().into());
}

/// Measured latencies (row, ms) → delays that make every device as late as the slowest.
fn apply_alignment(devs: &VecModel<Dev>, s: &mut State, lat: &[(usize, f64)]) {
    let new = aligned_delays(
        &lat.iter()
            .filter_map(|&(i, ms)| Some((i, devs.row_data(i)?.delay as f64, ms)))
            .collect::<Vec<_>>(),
    );
    for (i, delay) in new {
        update(devs, i as i32, |d| d.delay = delay as f32);
        if let (Some(sess), Some(Some(j))) = (&s.session, s.map.get(i)) {
            sess.set_delay_ms(*j, delay);
        }
    }
    remember(devs, s);
}

/// (row, current delay, measured latency) → (row, new delay); the earliest device
/// gets the most extra delay, and the smallest delay ends up at 0.
fn aligned_delays(rows: &[(usize, f64, f64)]) -> Vec<(usize, f64)> {
    let slowest = rows.iter().map(|r| r.2).fold(f64::MIN, f64::max);
    let raised: Vec<(usize, f64)> = rows.iter().map(|&(i, d, l)| (i, d + slowest - l)).collect();
    let min = raised.iter().map(|r| r.1).fold(f64::MAX, f64::min);
    raised.into_iter().map(|(i, d)| (i, d - min)).collect()
}

fn show_url(app: &App, url: &str) {
    app.set_qr(qr_image(url));
    app.set_url(url.into());
}

/// Shows messages from receivers on top of other windows for a while. "Reply" opens `page`.
fn show_notes(app: &App, s: &mut State, notes: Vec<(String, String)>, page: i32) {
    if notes.is_empty() {
        s.toast_ticks = s.toast_ticks.saturating_sub(1);
        if s.toast_ticks == 0
            && let Some(t) = s.toast.take()
        {
            let _ = t.hide();
        }
        return;
    }
    if s.toast.is_none() {
        s.toast = Toast::new().ok();
    }
    let Some(t) = &s.toast else { return };
    let mut lines: Vec<String> = t.get_text().lines().map(String::from).collect();
    lines.extend(notes.iter().map(|(name, text)| format!("{name}: {text}")));
    let from = lines.len().saturating_sub(TOAST_LINES);
    t.set_text(lines[from..].join("\n").into());
    let (w, main) = (t.as_weak(), app.as_weak());
    t.on_reply(move || {
        if let (Some(t), Some(app)) = (w.upgrade(), main.upgrade()) {
            t.invoke_dismiss();
            app.set_page(page);
            app.window().set_minimized(false);
            let _ = app.show();
        }
    });
    let w = t.as_weak();
    t.on_dismiss(move || {
        if let Some(t) = w.upgrade() {
            t.set_text(SharedString::new());
            let _ = t.hide();
        }
    });
    let _ = t.show();
    t.window()
        .set_position(slint::PhysicalPosition::new(40, 40));
    s.toast_ticks = TOAST_TICKS;
}

fn qr_image(text: &str) -> Image {
    let Ok(code) = qrcode::QrCode::new(text) else {
        return Image::default();
    };
    let (w, quiet) = (code.width(), 4);
    let size = w + 2 * quiet;
    let colors = code.to_colors();
    let mut buf = SharedPixelBuffer::<Rgb8Pixel>::new(size as u32, size as u32);
    for (k, px) in buf.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = (
            (k % size) as isize - quiet as isize,
            (k / size) as isize - quiet as isize,
        );
        let inside = (0..w as isize).contains(&x) && (0..w as isize).contains(&y);
        let dark = inside && colors[y as usize * w + x as usize] == qrcode::Color::Dark;
        let v = if dark { 0 } else { 255 };
        *px = Rgb8Pixel { r: v, g: v, b: v };
    }
    Image::from_rgb8(buf)
}

#[cfg(test)]
mod tests {
    use super::{aligned_delays, updated};
    use slint::{Model, ModelRc, VecModel};

    #[test]
    fn list_keeps_its_rows() {
        let list = updated(ModelRc::default(), vec![1, 2, 3]);
        for new in [vec![1, 3], vec![1, 3, 4, 5], vec![]] {
            let same = updated(list.clone(), new.clone());
            assert!(same.iter().eq(new) && same == list);
        }
        assert!(list.as_any().is::<VecModel<i32>>());
    }

    #[test]
    fn early_devices_get_delayed() {
        // device 0 heard at 200 ms, device 2 at 150 ms (both with 10 ms delay now)
        let got = aligned_delays(&[(0, 10.0, 200.0), (2, 10.0, 150.0)]);
        assert_eq!(got, vec![(0, 0.0), (2, 50.0)]);
    }
}
