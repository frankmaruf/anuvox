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

fn time(t: &str) -> Option<f64> {
    let (hms, ms) = t.trim().split_once([',', '.'])?;
    let mut parts = hms.split(':').map(|p| p.trim().parse::<f64>().ok());
    let (h, m, s) = (parts.next()??, parts.next()??, parts.next()??);
    Some(h * 3600.0 + m * 60.0 + s + ms.trim().parse::<f64>().ok()? / 10f64.powi(ms.trim().len() as i32))
}

/// Reads SubRip: start, end and text of each subtitle.
pub fn read(text: &str) -> Vec<(f64, f64, String)> {
    let text = text.replace("\r\n", "\n");
    let mut out = Vec::new();
    for block in text.split("\n\n") {
        let mut lines = block.lines().skip_while(|l| !l.contains("-->"));
        let Some((a, b)) = lines.next().and_then(|l| l.split_once("-->")) else { continue };
        let Some((start, end)) = time(a).zip(time(b.split_whitespace().next().unwrap_or_default())) else { continue };
        out.push((start, end, lines.collect::<Vec<_>>().join("\n")));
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
        assert_eq!(read(&s), [(1.0, 3.0, "মা, তুমি".into()), (3725.5, 3726.0, "a\nb".into())]);
    }
}
