"""Write ~/anuvox-m0-review/tts/README.md: the owner's listening guide with a rating table.
usage: python3 -I listen_readme.py <tts_dir> <sentences.json>"""
import json, os, sys

H, sentences = sys.argv[1], sys.argv[2]
S = json.load(open(sentences, encoding="utf-8"))
files = sorted(os.listdir(f"{H}/listen"))
rt = {(r["lang"], r["voice"]): r["cer"] for r in json.load(open(f"{H}/roundtrip_lines.json"))} if os.path.exists(f"{H}/roundtrip_lines.json") else {}
desc = [
    ("tight80", "OmniVoice on the GPU, each line squeezed to 80% of its natural length (what fitting a too-long line sounds like)"),
    ("omnivoicecpp", "OmniVoice C++ port on the GPU (Vulkan): the practical way to run OmniVoice"),
    ("omnivoice-", "OmniVoice (PyTorch, CPU): same model, too slow on CPU; for comparison only"),
    ("espeak", "espeak-ng: robotic baseline"),
    ("piper", "Piper: very fast, runs anywhere"),
    ("mms", "Meta MMS-TTS: fast, non-commercial licence (fine for personal use)"),
    ("kokoro", "Kokoro v1.0: fast, Hindi and English only"),
]
def label(f):
    return next((v for k, v in desc if k in f), "")
def cer(f):
    lang, name = f.split("-", 1)
    c = rt.get((lang, name.removesuffix(".wav")))
    return f"{c:.0%}" if c is not None else ""
out = ["# Anuvox M0: voice listening set", "",
       "Each file in `listen/` speaks the same 8 lines from the Japanese film, with 0.6 s gaps. Bengali and Hindi lines are Claude's translations; English lines are the video's own subtitles.", "",
       "**How to judge:** for each language, rate each voice 1 to 5 for *natural* (does it sound like a person?) and *clear* (could you follow it without looking?). Note mispronunciations. **The best Bengali voice is the most important answer of M0.**", "",
       "`f-young` = designed as a young adult woman, `m-middle` = a middle-aged man (OmniVoice designs voices from a description, no recording needed).", "",
       "The *Whisper check* column is a machine hint only: Whisper transcribed each line back and this is its character error rate (lower = clearer to a machine). For Bengali it is unreliable, because Whisper's own Bengali is weak. Your ear decides.", ""]
for lang, name in (("bn", "Bengali"), ("hi", "Hindi"), ("en", "English")):
    out += [f"## {name}", "", "Lines:", ""] + [f"{i}. {t}" for i, t in enumerate(S[lang], 1)]
    out += ["", "| File | Engine | Whisper check | Natural (1-5) | Clear (1-5) | Notes |", "| --- | --- | --- | --- | --- | --- |"]
    out += [f"| `listen/{f}` | {label(f)} | {cer(f)} | | | |" for f in files if f.startswith(lang + "-")]
    out.append("")
out += ["## Extra files", "",
        "- `bn/omnivoicecpp-vulkan0-srt-timeline.wav` (and `hi/…`): all 8 lines placed on a timeline at their original positions, the way a dub track is built (OmniVoice GPU, `--srt` mode, 32 steps). `…-srt-timeline-steps16.wav` is the same at 16 steps, which is twice as fast. Can you hear a difference?",
        "- `bn/omnivoicecpp-steps32-sample.wav` and `bn/omnivoicecpp-steps16-sample.wav`: one line at 32 and 16 steps.", "",
        "Not in this set yet: Indic Parler-TTS and IndicF5 (AI4Bharat). They need a Hugging Face login and accepting their terms first."]
open(f"{H}/README.md", "w", encoding="utf-8").write("\n".join(out) + "\n")
print(len(files), "files listed")
