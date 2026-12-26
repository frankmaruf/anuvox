//! What the window shows, worked out from the player's state. Plain data and plain words, and
//! nothing of Slint, so that all of it can be tested.

use anuvox_core::{
    lang::{TARGETS, name as language},
    pieces::Step,
};
use anuvox_player::control::{Making, Mode, Part, Repeat, Sleep, Sound, State, Status, Track, TrackKind};

/// A row of a menu.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    /// Track number; dubs count down from -1; 0 is "off".
    pub id: i32,
    pub name: String,
    pub note: String,
    pub on: bool,
    pub voice: bool,
}

/// The short answer to an action, in the middle of the picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Flash {
    pub icon: &'static str,
    pub text: String,
}

/// 4:37, or 1:02:03 for anything long.
pub fn clock(seconds: f64) -> String {
    let t = seconds.max(0.0) as u64;
    let (h, m, s) = (t / 3600, t / 60 % 60, t % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// "5 min left", "1 h 12 min left".
pub fn left(seconds: f64) -> String {
    match (seconds.max(0.0) / 60.0).ceil() as u64 {
        0 => "Watched".into(),
        m if m < 60 => format!("{m} min left"),
        m if m % 60 == 0 => format!("{} h left", m / 60),
        m => format!("{} h {} min left", m / 60, m % 60),
    }
}

pub fn speed(x: f64) -> String {
    let text = format!("{x:.2}");
    let short = text.strip_suffix('0').unwrap_or(&text);
    format!("{short}x")
}

pub fn delay(seconds: f64) -> String {
    let ms = (seconds * 1000.0).round();
    if ms == 0.0 { "0 ms".into() } else { format!("{ms:+} ms") }
}

/// A delay after a step of the buttons, 0 for none at all. From -230 ms it goes on to -180 ms,
/// so that a typed value can be tuned.
pub fn delay_moved(now: f64, by: f64) -> f64 {
    if by == 0.0 { 0.0 } else { ((now + by) * 1000.0).round() / 1000.0 }
}

/// Longest delay that can be typed, in seconds.
const LONGEST_DELAY: f64 = 600.0;

/// A delay as somebody types it, in seconds: "-250", "+250 ms", "0,25 s". Nothing means none.
pub fn delay_written(text: &str) -> Option<f64> {
    let text = text.trim().to_lowercase().replace('\u{2212}', "-").replace(',', ".");
    let (number, in_one_second) = match (text.strip_suffix("ms"), text.strip_suffix('s')) {
        (Some(ms), _) => (ms, 1000.0),
        (None, Some(s)) => (s, 1.0),
        (None, None) => (text.as_str(), 1000.0),
    };
    if text.is_empty() {
        return Some(0.0);
    }
    let seconds = number.replace(' ', "").parse::<f64>().ok().filter(|x| x.is_finite())? / in_one_second;
    Some((seconds.clamp(-LONGEST_DELAY, LONGEST_DELAY) * 1000.0).round() / 1000.0)
}

/// How a dub's language is written by those who speak it.
pub fn own_name(code: &str) -> String {
    match code {
        "bn" => "বাংলা".into(),
        "hi" => "हिन्दी".into(),
        "en" => "English".into(),
        other => language(other).map_or_else(|| other.to_uppercase(), Into::into),
    }
}

fn codec(name: &str) -> String {
    let known = match name {
        "ac3" => "Dolby Digital",
        "eac3" => "Dolby Digital Plus",
        "truehd" => "Dolby TrueHD",
        "dts" => "DTS",
        "subrip" | "ass" | "ssa" | "webvtt" | "mov_text" => "",
        "hdmv_pgs_subtitle" | "dvd_subtitle" => "pictures",
        n if n.starts_with("pcm") => "PCM",
        "opus" => "Opus",
        "vorbis" => "Vorbis",
        other => return other.to_uppercase(),
    };
    known.into()
}

fn choice(t: &Track, number: usize) -> Choice {
    // mpv titles a file by what its name has more than the film's: "hi.srt", "en.forced.srt".
    let of_file = t.title.as_deref().filter(|_| t.external).map(|t| t.rsplit_once('.').map_or(t, |(stem, _)| stem));
    let by_name = of_file.and_then(|t| language(t.split('.').next().unwrap_or_default())).map(String::from);
    let spoken = t.language.as_deref().and_then(|l| language(l).map(String::from).or_else(|| (l != "und").then(|| l.to_uppercase()))).or(by_name.clone());
    let title = if by_name.is_some() { None } else { t.title.clone() };
    let channels = t.channels.as_deref().filter(|c| !c.starts_with("unknown")).map(|c| c.split('(').next().unwrap_or(c).to_string());
    let (name, title) = match (spoken, title) {
        (Some(l), title) => (l, title),
        (None, Some(title)) => (title, None),
        (None, None) => (format!("Track {number}"), None),
    };
    let from = (t.external && t.title.as_deref() != Some("Made by Anuvox")).then(|| "From a file".to_string());
    let note = [title, channels, t.codec.as_deref().map(codec), from].into_iter().flatten().filter(|s| !s.is_empty());
    Choice { id: t.id as i32, name, note: note.collect::<Vec<_>>().join(", "), on: t.selected, voice: false }
}

fn tracks(s: &State, kind: TrackKind) -> Vec<Choice> {
    s.tracks.iter().filter(|t| t.kind == kind).enumerate().map(|(i, t)| choice(t, i + 1)).collect()
}

/// Dubs first, then the film's own sound.
pub fn sounds(s: &State) -> Vec<Choice> {
    let dub = |(i, code): (usize, &String)| Choice {
        id: -1 - i as i32,
        name: format!("{} dub", language(code).unwrap_or(code)),
        note: dub_note(s, code),
        on: s.sound == Sound::Dub(code.clone()),
        voice: true,
    };
    let dubbed = s.sound != Sound::Original;
    let own = tracks(s, TrackKind::Audio).into_iter().map(|c| Choice { on: c.on && !dubbed, ..c });
    s.dubs.iter().enumerate().map(dub).chain(own).collect()
}

fn dub_note(s: &State, code: &String) -> String {
    match &s.making {
        Some(m) if m.here && !m.captions && m.language == *code && m.problem.is_none() => format!("Being made, {:.0} % so far", m.done * 100.0),
        _ if s.dubs_in_line.contains(code) => "Comes after the one being made".into(),
        _ if s.partial_dubs.contains(code) => "Prepared in parts".into(),
        _ if s.dubs.contains(code) => "Prepared".into(),
        _ => "Not made yet".into(),
    }
}

/// The languages to dub into, as the window lists them: the number is the place in the list.
pub fn languages(s: &State) -> Vec<Choice> {
    let row = |(i, l): (usize, &anuvox_core::lang::Lang)| {
        let code = l.code.to_string();
        Choice { id: i as i32, name: l.name.into(), note: dub_note(s, &code), on: s.sound == Sound::Dub(code), voice: true }
    };
    TARGETS.iter().rev().enumerate().map(row).collect()
}

/// The same languages to prepare the whole film in. Marked is what is there already.
pub fn to_prepare(s: &State) -> Vec<Choice> {
    let whole = |code: &String| s.dubs.contains(code) && !s.partial_dubs.contains(code);
    let row = |(c, l): (Choice, &anuvox_core::lang::Lang)| Choice { on: whole(&l.code.to_string()), ..c };
    languages(s).into_iter().zip(TARGETS.iter().rev()).map(row).collect()
}

/// The languages Anuvox can make subtitles in. Marked is what is shown.
pub fn to_caption(s: &State) -> Vec<Choice> {
    let row = |(i, l): (usize, &anuvox_core::lang::Lang)| {
        let made = s.made_subtitles.iter().find(|m| m.language == l.code);
        let note = match (&s.making, made) {
            (Some(m), _) if m.captions && m.here && m.language == l.code && m.problem.is_none() => format!("Being made, {:.0} % so far", m.done * 100.0),
            _ if s.subtitles_in_line.iter().any(|c| c == l.code) => "Come after what is being made".into(),
            (_, Some(m)) if m.whole => "Made".into(),
            (_, Some(_)) => "Made in parts. Choose them to go on".into(),
            _ => "Not made yet".into(),
        };
        let shown = |t: &Track| t.kind == TrackKind::Subtitle && t.selected && t.file.is_some() && t.file.as_deref() == made.and_then(|m| m.file.to_str());
        Choice { id: i as i32, name: l.name.into(), note, on: s.tracks.iter().any(shown), voice: false }
    };
    TARGETS.iter().rev().enumerate().map(row).collect()
}

/// A quality for people: "720p", "Best", "Sound only".
pub fn quality_name(q: anuvox_core::config::Quality) -> String {
    match q.height() {
        Some(h) => format!("{h}p"),
        None if q == anuvox_core::config::Quality::Sound => "Sound only".into(),
        None => "Best".into(),
    }
}

/// The qualities of the open film from the internet: those the site has, the best first.
pub fn qualities(s: &State) -> Vec<Choice> {
    let Some(now) = s.quality else { return vec![] };
    let most = s.site.as_ref().and_then(|w| w.heights.last().copied());
    let offered = |q: &anuvox_core::config::Quality| match (q.height(), most) {
        (Some(h), Some(m)) => h <= m.max(360) && s.site.as_ref().is_some_and(|w| w.heights.iter().any(|x| *x >= h * 9 / 10)),
        (Some(_), None) => false,
        (None, _) => true,
    };
    (anuvox_core::config::Quality::ALL.iter().enumerate())
        .filter(|(_, q)| offered(q))
        .map(|(i, q)| Choice { id: i as i32, name: quality_name(*q), note: String::new(), on: *q == now, voice: false })
        .collect()
}

/// The languages a film can speak, with the one that was heard marked.
pub fn spoken(s: &State) -> Vec<Choice> {
    let heard = s.dub_spoken.as_deref().unwrap_or_default();
    let row = |(i, (code, name)): (usize, (&str, &str))| Choice { id: i as i32, name: name.into(), note: String::new(), on: anuvox_core::lang::same(code, heard), voice: false };
    if heard.is_empty() {
        return vec![];
    }
    let found = Choice { id: -1, name: "Find it by listening".into(), note: "As at first. What was heard so is found again".into(), on: false, voice: false };
    std::iter::once(found).chain(anuvox_core::lang::all().enumerate().map(row)).collect()
}

/// The versions of the dub that is heard, newest first.
pub fn versions(s: &State) -> Vec<Choice> {
    let Sound::Dub(heard) = &s.sound else { return vec![] };
    let row = |v: &anuvox_player::control::Version| Choice {
        id: v.id as i32,
        name: v.made.clone(),
        note: if v.whole { v.about.clone() } else { format!("{}, in parts", v.about) },
        on: v.heard,
        voice: true,
    };
    s.versions.iter().filter(|v| v.language == *heard).map(row).collect()
}

/// What the dub button does now; `None` when a language has to be chosen first.
pub fn dub_button(s: &State, preferred: &str) -> Option<Sound> {
    if s.sound != Sound::Original && s.mode != Mode::Original {
        return Some(Sound::Original);
    }
    if let Sound::Dub(l) = &s.sound {
        return Some(Sound::Dub(l.clone()));
    }
    let known = s.dubs.iter().find(|l| *l == preferred).or(s.dubs.first()).cloned();
    known.or((!preferred.is_empty()).then(|| preferred.to_string())).map(Sound::Dub)
}

/// What is being made, in a sentence or two. `left` is in seconds.
/// `reading`: the words come from subtitles.
pub fn making(m: &Making, left: Option<f64>, reading: bool) -> String {
    let name = language(&m.language).unwrap_or(&m.language);
    let name = if m.captions { format!("{name} subtitles") } else { name.to_string() };
    let film = if m.here { String::new() } else { format!(" for {}", m.title) };
    if let Some(why) = &m.problem {
        let mut why = why.chars();
        let first = why.next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default();
        return format!("{name}{film} stopped. {first}{}", why.as_str());
    }
    let step = match m.step {
        None | Some(Step::Listening) if reading => "reading the subtitles",
        None | Some(Step::Listening) => "listening to the film",
        Some(Step::Translating) => "translating",
        Some(Step::Speaking) => "speaking",
    };
    if !m.whole {
        return format!("{name}, {step}. It stays some minutes ahead of the film");
    }
    let left = match left.map(|s| (s / 60.0).ceil() as u64) {
        None => String::new(),
        Some(0 | 1) => ", about a minute left".into(),
        Some(m) => format!(", about {m} minutes left"),
    };
    format!("{name}{film}, the whole film: {:.0} %{left}", m.done * 100.0)
}

pub fn subtitles(s: &State) -> Vec<Choice> {
    let mut rows = tracks(s, TrackKind::Subtitle);
    if !rows.is_empty() {
        let off = !rows.iter().any(|r| r.on);
        rows.insert(0, Choice { name: "Off".into(), on: off, ..Default::default() });
    }
    rows
}

pub fn chapters(s: &State) -> Vec<Choice> {
    let row = |(i, c): (usize, &anuvox_player::control::Chapter)| Choice { id: i as i32, name: c.title.clone(), note: clock(c.start), on: s.chapter == Some(i), voice: false };
    s.chapters.iter().enumerate().map(row).collect()
}

/// The row in the menu that marks the part to repeat, by what the next click does, and its note.
pub fn part(p: Option<Part>) -> (&'static str, String) {
    match p {
        None => ("Repeat a part", "It starts here; then mark its end".into()),
        Some(Part { from, to: None }) => ("The part ends here", format!("It starts at {}", clock(from))),
        Some(Part { from, to: Some(to) }) => ("Stop repeating", format!("{} to {}", clock(from), clock(to))),
    }
}

/// What the sleep timer can be set to, in minutes.
const SLEEPS: [i32; 6] = [15, 30, 45, 60, 90, 120];
const AT_THE_END: i32 = -1;

/// The sleep timer's menu: the number is the minutes, 0 is off.
pub fn sleeps(s: &State) -> Vec<Choice> {
    let row = |id, name: String, on| Choice { id, name, on, ..Default::default() };
    let end = row(AT_THE_END, "When this film ends".into(), s.sleep == Sleep::End);
    let off = row(0, "Off".into(), s.sleep == Sleep::Off);
    std::iter::once(off).chain(SLEEPS.map(|m| row(m, format!("In {m} minutes"), false))).chain([end]).collect()
}

pub fn sleep(id: i32) -> Sleep {
    match id {
        AT_THE_END => Sleep::End,
        m if m > 0 => Sleep::In(f64::from(m) * 60.0),
        _ => Sleep::Off,
    }
}

/// What the sleep timer will do; nothing when it is off.
pub fn sleep_text(s: Sleep) -> String {
    match s {
        Sleep::Off => String::new(),
        Sleep::In(left) => format!("Pauses in {:.0} min", (left / 60.0).ceil()),
        Sleep::End => "When this film ends".into(),
    }
}

/// What is at this time, for the pointer on the seek bar.
pub fn place(s: &State, at: f64) -> String {
    let chapter = s.chapters.iter().rfind(|c| c.start <= at).map(|c| format!("   {}", c.title));
    clock(at) + &chapter.unwrap_or_default()
}

/// Where the sound can go; the number is the place in the player's own list.
pub fn outputs(s: &State) -> Vec<Choice> {
    let row = |(i, o): (usize, &anuvox_player::control::Output)| Choice {
        id: i as i32,
        name: if o.name == "auto" { "Same as the system".into() } else { o.description.clone() },
        on: o.name == s.output,
        ..Default::default()
    };
    // mpv lists every way to reach the same speaker; one is enough.
    let way = s.outputs.iter().map(|o| o.name.split('/').next().unwrap_or_default()).find(|w| *w != "auto");
    s.outputs
        .iter()
        .enumerate()
        .filter(|(_, o)| o.name == "auto" || o.name == s.output || (o.name.contains('/') && Some(o.name.split('/').next().unwrap_or_default()) == way))
        .map(row)
        .collect()
}

/// The line about the decoder and lost pictures, for when a film does not run well.
pub fn statistics(s: &State) -> String {
    let p = &s.picture;
    if p.width == 0 {
        return "No picture".into();
    }
    let decoder = if s.hardware_decoder.is_empty() { "processor".to_string() } else { format!("graphics chip ({})", s.hardware_decoder) };
    let name = p.codec.split(['(', '/']).next().unwrap_or_default().trim();
    format!(
        "{name}, {} x {}, {:.5} pictures per second\nDecoded by the {decoder}\nLost since the last jump: {} shown late, {} decoded late",
        p.width,
        p.height,
        trimmed(p.fps),
        p.lost,
        p.lost_by_decoder
    )
}

fn trimmed(x: f64) -> String {
    let t = format!("{x:.3}");
    t.trim_end_matches('0').trim_end_matches('.').into()
}

pub fn repeat(r: Repeat) -> i32 {
    match r {
        Repeat::Off => 0,
        Repeat::One => 1,
        Repeat::All => 2,
    }
}

/// What to show after a change the user has made. Changes that come with opening something
/// else say nothing.
pub fn flash(old: &State, new: &State) -> Option<Flash> {
    let same = old.current == new.current && old.title == new.title && old.heard_on == new.heard_on;
    if !same || matches!(old.status, Status::Idle | Status::Loading) || matches!(new.status, Status::Idle | Status::Loading) {
        return None;
    }
    let say = |icon, text: String| Some(Flash { icon, text });
    if old.muted != new.muted || old.volume != new.volume {
        return if new.muted { say("muted", "Sound off".into()) } else { say("sound", format!("{:.0} %", new.volume)) };
    }
    if old.speed != new.speed {
        return say("speed", speed(new.speed));
    }
    if (&old.sound, old.mode) != (&new.sound, new.mode) && (old.sound != new.sound || new.sound != Sound::Original) {
        return match (&new.sound, new.mode) {
            (Sound::Dub(l), Mode::Dub) => say("voice", own_name(l)),
            (Sound::Dub(l), Mode::Mixed) => say("voice", format!("{} and original", own_name(l))),
            _ => say("sound", "Original".into()),
        };
    }
    for (kind, icon, rows) in [(TrackKind::Audio, "sound", sounds(new)), (TrackKind::Subtitle, "subtitles", subtitles(new))] {
        // New tracks alone, as from a file just added, are no choice of the user yet.
        if old.selected(kind) != new.selected(kind)
            && let Some(row) = rows.into_iter().find(|r| r.on)
        {
            return say(icon, if kind == TrackKind::Subtitle && row.id == 0 { "Subtitles off".into() } else { row.name });
        }
    }
    if old.audio_delay != new.audio_delay {
        return say("sound", delay(new.audio_delay));
    }
    if old.subtitle_delay != new.subtitle_delay {
        return say("subtitles", delay(new.subtitle_delay));
    }
    if old.part != new.part {
        return say(
            "repeat",
            new.part.map_or("Not repeated".into(), |p| p.to.map_or_else(|| format!("From {}", clock(p.from)), |to| format!("{} to {}", clock(p.from), clock(to)))),
        );
    }
    if old.status != new.status {
        return say(if new.status == Status::Paused { "pause" } else { "play" }, String::new());
    }
    // A repeated part that starts over does so by itself, every time.
    let over = |p: Part| p.to.is_some_and(|to| (old.position - to).abs() < 1.0 && (new.position - p.from).abs() < 1.0);
    if new.part.is_some_and(over) {
        return None;
    }
    // A jump, as opposed to playing on. Two states are never this far apart.
    if (new.position - old.position).abs() > 0.9 * new.speed.max(1.0) && new.duration > 0.0 {
        return say(if new.position < old.position { "back" } else { "forward" }, clock(new.position));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(kind: TrackKind, id: i64, language: Option<&str>, selected: bool) -> Track {
        Track { kind, id, title: None, language: language.map(Into::into), codec: None, channels: None, external: false, file: None, selected }
    }

    fn playing() -> State {
        State { status: Status::Playing, title: "Film".into(), current: Some(1), duration: 600.0, position: 100.0, ..Default::default() }
    }

    #[test]
    fn writes_times_the_way_people_read_them() {
        assert_eq!([0.0, 277.9, 3723.0, -1.0].map(clock), ["0:00", "4:37", "1:02:03", "0:00"]);
        assert_eq!([0.0, 20.0, 290.0, 3600.0, 4300.0].map(left), ["Watched", "1 min left", "5 min left", "1 h left", "1 h 12 min left"]);
        assert_eq!([1.0, 1.25, 0.5].map(speed), ["1.0x", "1.25x", "0.5x"]);
        assert_eq!([0.0, 0.15, -0.1].map(delay), ["0 ms", "+150 ms", "-100 ms"]);
    }

    #[test]
    fn reads_a_typed_delay() {
        let read = ["-250", "+250 ms", "0,25 s", " -1.5s ", "\u{2212}80", "- 80 ms", "", "0", "99999999"].map(delay_written);
        assert_eq!(read, [-0.25, 0.25, 0.25, -1.5, -0.08, -0.08, 0.0, 0.0, 600.0].map(Some));
        assert_eq!(["abc", "-", "ms", "1 2x", "inf", "nan"].map(delay_written), [None; 6]);
        // What the field shows is read back as it is.
        assert_eq!([-0.1, 0.0, 0.233].map(|x| delay_written(&delay(x))), [-0.1, 0.0, 0.233].map(Some));
    }

    #[test]
    fn the_buttons_go_on_from_a_typed_delay() {
        assert_eq!([(-0.23, 0.05), (0.1, 0.05), (0.05, -0.05), (-0.23, 0.0)].map(|(now, by)| delay_moved(now, by)), [-0.18, 0.15, 0.0, 0.0]);
    }

    #[test]
    fn names_tracks_by_language_then_title_then_number() {
        let mut named = track(TrackKind::Audio, 1, Some("jpn"), true);
        (named.codec, named.channels, named.title) = (Some("eac3".into()), Some("5.1(side)".into()), Some("Director".into()));
        let s = State { tracks: vec![named, track(TrackKind::Audio, 2, Some("und"), false), track(TrackKind::Audio, 3, Some("xyz"), false)], ..playing() };
        let rows = sounds(&s);
        assert_eq!((rows[0].name.as_str(), rows[0].note.as_str(), rows[0].on), ("Japanese", "Director, 5.1, Dolby Digital Plus", true));
        assert_eq!((rows[1].name.as_str(), rows[2].name.as_str()), ("Track 2", "XYZ"));
        assert_eq!(language("pt-BR"), Some("Portuguese"));
        let file = |title: &str| Track { title: Some(title.into()), external: true, ..track(TrackKind::Subtitle, 1, None, false) };
        let row = |title: &str| choice(&file(title), 1);
        assert_eq!((row("hi.srt").name, row("hi.srt").note), ("Hindi".into(), "From a file".into()));
        assert_eq!(row("My notes.srt").name, "My notes.srt");
    }

    #[test]
    fn a_dub_takes_the_mark_from_the_original() {
        let s = State { tracks: vec![track(TrackKind::Audio, 1, Some("ja"), true)], dubs: vec!["bn".into(), "hi".into()], sound: Sound::Dub("hi".into()), ..playing() };
        let rows = sounds(&s);
        assert_eq!(rows.iter().map(|r| (r.id, r.on)).collect::<Vec<_>>(), [(-1, false), (-2, true), (1, false)]);
        assert_eq!(rows[0].name, "Bengali dub");
    }

    #[test]
    fn offers_to_switch_subtitles_off_only_when_there_are_some() {
        assert!(subtitles(&playing()).is_empty());
        let rows = subtitles(&State { tracks: vec![track(TrackKind::Subtitle, 4, Some("en"), false)], ..playing() });
        assert_eq!(rows.iter().map(|r| (r.name.as_str(), r.on)).collect::<Vec<_>>(), [("Off", true), ("English", false)]);
    }

    #[test]
    fn the_dub_button_knows_what_is_wanted() {
        let s = |sound, mode, dubs: &[&str]| State { sound, mode, dubs: dubs.iter().map(|d| d.to_string()).collect(), ..playing() };
        let dub = |l: &str| Sound::Dub(l.into());
        assert_eq!(dub_button(&s(Sound::Original, Mode::Dub, &[]), ""), None, "which language?");
        assert_eq!(dub_button(&s(Sound::Original, Mode::Dub, &[]), "bn"), Some(dub("bn")));
        assert_eq!(dub_button(&s(Sound::Original, Mode::Dub, &["en", "hi"]), "hi"), Some(dub("hi")));
        assert_eq!(dub_button(&s(Sound::Original, Mode::Dub, &["en"]), "hi"), Some(dub("en")), "what is there costs nothing");
        assert_eq!(dub_button(&s(dub("en"), Mode::Mixed, &["en"]), "hi"), Some(Sound::Original));
        assert_eq!(dub_button(&s(dub("en"), Mode::Original, &["en"]), "hi"), Some(dub("en")));
    }

    #[test]
    fn says_how_far_a_dub_is() {
        let m = Making { title: "Film".into(), here: true, language: "bn".into(), captions: false, whole: true, step: Some(Step::Speaking), done: 0.431, problem: None };
        let s = State { dubs: vec!["bn".into(), "hi".into(), "en".into()], partial_dubs: vec!["bn".into(), "hi".into()], making: Some(m.clone()), ..playing() };
        assert_eq!(languages(&s).iter().map(|c| c.note.as_str()).collect::<Vec<_>>(), ["Being made, 43 % so far", "Prepared in parts", "Prepared"]);
        assert_eq!(to_prepare(&s).iter().map(|c| c.on).collect::<Vec<_>>(), [false, false, true], "every language can be prepared, not only the user's own");
        let waiting = State { dubs_in_line: vec!["hi".into()], ..s.clone() };
        assert_eq!(to_prepare(&waiting)[1].note, "Comes after the one being made");
        assert_eq!(making(&m, Some(200.0), false), "Bengali, the whole film: 43 %, about 4 minutes left");
        assert_eq!(making(&Making { captions: true, ..m.clone() }, None, false), "Bengali subtitles, the whole film: 43 %");
        let subs = State { making: Some(Making { captions: true, ..m.clone() }), subtitles_in_line: vec!["hi".into()], ..playing() };
        assert_eq!(to_caption(&subs).iter().map(|c| c.note.as_str()).collect::<Vec<_>>(), ["Being made, 43 % so far", "Come after what is being made", "Not made yet"]);
        assert_eq!(languages(&subs)[0].note, "Not made yet", "subtitles are no dub");
        assert_eq!(making(&Making { here: false, problem: Some("no way".into()), ..m.clone() }, None, false), "Bengali for Film stopped. No way");
        assert!(making(&Making { whole: false, step: None, ..m.clone() }, None, false).contains("listening"));
        assert!(making(&Making { whole: false, step: None, ..m }, None, true).contains("reading the subtitles"));
    }

    #[test]
    fn lists_chapters_and_names_them_on_the_seek_bar() {
        let chapter = |title: &str, start| anuvox_player::control::Chapter { title: title.into(), start };
        let s = State { chapters: vec![chapter("Opening", 5.0), chapter("The station", 90.0)], chapter: Some(1), ..playing() };
        assert_eq!(chapters(&s).iter().map(|c| (c.id, c.note.as_str(), c.on)).collect::<Vec<_>>(), [(0, "0:05", false), (1, "1:30", true)]);
        assert_eq!([2.0, 5.0, 100.0].map(|t| place(&s, t)), ["0:02", "0:05   Opening", "1:40   The station"]);
    }

    #[test]
    fn the_menu_names_the_next_step_of_a_repeated_part() {
        let p = |to| Some(Part { from: 80.0, to });
        assert_eq!([None, p(None), p(Some(125.0))].map(|p| part(p).0), ["Repeat a part", "The part ends here", "Stop repeating"]);
        assert_eq!(part(p(Some(125.0))).1, "1:20 to 2:05");
        let marked = State { part: p(Some(125.0)), position: 80.0, ..playing() };
        let at = |position| State { position, ..marked.clone() };
        assert_eq!(flash(&at(124.9), &at(80.1)), None, "it starts over by itself");
        assert!(flash(&at(100.0), &at(80.0)).is_some() && flash(&at(124.9), &at(110.0)).is_some(), "the user's jumps");
        assert_eq!(flash(&State { part: p(None), ..playing() }, &marked).map(|f| f.text).as_deref(), Some("1:20 to 2:05"), "more than the jump to its start");
    }

    #[test]
    fn the_sleep_timer_says_what_it_will_do() {
        let on = |sleep| sleeps(&State { sleep, ..playing() }).into_iter().filter(|c| c.on).map(|c| c.name).collect::<Vec<_>>();
        assert_eq!((on(Sleep::Off), on(Sleep::End), on(Sleep::In(900.0))), (vec!["Off".to_string()], vec!["When this film ends".into()], vec![]));
        assert_eq!([Sleep::Off, Sleep::In(1500.0), Sleep::End].map(sleep_text), ["", "Pauses in 25 min", "When this film ends"]);
        assert_eq!(sleeps(&playing()).iter().map(|c| sleep(c.id)).collect::<Vec<_>>()[..2], [Sleep::Off, Sleep::In(900.0)]);
        assert_eq!(sleep(sleeps(&playing()).last().unwrap().id), Sleep::End);
    }

    #[test]
    fn answers_what_the_user_did_and_nothing_else() {
        let old = playing();
        let text = |new: State| flash(&old, &new).map(|f| (f.icon, f.text));
        assert_eq!(text(State { position: 100.04, ..old.clone() }), None);
        assert_eq!(text(State { position: 105.0, ..old.clone() }), Some(("forward", "1:45".into())));
        assert_eq!(text(State { volume: 55.0, ..old.clone() }), Some(("sound", "55 %".into())));
        assert_eq!(text(State { status: Status::Paused, ..old.clone() }), Some(("pause", String::new())));
        assert_eq!(text(State { sound: Sound::Dub("bn".into()), ..old.clone() }), Some(("voice", "বাংলা".into())));
        // Another film, or another output with its own volume, is not an action on this one.
        assert_eq!(text(State { current: Some(2), volume: 20.0, position: 0.0, ..old.clone() }), None);
        assert_eq!(text(State { heard_on: "headset".into(), volume: 20.0, ..old.clone() }), None);
    }
}
