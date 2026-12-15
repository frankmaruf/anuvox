"""Checks a dubbed copy against its dub: every clip must be found in the added audio track at its
planned time, from its first to its last word. Needs numpy and ffmpeg.
usage: check-dub.py <file.anuvox.mkv> <media id | 'latest'> [database]"""
import json, os, sqlite3, subprocess, sys
import numpy as np
SR = 8000
def pcm(path, *sel):
    raw = subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-i", path, *sel, "-ac", "1", "-ar", str(SR), "-f", "f32le", "-"], check=True, capture_output=True).stdout
    return np.frombuffer(raw, "<f4")
db = sqlite3.connect(sys.argv[3] if len(sys.argv) > 3 else os.path.expanduser("~/.local/share/anuvox/anuvox.db"))
q = "SELECT data FROM dub ORDER BY made DESC LIMIT 1" if sys.argv[2] == "latest" else "SELECT data FROM dub WHERE media = ? ORDER BY made DESC LIMIT 1"
lines = [l for l in json.loads(db.execute(q, () if sys.argv[2] == "latest" else (sys.argv[2],)).fetchone()[0])["lines"]]
tracks = subprocess.run(["ffprobe", "-v", "error", "-select_streams", "a", "-show_entries", "stream=index", "-of", "csv=p=0", sys.argv[1]], check=True, capture_output=True, text=True).stdout.split()
mix = pcm(sys.argv[1], "-map", f"0:a:{len(tracks) - 1}")
def find(piece, at, reach=0.5):
    """Lag in ms of the best match near `at`, and its normalized correlation."""
    a = max(0, int((at - reach) * SR)); w = mix[a:int((at + reach) * SR) + len(piece)]
    if len(w) < len(piece): return None, 0
    c = np.correlate(w, piece, "valid"); e = np.sqrt(np.convolve(w ** 2, np.ones(len(piece)), "valid") * (piece ** 2).sum()) + 1e-9
    k = int(np.argmax(c / e)); return (a + k) / SR * 1000 - at * 1000, float((c / e)[k])
starts, ends, weak = [], [], []
for l in lines:
    if not l["clip"]: continue
    c = pcm(l["clip"]); n = min(len(c), int(.4 * SR))
    s, cs = find(c[:n], l["start"]); e, ce = find(c[-n:], l["start"] + (len(c) - n) / SR)
    (starts.append(abs(s)), ends.append(abs(e))) if min(cs, ce) > .5 else weak.append((l["line"]["id"], round(cs, 2), round(ce, 2)))
late = sorted((l["start"] - l["line"]["start"] for l in lines if l["clip"]), reverse=True)
print(f"lines: {len(lines)}, with a voice: {sum(bool(l['clip']) for l in lines)}, found in the track: {len(starts)}")
print(f"placement error ms: start max {max(starts):.1f}, end max {max(ends):.1f}; unclear matches (id, start, end): {weak}")
print(f"start after the original line: {sum(x <= .3 for x in late)}/{len(late)} within 300 ms, latest {late[0]:.2f} s")
over = [i for i in range(len(lines) - 1) if lines[i]["clip"] and lines[i]["start"] + lines[i]["seconds"] > lines[i + 1]["start"] + 1e-3]
print(f"lines overlapping the next: {len(over)}; faster than natural: {sum(l['rate'] > 1.001 for l in lines)} (max {max(l['rate'] for l in lines):.2f}x)")
