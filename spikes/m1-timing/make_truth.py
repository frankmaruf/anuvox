"""Synthetic clip with known speech onsets: lines spoken by omnivoice-tts, placed at known times over chords.
usage: make_truth.py <omnivoice-tts> <model> <codec> <out_dir>   (run with a python that has numpy+soundfile)"""
import json, os, subprocess, sys
import numpy as np, soundfile as sf
tts, model, codec, out = sys.argv[1:5]
os.makedirs(out, exist_ok=True)
SR = 16000
SETS = {
 "ja": ("Japanese", ["昨日の夜、駅の前で古い友達に会いました。", "え、本当に？", "うん、十年ぶりだったよ。", "それで、何を話したの？", "仕事のこととか、家族のこととか、いろいろ。",
        "いいね。", "来週、三人で晩ご飯を食べに行こうって約束したんだ。", "私も行っていい？", "もちろん。", "じゃあ、お店は私が予約しておくね。"]),
 "es": ("Spanish", ["Ayer por la noche encontré a un viejo amigo delante de la estación.", "¿De verdad?", "Sí, hacía diez años que no lo veía.", "¿Y de qué hablaron?", "Del trabajo, de la familia, de muchas cosas.",
        "Qué bien.", "Quedamos en cenar los tres la semana que viene.", "¿Puedo ir yo también?", "Claro que sí.", "Entonces yo reservo el restaurante."]),
}
GAPS = [1.2, 0.35, 0.5, 2.6, 0.3, 0.8, 4.0, 0.45, 0.3, 1.0]   # silence before each line
for code, (lang, lines) in SETS.items():
    t, pieces, truth = 0.0, [], []
    for i, (text, gap) in enumerate(zip(lines, GAPS)):
        p = f"{out}/{code}-{i}.wav"
        voice = "female, young adult, moderate pitch" if i % 2 == 0 else "male, middle-aged, low pitch"
        if not os.path.exists(p):
            subprocess.run([tts, "--model", model, "--codec", codec, "--device", "Vulkan0", "--lang", lang, "--instruct", voice, "--seed", "7", "--steps", "16", "-o", p],
                           input=text.encode(), check=True, capture_output=True)
        x, sr = sf.read(p)
        x = np.interp(np.arange(0, len(x), sr / SR), np.arange(len(x)), x)
        env = np.abs(x); w = SR // 50
        rms = np.sqrt(np.convolve(x ** 2, np.ones(w) / w, "same")); loud = np.flatnonzero(rms > 0.15 * rms.max())
        x = x[loud[0]:loud[-1] + 1]                       # trim breaths and clicks: the placed time is the voiced onset
        t += gap
        truth.append({"i": i, "start": round(t, 3), "end": round(t + len(x) / SR, 3), "text": text})
        pieces.append((t, x / env.max() * 0.5)); t += len(x) / SR
    n = int((t + 1.5) * SR); tt = np.arange(n) / SR
    music = sum(np.sin(2 * np.pi * f * tt) * (0.5 + 0.5 * np.sin(2 * np.pi * 0.4 * tt + k)) for k, f in enumerate((220, 277.2, 329.6, 440))) / 4
    for tag, level in (("clean", 0.0), ("music", 0.06)):
        y = music * level
        for s, x in pieces: a = int(s * SR); y[a:a + len(x)] += x
        sf.write(f"{out}/{code}-{tag}.wav", y.astype(np.float32), SR, subtype="PCM_16")
    json.dump(truth, open(f"{out}/{code}.json", "w"), ensure_ascii=False, indent=1)
    print(code, f"{n/SR:.1f}s", len(truth), "lines")
