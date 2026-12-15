import json, re, subprocess, sys
T, M = sys.argv[1:3]
def vad(f, th, sp, sil, pad):
    o = subprocess.run(["whisper-vad-speech-segments", "-vm", f"{M}/ggml-silero-v6.2.0.bin", "-f", f, "-np", "-vt", str(th), "-vspd", str(sp), "-vsd", str(sil), "-vp", str(pad)], check=True, capture_output=True, text=True).stdout
    return [float(a) / 100 for a in re.findall(r"start = ([\d.]+)", o)]
print("th  minsp sil pad | within300 / 40 | median|e| max|e| | onsets found (truth 40)")
for th in (0.5, 0.35, 0.2, 0.1):
    for sp, sil, pad in ((250, 100, 30), (100, 100, 30), (100, 200, 0)):
        errs, n = [], 0
        for c in ("ja", "es"):
            tr = json.load(open(f"{T}/{c}.json"))
            for tag in ("clean", "music"):
                s = vad(f"{T}/{c}-{tag}.wav", th, sp, sil, pad); n += len(s)
                errs += [min((h - l["start"] for h in s), key=abs) for l in tr]
        a = sorted(abs(e) for e in errs)
        print(f"{th:.2f} {sp:4d} {sil:4d} {pad:3d} | {sum(e <= .3 for e in a):2d} | {a[len(a)//2]*1000:4.0f}ms {a[-1]*1000:5.0f}ms | {n}")
