import json, os, sys
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "s0-engines"))
from vtt import parse
en_vtt, out, *specs = sys.argv[1:]
cols = []
for spec in specs:
    label, path = spec.split("=", 1)
    d = {}
    for line in open(path, encoding="utf-8"):
        r = json.loads(line)
        for p in r.get("pairs", []): d[p["id"]] = p
    cols.append((label, d))
en = parse(en_vtt)
ids = sorted(set.intersection(*[set(d) for _, d in cols]))
first = cols[0][1]
with open(out, "w", encoding="utf-8") as f:
    f.write("# Translation comparison (first 13 lines of the Japanese film)\n\nWhich column sounds most natural when spoken? Is haiku good enough for Bengali, or is sonnet clearly better?\n\n")
    f.write("| # | Japanese | English (human) | " + " | ".join(l for l, _ in cols) + " |\n|" + " --- |" * (3 + len(cols)) + "\n")
    for i in ids:
        p = first[i]; mid = p["start"] + p["dur"] / 2
        e = " ".join(c["text"] for c in en if c["start"] <= mid <= c["end"]) or "—"
        f.write(f"| {i} | {p['src']} | {e} | " + " | ".join(d[i]["tgt"] or "—" for _, d in cols) + " |\n")
print(len(ids), "rows ->", out)
