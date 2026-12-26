//! How long until a dub can be heard, and does it stay ahead of the film? Acts like a film that
//! runs from a place on, with everything the settings name, and prints what happens.
//!
//! cargo run --release -p anuvox-studio --example first_line -- FILM LANGUAGE START SECONDS [JUMP_AT JUMP_TO]
//!
//! With the last two, the film jumps once when it has come to JUMP_AT.

use anuvox_core::{
    config::Dirs,
    dubber::{Dubber, News, Wish},
    media,
    pieces::Want,
};
use anuvox_studio::Studio;
use std::time::{Duration, Instant};

fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_env_filter(tracing_subscriber::EnvFilter::from_default_env()).with_writer(std::io::stderr).with_target(false).init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (film, target, start, seconds) = match args.as_slice() {
        [f, t, s, n, ..] => (f, t, s.parse::<f64>()?, n.parse::<f64>()?),
        _ => anyhow::bail!("needs a film, a language, a place and a length"),
    };
    let mut jump = match args.get(4..6) {
        Some([at, to]) => Some((at.parse::<f64>()?, to.parse::<f64>()?)),
        _ => None,
    };
    let mut jumped = None::<Instant>;
    // Run under tools/with-real-engines.sh: keys in memory only, never the owner's keyring.
    let mut studio = Studio::start(&Dirs::system()?, std::sync::Arc::new(anuvox_core::secrets::Memory::default()))?;
    let mut wish = Wish {
        film: film.into(),
        key: if anuvox_core::online::is_link(film) { anuvox_core::online::key(film) } else { media::identity(film.as_ref())? },
        target: target.clone(),
        track: 0,
        again: 0,
        origin: Default::default(),
        version: None,
        source: None,
        voices: None,
        captions: false,
        want: Want { position: start, ..Want::default() },
    };
    let began = Instant::now();
    studio.wish(Some(wish.clone()));
    // The film waits for five seconds in advance, as the player does.
    let (mut at, mut until, mut waits, mut waited, mut last, mut lines, mut spoken) = (start, start, true, 0.0, Instant::now(), 0, false);
    let mut first = None;
    let mut ran = 0.0;
    while ran < seconds && began.elapsed().as_secs_f64() < seconds * 4.0 {
        while let Some(n) = studio.news() {
            match n {
                News::Grown { dub, step, .. } => {
                    until = dub.ready_until(at).unwrap_or(at);
                    spoken = dub.lines.iter().any(|l| l.clip.is_some() && (at..until).contains(&l.start)) || until - at >= 30.0;
                    let now = dub.lines.iter().filter(|l| l.clip.is_some()).count();
                    if now > 0 && first.is_none() {
                        first = Some(began.elapsed().as_secs_f64());
                        println!("first dubbed line after {:.1} s", began.elapsed().as_secs_f64());
                    }
                    if now / 10 > lines / 10 {
                        println!("{:6.1} s: film at {at:.0}, ready until {until:.0}, {now} lines, {step:?}", began.elapsed().as_secs_f64());
                    }
                    lines = now;
                }
                News::Finished { .. } => {
                    println!("{:6.1} s: all done", began.elapsed().as_secs_f64());
                    until = f64::INFINITY;
                }
                News::Captions { .. } => {}
                News::Failed { reason, .. } => anyhow::bail!(reason),
            }
        }
        std::thread::sleep(Duration::from_millis(20));
        let passed = last.elapsed().as_secs_f64();
        last = Instant::now();
        if let Some((from, to)) = jump.filter(|(from, _)| at >= *from) {
            (at, until, jump, jumped) = (to, to, None, Some(Instant::now()));
            wish.want = Want { position: at, jumps: 1, ..wish.want };
            studio.wish(Some(wish.clone()));
            println!("{:6.1} s: film jumps from {from:.0} to {to:.0}", began.elapsed().as_secs_f64());
        }
        // As the player: on again when five seconds are there and the next words among them.
        if waits && until - at >= 5.0 && spoken || !waits && until - at < 0.25 {
            waits = !waits;
            println!("{:6.1} s: film at {at:.1} {}", began.elapsed().as_secs_f64(), if waits { "WAITS" } else { "runs" });
            if let Some(t) = jumped.take().filter(|_| !waits) {
                println!("         after the jump it waited {:.1} s", t.elapsed().as_secs_f64());
            }
        }
        if waits {
            waited += passed;
        } else {
            at += passed;
            ran += passed;
            wish.want.position = at;
            studio.wish(Some(wish.clone()));
        }
    }
    println!("film ran {ran:.0} s and waited {waited:.1} s");
    Ok(())
}
