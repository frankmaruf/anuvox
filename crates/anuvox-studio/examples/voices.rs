//! Do the voices made up for speakers sound as they should? Each speaks the sample sentence of
//! each language; prints its length, loudness and pitch. Men must come out lower than women.
//!
//! cargo run --release -p anuvox-studio --example voices
//!
//! Uses the voice engine of the settings (XDG_CONFIG_HOME chooses them).

use anuvox_core::{
    config::Config,
    config::Dirs,
    lang, mix,
    speakers::{self, Kind},
};
use anuvox_studio::engines;

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    let dirs = Dirs::system()?;
    let config = Config::load(&dirs)?;
    for target in lang::TARGETS {
        let chosen = engines::voice(&dirs, &config, *target)?;
        let roles = [
            (Kind::Man, 0),
            (Kind::Man, 1),
            (Kind::Man, 2),
            (Kind::Man, 3),
            (Kind::Woman, 0),
            (Kind::Woman, 1),
            (Kind::Woman, 2),
            (Kind::Woman, 3),
            (Kind::Child, 0),
            (Kind::Child, 1),
        ];
        for (kind, nth) in roles {
            let Some(voice) = chosen.for_speaker(kind, nth) else {
                println!("{}: the voice engine makes no voices of its own", target.name);
                break;
            };
            let mut heard = None;
            voice
                .speak(&[(1, lang::sample(target.code).into())], *target, &mut |_, a| {
                    heard = Some(a);
                    Ok(())
                })
                .await?;
            let a = heard.unwrap_or_default();
            let pitch = speakers::pitch(&a.samples, a.rate);
            println!(
                "{:8} {kind:?} {nth}: {:4.1} s, {:5.1} dB, pitch {}  ({})",
                target.name,
                a.seconds(),
                mix::level(&a.samples),
                pitch.map_or("-".into(), |p| format!("{p:.0} Hz")),
                voice.id()
            );
        }
    }
    Ok(())
}
