import re, sys, json, html
def ts(s):
    p = s.replace(",", ".").split(":")
    p = [float(x) for x in p]
    return p[0]*3600+p[1]*60+p[2] if len(p)==3 else p[0]*60+p[1]
def parse(path):
    cues, cur = [], None
    for line in open(path, encoding="utf-8"):
        line = line.rstrip("\n")
        m = re.match(r"([\d:.,]+)\s+-->\s+([\d:.,]+)", line)
        if m: cur = {"start": ts(m[1]), "end": ts(m[2]), "text": []}; cues.append(cur); continue
        if cur is not None:
            if line.strip()=="" : cur = None; continue
            cur["text"].append(html.unescape(re.sub(r"<[^>]+>", "", line)).strip())
    out = []
    for c in cues:
        t = " ".join(x for x in c["text"] if x)
        if t and (not out or t != out[-1]["text"]): out.append({"start":c["start"],"end":c["end"],"text":t})
    return out
def window_stats(cues, w0, w=120):
    sel = [c for c in cues if c["start"]>=w0 and c["end"]<=w0+w]
    chars = sum(len(c["text"].replace(" ","")) for c in sel); speech = sum(c["end"]-c["start"] for c in sel)
    return sel, chars, speech
if __name__ == "__main__":
    for path in sys.argv[1:]:
        cues = parse(path); dur = cues[-1]["end"]
        best = max(((w0,)+window_stats(cues,w0)[1:] for w0 in range(0,int(dur)-120,10)), key=lambda x:x[1])
        allchars = sum(len(c["text"].replace(" ","")) for c in cues)
        ten = [c for c in cues if c["end"]<=600]
        print(f"{path.split('/')[-1]:22s} cues={len(cues):4d} dur={dur:6.0f}s avg_cps={allchars/dur:5.1f} | densest2min@{best[0]:4d}s chars={best[1]} cps={best[1]/120:5.1f} | first10min cues={len(ten)}")
