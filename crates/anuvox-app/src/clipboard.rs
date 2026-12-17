//! Puts pictures into the clipboard. Slint's own clipboard knows only text.

use anyhow::{Context, Result};
use arboard::{Clipboard, ImageData};
use std::sync::mpsc::{Receiver, Sender, channel};

/// Packing a large picture takes a while, so it happens on a thread of its own. Whoever pastes
/// asks that thread for the picture, which is why it stays.
pub fn start(failed: impl Fn(String) + Send + 'static) -> Sender<Vec<u8>> {
    let (send, pictures): (_, Receiver<Vec<u8>>) = channel();
    std::thread::spawn(move || {
        let mut clipboard = None;
        for png in pictures {
            if let Err(e) = copy(&mut clipboard, &png) {
                failed(format!("the picture could not be copied: {e:#}"));
            }
        }
    });
    send
}

fn copy(clipboard: &mut Option<Clipboard>, png: &[u8]) -> Result<()> {
    let picture = image::load_from_memory_with_format(png, image::ImageFormat::Png).context("the picture cannot be read")?.into_rgba8();
    if clipboard.is_none() {
        *clipboard = Some(Clipboard::new().context("there is no clipboard here")?);
    }
    let (width, height) = (picture.width() as usize, picture.height() as usize);
    let data = ImageData { width, height, bytes: picture.into_raw().into() };
    clipboard.as_mut().context("clipboard")?.set_image(data).context("the clipboard refused it")
}
