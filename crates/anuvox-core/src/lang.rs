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

/// A sentence to try a voice with.
pub fn sample(code: &str) -> &'static str {
    match code {
        "bn" => "নমস্কার! আপনার ছবিতে আমার গলা এমনই শোনাবে।",
        "hi" => "नमस्ते! आपकी फ़िल्मों में मेरी आवाज़ ऐसी ही सुनाई देगी।",
        _ => "Hello! This is how I will sound in your films.",
    }
}

pub fn target(code: &str) -> Result<Lang> {
    match TARGETS.iter().find(|l| l.code == code) {
        Some(l) => Ok(*l),
        None => {
            let known: Vec<_> = TARGETS.iter().map(|l| format!("{} ({})", l.code, l.name)).collect();
            bail!("cannot dub into '{code}'. Available: {}", known.join(", "))
        }
    }
}

/// Languages films come in, with all their codes of two and three letters, best known first.
const KNOWN: &[(&str, &str)] = &[
    ("bn ben", "Bengali"),
    ("hi hin", "Hindi"),
    ("en eng", "English"),
    ("ja jpn", "Japanese"),
    ("ko kor", "Korean"),
    ("zh zho chi cmn yue", "Chinese"),
    ("ta tam", "Tamil"),
    ("te tel", "Telugu"),
    ("ml mal", "Malayalam"),
    ("kn kan", "Kannada"),
    ("mr mar", "Marathi"),
    ("pa pan", "Punjabi"),
    ("gu guj", "Gujarati"),
    ("ur urd", "Urdu"),
    ("ne nep", "Nepali"),
    ("si sin", "Sinhala"),
    ("es spa", "Spanish"),
    ("fr fra fre", "French"),
    ("de deu ger", "German"),
    ("it ita", "Italian"),
    ("pt por", "Portuguese"),
    ("ru rus", "Russian"),
    ("uk ukr", "Ukrainian"),
    ("pl pol", "Polish"),
    ("nl nld dut", "Dutch"),
    ("sv swe", "Swedish"),
    ("no nor nob nno", "Norwegian"),
    ("da dan", "Danish"),
    ("fi fin", "Finnish"),
    ("is isl ice", "Icelandic"),
    ("cs ces cze", "Czech"),
    ("sk slk slo", "Slovak"),
    ("hu hun", "Hungarian"),
    ("ro ron rum", "Romanian"),
    ("bg bul", "Bulgarian"),
    ("sr srp", "Serbian"),
    ("hr hrv", "Croatian"),
    ("sl slv", "Slovenian"),
    ("el ell gre", "Greek"),
    ("tr tur", "Turkish"),
    ("ar ara", "Arabic"),
    ("fa fas per", "Persian"),
    ("he heb", "Hebrew"),
    ("th tha", "Thai"),
    ("vi vie", "Vietnamese"),
    ("id ind", "Indonesian"),
    ("ms msa may", "Malay"),
    ("tl tgl fil", "Filipino"),
    ("la lat", "Latin"),
    ("ca cat", "Catalan"),
];

fn family(code: &str) -> Option<&'static (&'static str, &'static str)> {
    let code = code.split(['-', '_']).next().unwrap_or_default().to_ascii_lowercase();
    KNOWN.iter().find(|(codes, _)| codes.split(' ').any(|c| c == code))
}

/// The name of a language by any of its codes, as files use them: "ja", "jpn", "pt-BR".
pub fn name(code: &str) -> Option<&'static str> {
    family(code).map(|(_, name)| *name)
}

/// The two-letter code of a language named by any of its codes or by its English name, as
/// file names and track titles do: "en", "eng", "English".
pub fn code(word: &str) -> Option<&'static str> {
    let first = |codes: &'static str| codes.split(' ').next().unwrap_or(codes);
    family(word).or_else(|| KNOWN.iter().find(|(_, name)| name.eq_ignore_ascii_case(word.trim()))).map(|(codes, _)| first(codes))
}

/// Whether two codes mean the same language.
pub fn same(a: &str, b: &str) -> bool {
    a == b || family(a).is_some_and(|x| Some(x) == family(b))
}

/// Two-letter code and name of every known language.
pub fn all() -> impl Iterator<Item = (&'static str, &'static str)> {
    KNOWN.iter().map(|(codes, name)| (codes.split(' ').next().unwrap_or(codes), *name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_languages_by_all_their_codes() {
        assert_eq!((name("ja"), name("jpn"), name("pt-BR"), name("ger"), name("und")), (Some("Japanese"), Some("Japanese"), Some("Portuguese"), Some("German"), None));
        assert!(same("de", "ger") && same("xx", "xx") && !same("ja", "ko") && !same("xx", "yy"));
        assert_eq!((code("eng"), code("English"), code("pt-BR"), code("sdh")), (Some("en"), Some("en"), Some("pt"), None));
        assert!(TARGETS.iter().all(|t| all().any(|(code, name)| code == t.code && name == t.name)));
    }
}
