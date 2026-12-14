"""Replace the wrong 'fit' samples (slots are subtitle display times, longer than speech, so fitting
stretched the voice). Produces, with omnivoice.cpp on the GPU:
  - '<lang>/omnivoicecpp-vulkan0-f-young-tight80-N.wav': each line forced to 80% of its natural length
    (what fitting does to a line that is too long for its slot);
  - '<lang>/omnivoicecpp-vulkan0-srt-timeline.wav': SRT mode with each cue capped at min(slot, natural);
  - timing of SRT mode at 32 and 16 steps.
usage: python3 -I omnivoice_fit_fix.py <omnivoice-tts> <model> <codec> <sentences.json> <tts_dir>
"""
import glob, json, os, subprocess, sys, time, wave

tts, model, codec, sentences, tts_dir = sys.argv[1:6]
S = json.load(open(sentences, encoding="utf-8"))
LANG = {"bn": "Bengali", "hi": "Hindi"}
INSTR = "female, young adult, moderate pitch"


def dur(p):
    with wave.open(p) as w:
        return w.getnframes() / w.getframerate()


def synth(text, out, lang, extra):
    t = time.time()
    subprocess.run([tts, "--model", model, "--codec", codec, "--device", "Vulkan0", "--lang", LANG[lang],
                    "--instruct", INSTR, "--seed", "7", "-o", out, *extra], input=text.encode(), check=True, capture_output=True)
    return time.time() - t


def srt_time(t):
    h, rem = divmod(t, 3600); m, s = divmod(rem, 60)
    return f"{int(h):02}:{int(m):02}:{int(s):02},{int(round((s - int(s)) * 1000)):03}"


removed = [p for p in glob.glob(f"{tts_dir}/*/omnivoice-f-young-fit-*.wav") + glob.glob(f"{tts_dir}/listen/*-fit.wav")
           + glob.glob(f"{tts_dir}/*/omnivoicecpp-vulkan0-srt-timeline.wav")]
for p in removed:
    os.remove(p)
print(f"removed {len(removed)} stretched files")
results = []
for lang in ("bn", "hi"):
    natural = [dur(f"{tts_dir}/{lang}/omnivoicecpp-vulkan0-f-young-{i}.wav") for i in range(1, 9)]
    for i, (text, nat) in enumerate(zip(S[lang], natural), 1):
        synth(text, f"{tts_dir}/{lang}/omnivoicecpp-vulkan0-f-young-tight80-{i}.wav", lang, ["--duration", f"{0.8 * nat:.2f}"])
    capped = [min(s, n) for s, n in zip(S["slot_s"], natural)]
    t, cues = 0.5, []
    for i, (text, slot, c) in enumerate(zip(S[lang], S["slot_s"], capped), 1):
        cues.append(f"{i}\n{srt_time(t)} --> {srt_time(t + c)}\n{text}\n")
        t += slot + 0.6
    srt = f"/tmp/anuvox-ovc-cap-{lang}.srt"
    open(srt, "w", encoding="utf-8").write("\n".join(cues))
    for steps in (32, 16):
        out = f"{tts_dir}/{lang}/omnivoicecpp-vulkan0-srt-timeline{'' if steps == 32 else '-steps16'}.wav"
        wall = synth("", out, lang, ["--srt", srt, "--steps", str(steps)])
        rec = {"lang": lang, "steps": steps, "wall_s": round(wall, 2), "speech_s": round(sum(capped), 2),
               "speed_vs_realtime": round(sum(capped) / wall, 2), "natural_total_s": round(sum(natural), 2), "slots_total_s": round(sum(S["slot_s"]), 2)}
        results.append(rec)
        print(json.dumps(rec), flush=True)
json.dump(results, open(f"{tts_dir}/omnivoicecpp_srt_timing.json", "w"), indent=1)
