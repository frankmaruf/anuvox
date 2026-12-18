//! Do subtitles find their place in the speech? Moves and stretches a film's subtitles on
//! purpose, lets Anuvox find them again, and prints how far off the result is.
//!
//! cargo run --release -p anuvox-studio --example subtitle_fit -- FILM SUBTITLES VAD_MODEL [SCALE SHIFT]
//!
//! SCALE and SHIFT spoil the subtitles: they are shown at SCALE × time + SHIFT. Give the
//! subtitles of another film to see them refused.

use anuvox_core::{
    engine::Asr,
    media::Media,
    subtitles::{self, Cue, Heard, Offer, Pick, Sync},
};
use anuvox_engines::whisper::Whisper;
use std::time::Instant;

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [film, subs, vad, rest @ ..] = args.as_slice() else { anyhow::bail!("needs a film, its subtitles and the speech detection model") };
    let wrong = match rest {
        [scale, shift] => Sync { scale: scale.parse()?, shift: shift.parse()? },
        _ => Sync::SAME,
    };
    let media = Media::open(film.as_ref())?;
    let offer = Offer { pick: Pick::File(subs.into()), language: None, forced: false, hearing_impaired: false, default: false };
    let folder = tempfile::tempdir()?;
    let truth = subtitles::read(&media, &offer, folder.path())?.cues;
    // Times at which, spoiled, each subtitle is shown where it belongs.
    let spoiled: Vec<Cue> = truth.iter().map(|c| Cue { start: (c.start - wrong.shift) / wrong.scale, end: (c.end - wrong.shift) / wrong.scale, turns: c.turns.clone() }).collect();
    let ear = Whisper { cli: "whisper-cli".into(), vad_tool: "whisper-vad-speech-segments".into(), model: vad.into(), vad_model: vad.into(), gpu: false };
    let began = Instant::now();
    let mut heard = Vec::new();
    for (start, end) in subtitles::samples(&spoiled, media.seconds) {
        let wav = folder.path().join("sample.wav");
        media.extract_speech(start, end, &wav)?;
        let speech = ear.detect_speech(&wav).await?.into_iter().map(|r| anuvox_core::engine::Region { start: r.start + start, end: r.end + start }).collect();
        heard.push(Heard { start, end, speech });
    }
    let listened = began.elapsed().as_secs_f64();
    let measured = subtitles::measure(&spoiled, &heard);
    let found = subtitles::sync(&spoiled, &heard).map(|_| measured.clone());
    println!("{} subtitles, {} samples listened to in {listened:.1} s, fitted in {:.2} s", truth.len(), heard.len(), began.elapsed().as_secs_f64() - listened);
    match found {
        Ok(f) => {
            let mut errors: Vec<f64> = spoiled.iter().zip(&truth).map(|(s, t)| (f.sync.map(s.start) - t.start).abs()).collect();
            errors.sort_by(f64::total_cmp);
            let at = |q: f64| errors[((errors.len() - 1) as f64 * q) as usize];
            println!(
                "fits: scale {:.5} shift {:.2}, {:.3} against {:.3} elsewhere ({:.3} times), {} subtitles counted, samples off {:?}",
                f.sync.scale,
                f.sync.shift,
                f.fit,
                f.chance,
                f.fit / f.chance,
                f.counted,
                f.off.iter().map(|o| (o * 100.0).round() / 100.0).collect::<Vec<_>>()
            );
            println!("error against the true times: median {:.2} s, 90% {:.2} s, most {:.2} s", at(0.5), at(0.9), at(1.0));
        }
        Err(e) => println!(
            "refused: {e}; {:.3} against {:.3} elsewhere ({:.3} times), {} subtitles counted",
            measured.fit,
            measured.chance,
            measured.fit / measured.chance,
            measured.counted
        ),
    }
    Ok(())
}
