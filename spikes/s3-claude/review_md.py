import json, os, sys
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "s0-engines"))
from vtt import parse
res, en_vtt, out = sys.argv[1:4]
en = parse(en_vtt)
def en_at(t0, t1):
    mid = (t0 + t1) / 2
    return " ".join(c["text"] for c in en if c["start"] <= mid <= c["end"]) or "—"
rows, summ = [], None
for line in open(res, encoding="utf-8"):
    r = json.loads(line)
    if r.get("summary"): summ = r; continue
    for p in r["pairs"]:
        rows.append(f"| {p['id']} | {int(p['start'])//60}:{int(p['start'])%60:02d} | {p['dur']} | {p['src']} | {en_at(p['start'], p['start']+p['dur'])} | {p['tgt']} |")
with open(out, "w", encoding="utf-8") as f:
    f.write(f"# Translation review: Japanese film -> Bengali ({summ['model']}, effort {summ['effort']})\n\n")
    f.write("Source: YouTube W1NtnGiXQVo, first 10 minutes, human Japanese subtitles. English column = the video's own human English subtitles, for reference.\n\n")
    f.write("Judge: is the Bengali natural to say aloud? Are names and forms of address consistent? Any line wrong in meaning?\n\n")
    f.write("| # | time | dur s | Japanese | English (human) | Bengali (Claude) |\n| --- | --- | --- | --- | --- | --- |\n")
    f.write("\n".join(rows) + "\n")
print(len(rows), "rows ->", out)
