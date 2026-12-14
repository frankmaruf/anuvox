"""S-0 OmniVoice benchmark (throwaway). Run with the venv-omni python.

usage: python -I omnivoice_bench.py <sentences.json> <out_dir> <hf_home> [threads]
Voice design mode (no reference audio). Also a 'fit' run that forces each line to its
original slot duration (FR-DUB-003), to judge whether fitted speech stays natural.
"""
import json, os, resource, sys, time
sentences, out_dir, hf_home = sys.argv[1:4]
threads = int(sys.argv[4]) if len(sys.argv) > 4 else 8
os.environ["HF_HOME"] = hf_home
import torch, soundfile as sf
from omnivoice import OmniVoice

torch.set_num_threads(threads)
S = json.load(open(sentences, encoding="utf-8"))
t0 = time.time()
model = OmniVoice.from_pretrained("k2-fsa/OmniVoice", device_map="cpu", dtype=torch.float32)
load_s = time.time() - t0
print(f"load {load_s:.1f}s", flush=True)

VOICES = {"f-young": "female, young adult, moderate pitch", "m-middle": "male, middle-aged, low pitch"}
runs = [(lang, vtag, instr, False) for lang in ("bn", "hi", "en") for vtag, instr in VOICES.items()]
runs += [(lang, "f-young", VOICES["f-young"], True) for lang in ("bn", "hi")]
results = []
for lang, vtag, instr, fit in runs:
    os.makedirs(os.path.join(out_dir, lang), exist_ok=True)
    synth, audio, worst = 0.0, 0.0, 0.0
    for i, text in enumerate(S[lang], 1):
        kw = {"duration": S["slot_s"][i - 1]} if fit else {}
        s = time.time()
        wav = model.generate(text=text, language=lang, instruct=instr, **kw)[0]
        dt = time.time() - s
        name = f"omnivoice-{vtag}{'-fit' if fit else ''}-{i}.wav"
        sf.write(os.path.join(out_dir, lang, name), wav, 24000)
        synth += dt; audio += len(wav) / 24000; worst = max(worst, dt)
    rss = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss // 1024
    rec = {"engine": "omnivoice", "voice": vtag + ("-fit" if fit else ""), "lang": lang, "n": len(S[lang]),
           "load_s": round(load_s, 1), "synth_total_s": round(synth, 2), "audio_total_s": round(audio, 2),
           "rtf": round(synth / audio, 3), "max_sentence_s": round(worst, 2), "peak_rss_mb": rss, "threads": threads}
    results.append(rec)
    with open(os.path.join(out_dir, "tts_results.jsonl"), "a") as f:
        f.write(json.dumps(rec) + "\n")
    print(f"omnivoice {rec['voice']:14s} {lang} rtf={rec['rtf']:.3f} max_sent={worst:5.2f}s audio={audio:5.1f}s rss={rss}MB", flush=True)
