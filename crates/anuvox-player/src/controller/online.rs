//! Films from the internet (M4): what the site says of them, their quality, and why one cannot
//! be played. yt-dlp is asked on a thread of its own, so the film starts without waiting.

use super::Controller;
use crate::control::{Site, Status};
use anuvox_core::{
    config::Quality,
    online::{self, Online},
};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::sync::mpsc::{Receiver, channel};

/// A question to the site on its way.
pub(super) struct Asking {
    key: String,
    title: String,
    answer: Receiver<Result<Online, String>>,
    /// The film could not be played; the answer says why.
    failed: bool,
}

/// What the site answered last, by the film's key.
pub(super) type Answer = (String, Result<Site, String>);

/// Where mpv's way to the internet keeps yt-dlp's answer for the film it opens.
pub(super) const YTDL_ANSWER: &str = "user-data/mpv/ytdl/json-subprocess-result";

/// How often a film is opened again without the formats its site refused.
const AGAIN: usize = 3;

/// The formats of a film from the internet that its site refused, and those mpv tries now. A
/// site sometimes refuses one format of a film and gives the others, and mpv does not go on to
/// another by itself: a refused sound leaves the picture running without it.
#[derive(Default)]
pub(super) struct Refused {
    key: String,
    formats: Vec<String>,
    /// The formats mpv tries now, and the address of every format yt-dlp gave.
    trying: Vec<String>,
    addresses: Vec<(String, String)>,
    again: usize,
}

fn site(o: &Online) -> Site {
    Site { heights: o.heights.clone(), subtitles: o.subtitles.clone(), live: o.live, language: o.language.clone() }
}

impl Controller {
    /// Tells mpv's way to the internet which yt-dlp to use, and to play one film where an
    /// address names a list too: the queue is Anuvox's.
    pub(super) fn tell_mpv_about_ytdlp(&mut self) -> Result<()> {
        let y = &self.settings.ytdlp;
        if !y.program.as_os_str().is_empty() {
            self.mpv.command(&["change-list", "script-opts", "append", &format!("ytdl_hook-ytdl_path={}", y.program.display())])?;
        }
        self.mpv.command(&["change-list", "ytdl-raw-options", "append", "no-playlist="])?;
        for pair in y.options.chunks(2) {
            if let [name, value] = pair {
                self.mpv.command(&["change-list", "ytdl-raw-options", "append", &format!("{}={value}", name.trim_start_matches("--"))])?;
            }
        }
        Ok(())
    }

    /// Asks the site about a film that is being opened.
    pub(super) fn ask_site(&mut self, key: &str, address: &str, title: &str) {
        if self.answered.as_ref().is_some_and(|(k, a)| k == key && a.is_ok()) {
            self.state.site = self.answered.as_ref().and_then(|(_, a)| a.as_ref().ok().cloned());
            return;
        }
        let (send, answer) = channel();
        let (y, address) = (self.settings.ytdlp.clone(), address.to_string());
        std::thread::spawn(move || send.send(y.resolve(&address).map_err(|e| format!("{e:#}"))).ok());
        self.asking = Some(Asking { key: key.into(), title: title.into(), answer, failed: false });
    }

    /// Takes the site's answer, when it has come.
    pub(super) fn follow_site(&mut self) {
        let Some(asking) = &self.asking else { return };
        let Ok(answer) = asking.answer.try_recv() else { return };
        let asking = self.asking.take().expect("just seen");
        let answer = answer.and_then(|o| online::unplayable(&o).map_or(Ok(o), Err));
        let here = self.item.as_ref().is_some_and(|i| i.key == asking.key);
        match &answer {
            Ok(o) if here => self.state.site = Some(site(o)),
            Err(why) if asking.failed => self.notice(format!("Cannot play {}: {why}", asking.title)),
            _ => {}
        }
        self.answered = Some((asking.key, answer.map(|o| site(&o))));
        self.changed = true;
    }

    /// The film could not be played. Says why, in the site's words, as soon as they are known.
    /// Returns them if they are known already.
    pub(super) fn why_not(&mut self, key: &str) -> Option<String> {
        if let Some((k, Err(why))) = &self.answered
            && k == key
        {
            return Some(why.clone());
        }
        if let Some(a) = self.asking.as_mut().filter(|a| a.key == key) {
            a.failed = true;
        }
        None
    }

    /// yt-dlp told mpv which formats it chose. Its answer goes away when the film ends, which
    /// changes nothing here.
    pub(super) fn saw_ytdl_answer(&mut self, v: &Value) {
        if let Some(answer) = v["stdout"].as_str().and_then(|s| serde_json::from_str::<Value>(s).ok()) {
            self.refused.trying = online::chosen(&answer);
            let formats = answer["formats"].as_array().into_iter().flatten().chain(answer["requested_formats"].as_array().into_iter().flatten());
            self.refused.addresses = formats.filter_map(|f| Some((f["url"].as_str()?.to_string(), f["format_id"].as_str()?.to_string()))).collect();
        }
    }

    /// mpv could not open an address. When it is that of a format of the open film, the site
    /// refused that format, and the film is opened again without it, from where it is.
    pub(super) fn heard_from_mpv(&mut self, text: &str) -> Result<()> {
        let Some(address) = text.strip_prefix("Failed to open ") else { return Ok(()) };
        let refused = self.refused.addresses.iter().find(|(a, _)| address == format!("{a}.") || address == a);
        let Some((_, id)) = refused.cloned() else { return Ok(()) };
        self.refused.trying = vec![id];
        let seen = self.state.status != Status::Loading;
        let at = if seen { self.state.position } else { self.item.as_ref().map_or(0.0, |i| i.position) };
        self.try_other_formats(at, seen).map(drop)
    }

    /// What mpv is told to choose for a film from the internet: the quality, without the
    /// formats its site refused.
    pub(super) fn formats_for(&mut self, key: &str, quality: Quality) -> String {
        if self.refused.key != key {
            self.refused = Refused { key: key.into(), ..Refused::default() };
        }
        let r = &mut self.refused;
        (r.trying, r.addresses) = (vec![], vec![]);
        online::without(&quality.formats(), &r.formats)
    }

    /// A film from the internet could not be opened, or one of its formats, although yt-dlp
    /// found them: the site may refuse those. Opens it again without them, a few times, at
    /// `at`. `seen` says whether some of it was shown. Says whether it does.
    pub(super) fn try_other_formats(&mut self, at: f64, seen: bool) -> Result<bool> {
        let Some(key) = self.item.as_ref().filter(|i| i.key == self.refused.key).map(|i| i.key.clone()) else { return Ok(false) };
        let r = &mut self.refused;
        if r.trying.is_empty() || r.again >= AGAIN {
            return Ok(false);
        }
        tracing::info!("{key}: formats {:?} could not be opened; others are tried", r.trying);
        r.formats.append(&mut r.trying);
        r.again += 1;
        self.restart_at = Some(at);
        if !seen {
            self.item = None; // nothing was seen of it, so nothing is saved
        }
        let paused = self.state.status == Status::Paused;
        self.load()?;
        if paused {
            self.mpv.set("pause", json!(true))?;
        }
        Ok(true)
    }

    /// The quality for a film from the internet: its own, or the one of the settings.
    pub(super) fn quality_of(&self, chosen: Option<&str>) -> Quality {
        chosen.and_then(Quality::from_word).unwrap_or(self.settings.player.online_quality)
    }

    /// Another quality for the open film: it plays on from where it is.
    pub(super) fn set_quality(&mut self, to: Quality) -> Result<()> {
        let item = self.item.as_mut().context("nothing is open")?;
        if !online::is_link(&item.source) {
            bail!("only films from the internet come in several qualities");
        }
        item.quality = (to != self.settings.player.online_quality).then(|| to.word());
        self.restart_at = Some(self.state.position);
        let playing = self.state.status == Status::Playing;
        self.load()?;
        if !playing {
            self.mpv.set("pause", json!(true))?;
        }
        Ok(())
    }
}
