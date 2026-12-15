//! SubRip export.

use crate::Line;

fn stamp(t: f64) -> String {
    let ms = (t.max(0.0) * 1000.0).round() as u64;
    format!("{:02}:{:02}:{:02},{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

pub fn write(lines: &[Line]) -> String {
    let mut out = String::new();
    for (i, l) in lines.iter().enumerate() {
        let text = l.text.lines().map(str::trim).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n");
        out += &format!("{}\n{} --> {}\n{}\n\n", i + 1, stamp(l.start), stamp(l.end), text);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_times_and_keeps_numbering() {
        let l = |id, start, end, t: &str| Line { id, start, end, text: t.into(), speaker: None };
        let s = write(&[l(7, 1.0, 2.9996, "মা, তুমি"), l(9, 3725.5, 3726.0, "a\n\nb")]);
        assert_eq!(s, "1\n00:00:01,000 --> 00:00:03,000\nমা, তুমি\n\n2\n01:02:05,500 --> 01:02:06,000\na\nb\n\n");
    }
}
