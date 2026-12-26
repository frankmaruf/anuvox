//! Keeps the window over all others, and puts the small player into a corner (FR-PLAY-031).
//!
//! On Windows, macOS and X11 a window may ask for that itself. Under Wayland it may not: only the
//! desktop can. KDE's window manager takes small scripts over the session bus, and one of them
//! does it there, for Anuvox's own window, found by its process. Elsewhere under Wayland the
//! user has to do it, in the window's own menu, and is told so.

use crate::App;
use anuvox_core::config::Corner;
use slint::{
    ComponentHandle,
    winit_030::{WinitWindowAccessor, winit},
};

/// Where the window goes, in the desktop's own units. Without: it stays where it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub width: f32,
    pub height: f32,
    /// `None` is the middle of the screen.
    pub corner: Option<Corner>,
}

/// Between the window and the edges of the screen.
const EDGE: i32 = 24;

/// `failed` is told, on the window's thread, when the desktop does not let it.
pub fn set(app: &App, on_top: bool, place: Option<Place>, failed: impl FnOnce(&App, String) + Send + 'static) {
    if crate::window::on_wayland(app) {
        #[cfg(target_os = "linux")]
        kwin::ask(app, on_top, place, failed);
        #[cfg(not(target_os = "linux"))]
        drop(failed);
        return;
    }
    let level = if on_top { winit::window::WindowLevel::AlwaysOnTop } else { winit::window::WindowLevel::Normal };
    app.window().with_winit_window(|w| {
        w.set_window_level(level);
        let (Some(p), Some(m)) = (place, w.current_monitor()) else { return };
        let (scale, at, size) = (w.scale_factor(), m.position(), m.size());
        let own = ((f64::from(p.width) * scale) as i32, (f64::from(p.height) * scale) as i32);
        let edge = (f64::from(EDGE) * scale) as i32;
        // A bar at the bottom of the screen is not known here: twice the edge there.
        let (x, y) = position(p.corner, (at.x, at.y, size.width as i32, size.height as i32 - 2 * edge), own, edge);
        w.set_outer_position(winit::dpi::PhysicalPosition::new(x, y));
    });
}

/// The place of a window of this size in an area (x, y, width, height).
fn position(corner: Option<Corner>, area: (i32, i32, i32, i32), own: (i32, i32), edge: i32) -> (i32, i32) {
    let (left, top) = (area.0 + edge, area.1 + edge);
    let (right, bottom) = (area.0 + area.2 - own.0 - edge, area.1 + area.3 - own.1 - edge);
    match corner {
        None => (area.0 + (area.2 - own.0) / 2, area.1 + (area.3 - own.1) / 2),
        Some(Corner::TopLeft) => (left, top),
        Some(Corner::TopRight) => (right, top),
        Some(Corner::BottomLeft) => (left, bottom),
        Some(Corner::BottomRight) => (right, bottom),
    }
}

#[cfg(target_os = "linux")]
mod kwin {
    use super::{App, ComponentHandle, EDGE, Place};
    use anuvox_core::config::Corner;
    use anyhow::{Context, Result};
    use std::{
        io::Write,
        sync::{LazyLock, mpsc},
        time::Duration,
    };

    type Job = Box<dyn FnOnce() + Send>;

    /// One wish after the other, in their order: the last one is what stays.
    static WISHES: LazyLock<mpsc::Sender<Job>> = LazyLock::new(|| {
        let (send, wishes) = mpsc::channel::<Job>();
        std::thread::spawn(move || wishes.into_iter().for_each(|w| w()));
        send
    });

    pub fn ask(app: &App, on_top: bool, place: Option<Place>, failed: impl FnOnce(&App, String) + Send + 'static) {
        // On a hidden screen the session bus belongs to the desktop the user is looking at. Its
        // own window manager is on another one, if it is named.
        let hidden = std::env::var("ANUVOX_KWIN_BUS").ok();
        if hidden.is_none() && std::env::var_os("ANUVOX_NO_MEDIA_KEYS").is_some() {
            return;
        }
        let weak = app.as_weak();
        let text = script(std::process::id(), on_top, place);
        let wish = move || {
            if let Err(e) = run(hidden.as_deref(), &text) {
                tracing::info!("the window manager does not take scripts: {e:#}");
                let why = "This desktop does not let a program keep itself on top. Right click on the window's title bar offers it";
                weak.upgrade_in_event_loop(move |app| failed(&app, why.into())).ok();
            }
        };
        WISHES.send(Box::new(wish)).ok();
    }

    /// What KWin is to do. It knows windows by their process, so no other is ever touched.
    pub fn script(process: u32, on_top: bool, place: Option<Place>) -> String {
        let place = place.map_or(String::new(), |p| {
            let (w, h) = (p.width.round() as i32, p.height.round() as i32);
            let (x, y) = match p.corner {
                None => ("a.x + (a.width - w) / 2", "a.y + (a.height - h) / 2"),
                Some(Corner::TopLeft) => ("a.x + e", "a.y + e"),
                Some(Corner::TopRight) => ("a.x + a.width - w - e", "a.y + e"),
                Some(Corner::BottomLeft) => ("a.x + e", "a.y + a.height - h - e"),
                Some(Corner::BottomRight) => ("a.x + a.width - w - e", "a.y + a.height - h - e"),
            };
            format!(
                "const a = workspace.clientArea(KWin.PlacementArea, o); const e = {EDGE};\n\
                 const f = o.frameGeometry; const c = o.clientGeometry || f;\n\
                 const w = Math.min({w} + f.width - c.width, a.width); const h = Math.min({h} + f.height - c.height, a.height);\n\
                 o.frameGeometry = {{ x: Math.round({x}), y: Math.round({y}), width: w, height: h }};\n"
            )
        });
        // The size is that of the picture; a title bar comes on top of it.
        // Plasma 5 has another name for the list.
        format!(
            "const all = workspace.windowList ? workspace.windowList() : workspace.clientList();\n\
             for (const o of all) {{ if (o.pid === {process} && o.normalWindow) {{\no.keepAbove = {on_top};\n{place}}} }}\n"
        )
    }

    fn run(bus: Option<&str>, text: &str) -> Result<()> {
        let builder = match bus {
            Some(address) => zbus::blocking::connection::Builder::address(address)?,
            None => zbus::blocking::connection::Builder::session()?,
        };
        let bus = builder.method_timeout(Duration::from_secs(3)).build()?;
        let mut file = tempfile::Builder::new().prefix("anuvox-").suffix(".js").tempfile()?;
        file.write_all(text.as_bytes())?;
        let path = file.path().to_str().context("no name for the script")?;
        let name = format!("anuvox-{}-{}", std::process::id(), path.len() + text.len());
        let (kwin, of) = ("org.kde.KWin", "org.kde.kwin.Scripting");
        // One of an earlier time that was not taken away.
        bus.call_method(Some(kwin), "/Scripting", Some(of), "unloadScript", &(&name,))?;
        let id: i32 = bus.call_method(Some(kwin), "/Scripting", Some(of), "loadScript", &(path, &name))?.body().deserialize()?;
        anyhow::ensure!(id >= 0, "the script was not taken");
        let ran = bus.call_method(Some(kwin), format!("/Scripting/Script{id}").as_str(), Some("org.kde.kwin.Script"), "run", &());
        bus.call_method(Some(kwin), "/Scripting", Some(of), "unloadScript", &(&name,)).ok();
        ran?;
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_script_names_this_process_only() {
            let s = script(4711, true, Some(Place { width: 480.0, height: 270.0, corner: Some(Corner::BottomRight) }));
            assert!(s.contains("o.pid === 4711") && s.contains("o.keepAbove = true") && s.contains("Math.min(480 + f.width - c.width, a.width)"), "{s}");
            assert!(!script(1, false, None).contains("frameGeometry"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_keep_their_distance() {
        let at = |c| position(c, (100, 0, 1000, 800), (200, 100), 10);
        assert_eq!(at(Some(Corner::TopLeft)), (110, 10));
        assert_eq!(at(Some(Corner::BottomRight)), (890, 690));
        assert_eq!(at(None), (500, 350));
    }
}
