"""FR-PIPE-005 review table: human English subs vs whisper -tr (medium, turbo) vs turbo ASR + Claude."""
import json, os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from vtt import parse
en_vtt, d, out, start = sys.argv[1], sys.argv[2], sys.argv[3], float(sys.argv[4])
def segs(path):
    j = json.loads(open(path, "rb").read().decode("utf-8", "replace"))
    return [(s["offsets"]["from"] / 1000, s["offsets"]["to"] / 1000, s["text"].strip()) for s in j["transcription"]]
med, tur = segs(f"{d}/direct-medium-q5_0.json"), segs(f"{d}/direct-large-v3-turbo-q5_0.json")
two = []
for line in open(f"{d}/twostep-en.jsonl", encoding="utf-8"):
    r = json.loads(line)
    two += [(p["start"], p["start"] + p["dur"], p["tgt"] or "") for p in r.get("pairs", [])]
cues = [c for c in parse(en_vtt) if start <= (c["start"] + c["end"]) / 2 < start + 120]
def at(sg, t0, t1):
    return " ".join(x for a, b, x in sg if a < t1 and b > t0) or "—"
rows = ["# FR-PIPE-005: direct-to-English ASR vs two-step", "",
        "Japanese film clip, 150–270 s. Columns: the video's human English subtitles; Whisper `-tr` (translate directly from audio) with `medium` and with `large-v3-turbo`; and the two-step path (turbo Japanese transcript, then Claude `sonnet` translates). Rows follow the human subtitle times, so a hypothesis may repeat across neighbouring rows.", "",
        "| Time | Human English | Whisper medium `-tr` | Whisper turbo `-tr` | Turbo ASR + Claude |", "| --- | --- | --- | --- | --- |"]
for c in cues:
    t0, t1 = c["start"] - start, c["end"] - start
    rows.append(f"| {int(c['start'])//60}:{int(c['start'])%60:02d} | {c['text']} | {at(med, t0, t1)} | {at(tur, t0, t1)} | {at(two, t0, t1)} |")
open(out, "w", encoding="utf-8").write("\n".join(rows) + "\n")
print(len(cues), "rows")
