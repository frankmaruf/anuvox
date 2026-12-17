//! What is said in a film, as a file for people and other programs (FR-TS-003).

use crate::{Line, prepare::DubLine, srt};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Srt,
    Vtt,
    Text,
    Markdown,
}

impl Format {
    /// By the ending of a file name.
    pub fn of(ending: &str) -> Option<Format> {
        Some(match ending.to_ascii_lowercase().as_str() {
            "srt" => Format::Srt,
            "vtt" => Format::Vtt,
            "txt" => Format::Text,
            "md" => Format::Markdown,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    Original,
    Translation,
    Both,
}

fn clock(t: f64) -> String {
    let t = t.max(0.0) as u64;
    if t >= 3600 { format!("{}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60) } else { format!("{}:{:02}", t / 60, t % 60) }
}

/// The translation stands first, because that is what the reader wants. A line without one
/// keeps its original rather than leaving a hole.
pub fn write(title: &str, lines: &[DubLine], what: What, format: Format) -> String {
    let texts = |l: &DubLine| -> Vec<String> {
        let one_line = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
        let (original, translation) = (one_line(&l.line.text), one_line(&l.translation));
        match what {
            What::Original => vec![original],
            _ if translation.is_empty() => vec![original],
            What::Translation => vec![translation],
            What::Both => vec![translation, original],
        }
    };
    let timed = || lines.iter().map(|l| Line { text: texts(l).join("\n"), ..l.line.clone() }).collect::<Vec<_>>();
    match format {
        Format::Srt => srt::write(&timed()),
        Format::Vtt => {
            // The same, with a head, points in the times, and nothing that could be taken for markup.
            let safe: Vec<Line> = timed().into_iter().map(|l| Line { text: l.text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;"), ..l }).collect();
            let body: Vec<String> = srt::write(&safe).lines().map(|l| if l.contains(" --> ") { l.replace(',', ".") } else { l.into() }).collect();
            format!("WEBVTT\n\n{}\n", body.join("\n"))
        }
        Format::Text => lines.iter().map(|l| format!("{}  {}\n", clock(l.line.start), texts(l).join("\n    "))).collect(),
        Format::Markdown => {
            let row = |l: &DubLine| {
                let mut t = texts(l).into_iter();
                let first = t.next().unwrap_or_default();
                let second = t.next().map(|s| format!("  \n  *{s}*")).unwrap_or_default();
                format!("- **{}** {first}{second}\n", clock(l.line.start))
            };
            format!("# {title}\n\n{}", lines.iter().map(row).collect::<String>())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(start: f64, text: &str, translation: &str) -> DubLine {
        DubLine { line: Line { id: 1, start, end: start + 1.5, text: text.into(), speaker: None }, translation: translation.into(), clip: None, start, seconds: 0.0, rate: 1.0 }
    }

    #[test]
    fn writes_every_format_with_either_text_or_both() {
        let lines = [line(1.0, "はい", "হ্যাঁ"), line(3725.5, "a < b", "")];
        let w = |what, format| write("Film", &lines, what, format);
        assert_eq!(w(What::Translation, Format::Srt), "1\n00:00:01,000 --> 00:00:02,500\nহ্যাঁ\n\n2\n01:02:05,500 --> 01:02:07,000\na < b\n\n");
        assert_eq!(w(What::Both, Format::Vtt), "WEBVTT\n\n1\n00:00:01.000 --> 00:00:02.500\nহ্যাঁ\nはい\n\n2\n01:02:05.500 --> 01:02:07.000\na &lt; b\n\n");
        assert_eq!(w(What::Both, Format::Text), "0:01  হ্যাঁ\n    はい\n1:02:05  a < b\n");
        assert_eq!(w(What::Both, Format::Markdown), "# Film\n\n- **0:01** হ্যাঁ  \n  *はい*\n- **1:02:05** a < b\n");
        assert_eq!(w(What::Original, Format::Text), "0:01  はい\n1:02:05  a < b\n");
        assert_eq!((Format::of("VTT"), Format::of("doc")), (Some(Format::Vtt), None));
    }
}
