//! The transcript beside the film: what is said, in both languages. Its lines come from the dub
//! itself, at every change, and stay here on the window's thread.

use crate::{
    App, Said, Script, view,
    window::{fill, state, tell},
};
use anuvox_core::{
    prepare::Dub,
    script::{self, Format, What},
};
use slint::{ComponentHandle, Model};
use std::{cell::RefCell, path::PathBuf, sync::Arc};

#[derive(Default)]
struct Shown {
    dub: Option<Arc<Dub>>,
    /// The lines that fit the search, by their place in the dub.
    lines: Vec<usize>,
}

thread_local! {
    static SHOWN: RefCell<Shown> = RefCell::default();
}

fn said(l: &anuvox_core::prepare::DubLine) -> Said {
    let (time, original) = (view::clock(l.line.start).into(), l.line.text.as_str().into());
    // Subtitles in the language of the dub are spoken as written: once is enough.
    if l.translation.is_empty() || l.translation == l.line.text {
        Said { time, first: original, second: "".into() }
    } else {
        Said { time, first: l.translation.as_str().into(), second: original }
    }
}

/// Whether all words are in the line, in whichever language.
fn fits(l: &anuvox_core::prepare::DubLine, words: &str) -> bool {
    let text = format!("{} {}", l.translation, l.line.text).to_lowercase();
    words.to_lowercase().split_whitespace().all(|w| text.contains(w))
}

/// The lines of the film as the assistant reads them: what is said, and its translation.
pub fn film_lines() -> Vec<anuvox_llm::chat::FilmLine> {
    SHOWN.with_borrow(|s| {
        let Some(dub) = &s.dub else { return vec![] };
        dub.lines
            .iter()
            .map(|l| anuvox_llm::chat::FilmLine {
                start: l.line.start,
                end: l.line.end,
                said: l.line.text.clone(),
                translated: (!l.translation.is_empty() && l.translation != l.line.text).then(|| l.translation.clone()),
            })
            .collect()
    })
}

pub fn show(app: &App, dub: Option<Arc<Dub>>) {
    SHOWN.with_borrow_mut(|s| s.dub = dub);
    find(app);
}

pub fn find(app: &App) {
    let g = app.global::<Script>();
    let words = g.get_search();
    let (rows, any) = SHOWN.with_borrow_mut(|s| {
        let Some(dub) = s.dub.clone() else {
            s.lines.clear();
            return (vec![], false);
        };
        s.lines = (0..dub.lines.len()).filter(|i| fits(&dub.lines[*i], &words)).collect();
        (s.lines.iter().map(|i| said(&dub.lines[*i])).collect::<Vec<_>>(), !dub.lines.is_empty())
    });
    if !any && !words.is_empty() {
        g.set_search("".into()); // another film
    }
    g.set_any(any);
    g.set_now(-1); // the old place means nothing in the new list
    fill(&g.get_rows(), rows, |m| g.set_rows(m));
    follow(app, state().position);
}

/// The last row that has begun at this time.
pub fn follow(app: &App, position: f64) {
    let now = SHOWN.with_borrow(|s| {
        let Some(dub) = &s.dub else { return -1 };
        s.lines.partition_point(|i| dub.lines[*i].line.start <= position + 0.05) as i32 - 1
    });
    let g = app.global::<Script>();
    if g.get_now() != now {
        g.set_now(now.min(g.get_rows().row_count() as i32 - 1));
    }
}

/// Where a row begins in the film.
pub fn place(row: usize) -> Option<f64> {
    SHOWN.with_borrow(|s| s.dub.as_ref()?.lines.get(*s.lines.get(row)?).map(|l| l.line.start))
}

pub fn save(app: &App, what: &str) {
    let Some(dub) = SHOWN.with_borrow(|s| s.dub.clone()) else { return };
    let (what, language) = match what {
        "original" => (What::Original, dub.source.clone()),
        "both" => (What::Both, format!("{}-{}", dub.target, dub.source)),
        _ => (What::Translation, dub.target.clone()),
    };
    let s = state();
    // Beside the film, when it is a file.
    let folder = s.queue.iter().find(|e| Some(e.id) == s.current).and_then(|e| PathBuf::from(&e.source).parent().map(PathBuf::from)).filter(|f| f.is_dir());
    let mut dialog = rfd::AsyncFileDialog::new().set_parent(&app.window().window_handle()).set_title("Save the words").set_file_name(format!("{}.anuvox.{language}.srt", s.title));
    for (name, ending) in [("Subtitles (SRT)", "srt"), ("Subtitles for the web (VTT)", "vtt"), ("Plain text", "txt"), ("Markdown", "md")] {
        dialog = dialog.add_filter(name, &[ending]);
    }
    if let Some(f) = folder {
        dialog = dialog.set_directory(f);
    }
    let weak = app.as_weak();
    let opened = slint::spawn_local(async move {
        let Some(file) = dialog.save_file().await else { return };
        let mut path = file.path().to_path_buf();
        let format = path.extension().and_then(|e| Format::of(&e.to_string_lossy()));
        if format.is_none() {
            path.as_mut_os_string().push(".srt");
        }
        let text = script::write(&s.title, &dub.lines, what, format.unwrap_or(Format::Srt));
        let said = match std::fs::write(&path, text) {
            Ok(()) => format!("Saved {}", path.display()),
            Err(e) => format!("{}: {e}", path.display()),
        };
        weak.upgrade().into_iter().for_each(|app| tell(&app, &said));
    });
    if let Err(e) = opened {
        tracing::error!("no file dialog: {e}");
    }
}
