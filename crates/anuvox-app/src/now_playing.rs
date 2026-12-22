//! Media keys and the desktop's "now playing" (FR-PLAY-032), on Linux through MPRIS: a player
//! that says over D-Bus what it plays gets the keyboard's and headset's keys, and a place in the
//! desktop's media controls and on the lock screen. Only a user of the control interface.

use crate::drop;
use anuvox_player::{
    control::{Command, Repeat, State, Status},
    queue::is_address,
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, mpsc::Sender},
};
use zbus::{
    blocking::{Connection, connection::Builder},
    fdo::RequestNameFlags,
    interface,
    object_server::SignalEmitter,
    zvariant::{ObjectPath, Value},
};

const PATH: &str = "/org/mpris/MediaPlayer2";
const NAME: &str = "org.mpris.MediaPlayer2.anuvox";
const NO_TRACK: &str = "/org/mpris/MediaPlayer2/TrackList/NoTrack";

/// What the desktop is told, apart from the position, which it asks for.
#[derive(Clone, Debug, Default, PartialEq)]
struct Now {
    status: Status,
    entry: Option<u64>,
    title: String,
    source: String,
    /// In seconds; zero for a live stream.
    duration: f64,
    speed: f64,
    volume: f64,
    shuffle: bool,
    repeat: Repeat,
    next: bool,
    previous: bool,
}

impl Now {
    fn of(s: &State) -> Now {
        let at = s.queue.iter().position(|e| Some(e.id) == s.current);
        let many = s.queue.len() > 1;
        // Shuffled, the order is the queue's own secret; there is nearly always one more.
        let around = many && (s.shuffle || s.repeat == Repeat::All);
        Now {
            status: s.status,
            entry: s.current,
            title: s.title.clone(),
            source: at.map(|i| s.queue[i].source.clone()).unwrap_or_default(),
            duration: s.duration,
            speed: s.speed,
            volume: s.volume,
            shuffle: s.shuffle,
            repeat: s.repeat,
            next: around || at.is_some_and(|i| i + 1 < s.queue.len()),
            previous: around || at.is_some_and(|i| i > 0),
        }
    }

    fn open(&self) -> bool {
        self.status != Status::Idle
    }

    fn track(&self) -> String {
        self.entry.filter(|_| self.open()).map_or(NO_TRACK.into(), |id| format!("/anuvox/film/{id}"))
    }
}

#[derive(Default)]
struct Shared {
    now: Now,
    position: f64,
}

fn microseconds(seconds: f64) -> i64 {
    (seconds * 1e6) as i64
}

/// An address the desktop understands, for a file too.
fn address(source: &str) -> String {
    if is_address(source) {
        return source.into();
    }
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"/-_.~".contains(&b);
    source.bytes().fold("file://".into(), |all, b| if plain(b) { all + &char::from(b).to_string() } else { format!("{all}%{b:02X}") })
}

struct Root {
    send: Sender<Command>,
    raise: Box<dyn Fn() + Send + Sync>,
}

#[interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    fn raise(&self) {
        (self.raise)();
    }
    fn quit(&self) {
        self.send.send(Command::Quit).ok();
    }
    #[zbus(property)]
    fn can_quit(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_raise(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn identity(&self) -> &str {
        "Anuvox"
    }
    #[zbus(property)]
    fn desktop_entry(&self) -> &str {
        "anuvox"
    }
    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<&str> {
        vec!["file", "http", "https"]
    }
    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<&str> {
        vec!["video/x-matroska", "video/mp4", "video/webm", "video/quicktime", "audio/mpeg", "audio/flac", "audio/ogg"]
    }
}

struct Player {
    shared: Arc<Mutex<Shared>>,
    send: Sender<Command>,
}

impl Player {
    fn now(&self) -> Now {
        lock(&self.shared).now.clone()
    }
    fn tell(&self, c: Command) {
        self.send.send(c).ok(); // fails when the player is ending
    }
}

#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    fn play(&self) {
        self.tell(Command::Play);
    }
    fn pause(&self) {
        if self.now().open() {
            self.tell(Command::Pause);
        }
    }
    fn play_pause(&self) {
        self.tell(Command::TogglePause);
    }
    fn stop(&self) {
        if self.now().open() {
            self.tell(Command::Close); // Play brings it back
        }
    }
    fn next(&self) {
        if self.now().open() {
            self.tell(Command::Next);
        }
    }
    fn previous(&self) {
        if self.now().open() {
            self.tell(Command::Previous);
        }
    }
    fn seek(&self, offset: i64) {
        if self.now().open() {
            self.tell(Command::Skip { by: offset as f64 / 1e6, rough: false });
        }
    }
    fn set_position(&self, track: ObjectPath<'_>, position: i64) {
        let now = self.now();
        let to = position as f64 / 1e6;
        // A place in a film that is no longer the open one means nothing.
        if track.as_str() == now.track() && (0.0..=now.duration).contains(&to) {
            self.tell(Command::Seek { to, rough: false });
        }
    }
    fn open_uri(&self, uri: &str) {
        self.tell(Command::Open { items: vec![drop::item(uri)], add: false });
    }
    #[zbus(signal)]
    async fn seeked(emitter: &SignalEmitter<'_>, position: i64) -> zbus::Result<()>;

    #[zbus(property)]
    fn playback_status(&self) -> &str {
        match self.now().status {
            Status::Idle => "Stopped",
            Status::Paused => "Paused",
            Status::Loading | Status::Playing => "Playing",
        }
    }
    #[zbus(property)]
    fn metadata(&self) -> HashMap<&str, Value<'_>> {
        let now = self.now();
        let track = ObjectPath::try_from(now.track()).unwrap_or_else(|_| ObjectPath::from_static_str_unchecked(NO_TRACK));
        let mut m = HashMap::from([("mpris:trackid", Value::from(track))]);
        if now.open() {
            m.insert("xesam:title", now.title.into());
            m.insert("xesam:url", address(&now.source).into());
            if now.duration > 0.0 {
                m.insert("mpris:length", microseconds(now.duration).into());
            }
        }
        m
    }
    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        microseconds(lock(&self.shared).position)
    }
    #[zbus(property)]
    fn rate(&self) -> f64 {
        self.now().speed
    }
    #[zbus(property)]
    fn set_rate(&self, to: f64) {
        // By the rules of MPRIS, zero stands for a pause.
        self.tell(if to == 0.0 { Command::Pause } else { Command::Speed { to } });
    }
    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        0.25
    }
    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        4.0
    }
    #[zbus(property)]
    fn volume(&self) -> f64 {
        self.now().volume / 100.0
    }
    #[zbus(property)]
    fn set_volume(&self, to: f64) {
        self.tell(Command::Volume { to: to.clamp(0.0, 1.0) * 100.0 });
    }
    #[zbus(property)]
    fn shuffle(&self) -> bool {
        self.now().shuffle
    }
    #[zbus(property)]
    fn set_shuffle(&self, on: bool) {
        self.tell(Command::Shuffle { on });
    }
    #[zbus(property)]
    fn loop_status(&self) -> &str {
        match self.now().repeat {
            Repeat::Off => "None",
            Repeat::One => "Track",
            Repeat::All => "Playlist",
        }
    }
    #[zbus(property)]
    fn set_loop_status(&self, to: &str) {
        let mode = match to {
            "None" => Repeat::Off,
            "Track" => Repeat::One,
            "Playlist" => Repeat::All,
            _ => return,
        };
        self.tell(Command::Repeat { mode });
    }
    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        self.now().next
    }
    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        self.now().previous
    }
    /// With nothing open, playing goes on with what was open last.
    #[zbus(property)]
    fn can_play(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_seek(&self) -> bool {
        self.now().duration > 0.0
    }
    #[zbus(property(emits_changed_signal = "const"))]
    fn can_control(&self) -> bool {
        true
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

enum News {
    Changed(Box<(Now, Now)>),
    Jumped(f64),
}

/// The player's side: takes every state, and costs nothing while only the position moves.
pub struct Desktop {
    shared: Arc<Mutex<Shared>>,
    news: Sender<News>,
}

impl Desktop {
    pub fn show(&self, s: &State) {
        let new = Now::of(s);
        let mut shared = lock(&self.shared);
        let jumped = shared.now.entry == new.entry && (s.position - shared.position).abs() > 0.9 * s.speed.max(1.0);
        shared.position = s.position;
        if shared.now != new {
            let old = std::mem::replace(&mut shared.now, new.clone());
            self.news.send(News::Changed(Box::new((old, new)))).ok();
        }
        if jumped {
            self.news.send(News::Jumped(s.position)).ok();
        }
    }
}

/// Says to the desktop that Anuvox is a player. Without a desktop to tell, films play as well.
pub fn start(send: Sender<Command>, raise: impl Fn() + Send + Sync + 'static) -> Desktop {
    start_on(Builder::session, send, raise)
}

fn start_on(bus: impl Fn() -> zbus::Result<Builder<'static>> + Send + 'static, send: Sender<Command>, raise: impl Fn() + Send + Sync + 'static) -> Desktop {
    let (news, incoming) = std::sync::mpsc::channel();
    let shared = Arc::new(Mutex::new(Shared::default()));
    let for_bus = shared.clone();
    let run = move || -> zbus::Result<()> {
        let c = connect(bus, for_bus, send, raise)?;
        let player = c.object_server().interface::<_, Player>(PATH)?;
        // Ends with the player, which holds the other end.
        for n in incoming {
            zbus::block_on(tell(&player.get(), player.signal_emitter(), n))?;
        }
        Ok(())
    };
    let run = move || run().unwrap_or_else(|e| tracing::info!("no media keys: {e}"));
    if let Err(e) = std::thread::Builder::new().name("now-playing".into()).spawn(run) {
        tracing::info!("no media keys: {e}");
    }
    Desktop { shared, news }
}

fn connect(
    bus: impl Fn() -> zbus::Result<Builder<'static>>,
    shared: Arc<Mutex<Shared>>,
    send: Sender<Command>,
    raise: impl Fn() + Send + Sync + 'static,
) -> zbus::Result<Connection> {
    let c = bus()?.serve_at(PATH, Player { shared, send: send.clone() })?.serve_at(PATH, Root { send, raise: Box::new(raise) })?.build()?;
    // A second window has a name of its own, as MPRIS has it, and does not wait for the first's.
    let second = format!("{NAME}.instance{}", std::process::id());
    let ask = |name: &str| c.request_name_with_flags(name, RequestNameFlags::DoNotQueue.into());
    ask(NAME).or_else(|_| ask(&second))?;
    Ok(c)
}

async fn tell(p: &Player, to: &SignalEmitter<'_>, news: News) -> zbus::Result<()> {
    let (old, new) = match news {
        News::Jumped(at) => return Player::seeked(to, microseconds(at)).await,
        News::Changed(c) => *c,
    };
    if old.status != new.status {
        p.playback_status_changed(to).await?;
    }
    if (old.track(), &old.title, &old.source, old.duration) != (new.track(), &new.title, &new.source, new.duration) {
        p.metadata_changed(to).await?;
        p.can_seek_changed(to).await?;
    }
    if old.speed != new.speed {
        p.rate_changed(to).await?;
    }
    if old.volume != new.volume {
        p.volume_changed(to).await?;
    }
    if old.shuffle != new.shuffle {
        p.shuffle_changed(to).await?;
    }
    if old.repeat != new.repeat {
        p.loop_status_changed(to).await?;
    }
    if (old.next, old.previous) != (new.next, new.previous) {
        p.can_go_next_changed(to).await?;
        p.can_go_previous_changed(to).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use anuvox_player::control::Entry;
    use std::{
        io::{BufRead, BufReader},
        process::{Child, Stdio},
        sync::mpsc::channel,
        time::{Duration, Instant},
    };
    use zbus::blocking::Proxy;

    /// A bus of its own: on the user's, these tests would take the real media keys.
    struct Bus(Child, String);
    impl Bus {
        fn start() -> Bus {
            let mut c =
                std::process::Command::new("dbus-daemon").args(["--session", "--nofork", "--print-address"]).stdout(Stdio::piped()).spawn().expect("this test needs dbus-daemon");
            let mut address = String::new();
            BufReader::new(c.stdout.take().unwrap()).read_line(&mut address).unwrap();
            Bus(c, address.trim().into())
        }
    }
    impl Drop for Bus {
        fn drop(&mut self) {
            self.0.kill().ok();
            self.0.wait().ok();
        }
    }

    fn until(what: &str, done: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(5);
        while !done() {
            assert!(Instant::now() < end, "not in time: {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn playing() -> State {
        let entry = |id, source: &str| Entry { id, source: source.into(), title: "x".into() };
        let queue = vec![entry(7, "/films/a b.mkv"), entry(8, "https://a.b/c")];
        State { status: Status::Playing, title: "A film".into(), duration: 600.0, position: 100.0, queue, current: Some(7), ..Default::default() }
    }

    #[test]
    fn the_desktop_sees_the_film_and_its_keys_reach_the_player() {
        let bus = Bus::start();
        let (send, commands) = channel();
        let address = bus.1.clone();
        let open = move || Builder::address(address.as_str());
        let desktop = start_on(open.clone(), send, || ());
        let client = open().unwrap().build().unwrap();
        let there = || client.call_method(Some("org.freedesktop.DBus"), "/", Some("org.freedesktop.DBus"), "NameHasOwner", &NAME).unwrap().body().deserialize::<bool>().unwrap();
        until("the name", there);
        let p = Proxy::new(&client, NAME, PATH, "org.mpris.MediaPlayer2.Player").unwrap();
        assert_eq!(p.get_property::<String>("PlaybackStatus").unwrap(), "Stopped");

        let jumps = p.receive_signal("Seeked").unwrap();
        desktop.show(&playing());
        until("the news of playing", || p.get_property::<String>("PlaybackStatus").unwrap() == "Playing");
        let film: HashMap<String, zbus::zvariant::OwnedValue> = p.get_property("Metadata").unwrap();
        assert_eq!(<&str>::try_from(&film["xesam:title"]).unwrap(), "A film");
        assert_eq!(<&str>::try_from(&film["xesam:url"]).unwrap(), "file:///films/a%20b.mkv");
        assert_eq!(i64::try_from(&film["mpris:length"]).unwrap(), 600_000_000);
        assert_eq!((p.get_property::<bool>("CanGoNext").unwrap(), p.get_property::<bool>("CanGoPrevious").unwrap()), (true, false));

        p.call_method("PlayPause", &()).unwrap();
        p.call_method("Next", &()).unwrap();
        p.call_method("Seek", &(-5_000_000i64)).unwrap();
        let track = |id: u64| ObjectPath::try_from(format!("/anuvox/film/{id}")).unwrap();
        p.call_method("SetPosition", &(track(9), 1_000_000i64)).unwrap(); // another film's
        p.call_method("SetPosition", &(track(7), 30_000_000i64)).unwrap();
        p.call_method("OpenUri", &"file:///films/a%20b.mkv").unwrap();
        p.set_property("Volume", 0.5).unwrap();
        let got: Vec<Command> = (0..6).map(|_| commands.recv_timeout(Duration::from_secs(5)).unwrap()).collect();
        let expected = [
            Command::TogglePause,
            Command::Next,
            Command::Skip { by: -5.0, rough: false },
            Command::Seek { to: 30.0, rough: false },
            Command::Open { items: vec!["/films/a b.mkv".into()], add: false },
            Command::Volume { to: 50.0 },
        ];
        assert_eq!(got, expected);

        // Playing on is no jump; a jump is one, and is told once.
        desktop.show(&State { position: 100.04, ..playing() });
        desktop.show(&State { position: 300.0, ..playing() });
        let at = jumps.into_iter().map(|m| m.body().deserialize::<i64>().unwrap()).find(|at| *at != 100_000_000);
        assert_eq!(at, Some(300_000_000));
        // Asked for anew, as desktops do: it is the one property without news of its changes.
        let position = client.call_method(Some(NAME), PATH, Some("org.freedesktop.DBus.Properties"), "Get", &("org.mpris.MediaPlayer2.Player", "Position")).unwrap();
        assert_eq!(i64::try_from(position.body().deserialize::<Value<'_>>().unwrap()).unwrap(), 300_000_000);

        // Nothing open: only playing on makes sense.
        desktop.show(&State::default());
        until("the news of the end", || p.get_property::<String>("PlaybackStatus").unwrap() == "Stopped");
        p.call_method("Pause", &()).unwrap();
        p.call_method("Play", &()).unwrap();
        assert_eq!(commands.recv_timeout(Duration::from_secs(5)).unwrap(), Command::Play);
    }

    #[test]
    fn a_second_window_has_a_name_of_its_own() {
        let bus = Bus::start();
        let connect = || {
            let address = bus.1.clone();
            super::connect(move || Builder::address(address.as_str()), Arc::default(), channel().0, || ())
        };
        let (_first, second) = (connect().unwrap(), connect().unwrap());
        let own = format!("{NAME}.instance{}", std::process::id());
        assert!(second.call_method(Some("org.freedesktop.DBus"), "/", Some("org.freedesktop.DBus"), "NameHasOwner", &own).unwrap().body().deserialize::<bool>().unwrap());
    }
}
