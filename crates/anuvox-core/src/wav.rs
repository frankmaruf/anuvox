//! Minimal 16-bit PCM WAV files: enough for clips and recognizer windows.

use crate::engine::Audio;
use anyhow::{Context, Result, bail};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
};

pub fn encode(audio: &Audio) -> Vec<u8> {
    let data = audio.samples.len() as u32 * 2;
    let mut b = Vec::with_capacity(44 + data as usize);
    b.extend(b"RIFF");
    b.extend((36 + data).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(audio.rate.to_le_bytes());
    b.extend((audio.rate * 2).to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend(b"data");
    b.extend(data.to_le_bytes());
    for s in &audio.samples {
        b.extend(((s.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
    }
    b
}

/// Writes through a temporary file, so a crash never leaves half a clip behind.
pub fn write(path: &Path, audio: &Audio) -> Result<()> {
    let dir = path.parent().context("clip path has no directory")?;
    std::fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(&encode(audio))?;
    tmp.persist(path)?;
    Ok(())
}

fn from_pcm(data: &[u8]) -> Vec<f32> {
    data.as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0).collect()
}

/// Finds the format and data of a mono 16-bit PCM file: (rate, data offset, data length).
fn parse(head: &[u8], file_len: u64) -> Result<(u32, u64, u64)> {
    if head.len() < 12 || &head[..4] != b"RIFF" || &head[8..12] != b"WAVE" {
        bail!("not a WAV file");
    }
    let (mut pos, mut rate) = (12usize, None);
    while pos + 8 <= head.len() {
        let size = u32::from_le_bytes(head[pos + 4..pos + 8].try_into()?) as u64;
        let body = pos + 8;
        match &head[pos..pos + 4] {
            b"fmt " if body + 16 <= head.len() => {
                let u16at = |o: usize| u16::from_le_bytes([head[body + o], head[body + o + 1]]);
                if (u16at(2), u16at(14)) != (1, 16) {
                    bail!("expected mono 16-bit audio, got {} channels, {} bits", u16at(2), u16at(14));
                }
                rate = Some(u32::from_le_bytes(head[body + 4..body + 8].try_into()?));
            }
            // Streamed files carry a placeholder size; the real end is the end of the file.
            b"data" => return Ok((rate.context("WAV without format")?, body as u64, size.min(file_len - body as u64))),
            _ => {}
        }
        pos = body + size as usize + (size as usize & 1);
    }
    bail!("WAV without audio data")
}

pub fn decode(bytes: &[u8]) -> Result<Audio> {
    let (rate, at, len) = parse(&bytes[..bytes.len().min(4096)], bytes.len() as u64)?;
    let data = &bytes[at as usize..(at + len) as usize];
    Ok(Audio { rate, samples: from_pcm(data) })
}

pub fn read(path: &Path) -> Result<Audio> {
    decode(&std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?)
}

/// Reads only `start..end` seconds of a file, so a whole film never sits in memory.
pub fn read_part(path: &Path, start: f64, end: f64) -> Result<Audio> {
    let mut f = File::open(path)?;
    let total = f.metadata()?.len();
    let mut head = vec![0; total.min(4096) as usize];
    f.read_exact(&mut head)?;
    let (rate, at, len) = parse(&head, total)?;
    let a = ((start.max(0.0) * rate as f64) as u64 * 2).min(len);
    let b = ((end.max(0.0) * rate as f64) as u64 * 2).clamp(a, len);
    f.seek(SeekFrom::Start(at + a))?;
    let mut data = vec![0; (b - a) as usize];
    f.read_exact(&mut data)?;
    Ok(Audio { rate, samples: from_pcm(&data) })
}

/// Removes silence, breaths and clicks around speech, so a clip's first sample is its onset.
pub fn trim(audio: &Audio) -> Audio {
    let w = (audio.rate as usize / 50).max(1);
    let rms: Vec<f32> = audio.samples.chunks(w).map(|c| (c.iter().map(|s| s * s).sum::<f32>() / c.len() as f32).sqrt()).collect();
    let peak = rms.iter().copied().fold(0.0, f32::max);
    let loud = |level: f32| move |r: &f32| *r > level * peak && *r > 1e-4;
    let (Some(a), Some(b)) = (rms.iter().position(loud(0.1)), rms.iter().rposition(loud(0.02))) else {
        return Audio { rate: audio.rate, samples: vec![] };
    };
    // Keep 20 ms before the onset for soft consonants, and 60 ms of decay.
    let (a, b) = (a.saturating_sub(1) * w, ((b + 4) * w).min(audio.samples.len()));
    let mut samples = audio.samples[a..b].to_vec();
    let fade = (audio.rate as usize / 200).min(samples.len() / 2);
    let n = samples.len();
    for i in 0..fade {
        let g = i as f32 / fade as f32;
        samples[i] *= g;
        samples[n - 1 - i] *= g;
    }
    Audio { rate: audio.rate, samples }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, lead: f64, len: f64, tail: f64) -> Audio {
        let n = |s: f64| (s * rate as f64) as usize;
        let mut samples = vec![0.0; n(lead)];
        samples.extend((0..n(len)).map(|i| (i as f32 * 0.2).sin() * 0.5));
        samples.extend(vec![0.0; n(tail)]);
        Audio { rate, samples }
    }

    #[test]
    fn round_trip_and_partial_read() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("sub/a.wav");
        let a = tone(16000, 0.5, 1.0, 0.5);
        write(&p, &a).unwrap();
        let b = read(&p).unwrap();
        assert_eq!((b.rate, b.samples.len()), (16000, a.samples.len()));
        assert!(a.samples.iter().zip(&b.samples).all(|(x, y)| (x - y).abs() < 1e-3));
        assert_eq!(read_part(&p, 0.5, 1.0).unwrap().samples[..], b.samples[8000..16000]);
        assert_eq!(read_part(&p, 1.5, 99.0).unwrap().samples.len(), 8000, "reading past the end is safe");
    }

    #[test]
    fn placeholder_length_of_streamed_files_is_ignored() {
        let mut b = encode(&tone(24000, 0.0, 0.1, 0.0));
        b[40..44].copy_from_slice(&0x7fff_ffffu32.to_le_bytes());
        assert_eq!(decode(&b).unwrap().samples.len(), 2400);
        assert!(decode(b"nonsense").is_err());
    }

    #[test]
    fn trim_puts_the_onset_at_the_start() {
        let t = trim(&tone(24000, 0.8, 1.0, 0.7));
        assert!((t.seconds() - 1.08).abs() < 0.05, "{}", t.seconds());
        let click = {
            let mut a = tone(24000, 0.8, 1.0, 0.0);
            a.samples[2400] = 0.05;
            a
        };
        assert!((trim(&click).seconds() - 1.02).abs() < 0.05, "a quiet click is not the onset");
        assert!(trim(&Audio { rate: 24000, samples: vec![0.0; 100] }).samples.is_empty());
    }
}
