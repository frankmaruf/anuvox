"""Break ASR errors into substitutions/deletions/insertions and compare segment start times
with the human subtitle cue starts (systematic offset check only: human cue timing is loose).

usage: python3 -I asr_inspect.py <subs_dir> <asr_out_dir> <model_tag> <backend: gpu|cpu>
"""
import json, os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from asr_bench import CLIPS, WINDOW, norm, reference
from vtt import parse


def ops(r, h):
    n, m = len(r), len(h)
    d = [[0] * (m + 1) for _ in range(n + 1)]
    for i in range(n + 1): d[i][0] = i
    for j in range(m + 1): d[0][j] = j
    for i in range(1, n + 1):
        for j in range(1, m + 1):
            d[i][j] = min(d[i - 1][j] + 1, d[i][j - 1] + 1, d[i - 1][j - 1] + (r[i - 1] != h[j - 1]))
    i, j, s, de, ins = n, m, 0, 0, 0
    while i > 0 or j > 0:
        if i > 0 and j > 0 and d[i][j] == d[i - 1][j - 1] + (r[i - 1] != h[j - 1]):
            s += r[i - 1] != h[j - 1]; i -= 1; j -= 1
        elif i > 0 and d[i][j] == d[i - 1][j] + 1:
            de += 1; i -= 1
        else:
            ins += 1; j -= 1
    return s, de, ins, n


def main():
    subs, out, tag, be = sys.argv[1:5]
    for name, (vid, lang, start) in CLIPS.items():
        j = json.load(open(os.path.join(out, f"{name}.{tag}.{be}.json"), encoding="utf-8"))
        hyp = " ".join(s["text"].strip() for s in j["transcription"])
        ref = reference(subs, vid, lang, start)
        if lang == "ja":
            r, h = list(norm(ref).replace(" ", "")), list(norm(hyp).replace(" ", ""))
        else:
            r, h = norm(ref).split(), norm(hyp).split()
        s, de, ins, n = ops(r, h)
        # timing: each reference cue start vs nearest hypothesis segment start
        cues = [c for c in parse(os.path.join(subs, f"{vid}.{lang}.vtt")) if start <= (c["start"] + c["end"]) / 2 < start + WINDOW]
        hs = [seg["offsets"]["from"] / 1000 for seg in j["transcription"]]
        diffs = sorted(min((h0 - (c["start"] - start) for h0 in hs), key=abs) for c in cues) if hs else []
        med = diffs[len(diffs) // 2] if diffs else float("nan")
        within = sum(abs(x) <= 0.3 for x in diffs)
        print(f"{name:12s} units={n:4d} sub={s/n:5.1%} del={de/n:5.1%} ins={ins/n:5.1%} | cues={len(cues):3d} hyp_segs={len(hs):3d} "
              f"start offset median={med:+.2f}s within300ms={within}/{len(diffs)}")
        if name == "film_ja":
            print("  REF:", ref[:400]); print("  HYP:", hyp[:400])


if __name__ == "__main__":
    main()
