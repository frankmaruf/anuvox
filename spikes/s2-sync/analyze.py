"""Find 1 kHz (original) and 3 kHz (dub) beep onsets in a recording; report pair offsets."""
import sys
import numpy as np, soundfile as sf
x, sr = sf.read(sys.argv[1]); x = x.mean(axis=1) if x.ndim > 1 else x
def onsets(f0):
    X = np.fft.rfft(x); f = np.fft.rfftfreq(len(x), 1 / sr)
    X[(f < f0 - 300) | (f > f0 + 300)] = 0
    env = np.abs(np.fft.irfft(X, len(x)))
    hop = sr // 1000
    e = env[: len(env) // hop * hop].reshape(-1, hop).max(axis=1)
    thr = 0.25 * np.percentile(e, 99.9)
    out, last = [], -1e9
    for i in np.flatnonzero(e > thr):
        t = i / 1000
        if t - last > 0.3: out.append(t)
        last = t
    return np.array(out)
o, d = onsets(1000), onsets(3000)
print(f"original beeps={len(o)} dub beeps={len(d)}")
offs = []
for t in d:
    j = np.argmin(np.abs(o - t)) if len(o) else None
    if j is not None and abs(o[j] - t) < 0.5: offs.append((o[j], (t - o[j]) * 1000))
if not offs: print("no pairs"); sys.exit()
a = np.array([v for _, v in offs])
print(f"pairs={len(a)} mean={a.mean():+.1f}ms median={np.median(a):+.1f}ms p95|x|={np.percentile(np.abs(a),95):.1f}ms max|x|={np.abs(a).max():.1f}ms")
print("per pair (rec time s: offset ms):", " ".join(f"{t:.0f}:{v:+.0f}" for t, v in offs))
