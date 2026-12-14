"""Round-trip intelligibility proxy: TTS audio -> whisper -> CER against the input text."""
import json, os, subprocess, sys, tempfile
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from asr_bench import norm, edit_distance
listen, sentences, model = sys.argv[1:4]
S = json.load(open(sentences, encoding="utf-8"))
rows = []
for f in sorted(os.listdir(listen)):
    lang = f.split("-")[0]
    ref = "".join(S[lang]) if lang != "en" else " ".join(S[lang])
    with tempfile.TemporaryDirectory() as d:
        wav = os.path.join(d, "a.wav")
        subprocess.run(["ffmpeg", "-nostdin", "-loglevel", "error", "-y", "-i", os.path.join(listen, f), "-ac", "1", "-ar", "16000", wav], check=True)
        subprocess.run(["whisper-cli", "-m", model, "-f", wav, "-l", lang, "-np", "-oj", "-of", os.path.join(d, "o")], check=True, capture_output=True)
        hyp = " ".join(s["text"] for s in json.loads(open(os.path.join(d, "o.json"), "rb").read().decode("utf-8", "replace"))["transcription"])
    r, h = list(norm(ref).replace(" ", "")), list(norm(hyp).replace(" ", ""))
    cer = edit_distance(r, h) / max(1, len(r))
    rows.append((lang, f, cer))
    print(f"{lang} {cer:6.1%}  {f}", flush=True)
