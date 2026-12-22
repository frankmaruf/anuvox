//! The small picture over the seek bar: what the film shows at the place under the pointer
//! (FR-PLAY-026). ffmpeg makes it from the nearest key picture, one at a time and only the
//! newest wish, so that sweeping over the bar costs little. Kept in memory while the film is
//! open, never on the disk.

use anuvox_core::media;
use anyhow::{Context, Result, ensure};
use slint::{Rgb8Pixel, SharedPixelBuffer};
use std::{
    collections::HashMap,
    path::Path,
    process::Stdio,
    sync::mpsc::{Receiver, Sender, channel},
};

pub type Small = SharedPixelBuffer<Rgb8Pixel>;

/// Largest size of a picture; it keeps the film's shape inside.
const SIZE: (u32, u32) = (288, 162);
/// Places on the bar that share a picture, and pictures kept: about 20 MB at most.
const PLACES: f64 = 150.0;

/// A place in a film: which film, and the number of the part of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub source: String,
    pub part: u32,
    pub seconds: f64,
}

impl Place {
    /// Parts are at least two seconds long: key pictures are rarely closer.
    pub fn new(source: &str, duration: f64, at: f64) -> Place {
        let step = (duration / PLACES).max(2.0);
        let part = (at.max(0.0) / step) as u32;
        // The middle of the part, but inside the film.
        let seconds = ((f64::from(part) + 0.5) * step).min((duration - 0.5).max(0.0));
        Place { source: source.into(), part, seconds }
    }
}

/// Starts the thread that makes pictures. `show` gets each one with its place; `None` when there
/// is none to be had.
pub fn start(show: impl Fn(Place, Option<Small>) + Send + 'static) -> Sender<Place> {
    let (send, wishes) = channel();
    let run = move || work(&wishes, show, make);
    if let Err(e) = std::thread::Builder::new().name("preview".into()).spawn(run) {
        tracing::warn!("no pictures over the seek bar: {e}");
    }
    send
}

fn work(wishes: &Receiver<Place>, show: impl Fn(Place, Option<Small>), make: impl Fn(&Place) -> Result<Small>) {
    let (mut film, mut known) = (String::new(), HashMap::<u32, Option<Small>>::new());
    while let Ok(first) = wishes.recv() {
        let wish = wishes.try_iter().last().unwrap_or(first);
        if wish.source != film {
            known.clear();
            film.clone_from(&wish.source);
        }
        let picture = known.entry(wish.part).or_insert_with(|| make(&wish).map_err(|e| tracing::debug!("no picture at {:.0} s: {e:#}", wish.seconds)).ok()).clone();
        show(wish, picture);
    }
}

fn make(p: &Place) -> Result<Small> {
    let mut c = anuvox_core::start::program("ffmpeg");
    c.args(["-nostdin", "-v", "error", "-threads", "2", "-skip_frame", "nokey", "-noaccurate_seek", "-ss", &format!("{:.2}", p.seconds), "-i"]);
    c.arg(media::input(Path::new(&p.source))).args(["-map", "0:v:0", "-frames:v", "1"]);
    // The key picture lies before the place asked for, and would be left out as too early.
    c.args(["-fps_mode", "passthrough"]);
    // Pixels that are not square are made so first.
    let (w, h) = SIZE;
    c.args(["-vf", &format!("scale=iw*sar:ih,scale={w}:{h}:force_original_aspect_ratio=decrease"), "-c:v", "png", "-f", "image2pipe", "pipe:1"]);
    let out = c.stdin(Stdio::null()).stderr(Stdio::null()).output().context("ffmpeg")?;
    ensure!(out.status.success() && !out.stdout.is_empty(), "ffmpeg made none");
    let i = image::load_from_memory_with_format(&out.stdout, image::ImageFormat::Png)?.into_rgb8();
    Ok(Small::clone_from_slice(i.as_raw(), i.width(), i.height()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, process::Command, rc::Rc};

    #[test]
    fn neighbours_share_a_picture_and_none_lies_outside_the_film() {
        let part = |duration, at| Place::new("a", duration, at).part;
        assert_eq!((part(6000.0, 0.0), part(6000.0, 39.0), part(6000.0, 41.0)), (0, 0, 1));
        assert_eq!((part(10.0, 1.9), part(10.0, 2.1)), (0, 1), "short films: two seconds");
        assert!(Place::new("a", 10.0, 10.0).seconds <= 9.5);
        assert_eq!(Place::new("a", 0.2, 0.1).seconds, 0.0);
    }

    #[test]
    fn only_the_newest_wish_counts_and_a_picture_is_made_once() {
        let place = |source: &str, part| Place { source: source.into(), part, seconds: 0.0 };
        let ask = |wishes: &[Place]| {
            let (made, shown) = (Rc::new(RefCell::new(vec![])), Rc::new(RefCell::new(vec![])));
            let (m, s) = (made.clone(), shown.clone());
            // Each wish after the last answer, except those sent together at the start.
            let (send, receive) = channel();
            wishes.iter().for_each(|w| send.send(w.clone()).unwrap());
            let (again, count) = (wishes[wishes.len() - 1].clone(), RefCell::new(2));
            let send = RefCell::new(Some(send));
            let show = move |p: Place, picture: Option<Small>| {
                s.borrow_mut().push((p.part, picture.is_some()));
                *count.borrow_mut() -= 1;
                if *count.borrow() > 0 { send.borrow().as_ref().unwrap().send(again.clone()).unwrap() } else { drop(send.take()) }
            };
            work(&receive, show, move |p| {
                m.borrow_mut().push(p.part);
                ensure!(p.source == "good", "broken");
                Ok(Small::new(1, 1))
            });
            (made.take(), shown.take())
        };
        assert_eq!(ask(&[place("good", 1), place("good", 2), place("good", 3)]), (vec![3], vec![(3, true), (3, true)]));
        assert_eq!(ask(&[place("broken", 1)]), (vec![1], vec![(1, false), (1, false)]), "no use in trying again");
    }

    #[test]
    fn makes_a_picture_in_the_shape_of_the_film() {
        let dir = tempfile::tempdir().unwrap();
        let film = |name: &str, size: &str, more: &[&str]| {
            let path = dir.path().join(name);
            let mut c = Command::new("ffmpeg");
            c.args(["-nostdin", "-v", "error", "-f", "lavfi", "-i", &format!("color=red:s={size}:r=5:d=20")]).args(more).arg(&path);
            assert!(c.status().unwrap().success());
            path.to_str().unwrap().to_string()
        };
        let size = |source: &str| make(&Place::new(source, 20.0, 12.0)).map(|p| (p.width(), p.height(), p.as_slice()[0]));
        let (w, h, red) = size(&film("wide.mkv", "640x360", &[])).unwrap();
        assert_eq!((w, h), SIZE);
        assert!(red.r > 200 && red.g < 60, "{red:?}");
        assert_eq!(size(&film("tall.mkv", "360x640", &[])).unwrap().1, SIZE.1);
        assert_eq!(size(&film("stretched.mkv", "360x360", &["-vf", "setsar=16/9"])).unwrap().0, SIZE.0);
        assert!(size("/no/such/film.mkv").is_err());
    }
}
