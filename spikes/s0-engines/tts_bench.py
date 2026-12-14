"""S-0 TTS benchmark (throwaway spike code). Run with the TTS venv python.

One engine+voice per process run, so peak RSS is per engine:
  python -I tts_bench.py <engine> <voice> <lang> <sentences.json> <out_dir> <models_dir>

engine: espeak | piper | kokoro | mms
Writes <out_dir>/<lang>/<engine>-<voice>-<n>.wav and appends a row to <out_dir>/tts_results.jsonl
"""
import json, os, resource, subprocess, sys, time, wave
import numpy as np
import soundfile as sf


def load(engine, voice, lang, models):
    if engine == "espeak":
        return None
    if engine == "piper":
        from piper import PiperVoice
        return PiperVoice.load(os.path.join(models, "tts", "piper", f"{voice}.onnx"))
    if engine == "kokoro":
        from kokoro_onnx import Kokoro
        k = os.path.join(models, "tts", "kokoro")
        return Kokoro(os.path.join(k, "kokoro-v1.0.onnx"), os.path.join(k, "voices-v1.0.bin"))
    if engine == "mms":
        os.environ["HF_HOME"] = os.path.join(models, "hf")
        from transformers import VitsModel, AutoTokenizer
        return VitsModel.from_pretrained(voice), AutoTokenizer.from_pretrained(voice)
    raise SystemExit(f"unknown engine {engine}")


def synth(engine, model, voice, lang, text, path):
    if engine == "espeak":
        subprocess.run(["espeak-ng", "-v", {"bn": "bn", "hi": "hi", "en": "en-us"}[lang], "-w", path, text], check=True)
    elif engine == "piper":
        with wave.open(path, "wb") as w:
            model.synthesize_wav(text, w)
    elif engine == "kokoro":
        samples, sr = model.create(text, voice=voice, lang={"hi": "hi", "en": "en-us"}[lang])
        sf.write(path, samples, sr)
    elif engine == "mms":
        import torch
        m, tok = model
        with torch.no_grad():
            wav = m(**tok(text, return_tensors="pt")).waveform[0].numpy()
        sf.write(path, wav, m.config.sampling_rate)
    info = sf.info(path)
    return info.frames / info.samplerate


def main():
    engine, voice, lang, sentences, out_dir, models = sys.argv[1:7]
    texts = json.load(open(sentences, encoding="utf-8"))[lang]
    os.makedirs(os.path.join(out_dir, lang), exist_ok=True)
    t0 = time.time()
    model = load(engine, voice, lang, models)
    load_s = time.time() - t0
    tag = voice.split("/")[-1]
    rows = []
    for i, text in enumerate(texts, 1):
        path = os.path.join(out_dir, lang, f"{engine}-{tag}-{i}.wav")
        s = time.time()
        audio_s = synth(engine, model, voice, lang, text, path)
        rows.append((time.time() - s, audio_s))
    synth_total = sum(r[0] for r in rows)
    audio_total = sum(r[1] for r in rows)
    first = rows[0][0]
    rss = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss // 1024
    if engine == "espeak":
        rss = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss // 1024
    rec = {"engine": engine, "voice": tag, "lang": lang, "n": len(rows), "load_s": round(load_s, 2),
           "first_synth_s": round(first, 2), "synth_total_s": round(synth_total, 2),
           "audio_total_s": round(audio_total, 2), "rtf": round(synth_total / audio_total, 3),
           "max_sentence_s": round(max(r[0] for r in rows), 2), "peak_rss_mb": rss}
    with open(os.path.join(out_dir, "tts_results.jsonl"), "a") as f:
        f.write(json.dumps(rec) + "\n")
    print(f"{engine:7s} {tag:26s} {lang} load={rec['load_s']:5.2f}s rtf={rec['rtf']:.3f} "
          f"max_sent={rec['max_sentence_s']:5.2f}s audio={audio_total:5.1f}s rss={rss}MB", flush=True)


if __name__ == "__main__":
    main()
