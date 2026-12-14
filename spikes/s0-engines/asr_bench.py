"""S-0 ASR benchmark (throwaway spike code).

For each model x backend x clip: run whisper-cli with language auto-detect and VAD,
measure wall time and peak RSS, and score against the human subtitles of the
same 120 s window (CER for Japanese, WER for Spanish).

Usage: python3 -I asr_bench.py <clips_dir> <subs_dir> <models_dir> <out_dir> [model ...]
"""
import json, os, re, subprocess, sys, time, unicodedata
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__))))
from vtt import parse

CLIPS = {  # name: (video id, language, window start s)
    "film_ja": ("W1NtnGiXQVo", "ja", 150),
    "dialogue_es": ("XUqrvbsTfck", "es", 60),
    "fast_es": ("zRj5M-MDzzo", "es", 730),
    "talk_ja": ("cjtmDEG-B7U", "ja", 230),
}
WINDOW = 120


def norm(s):
    s = unicodedata.normalize("NFKC", s).lower()
    return "".join(ch for ch in s if not unicodedata.category(ch).startswith(("P", "S")))


def edit_distance(a, b):
    prev = list(range(len(b) + 1))
    for i, x in enumerate(a, 1):
        cur = [i]
        for j, y in enumerate(b, 1):
            cur.append(min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (x != y)))
        prev = cur
    return prev[-1]


def error_rate(lang, ref, hyp):
    if lang == "ja":
        r, h = list(norm(ref).replace(" ", "")), list(norm(hyp).replace(" ", ""))
        return "CER", edit_distance(r, h) / max(1, len(r))
    r, h = norm(ref).split(), norm(hyp).split()
    return "WER", edit_distance(r, h) / max(1, len(r))


def reference(subs_dir, vid, lang, start):
    cues = parse(os.path.join(subs_dir, f"{vid}.{lang}.vtt"))
    sel = [c for c in cues if start <= (c["start"] + c["end"]) / 2 < start + WINDOW]
    return " ".join(c["text"] for c in sel)


def run(model_path, wav, vad_model, gpu, out_base, threads=8):
    cmd = ["whisper-cli", "-m", model_path, "-f", wav, "-l", "auto",
           "-t", str(threads), "-oj", "-of", out_base, "--vad", "-vm", vad_model]
    if not gpu:
        cmd.append("-ng")
    t0 = time.time()
    with open(out_base + ".log", "w") as log:
        p = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=log, stdin=subprocess.DEVNULL)
        _, status, ru = os.wait4(p.pid, 0)
    wall = time.time() - t0
    if os.waitstatus_to_exitcode(status) != 0:
        return {"error": open(out_base + ".log").read()[-500:]}
    peak_kb = ru.ru_maxrss
    j = json.load(open(out_base + ".json", encoding="utf-8"))
    text = " ".join(s["text"].strip() for s in j["transcription"])
    return {"wall_s": round(wall, 2), "peak_rss_mb": peak_kb // 1024,
            "detected": j["result"]["language"], "text": text, "segments": len(j["transcription"])}


def main():
    clips_dir, subs_dir, models_dir, out_dir = sys.argv[1:5]
    models = sys.argv[5:] or ["ggml-small-q5_1.bin", "ggml-large-v3-turbo-q5_0.bin", "ggml-medium-q5_0.bin"]
    vad = os.path.join(models_dir, "ggml-silero-v6.2.0.bin")
    os.makedirs(out_dir, exist_ok=True)
    results_path = os.path.join(out_dir, "asr_results.jsonl")
    for model in models:
        for gpu in (True, False):
            for name, (vid, lang, start) in CLIPS.items():
                base = os.path.join(out_dir, f"{name}.{model.removesuffix('.bin')}.{'gpu' if gpu else 'cpu'}")
                r = run(os.path.join(models_dir, model), os.path.join(clips_dir, name, "clip16k.wav"), vad, gpu, base)
                r.update({"model": model, "backend": "vulkan" if gpu else "cpu8t", "clip": name, "lang": lang})
                if "text" in r:
                    metric, err = error_rate(lang, reference(subs_dir, vid, lang, start), r["text"])
                    r.update({"metric": metric, "error": round(err, 3), "rtf": round(r["wall_s"] / WINDOW, 3)})
                with open(results_path, "a", encoding="utf-8") as f:
                    f.write(json.dumps(r, ensure_ascii=False) + "\n")
                print(f"{model:30s} {r['backend']:6s} {name:12s} " +
                      (f"wall={r['wall_s']:6.1f}s rtf={r['rtf']:.3f} rss={r['peak_rss_mb']}MB det={r['detected']} {r['metric']}={r['error']:.3f}"
                       if "text" in r else f"ERROR {r['error'][:200]}"), flush=True)


if __name__ == "__main__":
    main()
