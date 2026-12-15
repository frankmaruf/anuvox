"""Compare line-start time sources against known onsets. usage: timing.py <truth_dir> <models_dir> [dump]"""
import json, os, re, subprocess, sys, tempfile, wave
T, M = sys.argv[1:3]; DUMP = len(sys.argv) > 3
MODEL, VADM = f"{M}/ggml-large-v3-turbo-q5_0.bin", f"{M}/ggml-silero-v6.2.0.bin"
def whisper(files, lang, *extra):
    cmd = ["whisper-cli", "-m", MODEL, "-l", lang, "-ojf", "-np", *extra]
    for f in files: cmd += ["-f", f]
    subprocess.run(cmd, check=True, capture_output=True)
    return [json.loads(open(f + ".json", "rb").read().decode("utf-8", "replace"))["transcription"] for f in files]
def vad(f, sil=100, pad=30):
    o = subprocess.run(["whisper-vad-speech-segments", "-vm", VADM, "-f", f, "-np", "-vsd", str(sil), "-vp", str(pad), "-vt", "0.35", "-vspd", "100"], check=True, capture_output=True, text=True).stdout
    return [(float(a) / 100, float(b) / 100) for a, b in re.findall(r"start = ([\d.]+), end = ([\d.]+)", o)]
def windows(reg, max_len=25.0, split=1.5):
    w = []
    for a, b in reg:
        if w and a - w[-1][1] < split and b - w[-1][0] <= max_len: w[-1][1] = b
        else: w.append([a, b])
    return w
def cut(src, a, b, dst):
    with wave.open(src) as r, wave.open(dst, "wb") as o:
        sr = r.getframerate(); r.setpos(max(0, int(a * sr))); d = r.readframes(int((b - a) * sr))
        o.setnchannels(1); o.setsampwidth(2); o.setframerate(sr); o.writeframes(d)
def own_clock(src, lang, d):
    reg = vad(src); dur = wave.open(src).getnframes() / 16000; files, offs = [], []
    for k, (a, b) in enumerate(windows(reg)):
        a0, b0 = max(0, a - 0.2), min(dur, b + 0.3); p = f"{d}/w{k}.wav"; cut(src, a0, b0, p); files.append(p); offs.append(a0)
    raw, snapped, used = [], [], set()
    for segs, off in zip(whisper(files, lang), offs):
        for s in segs:
            if not s["text"].strip(): continue
            toks = [k for k in s["tokens"] if not k["text"].startswith("[_")]
            t = off + s["offsets"]["from"] / 1000
            near = min((a for a, _ in reg if a not in used), key=lambda a: abs(a - t), default=1e9)
            if abs(near - t) <= 0.7: used.add(near)
            raw.append((t, s["text"].strip())); snapped.append((near if abs(near - t) <= 0.7 else t, s["text"].strip()))
    return raw, snapped, reg
def score(name, starts, truth):
    errs = [min((h - l["start"] for h in starts), key=abs) for l in truth]
    ok = sum(abs(e) <= 0.3 for e in errs); s = sorted(abs(e) for e in errs)
    print(f"  {name:26s} lines={len(starts):2d}/{len(truth)} within300ms={ok}/{len(truth)} median|e|={s[len(s)//2]*1000:4.0f}ms max={s[-1]*1000:5.0f}ms")
for code in ("ja", "es"):
    truth = json.load(open(f"{T}/{code}.json"))
    for tag in ("clean", "music"):
        src = f"{T}/{code}-{tag}.wav"; print(code, tag)
        with tempfile.TemporaryDirectory() as d:
            p = f"{d}/a.wav"; cut(src, 0, 1e4, p)
            score("whisper --vad segments", [s["offsets"]["from"] / 1000 for s in whisper([p], code, "--vad", "-vm", VADM)[0]], truth)
            score("whisper, no vad", [s["offsets"]["from"] / 1000 for s in whisper([p], code)[0]], truth)
            raw, snap, reg = own_clock(src, code, d)
            score("own windows, raw", [t for t, _ in raw], truth); score("own windows, VAD-snapped", [t for t, _ in snap], truth)
            score("VAD onsets alone", [a for a, _ in reg], truth)
            if DUMP:
                for t, x in snap: print(f"     {t:6.2f} {x}")
                print("     truth", [(l["start"]) for l in truth])
