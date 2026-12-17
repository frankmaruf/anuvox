//! How long until a dub can be heard, and does it stay ahead of the film? Acts like a film that
//! runs from a place on, with everything the settings name, and prints what happens.
//!
//! cargo run --release -p anuvox-studio --example first_line -- FILM LANGUAGE START SECONDS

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
    let [film, target, start, seconds] = args.as_slice() else { anyhow::bail!("needs a film, a language, a place and a length") };
    let (start, seconds): (f64, f64) = (start.parse()?, seconds.parse()?);
    let mut studio = Studio::start(&Dirs::system()?)?;
    let mut wish = Wish { film: film.into(), key: media::identity(film.as_ref())?, target: target.clone(), track: 0, again: 0, want: Want { position: start, ..Want::default() } };
    let began = Instant::now();
    studio.wish(Some(wish.clone()));
    // The film waits for five seconds in advance, as the player does.
    let (mut at, mut until, mut waits, mut waited, mut last, mut spoken) = (start, start, true, 0.0, Instant::now(), 0);
    let mut first = None;
    while at < start + seconds && began.elapsed().as_secs_f64() < seconds * 4.0 {
        while let Some(n) = studio.news() {
            match n {
                News::Grown { dub, step, .. } => {
                    until = dub.ready_until(at).unwrap_or(at);
                    let now = dub.lines.iter().filter(|l| l.clip.is_some()).count();
                    if now > spoken && first.is_none() {
                        first = Some(began.elapsed().as_secs_f64());
                        println!("first dubbed line after {:.1} s", began.elapsed().as_secs_f64());
                    }
                    if now / 10 > spoken / 10 {
                        println!("{:6.1} s: film at {at:.0}, ready until {until:.0}, {now} lines, {step:?}", began.elapsed().as_secs_f64());
                    }
                    spoken = now;
                }
                News::Finished { .. } => {
                    println!("{:6.1} s: all done", began.elapsed().as_secs_f64());
                    until = f64::INFINITY;
                }
                News::Failed { reason, .. } => anyhow::bail!(reason),
            }
        }
        std::thread::sleep(Duration::from_millis(20));
        let passed = last.elapsed().as_secs_f64();
        last = Instant::now();
        if waits && until - at >= 5.0 || !waits && until - at < 0.25 {
            waits = !waits;
            println!("{:6.1} s: film at {at:.1} {}", began.elapsed().as_secs_f64(), if waits { "WAITS" } else { "runs" });
        }
        if waits {
            waited += passed;
        } else {
            at += passed;
            wish.want.position = at;
            studio.wish(Some(wish.clone()));
        }
    }
    println!("film ran {:.0} s and waited {waited:.1} s", at - start);
    Ok(())
}
