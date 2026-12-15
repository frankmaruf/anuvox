//! Languages, as data so that more can be added without touching the pipeline.

use anyhow::{Result, bail};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lang {
    /// ISO 639-1 code, used by engines and on the command line.
    pub code: &'static str,
    /// ISO 639-2 code, used for track metadata.
    pub iso3: &'static str,
    pub name: &'static str,
}

/// Languages that can be dubbed into.
pub const TARGETS: &[Lang] =
    &[Lang { code: "en", iso3: "eng", name: "English" }, Lang { code: "hi", iso3: "hin", name: "Hindi" }, Lang { code: "bn", iso3: "ben", name: "Bengali" }];

pub fn target(code: &str) -> Result<Lang> {
    match TARGETS.iter().find(|l| l.code == code) {
        Some(l) => Ok(*l),
        None => {
            let known: Vec<_> = TARGETS.iter().map(|l| format!("{} ({})", l.code, l.name)).collect();
            bail!("cannot dub into '{code}'. Available: {}", known.join(", "))
        }
    }
}
