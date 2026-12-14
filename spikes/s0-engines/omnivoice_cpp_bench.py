"""S-0 omnivoice.cpp benchmark (throwaway).

usage: python3 -I omnivoice_cpp_bench.py <omnivoice-tts> <model.gguf> <codec.gguf> <sentences.json> <out_dir> <device>
Per-sentence natural-duration synthesis (one process per sentence, so load time is included and
measured separately with a one-word warm-up), plus --srt mode (all 8 lines fitted to their slots
in one process) per language.
"""
import json, os, subprocess, sys, time, wave

tts, model, codec, sentences, out_dir, device = sys.argv[1:7]
S = json.load(open(sentences, encoding="utf-8"))
LANG = {"bn": "Bengali", "hi": "Hindi", "en": "English"}
VOICES = {"f-young": "female, young adult, moderate pitch", "m-middle": "male, middle-aged, low pitch"}


def run(text, out, lang, instr, extra=()):
    cmd = [tts, "--model", model, "--codec", codec, "--device", device, "--lang", LANG[lang],
           "--instruct", instr, "-o", out, *extra]
    t = time.time()
    p = subprocess.run(cmd, input=text.encode("utf-8"), capture_output=True)
    dt = time.time() - t
    if p.returncode != 0:
        raise SystemExit(f"failed: {p.stderr.decode()[-400:]}")
    with wave.open(out) as w:
        return dt, w.getnframes() / w.getframerate(), p.stderr.decode()


def srt_time(t):
    h, rem = divmod(t, 3600); m, s = divmod(rem, 60)
    return f"{int(h):02}:{int(m):02}:{int(s):02},{int(round((s - int(s)) * 1000)):03}"


rows = []
tag = f"omnivoicecpp-{device.lower()}"
warm, _, log = run("হ্যাঁ।", "/tmp/anuvox-ovc-warm.wav", "bn", VOICES["f-young"])
print(f"{device}: one-word call (≈ load + minimal synthesis) {warm:.2f}s", flush=True)
for line in log.splitlines():
    if any(k in line.lower() for k in ("vulkan", "device", "backend")):
        print("   ", line.strip()[:120])
        break
for lang in ("bn", "hi"):
    os.makedirs(os.path.join(out_dir, lang), exist_ok=True)
    for vtag, instr in VOICES.items():
        synth = audio = worst = 0.0
        for i, text in enumerate(S[lang], 1):
            dt, a, _ = run(text, os.path.join(out_dir, lang, f"{tag}-{vtag}-{i}.wav"), lang, instr)
            synth += dt; audio += a; worst = max(worst, dt)
        rec = {"engine": tag, "voice": vtag, "lang": lang, "n": len(S[lang]), "per_call_overhead_s": round(warm, 2),
               "wall_total_s": round(synth, 2), "audio_total_s": round(audio, 2), "rtf_incl_load": round(synth / audio, 3),
               "rtf_excl_load_est": round(max(synth - warm * len(S[lang]), 0) / audio, 3), "max_call_s": round(worst, 2)}
        rows.append(rec)
        print(json.dumps(rec), flush=True)
    # SRT mode: all lines in one process, each fitted to its original slot.
    t, cues = 0.5, []
    for i, (text, slot) in enumerate(zip(S[lang], S["slot_s"]), 1):
        cues.append(f"{i}\n{srt_time(t)} --> {srt_time(t + slot)}\n{text}\n")
        t += slot + 0.6
    srt = f"/tmp/anuvox-ovc-{lang}.srt"
    open(srt, "w", encoding="utf-8").write("\n".join(cues))
    dt, a, _ = run("", os.path.join(out_dir, lang, f"{tag}-srt-timeline.wav"), lang, VOICES["f-young"], ("--srt", srt))
    speech = sum(S["slot_s"])
    rec = {"engine": tag, "voice": "f-young-srt", "lang": lang, "wall_s": round(dt, 2), "timeline_s": round(a, 2),
           "speech_slots_s": round(speech, 2), "rtf_vs_speech": round(dt / speech, 3)}
    rows.append(rec)
    print(json.dumps(rec), flush=True)
with open(os.path.join(out_dir, "tts_results.jsonl"), "a") as f:
    for r in rows:
        f.write(json.dumps(r) + "\n")
