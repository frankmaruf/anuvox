//! Makes the subtitles of a film with everything the settings name, and prints them.
//!
//! cargo run -p anuvox-studio --example subtitles -- FILM LANGUAGE
//! Run it under tools/with-real-engines.sh: a cache of its own, and nothing sent to anybody.

use anuvox_core::{
    config::Dirs,
    dubber::{Dubber, News, Wish},
    media,
    pieces::Want,
};
use anuvox_studio::Studio;
use std::time::{Duration, Instant};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [film, target] = args.as_slice() else { anyhow::bail!("needs a film and a language") };
    let mut studio = Studio::start(&Dirs::system()?, std::sync::Arc::new(anuvox_core::secrets::Memory::default()))?;
    let began = Instant::now();
    studio.wish(Some(Wish {
        film: film.into(),
        key: media::identity(film.as_ref())?,
        target: target.clone(),
        track: 0,
        again: 0,
        origin: Default::default(),
        version: None,
        source: None,
        voices: None,
        captions: true,
        want: Want::default(),
    }));
    while began.elapsed() < Duration::from_secs(600) {
        match studio.news() {
            Some(News::Captions { file, whole: true, .. }) => {
                println!("{:.1} s", began.elapsed().as_secs_f64());
                print!("{}", std::fs::read_to_string(file)?);
                return Ok(());
            }
            Some(News::Failed { reason, .. }) => anyhow::bail!(reason),
            _ => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    anyhow::bail!("not ready after ten minutes")
}
