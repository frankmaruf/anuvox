//! Films from the internet (M4): what the site says of them, their quality, and why one cannot
//! be played. yt-dlp is asked on a thread of its own, so the film starts without waiting.

use super::Controller;
use crate::control::{Site, Status};
use anuvox_core::{
    config::Quality,
    online::{self, Online},
};
use anyhow::{Context, Result, bail};
use serde_json::json;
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
