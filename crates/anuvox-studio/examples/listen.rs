//! Lets the voice of a language speak its sample sentence, as "Listen" in the settings does.
//!
//! cargo run --release -p anuvox-studio --example listen -- LANGUAGE [OUTPUT]

use anuvox_core::config::{Config, Dirs};
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let language = args.first().map_or("bn", String::as_str);
    let dirs = Dirs::system()?;
    let began = Instant::now();
    let audio = anuvox_studio::sample(&dirs, &Config::load(&dirs)?, language)?;
    println!("{:.1} s of voice after {:.1} s", audio.seconds(), began.elapsed().as_secs_f64());
    anuvox_player::play_once(&audio, args.get(1).map(String::as_str))?;
    println!("heard after {:.1} s", began.elapsed().as_secs_f64());
    Ok(())
}
