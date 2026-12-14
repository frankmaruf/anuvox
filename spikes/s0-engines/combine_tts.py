import glob, json, os, re, sys
import numpy as np, soundfile as sf
O, S = sys.argv[1], sys.argv[2]
sent = json.load(open(S, encoding="utf-8"))
groups = {}
for p in glob.glob(f"{O}/*/*-[0-9]*.wav"):
    m = re.match(r"(.+)-(\d+)\.wav$", os.path.basename(p))
    groups.setdefault((os.path.basename(os.path.dirname(p)), m[1]), []).append((int(m[2]), p))
os.makedirs(f"{O}/listen", exist_ok=True)
lines = ["# TTS listening set\n", "Each file in `listen/` speaks the same 8 film lines with 0.6 s gaps. Rate each voice 1 to 5 for naturalness and clarity, per language.\n"]
for lang in ("bn", "hi", "en"):
    lines.append(f"\n## {lang}\n")
    lines += [f"{i}. {t}" for i, t in enumerate(sent[lang], 1)]
    lines.append("\nFiles:")
    for (lg, name), items in sorted(groups.items()):
        if lg != lang: continue
        parts, sr = [], None
        for _, p in sorted(items):
            x, sr = sf.read(p, always_2d=False)
            x = x.mean(axis=1) if x.ndim > 1 else x
            parts += [x, np.zeros(int(0.6 * sr))]
        out = f"{O}/listen/{lang}-{name}.wav"
        sf.write(out, np.concatenate(parts), sr)
        lines.append(f"- `listen/{lang}-{name}.wav`")
open(f"{O}/README.md", "w", encoding="utf-8").write("\n".join(lines) + "\n")
print(len(groups), "voices combined")
