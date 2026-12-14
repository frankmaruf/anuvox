"""Per-line round-trip intelligibility proxy: each synthesized line -> whisper -> CER vs its input text.
Avoids the truncation seen when whole concatenated files are transcribed."""
import glob, json, os, re, subprocess, sys, tempfile
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from asr_bench import norm, edit_distance
tts_dir, sentences, model = sys.argv[1:4]
S = json.load(open(sentences, encoding="utf-8"))
groups = {}
for p in glob.glob(f"{tts_dir}/*/*-[0-9]*.wav"):
    m = re.match(r"(.+)-(\d+)\.wav$", os.path.basename(p))
    groups.setdefault((os.path.basename(os.path.dirname(p)), m[1]), []).append((int(m[2]), p))
out = []
for (lang, name), items in sorted(groups.items()):
    edits = chars = empty = 0
    worst = 0.0
    for i, p in sorted(items):
        ref = S[lang][i - 1]
        with tempfile.TemporaryDirectory() as d:
            wav = os.path.join(d, "a.wav")
            subprocess.run(["ffmpeg", "-nostdin", "-loglevel", "error", "-y", "-i", p, "-ac", "1", "-ar", "16000", wav], check=True)
            subprocess.run(["whisper-cli", "-m", model, "-f", wav, "-l", lang, "-np", "-otxt", "-of", os.path.join(d, "o")], check=True, capture_output=True)
            hyp = open(os.path.join(d, "o.txt"), "rb").read().decode("utf-8", "replace")
        r, h = list(norm(ref).replace(" ", "")), list(norm(hyp).replace(" ", ""))
        e = edit_distance(r, h)
        edits += e; chars += len(r); empty += len(h) < 0.3 * len(r); worst = max(worst, e / max(1, len(r)))
    rec = {"lang": lang, "voice": name, "lines": len(items), "cer": round(edits / max(1, chars), 3), "worst_line_cer": round(worst, 3), "near_empty_lines": empty}
    out.append(rec)
    print(f"{lang} cer={rec['cer']:6.1%} worst_line={worst:6.1%} near_empty={empty}  {name}", flush=True)
json.dump(out, open(os.path.join(tts_dir, "roundtrip_lines.json"), "w"), indent=1)
