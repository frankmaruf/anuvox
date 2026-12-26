//! The original's sound as Anuvox shapes it: clear speech, and the booster above full volume.
//! Both are mpv audio filters of Anuvox's own, found by their labels, so that filters given to
//! mpv in the settings stay as they are. mpv's own volume stops at 100 %: above, it comes after
//! every filter, and clips.

use super::Controller;
use anyhow::Result;
use serde_json::json;
use std::time::{Duration, Instant};

/// A booster that has stood this long is written into mpv's filter list.
const SETTLED: Duration = Duration::from_millis(400);

/// Voices in the middle lifted, the rest calmer, bass lowered, the band of speech raised, and
/// the whole lowered again so that a voice stays about as loud as it was. Any sound becomes
/// stereo first; 5.1 with its centre, where films keep the voices, 3 dB above the rest. So a
/// surround output gets stereo while it is on.
/// Measured: recorded Spanish dialogue in the middle 2.0 dB louder, its peaks held by the limiter; a
/// stretch of a film 0.4 dB louder as a whole; a bed of bass and noise alone 14.7 dB quieter.
const SPEECH: &str = "@anuvox-speech:lavfi=[aresample=ochl=stereo:clev=1.414:slev=0.5,dialoguenhance=original=0.6:enhance=2:voice=4,\
pan=stereo|FL=0.5*FL+FC|FR=0.5*FR+FC,highpass=f=80,bass=g=-8:f=180,equalizer=f=2500:t=q:w=0.8:g=4,volume=-9dB]";
const BOOST: &str = "@anuvox-boost:volume=precision=float:volume=";
/// Keeps the loudest moments just under full scale, after clear speech and the booster.
const LIMIT: &str = "@anuvox-limit:alimiter=limit=0.89:level=disabled";
const LABELS: [&str; 5] = ["@anuvox-speech", "@anuvox-tone", "@anuvox-even", "@anuvox-boost", "@anuvox-limit"];

/// Above -24 dB four times calmer, and all of it 9 dB louder. It looks back only, so it holds
/// nothing up.
const EVEN: &str = "@anuvox-even:lavfi=[acompressor=threshold=0.063:ratio=4:attack=20:release=500:makeup=2.8]";

/// The tone of the film's sound, from the settings.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tone {
    /// dB, from -12 to 12.
    pub bass: f64,
    pub treble: f64,
    pub even: bool,
}

/// How long the filters hold the sound back, made good by playing it that much earlier:
/// dialoguenhance 1536 samples (32 to 35 ms), the limiter 5 ms.
const SPEECH_DELAY: f64 = 0.034;
const LIMIT_DELAY: f64 = 0.005;

pub const BOOSTER_MAX: f64 = 400.0;

/// The booster's gain in dB: 400 % is 18 dB, as loud as mpv's own 200 % was, but not clipped.
pub fn booster_db(percent: f64) -> f64 {
    30.0 * (percent.clamp(100.0, BOOSTER_MAX) / 100.0).log10()
}

/// The same as a factor, for the dub, which must grow with the original.
pub fn booster_gain(percent: f64) -> f32 {
    10f64.powf(booster_db(percent) / 20.0) as f32
}

/// The filters there are now: clear speech, booster; and since when the booster's gain has
/// been changed in the running filter only.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Shape {
    speech: bool,
    boost: bool,
    tone: Tone,
    moved: Option<Instant>,
}

/// The filters for a shape, in order, with the booster's gain.
pub fn filters(speech: bool, booster: f64, tone: Tone) -> Vec<String> {
    let mut f = Vec::new();
    if speech {
        f.push(SPEECH.to_string());
    }
    if tone.bass != 0.0 || tone.treble != 0.0 {
        let (bass, treble) = (tone.bass.clamp(-12.0, 12.0), tone.treble.clamp(-12.0, 12.0));
        f.push(format!("@anuvox-tone:lavfi=[bass=g={bass}:f=110,treble=g={treble}:f=6000]"));
    }
    if tone.even {
        f.push(EVEN.to_string());
    }
    if booster > 100.5 {
        f.push(format!("{BOOST}{:.2}dB", booster_db(booster)));
    }
    if !f.is_empty() {
        f.push(LIMIT.to_string());
    }
    f
}

impl Controller {
    pub(super) fn set_booster(&mut self, to: f64) -> Result<()> {
        self.output.booster = to.clamp(100.0, BOOSTER_MAX).round();
        self.library.save_output(&self.state.heard_on, &self.output)?;
        self.shape_sound()
    }

    pub(super) fn toggle_clear_speech(&mut self) -> Result<()> {
        self.output.clear_speech = !self.output.clear_speech;
        self.library.save_output(&self.state.heard_on, &self.output)?;
        self.shape_sound()?;
        self.notice(if self.output.clear_speech { "Clear speech: voices lifted, bass calmer" } else { "Clear speech off" });
        Ok(())
    }

    /// Puts Anuvox's filters in place for this output. Moving the booster changes the gain of
    /// the running filter at once, so that dragging it never interrupts the sound.
    pub(super) fn shape_sound(&mut self) -> Result<()> {
        let o = &self.output;
        let p = &self.settings.player;
        let tone = Tone { bass: p.bass, treble: p.treble, even: p.even_loudness };
        let want = Shape { speech: o.clear_speech, boost: o.booster > 100.5, tone, moved: None };
        if (want.speech, want.boost, want.tone) != (self.shaped.speech, self.shaped.boost, self.shaped.tone) {
            for label in LABELS {
                self.mpv.command(&["af", "remove", label]).ok(); // not there: nothing to remove
            }
            for f in filters(want.speech, self.output.booster, tone) {
                self.mpv.command(&["af", "add", &f])?;
            }
            self.shaped = want;
        } else if want.boost {
            // mpv reports a failure even when the gain has changed: one filter of its own,
            // around the volume, does not know the command.
            self.mpv.command(&["af-command", "anuvox-boost", "volume", &format!("{:.2}dB", booster_db(self.output.booster))]).ok();
            self.shaped.moved = Some(Instant::now());
        }
        (self.state.booster, self.state.clear_speech) = (self.output.booster, self.output.clear_speech);
        self.send_audio_delay(self.state.audio_delay)?;
        self.changed = true;
        Ok(())
    }

    /// mpv builds its filters again from their list at a seek and for the next film, and the
    /// list still has the booster's gain from before it was moved: once the booster stands, or
    /// before another film, the list gets the gain. Putting a filter under its own label again
    /// replaces it where it is, without a gap in the sound.
    pub(super) fn settle_booster(&mut self, now: bool) -> Result<()> {
        let Some(moved) = self.shaped.moved else { return Ok(()) };
        if now || moved.elapsed() >= SETTLED {
            self.shaped.moved = None;
            self.mpv.command(&["af", "add", &format!("{BOOST}{:.2}dB", booster_db(self.output.booster))])?;
        }
        Ok(())
    }

    /// Tells mpv the audio delay for the film's own delay, and remembers it: mpv's news of it
    /// may come after the filters have changed again.
    pub(super) fn send_audio_delay(&mut self, own: f64) -> Result<()> {
        let sent = self.mpv_audio_delay(own);
        self.delays_sent.push_back((sent, own));
        if self.delays_sent.len() > 8 {
            self.delays_sent.pop_front();
        }
        self.mpv.set("audio-delay", json!(sent))
    }

    /// The film's own delay in an audio delay mpv reports: as sent, or changed in mpv itself.
    pub(super) fn own_delay(&self, reported: f64) -> f64 {
        let sent = self.delays_sent.iter().rev().find(|(s, _)| (s - reported).abs() < 1e-6);
        sent.map_or(reported - self.mpv_audio_delay(0.0), |(_, own)| *own)
    }

    /// What mpv is told as the audio delay for the film's own: the output's added, and the
    /// time the filters hold the sound back taken off.
    fn mpv_audio_delay(&self, own: f64) -> f64 {
        let held = match self.shaped {
            Shape { speech: true, .. } => SPEECH_DELAY + LIMIT_DELAY,
            Shape { boost: false, tone, .. } if tone == Tone::default() => 0.0,
            _ => LIMIT_DELAY,
        };
        own + self.output.delay - held
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{path::Path, process::Command};

    /// Plays a sound through mpv with these filters into a file, as heard.
    fn through_mpv(input: &Path, filters: &[String], out: &Path) {
        let mut c = Command::new("mpv");
        c.args(["--no-config", "--really-quiet", "--vo=null", "--ao=pcm", "--audio-channels=stereo"]).arg(format!("--ao-pcm-file={}", out.display()));
        if !filters.is_empty() {
            c.arg(format!("--af={}", filters.join(",")));
        }
        assert!(c.arg(input).status().unwrap().success());
    }

    /// Peak and RMS level in dB, and how flat the tops are (clipped sound is flat).
    fn levels(file: &Path) -> (f64, f64, f64) {
        let out = Command::new("ffmpeg").args(["-hide_banner", "-i"]).arg(file).args(["-af", "astats=measure_perchannel=none", "-f", "null", "-"]).output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        let value = |name: &str| said.lines().find_map(|l| l.split_once(&format!("{name}: ")).map(|(_, v)| v.trim().parse::<f64>().unwrap())).unwrap();
        (value("Peak level dB"), value("RMS level dB"), value("Flat factor"))
    }

    fn make(file: &Path, graph: &str) {
        assert!(Command::new("ffmpeg").args(["-v", "error", "-y", "-filter_complex", graph]).arg(file).status().unwrap().success());
    }

    #[test]
    fn mpv_takes_the_filters_and_the_booster_does_not_clip() {
        let dir = tempfile::tempdir().unwrap();
        let (quiet, loud, out) = (dir.path().join("quiet.wav"), dir.path().join("loud.wav"), dir.path().join("out.wav"));
        make(&quiet, "sine=f=440:d=2,volume=-6dB,pan=stereo|c0=c0|c1=c0");
        make(&loud, "sine=f=440:d=2,volume=15dB,pan=stereo|c0=c0|c1=c0");
        let (_, rms, _) = levels(&quiet);
        // Quiet sound grows by the booster's gain.
        through_mpv(&quiet, &filters(false, 200.0, Tone::default()), &out);
        let (_, boosted, flat) = levels(&out);
        assert!((boosted - rms - booster_db(200.0)).abs() < 0.5 && flat < 1.0, "{rms} -> {boosted}, flat {flat}");
        // Loud sound at 400 % stays under full scale, without flat tops.
        through_mpv(&loud, &filters(false, 400.0, Tone::default()), &out);
        let (peak, _, flat) = levels(&out);
        assert!(peak < -0.9 && flat < 1.0, "peak {peak}, flat {flat}");
        // mpv alone, as Anuvox once boosted, clips.
        let mut c = Command::new("mpv");
        c.args(["--no-config", "--really-quiet", "--vo=null", "--ao=pcm", "--volume-max=200", "--volume=200"]).arg(format!("--ao-pcm-file={}", out.display()));
        assert!(c.arg(&loud).status().unwrap().success());
        assert!(levels(&out).2 > 10.0, "mpv's own boost clips");
    }

    #[test]
    fn the_tone_changes_what_it_says_and_loudness_comes_closer() {
        let dir = tempfile::tempdir().unwrap();
        let at = |n: &str| dir.path().join(n);
        let sine = |name: &str, f: u32, db: i32| {
            make(&at(name), &format!("sine=f={f}:d=3,volume={}dB,pan=stereo|c0=c0|c1=c0", db + 18));
            at(name)
        };
        let gain = |file: &Path, tone: Tone| {
            through_mpv(file, &filters(false, 100.0, tone), &at("out.wav"));
            levels(&at("out.wav")).1 - levels(file).1
        };
        let (low, high) = (sine("low.wav", 50, -30), sine("high.wav", 12_000, -30));
        let bass = Tone { bass: 6.0, ..Tone::default() };
        assert!((gain(&low, bass) - 6.0).abs() < 1.5 && gain(&high, bass).abs() < 0.5);
        let dull = Tone { treble: -6.0, ..Tone::default() };
        assert!((gain(&high, dull) + 6.0).abs() < 1.5 && gain(&low, dull).abs() < 0.5);
        let even = Tone { even: true, ..Tone::default() };
        let (quiet, loud) = (sine("quiet.wav", 1000, -45), sine("loud.wav", 1000, -8));
        let (up, down) = (gain(&quiet, even), gain(&loud, even));
        assert!(up > 7.0 && up - down > 8.0, "quiet {up} dB, loud {down} dB");
        assert!(filters(false, 100.0, Tone::default()).is_empty(), "nothing asked for, nothing done");
    }

    #[test]
    fn clear_speech_takes_any_sound_and_lifts_the_middle() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out.wav");
        // A voice-like tone in the middle, bass and noise apart on each side.
        let bed = "anoisesrc=c=pink:d=3:a=0.2:seed=1,highpass=f=300[n1];anoisesrc=c=pink:d=3:a=0.2:seed=2,highpass=f=300[n2];sine=f=60:d=3,volume=-6dB,asplit[b1][b2]";
        let cases = [
            ("mono.wav", "sine=f=2500:d=3,volume=-12dB[s];sine=f=60:d=3,volume=-6dB[b];[s][b]amix=inputs=2:normalize=0".to_string()),
            (
                "stereo.wav",
                format!(
                    "{bed};sine=f=2500:d=3,volume=-12dB,asplit[s1][s2];[s1][n1][b1]amix=inputs=3:normalize=0[l];[s2][n2][b2]amix=inputs=3:normalize=0[r];[l][r]join=inputs=2:channel_layout=stereo"
                ),
            ),
            (
                "five.wav",
                format!(
                    "{bed};sine=f=2500:d=3,volume=-12dB[c];sine=f=60:d=3,volume=-12dB[lfe];[n1]asplit[n1a][n1b];[n2]asplit[n2a][n2b];[n1a][b1]amix=inputs=2:normalize=0[fl];[n2a][b2]amix=inputs=2:normalize=0[fr];[fl][fr][c][lfe][n1b][n2b]join=inputs=6:channel_layout=5.1:map=0.0-FL|1.0-FR|2.0-FC|3.0-LFE|4.0-BL|5.0-BR"
                ),
            ),
        ];
        for (name, graph) in cases {
            let file = dir.path().join(name);
            make(&file, &graph);
            let band = |f: &Path, filter: &str| {
                let out = Command::new("ffmpeg")
                    .args(["-hide_banner", "-i"])
                    .arg(f)
                    .args(["-af", &format!("pan=mono|c0=0.5*c0+0.5*c1,{filter},astats=measure_perchannel=none"), "-f", "null", "-"])
                    .output()
                    .unwrap();
                let said = String::from_utf8_lossy(&out.stderr).into_owned();
                said.lines().find_map(|l| l.split_once("RMS level dB: ").map(|(_, v)| v.trim().parse::<f64>().unwrap())).unwrap()
            };
            through_mpv(&file, &[], &out);
            let (voice, bass) = (band(&out, "bandpass=f=2500:w=200"), band(&out, "lowpass=f=100"));
            through_mpv(&file, &filters(true, 100.0, Tone::default()), &out);
            let (voice2, bass2) = (band(&out, "bandpass=f=2500:w=200"), band(&out, "lowpass=f=100"));
            let (peak, _, flat) = levels(&out);
            assert!(voice2 - bass2 > voice - bass + 6.0, "{name}: voice over bass {:.1} dB, then {:.1} dB", voice - bass, voice2 - bass2);
            assert!(peak < -0.9 && flat < 1.0, "{name}: peak {peak}, flat {flat}");
        }
    }

    #[test]
    fn the_booster_is_gentle_and_ends_at_400() {
        assert_eq!(booster_db(100.0), 0.0);
        assert!((booster_db(200.0) - 9.03).abs() < 0.01 && (booster_db(400.0) - 18.06).abs() < 0.01);
        assert_eq!(booster_db(900.0), booster_db(400.0));
        assert!(filters(false, 100.0, Tone::default()).is_empty(), "nothing touches the sound unless asked");
        assert_eq!(filters(false, 200.0, Tone::default()), [format!("{BOOST}9.03dB"), LIMIT.to_string()]);
        assert_eq!(filters(true, 100.0, Tone::default()), [SPEECH.to_string(), LIMIT.to_string()]);
    }
}
