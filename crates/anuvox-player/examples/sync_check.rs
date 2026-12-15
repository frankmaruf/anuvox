//! Plays a test file with known sounds through the real player, for tools/sync-check.sh.
//! The original carries a 500 Hz tone and a 1 kHz beep every second; the dub is a 3 kHz tone
//! at every third second. usage: sync_check <media> <folder> <sink> [mpv args...]

use anuvox_core::{
    Line,
    engine::Audio,
    prepare::{Dub, DubLine},
    wav,
};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let clips = std::path::PathBuf::from(&args[1]);
    let samples = (0..24_000 * 6 / 10).map(|i| (i as f32 * 3000.0 * std::f32::consts::TAU / 24_000.0).sin() * 0.4).collect();
    wav::write(&clips.join("clip.wav"), &Audio { rate: 24_000, samples })?;
    let lines = (1..20).map(|i| {
        let start = f64::from(i) * 3.0;
        DubLine {
            line: Line { id: i, start, end: start + 0.6, text: String::new(), speaker: None },
            translation: String::new(),
            clip: Some("clip.wav".into()),
            start,
            seconds: 0.6,
            rate: 1.0,
        }
    });
    let dub = Dub { source: "x".into(), target: "en".into(), made_with: String::new(), gain: 1.0, lines: lines.collect() };
    let opts = anuvox_player::Options { clips, duck_level: 0.15, offset: 0.0, device: Some(args[2].clone()), mpv_args: args[3..].to_vec() };
    anuvox_player::play(std::path::Path::new(&args[0]), &dub, &opts)
}
