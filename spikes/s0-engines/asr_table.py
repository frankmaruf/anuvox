import json, os, sys
rows = [json.loads(l) for l in open(sys.argv[1])]
clips = ["film_ja", "talk_ja", "dialogue_es", "fast_es"]
print("| Model | Backend | " + " | ".join(clips) + " | Peak RSS |")
print("| --- | --- |" + " --- |" * len(clips) + " --- |")
for m in ["ggml-small-q5_1.bin", "ggml-medium-q5_0.bin", "ggml-large-v3-turbo-q5_0.bin"]:
    for b in ["vulkan", "cpu8t"]:
        rs = {r["clip"]: r for r in rows if r["model"] == m and r["backend"] == b}
        cells = ["%s %.1f%% / %.1fx" % (rs[c]["metric"], rs[c]["error"] * 100, 1 / rs[c]["rtf"]) for c in clips]
        print("| %s | %s | %s | %d MB |" % (m[5:-4], b, " | ".join(cells), max(r["peak_rss_mb"] for r in rs.values())))
print("all languages detected correctly:", all(r["detected"] == r["lang"] for r in rows), "runs:", len(rows))
