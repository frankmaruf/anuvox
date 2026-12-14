import json, os, sys
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from vtt import parse
bn_res, hi_res, en_vtt, out = sys.argv[1:5]
IDS = [3, 4, 5, 6, 7, 9, 11, 13]
def pairs(path):
    d = {}
    for line in open(path, encoding="utf-8"):
        r = json.loads(line)
        for p in r.get("pairs", []): d[p["id"]] = p
    return d
bn, hi = pairs(bn_res), pairs(hi_res)
en = parse(en_vtt)
def en_at(p):
    mid = p["start"] + p["dur"] / 2
    return " ".join(c["text"] for c in en if c["start"] <= mid <= c["end"])
s = {"bn": [bn[i]["tgt"] for i in IDS], "hi": [hi[i]["tgt"] for i in IDS], "en": [en_at(bn[i]) for i in IDS],
     "slot_s": [bn[i]["dur"] for i in IDS]}
json.dump(s, open(out, "w", encoding="utf-8"), ensure_ascii=False, indent=1)
for k in ("bn", "hi", "en"):
    print(k, "|", " / ".join(s[k][:3]))
