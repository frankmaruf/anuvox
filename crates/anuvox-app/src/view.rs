//! What the window shows, worked out from the player's state. Plain data and plain words, and
//! nothing of Slint, so that all of it can be tested.

use anuvox_player::control::{Mode, Repeat, Sound, State, Status, Track, TrackKind};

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

/// A language by its code of two or three letters, as files name them.
pub fn language(code: &str) -> Option<&'static str> {
    let code = code.split(['-', '_']).next().unwrap_or_default().to_ascii_lowercase();
    // Only languages films really come in; the rest is shown by its code.
    const KNOWN: &[(&str, &str)] = &[
        ("bn ben", "Bengali"),
        ("hi hin", "Hindi"),
        ("en eng", "English"),
        ("ja jpn", "Japanese"),
        ("ko kor", "Korean"),
        ("zh zho chi cmn yue", "Chinese"),
        ("ta tam", "Tamil"),
        ("te tel", "Telugu"),
        ("ml mal", "Malayalam"),
        ("kn kan", "Kannada"),
        ("mr mar", "Marathi"),
        ("pa pan", "Punjabi"),
        ("gu guj", "Gujarati"),
        ("ur urd", "Urdu"),
        ("ne nep", "Nepali"),
        ("si sin", "Sinhala"),
        ("es spa", "Spanish"),
        ("fr fra fre", "French"),
        ("de deu ger", "German"),
        ("it ita", "Italian"),
        ("pt por", "Portuguese"),
        ("ru rus", "Russian"),
        ("uk ukr", "Ukrainian"),
        ("pl pol", "Polish"),
        ("nl nld dut", "Dutch"),
        ("sv swe", "Swedish"),
        ("no nor nob nno", "Norwegian"),
        ("da dan", "Danish"),
        ("fi fin", "Finnish"),
        ("is isl ice", "Icelandic"),
        ("cs ces cze", "Czech"),
        ("sk slk slo", "Slovak"),
        ("hu hun", "Hungarian"),
        ("ro ron rum", "Romanian"),
        ("bg bul", "Bulgarian"),
        ("sr srp", "Serbian"),
        ("hr hrv", "Croatian"),
        ("sl slv", "Slovenian"),
        ("el ell gre", "Greek"),
        ("tr tur", "Turkish"),
        ("ar ara", "Arabic"),
        ("fa fas per", "Persian"),
        ("he heb", "Hebrew"),
        ("th tha", "Thai"),
        ("vi vie", "Vietnamese"),
        ("id ind", "Indonesian"),
        ("ms msa may", "Malay"),
        ("tl tgl fil", "Filipino"),
        ("la lat", "Latin"),
        ("ca cat", "Catalan"),
    ];
    KNOWN.iter().find(|(codes, _)| codes.split(' ').any(|c| c == code)).map(|(_, name)| *name)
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
    let from = t.external.then(|| "From a file".to_string());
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
        note: "Prepared".into(),
        on: s.sound == Sound::Dub(code.clone()),
        voice: true,
    };
    let dubbed = s.sound != Sound::Original;
    let own = tracks(s, TrackKind::Audio).into_iter().map(|c| Choice { on: c.on && !dubbed, ..c });
    s.dubs.iter().enumerate().map(dub).chain(own).collect()
}

pub fn subtitles(s: &State) -> Vec<Choice> {
    let mut rows = tracks(s, TrackKind::Subtitle);
    if !rows.is_empty() {
        let off = !rows.iter().any(|r| r.on);
        rows.insert(0, Choice { name: "Off".into(), on: off, ..Default::default() });
    }
    rows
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
    if old.status != new.status {
        return say(if new.status == Status::Paused { "pause" } else { "play" }, String::new());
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
        Track { kind, id, title: None, language: language.map(Into::into), codec: None, channels: None, external: false, selected }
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
