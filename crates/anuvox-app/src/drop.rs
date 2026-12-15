//! Files and links dropped on the window.
//!
//! On Windows, macOS and X11 winit reports them. On Wayland it does not, so Anuvox listens
//! itself, on the connection of the window. KDE only talks to the first listener of a program,
//! which is why this one starts from inside the clipboard library (see `vendor/README.md`).

use crate::App;
use slint::{
    ComponentHandle, Timer, TimerMode,
    winit_030::{EventResult, WinitWindowAccessor, winit::event::WindowEvent},
};
use std::{cell::RefCell, rc::Rc, time::Duration};

#[derive(Clone, Debug, PartialEq)]
pub enum Drag {
    /// Something that can be opened is over the window, this far from its left edge.
    Over(f32),
    Left,
    Dropped(Vec<String>),
}

/// Files or links as other programs hand them over: one per line, files as "file:///…".
#[cfg(any(target_os = "linux", test))]
pub fn items(text: &str) -> Vec<String> {
    let lines = text.split(['\n', '\r', '\0']).map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
    lines.map(item).filter(|i| !i.is_empty()).collect()
}

/// One of them, also as typed or pasted by hand: with quotes, or with % for odd letters.
pub fn item(text: &str) -> String {
    let t = text.trim().trim_matches(['"', '\'']);
    let Some(rest) = t.strip_prefix("file:") else { return t.into() };
    // "file:///a", "file:/a", and with the name of this computer "file://host/a"
    let path = rest.strip_prefix("//").map_or(rest, |r| r.find('/').map_or(r, |i| &r[i..]));
    let bytes = path.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < bytes.len() {
        let hex = (bytes[i] == b'%').then(|| bytes.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        out.push(hex.unwrap_or(bytes[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    let path = String::from_utf8_lossy(&out).into_owned();
    // "/C:/films" is "C:/films"
    let drive = path.as_bytes().get(2) == Some(&b':') && path.as_bytes()[1].is_ascii_alphabetic();
    if drive { path[1..].into() } else { path }
}

/// What winit reports. It names files one by one, so they are collected for a moment.
pub fn listen(app: &App, act: impl Fn(&App, Drag) + 'static) {
    let (weak, files, timer, act) = (app.as_weak(), Rc::new(RefCell::new(Vec::new())), Timer::default(), Rc::new(act));
    app.window().on_winit_window_event(move |_, event| {
        let Some(app) = weak.upgrade() else { return EventResult::Propagate };
        match event {
            WindowEvent::HoveredFile(_) => act(&app, Drag::Over(0.0)),
            WindowEvent::HoveredFileCancelled => act(&app, Drag::Left),
            WindowEvent::DroppedFile(path) => {
                files.borrow_mut().push(path.to_string_lossy().into_owned());
                let (weak, files, act) = (weak.clone(), files.clone(), act.clone());
                timer.start(TimerMode::SingleShot, Duration::from_millis(50), move || {
                    weak.upgrade().into_iter().for_each(|app| act(&app, Drag::Dropped(files.take())));
                });
            }
            _ => {}
        }
        EventResult::Propagate
    });
}

#[cfg(target_os = "linux")]
pub use on_wayland::{end, prepare, tell};

#[cfg(target_os = "linux")]
mod on_wayland {
    use super::{Drag, wayland::Listener};
    use std::{
        ffi::c_void,
        sync::{Mutex, OnceLock},
    };

    static LISTENER: Mutex<Option<Listener>> = Mutex::new(None);
    /// The window, which comes into being after the listener.
    static TELL: OnceLock<Box<dyn Fn(Drag) + Send + Sync>> = OnceLock::new();

    /// Must be called before Slint is started. Does nothing where there is no Wayland.
    pub fn prepare() {
        smithay_clipboard::BEFORE.set(start).ok();
    }

    fn start(display: *mut c_void) {
        let pass_on = |what| {
            if let Some(tell) = TELL.get() {
                tell(what);
            }
        };
        // SAFETY: the display is valid as long as Slint is, and `end` is called before that ends.
        match unsafe { Listener::start(display, pass_on) } {
            Ok(l) => *LISTENER.lock().unwrap_or_else(|e| e.into_inner()) = Some(l),
            Err(e) => tracing::warn!("files cannot be dropped: {e:#}"),
        }
    }

    pub fn tell(f: impl Fn(Drag) + Send + Sync + 'static) {
        TELL.set(Box::new(f)).ok();
    }

    /// Must be called while the connection still exists.
    pub fn end() {
        let listener = LISTENER.lock().unwrap_or_else(|e| e.into_inner()).take();
        std::mem::drop(listener);
    }
}

#[cfg(target_os = "linux")]
mod wayland {
    use super::{Drag, items};
    use anyhow::{Context, Result};
    use rustix::{
        event::{PollFd, PollFlags, Timespec, poll},
        pipe::{PipeFlags, pipe_with},
    };
    use std::{
        ffi::c_void,
        io::Read,
        os::fd::{AsFd, OwnedFd},
        sync::Mutex,
        thread::JoinHandle,
        time::{Duration, Instant},
    };
    use wayland_client::{
        Connection, Dispatch, EventQueue, Proxy, QueueHandle,
        backend::Backend,
        delegate_noop, event_created_child,
        globals::{GlobalListContents, registry_queue_init},
        protocol::{
            wl_data_device::{self, WlDataDevice},
            wl_data_device_manager::{DndAction, WlDataDeviceManager},
            wl_data_offer::{self, WlDataOffer},
            wl_registry::WlRegistry,
            wl_seat::WlSeat,
        },
    };

    /// In the order of preference. A list of addresses also says where a name ends.
    const FORMS: [&str; 4] = ["text/uri-list", "text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];
    /// A program that offers something but then says nothing must not hold us forever.
    const PATIENCE: Duration = Duration::from_secs(3);
    const MOST: usize = 4 << 20;

    /// Listens until it is dropped, which must happen before the window's connection ends.
    pub struct Listener {
        stop: Option<OwnedFd>,
        thread: Option<JoinHandle<()>>,
    }

    impl Listener {
        /// # Safety
        /// `display` must be a `wl_display` that outlives the listener.
        pub unsafe fn start(display: *mut c_void, tell: impl Fn(Drag) + Send + 'static) -> Result<Listener> {
            // SAFETY: promised by the caller.
            let connection = Connection::from_backend(unsafe { Backend::from_foreign_display(display.cast()) });
            let (globals, queue) = registry_queue_init::<State>(&connection).context("no answer from the desktop")?;
            let hands = queue.handle();
            let seat: WlSeat = globals.bind(&hands, 1..=1, ())?;
            let manager: WlDataDeviceManager = globals.bind(&hands, 3..=3, ())?;
            let device = manager.get_data_device(&seat, &hands, ());
            let (stopped, stop) = pipe_with(PipeFlags::CLOEXEC)?;
            let state = State { tell: Box::new(tell), over: None };
            let thread = std::thread::Builder::new().name("drop".into()).spawn(move || {
                if let Err(e) = run(&connection, queue, state, &stopped) {
                    tracing::warn!("files cannot be dropped any more: {e:#}");
                }
                if device.version() >= 2 {
                    device.release();
                }
                connection.flush().ok();
            })?;
            Ok(Listener { stop: Some(stop), thread: Some(thread) })
        }
    }

    impl Drop for Listener {
        fn drop(&mut self) {
            self.stop = None; // closing it wakes the thread
            if let Some(t) = self.thread.take() {
                t.join().ok();
            }
        }
    }

    fn run(connection: &Connection, mut queue: EventQueue<State>, mut state: State, stop: &OwnedFd) -> Result<()> {
        loop {
            queue.dispatch_pending(&mut state)?;
            connection.flush()?;
            // Nothing is read without announcing it: the window reads the same connection.
            let Some(reading) = queue.prepare_read() else { continue };
            let mut fds = [PollFd::from_borrowed_fd(reading.connection_fd(), PollFlags::IN), PollFd::new(stop, PollFlags::IN)];
            match poll(&mut fds, None) {
                Err(rustix::io::Errno::INTR) => continue,
                other => other?,
            };
            if !fds[1].revents().is_empty() {
                return Ok(());
            }
            match reading.read() {
                Ok(_) => {}
                // The window was faster, and what is ours is in our queue.
                Err(wayland_client::backend::WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                Err(e) => return Err(e.into()),
            }
        }
    }

    struct State {
        tell: Box<dyn Fn(Drag) + Send>,
        /// What is over the window, and the form it is taken in.
        over: Option<(WlDataOffer, Option<String>)>,
    }

    /// Collects what an offer says about itself.
    #[derive(Default)]
    struct Said {
        forms: Vec<String>,
        action: Option<DndAction>,
    }

    impl Dispatch<WlDataDevice, ()> for State {
        fn event(state: &mut Self, _: &WlDataDevice, event: wl_data_device::Event, _: &(), connection: &Connection, _: &QueueHandle<Self>) {
            use wl_data_device::Event;
            match event {
                Event::Enter { serial, x, id: Some(offer), .. } => {
                    let form = offer.data::<Mutex<Said>>().and_then(|said| {
                        let said = said.lock().unwrap_or_else(|e| e.into_inner());
                        FORMS.iter().find(|f| said.forms.iter().any(|s| s == **f)).map(|f| f.to_string())
                    });
                    offer.accept(serial, form.clone());
                    if form.is_some() {
                        offer.set_actions(DndAction::Copy, DndAction::Copy);
                        (state.tell)(Drag::Over(x as f32));
                    }
                    state.over = Some((offer, form));
                }
                Event::Motion { x, .. } if state.over.as_ref().is_some_and(|o| o.1.is_some()) => (state.tell)(Drag::Over(x as f32)),
                Event::Leave => {
                    if let Some((offer, _)) = state.over.take() {
                        offer.destroy();
                        (state.tell)(Drag::Left);
                    }
                }
                Event::Drop => {
                    let Some((offer, form)) = state.over.take() else { return };
                    let text = form.map(|f| receive(connection, &offer, f));
                    // Saying "finished" without an agreed action would end the whole connection.
                    let agreed = offer.data::<Mutex<Said>>().and_then(|s| s.lock().ok()?.action).is_some_and(|a| !a.is_empty());
                    if agreed && text.as_ref().is_some_and(Result::is_ok) {
                        offer.finish();
                    }
                    offer.destroy();
                    let found = match text {
                        Some(Ok(t)) => items(&t),
                        Some(Err(e)) => {
                            tracing::warn!("nothing came with the drop: {e:#}");
                            vec![]
                        }
                        None => vec![],
                    };
                    (state.tell)(if found.is_empty() { Drag::Left } else { Drag::Dropped(found) });
                }
                // The clipboard is not our business here.
                Event::Selection { id: Some(offer) } => offer.destroy(),
                _ => {}
            }
        }

        event_created_child!(State, WlDataDevice, [wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, Mutex::default())]);
    }

    /// Lets the other program write into a pipe, and reads it to its end.
    fn receive(connection: &Connection, offer: &WlDataOffer, form: String) -> Result<String> {
        let (read, write) = pipe_with(PipeFlags::CLOEXEC)?;
        offer.receive(form, write.as_fd());
        connection.flush()?;
        drop(write); // or the end would never come
        let (mut file, mut data, until) = (std::fs::File::from(read), Vec::new(), Instant::now() + PATIENCE);
        let mut part = [0; 1 << 16];
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let wait = Timespec { tv_sec: left.as_secs() as i64, tv_nsec: left.subsec_nanos().into() };
            match poll(&mut [PollFd::new(&file, PollFlags::IN)], Some(&wait)) {
                Err(rustix::io::Errno::INTR) => continue,
                Ok(0) => anyhow::bail!("the other program does not answer"),
                other => other?,
            };
            match file.read(&mut part)? {
                0 => return Ok(String::from_utf8_lossy(&data).into_owned()),
                n if data.len() + n > MOST => anyhow::bail!("far too much for a list of files"),
                n => data.extend_from_slice(&part[..n]),
            }
        }
    }

    impl Dispatch<WlDataOffer, Mutex<Said>> for State {
        fn event(_: &mut Self, _: &WlDataOffer, event: wl_data_offer::Event, said: &Mutex<Said>, _: &Connection, _: &QueueHandle<Self>) {
            let mut said = said.lock().unwrap_or_else(|e| e.into_inner());
            match event {
                wl_data_offer::Event::Offer { mime_type } => said.forms.push(mime_type),
                wl_data_offer::Event::Action { dnd_action } => said.action = dnd_action.into_result().ok(),
                _ => {}
            }
        }
    }

    impl Dispatch<WlRegistry, GlobalListContents> for State {
        fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
    }
    delegate_noop!(State: ignore WlSeat);
    delegate_noop!(State: ignore WlDataDeviceManager);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_lists_the_way_programs_write_them() {
        let list = "# from somewhere\r\nfile:///films/a%20b%E0%A6%AB.mkv\r\nfile://computer/films/c.mkv\r\n\r\nhttps://example.org/100%25.mp4\r\n";
        assert_eq!(items(list), ["/films/a bফ.mkv", "/films/c.mkv", "https://example.org/100%25.mp4"]);
        assert_eq!(items("/films/a b.mkv\n"), ["/films/a b.mkv"]);
        assert!(items("\r\n# nothing\r\n").is_empty());
    }

    #[test]
    fn understands_what_people_paste() {
        assert_eq!(item(" \"/films/a b.mkv\" "), "/films/a b.mkv");
        assert_eq!((item("file:///C:/films/a.mkv"), item("file:/films/a")), ("C:/films/a.mkv".into(), "/films/a".into()));
        assert_eq!(item("file:///100%"), "/100%");
        assert_eq!(item("file:///%e0%a6%ab"), "/ফ");
        assert_eq!(item("file:///a%zéb"), "/a%zéb");
    }
}
